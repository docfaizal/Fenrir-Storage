use super::{
    BUFFER, Method, Transfer, belongs, direct_candidate, hash_copy, invalid, note, relative,
    remote_child,
};
use crate::adb::{PRIVATE, SHARED, as_user, quote};
use crate::browser::disk_space;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, FileTimes};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy)]
pub(super) struct Stamp {
    pub seconds: i64,
    pub nanos: u32,
    precision: &'static str,
}

impl Stamp {
    pub(super) fn seconds(seconds: i64) -> Self {
        Self {
            seconds,
            nanos: 0,
            precision: "seconds",
        }
    }

    fn parse(stamp: &str) -> io::Result<Self> {
        let (seconds, fraction) = stamp.split_once('.').unwrap_or((stamp, ""));
        let mut seconds: i64 = seconds
            .parse()
            .map_err(|_| invalid("Invalid source timestamp."))?;
        if fraction.len() > 9 || !fraction.bytes().all(|digit| digit.is_ascii_digit()) {
            return Err(invalid("Unsupported source timestamp precision."));
        }
        let mut nanos =
            fraction.parse::<u32>().unwrap_or(0) * 10_u32.pow(9 - fraction.len() as u32);
        if stamp.starts_with('-') && nanos > 0 {
            seconds = seconds
                .checked_sub(1)
                .ok_or_else(|| invalid("Timestamp is outside the supported range."))?;
            nanos = 1_000_000_000 - nanos;
        }
        Ok(Self {
            seconds,
            nanos,
            precision: if fraction.is_empty() {
                "seconds"
            } else {
                "fractional"
            },
        })
    }

    pub(super) fn android_stat(line: &str) -> io::Result<(u64, Self)> {
        let mut parts = line.split_whitespace();
        let bytes = parts
            .next()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| invalid("Android stat returned an invalid size."))?;
        let seconds = parts
            .next()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| invalid("Android stat returned an invalid timestamp."))?;
        let mut stamp = Self::seconds(seconds);
        if let Some((_, fraction)) = parts.nth(1).and_then(|time| time.split_once('.'))
            && !fraction.is_empty()
            && fraction.len() <= 9
            && let Ok(value) = fraction.parse::<u32>()
        {
            stamp.nanos = value * 10_u32.pow(9 - fraction.len() as u32);
            stamp.precision = "fractional";
        }
        Ok((bytes, stamp))
    }

    fn time(self) -> io::Result<SystemTime> {
        let seconds = Duration::from_secs(self.seconds.unsigned_abs());
        let time = if self.seconds < 0 {
            UNIX_EPOCH.checked_sub(seconds)
        } else {
            UNIX_EPOCH.checked_add(seconds)
        };
        time.and_then(|time| time.checked_add(Duration::from_nanos(u64::from(self.nanos))))
            .ok_or_else(|| invalid("Timestamp is outside the supported range."))
    }

    fn apply(self, file: &File) -> io::Result<()> {
        let time = self.time()?;
        file.set_times(FileTimes::new().set_modified(time))?;
        let actual = file.metadata()?.modified()?;
        if actual
            .duration_since(time)
            .or_else(|_| time.duration_since(actual))
            .map_err(io::Error::other)?
            > Duration::from_nanos(99)
        {
            return Err(invalid(
                "The destination filesystem did not retain the source timestamp.",
            ));
        }
        Ok(())
    }
}

struct Entry {
    original: String,
    stored: String,
    bytes: u64,
    stamp: Stamp,
    digest: Option<String>,
    dates: Option<[Option<i64>; 3]>,
}

struct Snapshot {
    stage: PathBuf,
    request: String,
    paths: HashMap<(String, String), String>,
    entries: Vec<Entry>,
    seen: HashSet<String>,
}

impl Snapshot {
    fn allocate(destination: &Path, request: String) -> io::Result<(Self, PathBuf)> {
        let root = destination.canonicalize()?;
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_millis();
        let name = format!("Fenrir-{id}-{}", std::process::id());
        let stage = root.join(format!("{name}.incomplete"));
        fs::create_dir(&stage)?;
        fs::create_dir(stage.join("files"))?;
        Ok((
            Self {
                stage,
                request,
                paths: HashMap::new(),
                entries: Vec::new(),
                seen: HashSet::new(),
            },
            root.join(name),
        ))
    }

    fn mapped(&mut self, path: &str) -> String {
        let mut parent = String::new();
        for part in path.split('/') {
            let mut name = if windows_name(part) {
                part.to_string()
            } else {
                encoded(part)
            };
            let folded = name.to_uppercase();
            if let Some(existing) = self.paths.get(&(parent.clone(), folded.clone()))
                && existing != part
            {
                name = encoded(part);
            }
            self.paths
                .insert((parent.clone(), name.to_uppercase()), part.into());
            if !parent.is_empty() {
                parent.push('/');
            }
            parent.push_str(&name);
        }
        parent
    }

    fn target(&self, stored: &str) -> PathBuf {
        self.stage.join("files").join(stored)
    }

    fn manifest(&self, method: Method, verified: bool, source: bool) -> io::Result<()> {
        let temporary = self.stage.join("fenrir-manifest.json.tmp");
        let mut file = File::create(&temporary)?;
        serde_json::to_writer(
            &mut file,
            &json!({
                "version": 1,
            "request": self.request,
                "status": if verified { "complete" } else { "incomplete" },
                "destination_verified": verified,
                "source_verified": source,
                "method": method.label(),
                "entries": self.entries.iter().map(|entry| json!({
                    "path": entry.original,
                    "stored_path": entry.stored,
                    "kind": if entry.digest.is_some() { "file" } else { "directory" },
                    "bytes": entry.bytes,
                    "sha256": entry.digest,
                    "modified_seconds": entry.stamp.seconds,
                    "modified_nanoseconds": entry.stamp.nanos,
                    "modified_precision": entry.stamp.precision,
                "media_store_dates": entry.dates.map(|[taken, modified, added]| json!({
                    "date_taken_millis": taken,
                    "date_modified_seconds": modified,
                    "date_added_seconds": added,
                })),
                })).collect::<Vec<_>>(),
            }),
        )?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(temporary, self.stage.join("fenrir-manifest.json"))
    }
}

fn encoded(part: &str) -> String {
    format!("~fenrir~{:x}", Sha256::digest(part.as_bytes()))
}

fn windows_name(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let device_number = |prefix| {
        stem.strip_prefix(prefix).is_some_and(|value| {
            matches!(
                value,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    };
    !part.to_ascii_lowercase().starts_with("~fenrir~")
        && part.encode_utf16().count() <= 255
        && !part.ends_with([' ', '.'])
        && !part
            .chars()
            .any(|c| c <= '\u{1f}' || "<>:\"/\\|?*".contains(c))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !device_number("COM")
        && !device_number("LPT")
}

pub(super) fn windows_name_or_mapping(part: &str) -> bool {
    windows_name(part)
        || part
            .strip_prefix("~fenrir~")
            .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
}

pub(super) struct Options<'a> {
    pub root: bool,
    pub selection: &'a [String],
    pub destination: &'a Path,
    pub requested: Method,
    pub verify_source: bool,
    pub resume: bool,
    pub estimate: Option<u64>,
}

pub(super) fn run(connection: &mut Transfer<'_>, options: Options<'_>) -> io::Result<String> {
    let Options {
        root,
        selection: selected,
        destination,
        requested,
        verify_source,
        resume,
        estimate,
    } = options;
    if selected.is_empty() {
        return Err(invalid("Select Android files or folders first."));
    }
    let base = if root { PRIVATE } else { SHARED };
    let paths = selected
        .iter()
        .map(|path| remote_child(base, path))
        .collect::<io::Result<Vec<_>>>()?;
    if paths.len() > 256 || selected.iter().map(String::len).sum::<usize>() > 8192 {
        return Err(invalid(
            "Select fewer top-level items or select their parent folder.",
        ));
    }
    let mut checks = String::new();
    for path in selected {
        let path = quote(path);
        checks.push_str(&format!("p={path}; [ ! -L \"$p\" ] && [ -r \"$p\" ] && [ \"$(realpath \"$p\" && printf .)\" = \"$(printf '%s\\n.' \"$p\")\" ] || {{ echo \"Cannot read $p\" >&2; exit 1; }}; "));
    }
    connection.shell(&as_user(&checks, root))?;
    let single = if !root && selected.len() == 1 {
        let script = format!(
            "p={}; if [ -f \"$p\" ]; then stat -c '%s %Y %y' \"$p\"; fi",
            quote(&selected[0])
        );
        let reply = String::from_utf8(connection.shell(&script)?).map_err(io::Error::other)?;
        if reply.trim().is_empty() {
            None
        } else {
            Some(Stamp::android_stat(&reply)?)
        }
    } else {
        None
    };
    let method = match requested {
        Method::Auto if single.is_some_and(|(bytes, _)| direct_candidate(paths[0], bytes)) => {
            Method::Direct
        }
        Method::Auto => Method::Tar,
        method => method,
    };
    if method == Method::Tar {
        connection.shell(&as_user("tar --help >/dev/null", root))?;
    } else if single.is_none() {
        return Err(invalid(
            "Direct backup requires one regular file in shared storage. Use TAR stream for folders and rooted access.",
        ));
    }
    let mut ordered = paths.clone();
    ordered.sort_unstable();
    let request = serde_json::to_vec(&(
        connection.device.serial.as_str(),
        base,
        &ordered,
        method.label(),
    ))?;
    let request = format!("{:x}", Sha256::digest(&request));
    let previous = if resume {
        find_checkpoint(destination, &request)?
    } else {
        None
    };
    let (mut snapshot, completed) = Snapshot::allocate(destination, request)?;
    let result = (|| {
        snapshot.manifest(method, false, false)?;
        if let Some((folder, manifest)) = previous {
            connection.phase("Checking previous backup files", None);
            recover_files(connection, &mut snapshot, &folder, &manifest, &paths)?;
        }
        let reused = snapshot.entries.len();
        let total = if reused > 0 {
            None
        } else {
            single.map(|(bytes, _)| bytes).or(estimate)
        };
        connection.phase(
            if method == Method::Direct {
                "Direct ADB backup"
            } else {
                "Backing up"
            },
            total,
        );
        match method {
            Method::Tar if reused > 0 => {
                stream_remaining(connection, &mut snapshot, base, root, &paths)?
            }
            Method::Tar => stream(connection, &mut snapshot, base, root, &paths)?,
            Method::Direct if reused == 0 => {
                let (bytes, stamp) = single.expect("validated direct file");
                direct(
                    connection,
                    &mut snapshot,
                    paths[0],
                    &selected[0],
                    bytes,
                    stamp,
                )?;
            }
            Method::Direct => (),
            Method::Auto => unreachable!(),
        }
        let source_verified = verify_source || reused > 0;
        complete(connection, &mut snapshot, base, root, source_verified)?;
        connection.phase("Reading available media dates", None);
        collect_media_dates(connection, &mut snapshot.entries)?;
        snapshot.manifest(method, true, source_verified)?;
        fs::rename(&snapshot.stage, &completed)?;
        Ok(format!(
            "Backup verified · {reused} file(s) reused · {}",
            completed.display()
        ))
    })();
    result.map_err(|error: io::Error| {
        let _ = snapshot.manifest(method, false, false);
        io::Error::new(
            error.kind(),
            format!("{error} Incomplete backup: {}", snapshot.stage.display()),
        )
    })
}

fn stream(
    connection: &mut Transfer<'_>,
    snapshot: &mut Snapshot,
    base: &str,
    root: bool,
    paths: &[&str],
) -> io::Result<()> {
    let selected = paths
        .iter()
        .map(|path| quote(&format!("./{path}")))
        .collect::<Vec<_>>()
        .join(" ");
    let script = as_user(&format!("tar -cf - -C {} {selected}", quote(base)), root);
    connection.command(
        &["shell", "-T", &script],
        false,
        |connection, _, input, activity, started| {
            extract_archive(input, snapshot, paths, |size| {
                connection.check()?;
                note(activity, started);
                connection.advance(size);
                Ok(())
            })
        },
    )
}

fn find_checkpoint(
    destination: &Path,
    request: &str,
) -> io::Result<Option<(PathBuf, serde_json::Value)>> {
    let root = destination.canonicalize()?;
    let mut folders =
        fs::read_dir(root)?
            .filter_map(Result::ok)
            .filter(|entry| {
                entry.file_name().to_str().is_some_and(|name| {
                    name.starts_with("Fenrir-") && name.ends_with(".incomplete")
                }) && entry
                    .file_type()
                    .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
            })
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
    folders.sort_unstable();
    for folder in folders.into_iter().rev() {
        let path = folder.join("fenrir-manifest.json");
        let Ok(attributes) = path.symlink_metadata() else {
            continue;
        };
        if !attributes.is_file()
            || attributes.file_type().is_symlink()
            || attributes.len() > 64 * 1024 * 1024
        {
            continue;
        }
        let Ok(file) = File::open(path) else {
            continue;
        };
        let Ok(manifest) =
            serde_json::from_reader::<_, serde_json::Value>(io::BufReader::new(file))
        else {
            continue;
        };
        if manifest["request"].as_str() == Some(request)
            && manifest["version"].as_u64() == Some(1)
            && manifest["entries"]
                .as_array()
                .is_some_and(|entries| !entries.is_empty())
        {
            return Ok(Some((folder, manifest)));
        }
    }
    Ok(None)
}

fn recover_files(
    connection: &mut Transfer<'_>,
    snapshot: &mut Snapshot,
    previous: &Path,
    manifest: &serde_json::Value,
    selected: &[&str],
) -> io::Result<()> {
    let folder = previous.join("files").canonicalize()?;
    if !folder.starts_with(previous.canonicalize()?) {
        return Err(invalid(
            "Previous snapshot contents redirect outside the checkpoint.",
        ));
    }
    let mut buffer = vec![0; BUFFER];
    let entries = manifest["entries"]
        .as_array()
        .ok_or_else(|| invalid("Checkpoint entries are missing."))?;
    for record in entries {
        connection.check()?;
        if record["kind"].as_str() != Some("file") {
            continue;
        }
        let path = relative(
            record["path"]
                .as_str()
                .ok_or_else(|| invalid("Checkpoint source path is missing."))?,
        )?;
        if !selected.iter().any(|selection| belongs(path, selection))
            || snapshot.seen.contains(path)
        {
            return Err(invalid(
                "Checkpoint paths overlap or are outside the selection.",
            ));
        }
        let stored = relative(
            record["stored_path"]
                .as_str()
                .ok_or_else(|| invalid("Checkpoint file path is missing."))?,
        )?;
        if !stored.split('/').all(windows_name_or_mapping) {
            return Err(invalid("Unsafe Windows path in checkpoint."));
        }
        let saved = folder.join(stored);
        let bytes = record["bytes"]
            .as_u64()
            .ok_or_else(|| invalid("Missing checkpoint size."))?;
        let expected = record["sha256"]
            .as_str()
            .ok_or_else(|| invalid("Missing checkpoint digest."))?;
        let Ok(meta) = saved.symlink_metadata() else {
            continue;
        };
        if !meta.is_file()
            || meta.file_type().is_symlink()
            || meta.len() != bytes
            || !saved.canonicalize()?.starts_with(&folder)
        {
            continue;
        }
        let seconds = record["modified_seconds"]
            .as_i64()
            .ok_or_else(|| invalid("Missing checkpoint timestamp."))?;
        let nanos = record["modified_nanoseconds"]
            .as_u64()
            .filter(|value| *value < 1_000_000_000)
            .ok_or_else(|| invalid("Invalid checkpoint timestamp."))? as u32;
        let stamp = Stamp {
            seconds,
            nanos,
            precision: if record["modified_precision"].as_str() == Some("fractional") {
                "fractional"
            } else {
                "seconds"
            },
        };
        let stored = snapshot.mapped(path);
        let target = snapshot.target(&stored);
        ensure_space(&snapshot.stage, bytes)?;
        fs::create_dir_all(target.parent().expect("staged file parent"))?;
        let mut file = File::create_new(&target)?;
        let (written, actual) =
            hash_copy(&mut File::open(saved)?, &mut file, &mut buffer, |size| {
                connection.check()?;
                connection.advance(size);
                Ok(())
            })?;
        if written != bytes || actual != expected {
            drop(file);
            fs::remove_file(&target)?;
            continue;
        }
        snapshot.seen.insert(path.into());
        snapshot.entries.push(Entry {
            original: path.into(),
            stored,
            bytes,
            stamp,
            digest: Some(actual),
            dates: None,
        });
    }
    Ok(())
}

fn stream_remaining(
    connection: &mut Transfer<'_>,
    snapshot: &mut Snapshot,
    base: &str,
    root: bool,
    paths: &[&str],
) -> io::Result<()> {
    let selected = paths
        .iter()
        .map(|path| quote(&format!("./{path}")))
        .collect::<Vec<_>>()
        .join(" ");
    let listing = as_user(
        &format!("cd {} && find {selected} -print0", quote(base)),
        root,
    );
    let remaining = connection.command(
        &["shell", "-T", &listing],
        false,
        |connection, _, output, activity, started| {
            const INVENTORY_LIMIT: usize = 64 * 1024 * 1024;
            let mut inventory = Vec::new();
            let mut chunk = vec![0; BUFFER];
            loop {
                connection.check()?;
                let bytes = output.read(&mut chunk)?;
                if bytes == 0 {
                    break;
                }
                note(activity, started);
                inventory.extend_from_slice(&chunk[..bytes]);
                if inventory.len() > INVENTORY_LIMIT {
                    return Err(invalid(
                        "Android inventory exceeds the resume limit. Select smaller groups.",
                    ));
                }
            }
            remaining_names(&inventory, paths, &snapshot.seen)
        },
    )?;
    if remaining.is_empty() {
        return Ok(());
    }
    let expected = snapshot
        .seen
        .len()
        .saturating_add(remaining.iter().filter(|byte| **byte == 0).count());
    let script = as_user(
        &format!("tar --null --no-recursion -cf - -C {} -T -", quote(base)),
        root,
    );
    connection.command(
        &["shell", "-T", &script],
        true,
        |connection, input, output, activity, started| {
            std::thread::scope(|threads| {
                let mut stdin = input.expect("ADB TAR list input pipe");
                let send = threads.spawn(move || stdin.write_all(&remaining));
                let result = extract_archive(output, snapshot, paths, |size| {
                    connection.check()?;
                    note(activity, started);
                    connection.advance(size);
                    Ok(())
                });
                if result.is_err() {
                    activity.store(u64::MAX, std::sync::atomic::Ordering::Relaxed);
                }
                let sent = send.join().expect("ADB TAR inventory writer");
                result.and(sent)?;
                if snapshot.seen.len() != expected {
                    return Err(invalid(
                        "The resumed TAR did not match the Android inventory.",
                    ));
                }
                Ok(())
            })
        },
    )
}

fn remaining_names(
    inventory: &[u8],
    selected: &[&str],
    completed: &HashSet<String>,
) -> io::Result<Vec<u8>> {
    let inventory = std::str::from_utf8(inventory).map_err(io::Error::other)?;
    if !inventory.ends_with('\0') {
        return Err(invalid("Android returned an incomplete inventory."));
    }
    let mut names = Vec::new();
    for name in inventory.split_terminator('\0') {
        let path = relative(
            name.strip_prefix("./")
                .ok_or_else(|| invalid("Android listed an unexpected path."))?,
        )?;
        if !selected.iter().any(|root| belongs(path, root)) {
            return Err(invalid("Android listed an item outside the selection."));
        }
        if !completed.contains(path) {
            names.extend_from_slice(name.as_bytes());
            names.push(0);
        }
    }
    Ok(names)
}

fn extract_archive(
    input: impl io::Read,
    snapshot: &mut Snapshot,
    paths: &[&str],
    mut advance: impl FnMut(usize) -> io::Result<()>,
) -> io::Result<()> {
    let mut archive = tar::Archive::new(io::BufReader::with_capacity(BUFFER, input));
    let mut buffer = vec![0; BUFFER];
    for entry in archive.entries()? {
        advance(0)?;
        let mut entry = entry?;
        let raw_path = entry.path_bytes();
        let name = std::str::from_utf8(&raw_path)
            .map_err(|_| invalid("TAR returned a filename that is not UTF-8."))?;
        let name = name
            .strip_prefix("./")
            .unwrap_or(name)
            .trim_end_matches('/');
        relative(name)?;
        if !paths.iter().any(|path| belongs(name, path)) || !snapshot.seen.insert(name.to_string())
        {
            return Err(invalid(
                "TAR contains a duplicate or an entry outside the selection.",
            ));
        }
        let name = name.to_string();
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            return Err(io::Error::other(format!(
                "Unsupported link or special file: {name}"
            )));
        }
        let mut stamp =
            Stamp::seconds(i64::try_from(entry.header().mtime()?).map_err(io::Error::other)?);
        if let Some(extensions) = entry.pax_extensions()? {
            for extension in extensions {
                let extension = extension?;
                if extension.key_bytes() == b"mtime" {
                    stamp = Stamp::parse(extension.value().map_err(io::Error::other)?)?;
                }
            }
        }
        let stored = snapshot.mapped(&name);
        let target = snapshot.target(&stored);
        let bytes = entry.size();
        let digest = if kind.is_dir() {
            fs::create_dir_all(&target)?;
            None
        } else {
            ensure_space(&snapshot.stage, bytes)?;
            fs::create_dir_all(target.parent().expect("staged file parent"))?;
            let mut file = File::create_new(&target)?;
            let (written, digest) = hash_copy(&mut entry, &mut file, &mut buffer, &mut advance)?;
            if written != bytes {
                return Err(invalid("TAR entry ended before the declared size."));
            }
            stamp.apply(&file)?;
            Some(digest)
        };
        snapshot.entries.push(Entry {
            original: name,
            stored,
            bytes,
            stamp,
            digest,
            dates: None,
        });
        if snapshot.entries.len().is_multiple_of(1024) {
            snapshot.manifest(Method::Tar, false, false)?;
        }
    }
    io::copy(&mut archive.into_inner(), &mut io::sink())?;
    if !paths.iter().all(|path| snapshot.seen.contains(*path)) {
        return Err(invalid(
            "TAR ended before all selected items were received.",
        ));
    }
    Ok(())
}

fn direct(
    connection: &mut Transfer<'_>,
    snapshot: &mut Snapshot,
    name: &str,
    source: &str,
    bytes: u64,
    stamp: Stamp,
) -> io::Result<()> {
    ensure_space(&snapshot.stage, bytes)?;
    let stored = snapshot.mapped(name);
    let target = snapshot.target(&stored);
    fs::create_dir_all(target.parent().expect("staged file parent"))?;
    let path = target
        .to_str()
        .ok_or_else(|| invalid("The Windows destination is not Unicode."))?;
    connection.sync_file(&["pull", "-Z", source, path], bytes)?;
    connection.phase("Hashing downloaded file", Some(bytes));
    let mut file = File::options().read(true).write(true).open(&target)?;
    let (actual, digest) = hash_copy(&mut file, &mut io::sink(), &mut vec![0; BUFFER], |size| {
        connection.check()?;
        connection.advance(size);
        Ok(())
    })?;
    if actual != bytes {
        return Err(invalid(
            "The direct backup byte count differs from the source.",
        ));
    }
    stamp.apply(&file)?;
    snapshot.entries.push(Entry {
        original: name.into(),
        stored,
        bytes,
        stamp,
        digest: Some(digest),
        dates: None,
    });
    Ok(())
}

fn complete(
    connection: &mut Transfer<'_>,
    snapshot: &mut Snapshot,
    base: &str,
    root: bool,
    source: bool,
) -> io::Result<()> {
    connection.phase(
        "Verifying backup",
        Some(snapshot.entries.iter().map(|entry| entry.bytes).sum()),
    );
    let mut buffer = vec![0; BUFFER];
    let mut source_checks = String::new();
    let mut start = 0;
    let directory = snapshot.stage.join("files");
    for index in 0..snapshot.entries.len() {
        let entry = &snapshot.entries[index];
        connection.check()?;
        if let Some(expected) = &entry.digest {
            let mut file = File::open(directory.join(&entry.stored))?;
            let (_, actual) = hash_copy(&mut file, &mut io::sink(), &mut buffer, |size| {
                connection.check()?;
                connection.advance(size);
                Ok(())
            })?;
            if &actual != expected {
                return Err(io::Error::other(format!(
                    "Windows verification failed: {}",
                    entry.original
                )));
            }
            if source {
                let path = quote(&format!("{base}/{}", entry.original));
                source_checks.push_str(&format!(
                    "p={path}; [ ! -L \"$p\" ] && [ -f \"$p\" ] || exit 1; "
                ));
                source_checks.push_str(&format!("h=$(sha256sum < \"$p\") && [ \"${{h%% *}}\" = {expected} ] || {{ echo \"Source hash differs: $p\" >&2; exit 1; }}; "));
            }
        }
        let path = quote(&format!("{base}/{}", entry.original));
        let kind = if entry.digest.is_some() { "-f" } else { "-d" };
        source_checks.push_str(&format!("p={path}; [ ! -L \"$p\" ] && [ {kind} \"$p\" ] && stat -c '%s %Y %y' \"$p\" || {{ echo \"Source changed or became inaccessible: $p\" >&2; exit 1; }}; "));
        if source_checks.len() >= 3500 {
            collect_times(
                connection,
                root,
                &source_checks,
                &mut snapshot.entries[start..=index],
            )?;
            start = index + 1;
            source_checks.clear();
        }
    }
    if !source_checks.is_empty() {
        collect_times(
            connection,
            root,
            &source_checks,
            &mut snapshot.entries[start..],
        )?;
    }
    for entry in snapshot
        .entries
        .iter()
        .filter(|entry| entry.digest.is_some())
    {
        let file = File::options()
            .write(true)
            .open(directory.join(&entry.stored))?;
        entry.stamp.apply(&file)?;
    }
    let mut directories = snapshot
        .entries
        .iter()
        .filter(|entry| entry.digest.is_none())
        .collect::<Vec<_>>();
    directories.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.original.len()));
    for entry in directories {
        let path = snapshot.target(&entry.stored);
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            File::options()
                .access_mode(0x100)
                .custom_flags(0x02000000)
                .open(path)?
        };
        #[cfg(not(windows))]
        let file = File::open(path)?;
        entry.stamp.apply(&file)?;
    }
    connection.check()
}

fn collect_times(
    connection: &mut Transfer<'_>,
    root: bool,
    script: &str,
    entries: &mut [Entry],
) -> io::Result<()> {
    let response = connection.shell(&as_user(script, root))?;
    let response = std::str::from_utf8(&response).map_err(io::Error::other)?;
    let mut lines = response.lines();
    for entry in entries {
        let (bytes, stamp) = Stamp::android_stat(
            lines
                .next()
                .ok_or_else(|| invalid("Android returned incomplete metadata."))?,
        )?;
        if entry.stamp.seconds != stamp.seconds
            || (entry.digest.is_some() && entry.bytes != bytes)
            || (entry.stamp.precision == "fractional"
                && stamp.precision == "fractional"
                && entry.stamp.nanos != stamp.nanos)
        {
            return Err(io::Error::other(format!(
                "Source changed during backup: {}",
                entry.original
            )));
        }
        if stamp.precision == "fractional" {
            entry.stamp = stamp;
        }
    }
    if lines.next().is_some() {
        return Err(invalid("Android returned unexpected metadata."));
    }
    Ok(())
}

fn ensure_space(path: &Path, bytes: u64) -> io::Result<()> {
    if disk_space(path).is_some_and(|free| free < bytes) {
        return Err(io::Error::other(
            "The Windows destination has insufficient free space.",
        ));
    }
    Ok(())
}

fn collect_media_dates(connection: &mut Transfer<'_>, entries: &mut [Entry]) -> io::Result<()> {
    let media = [
        "jpg", "jpeg", "png", "heic", "heif", "webp", "dng", "gif", "mp4", "mov", "mkv", "3gp",
        "webm", "avi", "mp3", "m4a", "wav", "flac",
    ];
    let pending = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            entry.digest.is_some()
                && !entry.original.contains(['\r', '\n'])
                && entry
                    .original
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| media.iter().any(|item| ext.eq_ignore_ascii_case(item)))
        })
        .map(|(index, entry)| (format!("{SHARED}/{}", entry.original), index))
        .collect::<Vec<_>>();
    for group in pending.chunks(24) {
        connection.check()?;
        let where_clause = format!(
            "_data IN ({})",
            group
                .iter()
                .map(|(path, _)| format!("'{}'", path.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(",")
        );
        let query = format!(
            "content query --uri content://media/external_primary/file --projection _data:datetaken:date_modified:date_added --where {}",
            quote(&where_clause)
        );
        let Ok(output) = connection.shell(&query) else {
            connection.check()?;
            break;
        };
        for line in String::from_utf8_lossy(&output).lines() {
            if let Some((path, dates)) = parse_media_row(line)
                && let Some((_, index)) = group.iter().find(|(requested, _)| requested == path)
            {
                entries[*index].dates = Some(dates);
            }
        }
    }
    connection.check()
}

fn parse_media_row(line: &str) -> Option<(&str, [Option<i64>; 3])> {
    let (_, values) = line.strip_prefix("Row: ")?.split_once(" _data=")?;
    let (values, added) = values.rsplit_once(", date_added=")?;
    let (values, modified) = values.rsplit_once(", date_modified=")?;
    let (path, taken) = values.rsplit_once(", datetaken=")?;
    let positive = |value: &str| value.parse::<i64>().ok().filter(|number| *number > 0);
    Some((path, [positive(taken), positive(modified), positive(added)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_dates_handle_commas_in_filenames_and_unavailable_fields() {
        let (path, dates) = parse_media_row("Row: 1 _data=/storage/emulated/0/DCIM/a, b.jpg, datetaken=1000, date_modified=2, date_added=NULL").unwrap();
        assert_eq!(path, "/storage/emulated/0/DCIM/a, b.jpg");
        assert_eq!(dates, [Some(1000), Some(2), None]);
        assert!(parse_media_row("No result found.").is_none());
    }

    struct TestFolder(PathBuf);

    impl TestFolder {
        fn new() -> Self {
            let id = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("fenrir-transfer-test-{}-{id}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture_entry(
        tar: &mut tar::Builder<Vec<u8>>,
        name: &str,
        kind: tar::EntryType,
        bytes: &[u8],
    ) {
        let mut header = tar::Header::new_gnu();
        header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(kind);
        header.set_size(bytes.len() as u64);
        header.set_mtime(1_735_689_600);
        header.set_cksum();
        tar.append(&header, bytes).unwrap();
    }

    #[test]
    fn streams_hidden_unicode_case_collisions_empty_dirs_and_thousands_of_files() {
        let working = TestFolder::new();
        let (mut snapshot, final_path) = Snapshot::allocate(&working.0, "fixture".into()).unwrap();
        let mut tar = tar::Builder::new(Vec::new());
        for name in ["./DCIM/", "./DCIM/empty/"] {
            fixture_entry(&mut tar, name, tar::EntryType::Directory, b"");
        }
        for name in [
            "./DCIM/.hidden",
            "./DCIM/照片.jpg",
            "./DCIM/Case",
            "./DCIM/case",
            "./DCIM/CON",
            "./DCIM/a\\b",
        ] {
            fixture_entry(&mut tar, name, tar::EntryType::Regular, b"fixture\0bytes");
        }
        for i in 0..2048 {
            fixture_entry(
                &mut tar,
                &format!("./DCIM/{i}.bin"),
                tar::EntryType::Regular,
                b"ok",
            );
        }
        let bytes = tar.into_inner().unwrap();
        extract_archive(bytes.as_slice(), &mut snapshot, &["DCIM"], |_| Ok(())).unwrap();
        assert_eq!(snapshot.entries.len(), 2056);
        assert!(snapshot.stage.join("files/DCIM/empty").is_dir());
        assert!(
            snapshot
                .entries
                .iter()
                .any(|entry| entry.original == "DCIM/a\\b" && entry.stored.contains("~fenrir~"))
        );
        assert!(
            snapshot
                .entries
                .iter()
                .any(|entry| entry.original == "DCIM/case" && entry.stored.contains("~fenrir~"))
        );
        let file = snapshot.stage.join("files/DCIM/照片.jpg");
        assert_eq!(fs::read(&file).unwrap(), b"fixture\0bytes");
        assert_eq!(
            fs::metadata(file).unwrap().modified().unwrap(),
            UNIX_EPOCH + Duration::from_secs(1_735_689_600)
        );
        assert!(!final_path.exists());
    }

    #[test]
    fn rejects_links_traversal_truncated_data_and_cancellation() {
        let working = TestFolder::new();
        for (name, kind, truncate, cancel) in [
            ("./DCIM/escape", tar::EntryType::Symlink, false, false),
            ("./DCIM/../escape", tar::EntryType::Regular, false, false),
            ("./DCIM/image", tar::EntryType::Regular, true, false),
            ("./DCIM/image", tar::EntryType::Regular, false, true),
        ] {
            let case = working.0.join(format!(
                "case-{kind:?}-{truncate}-{cancel}-{}",
                if name.contains("..") { 1 } else { 0 }
            ));
            fs::create_dir(&case).unwrap();
            let (mut snapshot, final_path) = Snapshot::allocate(&case, "fixture".into()).unwrap();
            let mut tar = tar::Builder::new(Vec::new());
            fixture_entry(&mut tar, "DCIM/", tar::EntryType::Directory, b"");
            fixture_entry(&mut tar, name, kind, &[1; 1024]);
            let mut bytes = tar.into_inner().unwrap();
            if truncate {
                bytes.truncate(1280);
            }
            let result = extract_archive(bytes.as_slice(), &mut snapshot, &["DCIM"], |_| {
                if cancel {
                    Err(io::Error::new(io::ErrorKind::Interrupted, "test cancel"))
                } else {
                    Ok(())
                }
            });
            assert!(result.is_err());
            assert!(!final_path.exists());
            assert!(!case.join("escape").exists());
        }
    }

    #[test]
    fn preserves_regular_names_and_maps_windows_collisions() {
        let mut snapshot = Snapshot {
            stage: PathBuf::new(),
            request: String::new(),
            paths: HashMap::new(),
            entries: Vec::new(),
            seen: HashSet::new(),
        };
        assert_eq!(snapshot.mapped("照片/.hidden"), "照片/.hidden");
        assert_eq!(snapshot.mapped("DCIM/Shot.JPG"), "DCIM/Shot.JPG");
        let other = snapshot.mapped("dcim/shot.jpg");
        assert!(other.starts_with("~fenrir~"));
        assert_eq!(snapshot.mapped("dcim/shot.jpg"), other);
        for path in [
            "aux.png",
            "foo.",
            "tmp\\dir",
            "LPT².txt",
            "a:b",
            "~Fenrir~x",
        ] {
            assert!(snapshot.mapped(path).starts_with("~fenrir~"));
        }
    }

    #[test]
    fn a_resume_inventory_excludes_only_known_files() {
        let done = HashSet::from(["DCIM/a.zip".into()]);
        let remaining =
            remaining_names(b"./DCIM\0./DCIM/a.zip\0./DCIM/b\nfile\0", &["DCIM"], &done).unwrap();
        assert_eq!(remaining, b"./DCIM\0./DCIM/b\nfile\0");
        assert!(remaining_names(b"./DCIM\0./elsewhere\0", &["DCIM"], &done).is_err());
        assert!(remaining_names(b"./DCIM/partial", &["DCIM"], &done).is_err());
    }

    #[test]
    fn fractional_times_round_trip() {
        let stamp = Stamp::parse("-1.250").unwrap();
        assert_eq!(stamp.seconds, -2);
        assert_eq!(stamp.nanos, 750_000_000);
        assert_eq!(
            UNIX_EPOCH.duration_since(stamp.time().unwrap()).unwrap(),
            Duration::from_millis(1250)
        );
    }

    #[test]
    fn android_stat_distinguishes_fractional_and_second_precision() {
        let (bytes, stamp) =
            Stamp::android_stat("12 101 1970-01-01 00:01:41.123456789 +0000").unwrap();
        assert_eq!(
            (bytes, stamp.seconds, stamp.nanos, stamp.precision),
            (12, 101, 123_456_789, "fractional")
        );
        let (_, stamp) = Stamp::android_stat("12 101 1970-01-01 00:01:41 +0000").unwrap();
        assert_eq!(stamp.precision, "seconds");
    }
}

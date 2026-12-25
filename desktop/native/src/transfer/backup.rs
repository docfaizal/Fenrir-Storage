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
use std::io::{self, Write};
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
        file.set_times(FileTimes::new().set_modified(self.time()?))
    }
}

struct Entry {
    original: String,
    stored: String,
    bytes: u64,
    stamp: Stamp,
    digest: Option<String>,
}

struct Snapshot {
    stage: PathBuf,
    paths: HashMap<(String, String), String>,
    entries: Vec<Entry>,
    seen: HashSet<String>,
}

impl Snapshot {
    fn allocate(destination: &Path) -> io::Result<(Self, PathBuf)> {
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
        let mut file = File::create(self.stage.join("fenrir-manifest.json"))?;
        serde_json::to_writer(
            &mut file,
            &json!({
                "version": 1,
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
                    "media_store_dates": null,
                })).collect::<Vec<_>>(),
            }),
        )?;
        file.flush()?;
        file.sync_all()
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

pub(super) fn run(
    connection: &mut Transfer<'_>,
    root: bool,
    selected: &[String],
    destination: &Path,
    requested: Method,
    verify_source: bool,
) -> io::Result<String> {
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
            "p={}; if [ -f \"$p\" ]; then stat -c '%s %Y' \"$p\"; fi",
            quote(&selected[0])
        );
        let reply = String::from_utf8(connection.shell(&script)?).map_err(io::Error::other)?;
        reply
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .and_then(|size| {
                Some((
                    size,
                    Stamp::seconds(reply.split_whitespace().nth(1)?.parse().ok()?),
                ))
            })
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
    let (mut snapshot, completed) = Snapshot::allocate(destination)?;
    let result = (|| {
        snapshot.manifest(method, false, false)?;
        connection.phase("Backing up", single.map(|(bytes, _)| bytes));
        match method {
            Method::Tar => stream(connection, &mut snapshot, base, root, &paths)?,
            Method::Direct => {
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
            Method::Auto => unreachable!(),
        }
        complete(connection, &mut snapshot, base, root, verify_source)?;
        snapshot.manifest(method, true, verify_source)?;
        fs::rename(&snapshot.stage, &completed)?;
        Ok(format!("Backup verified · {}", completed.display()))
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
            let mut archive = tar::Archive::new(io::BufReader::with_capacity(BUFFER, input));
            let mut buffer = vec![0; BUFFER];
            for entry in archive.entries()? {
                note(activity, started);
                let mut entry = entry?;
                let raw_path = entry.path_bytes();
                let name = std::str::from_utf8(&raw_path)
                    .map_err(|_| invalid("TAR returned a filename that is not UTF-8."))?;
                let name = name
                    .strip_prefix("./")
                    .unwrap_or(name)
                    .trim_end_matches('/');
                relative(name)?;
                if !paths.iter().any(|path| belongs(name, path))
                    || !snapshot.seen.insert(name.to_string())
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
                let mut stamp = Stamp::seconds(
                    i64::try_from(entry.header().mtime()?).map_err(io::Error::other)?,
                );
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
                    let (written, digest) =
                        hash_copy(&mut entry, &mut file, &mut buffer, |size| {
                            connection.check()?;
                            note(activity, started);
                            connection.advance(size);
                            Ok(())
                        })?;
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
                });
            }
            io::copy(&mut archive.into_inner(), &mut io::sink())?;
            if !paths.iter().all(|path| snapshot.seen.contains(*path)) {
                return Err(invalid(
                    "TAR ended before all selected items were received.",
                ));
            }
            Ok(())
        },
    )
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
    connection.command(
        &["pull", "-Z", source, path],
        false,
        |_, _, output, _, _| io::copy(output, &mut io::sink()).map(|_| ()),
    )?;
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
    for entry in &snapshot.entries {
        connection.check()?;
        if let Some(expected) = &entry.digest {
            let mut file = File::open(snapshot.target(&entry.stored))?;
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
            let path = quote(&format!("{base}/{}", entry.original));
            let metadata = format!("{} {}", entry.bytes, entry.stamp.seconds);
            source_checks.push_str(&format!("p={path}; [ ! -L \"$p\" ] && [ -f \"$p\" ] && [ \"$(stat -c '%s %Y' \"$p\")\" = {} ] || {{ echo \"Source changed or became inaccessible: $p\" >&2; exit 1; }}; ", quote(&metadata)));
            if source {
                source_checks.push_str(&format!("h=$(sha256sum < \"$p\") && [ \"${{h%% *}}\" = {expected} ] || {{ echo \"Source hash differs: $p\" >&2; exit 1; }}; "));
            }
            if source_checks.len() >= 3500 {
                connection.shell(&as_user(&source_checks, root))?;
                source_checks.clear();
            }
        }
    }
    if !source_checks.is_empty() {
        connection.shell(&as_user(&source_checks, root))?;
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

fn ensure_space(path: &Path, bytes: u64) -> io::Result<()> {
    if disk_space(path).is_some_and(|free| free < bytes) {
        return Err(io::Error::other(
            "The Windows destination has insufficient free space.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_regular_names_and_maps_windows_collisions() {
        let mut snapshot = Snapshot {
            stage: PathBuf::new(),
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
    fn fractional_times_round_trip() {
        let stamp = Stamp::parse("-1.250").unwrap();
        assert_eq!(stamp.seconds, -2);
        assert_eq!(stamp.nanos, 750_000_000);
        assert_eq!(
            UNIX_EPOCH.duration_since(stamp.time().unwrap()).unwrap(),
            Duration::from_millis(1250)
        );
    }
}

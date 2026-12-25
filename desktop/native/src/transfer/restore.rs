use super::backup::Stamp;
use super::{
    BUFFER, Conflict, Method, Transfer, belongs, denied, direct_candidate, hash_copy, invalid,
    note, relative, remote_child,
};
use crate::adb::{SHARED, quote};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

struct Item {
    name: String,
    path: PathBuf,
    size: u64,
    directory: bool,
    stamp: Stamp,
    keep_directory_time: bool,
    digest: Option<String>,
    skip: bool,
}

pub(super) fn run(
    session: &mut Transfer<'_>,
    root: &Path,
    selection: &[PathBuf],
    destination: &str,
    requested: Method,
    conflict: Conflict,
) -> io::Result<String> {
    if selection.is_empty() {
        return Err(invalid("Select Windows files or folders first."));
    }
    if destination != SHARED {
        remote_child(SHARED, destination)?;
    }
    allowed(destination)?;
    session.phase("Planning restore", None);
    let mut plan = collect(session, root, selection)?;
    let total = plan
        .iter()
        .filter(|item| !item.directory)
        .try_fold(0u64, |bytes, item| {
            bytes
                .checked_add(item.size)
                .ok_or_else(|| invalid("Selection size is too large."))
        })?;
    for item in &plan {
        allowed(&format!("{destination}/{}", item.name))?;
    }
    let single = plan.len() == 1 && !plan[0].directory;
    let method = match requested {
        Method::Auto if single && direct_candidate(&plan[0].name, plan[0].size) => Method::Direct,
        Method::Auto => Method::Tar,
        method => method,
    };
    if method == Method::Direct && !single {
        return Err(invalid(
            "Direct restore requires one regular file. Use TAR stream for folders.",
        ));
    }
    let folder = quote(destination);
    let check = format!(
        "p={folder}; [ -d \"$p\" ] && [ -w \"$p\" ] && [ \"$(realpath \"$p\" && printf .)\" = \"$(printf '%s\\n.' \"$p\")\" ] || {{ echo 'Android destination is inaccessible or redirects elsewhere.' >&2; exit 1; }}; df -Pk \"$p\"; "
    );
    let free = session.shell(&check)?;
    let free = String::from_utf8_lossy(&free);
    let available = free
        .lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().nth(3))
        .and_then(|count| count.parse::<u64>().ok())
        .and_then(|count| count.checked_mul(1024));
    preflight(session, &mut plan, destination, conflict)?;
    let skipped: u64 = plan
        .iter()
        .filter(|item| item.skip)
        .map(|item| item.size)
        .sum();
    if available.is_some_and(|free| free < total.saturating_sub(skipped)) {
        return Err(io::Error::other(
            "The Android destination has insufficient free space for staging.",
        ));
    }
    let reply = session.shell(&format!("umask 077; mktemp -d {}/.fenrir-XXXXXXXX", folder))?;
    let stage = String::from_utf8(reply).map_err(io::Error::other)?;
    let stage = stage
        .strip_suffix('\n')
        .ok_or_else(|| invalid("Invalid Android staging reply."))?;
    let prefix = format!("{destination}/.fenrir-");
    if !stage.strip_prefix(&prefix).is_some_and(|suffix| {
        suffix.len() == 8 && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
    }) {
        return Err(invalid("Android created an unexpected staging path."));
    }
    session.shell(&format!(
        "umask 077; : > {}",
        quote(&format!("{stage}/.nomedia"))
    ))?;
    let result: io::Result<String> = (|| {
        session.phase("Restoring", Some(total.saturating_sub(skipped)));
        match method {
            Method::Tar => stream(session, &mut plan, stage)?,
            Method::Direct => {
                if !plan[0].skip {
                    direct(session, &mut plan[0], stage)?;
                }
            }
            Method::Auto => unreachable!(),
        }
        session.phase("Verifying staged data", None);
        let rounded = verify_and_publish(session, &plan, stage, destination, conflict)?;
        Ok(format!(
            "Restore verified · {} item(s), {} file(s) resumed, {} timestamp(s) limited to seconds",
            plan.len(),
            plan.iter().filter(|item| item.skip).count(),
            rounded
        ))
    })();
    match result {
        Ok(message) => {
            if session.shell(&format!("rm -r -- {}", quote(stage))).is_ok() {
                Ok(message)
            } else {
                Ok(format!("{message}. Unremoved stage: {stage}"))
            }
        }
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!(
                "{error} The restore may be incomplete. Staging: {stage}. Use Resume matching files to retry."
            ),
        )),
    }
}

fn allowed(path: &str) -> io::Result<()> {
    let path = path.to_ascii_lowercase();
    if belongs(&path, "/storage/emulated/0/android/data") {
        return Err(denied(
            "Android/data requires a separate app-aware restore; Fenrir will not write it as root.",
        ));
    }
    if belongs(&path, "/storage/emulated/0/android/obb") {
        return Err(denied(
            "Android/obb requires a separate app-aware restore; Fenrir will not write it as root.",
        ));
    }
    Ok(())
}

fn collect(session: &Transfer<'_>, root: &Path, selection: &[PathBuf]) -> io::Result<Vec<Item>> {
    let mut plan = Vec::new();
    let mut pending = Vec::new();
    for path in selection.iter().rev() {
        if !path.starts_with(root) {
            return Err(invalid(
                "Selection includes an item outside the current Windows folder.",
            ));
        }
        if let Some((snapshot, selected)) = find_manifest(path)? {
            plan.extend(manifest_items(session, &snapshot, &selected)?);
            continue;
        }
        let name = path.strip_prefix(root).map_err(|_| {
            invalid("Selection includes an item outside the current Windows folder.")
        })?;
        if name.as_os_str().is_empty() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| invalid("Select items inside the Windows directory."))?;
            pending.push((path.clone(), relative(name)?.to_string()));
            continue;
        }
        let name = name
            .components()
            .map(|part| {
                part.as_os_str()
                    .to_str()
                    .ok_or_else(|| invalid("A Windows filename is not Unicode."))
            })
            .collect::<io::Result<Vec<_>>>()?
            .join("/");
        pending.push((path.clone(), relative(&name)?.to_string()));
    }
    let root_canonical = root.canonicalize()?;
    while let Some((path, name)) = pending.pop() {
        session.check()?;
        let metadata = path.symlink_metadata()?;
        if is_link(&metadata)
            || !path.canonicalize()?.starts_with(&root_canonical)
            || !(metadata.is_file() || metadata.is_dir())
        {
            return Err(io::Error::other(format!(
                "Unsupported link, redirected path or special file: {}",
                path.display()
            )));
        }
        let modified = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let mut stamp =
            Stamp::seconds(i64::try_from(modified.as_secs()).map_err(io::Error::other)?);
        stamp.nanos = modified.subsec_nanos();
        if metadata.is_dir() {
            for child in fs::read_dir(&path)? {
                let child = child?;
                let leaf = child.file_name();
                let leaf = leaf
                    .to_str()
                    .ok_or_else(|| invalid("A Windows filename is not Unicode."))?;
                pending.push((child.path(), format!("{name}/{}", relative(leaf)?)));
            }
        }
        plan.push(Item {
            name,
            path,
            size: if metadata.is_file() {
                metadata.len()
            } else {
                0
            },
            directory: metadata.is_dir(),
            stamp,
            keep_directory_time: false,
            digest: None,
            skip: false,
        });
    }
    let mut names = HashSet::new();
    if plan.is_empty() || plan.iter().any(|item| !names.insert(item.name.clone())) {
        return Err(invalid(
            "The selection has no restorable items or contains overlapping paths.",
        ));
    }
    let mut parents = BTreeMap::new();
    for item in &plan {
        let mut name = item.name.as_str();
        while let Some((parent, _)) = name.rsplit_once('/') {
            if !names.contains(parent) {
                parents.entry(parent.to_string()).or_insert_with(|| Item {
                    name: parent.to_string(),
                    path: PathBuf::new(),
                    size: 0,
                    directory: true,
                    stamp: Stamp::seconds(0),
                    keep_directory_time: true,
                    digest: None,
                    skip: false,
                });
            }
            name = parent;
        }
    }
    plan.extend(parents.into_values());
    plan.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(plan)
}

fn find_manifest(path: &Path) -> io::Result<Option<(PathBuf, PathBuf)>> {
    for folder in path.ancestors() {
        let selected = if path == folder {
            PathBuf::new()
        } else if let Ok(path) = path.strip_prefix(folder.join("files")) {
            path.to_path_buf()
        } else {
            continue;
        };
        match folder.join("fenrir-manifest.json").symlink_metadata() {
            Ok(metadata) if metadata.is_file() && !is_link(&metadata) => {
                return Ok(Some((folder.into(), selected)));
            }
            Ok(_) => return Err(invalid("The Fenrir manifest is not a regular file.")),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                continue;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn manifest_items(
    session: &Transfer<'_>,
    snapshot: &Path,
    selected: &Path,
) -> io::Result<Vec<Item>> {
    let file = File::open(snapshot.join("fenrir-manifest.json"))?;
    if file.metadata()?.len() > 64 * 1024 * 1024 {
        return Err(invalid(
            "The selected backup manifest exceeds the supported size.",
        ));
    }
    let manifest: serde_json::Value = serde_json::from_reader(io::BufReader::new(file))?;
    if manifest["version"].as_u64() != Some(1)
        || manifest["status"].as_str() != Some("complete")
        || manifest["destination_verified"].as_bool() != Some(true)
    {
        return Err(invalid(
            "The backup manifest is incomplete, unverified or an unsupported version.",
        ));
    }
    let contents = snapshot.join("files").canonicalize()?;
    if !contents.starts_with(snapshot.canonicalize()?) {
        return Err(invalid(
            "The backup content folder redirects outside the snapshot.",
        ));
    }
    let entries = manifest["entries"]
        .as_array()
        .ok_or_else(|| invalid("The backup manifest has no entries."))?;
    let mut items = Vec::new();
    for record in entries {
        session.check()?;
        let name = relative(
            record["path"]
                .as_str()
                .ok_or_else(|| invalid("Missing Android path in the manifest."))?,
        )?;
        let stored = relative(
            record["stored_path"]
                .as_str()
                .ok_or_else(|| invalid("Missing Windows path in the manifest."))?,
        )?;
        if !stored
            .split('/')
            .all(super::backup::windows_name_or_mapping)
        {
            return Err(invalid("Unsafe Windows path in the manifest."));
        }
        if !Path::new(stored).starts_with(selected) {
            continue;
        }
        let path = contents.join(stored);
        let metadata = path.symlink_metadata()?;
        if is_link(&metadata) || !path.canonicalize()?.starts_with(&contents) {
            return Err(invalid("A manifest entry redirects outside its backup."));
        }
        let bytes = record["bytes"]
            .as_u64()
            .ok_or_else(|| invalid("Missing entry size in the manifest."))?;
        let (directory, digest) = match (record["kind"].as_str(), record["sha256"].as_str()) {
            (Some("directory"), None) if metadata.is_dir() => (true, None),
            (Some("file"), Some(hash))
                if metadata.is_file()
                    && metadata.len() == bytes
                    && hash.len() == 64
                    && hash.bytes().all(|c| c.is_ascii_hexdigit()) =>
            {
                (false, Some(hash.to_ascii_lowercase()))
            }
            _ => {
                return Err(invalid(
                    "A backed-up file or directory does not match its manifest entry.",
                ));
            }
        };
        let mut stamp = Stamp::seconds(
            record["modified_seconds"]
                .as_i64()
                .ok_or_else(|| invalid("Missing timestamp in the manifest."))?,
        );
        stamp.nanos = record["modified_nanoseconds"]
            .as_u64()
            .filter(|nanos| *nanos < 1_000_000_000)
            .ok_or_else(|| invalid("Invalid timestamp precision in the manifest."))?
            as u32;
        items.push(Item {
            name: name.into(),
            path,
            size: bytes,
            directory,
            stamp,
            keep_directory_time: false,
            digest,
            skip: false,
        });
    }
    if items.is_empty() {
        return Err(invalid(
            "The completed manifest does not contain the selected files.",
        ));
    }
    Ok(items)
}

fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

fn preflight(
    session: &mut Transfer<'_>,
    plan: &mut [Item],
    destination: &str,
    conflict: Conflict,
) -> io::Result<()> {
    let mut commands = String::new();
    let mut pending = Vec::new();
    let mut buffer = vec![0; BUFFER];
    for (index, item) in plan.iter_mut().enumerate() {
        session.check()?;
        let path = quote(&format!("{destination}/{}", item.name));
        commands.push_str(&format!("p={path}; if [ -L \"$p\" ]; then echo \"Unsafe destination link: $p\" >&2; exit 1; fi; "));
        if item.directory {
            commands.push_str("if [ -e \"$p\" ] && [ ! -d \"$p\" ]; then echo \"Destination is not a directory: $p\" >&2; exit 1; fi; ");
        } else {
            commands.push_str("if [ -e \"$p\" ]; then [ -f \"$p\" ] || { echo \"Destination is not a regular file: $p\" >&2; exit 1; }; ");
            match conflict {
                Conflict::Stop => {
                    commands.push_str("echo \"File already exists: $p\" >&2; exit 1; ")
                }
                Conflict::Replace => (),
                Conflict::Resume => {
                    let (_, digest) = hash_copy(
                        &mut File::open(&item.path)?,
                        &mut io::sink(),
                        &mut buffer,
                        |_| session.check(),
                    )?;
                    commands.push_str(&format!("h=$(sha256sum < \"$p\") && [ \"${{h%% *}}\" = {digest} ] || {{ echo \"Existing file differs: $p\" >&2; exit 1; }}; printf '%s\\n' {index}; "));
                    store_digest(item, digest)?;
                }
            }
            commands.push_str("fi; ");
        }
        if commands.len() >= 3500 {
            pending.extend(read_indices(session, &commands)?);
            commands.clear();
        }
    }
    if !commands.is_empty() {
        pending.extend(read_indices(session, &commands)?);
    }
    for index in pending {
        let item = plan
            .get_mut(index)
            .ok_or_else(|| invalid("Invalid response during conflict checking."))?;
        if item.directory || item.digest.is_none() {
            return Err(invalid("Invalid resume response."));
        }
        item.skip = true;
    }
    Ok(())
}

fn read_indices(session: &mut Transfer<'_>, script: &str) -> io::Result<Vec<usize>> {
    let reply = session.shell(script)?;
    String::from_utf8_lossy(&reply)
        .lines()
        .map(|line| line.parse().map_err(io::Error::other))
        .collect()
}

fn stream(session: &mut Transfer<'_>, plan: &mut [Item], stage: &str) -> io::Result<()> {
    let options = session.shell(concat!(
        "if head -c 1024 /dev/zero | tar -o --no-same-permissions -tf - >/dev/null 2>&1; then printf safe; ",
        "elif head -c 1024 /dev/zero | tar -o -tf - >/dev/null 2>&1; then printf sanitized; ",
        "else echo 'Android TAR cannot extract while ignoring archive ownership.' >&2; exit 1; fi"
    ))?;
    let modes = if options == b"safe" {
        " --no-same-permissions"
    } else {
        ""
    };
    let script = format!("umask 077; tar -o{modes} -xf - -C {}", quote(stage));
    session.command(
        &["shell", "-T", &script],
        true,
        |session, input, output, activity, started| {
            let input = input.expect("ADB TAR input pipe");
            let mut tar = tar::Builder::new(io::BufWriter::with_capacity(BUFFER, input));
            for item in plan.iter_mut().filter(|item| !item.skip) {
                session.check()?;
                note(activity, started);
                let mut header = tar::Header::new_gnu();
                header.set_size(item.size);
                header.set_uid(0);
                header.set_gid(0);
                header.set_mode(if item.directory { 0o700 } else { 0o600 });
                header.set_mtime(u64::try_from(item.stamp.seconds).unwrap_or_default());
                if item.directory {
                    header.set_entry_type(tar::EntryType::Directory);
                }
                let raw_name = format!("./{}", item.name);
                set_name(&mut tar, &mut header, &raw_name)?;
                header.set_cksum();
                if item.directory {
                    tar.append(&header, io::empty())?;
                } else {
                    let mut file = File::open(&item.path)?.take(item.size);
                    let mut hasher = Sha256::new();
                    let mut read = 0;
                    let mut content = Reader {
                        inner: &mut file,
                        consume: |data: &[u8]| {
                            session.check()?;
                            note(activity, started);
                            hasher.update(data);
                            read += data.len() as u64;
                            session.advance(data.len());
                            Ok(())
                        },
                    };
                    tar.append(&header, &mut content)?;
                    if read != item.size || file.into_inner().metadata()?.len() != item.size {
                        return Err(io::Error::other(format!(
                            "Windows source changed: {}",
                            item.path.display()
                        )));
                    }
                    store_digest(item, format!("{:x}", hasher.finalize()))?;
                }
            }
            tar.into_inner()?.flush()?;
            io::copy(output, &mut io::sink())?;
            Ok(())
        },
    )
}

fn set_name(
    tar: &mut tar::Builder<impl Write>,
    header: &mut tar::Header,
    name: &str,
) -> io::Result<()> {
    if name.len() < 100 {
        header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
    } else {
        let mut long = tar::Header::new_gnu();
        long.set_path("././@LongLink")?;
        long.set_entry_type(tar::EntryType::GNULongName);
        long.set_size(name.len() as u64 + 1);
        long.set_cksum();
        tar.append(&long, name.as_bytes().chain(io::repeat(0).take(1)))?;
        header.set_path("fenrir-entry")?;
    }
    Ok(())
}

struct Reader<R, F> {
    inner: R,
    consume: F,
}

impl<R: Read, F: FnMut(&[u8]) -> io::Result<()>> Read for Reader<R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let bytes = self.inner.read(buffer)?;
        (self.consume)(&buffer[..bytes])?;
        Ok(bytes)
    }
}

fn direct(session: &mut Transfer<'_>, item: &mut Item, stage: &str) -> io::Result<()> {
    session.phase("Hashing Windows source", Some(item.size));
    let (_, hash) = hash_copy(
        &mut File::open(&item.path)?,
        &mut io::sink(),
        &mut vec![0; BUFFER],
        |_| session.check(),
    )?;
    store_digest(item, hash)?;
    let path = item
        .path
        .to_str()
        .ok_or_else(|| invalid("The Windows source is not Unicode."))?;
    let target = format!("{stage}/{}", item.name);
    session.phase("Direct ADB restore", Some(item.size));
    session.sync_file(&["push", "-Z", path, &target], item.size)
}

fn store_digest(item: &mut Item, hash: String) -> io::Result<()> {
    if item
        .digest
        .as_ref()
        .is_some_and(|expected| expected != &hash)
    {
        return Err(io::Error::other(format!(
            "Windows source changed or does not match the manifest: {}",
            item.path.display()
        )));
    }
    item.digest = Some(hash);
    Ok(())
}

fn verify_and_publish(
    session: &mut Transfer<'_>,
    plan: &[Item],
    stage: &str,
    destination: &str,
    conflict: Conflict,
) -> io::Result<usize> {
    let mut commands = String::new();
    for item in plan.iter().filter(|item| !item.directory && !item.skip) {
        let source = quote(&format!("{stage}/{}", item.name));
        let digest = item
            .digest
            .as_deref()
            .ok_or_else(|| invalid("Source hash was not captured."))?;
        commands.push_str(&format!("p={source}; [ -f \"$p\" ] && [ ! -L \"$p\" ] && [ \"$(stat -c %s \"$p\")\" = {} ] && h=$(sha256sum < \"$p\") && [ \"${{h%% *}}\" = {digest} ] || {{ echo \"Staged verification failed: $p\" >&2; exit 1; }}; ", item.size));
        flush(session, &mut commands, false)?;
    }
    flush(session, &mut commands, true)?;
    session.phase("Publishing verified files", None);
    for item in plan {
        let target = format!("{destination}/{}", item.name);
        let parent = target
            .rsplit_once('/')
            .expect("Android target has a parent")
            .0;
        let source = quote(&format!("{stage}/{}", item.name));
        let target = quote(&target);
        let parent = quote(parent);
        commands.push_str(&format!("p={target}; d={parent}; [ -d \"$d\" ] && [ \"$(realpath \"$d\" && printf .)\" = \"$(printf '%s\\n.' \"$d\")\" ] && [ ! -L \"$p\" ] || {{ echo \"Destination parent inaccessible or redirected: $p\" >&2; exit 1; }}; "));
        if item.directory {
            commands.push_str("if [ ! -d \"$p\" ]; then mkdir -- \"$p\" || exit 1; fi; ");
        } else if !item.skip {
            let flags = if conflict == Conflict::Replace {
                "-fT"
            } else {
                "-nT"
            };
            commands.push_str(&format!("s={source}; mv {flags} -- \"$s\" \"$p\" && [ ! -e \"$s\" ] || {{ echo \"Could not publish $p\" >&2; exit 1; }}; "));
        }
        flush(session, &mut commands, false)?;
    }
    flush(session, &mut commands, true)?;
    let mut expected = Vec::new();
    let mut rounded = 0;
    for item in plan.iter().rev().filter(|item| !item.keep_directory_time) {
        let path = quote(&format!("{destination}/{}", item.name));
        let seconds = item.stamp.seconds;
        let touch_seconds = if seconds < 0 && item.stamp.nanos > 0 {
            seconds + 1
        } else {
            seconds
        };
        let mut fractional = item.stamp.nanos;
        if seconds < 0 && fractional > 0 {
            fractional = 1_000_000_000 - fractional;
        }
        let sign = if seconds < 0 && touch_seconds == 0 {
            "-"
        } else {
            ""
        };
        let kind = if item.directory { "-d" } else { "-f" };
        commands.push_str(&format!("p={path}; [ ! -L \"$p\" ] && [ {kind} \"$p\" ] && [ \"$(realpath \"$p\" && printf .)\" = \"$(printf '%s\\n.' \"$p\")\" ] && {{ touch -c -m -d '@{sign}{touch_seconds}.{fractional:09}' \"$p\" 2>/dev/null || touch -c -m -d '@{seconds}' \"$p\"; }} && stat -c '%s %Y %y' \"$p\" || {{ echo \"Could not restore or verify the timestamp: $p\" >&2; exit 1; }}; "));
        expected.push(item);
        if commands.len() >= 3500 {
            rounded += verify_metadata(session, &commands, &expected)?;
            commands.clear();
            expected.clear();
        }
    }
    if !commands.is_empty() {
        rounded += verify_metadata(session, &commands, &expected)?;
    }
    Ok(rounded)
}

fn verify_metadata(
    session: &mut Transfer<'_>,
    script: &str,
    expected: &[&Item],
) -> io::Result<usize> {
    let reply = session.shell(script)?;
    let reply = std::str::from_utf8(&reply).map_err(io::Error::other)?;
    let mut lines = reply.lines();
    let mut rounded = 0;
    for item in expected {
        let (length, actual) = Stamp::android_stat(
            lines
                .next()
                .ok_or_else(|| invalid("Incomplete destination metadata."))?,
        )?;
        if actual.seconds != item.stamp.seconds || (!item.directory && length != item.size) {
            return Err(io::Error::other(format!(
                "Destination timestamp or size differs: {}",
                item.name
            )));
        }
        rounded += usize::from(actual.nanos != item.stamp.nanos);
    }
    if lines.next().is_some() {
        return Err(invalid("Unexpected destination metadata."));
    }
    Ok(rounded)
}

fn flush(session: &mut Transfer<'_>, commands: &mut String, end: bool) -> io::Result<()> {
    if !commands.is_empty() && (end || commands.len() >= 3500) {
        session.shell(commands)?;
        commands.clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_app_storage_paths_are_rejected_individually() {
        assert!(allowed("/storage/emulated/0/Android/data/com.example/file").is_err());
        assert!(allowed("/storage/emulated/0/Android/obb").is_err());
        assert!(allowed("/storage/emulated/0/ANDROID/DATA").is_err());
        assert!(allowed("/storage/emulated/0/DCIM/Android/data").is_ok());
    }

    #[test]
    fn long_archive_names_preserve_unicode_and_literal_backslashes() {
        let name = format!("./{}\\example", "画像".repeat(40));
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(0);
        set_name(&mut builder, &mut header, &name).unwrap();
        header.set_cksum();
        builder.append(&header, io::empty()).unwrap();
        let bytes = builder.into_inner().unwrap();
        let mut archive = tar::Archive::new(&bytes[..]);
        let entry = archive.entries().unwrap().next().unwrap().unwrap();
        assert_eq!(entry.path_bytes().as_ref(), name.as_bytes());
    }
}

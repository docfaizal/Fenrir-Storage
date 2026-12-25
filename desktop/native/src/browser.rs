use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File, Metadata, ReadDir};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

const MAX_CHILDREN: usize = 5_000;
const MAX_OPEN_NODES: usize = 25_000;
pub const MAX_MEASURE_ROOTS: usize = 32;

pub struct Entry<K> {
    pub path: K,
    pub label: String,
    pub bytes: Option<u64>,
    pub expandable: bool,
}

pub struct Node<K> {
    pub entry: Entry<K>,
    parent: Option<usize>,
    pub children: Option<Vec<usize>>,
    pub open: bool,
    pub loading: bool,
    pub error: Option<String>,
}

pub struct Tree<K> {
    pub nodes: Vec<Node<K>>,
    pub visible: Vec<(usize, usize)>,
    pub selected: BTreeSet<usize>,
    pub revision: u64,
    pub measurement_pending: bool,
    pub total: Option<u64>,
}

impl<K> Default for Tree<K> {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            visible: Vec::new(),
            selected: BTreeSet::new(),
            revision: 0,
            measurement_pending: false,
            total: None,
        }
    }
}

impl<K> Tree<K> {
    pub fn reset(&mut self, root: Option<Entry<K>>) {
        let revision = self.revision.wrapping_add(1);
        *self = Self::default();
        self.revision = revision;
        if let Some(root) = root {
            self.nodes.push(Node {
                entry: root,
                parent: None,
                children: None,
                open: false,
                loading: false,
                error: None,
            });
            self.visible.push((0, 0));
        }
    }

    pub fn set_children(&mut self, parent: usize, result: Result<Vec<Entry<K>>, String>) {
        let Some(node) = self.nodes.get_mut(parent) else {
            return;
        };
        node.loading = false;
        if node.children.is_some() {
            return;
        }
        let entries = match result {
            Ok(entries) if self.nodes.len() + entries.len() <= MAX_OPEN_NODES => entries,
            Ok(_) => {
                self.nodes[parent].error =
                    Some("Browsing limit reached. Choose a narrower root or reconnect.".into());
                return;
            }
            Err(error) => {
                self.nodes[parent].error = Some(error);
                return;
            }
        };
        let start = self.nodes.len();
        self.nodes.extend(entries.into_iter().map(|entry| Node {
            entry,
            parent: Some(parent),
            children: None,
            open: false,
            loading: false,
            error: None,
        }));
        let end = self.nodes.len();
        self.nodes[parent].children = Some((start..end).collect());
        self.nodes[parent].error = None;
        self.rebuild_rows();
    }

    pub fn expand(&mut self, index: usize) -> bool {
        let Some(node) = self.nodes.get_mut(index) else {
            return false;
        };
        node.open = !node.open;
        let load = node.open && node.children.is_none() && !node.loading;
        if load {
            node.error = None;
        }
        self.rebuild_rows();
        load
    }

    fn rebuild_rows(&mut self) {
        self.visible.clear();
        let mut pending = vec![(0, 0)];
        while let Some((index, depth)) = pending.pop() {
            let Some(node) = self.nodes.get(index) else {
                continue;
            };
            self.visible.push((index, depth));
            if node.open
                && let Some(children) = &node.children
            {
                pending.extend(children.iter().rev().map(|&child| (child, depth + 1)));
            }
        }
    }

    pub fn select(&mut self, index: usize, checked: bool) {
        if checked {
            self.selected.insert(index);
        } else {
            self.selected.remove(&index);
        }
        self.revision = self.revision.wrapping_add(1);
        self.measurement_pending = false;
        self.total = None;
    }

    pub fn selection_roots(&self) -> Vec<usize> {
        self.selected
            .iter()
            .copied()
            .filter(|&index| {
                let mut parent = self.nodes[index].parent;
                while let Some(index) = parent {
                    if self.selected.contains(&index) {
                        return false;
                    }
                    parent = self.nodes[index].parent;
                }
                true
            })
            .collect()
    }
}

pub fn local_folders(path: &Path) -> io::Result<Vec<Entry<PathBuf>>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() && !is_link(&metadata) {
            folders.push(Entry {
                path,
                label: entry.file_name().to_string_lossy().into_owned(),
                bytes: None,
                expandable: true,
            });
            if folders.len() > MAX_CHILDREN {
                return Err(io::Error::other(
                    "This directory exceeds the 5,000-folder browsing limit.",
                ));
            }
        }
    }
    folders.sort_unstable_by(|left, right| left.label.cmp(&right.label));
    Ok(folders)
}

fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    if metadata.file_attributes() & 0x400 != 0 {
        // FILE_ATTRIBUTE_REPARSE_POINT
        return true;
    }
    metadata.file_type().is_symlink()
}

pub fn local_size(root: &Path, deadline: Instant) -> io::Result<u64> {
    let root_metadata = fs::symlink_metadata(root)?;
    if is_link(&root_metadata) || !root_metadata.is_dir() {
        return Err(io::Error::other(
            "Select a regular directory for measurement.",
        ));
    }
    let mut directories: Vec<ReadDir> = vec![fs::read_dir(root)?];
    let mut bytes = 0_u64;
    let mut visited = 0;
    while let Some(dir) = directories.last_mut() {
        if Instant::now() >= deadline || visited >= 200_000 {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Measurement limit reached. Select fewer folders.",
            ));
        }
        if let Some(entry) = dir.next() {
            let path = entry?.path();
            let entry = fs::symlink_metadata(&path)?;
            visited += 1;
            if is_link(&entry) {
                continue;
            }
            if entry.is_dir() {
                if directories.len() >= 128 {
                    return Err(io::Error::other("The folder nesting limit was reached."));
                }
                directories.push(fs::read_dir(&path)?);
            } else if entry.is_file() {
                bytes = bytes
                    .checked_add(entry.len())
                    .ok_or_else(|| io::Error::other("Folder size overflow."))?;
            }
        } else {
            directories.pop();
        }
    }
    Ok(bytes)
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecordState {
    Completed,
    Interrupted,
    Failed,
}

impl RecordState {
    pub fn label(&self) -> &str {
        match self {
            Self::Completed => "Completed",
            Self::Interrupted => "Interrupted",
            Self::Failed => "Failed",
        }
    }
}

pub struct Record {
    pub name: String,
    pub state: RecordState,
    pub verification: &'static str,
    pub detail: &'static str,
}

fn legacy_manifest(path: &Path, archive: &str) -> io::Result<(String, u64, u64)> {
    const MANIFEST_LIMIT: usize = 4 * 1024 * 1024;
    let mut bytes = Vec::new();
    File::open(path)?
        .take((MANIFEST_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MANIFEST_LIMIT {
        return Err(io::Error::other("Manifest exceeds browsing limit."));
    }
    let json: serde_json::Value = serde_json::from_slice(&bytes)?;
    let format = json["format"].as_u64();
    let sha = json["sha256"].as_str().unwrap_or_default();
    let selected = json["selected"].as_str().unwrap_or_default();
    if !matches!(format, Some(1 | 2))
        || json["archive"].as_str() != Some(archive)
        || !archive.ends_with(".tar")
        || selected.is_empty()
        || selected.len() > 1024
        || sha.len() != 64
        || !sha.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(io::Error::other("Unrecognized legacy manifest."));
    }
    let archive_size = json["archive_bytes"]
        .as_u64()
        .ok_or_else(|| io::Error::other("Invalid archive size."))?;
    let payload_size = json["counts"]["payload_bytes"]
        .as_u64()
        .ok_or_else(|| io::Error::other("Invalid payload size."))?;
    Ok((selected.into(), archive_size, payload_size))
}

// Read only the chosen backup set. Archive payloads and file hashes remain untouched.
pub fn legacy_catalog(root: &Path) -> io::Result<(Vec<Entry<PathBuf>>, Vec<Record>)> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_file()
            && !is_link(&metadata)
            && let Some(name) = entry.file_name().to_str()
            && name.starts_with("ds_")
            && [".tar", ".tar.json", ".tar.json.pending", ".tar.part"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
        {
            paths.push((name.to_owned(), path, metadata.len()));
            if paths.len() > MAX_CHILDREN {
                return Err(io::Error::other(
                    "Legacy backup set exceeds the catalog limit.",
                ));
            }
        }
    }
    paths.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    let mut seen = HashSet::new();
    let mut folders = Vec::new();
    let mut records = Vec::new();
    for (name, path, _) in &paths {
        let Some(archive) = name.strip_suffix(".json") else {
            continue;
        };
        seen.insert(archive.to_owned());
        let archive_file = paths
            .binary_search_by(|item| item.0.as_str().cmp(archive))
            .ok()
            .map(|index| &paths[index]);
        match (legacy_manifest(path, archive), archive_file) {
            (Ok((selected, archive_size, payload_size)), Some((_, archive_path, bytes)))
                if archive_size == *bytes =>
            {
                folders.push(Entry {
                    path: archive_path.clone(),
                    label: selected.clone(),
                    bytes: Some(payload_size),
                    expandable: false,
                });
                records.push(Record {
                    name: selected,
                    state: RecordState::Completed,
                    verification: "Size matches; SHA-256 pending",
                    detail: "Published legacy archive and manifest",
                });
            }
            _ => records.push(Record {
                name: archive.into(),
                state: RecordState::Failed,
                verification: "Incomplete or invalid",
                detail: "Archive or manifest is missing, invalid, or size-mismatched",
            }),
        }
    }
    for (name, _, _) in &paths {
        let Some(archive) = name
            .strip_suffix(".json.pending")
            .or_else(|| name.strip_suffix(".part"))
        else {
            continue;
        };
        if seen.insert(archive.into()) {
            records.push(Record {
                name: archive.into(),
                state: RecordState::Interrupted,
                verification: "Pending",
                detail: "Partial archive or unpublished manifest",
            });
        }
    }
    for (name, _, _) in &paths {
        if name.ends_with(".tar") && seen.insert(name.clone()) {
            records.push(Record {
                name: name.clone(),
                state: RecordState::Failed,
                verification: "Manifest missing",
                detail: "Archive is not a published Fenrir backup",
            });
        }
    }
    folders.sort_unstable_by(|left, right| left.label.cmp(&right.label));
    Ok((folders, records))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let name = format!(
                "fenrir-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let path = std::env::temp_dir().join(name);
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn folder(path: &'static str) -> Entry<&'static str> {
        Entry {
            path,
            label: path.into(),
            bytes: None,
            expandable: true,
        }
    }

    #[test]
    fn nested_selections_are_counted_once_and_children_are_lazy() {
        let mut tree = Tree::default();
        tree.reset(Some(folder("/")));
        assert!(tree.expand(0));
        tree.set_children(0, Ok(vec![folder("/A")]));
        assert!(tree.expand(1));
        tree.set_children(1, Ok(vec![folder("/A/B")]));
        assert_eq!(tree.visible, [(0, 0), (1, 1), (2, 2)]);
        tree.select(1, true);
        tree.select(2, true);
        assert_eq!(tree.selection_roots(), [1]);
        assert!(!tree.expand(1));
        assert_eq!(tree.visible, [(0, 0), (1, 1)]);
    }

    #[test]
    fn measures_regular_files_and_loads_only_child_folders() {
        let fixture = Fixture::new();
        let child = fixture.0.join("DCIM");
        fs::create_dir(&child).unwrap();
        fs::write(child.join("fixture"), "data").unwrap();
        fs::write(fixture.0.join("root"), "abc").unwrap();
        let files = local_folders(&fixture.0).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, child);
        assert_eq!(
            local_size(&fixture.0, Instant::now() + Duration::from_secs(2)).unwrap(),
            7
        );
    }

    #[test]
    fn catalog_labels_completed_interrupted_and_failed_legacy_records() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("ds_ok.tar"), b"abc").unwrap();
        let json = format!(
            r#"{{"format":2,"selected":"DCIM/Camera","archive":"ds_ok.tar","archive_bytes":3,"sha256":"{}","counts":{{"payload_bytes":2}}}}"#,
            "0".repeat(64)
        );
        fs::write(fixture.0.join("ds_ok.tar.json"), json).unwrap();
        fs::write(fixture.0.join("ds_pending.tar.part"), b"").unwrap();
        fs::write(fixture.0.join("ds_bad.tar.json"), b"invalid").unwrap();
        let (folders, records) = legacy_catalog(&fixture.0).unwrap();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].bytes, Some(2));
        for state in [
            RecordState::Completed,
            RecordState::Interrupted,
            RecordState::Failed,
        ] {
            assert!(records.iter().any(|record| record.state == state));
        }
    }
}

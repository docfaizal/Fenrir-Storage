use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, Metadata, ReadDir};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

const MAX_CHILDREN: usize = 5_000;
const MAX_OPEN_NODES: usize = 25_000;
pub const MAX_MEASURE_ROOTS: usize = 32;

#[derive(Clone)]
pub struct Entry<K> {
    pub path: K,
    pub label: String,
    pub bytes: Option<u64>,
    pub modified: Option<i64>,
    pub expandable: bool,
    pub hidden: bool,
}

impl<K> Entry<K> {
    pub fn folder(path: K, label: String) -> Self {
        Self {
            path,
            label,
            bytes: None,
            modified: None,
            expandable: true,
            hidden: false,
        }
    }
}

pub struct Node<K> {
    pub entry: Entry<K>,
    pub parent: Option<usize>,
    pub children: Option<Vec<usize>>,
    pub open: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub listing_ms: Option<u64>,
    pub queued_at: Option<Instant>,
}

impl<K> Node<K> {
    fn new(entry: Entry<K>, parent: Option<usize>) -> Self {
        Self {
            entry,
            parent,
            children: None,
            open: false,
            loading: false,
            error: None,
            listing_ms: None,
            queued_at: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Off,
    Mixed,
    On,
}

pub struct Tree<K> {
    pub nodes: Vec<Node<K>>,
    pub visible: Vec<(usize, usize)>,
    pub current: usize,
    pub cursor: Option<usize>,
    pub revision: u64,
    pub measurement_pending: bool,
    pub total: Option<u64>,
    pub roots: Vec<usize>,
    pub coverage_incomplete: bool,
    pub scroll_to_cursor: bool,
    checks: BTreeMap<usize, bool>,
    mixed: BTreeSet<usize>,
    back: Vec<usize>,
    hidden: bool,
}

impl<K> Default for Tree<K> {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            visible: Vec::new(),
            current: 0,
            cursor: None,
            revision: 0,
            measurement_pending: false,
            total: Some(0),
            roots: Vec::new(),
            coverage_incomplete: false,
            scroll_to_cursor: false,
            checks: BTreeMap::new(),
            mixed: BTreeSet::new(),
            back: Vec::new(),
            hidden: false,
        }
    }
}

impl<K: Clone + Eq + std::hash::Hash> Tree<K> {
    pub fn reset(&mut self, root: Option<Entry<K>>) {
        let revision = self.revision.wrapping_add(1);
        let hidden = self.hidden;
        *self = Self::default();
        self.revision = revision;
        self.hidden = hidden;
        if let Some(root) = root {
            self.nodes.push(Node::new(root, None));
        }
    }

    pub fn ensure_child(&mut self, parent: usize, entry: Entry<K>) -> usize {
        if let Some(index) = self
            .nodes
            .iter()
            .position(|node| node.parent == Some(parent) && node.entry.path == entry.path)
        {
            return index;
        }
        let index = self.nodes.len();
        self.nodes.push(Node::new(entry, Some(parent)));
        if let Some(children) = &mut self.nodes[parent].children {
            children.push(index);
        }
        self.rebuild_rows();
        index
    }

    pub fn set_children(
        &mut self,
        parent: usize,
        result: Result<Vec<Entry<K>>, String>,
        listing_ms: u64,
    ) {
        let Some(node) = self.nodes.get_mut(parent) else {
            return;
        };
        node.loading = false;
        node.listing_ms = Some(listing_ms);
        node.queued_at = None;
        if node.children.is_some() {
            return;
        }
        let entries = match result {
            Ok(entries) if self.nodes.len() + entries.len() <= MAX_OPEN_NODES => entries,
            Ok(_) => {
                self.nodes[parent].error =
                    Some("Session cache is full. Refresh to continue browsing.".into());
                return;
            }
            Err(error) => {
                self.nodes[parent].error = Some(error);
                return;
            }
        };
        let known: HashMap<_, _> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.parent == Some(parent))
            .map(|(index, node)| (node.entry.path.clone(), index))
            .collect();
        let mut children = Vec::with_capacity(entries.len());
        for entry in entries {
            if let Some(&index) = known.get(&entry.path) {
                self.nodes[index].entry = entry;
                children.push(index);
            } else {
                children.push(self.nodes.len());
                self.nodes.push(Node::new(entry, Some(parent)));
            }
        }
        self.nodes[parent].children = Some(children);
        self.nodes[parent].error = None;
        self.rebuild_rows();
        if self.coverage_incomplete {
            self.selection_changed();
        }
    }

    pub fn needs_listing(&self, index: usize) -> bool {
        self.nodes
            .get(index)
            .is_some_and(|node| node.entry.expandable && node.children.is_none() && !node.loading)
    }

    pub fn expand(&mut self, index: usize) -> bool {
        self.nodes[index].open = !self.nodes[index].open;
        let load = self.nodes[index].open && self.needs_listing(index);
        self.rebuild_rows();
        load
    }

    pub fn navigate(&mut self, index: usize) {
        if self.current != index {
            self.back.push(self.current);
            if self.back.len() > 128 {
                self.back.remove(0);
            }
            self.go_to(index);
        }
    }

    fn go_to(&mut self, index: usize) {
        self.current = index;
        self.cursor = None;
        self.rebuild_rows();
    }

    pub fn back(&mut self) -> bool {
        if let Some(index) = self.back.pop() {
            self.go_to(index);
            return true;
        }
        false
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn has_selection(&self) -> bool {
        !self.checks.is_empty()
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
        self.rebuild_rows();
    }

    fn rebuild_rows(&mut self) {
        self.visible.clear();
        let mut pending = Vec::new();
        if let Some(children) = self
            .nodes
            .get(self.current)
            .and_then(|node| node.children.as_ref())
        {
            pending.extend(children.iter().rev().map(|&index| (index, 0)));
        }
        while let Some((index, depth)) = pending.pop() {
            let node = &self.nodes[index];
            if node.entry.hidden && !self.hidden {
                continue;
            }
            self.visible.push((index, depth));
            if node.open
                && let Some(children) = &node.children
            {
                pending.extend(children.iter().rev().map(|&child| (child, depth + 1)));
            }
        }
        if self
            .cursor
            .is_some_and(|cursor| self.visible.iter().all(|&(row, _)| row != cursor))
        {
            self.cursor = None;
        }
    }

    pub fn check(&self, index: usize) -> Check {
        if self.mixed.contains(&index) {
            Check::Mixed
        } else if self.effective(Some(index)) {
            Check::On
        } else {
            Check::Off
        }
    }

    fn effective(&self, mut index: Option<usize>) -> bool {
        while let Some(node) = index {
            if let Some(&value) = self.checks.get(&node) {
                return value;
            }
            index = self.nodes[node].parent;
        }
        false
    }

    fn below(&self, mut index: usize, ancestor: usize) -> bool {
        while let Some(parent) = self.nodes[index].parent {
            if parent == ancestor {
                return true;
            }
            index = parent;
        }
        false
    }

    fn set_check(&mut self, index: usize, checked: bool) {
        let descendants: Vec<_> = self
            .checks
            .keys()
            .copied()
            .filter(|&node| node == index || self.below(node, index))
            .collect();
        for node in descendants {
            self.checks.remove(&node);
        }
        if self.effective(self.nodes[index].parent) != checked {
            self.checks.insert(index, checked);
        }
    }

    pub fn select(&mut self, index: usize, checked: bool) {
        self.set_check(index, checked);
        self.selection_changed();
    }

    pub fn select_all(&mut self) {
        // Select direct children of the current directory, preserving hidden-file filtering.
        let entries: BTreeSet<_> = self
            .visible
            .iter()
            .filter_map(|&(index, depth)| (depth == 0).then_some(index))
            .collect();
        let mut overrides = std::mem::take(&mut self.checks);
        overrides.retain(|&index, _| {
            let mut node = Some(index);
            while let Some(index) = node {
                if entries.contains(&index) {
                    return false;
                }
                node = self.nodes[index].parent;
            }
            true
        });
        self.checks = overrides;
        if !self.effective(Some(self.current)) {
            self.checks
                .extend(entries.into_iter().map(|index| (index, true)));
        }
        self.selection_changed();
    }

    pub fn clear(&mut self) {
        self.checks.clear();
        self.selection_changed();
    }

    fn selection_changed(&mut self) {
        self.mixed.clear();
        for &node in self.checks.keys() {
            let mut parent = self.nodes[node].parent;
            while let Some(index) = parent {
                self.mixed.insert(index);
                parent = self.nodes[index].parent;
            }
        }
        let mut pending: Vec<_> = (0..self.nodes.len().min(1)).collect();
        let mut roots = Vec::new();
        self.coverage_incomplete = false;
        while let Some(node) = pending.pop() {
            match self.check(node) {
                Check::Mixed => {
                    if let Some(children) = &self.nodes[node].children {
                        pending.extend(children.iter().rev().copied());
                    } else {
                        // A folder chosen by the native picker can establish ancestry before
                        // the intermediate directories have been listed.
                        self.coverage_incomplete |= self.effective(Some(node));
                        pending.extend(self.nodes.iter().enumerate().filter_map(
                            |(index, child)| (child.parent == Some(node)).then_some(index),
                        ));
                    }
                }
                Check::On => roots.push(node),
                Check::Off => {}
            }
        }
        self.roots = roots;
        self.revision = self.revision.wrapping_add(1);
        self.measurement_pending = false;
        self.total = self.roots.iter().try_fold(0_u64, |size, &index| {
            size.checked_add(self.nodes[index].entry.bytes?)
        });
    }
}

pub fn local_entries(path: &Path) -> io::Result<Vec<Entry<PathBuf>>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(path)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link(&metadata) || !(metadata.is_dir() || metadata.is_file()) {
            continue;
        }
        let label = entry.file_name().to_string_lossy().into_owned();
        let hidden = label.starts_with('.');
        #[cfg(windows)]
        let hidden = hidden || metadata.file_attributes() & 0x2 != 0;
        entries.push(Entry {
            path,
            label,
            hidden,
            expandable: metadata.is_dir(),
            bytes: metadata.is_file().then_some(metadata.len()),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|time| i64::try_from(time.as_secs()).ok()),
        });
        if entries.len() > MAX_CHILDREN {
            return Err(io::Error::other(
                "This directory exceeds the 5,000-entry browsing limit.",
            ));
        }
    }
    entries.sort_unstable_by(|left, right| {
        right
            .expandable
            .cmp(&left.expandable)
            .then_with(|| left.label.cmp(&right.label))
    });
    Ok(entries)
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDiskFreeSpaceExW(
        path: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
}

pub fn windows_drives() -> Vec<Entry<PathBuf>> {
    #[cfg(windows)]
    {
        // This API returns a bitmask and takes no pointers.
        let mask = unsafe { GetLogicalDrives() };
        (0..26)
            .filter(|bit| mask & (1 << bit) != 0)
            .map(|bit| {
                let name = format!("{}:\\", char::from(b'A' + bit));
                Entry::folder(PathBuf::from(&name), name)
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        vec![Entry::folder(PathBuf::from("/"), "/".into())]
    }
}

pub fn disk_space(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut available = 0;
        // The terminated path and output pointer are valid for the duration of the call.
        let success = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (success != 0).then_some(available)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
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
    let mut records = Vec::new();
    if let Some(record) = native_record(root)? {
        records.push(record);
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir()
            && !is_link(&metadata)
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("Fenrir-"))
            && let Some(record) = native_record(&path)?
        {
            records.push(record);
        }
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
                    modified: None,
                    hidden: false,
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

fn native_record(folder: &Path) -> io::Result<Option<Record>> {
    let Some(name) = folder.file_name().and_then(|name| name.to_str()) else {
        return Ok(None);
    };
    if !name.starts_with("Fenrir-") {
        return Ok(None);
    }
    let manifest = folder.join("fenrir-manifest.json");
    let pending = name.ends_with(".incomplete");
    let data = match manifest.symlink_metadata() {
        Ok(metadata)
            if metadata.is_file() && !is_link(&metadata) && metadata.len() <= 64 * 1024 * 1024 =>
        {
            serde_json::from_reader::<_, serde_json::Value>(io::BufReader::new(File::open(
                manifest,
            )?))
            .ok()
        }
        Ok(_) => None,
        Err(error) if error.kind() == io::ErrorKind::NotFound && !pending => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let complete = !pending
        && data.as_ref().is_some_and(|json| {
            json["version"].as_u64() == Some(1)
                && json["status"].as_str() == Some("complete")
                && json["destination_verified"].as_bool() == Some(true)
        });
    Ok(Some(Record {
        name: name.into(),
        state: if complete {
            RecordState::Completed
        } else if pending {
            RecordState::Interrupted
        } else {
            RecordState::Failed
        },
        verification: if complete {
            "Verified during backup"
        } else {
            "Unverified"
        },
        detail: "Fenrir native backup snapshot. History reads the manifest without recomputing file hashes.",
    }))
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
        Entry::folder(path, path.into())
    }

    #[test]
    fn nested_selections_are_counted_once_and_children_are_lazy() {
        let mut tree = Tree::default();
        tree.reset(Some(folder("/")));
        tree.set_children(0, Ok(vec![folder("/A")]), 1);
        assert!(tree.expand(1));
        tree.set_children(1, Ok(vec![folder("/A/B")]), 1);
        assert_eq!(tree.visible, [(1, 0), (2, 1)]);
        tree.select(1, true);
        tree.select(2, true);
        assert_eq!(tree.roots, [1]);
        assert!(!tree.expand(1));
        assert_eq!(tree.visible, [(1, 0)]);
    }

    #[test]
    fn deselecting_a_child_splits_a_recursive_selection_without_loading_it() {
        let mut tree = Tree::default();
        tree.reset(Some(folder("/")));
        tree.set_children(0, Ok(vec![folder("/A"), folder("/B")]), 1);
        tree.expand(1);
        tree.set_children(1, Ok(vec![folder("/A/keep"), folder("/A/skip")]), 1);
        tree.select(1, true);
        assert_eq!(tree.check(3), Check::On);
        tree.select(4, false);
        assert!(tree.check(1) == Check::Mixed);
        assert_eq!(tree.roots, [3]);
        assert!(tree.nodes[3].children.is_none());
        tree.select(4, true);
        assert_eq!(tree.roots, [1]);
        tree.clear();
        assert!(!tree.has_selection());
    }

    #[test]
    fn navigation_reuses_loaded_listing_and_hides_dot_items() {
        let mut tree = Tree::default();
        tree.reset(Some(folder("/")));
        let mut hidden = folder("/.hidden");
        hidden.hidden = true;
        tree.set_children(0, Ok(vec![folder("/A"), hidden]), 1);
        assert_eq!(tree.visible, [(1, 0)]);
        tree.navigate(1);
        tree.set_children(1, Ok(vec![folder("/A/B")]), 1);
        assert!(tree.back());
        assert_eq!(tree.current, 0);
        assert!(!tree.needs_listing(1));
        tree.set_hidden(true);
        assert_eq!(tree.visible, [(1, 0), (2, 0)]);
        tree.select_all();
        assert_eq!(tree.roots, [1, 2]);
    }

    #[test]
    fn fixture_reports_uncached_and_cached_expansion_timing() {
        let fixture = Fixture::new();
        for index in 0..250 {
            fs::create_dir(fixture.0.join(format!("folder-{index:03}"))).unwrap();
        }
        let mut tree = Tree::default();
        tree.reset(Some(Entry::folder(fixture.0.clone(), "fixture".into())));
        let started = Instant::now();
        tree.set_children(0, Ok(local_entries(&fixture.0).unwrap()), 0);
        let uncached = started.elapsed();
        tree.navigate(1);
        assert!(tree.back());
        let started = Instant::now();
        assert!(!tree.needs_listing(0));
        tree.set_hidden(true);
        let cached = started.elapsed();
        assert_eq!(tree.visible.len(), 250);
        println!(
            "250-entry Windows fixture: list plus projection {uncached:?}; cached projection {cached:?}"
        );
    }

    #[test]
    fn measures_regular_files_and_loads_only_child_folders() {
        let fixture = Fixture::new();
        let child = fixture.0.join("DCIM");
        fs::create_dir(&child).unwrap();
        fs::write(child.join("fixture"), "data").unwrap();
        fs::write(fixture.0.join("root"), "abc").unwrap();
        let files = local_entries(&fixture.0).unwrap();
        assert_eq!(files.len(), 2);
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

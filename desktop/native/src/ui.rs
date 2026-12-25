mod view;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::Instant;

use eframe::egui;

use crate::adb::{self, Capabilities, Device, DeviceState};
use crate::browser::{Entry, MAX_MEASURE_ROOTS, Record, Tree};
use crate::transfer::{Conflict, Job, Method, Progress, Transfer};
use crate::worker::{self, Event, Listing, LocalRequest, Pane, RemoteRequest};
use view::{Navigation, TreeAction};

struct Fenrir {
    remote: SyncSender<RemoteRequest>,
    local: SyncSender<LocalRequest>,
    event_sender: SyncSender<Event>,
    events: Receiver<Event>,
    android_epoch: Arc<AtomicU64>,
    windows_epoch: Arc<AtomicU64>,
    host_ticket: u64,
    probe_ticket: u64,
    adb_status: String,
    watching: bool,
    refresh_pending: bool,
    probe_pending: bool,
    picker_pending: bool,
    selected: Option<String>,
    devices: Vec<Device>,
    capabilities: Option<Capabilities>,
    use_root: bool,
    android: Tree<String>,
    windows: Tree<PathBuf>,
    available: HashMap<usize, u64>,
    first_drive: bool,
    split: f32,
    android_hidden: bool,
    windows_hidden: bool,
    show_history: bool,
    show_settings: bool,
    history_path: Option<PathBuf>,
    history_notice: String,
    records: Vec<Record>,
    diagnostics: VecDeque<String>,
    notice: Option<String>,
    transfer_method: Method,
    conflict: Conflict,
    verify_source: bool,
    resume_backup: bool,
    transfer_prompt: Option<bool>,
    transfer_cancel: Option<Arc<AtomicBool>>,
    transfer_progress: Option<Progress>,
    transfer_result: Option<String>,
}

impl Fenrir {
    fn new(context: &egui::Context) -> Self {
        view::configure(context);
        let (remote, remote_jobs) = sync_channel(24);
        let (local, local_jobs) = sync_channel(24);
        let (event_sender, events) = sync_channel(64);
        let android_epoch = Arc::new(AtomicU64::new(0));
        let windows_epoch = Arc::new(AtomicU64::new(0));

        let repaint = context.clone();
        let output = event_sender.clone();
        let generation = android_epoch.clone();
        thread::spawn(move || worker::run_remote(remote_jobs, output, repaint, generation));
        let repaint = context.clone();
        let output = event_sender.clone();
        let generation = windows_epoch.clone();
        thread::spawn(move || worker::run_local(local_jobs, output, repaint, generation));

        let mut app = Self {
            remote,
            local,
            event_sender,
            events,
            android_epoch,
            windows_epoch,
            host_ticket: 0,
            probe_ticket: 0,
            adb_status: "Looking for ADB…".into(),
            watching: false,
            refresh_pending: false,
            probe_pending: false,
            picker_pending: false,
            selected: None,
            devices: Vec::new(),
            capabilities: None,
            use_root: false,
            android: Tree::default(),
            windows: Tree::default(),
            available: HashMap::new(),
            first_drive: true,
            split: 0.5,
            android_hidden: false,
            windows_hidden: false,
            show_history: false,
            show_settings: false,
            history_path: None,
            history_notice: "Browse to a Windows backup folder to see its history.".into(),
            records: Vec::new(),
            diagnostics: VecDeque::new(),
            notice: None,
            transfer_method: Method::Auto,
            conflict: Conflict::Stop,
            verify_source: false,
            resume_backup: false,
            transfer_prompt: None,
            transfer_cancel: None,
            transfer_progress: None,
            transfer_result: None,
        };
        app.reset_windows(None);
        app.refresh_devices();
        app
    }

    fn send_remote(&mut self, request: RemoteRequest) -> bool {
        if self.remote.try_send(request).is_ok() {
            true
        } else {
            self.report("Android is busy. Try again in a moment.".into());
            false
        }
    }

    fn send_local(&mut self, request: LocalRequest) -> bool {
        if self.local.try_send(request).is_ok() {
            true
        } else {
            self.report("Windows browsing is busy. Try again in a moment.".into());
            false
        }
    }

    fn report(&mut self, message: String) {
        self.notice = Some(message.clone());
        self.log(message);
    }

    fn log(&mut self, message: String) {
        if self.diagnostics.len() >= 64 {
            self.diagnostics.pop_back();
        }
        self.diagnostics
            .push_front(message.chars().take(400).collect());
    }

    fn refresh_devices(&mut self) {
        let ticket = self.host_ticket.wrapping_add(1);
        if self.send_remote(RemoteRequest::Refresh(ticket)) {
            self.host_ticket = ticket;
            self.refresh_pending = true;
            self.probe_pending = false;
            self.watching = false;
            self.adb_status = "Checking ADB…".into();
            self.capabilities = None;
            self.probe_ticket = self.probe_ticket.wrapping_add(1);
            self.reset_android();
        }
    }

    fn device(&self) -> Option<&Device> {
        self.devices
            .iter()
            .find(|device| Some(device.serial.as_str()) == self.selected.as_deref())
    }

    fn update_devices(&mut self, mut devices: Vec<Device>, force_probe: bool) {
        let before = self.device().cloned();
        self.send_remote(RemoteRequest::Roster(devices.clone()));
        adb::keep_selected(&mut devices, &self.devices, self.selected.as_deref());
        self.devices = devices;
        if self.selected.is_none() {
            self.selected = self
                .devices
                .iter()
                .find(|device| device.state == DeviceState::Authorized)
                .or(self.devices.first())
                .map(|device| device.serial.clone());
        }
        if force_probe || before.as_ref() != self.device() {
            self.probe_selected();
        }
    }

    fn probe_selected(&mut self) {
        self.probe_ticket = self.probe_ticket.wrapping_add(1);
        self.capabilities = None;
        self.use_root = false;
        self.probe_pending = false;
        self.reset_android();
        if let Some(device) = self.device().cloned()
            && device.state == DeviceState::Authorized
        {
            self.probe_pending = self.send_remote(RemoteRequest::Probe(self.probe_ticket, device));
        }
    }

    fn reset_android(&mut self) {
        self.android_epoch.fetch_add(1, Ordering::Relaxed);
        let root = self.capabilities.as_ref().and_then(|caps| {
            if !caps.browse {
                return None;
            }
            if self.use_root && caps.private {
                Some((adb::PRIVATE, "Root storage"))
            } else if !self.use_root && caps.shared {
                Some((adb::SHARED, "Internal storage"))
            } else {
                None
            }
        });
        self.android
            .reset(root.map(|(path, label)| Entry::folder(path.into(), label.into())));
        if !self.android.nodes.is_empty() {
            self.load_android(0);
        }
    }

    fn reset_windows(&mut self, location: Option<PathBuf>) {
        self.windows_epoch.fetch_add(1, Ordering::Relaxed);
        self.windows
            .reset(Some(Entry::folder(PathBuf::new(), "This PC".into())));
        self.available.clear();
        self.load_windows(0);
        if let Some(path) = location {
            self.open_windows(&path);
        }
    }

    fn consume(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Host(ticket, result) if ticket == self.host_ticket => {
                    self.refresh_pending = false;
                    match result {
                        Ok((version, devices)) => {
                            self.adb_status = version;
                            self.log(format!(
                                "ADB ready. {} transport(s) discovered.",
                                devices.len()
                            ));
                            self.update_devices(devices, true);
                        }
                        Err(error) => {
                            self.adb_status = "ADB unavailable".into();
                            self.update_devices(Vec::new(), true);
                            self.report(error);
                        }
                    }
                }
                Event::Devices(ticket, devices) if ticket == self.host_ticket => {
                    if let Some(devices) = devices {
                        self.watching = true;
                        self.update_devices(devices, false);
                    } else {
                        if self.watching {
                            self.update_devices(Vec::new(), true);
                        }
                        self.watching = false;
                        self.log(
                            "Live notifications stopped. Refresh devices to reconnect.".into(),
                        );
                    }
                }
                Event::Probed(ticket, result) if ticket == self.probe_ticket => {
                    self.probe_pending = false;
                    match result {
                        Ok(caps) => {
                            self.log(format!("Device checked. Root {}.", caps.root.label()));
                            self.capabilities = Some(caps);
                            self.reset_android();
                        }
                        Err(error) => self.report(error),
                    }
                }
                Event::Remote(epoch, index, listing)
                    if epoch == self.android_epoch.load(Ordering::Relaxed) =>
                {
                    self.record_listing(Pane::Android, index, listing);
                }
                Event::Local(epoch, index, listing)
                    if epoch == self.windows_epoch.load(Ordering::Relaxed) =>
                {
                    self.record_listing(Pane::Windows, index, listing);
                }
                Event::Drives(epoch, drives)
                    if epoch == self.windows_epoch.load(Ordering::Relaxed) =>
                {
                    let system = std::env::var("SystemDrive")
                        .ok()
                        .map(|drive| format!("{drive}\\"));
                    let default = drives
                        .iter()
                        .find(|drive| Some(drive.label.as_str()) == system.as_deref())
                        .or(drives.first())
                        .map(|entry| entry.path.clone());
                    self.windows.set_children(0, Ok(drives), 0);
                    if self.first_drive {
                        self.first_drive = false;
                        if let Some(path) = default {
                            self.open_windows(&path);
                        }
                    }
                }
                Event::History(path, result) if self.history_path.as_ref() == Some(&path) => {
                    match result {
                        Ok(records) => {
                            self.history_notice = if records.is_empty() {
                                "No Fenrir backup records in this directory.".into()
                            } else {
                                path.display().to_string()
                            };
                            self.records = records;
                        }
                        Err(error) => {
                            self.history_notice = error.clone();
                            self.log(error);
                        }
                    }
                }
                Event::Measured(pane, epoch, revision, result) => {
                    let accepted = match pane {
                        Pane::Android if epoch == self.android_epoch.load(Ordering::Relaxed) => {
                            set_size(&mut self.android, revision, &result)
                        }
                        Pane::Windows if epoch == self.windows_epoch.load(Ordering::Relaxed) => {
                            set_size(&mut self.windows, revision, &result)
                        }
                        _ => false,
                    };
                    if accepted && let Err(error) = result {
                        self.report(error);
                    }
                }
                Event::Picked(path) => {
                    self.picker_pending = false;
                    if let Some(path) = path {
                        self.open_windows(&path);
                    }
                }
                Event::TransferProgress(progress) => self.transfer_progress = Some(progress),
                Event::TransferFinished(result) => {
                    self.transfer_cancel = None;
                    self.transfer_progress = None;
                    match result {
                        Ok(message) => {
                            self.log(message.clone());
                            self.transfer_result = Some(message);
                        }
                        Err(error) => self.report(error),
                    }
                }
                _ => {}
            }
        }
    }

    fn start_transfer(&mut self, restore: bool, context: &egui::Context) {
        let Some(device) = self
            .device()
            .filter(|device| device.state == DeviceState::Authorized)
            .cloned()
        else {
            return;
        };
        let Some(windows) = self
            .windows
            .nodes
            .get(self.windows.current)
            .map(|node| node.entry.path.clone())
            .filter(|path| !path.as_os_str().is_empty())
        else {
            return;
        };
        let job = if restore {
            let Some(android) = self
                .android
                .nodes
                .get(self.android.current)
                .map(|node| node.entry.path.clone())
            else {
                return;
            };
            Job::Restore {
                source: windows,
                selection: selected_paths(&self.windows)
                    .into_iter()
                    .map(|(path, _)| path)
                    .collect(),
                destination: android,
                conflict: self.conflict,
            }
        } else {
            Job::Backup {
                root: self.use_root,
                selection: selected_paths(&self.android)
                    .into_iter()
                    .map(|(path, _)| path)
                    .collect(),
                destination: windows,
                verify_source: self.verify_source,
                resume: self.resume_backup,
                estimate: self.android.total,
            }
        };
        self.notice = None;
        self.transfer_result = None;
        let cancel = Arc::new(AtomicBool::new(false));
        self.transfer_cancel = Some(cancel.clone());
        let method = self.transfer_method;
        let context = context.clone();
        let tx = self.event_sender.clone();
        thread::spawn(move || {
            let result = Transfer::execute(device, job, method, &cancel, &mut |progress| {
                if tx.try_send(Event::TransferProgress(progress)).is_ok() {
                    context.request_repaint();
                }
            })
            .map_err(|error| error.to_string());
            worker::publish(&tx, &context, Event::TransferFinished(result));
        });
    }

    fn record_listing<K: ListingPath>(&mut self, pane: Pane, index: usize, listing: Listing<K>) {
        let Listing {
            entries,
            elapsed,
            available,
        } = listing;
        let milliseconds = elapsed.as_millis() as u64;
        let duration = K::tree(self)
            .nodes
            .get(index)
            .and_then(|node| node.queued_at)
            .map_or(milliseconds, |queued| queued.elapsed().as_millis() as u64);
        match &entries {
            Ok(entries) => self.log(format!(
                "{}: {} entries in {duration} ms ({milliseconds} ms in the directory worker).",
                pane.label(),
                entries.len()
            )),
            Err(error) => self.log(format!("{}: {error}", pane.label())),
        }
        if let Some(bytes) = available
            && pane == Pane::Windows
        {
            self.available.insert(index, bytes);
        }
        K::tree(self).set_children(index, entries, milliseconds);
    }

    fn load_android(&mut self, index: usize) {
        if !self.android.needs_listing(index) {
            return;
        }
        let Some(serial) = self
            .device()
            .filter(|device| device.state == DeviceState::Authorized)
            .map(|device| device.serial.clone())
        else {
            return;
        };
        let queued = self.send_remote(RemoteRequest::Browse {
            epoch: self.android_epoch.load(Ordering::Relaxed),
            index,
            serial,
            path: self.android.nodes[index].entry.path.clone(),
            root: self.use_root,
        });
        let node = &mut self.android.nodes[index];
        node.loading = queued;
        node.queued_at = queued.then(Instant::now);
    }

    fn load_windows(&mut self, index: usize) {
        if !self.windows.needs_listing(index) {
            return;
        }
        let epoch = self.windows_epoch.load(Ordering::Relaxed);
        let request = if index == 0 {
            LocalRequest::Drives(epoch)
        } else {
            LocalRequest::Browse {
                epoch,
                index,
                path: self.windows.nodes[index].entry.path.clone(),
            }
        };
        let queued = self.send_local(request);
        let node = &mut self.windows.nodes[index];
        node.loading = queued;
        node.queued_at = queued.then(Instant::now);
    }

    fn open_windows(&mut self, path: &Path) {
        let mut index = 0;
        let ancestors: Vec<_> = path
            .ancestors()
            .filter(|path| !path.as_os_str().is_empty())
            .collect();
        for path in ancestors.into_iter().rev() {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            index = self
                .windows
                .ensure_child(index, Entry::folder(path.into(), name));
        }
        self.windows.navigate(index);
        self.load_windows(index);
    }

    fn pick(&mut self, frame: &eframe::Frame, context: &egui::Context) {
        if self.picker_pending {
            return;
        }
        self.picker_pending = true;
        let events = self.event_sender.clone();
        let repaint = context.clone();
        #[cfg(windows)]
        let dialog = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Browse Windows folders");
        #[cfg(not(windows))]
        let _ = frame;
        thread::spawn(move || {
            #[cfg(windows)]
            let path = dialog.pick_folder();
            #[cfg(not(windows))]
            let path = None;
            worker::publish(&events, &repaint, Event::Picked(path));
        });
    }

    fn measure(&mut self, pane: Pane) {
        match pane {
            Pane::Android => {
                if self.android.roots.len() > MAX_MEASURE_ROOTS {
                    self.report("Measure up to 32 selection roots at a time.".into());
                    return;
                }
                if let Some(serial) = self.device().map(|device| device.serial.clone()) {
                    let paths = selected_paths(&self.android);
                    let queued = self.send_remote(RemoteRequest::Measure {
                        epoch: self.android_epoch.load(Ordering::Relaxed),
                        revision: self.android.revision,
                        serial,
                        paths,
                        root: self.use_root,
                    });
                    self.android.measurement_pending = queued;
                }
            }
            Pane::Windows => {
                if self.windows.roots.len() > MAX_MEASURE_ROOTS {
                    self.report("Measure up to 32 selection roots at a time.".into());
                    return;
                }
                let paths = selected_paths(&self.windows);
                let queued = self.send_local(LocalRequest::Measure {
                    epoch: self.windows_epoch.load(Ordering::Relaxed),
                    revision: self.windows.revision,
                    paths,
                });
                self.windows.measurement_pending = queued;
            }
        }
    }

    fn open_history(&mut self) {
        self.show_history = true;
        self.records.clear();
        self.history_path = self
            .windows
            .nodes
            .get(self.windows.current)
            .map(|node| node.entry.path.clone())
            .filter(|path| !path.as_os_str().is_empty());
        if let Some(path) = &self.history_path {
            self.history_notice = "Checking this directory for legacy backup records…".into();
            self.send_local(LocalRequest::History(path.clone()));
        } else {
            self.history_notice = "Browse to a Windows backup folder to see its history.".into();
        }
    }

    fn perform(&mut self, pane: Pane, action: TreeAction) {
        match pane {
            Pane::Android => {
                if let Some(index) = apply_action(&mut self.android, action) {
                    self.load_android(index);
                }
            }
            Pane::Windows => {
                if let Some(index) = apply_action(&mut self.windows, action) {
                    self.load_windows(index);
                }
            }
        }
    }

    fn navigate(&mut self, pane: Pane, action: Navigation) {
        match pane {
            Pane::Android => {
                apply_navigation(&mut self.android, action);
                self.load_android(self.android.current);
            }
            Pane::Windows => {
                apply_navigation(&mut self.windows, action);
                self.load_windows(self.windows.current);
            }
        }
    }

    fn android_empty(&self) -> (&'static str, &'static str) {
        if self.probe_pending || self.refresh_pending {
            return (
                "Checking Android storage",
                "Waiting for ADB and checking storage access.",
            );
        }
        match self.device().map(|device| &device.state) {
            Some(DeviceState::Unauthorized) => (
                "Authorize USB debugging",
                "Unlock the phone and approve this computer in the Android prompt.",
            ),
            Some(DeviceState::Offline) => (
                "Android device is offline",
                "Reconnect the USB cable or wireless session, then refresh.",
            ),
            Some(DeviceState::Disconnected) => (
                "Android device disconnected",
                "Reconnect the selected device to continue browsing.",
            ),
            Some(DeviceState::Authorized) => (
                "Android storage unavailable",
                "Check the storage permissions in Device details, then refresh.",
            ),
            Some(DeviceState::Other(_)) => (
                "Android storage unavailable",
                "Check the selected device and refresh the connection.",
            ),
            None => (
                "Connect your Android device",
                "Enable USB debugging and authorize this computer on your phone.",
            ),
        }
    }
}

trait ListingPath: Clone + Eq + std::hash::Hash {
    fn tree(app: &mut Fenrir) -> &mut Tree<Self>;
}
impl ListingPath for String {
    fn tree(app: &mut Fenrir) -> &mut Tree<Self> {
        &mut app.android
    }
}
impl ListingPath for PathBuf {
    fn tree(app: &mut Fenrir) -> &mut Tree<Self> {
        &mut app.windows
    }
}

impl Pane {
    fn label(self) -> &'static str {
        match self {
            Self::Android => "Android",
            Self::Windows => "Windows",
        }
    }
}

fn apply_action<K: Clone + Eq + std::hash::Hash>(
    tree: &mut Tree<K>,
    action: TreeAction,
) -> Option<usize> {
    match action {
        TreeAction::Expand(index) => return tree.expand(index).then_some(index),
        TreeAction::Select(index) => {
            tree.select(index, tree.check(index) != crate::browser::Check::On)
        }
        TreeAction::Open(index) => {
            tree.navigate(index);
            return Some(index);
        }
        TreeAction::Focus(index, scroll) => {
            tree.cursor = Some(index);
            tree.scroll_to_cursor = scroll;
        }
        TreeAction::SelectAll => tree.select_all(),
        TreeAction::Clear => tree.clear(),
        TreeAction::Retry => return Some(tree.current),
        TreeAction::Back => return tree.back().then_some(tree.current),
        TreeAction::Parent => {
            apply_navigation(tree, Navigation::Parent);
            return Some(tree.current);
        }
    }
    None
}

fn apply_navigation<K: Clone + Eq + std::hash::Hash>(tree: &mut Tree<K>, action: Navigation) {
    match action {
        Navigation::Back => {
            tree.back();
        }
        Navigation::Parent => {
            if let Some(parent) = tree.nodes.get(tree.current).and_then(|node| node.parent) {
                tree.navigate(parent);
            }
        }
        Navigation::Go(index) => tree.navigate(index),
    }
}

fn selected_paths<K: Clone>(tree: &Tree<K>) -> Vec<(K, Option<u64>)> {
    tree.roots
        .iter()
        .map(|&index| {
            let entry = &tree.nodes[index].entry;
            (entry.path.clone(), entry.bytes)
        })
        .collect()
}

impl Drop for Fenrir {
    fn drop(&mut self) {
        if let Some(cancel) = &self.transfer_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn set_size<K>(tree: &mut Tree<K>, revision: u64, result: &Result<u64, String>) -> bool {
    if tree.revision != revision {
        return false;
    }
    tree.measurement_pending = false;
    tree.total = result.as_ref().ok().copied();
    true
}

impl eframe::App for Fenrir {
    fn update(&mut self, context: &egui::Context, frame: &mut eframe::Frame) {
        self.consume();
        if let Some(cancel) = &self.transfer_cancel
            && context.input(|input| input.viewport().close_requested())
        {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            cancel.store(true, Ordering::Relaxed);
        }
        self.show(context, frame);
    }
}

pub fn run() -> eframe::Result {
    eframe::run_native(
        "Fenrir Storage",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1160.0, 740.0])
                .with_min_inner_size([740.0, 460.0]),
            ..Default::default()
        },
        Box::new(|creation| Ok(Box::new(Fenrir::new(&creation.egui_ctx)))),
    )
}

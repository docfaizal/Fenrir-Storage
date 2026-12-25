use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;

use eframe::egui::{self, Color32, RichText};

use crate::adb::{self, Capabilities, Device, DeviceState, Root};
use crate::browser::{Entry, MAX_MEASURE_ROOTS, Record, Tree};
use crate::worker::{self, Event, Panel, Request};

const MUTED: Color32 = Color32::from_rgb(165, 176, 192);
const GOOD: Color32 = Color32::from_rgb(111, 206, 164);
const AMBER: Color32 = Color32::from_rgb(228, 179, 105);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Backup,
    Restore,
    History,
}

struct Fenrir {
    tab: Tab,
    requests: SyncSender<Request>,
    event_sender: SyncSender<Event>,
    events: Receiver<Event>,
    host_ticket: u64,
    probe_ticket: u64,
    remote_location: u64,
    local_location: u64,
    adb_status: String,
    watching: bool,
    refresh_pending: bool,
    probe_pending: bool,
    picker_pending: bool,
    selected: Option<String>,
    devices: Vec<Device>,
    capabilities: Option<Capabilities>,
    use_root: bool,
    backup: Tree<String>,
    destination_tree: Tree<String>,
    restore: Tree<PathBuf>,
    backup_to: Option<PathBuf>,
    restore_from: Option<PathBuf>,
    restore_to: Option<String>,
    records: Vec<Record>,
    history_notice: String,
    diagnostics: VecDeque<String>,
    notice: Option<String>,
}

impl Fenrir {
    fn new(context: &egui::Context) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(20, 25, 32);
        visuals.selection.bg_fill = Color32::from_rgb(43, 83, 120);
        context.set_visuals(visuals);
        let (requests, jobs) = sync_channel(24);
        let (event_sender, events) = sync_channel(32);
        let repaint = context.clone();
        let worker_sender = event_sender.clone();
        thread::spawn(move || worker::run(jobs, worker_sender, repaint));

        let mut app = Self {
            tab: Tab::Backup,
            requests,
            event_sender,
            events,
            host_ticket: 0,
            probe_ticket: 0,
            remote_location: 0,
            local_location: 0,
            adb_status: "Looking for ADB…".into(),
            watching: false,
            refresh_pending: false,
            probe_pending: false,
            picker_pending: false,
            selected: None,
            devices: Vec::new(),
            capabilities: None,
            use_root: false,
            backup: Tree::default(),
            destination_tree: Tree::default(),
            restore: Tree::default(),
            backup_to: None,
            restore_from: None,
            restore_to: None,
            records: Vec::new(),
            history_notice: "Choose a backup directory in Restore to view its legacy records."
                .into(),
            diagnostics: VecDeque::new(),
            notice: None,
        };
        app.refresh();
        app
    }

    fn send(&mut self, request: Request) -> bool {
        match self.requests.try_send(request) {
            Ok(()) => true,
            Err(error) => {
                self.report(format!("Background request could not be queued: {error}"));
                false
            }
        }
    }

    fn report(&mut self, message: String) {
        self.notice = Some(message.clone());
        self.log(message);
    }

    fn log(&mut self, message: String) {
        let mut message = message;
        if message.len() > 512 {
            message = message.chars().take(256).collect();
        }
        if self.diagnostics.len() >= 64 {
            self.diagnostics.pop_back();
        }
        self.diagnostics.push_front(message);
    }

    fn refresh(&mut self) {
        let ticket = self.host_ticket.wrapping_add(1);
        if self.send(Request::Refresh(ticket)) {
            self.host_ticket = ticket;
            self.refresh_pending = true;
            self.probe_pending = false;
            self.watching = false;
            self.adb_status = "Checking ADB…".into();
            self.capabilities = None;
            self.probe_ticket = self.probe_ticket.wrapping_add(1);
            self.reset_remote();
        }
    }

    fn device(&self) -> Option<&Device> {
        self.devices
            .iter()
            .find(|device| Some(device.serial.as_str()) == self.selected.as_deref())
    }

    fn update_devices(&mut self, mut devices: Vec<Device>, force_probe: bool) {
        let before = self.device().cloned();
        self.send(Request::Roster(devices.clone()));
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
        self.reset_remote();
        if let Some(device) = self.device().cloned()
            && device.state == DeviceState::Authorized
        {
            self.probe_pending = self.send(Request::Probe(self.probe_ticket, device));
        }
    }

    fn reset_remote(&mut self) {
        self.remote_location = self.remote_location.wrapping_add(1);
        self.restore_to = None;
        let root = self.capabilities.as_ref().and_then(|capabilities| {
            if !capabilities.browse {
                return None;
            }
            if self.use_root && capabilities.private {
                Some(adb::PRIVATE)
            } else if !self.use_root && capabilities.shared {
                Some(adb::SHARED)
            } else {
                None
            }
        });
        let entry = || {
            root.map(|path| Entry {
                path: path.into(),
                label: path.into(),
                expandable: true,
                bytes: None,
            })
        };
        self.backup.reset(entry());
        self.destination_tree.reset(entry());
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
                        self.log("Live device notifications stopped. Use Refresh devices.".into());
                    }
                }
                Event::Probed(ticket, result) if ticket == self.probe_ticket => {
                    self.probe_pending = false;
                    match result {
                        Ok(capabilities) => {
                            self.log(format!(
                                "Device checks completed. Root {}.",
                                capabilities.root.label()
                            ));
                            self.use_root = !capabilities.shared && capabilities.private;
                            self.capabilities = Some(capabilities);
                            self.reset_remote();
                            if !self.backup.nodes.is_empty() {
                                self.backup.expand(0);
                                self.load_remote(Panel::Backup, 0);
                            }
                        }
                        Err(error) => self.report(error),
                    }
                }
                Event::Remote(panel, location, index, result)
                    if location == self.remote_location =>
                {
                    if let Err(error) = &result {
                        self.log(error.clone());
                    }
                    self.remote_tree(panel).set_children(index, result);
                }
                Event::Local(location, index, result) if location == self.local_location => {
                    if let Err(error) = &result {
                        self.log(error.clone());
                    }
                    self.restore.set_children(index, result);
                }
                Event::Catalog(location, result) if location == self.local_location => match result
                {
                    Ok(records) => {
                        self.history_notice = if records.is_empty() {
                            "No legacy backup records found in this directory.".into()
                        } else {
                            "Legacy records from the selected backup directory.".into()
                        };
                        self.records = records;
                    }
                    Err(error) => {
                        self.history_notice = error.clone();
                        self.log(error);
                    }
                },
                Event::Measured(panel, location, revision, result) => {
                    let accepted = match panel {
                        Panel::Backup if location == self.remote_location => {
                            set_size(&mut self.backup, revision, &result)
                        }
                        Panel::Restore if location == self.local_location => {
                            set_size(&mut self.restore, revision, &result)
                        }
                        _ => false,
                    };
                    if accepted && let Err(error) = result {
                        self.report(error);
                    }
                }
                Event::Picked(panel, path) => {
                    self.picker_pending = false;
                    if let Some(path) = path {
                        match panel {
                            Panel::Backup => self.backup_to = Some(path),
                            Panel::Restore => {
                                self.restore_from = Some(path.clone());
                                self.local_location = self.local_location.wrapping_add(1);
                                self.history_notice = "Reading legacy records…".into();
                                self.records.clear();
                                self.restore.reset(Some(Entry {
                                    label: path.display().to_string(),
                                    path,
                                    expandable: true,
                                    bytes: None,
                                }));
                                self.restore.expand(0);
                                self.load_local(0);
                            }
                            Panel::Destination => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn remote_tree(&mut self, panel: Panel) -> &mut Tree<String> {
        match panel {
            Panel::Backup => &mut self.backup,
            Panel::Destination => &mut self.destination_tree,
            Panel::Restore => unreachable!("restore source uses the Windows tree"),
        }
    }

    fn load_remote(&mut self, panel: Panel, index: usize) {
        let Some(serial) = self
            .device()
            .filter(|device| device.state == DeviceState::Authorized)
            .map(|device| device.serial.clone())
        else {
            return;
        };
        let path = self.remote_tree(panel).nodes[index].entry.path.clone();
        let queued = self.send(Request::Remote {
            panel,
            location: self.remote_location,
            index,
            serial,
            path,
            root: self.use_root,
        });
        let node = &mut self.remote_tree(panel).nodes[index];
        node.loading = queued;
        if !queued {
            node.error = Some("Background worker is busy. Collapse and expand to retry.".into());
        }
    }

    fn load_local(&mut self, index: usize) {
        let path = self.restore.nodes[index].entry.path.clone();
        let queued = self.send(Request::Local {
            location: self.local_location,
            index,
            path,
        });
        self.restore.nodes[index].loading = queued;
        if !queued {
            self.restore.nodes[index].error =
                Some("Background worker is busy. Collapse and expand to retry.".into());
        }
    }

    fn pick(&mut self, panel: Panel, frame: &eframe::Frame, context: &egui::Context) {
        if self.picker_pending {
            return;
        }
        self.picker_pending = true;
        let events = self.event_sender.clone();
        let repaint = context.clone();
        #[cfg(windows)]
        let dialog = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title(match panel {
                Panel::Backup => "Choose Windows backup destination",
                _ => "Choose Windows backup directory",
            });
        #[cfg(not(windows))]
        let _ = frame;
        thread::spawn(move || {
            #[cfg(windows)]
            let path = dialog.pick_folder();
            #[cfg(not(windows))]
            let path = None;
            worker::publish(&events, &repaint, Event::Picked(panel, path));
        });
    }

    fn measure(&mut self, panel: Panel) {
        match panel {
            Panel::Backup => {
                let selection = self.backup.selection_roots();
                if selection.len() > MAX_MEASURE_ROOTS {
                    self.report("Measure up to 32 folders at once.".into());
                    return;
                }
                if let Some(device) = self.device() {
                    let paths = selection
                        .into_iter()
                        .map(|index| self.backup.nodes[index].entry.path.clone())
                        .collect();
                    self.backup.measurement_pending = self.send(Request::MeasureRemote {
                        location: self.remote_location,
                        revision: self.backup.revision,
                        serial: device.serial.clone(),
                        paths,
                        root: self.use_root,
                    });
                }
            }
            Panel::Restore => {
                let selection = self.restore.selection_roots();
                if selection.len() > MAX_MEASURE_ROOTS {
                    self.report("Measure up to 32 folders at once.".into());
                    return;
                }
                let paths = selection
                    .into_iter()
                    .map(|index| {
                        let entry = &self.restore.nodes[index].entry;
                        (entry.path.clone(), entry.bytes)
                    })
                    .collect();
                self.restore.measurement_pending = self.send(Request::MeasureLocal {
                    location: self.local_location,
                    revision: self.restore.revision,
                    paths,
                });
            }
            Panel::Destination => {}
        }
    }

    fn device_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.adb_status).color(MUTED));
            if ui
                .add_enabled(
                    !self.refresh_pending && !self.probe_pending,
                    egui::Button::new("Refresh devices"),
                )
                .clicked()
            {
                self.refresh();
            }
            if self.watching {
                ui.label(RichText::new("Live").color(GOOD));
            }
        });

        let mut selected = self.selected.clone();
        ui.horizontal(|ui| {
            ui.label("Device");
            egui::ComboBox::from_id_salt("device")
                .width(350.0)
                .selected_text(
                    self.device()
                        .map_or_else(|| "No device".into(), device_name),
                )
                .show_ui(ui, |ui| {
                    for device in &self.devices {
                        ui.selectable_value(
                            &mut selected,
                            Some(device.serial.clone()),
                            device_name(device),
                        );
                    }
                });
        });
        if selected != self.selected {
            self.selected = selected;
            self.probe_selected();
        }
        if let Some(device) = self.device() {
            let status = format!("{} · {}", device.state.label(), device.connection);
            let color = if device.state == DeviceState::Authorized {
                GOOD
            } else {
                AMBER
            };
            ui.label(RichText::new(status).color(color));
            match device.state {
                DeviceState::Unauthorized => {
                    ui.label("Unlock the device and accept the USB debugging prompt.");
                }
                DeviceState::Offline => {
                    ui.label("Reconnect the device or refresh ADB.");
                }
                DeviceState::Disconnected => {
                    ui.label("Reconnect the selected device to resume browsing.");
                }
                _ => {}
            }
        }
        if self.probe_pending {
            ui.label("Checking Android, storage access and root. Watch the device for an authorization prompt.");
        }
        if let Some(capabilities) = &self.capabilities {
            let root = capabilities.root.label();
            let model = &capabilities.model;
            let android = &capabilities.android;
            let shared = capabilities.shared;
            let private = capabilities.private;
            let tar = capabilities.tar;
            let browse = capabilities.browse;
            ui.label(format!(
                "{} · Android {} · Root {}",
                display_text(model),
                display_text(android),
                root
            ));
            ui.label(
                RichText::new(format!(
                    "Shared storage {} · Root storage {} · Native TAR {}",
                    if shared { "readable" } else { "unavailable" },
                    if private { "readable" } else { "unavailable" },
                    if tar { "available" } else { "unavailable" },
                ))
                .color(MUTED),
            );
            if matches!(capabilities.root, Root::Denied | Root::TimedOut) {
                ui.label(RichText::new("Root access can be approved on the device and checked after restarting Fenrir.").color(MUTED));
            }
            if !browse {
                ui.label(
                    RichText::new("This device does not support the folder listing command.")
                        .color(AMBER),
                );
            }
        }
    }

    fn storage_picker(&mut self, ui: &mut egui::Ui) {
        let Some(capabilities) = &self.capabilities else {
            return;
        };
        let mut use_root = self.use_root;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(capabilities.shared, |ui| {
                ui.selectable_value(&mut use_root, false, "Shared storage");
            });
            ui.add_enabled_ui(capabilities.private, |ui| {
                ui.selectable_value(&mut use_root, true, "Root storage");
            });
        });
        if self.use_root != use_root {
            self.use_root = use_root;
            self.reset_remote();
        }
    }

    fn backup_view(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        self.device_header(ui);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Windows destination");
            if ui
                .add_enabled(!self.picker_pending, egui::Button::new("Choose folder…"))
                .clicked()
            {
                self.pick(Panel::Backup, frame, ui.ctx());
            }
            if let Some(path) = &self.backup_to {
                ui.add(egui::Label::new(path.display().to_string()).truncate());
            }
        });
        self.storage_picker(ui);
        self.remote_rows(ui, Panel::Backup, (ui.available_height() - 54.0).max(90.0));
        ui.separator();
        let can_measure = self.capabilities.as_ref().is_some_and(|caps| caps.sizes);
        if selection_bar(ui, &self.backup, can_measure, true) {
            self.measure(Panel::Backup);
        }
        disabled_transfer(ui, "Start Backup");
    }

    fn restore_view(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        self.device_header(ui);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Windows backup");
            if ui
                .add_enabled(!self.picker_pending, egui::Button::new("Choose folder…"))
                .clicked()
            {
                self.pick(Panel::Restore, frame, ui.ctx());
            }
            if let Some(path) = &self.restore_from {
                ui.add(egui::Label::new(path.display().to_string()).truncate());
            }
        });
        let height = (ui.available_height() * 0.34).max(82.0);
        let actions = draw_tree(
            ui,
            "restore-local",
            &self.restore,
            false,
            height,
            "Choose a backup directory to browse.",
        );
        for action in actions {
            match action {
                TreeAction::Expand(index) => {
                    if self.restore.expand(index) {
                        self.load_local(index);
                    }
                }
                TreeAction::Select(index, checked) => self.restore.select(index, checked),
                TreeAction::Choose(_) => {}
            }
        }
        ui.separator();
        ui.label(format!(
            "Android destination  {}",
            self.restore_to
                .as_deref()
                .map_or_else(|| "Choose below".into(), display_text)
        ));
        ui.collapsing("Choose Android destination", |ui| {
            self.storage_picker(ui);
            self.remote_rows(ui, Panel::Destination, 125.0);
        });
        ui.separator();
        if selection_bar(ui, &self.restore, true, false) {
            self.measure(Panel::Restore);
        }
        disabled_transfer(ui, "Start Restore");
    }

    fn remote_rows(&mut self, ui: &mut egui::Ui, panel: Panel, height: f32) {
        let destination = panel == Panel::Destination;
        let id = if destination {
            "destination-tree"
        } else {
            "backup-tree"
        };
        let actions = draw_tree(
            ui,
            id,
            self.remote_tree(panel),
            destination,
            height,
            "Select an authorized device with readable storage.",
        );
        for action in actions {
            match action {
                TreeAction::Expand(index) => {
                    if self.remote_tree(panel).expand(index) {
                        self.load_remote(panel, index);
                    }
                }
                TreeAction::Select(index, checked) => {
                    self.remote_tree(panel).select(index, checked)
                }
                TreeAction::Choose(index) => {
                    self.restore_to = Some(self.remote_tree(panel).nodes[index].entry.path.clone())
                }
            }
        }
    }

    fn history_view(&self, ui: &mut egui::Ui) {
        ui.label(RichText::new(&self.history_notice).color(MUTED));
        if !self.records.is_empty() {
            egui::Grid::new("history-head")
                .min_col_width(145.0)
                .show(ui, |ui| {
                    ui.strong("Backup folder");
                    ui.strong("Transfer state");
                    ui.strong("Verification");
                    ui.end_row();
                });
            egui::ScrollArea::vertical()
                .id_salt("legacy-history")
                .max_height(230.0)
                .show_rows(ui, 26.0, self.records.len(), |ui, rows| {
                    for index in rows {
                        let record = &self.records[index];
                        ui.columns(3, |cols| {
                            cols[0]
                                .add(egui::Label::new(display_text(&record.name)).truncate())
                                .on_hover_text(record.detail);
                            cols[1].label(record.state.label());
                            cols[2]
                                .add(egui::Label::new(record.verification).truncate())
                                .on_hover_text(record.detail);
                        });
                    }
                });
        }
        ui.separator();
        ui.strong("Session log");
        egui::ScrollArea::vertical()
            .id_salt("session-log")
            .show(ui, |ui| {
                if self.diagnostics.is_empty() {
                    ui.label("No events yet.");
                }
                for line in &self.diagnostics {
                    ui.label(line);
                }
            });
    }
}

impl eframe::App for Fenrir {
    fn update(&mut self, context: &egui::Context, frame: &mut eframe::Frame) {
        self.consume();
        egui::TopBottomPanel::top("navigation").show(context, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Fenrir Storage");
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Backup, "Backup");
                ui.selectable_value(&mut self.tab, Tab::Restore, "Restore");
                ui.selectable_value(&mut self.tab, Tab::History, "History");
            });
        });
        if let Some(notice) = &self.notice {
            let mut dismiss = false;
            egui::TopBottomPanel::bottom("notice").show(context, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(notice).color(AMBER));
                    dismiss = ui.small_button("Dismiss").clicked();
                });
            });
            if dismiss {
                self.notice = None;
            }
        }
        egui::CentralPanel::default().show(context, |ui| match self.tab {
            Tab::Backup => self.backup_view(ui, frame),
            Tab::Restore => self.restore_view(ui, frame),
            Tab::History => self.history_view(ui),
        });
    }
}

enum TreeAction {
    Expand(usize),
    Select(usize, bool),
    Choose(usize),
}

fn draw_tree<K>(
    ui: &mut egui::Ui,
    id: &str,
    tree: &Tree<K>,
    single_destination: bool,
    height: f32,
    empty: &str,
) -> Vec<TreeAction> {
    let mut actions = Vec::new();
    if tree.visible.is_empty() {
        ui.label(RichText::new(empty).color(MUTED));
        return actions;
    }
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .show_rows(ui, 23.0, tree.visible.len(), |ui, range| {
            for row in range {
                let (index, depth) = tree.visible[row];
                let node = &tree.nodes[index];
                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(depth.min(12) as f32 * 17.0);
                        if node.entry.expandable {
                            if ui.small_button(if node.open { "▾" } else { "▸" }).clicked() {
                                actions.push(TreeAction::Expand(index));
                            }
                        } else {
                            ui.add_space(20.0);
                        }
                        if single_destination {
                            if ui.small_button("Choose").clicked() {
                                actions.push(TreeAction::Choose(index));
                            }
                        } else {
                            let mut checked = tree.selected.contains(&index);
                            if ui.checkbox(&mut checked, "").changed() {
                                actions.push(TreeAction::Select(index, checked));
                            }
                        }
                        if node.loading {
                            ui.label(RichText::new("Loading…").color(MUTED));
                        } else if let Some(error) = &node.error {
                            ui.label(RichText::new("Unavailable").color(AMBER))
                                .on_hover_text(error);
                        } else if let Some(bytes) = node.entry.bytes {
                            ui.label(RichText::new(byte_label(bytes)).color(MUTED));
                        } else if node.open && node.children.as_ref().is_some_and(Vec::is_empty) {
                            ui.label(RichText::new("Empty").color(MUTED));
                        }
                        let label = display_text(&node.entry.label);
                        ui.add(egui::Label::new(&label).truncate())
                            .on_hover_text(label);
                    });
                });
            }
        });
    actions
}

fn selection_bar<K>(ui: &mut egui::Ui, tree: &Tree<K>, can_measure: bool, estimated: bool) -> bool {
    let mut measure = false;
    ui.horizontal(|ui| {
        ui.label(format!("{} selected", tree.selected.len()));
        let size = if tree.measurement_pending {
            "Measuring…".into()
        } else if let Some(bytes) = tree.total {
            format!("{}{}", if estimated { "≈ " } else { "" }, byte_label(bytes))
        } else if tree.selected.is_empty() {
            "0 B".into()
        } else {
            "Size not measured".into()
        };
        ui.label(RichText::new(size).color(MUTED));
        measure = ui
            .add_enabled(
                can_measure && !tree.selected.is_empty() && !tree.measurement_pending,
                egui::Button::new("Measure selection"),
            )
            .clicked();
    });
    measure
}

fn set_size<K>(tree: &mut Tree<K>, revision: u64, result: &Result<u64, String>) -> bool {
    if tree.revision != revision {
        return false;
    }
    tree.measurement_pending = false;
    tree.total = result.as_ref().ok().copied();
    true
}

fn disabled_transfer(ui: &mut egui::Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.add_enabled(
            false,
            egui::Button::new(RichText::new(label).strong()).min_size(egui::vec2(140.0, 29.0)),
        );
        ui.label(RichText::new("Transfer engine pending").color(MUTED));
    });
}

fn device_name(device: &Device) -> String {
    format!(
        "{} · {}",
        display_text(&device.model),
        display_text(&device.serial)
    )
}

fn display_text(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { '�' } else { ch })
        .take(360)
        .collect()
}

fn byte_label(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= 1024 * MIB {
        format!("{:.2} GiB", bytes as f64 / (1024 * MIB) as f64)
    } else if bytes >= MIB {
        format!("{:.2} MiB", bytes as f64 / MIB as f64)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn run() -> eframe::Result {
    eframe::run_native(
        "Fenrir Storage",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([850.0, 690.0])
                .with_min_inner_size([650.0, 530.0]),
            ..Default::default()
        },
        Box::new(|creation| Ok(Box::new(Fenrir::new(&creation.egui_ctx)))),
    )
}

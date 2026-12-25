use super::*;
use crate::adb::Root;
use crate::browser::Check;
use eframe::egui::{
    Align, Align2, Color32, Context, CursorIcon, FontId, Frame, Key, Layout, Margin, Modifiers,
    Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, UiBuilder, pos2,
    vec2,
};

const BACKGROUND: Color32 = Color32::from_rgb(11, 11, 11);
const PANEL: Color32 = Color32::from_rgb(17, 17, 17);
const SURFACE: Color32 = Color32::from_rgb(23, 23, 23);
const BORDER: Color32 = Color32::from_rgb(48, 48, 48);
const TEXT: Color32 = Color32::from_rgb(238, 238, 238);
const MUTED: Color32 = Color32::from_rgb(160, 160, 160);
const ACCENT: Color32 = Color32::from_rgb(149, 156, 241);
const SELECTED: Color32 = Color32::from_rgb(37, 39, 60);
const SUCCESS: Color32 = Color32::from_rgb(129, 194, 158);
const ERROR: Color32 = Color32::from_rgb(238, 148, 148);
const ROW: f32 = 30.0;

pub(super) enum TreeAction {
    Expand(usize),
    Select(usize),
    Open(usize),
    Focus(usize, bool),
    SelectAll,
    Clear,
    Retry,
    Back,
    Parent,
}

pub(super) enum Navigation {
    Back,
    Parent,
    Go(usize),
}

pub(super) fn configure(context: &Context) {
    let mut style = egui::Style::default();
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(15.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(19.0));
    style.spacing.interact_size = vec2(26.0, 28.0);
    style.spacing.item_spacing = vec2(8.0, 6.0);
    style.spacing.button_padding = vec2(9.0, 4.0);
    style.animation_time = 0.0;
    let visuals = &mut style.visuals;
    *visuals = egui::Visuals::dark();
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = BACKGROUND;
    visuals.faint_bg_color = SURFACE;
    visuals.override_text_color = Some(TEXT);
    visuals.weak_text_color = Some(MUTED);
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.selection.bg_fill = SELECTED;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    for (widget, fill, outline) in [
        (&mut visuals.widgets.inactive, SURFACE, BORDER),
        (
            &mut visuals.widgets.hovered,
            Color32::from_rgb(32, 32, 34),
            ACCENT,
        ),
        (&mut visuals.widgets.active, SELECTED, ACCENT),
        (&mut visuals.widgets.open, SELECTED, ACCENT),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, outline);
        widget.fg_stroke = Stroke::new(1.0, TEXT);
        widget.corner_radius = egui::CornerRadius::same(5);
        widget.expansion = 0.0;
    }
    context.set_style(style);
}

impl Fenrir {
    pub(super) fn show(&mut self, context: &Context, frame: &eframe::Frame) {
        egui::TopBottomPanel::top("toolbar")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(14, 9)),
            )
            .show(context, |ui| self.toolbar(ui));
        egui::TopBottomPanel::bottom("transfer")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(14, 8)),
            )
            .show(context, |ui| self.transfer_bar(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BACKGROUND).inner_margin(Margin::same(10)))
            .show(context, |ui| self.browsers(ui, frame));
        self.overlays(context);
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let mut selected = self.selected.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Fenrir Storage").heading().strong());
            ui.separator();
            let device_name = |device: &Device| display_text(adb::friendly_model(&device.model, None));
            let selected_text = self.capabilities.as_ref().map(|caps| display_text(&caps.name))
                .or_else(|| self.device().map(device_name)).unwrap_or_else(|| "No Android device".into());
            egui::ComboBox::from_id_salt("device")
                .width(155.0)
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    for device in &self.devices {
                        ui.selectable_value(&mut selected, Some(device.serial.clone()), device_name(device))
                            .on_hover_text(format!("Select this device. {} via {}.\nSerial: {}", device.state.label(), device.connection, display_text(&device.serial)));
                    }
                    if self.devices.is_empty() { ui.weak("Connect an Android device to browse its storage."); }
                }).response.on_hover_text("Choose the Android device shown in the left pane. Switching devices clears its folder cache and selection.");
            if let Some(device) = self.device() {
                let connection = self.capabilities.as_ref().map_or(device.connection, |caps| caps.connection);
                ui.label(RichText::new(if let Some(caps) = &self.capabilities {
                    format!("Android {} · {connection}", display_text(&caps.android))
                } else { connection.into() }).color(MUTED))
                    .on_hover_text("Android version and ADB transport. Unknown means ADB supplied no reliable transport identifier.");
            }
            let status = self.device().map_or("Disconnected", |device| device.state.label());
            let authorized = self.device().is_some_and(|device| device.state == DeviceState::Authorized);
            ui.label(RichText::new(status).color(if authorized { SUCCESS } else { MUTED }))
                .on_hover_text("ADB authorization controls whether Fenrir can read storage on this device.");
            let root_verified = self.capabilities.as_ref().is_some_and(|caps| caps.root == Root::Verified);
            ui.label(RichText::new(if root_verified { "Root verified" } else if self.probe_pending { "Checking root…" } else { "Root unavailable" })
                .color(if root_verified { SUCCESS } else { MUTED }))
                .on_hover_text("Verified root can read storage directly. Shared storage works without root. Denied or timed-out prompts are not retried in this session.");
            ui.menu_button("Device details", |ui| self.device_details(ui))
                .response.on_hover_text("Show the model ID, serial, ADB version, storage access and TAR support.");
            ui.separator();
            if action(ui, "Refresh devices", !self.refresh_pending && !self.probe_pending,
                "Refresh the device list and revalidate storage. Clears the Android folder cache.",
                "ADB is already checking this device.").clicked()
            {
                self.refresh_devices();
            }
            if action(ui, "History", true, "Show this backup directory’s records and browsing timings.", "").clicked() {
                self.open_history();
            }
            if action(ui, "Settings", true, "Adjust hidden-file visibility and interface scaling.", "").clicked() {
                self.show_settings = true;
            }
        });
        if selected != self.selected {
            self.selected = selected;
            self.probe_selected();
        }
    }

    fn device_details(&self, ui: &mut Ui) {
        ui.set_min_width(285.0);
        ui.label(RichText::new("Device details").strong());
        ui.separator();
        detail(
            ui,
            "ADB",
            &self.adb_status,
            "Version of the Android Debug Bridge client.",
        );
        detail(
            ui,
            "Updates",
            if self.watching {
                "Live notifications"
            } else {
                "Manual refresh"
            },
            "ADB device-change notifications refresh the list on connect, disconnect or authorization changes.",
        );
        if let Some(device) = self.device() {
            detail(
                ui,
                "Serial",
                &device.serial,
                "ADB identifies this particular device by its serial.",
            );
            let model = self
                .capabilities
                .as_ref()
                .map_or(&device.model, |value| &value.model);
            detail(
                ui,
                "Model ID",
                model,
                "The exact model identifier reported by the phone.",
            );
        }
        if let Some(caps) = &self.capabilities {
            detail(
                ui,
                "Root",
                caps.root.label(),
                "UID 0 is required for direct rooted access.",
            );
            detail(
                ui,
                "Shared storage",
                access(caps.shared),
                "The standard Android internal storage view.",
            );
            detail(
                ui,
                "Root storage",
                access(caps.private),
                "Direct access to internal storage through verified root.",
            );
            detail(
                ui,
                "Native TAR",
                if caps.tar { "Available" } else { "Unavailable" },
                "TAR can batch files into an uncompressed stream. Transfers are disabled in this build.",
            );
        }
    }

    fn browsers(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let rect = ui.available_rect_before_wrap();
        let drag = resize_divider(ui, rect, &mut self.split);
        let (left, divider, right) = split_rects(rect, self.split);
        let painter = ui.painter();
        painter.rect_filled(divider, 0, BACKGROUND);
        let grip = if drag.hovered() || drag.dragged() {
            ACCENT
        } else {
            BORDER
        };
        painter.rect_filled(
            Rect::from_center_size(divider.center(), vec2(2.0, 42.0)),
            1,
            grip,
        );

        let mut android = pane_ui(ui, left, "android-pane");
        self.android_pane(&mut android, left);
        let mut windows = pane_ui(ui, right, "windows-pane");
        self.windows_pane(&mut windows, right, frame);
        ui.advance_cursor_after_rect(rect);
    }

    fn android_pane(&mut self, ui: &mut Ui, rect: Rect) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Android").heading().strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let caps = self.capabilities.as_ref();
                let (root, root_enabled, shared_enabled) = (
                    self.use_root,
                    caps.is_some_and(|caps| caps.private && caps.browse),
                    caps.is_some_and(|caps| caps.shared && caps.browse),
                );
                let direct = ui
                    .add_enabled(root_enabled, egui::Button::new("Root").selected(root))
                    .on_hover_text(
                        "Browse the internal hierarchy directly using verified root privileges.",
                    )
                    .on_disabled_hover_text(
                        "Direct access requires verified root and readable root storage.",
                    );
                let shared = ui
                    .add_enabled(shared_enabled, egui::Button::new("Shared").selected(!root))
                    .on_hover_text("Browse Android’s standard internal storage through ADB.")
                    .on_disabled_hover_text(
                        "Shared storage is unavailable on the selected device.",
                    );
                if (direct.clicked() && !root) || (shared.clicked() && root) {
                    self.use_root = !root;
                    self.reset_android();
                }
            });
        });
        if let Some(action) = breadcrumbs(ui, &self.android, "Internal storage") {
            self.navigate(Pane::Android, action);
        }
        let (heading, message) = self.android_empty();
        let actions = show_entries(ui, rect.bottom(), &mut self.android, heading, message);
        for action in actions {
            self.perform(Pane::Android, action);
        }
        let enabled = self.capabilities.as_ref().is_some_and(|caps| caps.sizes);
        let footer = pane_footer(ui, rect, &self.android, enabled, true, None);
        self.apply_footer(Pane::Android, footer);
    }

    fn windows_pane(&mut self, ui: &mut Ui, rect: Rect, frame: &eframe::Frame) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Windows").heading().strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action(
                    ui,
                    "Choose folder…",
                    !self.picker_pending,
                    "Open the native Windows folder picker for a backup location.",
                    "The native folder picker is already open.",
                )
                .clicked()
                {
                    self.pick(frame, ui.ctx());
                }
                if action(
                    ui,
                    "Refresh",
                    true,
                    "Reload drives and the current Windows folder. Clears its cached listings.",
                    "",
                )
                .clicked()
                {
                    let path = self
                        .current_windows()
                        .filter(|path| !path.as_os_str().is_empty())
                        .map(Path::to_path_buf);
                    self.reset_windows(path);
                }
            });
        });
        if let Some(action) = breadcrumbs(ui, &self.windows, "This PC") {
            self.navigate(Pane::Windows, action);
        }
        let actions = show_entries(
            ui,
            rect.bottom(),
            &mut self.windows,
            "No Windows folders to display",
            "Choose a drive or another folder above.",
        );
        for action in actions {
            self.perform(Pane::Windows, action);
        }
        let space = self.available.get(&self.windows.current).copied();
        let footer = pane_footer(ui, rect, &self.windows, true, false, space);
        self.apply_footer(Pane::Windows, footer);
    }

    fn apply_footer(&mut self, pane: Pane, footer: FooterActions) {
        if footer.clear {
            self.perform(pane, TreeAction::Clear);
        }
        if footer.all {
            self.perform(pane, TreeAction::SelectAll);
        }
        if footer.measure {
            self.measure(pane);
        }
    }

    fn current_windows(&self) -> Option<&Path> {
        self.windows
            .nodes
            .get(self.windows.current)
            .map(|node| node.entry.path.as_path())
    }

    fn transfer_bar(&mut self, ui: &mut Ui) {
        ui.columns(2, |columns| {
            let android = self
                .android
                .nodes
                .get(self.android.current)
                .map(|node| node.entry.path.as_str());
            let windows = self
                .current_windows()
                .filter(|path| !path.as_os_str().is_empty())
                .map(|path| path.display().to_string());
            let left = android.unwrap_or("Choose Android storage");
            let right = windows.as_deref().unwrap_or("Choose a Windows folder");
            columns[0]
                .add(
                    egui::Label::new(RichText::new(format!("Android  {left}")).color(MUTED))
                        .truncate(),
                )
                .on_hover_text(format!(
                    "Restore destination: {left}. Backup uses the checked Android items."
                ));
            columns[1]
                .add(
                    egui::Label::new(RichText::new(format!("Windows  {right}")).color(MUTED))
                        .truncate(),
                )
                .on_hover_text(format!(
                    "Backup destination: {right}. Restore uses the checked Windows items."
                ));
        });
        ui.horizontal_wrapped(|ui| {
            for (restore, label) in [(false, "Backup"), (true, "Restore")] {
                let disabled = self.transfer_unavailable(restore);
                let help = disabled.unwrap_or(if restore {
                    "Review settings before copying checked Windows items into the current Android directory."
                } else {
                    "Review settings before copying checked Android items into a new Windows backup folder."
                });
                if transfer_arrow(ui, label, restore, disabled.is_none(), help).clicked() {
                    self.transfer_prompt = Some(restore);
                }
            }
            ui.separator();
            if let Some(cancel) = &self.transfer_cancel {
                if let Some(progress) = self.transfer_progress {
                    let rate = progress.bytes_per_second as u64;
                    let mut message = format!("{} · {} · {}/s", progress.stage, byte_label(progress.bytes), byte_label(rate));
                    if let Some(total) = progress.total.filter(|total| *total > 0) {
                        let remaining = total.saturating_sub(progress.bytes);
                        if rate > 0 { message.push_str(&format!(" · ~{} s left", remaining / rate)); }
                        ui.add(egui::ProgressBar::new((progress.bytes as f64 / total as f64).clamp(0.0, 1.0) as f32).desired_width(150.0));
                    }
                    ui.label(message);
                } else {
                    ui.label("Preparing transfer…");
                }
                let cancelling = cancel.load(Ordering::Relaxed);
                if action(ui, if cancelling { "Cancelling…" } else { "Cancel" }, !cancelling,
                    "Stop at the next safe boundary. An incomplete transfer can leave staged data or already-published verified files.",
                    "Waiting for the transfer worker to stop.").clicked() {
                    cancel.store(true, Ordering::Relaxed);
                }
            } else if let Some(result) = &self.transfer_result {
                ui.label(RichText::new(result).color(MUTED));
            } else {
                ui.label(RichText::new("Ready when both locations and a selection are set").color(MUTED));
            }
            if let Some(notice) = &self.notice {
                ui.label(RichText::new(display_text(notice)).color(ERROR));
                if action(ui, "Dismiss", true, "Clear this status message. It remains in the session history.", "").clicked() {
                    self.notice = None;
                }
            }
        });
    }

    fn transfer_unavailable(&self, restore: bool) -> Option<&'static str> {
        if self.transfer_cancel.is_some() {
            Some("Wait for the active transfer to finish or cancel it.")
        } else if self.probe_pending
            || !self
                .device()
                .is_some_and(|device| device.state == DeviceState::Authorized)
        {
            Some("Choose an authorized Android device and wait for its capability check.")
        } else if self
            .current_windows()
            .is_none_or(|path| path.as_os_str().is_empty())
        {
            Some("Open a Windows directory first.")
        } else if self.android.nodes.get(self.android.current).is_none()
            || self.capabilities.is_none()
        {
            Some("Open an accessible Android storage location.")
        } else if restore && self.use_root {
            Some("Switch to shared storage to restore using Android's normal permissions.")
        } else if restore && self.windows.coverage_incomplete
            || !restore && self.android.coverage_incomplete
        {
            Some("Expand partially selected folders so all checked items can be resolved.")
        } else if restore && self.windows.roots.is_empty()
            || !restore && self.android.roots.is_empty()
        {
            Some("Check the files or folders in the source pane first.")
        } else {
            None
        }
    }

    fn transfer_options(&mut self, context: &Context) {
        let Some(restore) = self.transfer_prompt else {
            return;
        };
        let mut open = true;
        let mut start = false;
        let mut cancel = false;
        egui::Window::new(if restore { "Confirm restore to Android" } else { "Confirm backup to Windows" })
            .open(&mut open).collapsible(false).resizable(false).show(context, |ui| {
                let selected = if restore { self.windows.roots.len() } else { self.android.roots.len() };
                ui.label(format!("{selected} selected file(s) or folder(s)"));
                if restore {
                    if let Some(folder) = self.android.nodes.get(self.android.current) {
                        ui.label(&folder.entry.path);
                    }
                } else if let Some(folder) = self.current_windows() {
                    ui.label(folder.display().to_string());
                }
                egui::ComboBox::from_id_salt("transfer-method").selected_text(self.transfer_method.label()).show_ui(ui, |ui| {
                    for method in [Method::Auto, Method::Tar, Method::Direct] {
                        ui.selectable_value(&mut self.transfer_method, method, method.label()).on_hover_text(match method {
                            Method::Auto => "Use TAR for folders and uncompressed Direct ADB for eligible large single files.",
                            Method::Tar => "Stream uncompressed files and folders in batches without keeping a TAR archive.",
                            Method::Direct => "Copy one regular file using uncompressed ADB sync. Rooted reads require TAR.",
                        });
                    }
                }).response.on_hover_text("Choose how to send bytes between Windows and Android.");
                if restore {
                    egui::ComboBox::from_id_salt("restore-conflicts").selected_text(self.conflict.label()).show_ui(ui, |ui| {
                        for policy in [Conflict::Stop, Conflict::Replace, Conflict::Resume] {
                            ui.selectable_value(&mut self.conflict, policy, policy.label()).on_hover_text(match policy {
                                Conflict::Stop => "Abort before publishing if a destination file already exists.",
                                Conflict::Replace => "Replace existing regular files with verified copies. Windows source files are only read.",
                                Conflict::Resume => "Keep byte-identical destination files and stop if an existing file differs.",
                            });
                        }
                    }).response.on_hover_text("Choose what happens to existing Android files.");
                } else {
                    ui.checkbox(&mut self.verify_source, "Compare hashes with Android").on_hover_text("Read each original file again on Android and compare its SHA-256. This can take as long as another full read.");
                    ui.checkbox(&mut self.resume_backup, "Reuse files from an incomplete backup").on_hover_text("Use verified local copies for the same device and selection. The incomplete snapshot stays available separately.");
                }
                let disabled = self.transfer_unavailable(restore);
                ui.horizontal(|ui| {
                    cancel = action(ui, "Cancel", true, "Return to browsing without starting a transfer.", "").clicked();
                    start = action(ui, if restore { "Start restore" } else { "Start backup" }, disabled.is_none(),
                        "Start with the selected items, destination and settings shown above.", disabled.unwrap_or_default()).clicked();
                });
            });
        if !open || cancel || start {
            self.transfer_prompt = None;
        }
        if start {
            self.start_transfer(restore, context);
        }
    }

    fn overlays(&mut self, context: &Context) {
        self.transfer_options(context);
        let mut history = self.show_history;
        egui::Window::new("History")
            .open(&mut history)
            .default_size([570.0, 385.0])
            .vscroll(true)
            .show(context, |ui| {
                ui.weak(&self.history_notice);
                egui::Grid::new("backup-records")
                    .striped(true)
                    .show(ui, |ui| {
                        for record in &self.records {
                            ui.label(display_text(&record.name))
                                .on_hover_text(record.detail);
                            ui.label(record.state.label());
                            ui.label(record.verification);
                            ui.end_row();
                        }
                    });
                ui.separator();
                ui.strong("Session activity");
                for item in &self.diagnostics {
                    ui.label(item);
                }
                if self.diagnostics.is_empty() {
                    ui.weak("No events yet.");
                }
            });
        self.show_history = history;

        let mut settings = self.show_settings;
        egui::Window::new("Settings").open(&mut settings).default_width(340.0)
            .resizable(false).show(context, |ui| {
                if ui.checkbox(&mut self.android_hidden, "Show hidden Android items")
                    .on_hover_text("Include names beginning with a dot in the Android pane. Selections already made are retained.").changed()
                {
                    self.android.set_hidden(self.android_hidden);
                }
                if ui.checkbox(&mut self.windows_hidden, "Show hidden Windows items")
                    .on_hover_text("Include names beginning with a dot and items marked Hidden by Windows. Selections already made are retained.").changed()
                {
                    self.windows.set_hidden(self.windows_hidden);
                }
                ui.separator();
                let mut zoom = context.zoom_factor();
                if ui.add(egui::Slider::new(&mut zoom, 0.85..=1.25).text("Interface scale"))
                    .on_hover_text("Adjust text and control sizes on top of the Windows display scale.").changed()
                {
                    context.set_zoom_factor(zoom);
                }
                ui.weak("Tab moves between controls. In a folder list, use ↑ and ↓, Enter to open, Space to select, and Backspace to go back.");
            });
        self.show_settings = settings;
    }
}

fn detail(ui: &mut Ui, name: &str, value: &str, help: &str) {
    ui.horizontal(|ui| {
        ui.weak(name).on_hover_text(help);
        ui.label(display_text(value)).on_hover_text(help);
    });
}

fn access(readable: bool) -> &'static str {
    if readable { "Readable" } else { "Unavailable" }
}

fn action(ui: &mut Ui, label: &str, enabled: bool, help: &str, disabled: &str) -> Response {
    ui.add_enabled(enabled, egui::Button::new(label))
        .on_hover_text(help)
        .on_disabled_hover_text(disabled)
}

fn resize_divider(ui: &mut Ui, rect: Rect, split: &mut f32) -> Response {
    let (_, divider, _) = split_rects(rect, *split);
    let drag = ui
        .interact(divider, ui.id().with("divider"), Sense::drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag the divider to change the width of both panes.");
    if (drag.dragged() || drag.drag_stopped())
        && let Some(pointer) = ui.input(|input| input.pointer.latest_pos())
    {
        *split = ((pointer.x - rect.left() - 5.0) / (rect.width() - 10.0).max(1.0)).clamp(0.0, 1.0);
    }
    drag
}

fn split_rects(rect: Rect, split: f32) -> (Rect, Rect, Rect) {
    let space = (rect.width() - 10.0).max(0.0);
    let min = 299.0_f32.min(space * 0.5);
    let edge = rect.left() + (space * split).clamp(min, space - min);
    let left = Rect::from_min_max(rect.min, pos2(edge, rect.bottom()));
    let divider = Rect::from_min_max(pos2(edge, rect.top()), pos2(edge + 10.0, rect.bottom()));
    let right = Rect::from_min_max(pos2(divider.right(), rect.top()), rect.max);
    (left, divider, right)
}

fn pane_ui(ui: &mut Ui, rect: Rect, id: &str) -> Ui {
    ui.painter()
        .rect(rect, 6, PANEL, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect.shrink(10.0))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
    child
}

fn breadcrumbs<K: Clone + Eq + std::hash::Hash>(
    ui: &mut Ui,
    tree: &Tree<K>,
    placeholder: &str,
) -> Option<Navigation> {
    let mut navigation = None;
    ui.horizontal(|ui| {
        if action(
            ui,
            "Back",
            tree.can_back(),
            "Return to the previously opened folder in this pane.",
            "No earlier folder in this pane.",
        )
        .clicked()
        {
            navigation = Some(Navigation::Back);
        }
        if action(
            ui,
            "Up",
            tree.nodes
                .get(tree.current)
                .is_some_and(|node| node.parent.is_some()),
            "Open the parent directory.",
            "Already at the top of this storage.",
        )
        .clicked()
        {
            navigation = Some(Navigation::Parent);
        }
        let mut ancestry = Vec::new();
        let mut index = tree.nodes.get(tree.current).map(|_| tree.current);
        while let Some(id) = index {
            ancestry.push(id);
            index = tree.nodes[id].parent;
        }
        ancestry.reverse();
        if ancestry.is_empty() {
            ui.weak(placeholder);
            return;
        }
        if ancestry.len() > 2 {
            ui.menu_button("…", |ui| {
                for &id in &ancestry[..ancestry.len() - 2] {
                    if ui
                        .button(display_text(&tree.nodes[id].entry.label))
                        .on_hover_text("Open this ancestor directory.")
                        .clicked()
                    {
                        navigation = Some(Navigation::Go(id));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Show the earlier directories in this path.");
        }
        for &id in &ancestry[ancestry.len().saturating_sub(2)..] {
            let name = display_text(&tree.nodes[id].entry.label);
            let available = ui.available_width();
            if available < 34.0 {
                break;
            }
            let limit = if id != tree.current {
                (available / 13.0).max(4.0) as usize
            } else {
                (available / 8.6).max(4.0) as usize
            };
            let label = shorten(&name, limit);
            if id == tree.current {
                ui.add(egui::Label::new(RichText::new(label).strong()).truncate())
                    .on_hover_text(format!(
                        "Current directory: {name}. This is also this pane’s transfer destination."
                    ));
            } else if ui
                .small_button(label)
                .on_hover_text(format!("Open parent directory: {name}."))
                .clicked()
            {
                navigation = Some(Navigation::Go(id));
            }
        }
    });
    navigation
}

fn show_entries<K: Clone + Eq + std::hash::Hash>(
    ui: &mut Ui,
    bottom: f32,
    tree: &mut Tree<K>,
    heading: &str,
    empty: &str,
) -> Vec<TreeAction> {
    let mut actions = Vec::new();
    let focus_id = ui.id().with("keyboard");
    let keyboard = ui.memory(|memory| memory.has_focus(focus_id));
    if keyboard && let Some(action) = keyboard_action(ui, tree) {
        actions.push(action);
    }
    ui.add_space(2.0);
    let width = ui.available_width();
    let (header, _) = ui.allocate_exact_size(vec2(width, 27.0), Sense::hover());
    ui.interact(header, focus_id, Sense::focusable_noninteractive());
    ui.painter().rect_filled(header, 3, SURFACE);
    let (_, size_column, date_column) = row_columns(header, 0);
    text_at(
        ui,
        header.left() + 10.0,
        header.center().y,
        "Name",
        MUTED,
        Align2::LEFT_CENTER,
        13.0,
    );
    if let Some(x) = size_column {
        text_at(
            ui,
            x,
            header.center().y,
            "Size",
            MUTED,
            Align2::RIGHT_CENTER,
            13.0,
        );
    }
    if let Some(x) = date_column {
        text_at(
            ui,
            x,
            header.center().y,
            "Modified (UTC)",
            MUTED,
            Align2::RIGHT_CENTER,
            13.0,
        );
    }
    let height = (bottom - ui.cursor().top() - 52.0).max(55.0);
    let current = tree.nodes.get(tree.current);
    if tree.visible.is_empty() {
        let (title, detail) = if let Some(error) = current.and_then(|node| node.error.as_deref()) {
            ("Could not open this folder", error)
        } else if current.is_some_and(|node| node.loading) {
            (
                "Loading folder…",
                "Reading this directory’s immediate contents.",
            )
        } else if current.is_some_and(|node| node.children.is_some()) {
            (
                "No visible items",
                "This folder is empty or its contents are hidden by Settings.",
            )
        } else {
            (heading, empty)
        };
        ui.allocate_ui(vec2(width, height), |ui| {
            ui.add_space((height * 0.42 - 20.0).max(8.0));
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(title).size(17.0).strong());
                ui.weak(detail);
                if current.is_some_and(|node| node.error.is_some())
                    && action(
                        ui,
                        "Retry",
                        true,
                        "Request another listing of this folder.",
                        "",
                    )
                    .clicked()
                {
                    actions.push(TreeAction::Retry);
                }
            });
        });
        return actions;
    }

    let scroll_id = ui.id().with(("scroll-y", tree.current));
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("entries", tree.current))
        .auto_shrink([false, false])
        .max_height(height)
        .animated(false);
    if tree.scroll_to_cursor {
        if let Some(row) = tree
            .visible
            .iter()
            .position(|&(index, _)| Some(index) == tree.cursor)
        {
            let previous = ui
                .data(|data| data.get_temp::<f32>(scroll_id))
                .unwrap_or(0.0);
            let target = row as f32 * ROW;
            if target < previous || target + ROW > previous + height {
                area = area.vertical_scroll_offset(if target < previous {
                    target
                } else {
                    (target + ROW - height).max(0.0)
                });
            }
        }
        tree.scroll_to_cursor = false;
    }
    let output = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            area.show_rows(ui, ROW, tree.visible.len(), |ui, rows| {
                for row in rows {
                    let (index, depth) = tree.visible[row];
                    let action = entry_row(ui, index, depth, tree);
                    if let Some(action) = action {
                        ui.memory_mut(|memory| memory.request_focus(focus_id));
                        actions.push(action);
                    }
                }
            })
        })
        .inner;
    ui.data_mut(|data| data.insert_temp(scroll_id, output.state.offset.y));
    actions
}

fn keyboard_action<K: Clone + Eq + std::hash::Hash>(
    ui: &mut Ui,
    tree: &Tree<K>,
) -> Option<TreeAction> {
    let row = tree
        .cursor
        .and_then(|index| tree.visible.iter().position(|&(item, _)| item == index));
    let index = row
        .and_then(|row| tree.visible.get(row))
        .map(|&(index, _)| index);
    ui.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Backspace) {
            return Some(TreeAction::Back);
        }
        if input.consume_key(Modifiers::ALT, Key::ArrowUp) {
            return Some(TreeAction::Parent);
        }
        if input.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::A) {
            return Some(TreeAction::Clear);
        }
        if input.consume_key(Modifiers::CTRL, Key::A) {
            return Some(TreeAction::SelectAll);
        }
        for (key, target) in [
            (Key::ArrowUp, row.unwrap_or(0).saturating_sub(1)),
            (Key::ArrowDown, row.map_or(0, |row| row + 1)),
            (Key::Home, 0),
            (Key::End, tree.visible.len().saturating_sub(1)),
        ] {
            if input.consume_key(Modifiers::NONE, key) {
                return tree
                    .visible
                    .get(target.min(tree.visible.len().saturating_sub(1)))
                    .map(|&(index, _)| TreeAction::Focus(index, true));
            }
        }
        let index = index?;
        let node = &tree.nodes[index];
        if input.consume_key(Modifiers::NONE, Key::Space) {
            return Some(TreeAction::Select(index));
        }
        if input.consume_key(Modifiers::NONE, Key::Enter) && node.entry.expandable {
            return Some(TreeAction::Open(index));
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowRight) && node.entry.expandable {
            if !node.open {
                return Some(TreeAction::Expand(index));
            }
            if let Some(row) = row
                && let Some(&(child, _)) = tree.visible.get(row + 1)
                && tree.nodes[child].parent == Some(index)
            {
                return Some(TreeAction::Focus(child, true));
            }
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
            if node.open {
                return Some(TreeAction::Expand(index));
            }
            if let Some(parent) = node.parent
                && parent != tree.current
            {
                return Some(TreeAction::Focus(parent, true));
            }
        }
        None
    })
}

fn row_columns(rect: Rect, depth: usize) -> (f32, Option<f32>, Option<f32>) {
    let indent = (depth as f32 * 17.0).min(rect.width() * 0.25);
    let date = (rect.width() >= 425.0).then(|| rect.right() - 13.0);
    let size =
        (rect.width() >= 242.0).then(|| rect.right() - if date.is_some() { 128.0 } else { 13.0 });
    (rect.left() + indent, size, date)
}

fn row_targets(rect: Rect, depth: usize) -> [Rect; 3] {
    let (left, size, _) = row_columns(rect, depth);
    let first = rect.with_min_x(left + 3.0).with_max_x(left + 28.0);
    let check = rect.with_min_x(left + 28.0).with_max_x(left + 54.0);
    let name = rect
        .with_min_x(left + 54.0)
        .with_max_x(size.map_or(rect.right(), |x| x - 74.0).max(left + 55.0));
    [first, check, name]
}

fn entry_row<K: Clone + Eq + std::hash::Hash>(
    ui: &mut Ui,
    index: usize,
    depth: usize,
    tree: &Tree<K>,
) -> Option<TreeAction> {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let node = &tree.nodes[index];
    let folder = node.entry.expandable;
    let center = row.center().y;
    let [chevron, checkbox, name] = row_targets(row, depth);
    let id = ui.id().with(index);
    let expand = folder.then(|| {
        ui.interact(chevron, id.with("expand"), Sense::click())
            .on_hover_text(if node.open {
                "Collapse this folder. Checked items stay selected."
            } else {
                "Expand this folder and load its immediate contents if needed."
            })
    });
    let select = ui.interact(checkbox, id.with("check"), Sense::click())
        .on_hover_text(if folder { "Select this folder recursively or clear its selection. A dash indicates a partial selection." } else { "Include this file in the transfer selection." });
    let label = display_text(&node.entry.label);
    let status = if let Some(error) = &node.error {
        format!("\n{error}")
    } else if node.open && node.children.as_ref().is_some_and(Vec::is_empty) {
        "\nThis folder is empty.".into()
    } else if let Some(ms) = node.listing_ms {
        format!("\nLast listing: {ms} ms. Reopening uses the session cache.")
    } else {
        String::new()
    };
    let click = ui
        .interact(name, id.with("name"), Sense::click())
        .on_hover_text(format!(
            "{label}\n{} · {}{}\n{}",
            node.entry
                .bytes
                .map_or_else(|| "Size on demand".into(), byte_label),
            node.entry
                .modified
                .map_or_else(|| "Modification date unavailable".into(), utc_date),
            status,
            if folder {
                "Double-click to open this directory."
            } else {
                "Click to focus this file. Use the checkbox to select it."
            }
        ));
    let checked = tree.check(index);
    let focused = tree.cursor == Some(index);
    let painter = ui.painter();
    if checked == Check::On {
        painter.rect_filled(row, 3, SELECTED);
    } else if ui.input(|input| {
        input
            .pointer
            .hover_pos()
            .is_some_and(|pos| row.contains(pos))
    }) {
        painter.rect_filled(row, 3, SURFACE);
    }
    if focused {
        painter.rect_stroke(
            row.shrink(0.5),
            3,
            Stroke::new(1.0, ACCENT),
            StrokeKind::Inside,
        );
    }

    if folder {
        let point = chevron.center();
        let points = if node.open {
            [
                point + vec2(-4.0, -2.0),
                point + vec2(0.0, 2.0),
                point + vec2(4.0, -2.0),
            ]
        } else {
            [
                point + vec2(-2.0, -4.0),
                point + vec2(2.0, 0.0),
                point + vec2(-2.0, 4.0),
            ]
        };
        painter.add(Shape::line(points.to_vec(), Stroke::new(1.5, TEXT)));
    }
    let tick = Rect::from_center_size(checkbox.center(), vec2(14.0, 14.0));
    painter.rect(
        tick,
        3,
        if checked == Check::On {
            ACCENT
        } else {
            SURFACE
        },
        Stroke::new(
            1.0,
            if checked != Check::Off || select.hovered() {
                ACCENT
            } else {
                MUTED
            },
        ),
        StrokeKind::Inside,
    );
    if checked == Check::On {
        let point = tick.center();
        painter.add(Shape::line(
            vec![
                point + vec2(-4.0, 0.0),
                point + vec2(-1.0, 3.0),
                point + vec2(4.0, -3.0),
            ],
            Stroke::new(1.6, BACKGROUND),
        ));
    } else if checked == Check::Mixed {
        painter.line_segment(
            [
                tick.center() - vec2(4.0, 0.0),
                tick.center() + vec2(4.0, 0.0),
            ],
            Stroke::new(2.0, ACCENT),
        );
    }
    let icon = pos2(name.left() + 11.0, center);
    if folder {
        painter.rect_filled(
            Rect::from_min_size(icon + vec2(-8.0, -7.0), vec2(10.0, 7.0)),
            2,
            ACCENT.gamma_multiply(0.8),
        );
        painter.rect_filled(
            Rect::from_min_size(icon + vec2(-8.0, -4.0), vec2(17.0, 11.0)),
            2,
            if node.open {
                ACCENT
            } else {
                ACCENT.gamma_multiply(0.8)
            },
        );
    } else {
        let file = Rect::from_center_size(icon, vec2(11.0, 14.0));
        painter.rect_stroke(file, 2, Stroke::new(1.2, MUTED), StrokeKind::Inside);
        painter.line_segment(
            [icon + vec2(-2.5, 0.0), icon + vec2(2.5, 0.0)],
            Stroke::new(1.0, MUTED),
        );
    }
    let title = if node.loading {
        format!("{label}  ·  Loading…")
    } else if node.error.is_some() {
        format!("{label}  ·  Unavailable")
    } else {
        label
    };
    let label_painter = painter.with_clip_rect(name.intersect(ui.clip_rect()));
    label_painter.text(
        pos2(name.left() + 25.0, center),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(15.0),
        if node.error.is_some() { ERROR } else { TEXT },
    );
    let (_, size, date) = row_columns(row, depth);
    if let Some(x) = size {
        text_at(
            ui,
            x,
            center,
            &node.entry.bytes.map_or_else(|| "—".into(), byte_label),
            MUTED,
            Align2::RIGHT_CENTER,
            13.0,
        );
    }
    if let Some(x) = date {
        text_at(
            ui,
            x,
            center,
            &node.entry.modified.map_or_else(|| "—".into(), utc_date),
            MUTED,
            Align2::RIGHT_CENTER,
            13.0,
        );
    }

    if expand.is_some_and(|response| response.clicked()) {
        Some(TreeAction::Expand(index))
    } else if select.clicked() {
        Some(TreeAction::Select(index))
    } else if click.double_clicked() && folder {
        Some(TreeAction::Open(index))
    } else if click.clicked() {
        Some(TreeAction::Focus(index, false))
    } else {
        None
    }
}

#[derive(Default)]
struct FooterActions {
    clear: bool,
    all: bool,
    measure: bool,
}

fn pane_footer<K: Clone + Eq + std::hash::Hash>(
    ui: &mut Ui,
    rect: Rect,
    tree: &Tree<K>,
    can_measure: bool,
    estimated: bool,
    free: Option<u64>,
) -> FooterActions {
    let footer = Rect::from_min_max(
        pos2(rect.left() + 10.0, rect.bottom() - 45.0),
        pos2(rect.right() - 10.0, rect.bottom() - 7.0),
    );
    ui.painter().line_segment(
        [footer.left_top(), footer.right_top()],
        Stroke::new(1.0, BORDER),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt("footer")
            .max_rect(footer.shrink2(vec2(0.0, 5.0))),
    );
    child.set_clip_rect(footer.intersect(ui.clip_rect()));
    let mut actions = FooterActions::default();
    child.horizontal(|ui| {
        let folders = tree.roots.iter().filter(|&&index| tree.nodes[index].entry.expandable).count();
        let files = tree.roots.len() - folders;
        ui.label(RichText::new(format!("{folders} dirs · {files} files")).color(MUTED))
            .on_hover_text("Checked selection across this pane. Nested selections are counted only once, and excluded children are omitted.");
        let total = if tree.measurement_pending { "Measuring…".into() }
            else if let Some(size) = tree.total { format!("{}{}", if estimated && folders > 0 { "≈ " } else { "" }, byte_label(size)) }
            else { "Unmeasured".into() };
        ui.label(total).on_hover_text(if estimated { "Known file bytes plus measured directory disk usage, which is approximate." } else { "Combined size of selected files and directories." });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            actions.clear = action(ui, "Clear", tree.has_selection(), "Deselect all items in this pane.", "Nothing is selected in this pane.").clicked();
            actions.all = action(ui, "All", !tree.visible.is_empty(), "Select the listed folders recursively and files in the current directory.", "No items are listed.").clicked();
            actions.measure = action(ui, "Size", can_measure && !tree.coverage_incomplete && !tree.roots.is_empty() && !tree.measurement_pending && tree.total.is_none(),
                "Measure the selected directories on demand. Large directories can take time.",
                "Select unmeasured directories on readable storage, or wait for measurement to finish.").clicked();
            if ui.available_width() > 63.0
                && let Some(free) = free
            {
                ui.add(egui::Label::new(RichText::new(format!("{} free", byte_label(free))).color(MUTED)).truncate())
                    .on_hover_text("Space available to the current Windows user at this destination.");
            }
        });
    });
    actions
}

fn transfer_arrow(
    ui: &mut Ui,
    label: &str,
    reverse: bool,
    enabled: bool,
    help: &str,
) -> egui::Response {
    let response = ui
        .add_enabled(enabled, egui::Button::new("").min_size(vec2(110.0, 29.0)))
        .on_hover_text(help)
        .on_disabled_hover_text(help);
    let color = if enabled { TEXT } else { MUTED };
    let center = response.rect.center();
    let (x, direction) = if reverse {
        (center.x - 34.0, -1.0)
    } else {
        (center.x + 34.0, 1.0)
    };
    ui.painter().arrow(
        pos2(x - direction * 5.0, center.y),
        vec2(direction * 10.0, 0.0),
        Stroke::new(1.3, color),
    );
    text_at(
        ui,
        center.x + if reverse { 7.0 } else { -7.0 },
        center.y,
        label,
        color,
        Align2::CENTER_CENTER,
        14.0,
    );
    response
}

fn text_at(ui: &Ui, x: f32, y: f32, text: &str, color: Color32, anchor: Align2, size: f32) {
    ui.painter()
        .text(pos2(x, y), anchor, text, FontId::proportional(size), color);
}

fn display_text(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { '�' } else { ch })
        .take(360)
        .collect()
}

fn shorten(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut prefix: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        prefix.push('…');
    }
    prefix
}

fn byte_label(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= 1024 * MIB {
        format!("{:.1} GiB", bytes as f64 / (1024 * MIB) as f64)
    } else if bytes >= MIB {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn utc_date(seconds: i64) -> String {
    // Gregorian calendar decomposition from the Unix day number.
    let day = seconds.div_euclid(86_400) + 719_468;
    let era = day.div_euclid(146_097);
    let day_of_era = day.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let month = month_index + if month_index < 10 { 3 } else { -9 };
    let month_day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{month_day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_panes_fill_small_and_large_windows() {
        for size in [vec2(740.0, 460.0), vec2(1640.0, 920.0)] {
            let available = Rect::from_min_size(pos2(0.0, 0.0), size);
            for ratio in [0.05, 0.5, 0.95] {
                let (left, divider, right) = split_rects(available, ratio);
                assert_eq!((left.height(), right.height()), (size.y, size.y));
                assert!((left.width() + divider.width() + right.width() - size.x).abs() < 0.1);
                assert!(left.width() >= 299.0 && right.width() >= 299.0);
            }
        }
    }

    #[test]
    fn divider_drag_changes_both_pane_widths() {
        let context = Context::default();
        let mut split = 0.5;
        let run = |events, split: &mut f32| {
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 620.0))),
                    events,
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        resize_divider(ui, ui.available_rect_before_wrap(), split);
                    });
                },
            );
        };
        let start = pos2(550.0, 270.0);
        let end = pos2(418.0, 270.0);
        run(vec![egui::Event::PointerMoved(start)], &mut split);
        run(
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            &mut split,
        );
        run(vec![egui::Event::PointerMoved(end)], &mut split);
        run(
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
            &mut split,
        );
        assert!((0.33..0.42).contains(&split));
    }

    #[test]
    fn folder_controls_have_independent_targets() {
        let [expand, check, name] =
            row_targets(Rect::from_min_size(pos2(0.0, 0.0), vec2(435.0, ROW)), 2);
        assert!(expand.right() <= check.left());
        assert!(check.right() <= name.left());
        assert!(name.width() > 45.0);
    }

    #[test]
    fn headless_workspace_scrolls_only_the_hovered_pane() {
        let context = Context::default();
        configure(&context);
        let mut left = Tree::default();
        let mut right = Tree::default();
        for tree in [&mut left, &mut right] {
            tree.reset(Some(Entry::folder("root".to_owned(), "Root".into())));
            let entries = (0..90)
                .map(|index| {
                    let name = format!("Folder {index:02}");
                    Entry::folder(name.clone(), name)
                })
                .collect();
            tree.set_children(0, Ok(entries), 1);
        }
        let paint = |events, left: &mut Tree<String>, right: &mut Tree<String>| {
            let mut offsets = (0.0_f32, 0.0_f32);
            let output = context.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 620.0))),
                    events,
                    ..Default::default()
                },
                |context| {
                    egui::CentralPanel::default().show(context, |ui| {
                        let (first, _, second) = split_rects(ui.available_rect_before_wrap(), 0.5);
                        let mut android = pane_ui(ui, first, "android-fixture");
                        let mut windows = pane_ui(ui, second, "windows-fixture");
                        show_entries(&mut android, first.bottom(), left, "Android", "");
                        show_entries(&mut windows, second.bottom(), right, "Windows", "");
                        offsets.0 = context
                            .data(|data| data.get_temp(android.id().with(("scroll-y", 0_usize))))
                            .unwrap();
                        offsets.1 = context
                            .data(|data| data.get_temp(windows.id().with(("scroll-y", 0_usize))))
                            .unwrap();
                    });
                },
            );
            assert!(!output.shapes.is_empty());
            offsets
        };
        assert_eq!(paint(Vec::new(), &mut left, &mut right), (0.0, 0.0));
        let wheel = vec![
            egui::Event::PointerMoved(pos2(100.0, 175.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -260.0),
                modifiers: Modifiers::NONE,
            },
        ];
        let _ = paint(wheel, &mut left, &mut right);
        let (android_offset, windows_offset) = paint(Vec::new(), &mut left, &mut right);
        assert!(android_offset > 0.0);
        assert_eq!(windows_offset, 0.0);
    }

    #[test]
    fn timestamps_display_as_utc_calendar_dates() {
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(-1), "1969-12-31");
        assert_eq!(utc_date(1_709_164_800), "2024-02-29");
    }
}

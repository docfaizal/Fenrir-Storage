#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use eframe::egui;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

fn workspace_path(launcher: &Path) -> PathBuf {
    launcher
        .with_file_name("workspace")
        .join("fenrir-storage.exe")
}

fn open_workspace(path: &Path) -> io::Result<Child> {
    let mut command = Command::new(path);
    command
        .arg("gui")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command.spawn()
}

#[derive(Default)]
struct Launcher {
    workspace: Option<Child>,
    error: Option<String>,
}

impl eframe::App for Launcher {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(child) = &mut self.workspace {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.workspace = None;
                    if !status.success() {
                        self.error = Some(format!("The transfer workspace exited with {status}."));
                    }
                }
                Ok(None) => context.request_repaint_after(Duration::from_millis(500)),
                Err(error) => {
                    self.workspace = None;
                    self.error = Some(error.to_string());
                }
            }
        }

        egui::CentralPanel::default().show(context, |ui| {
            ui.heading("Fenrir Storage");
            ui.label("Back up, push, and restore folders on a connected Android device.");
            ui.add_space(12.0);
            if ui
                .add_enabled(
                    self.workspace.is_none(),
                    egui::Button::new("Open transfer workspace"),
                )
                .clicked()
            {
                let result =
                    std::env::current_exe().and_then(|exe| open_workspace(&workspace_path(&exe)));
                match result {
                    Ok(child) => {
                        self.workspace = Some(child);
                        self.error = None;
                        context.request_repaint_after(Duration::from_millis(500));
                    }
                    Err(error) => {
                        self.error = Some(format!(
                            "Could not open the transfer workspace. Extract the full Windows artifact. {error}"
                        ));
                    }
                }
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
    }
}

fn main() -> eframe::Result {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--check-package")
    {
        let exe = std::env::current_exe().expect("locate the launcher");
        assert!(workspace_path(&exe).is_file(), "missing bundled workspace");
        return Ok(());
    }

    eframe::run_native(
        "Fenrir Storage",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([460.0, 190.0]),
            ..Default::default()
        },
        Box::new(|_| Ok(Box::<Launcher>::default())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_workspace_relative_to_the_launcher() {
        assert_eq!(
            workspace_path(Path::new("portable/Fenrir-Desktop.exe")),
            Path::new("portable")
                .join("workspace")
                .join("fenrir-storage.exe"),
        );
    }
}

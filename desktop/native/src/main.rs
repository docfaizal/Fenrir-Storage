#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod adb;
mod browser;
mod transfer;
mod ui;
mod worker;

fn main() -> eframe::Result {
    ui::run()
}

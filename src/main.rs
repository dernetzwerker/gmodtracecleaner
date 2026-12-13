#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod cleaner;
mod config;
mod i18n;
mod theme;

use eframe::egui;

// Window icon (64x64 RGBA, generated from assets/icon.ico)
fn icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("../assets/icon_64.rgba").to_vec(), width: 64, height: 64 }
}

// Entry point: creates the window and starts the app
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Garry's Mod Cleaner")
            .with_app_id("gmod-cleaner")
            .with_inner_size([900.0, 820.0])
            .with_min_inner_size([680.0, 560.0])
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native("Garry's Mod Cleaner", options, Box::new(|cc| Ok(Box::new(app::CleanerApp::new(cc)))))
}

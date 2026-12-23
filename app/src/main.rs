//! FlatterScan's window: scan, look, trim, save.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod crop;
mod dialogs;
mod export;
mod gui;
mod look;
mod scanner;
mod sheet;
mod store;
mod work;

use eframe::egui;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("FlatterScan {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // One at a time: two would write over each other's list of scans.
    let _ = std::fs::create_dir_all(store::dir());
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(store::dir().join("lock"));
    if !lock.as_ref().is_ok_and(|f| f.try_lock().is_ok()) {
        let text = if lock.is_ok() { "FlatterScan is already running.".to_string() } else { format!("Couldn't use the folder {}.", store::dir().display()) };
        eprintln!("{text}");
        let _ = rfd::MessageDialog::new().set_title("FlatterScan").set_description(text).show();
        return;
    }
    let icon = image::load_from_memory(include_bytes!("../packaging/icon-1024.png")).map(|i| i.thumbnail(512, 512).into_rgba8());
    let icon = icon.map(|i| egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FlatterScan")
            .with_app_id("flatterscan")
            .with_inner_size([1180.0, 860.0])
            .with_min_inner_size([860.0, 640.0])
            .with_drag_and_drop(true)
            .with_icon(std::sync::Arc::new(icon)),
        persist_window: true,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("FlatterScan", options, Box::new(|cc| Ok(Box::new(gui::App::new(cc))))) {
        eprintln!("FlatterScan couldn't open its window: {e}");
    }
}

//! FlatterScan's window: scan, look, trim, save.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod crop;
mod dialogs;
mod export;
mod gui;
mod look;
mod preview;
mod scanner;
mod sheet;
mod store;
mod update;
#[cfg(any(windows, test))]
mod wia;
mod work;

use eframe::egui;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("FlatterScan {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    update::clean_up();
    if std::env::args().nth(1).as_deref() == Some("--update") {
        match work::update_now() {
            Ok(Some(v)) => println!("Updated to {v}."),
            Ok(None) => println!("FlatterScan {} is up to date.", update::VERSION),
            Err(e) => {
                eprintln!("Couldn't update: {e:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--scanners") {
        match scanner::find_all(true) {
            Ok(l) => l.iter().for_each(|s| println!("{}  {}", s.name, s.url)),
            Err(e) => eprintln!("{e:#}"),
        }
        return;
    }
    // One at a time: two would write over each other's list of scans.
    let _ = std::fs::create_dir_all(store::dir());
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(store::dir().join("lock"));
    // After an update the copy before this one may need a moment to close.
    let tries = if std::env::var_os("FLATTERSCAN_RESTART").is_some() { 100 } else { 1 };
    let free = lock.as_ref().is_ok_and(|f| {
        (0..tries).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            f.try_lock().is_ok()
        })
    });
    // The programs Edit starts shouldn't be told about it.
    std::env::remove_var("FLATTERSCAN_RESTART");
    if !free {
        let text = if lock.is_ok() { "FlatterScan is already running.".to_string() } else { format!("Couldn't use the folder {}.", store::dir().display()) };
        eprintln!("{text}");
        dialogs::with_runtime(|| rfd::MessageDialog::new().set_title("FlatterScan").set_description(text).show());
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

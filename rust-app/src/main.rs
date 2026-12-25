#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod deadzone;
mod dependencies;
mod devices;
mod hidhide;
mod scrcpy;
mod settings;
mod ui;
mod virtual_pad;
mod xinput;

use eframe::egui;
use ui::{DriftBridgeApp, Page};

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut initial_page = Page::Home;
    let mut demo_mode = false;
    let mut open_tutorial = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--page" if i + 1 < args.len() => {
                initial_page = Page::from_arg(&args[i + 1]);
                i += 1;
            }
            "--demo" => demo_mode = true,
            "--tutorial" => open_tutorial = true,
            _ => {}
        }
        i += 1;
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Nepi DriftBridge")
        .with_inner_size([1020.0, 680.0])
        .with_min_inner_size([860.0, 580.0]);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Nepi DriftBridge",
        options,
        Box::new(move |cc| Ok(Box::new(DriftBridgeApp::new(cc, initial_page, demo_mode, open_tutorial)))),
    )
}

fn load_window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../../src/WindowsControllerBridge.App/Assets/NepiDriftBridge.ico");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

//! Artisan desktop GUI. Usage: `artisan-gui [profile.alog|profile.json]`.

mod app;
mod chart;
mod format;
mod model;
mod ror;
mod theme;

use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Artisan")
            .with_inner_size([1100.0, 680.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Artisan",
        options,
        Box::new(move |cc| Ok(Box::new(app::ArtisanApp::new(cc, initial)))),
    )
}

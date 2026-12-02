//! Opens the Designer on the sample roast `profile1.alog` in a window.
//!
//! Run with `cargo run -p artisan-ui-designer --example demo`.

use artisan_designer::DesignerOptions;
use artisan_profile::Profile;
use artisan_ui::theme;
use artisan_ui_designer::DesignerView;
use eframe::egui;

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog");

struct Demo {
    view: DesignerView,
}

impl eframe::App for Demo {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| self.view.ui(ui));
        if let Some(profile) = self.view.take_profile() {
            eprintln!("created profile \"{}\" with {} points", profile.title(), profile.timex().len());
        }
    }
}

fn main() -> eframe::Result {
    let profile = Profile::load(SAMPLE).expect("sample profile loads");
    let view = DesignerView::from_profile(profile, 0, DesignerOptions::default())
        .expect("designer starts from the sample profile");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Artisan Designer")
            .with_inner_size([1100.0, 700.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Artisan Designer",
        options,
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx, false);
            Ok(Box::new(Demo { view }))
        }),
    )
}

//! Opens the Roast Properties widget on a sample profile, for checking the look and behaviour.
//!
//! Run with `cargo run -p artisan-ui-properties --example demo`.

use artisan_profile::Profile;
use artisan_ui_properties::{DialogContext, DialogResult, RoastPropertiesView};

const SAMPLE: &str = "/home/user/artisan/src/test/data/profile1.alog";

struct Demo {
    view: RoastPropertiesView,
    status: String,
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        artisan_ui::theme::apply(ui.ctx(), false);
        self.view.ui(ui);
        if let Some(result) = self.view.take_result() {
            self.status = match result {
                DialogResult::Apply(profile) => format!("applied: {} keys", profile.data.len()),
                DialogResult::Cancel => "cancelled".into(),
            };
            println!("{}", self.status);
        }
    }
}

fn main() -> eframe::Result {
    let profile = match Profile::load(SAMPLE) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cannot load {SAMPLE}: {e}");
            std::process::exit(1);
        }
    };
    let ctx = DialogContext { weight_unit: "g".into(), volume_unit: "l".into(), ..DialogContext::default() };
    let view = match RoastPropertiesView::new(&profile, ctx) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("cannot open the dialog: {e}");
            std::process::exit(1);
        }
    };
    // DEMO_HEIGHT makes the window taller, for checking the lower sections without scrolling
    let height = std::env::var("DEMO_HEIGHT").ok().and_then(|v| v.parse().ok()).unwrap_or(900.0);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Roast properties").with_inner_size([900.0, height]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Roast properties",
        options,
        Box::new(move |cc| {
            artisan_ui::theme::install_fonts(&cc.egui_ctx);
            artisan_ui::theme::apply(&cc.egui_ctx, false);
            Ok(Box::new(Demo { view, status: String::new() }))
        }),
    )
}

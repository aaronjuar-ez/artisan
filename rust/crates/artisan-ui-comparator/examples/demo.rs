//! Opens the roast comparator with the sample profile and a copy shifted 90 s along
//! the time axis. Alignment to CHARGE should bring the two onto each other.
//!
//! Run: `cargo run -p artisan-ui-comparator --example demo`

use artisan_comparator::CompareSettings;
use artisan_profile::Profile;
use artisan_pyliteral::Value;
use artisan_ui::theme;
use artisan_ui_comparator::ComparatorView;
use eframe::egui;

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog");
const SHIFT_SECONDS: f64 = 90.0;

struct Demo {
    view: ComparatorView,
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.view.ui(ui);
    }
}

fn shifted_copy(profile: &Profile, seconds: f64) -> Profile {
    let mut copy = profile.clone();
    let times = profile.timex().into_iter().map(|t| Value::Float(t + seconds)).collect();
    copy.set("timex", Value::List(times));
    // A different batch number, so the two rows get different labels.
    copy.set("roastbatchnr", Value::Float(337.0));
    copy
}

fn main() -> eframe::Result {
    let profile = Profile::load(SAMPLE).expect("sample profile loads");
    // Artisan's RoR limits (the gui uses -10..45 deg/min). Without them the first
    // samples produce spikes of several hundred deg/min that flatten the RoR band.
    let settings = CompareSettings {
        ror_limit_flag: true,
        ror_limit_m: -10.0,
        ror_limit: 45.0,
        ..CompareSettings::default()
    };
    let mut view = ComparatorView::new(settings);
    view.add_profile(&profile, SAMPLE).expect("sample is added");
    view.add_profile(&shifted_copy(&profile, SHIFT_SECONDS), "profile1 shifted.alog")
        .expect("shifted copy is added");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Roast comparator")
            .with_inner_size([1100.0, 700.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Roast comparator",
        options,
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx, false);
            Ok(Box::new(Demo { view }))
        }),
    )
}

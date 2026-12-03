//! Runs the PID panel against a simulated first-order plant:
//! `pv' = (k * duty - (pv - ambient)) / tau`.
//!
//! Run with `cargo run -p artisan-ui-pid --example demo`. Simulated time runs
//! `SPEED` times faster than real time, and the controller ticks once per simulated second.

use artisan_pid::Gains;
use artisan_ui::format::{format_mmss, reading};
use artisan_ui::theme::{self, READOUT_SIZE};
use artisan_ui_pid::{PidController, PidPanel, PidSettings, RampSoakRow, SvMode};
use eframe::egui::{self, FontId, RichText};

/// Plant gain in degrees per percent duty.
const K: f64 = 2.0;
/// Plant time constant in seconds.
const TAU: f64 = 60.0;
/// Ambient temperature in degrees.
const AMBIENT: f64 = 25.0;
/// Simulated seconds per real second.
const SPEED: f64 = 8.0;
/// Lookahead used for the demo background curve.
const LOOKAHEAD: f64 = 30.0;

/// A slow reference rise used as the background profile.
fn background(t: f64) -> f64 {
    (AMBIENT + t * 0.075).min(180.0)
}

struct Demo {
    ctl: PidController,
    panel: PidPanel,
    pv: f64,
    heater: f64,
    t: f64,
    accum: f64,
}

impl Demo {
    fn new() -> Self {
        let mut settings = PidSettings::for_mode('C');
        settings.label = "Demo roast".to_owned();
        settings.manual_sv = 150.0;
        settings.lookahead = LOOKAHEAD as u32;
        settings.rows = vec![
            RampSoakRow { sv: 120.0, ramp: 240, soak: 180, description: "Drying".into(), ..RampSoakRow::default() },
            RampSoakRow { sv: 160.0, ramp: 300, soak: 240, description: "Maillard".into(), ..RampSoakRow::default() },
            RampSoakRow { sv: 185.0, ramp: 180, soak: 0, description: "First crack".into(), ..RampSoakRow::default() },
        ];
        let mut ctl = PidController::new(settings);
        ctl.on();
        Self { ctl, panel: PidPanel::new('C'), pv: AMBIENT, heater: 0.0, t: 0.0, accum: 0.0 }
    }

    /// One simulated second: the controller reads the plant, then the plant takes the heater duty.
    fn step(&mut self) {
        let background_sv = (self.ctl.mode() == SvMode::Background).then(|| background(self.t + LOOKAHEAD));
        let out = self.ctl.tick(self.t, Some(self.pv), background_sv);
        if let Some(duty) = out.duty {
            self.heater = duty;
        }
        if !self.ctl.is_on() {
            self.heater = 0.0;
        }
        self.pv += (K * self.heater - (self.pv - AMBIENT)) / TAU;
        self.t += 1.0;
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let dt = f64::from(ui.input(|i| i.stable_dt));
        self.accum += dt * SPEED;
        while self.accum >= 1.0 {
            self.step();
            self.accum -= 1.0;
        }
        ui.ctx().request_repaint();

        egui::Panel::right("pid")
            .exact_size(440.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        ui.vertical(|ui| {
                            self.panel.ui(ui, &mut self.ctl);
                        });
                    });
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.label(RichText::new("PV").weak());
            ui.label(RichText::new(format!("{}\u{00b0}C", reading(Some(self.pv), 1))).font(FontId::monospace(READOUT_SIZE)));
            ui.add_space(8.0);
            ui.label(RichText::new("Elapsed").weak());
            ui.label(RichText::new(format_mmss(self.t)).font(FontId::monospace(READOUT_SIZE)));
            ui.add_space(8.0);
            ui.label(RichText::new(format!("Mode {}", self.ctl.mode().label())).weak());
            let g: Gains = self.ctl.settings().gains;
            ui.label(RichText::new(format!("Base gains kp {:.2} ki {:.3} kd {:.1}", g.kp, g.ki, g.kd)).weak());
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Artisan PID")
            .with_inner_size([900.0, 600.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Artisan PID",
        options,
        Box::new(|cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx, false);
            Ok(Box::new(Demo::new()))
        }),
    )
}

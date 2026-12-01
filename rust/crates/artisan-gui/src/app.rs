//! The egui application: top bar, readout strip, chart, and events column.
//! Layout and drawing live here; the numbers come from [`crate::model`].

use crate::chart::{self, ChartLayout};
use crate::format::{self, reading};
use crate::model::{Readout, RoastView};
use crate::theme::{self, EVENT_LABEL_SIZE, READOUT_SIZE};
use artisan_profile::Profile;
use eframe::egui::{self, Align, Align2, Frame, FontFamily, FontId, Layout, Margin, RichText, Ui};
use egui_plot::{AxisHints, HPlacement, Line, PlotPoint, PlotPoints, Text, VLine};
use std::path::{Path, PathBuf};

/// Width of the events column.
const EVENTS_WIDTH: f32 = 240.0;
/// Top bar title when nothing is loaded.
const APP_TITLE: &str = "Artisan";
/// Shown when no profile is loaded.
const EMPTY_HINT: &str = "Open a roast profile (.alog or .json)";

pub struct ArtisanApp {
    view: Option<RoastView>,
    /// Bumped on each load so the plot resets its bounds.
    generation: u64,
    dark: bool,
    show_events: bool,
    show_path: bool,
    path_input: String,
    error: Option<String>,
    /// Seconds (relative to CHARGE) under the pointer on the previous frame.
    /// The readout strip is drawn before the chart, so it reads last frame's hover.
    hover: Option<f64>,
}

impl ArtisanApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, false);
        let mut app = ArtisanApp::empty();
        if let Some(path) = initial {
            app.load(&path);
        }
        app
    }

    /// App state with nothing loaded.
    fn empty() -> Self {
        ArtisanApp {
            view: None,
            generation: 0,
            dark: false,
            show_events: true,
            show_path: false,
            path_input: String::new(),
            error: None,
            hover: None,
        }
    }

    fn load(&mut self, path: &Path) {
        match Profile::load(path) {
            Ok(profile) => {
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                self.view = Some(RoastView::from_profile(&profile, name));
                self.generation += 1;
                self.error = None;
                self.hover = None;
                self.show_path = false;
            }
            Err(e) => {
                self.error = Some(format!("Could not open {}: {e}", path.display()));
            }
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, view: Option<&RoastView>) {
        ui.horizontal(|ui| {
            ui.label(view.map_or(APP_TITLE, |v| v.title.as_str()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Button::new("Light/Dark").selected(self.dark))
                    .clicked()
                {
                    self.dark = !self.dark;
                    theme::apply(ui.ctx(), self.dark);
                }
                if ui
                    .add(egui::Button::new("Events").selected(self.show_events))
                    .clicked()
                {
                    self.show_events = !self.show_events;
                }
                if ui
                    .add(egui::Button::new("Open").selected(self.show_path))
                    .clicked()
                {
                    self.show_path = !self.show_path;
                }
            });
        });
    }

    fn path_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.path_input)
                    .hint_text("/path/to/profile.alog")
                    .desired_width(f32::INFINITY),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let load = ui.button("Load").clicked() || enter;
            let typed = self.path_input.trim().to_owned();
            if load && !typed.is_empty() {
                self.load(Path::new(&typed));
            }
            if let Some(err) = &self.error {
                ui.label(RichText::new(err).color(theme::palette(self.dark).secondary));
            }
        });
    }

    fn readout_strip(&self, ui: &mut Ui, view: &RoastView) {
        let p = theme::palette(self.dark);
        let r: Readout = match self.hover {
            Some(t) => view.readout_at(t),
            None => view.final_readout(),
        };
        let unit = view.unit;
        let cells = [
            (format!("ET {unit}"), reading(r.et, 1)),
            (format!("BT {unit}"), reading(r.bt, 1)),
            ("\u{0394}BT \u{00b0}/min".to_owned(), reading(r.ror, 1)),
            (
                "Time".to_owned(),
                r.elapsed.map_or(format::EMPTY.to_owned(), format::format_mmss),
            ),
        ];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 40.0;
            for (label, value) in cells {
                ui.vertical(|ui| {
                    ui.label(RichText::new(label).color(p.secondary));
                    ui.label(
                        RichText::new(value)
                            .font(FontId::new(READOUT_SIZE, FontFamily::Monospace))
                            .color(p.text),
                    );
                });
            }
        });
    }

    fn events_column(&self, ui: &mut Ui, view: &RoastView) {
        let p = theme::palette(self.dark);
        ui.label(RichText::new("Events").color(p.secondary));
        ui.add_space(8.0);
        egui::Grid::new("events_grid")
            .num_columns(3)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                for ev in &view.events {
                    ui.label(RichText::new(ev.label).color(p.secondary));
                    ui.monospace(format::format_mmss(ev.t));
                    ui.monospace(format!("{} {}", reading(ev.bt, 1), view.unit));
                    ui.end_row();
                }
            });
    }

    fn chart(&mut self, ui: &mut Ui, view: &RoastView) {
        let p = theme::palette(self.dark);
        let layout = ChartLayout::new(view.temp_range(), view.ror_range());
        let (ymin, ymax) = layout.y_bounds();
        let xmin = view.t.first().copied().unwrap_or(0.0);
        let xmax = view.t.last().copied().unwrap_or(1.0).max(xmin + 1.0);

        let et = chart::series_points(&view.t, &view.et, |y| y);
        let bt = chart::series_points(&view.t, &view.bt, |y| y);
        let ror = chart::series_points(&view.t, &view.ror, |r| layout.ror_to_y(r));
        let marks = layout.y_marks();

        let plot = egui_plot::Plot::new(("roast", self.generation))
            .show_background(false)
            .show_grid(true)
            .grid_color(p.hairline)
            .show_x(false)
            .show_y(false)
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_double_click_reset(false)
            .auto_bounds(false)
            .default_x_bounds(xmin, xmax)
            .default_y_bounds(ymin, ymax)
            .custom_x_axes(vec![AxisHints::new_x()
                .formatter(|m, _| format::format_mmss(m.value))
                .tick_label_color(p.secondary)])
            .custom_y_axes(vec![
                AxisHints::new_y()
                    .placement(HPlacement::Left)
                    .tick_label_color(p.secondary)
                    .formatter(move |m, _| {
                        if layout.in_temp_zone(m.value) {
                            format!("{:.0}", m.value)
                        } else {
                            String::new()
                        }
                    }),
                AxisHints::new_y()
                    .placement(HPlacement::Right)
                    .tick_label_color(p.secondary)
                    .formatter(move |m, _| {
                        if layout.in_ror_zone(m.value) {
                            format!("{:.0}", layout.y_to_ror(m.value))
                        } else {
                            String::new()
                        }
                    }),
            ])
            .y_grid_spacer(move |_| {
                marks
                    .iter()
                    .map(|&(value, step_size)| egui_plot::GridMark { value, step_size })
                    .collect()
            });

        let response = plot.show(ui, |plot_ui| {
            for ev in &view.events {
                plot_ui.vline(VLine::new(ev.label, ev.t).color(p.secondary).width(1.0));
                plot_ui.text(
                    Text::new(
                        ev.label,
                        PlotPoint::new(ev.t, layout.temp_hi),
                        RichText::new(ev.label)
                            .size(EVENT_LABEL_SIZE)
                            .color(p.secondary),
                    )
                    .anchor(Align2::LEFT_TOP),
                );
            }
            for (name, pts, color) in [
                ("ET", &et, p.et),
                ("BT", &bt, p.bt),
                ("\u{0394}BT", &ror, p.bt_ror),
            ] {
                let Some(&[x, y]) = pts.last() else { continue };
                plot_ui.line(
                    Line::new(name, PlotPoints::new(pts.clone()))
                        .color(color)
                        .width(1.5),
                );
                plot_ui.text(
                    Text::new(name, PlotPoint::new(x, y), RichText::new(name).color(color))
                        .anchor(Align2::RIGHT_BOTTOM),
                );
            }
            plot_ui.pointer_coordinate().map(|p| p.x)
        });
        self.hover = response.inner;
    }

    fn empty_state(&self, ui: &mut Ui) {
        let p = theme::palette(self.dark);
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(EMPTY_HINT).color(p.secondary));
            });
        });
    }
}

impl eframe::App for ArtisanApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let p = theme::palette(self.dark);
        let bar = Frame::NONE
            .fill(p.panel)
            .inner_margin(Margin::symmetric(16, 8));

        // Take the view out for this frame so panels can borrow it while the
        // chart needs `&mut self` for the hover state. Put it back at the end,
        // unless the Open form loaded a new profile during this frame.
        let generation = self.generation;
        let view = self.view.take();

        egui::Panel::top("top_bar")
            .frame(bar)
            .show_separator_line(true)
            .show(ui, |ui| self.top_bar(ui, view.as_ref()));

        if self.show_path || (view.is_none() && self.error.is_some()) {
            egui::Panel::top("path_bar")
                .frame(bar)
                .show_separator_line(true)
                .show(ui, |ui| self.path_bar(ui));
        }

        if let Some(view) = view.as_ref() {
            egui::Panel::top("readout")
                .frame(bar)
                .show_separator_line(true)
                .show(ui, |ui| self.readout_strip(ui, view));

            if self.show_events {
                egui::Panel::right("events")
                    .exact_size(EVENTS_WIDTH)
                    .resizable(false)
                    .frame(bar)
                    .show_separator_line(true)
                    .show(ui, |ui| self.events_column(ui, view));
            }
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(p.canvas))
            .show(ui, |ui| match view.as_ref() {
                Some(view) => self.chart(ui, view),
                None => self.empty_state(ui),
            });

        self.restore_view(view, generation);
    }
}

impl ArtisanApp {
    /// Puts back the view taken at the start of a frame, unless a profile was
    /// loaded during the frame (`load` bumps `generation` and sets a new view).
    fn restore_view(&mut self, view: Option<RoastView>, generation_at_start: u64) {
        if self.generation == generation_at_start {
            self.view = view;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_during_frame_keeps_the_loaded_profile() {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog"));
        let mut app = ArtisanApp::empty();
        // Frame start: the (empty) view is taken out.
        let generation = app.generation;
        let taken = app.view.take();
        // The Open form loads a profile mid-frame.
        app.load(&path);
        assert!(app.view.is_some());
        // Frame end must not put the stale view back.
        app.restore_view(taken, generation);
        assert!(app.view.is_some(), "loaded profile was discarded");
    }

    #[test]
    fn frame_without_load_restores_view() {
        let mut app = ArtisanApp::empty();
        let generation = app.generation;
        let taken = app.view.take();
        app.restore_view(taken, generation);
        assert!(app.view.is_none());
    }

    #[test]
    fn strings_match_spec() {
        assert_eq!(APP_TITLE, "Artisan");
        assert_eq!(EMPTY_HINT, "Open a roast profile (.alog or .json)");
    }
}

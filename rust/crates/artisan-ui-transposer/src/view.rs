//! The transposer widget. [`TransposerView::ui`] draws the target tables and the preview chart;
//! the state changes live in [`TransposerModel`](crate::model::TransposerModel).

use crate::model::{
    cell, mode_label, sentence_case, Curves, Outcome, Preview, TransposerModel, MODES, PHASES,
    TEMP_EVENTS, TIME_EVENTS,
};
use artisan_profile::Profile;
use artisan_transposer::{
    fixup_time_input, is_valid_time_input, MappingMode, RoastStamp, TargetInputs,
};
use artisan_ui::chart::{label_rows, time_marks};
use artisan_ui::format::format_mmss;
use artisan_ui::theme::{self, Palette, EVENT_LABEL_SIZE};
use egui::{Align, Button, Frame, Layout, Margin, RichText, ScrollArea, TextEdit, Ui, Vec2};
use egui_plot::{AxisHints, GridMark, Line, LineStyle, Plot, PlotPoint, PlotPoints, Text, VLine};

/// Width of the targets column.
const COLUMN_WIDTH: f32 = 440.0;
/// Width of a target field.
const TARGET_WIDTH: f32 = 88.0;
/// Smallest chart height.
const MIN_CHART_HEIGHT: f32 = 240.0;
/// Number of time marks on the chart's x axis at most.
const TIME_MARKS: usize = 8;
/// Labels closer than this share of the chart width are stacked.
const LABEL_GAP: f64 = 0.12;
/// Height of one stacked event label, as a share of the chart height.
const LABEL_STEP: f64 = 0.05;

/// The transposer screen: mode, target tables and preview chart.
pub struct TransposerView {
    model: TransposerModel,
    done: Option<Outcome>,
}

/// What the tables asked for this frame. Applied after drawing, because the tables read the
/// model while they are drawn.
#[derive(Default)]
struct Requests {
    mode: Option<MappingMode>,
    targets: Option<TargetInputs>,
    clear: bool,
    apply: bool,
}

impl TransposerView {
    pub fn new(profile: Profile, stamp: RoastStamp) -> Self {
        Self { model: TransposerModel::new(profile, stamp), done: None }
    }

    /// The state this view shows.
    pub fn model(&self) -> &TransposerModel {
        &self.model
    }

    /// The outcome of Apply, returned once. Cancel is the tool bar's Back, which changes nothing.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.done.take()
    }

    /// Draws the screen into `ui`.
    pub fn ui(&mut self, ui: &mut Ui) {
        let dark = ui.visuals().dark_mode;
        let mut requests = Requests::default();
        ui.horizontal_top(|ui| {
            let height = ui.available_height();
            ui.allocate_ui_with_layout(Vec2::new(COLUMN_WIDTH, height), Layout::top_down(Align::Min), |ui| {
                self.targets_column(ui, dark, &mut requests);
            });
            ui.add(egui::Separator::default().vertical());
            ui.vertical(|ui| self.chart_column(ui, dark));
        });
        self.apply_requests(requests);
    }

    fn apply_requests(&mut self, requests: Requests) {
        if let Some(mode) = requests.mode {
            self.model.set_mode(mode);
        }
        if let Some(targets) = requests.targets {
            self.model.set_targets(targets);
        }
        if requests.clear {
            self.model.clear_targets();
        }
        if requests.apply {
            if let Ok(outcome) = self.model.apply() {
                self.done = Some(outcome);
            }
        }
    }

    fn targets_column(&self, ui: &mut Ui, dark: bool, requests: &mut Requests) {
        let p = theme::palette(dark);
        let preview = self.model.preview();
        let mut targets = self.model.targets().clone();
        let mut edited = false;
        Frame::NONE.inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    requests.apply |= ui.add(Button::new("Apply")).clicked();
                    if ui.add(Button::new("Clear targets").frame(false)).clicked() {
                        requests.clear = true;
                    }
                });
                if let Some(error) = &preview.error {
                    ui.label(RichText::new(error).color(p.text));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Mapping").color(p.secondary));
                    for mode in MODES {
                        let selected = self.model.mode() == mode;
                        if ui.add(Button::new(mode_label(mode)).selected(selected)).clicked() {
                            requests.mode = Some(mode);
                        }
                    }
                });
                if let Some(formula) = preview.temp.as_ref().map(|t| t.formula.as_str()).filter(|f| !f.is_empty()) {
                    ui.label(RichText::new(formula).color(p.secondary));
                }
                ui.add_space(16.0);

                ui.label(RichText::new("Time").color(p.secondary));
                edited |= time_table(ui, preview, &mut targets, &p);
                ui.add_space(16.0);

                ui.label(RichText::new("Phases").color(p.secondary));
                edited |= phase_table(ui, preview, &mut targets, &p);
                ui.add_space(16.0);

                ui.label(RichText::new("Temperature").color(p.secondary));
                edited |= temperature_table(ui, preview, &mut targets, &p);
                ui.add_space(16.0);

            });
        });
        if edited {
            requests.targets = Some(targets);
        }
    }

    fn chart_column(&self, ui: &mut Ui, dark: bool) {
        let p = theme::palette(dark);
        Frame::NONE.inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.label(RichText::new("Dashed: profile as loaded. Solid: result of the targets.").color(p.secondary));
            ui.add_space(8.0);
            let height = ui.available_height().max(MIN_CHART_HEIGHT);
            chart(ui, &self.model.preview().curves, &p, height);
        });
    }
}

/// The Time table: one row per event, with the target field and the result.
fn time_table(ui: &mut Ui, preview: &Preview, targets: &mut TargetInputs, p: &Palette) -> bool {
    let results = preview.time.as_ref().and_then(|t| t.results.as_ref());
    let mut edited = false;
    egui::Grid::new("transposer_time").num_columns(4).spacing([16.0, 8.0]).show(ui, |ui| {
        header(ui, &["", "Profile", "Target", "Result"], p);
        for (i, event) in TIME_EVENTS.iter().enumerate() {
            ui.label(RichText::new(sentence_case(event)).color(p.text));
            ui.label(RichText::new(cell(&preview.source.times[i])).color(p.secondary));
            edited |= target_field(ui, &mut targets.time[i], "mm:ss", true);
            let result = results.and_then(|r| r.texts[i].clone());
            ui.label(RichText::new(cell(&result)).color(p.text));
            ui.end_row();
        }
    });
    edited
}

/// The Phases table: duration of each phase in the profile, its target time or share of the
/// drop time, and the result.
fn phase_table(ui: &mut Ui, preview: &Preview, targets: &mut TargetInputs, p: &Palette) -> bool {
    let results = preview.time.as_ref().and_then(|t| t.results.as_ref());
    let mut edited = false;
    egui::Grid::new("transposer_phases").num_columns(5).spacing([16.0, 8.0]).show(ui, |ui| {
        header(ui, &["", "Profile", "Time", "%", "Result"], p);
        for (i, phase) in PHASES.iter().enumerate() {
            ui.label(RichText::new(sentence_case(phase)).color(p.text));
            ui.label(RichText::new(cell(&preview.source.phases[i])).color(p.secondary));
            edited |= target_field(ui, &mut targets.phase_time[i], "mm:ss", true);
            edited |= target_field(ui, &mut targets.phase_percent[i], "%", false);
            let result = results.map(|r| r.phases[i].text.clone());
            ui.label(RichText::new(cell(&result)).color(p.text));
            ui.end_row();
        }
    });
    edited
}

/// The Temperature table: the profile's value at each event, the target and the result.
fn temperature_table(ui: &mut Ui, preview: &Preview, targets: &mut TargetInputs, p: &Palette) -> bool {
    let mut edited = false;
    egui::Grid::new("transposer_temp").num_columns(4).spacing([16.0, 8.0]).show(ui, |ui| {
        header(ui, &["", "Profile", "Target", "Result"], p);
        for (i, event) in TEMP_EVENTS.iter().enumerate() {
            ui.label(RichText::new(sentence_case(event)).color(p.text));
            ui.label(RichText::new(cell(&preview.source.temps[i])).color(p.secondary));
            edited |= target_field(ui, &mut targets.temp[i], "", false);
            let result = preview.temp.as_ref().and_then(|t| t.texts[i].clone());
            ui.label(RichText::new(cell(&result)).color(p.text));
            ui.end_row();
        }
    });
    edited
}

fn header(ui: &mut Ui, labels: &[&str], p: &Palette) {
    for label in labels {
        ui.label(RichText::new(*label).color(p.secondary));
    }
    ui.end_row();
}

/// A target field. Time fields complete a partial entry when focus leaves, as the dialog's
/// validator does (`12` becomes `12:00`). Returns whether the text changed.
fn target_field(ui: &mut Ui, text: &mut String, hint: &str, time: bool) -> bool {
    let response = ui.add_sized(
        [TARGET_WIDTH, 24.0],
        TextEdit::singleline(text).hint_text(hint),
    );
    let mut changed = response.changed();
    if time && response.lost_focus() {
        let fixed = fixup_time_input(text);
        if fixed != *text && is_valid_time_input(&fixed) {
            *text = fixed;
            changed = true;
        }
    }
    changed
}

/// The preview chart: ET and BT of the profile (dashed) and of the result (solid), with the
/// result's events as hairlines. Curves are labelled at their right end.
fn chart(ui: &mut Ui, curves: &Curves, p: &Palette, height: f32) {
    let marks = time_marks_for(curves);
    Plot::new("transposer_chart")
        .height(height)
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
        .custom_x_axes(vec![AxisHints::new_x()
            .formatter(|m, _| format_mmss(m.value))
            .tick_label_color(p.secondary)])
        .custom_y_axes(vec![AxisHints::new_y().tick_label_color(p.secondary)])
        .x_grid_spacer(move |_| {
            marks.iter().map(|&(value, step_size)| GridMark { value, step_size }).collect()
        })
        .show(ui, |plot_ui| {
            let dashed = LineStyle::dashed_dense();
            plot_ui.line(Line::new("ET profile", PlotPoints::from(curves.profile_et.clone())).color(p.et).style(dashed));
            plot_ui.line(Line::new("BT profile", PlotPoints::from(curves.profile_bt.clone())).color(p.bt).style(dashed));
            plot_ui.line(Line::new("ET", PlotPoints::from(curves.result_et.clone())).color(p.et).width(1.5));
            plot_ui.line(Line::new("BT", PlotPoints::from(curves.result_bt.clone())).color(p.bt).width(1.5));
            let bounds = plot_ui.plot_bounds();
            let (top, span) = (bounds.max()[1], bounds.height());
            let times: Vec<f64> = curves.events.iter().map(|(t, _)| *t).collect();
            let rows = label_rows(&times, bounds.width() * LABEL_GAP);
            for ((t, label), row) in curves.events.iter().zip(rows) {
                plot_ui.vline(VLine::new(*label, *t).color(p.secondary).width(1.0));
                let text = RichText::new(*label).size(EVENT_LABEL_SIZE).color(p.secondary);
                let y = top - span * LABEL_STEP * (row as f64 + 1.0);
                plot_ui.text(Text::new(*label, PlotPoint::new(*t, y), text));
            }
            for (name, series, color) in [("ET", &curves.result_et, p.et), ("BT", &curves.result_bt, p.bt)] {
                if let Some(last) = series.last() {
                    let text = RichText::new(name).color(color);
                    plot_ui.text(Text::new(name, PlotPoint::new(last[0], last[1]), text));
                }
            }
        });
}

/// Time marks for the chart's x axis, spanning every curve.
fn time_marks_for(curves: &Curves) -> Vec<(f64, f64)> {
    let xs = curves
        .profile_et
        .iter()
        .chain(&curves.profile_bt)
        .chain(&curves.result_et)
        .chain(&curves.result_bt)
        .map(|p| p[0]);
    let (min, max) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
    if min.is_finite() && max > min {
        time_marks(min, max, TIME_MARKS)
    } else {
        Vec::new()
    }
}

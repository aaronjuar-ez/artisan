//! The comparator widget. State changes are plain methods so they can be tested
//! without a window; [`ComparatorView::ui`] only draws.

use crate::model::{
    build_chart, phase_lines, profile_lines, AlignChoice, ChartModel, Curve, PhaseLine,
    ProfileLine, load_profile_file,
};
use artisan_comparator::{CompareError, CompareSettings, Comparison};
use artisan_profile::Profile;
use artisan_ui::chart::time_marks;
use artisan_ui::format::EMPTY;
use artisan_ui::theme::{self, EVENT_LABEL_SIZE};
use egui::{
    Align, Align2, Button, Color32, CornerRadius, Frame, Key, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, Vec2,
};
use egui_plot::{AxisHints, HPlacement, Line, LineStyle, PlotBounds, PlotPoint, PlotPoints, Plot, Text, VLine};

/// Width of the profile column.
const SIDEBAR_WIDTH: f32 = 240.0;
/// Height of one table row.
const ROW_HEIGHT: f32 = 24.0;
/// Space kept for the phases heading and spacing under the chart.
const PHASES_CHROME: f32 = 48.0;
/// Smallest chart height.
const MIN_CHART_HEIGHT: f32 = 200.0;
/// Minimum vertical share of the chart for the event label stacking step.
const EVENT_LABEL_STEP: f64 = 0.035;
/// Room kept for the RoR tick labels on the right edge of the chart.
const RIGHT_AXIS_WIDTH: f32 = 36.0;
/// Width of the colour swatch in front of a profile.
const SWATCH_WIDTH: f32 = 24.0;

/// The comparator: profile list, alignment and curve toggles, chart and phases table.
pub struct ComparatorView {
    comparison: Comparison,
    path_input: String,
    error: Option<String>,
}

/// A change requested by a row in the profile list, applied after the list is drawn.
enum RowAction {
    Remove(usize),
    SetVisible(usize, bool),
}

impl ComparatorView {
    pub fn new(settings: CompareSettings) -> Self {
        Self {
            comparison: Comparison::new(settings),
            path_input: String::new(),
            error: None,
        }
    }

    /// The comparison this view shows.
    pub fn comparison(&self) -> &Comparison {
        &self.comparison
    }

    /// Adds a loaded profile at the bottom of the list and realigns. Returns why it was refused.
    pub fn add_profile(&mut self, profile: &Profile, filepath: &str) -> Result<(), String> {
        self.comparison
            .add_profile(profile, filepath, false)
            .map_err(|e: CompareError| e.to_string())?;
        self.comparison.realign();
        Ok(())
    }

    /// Loads the profile at `path` and adds it.
    pub fn add_path(&mut self, path: &str) -> Result<(), String> {
        let profile = load_profile_file(path)?;
        self.add_profile(&profile, path.trim())
    }

    /// Removes a profile from the list. Out-of-range indices do nothing.
    pub fn remove_profile(&mut self, index: usize) {
        if index < self.comparison.profiles.len() {
            self.comparison.delete_profiles(&[index]);
            self.comparison.realign();
        }
    }

    /// Shows or hides a profile on the chart and in the phases table.
    pub fn set_visible(&mut self, index: usize, visible: bool) {
        if let Some(p) = self.comparison.profiles.get_mut(index) {
            p.visible = visible;
        }
        self.comparison.realign();
    }

    /// The current alignment event, if it has a button.
    pub fn align(&self) -> Option<AlignChoice> {
        AlignChoice::from_settings_index(self.comparison.settings.align_event)
    }

    /// Chooses the alignment event and realigns every profile to it.
    pub fn set_align(&mut self, choice: AlignChoice) {
        self.comparison.settings.align_event = choice.settings_index();
        self.comparison.realign();
    }

    /// Whether a curve toggle is on.
    pub fn curve_on(&self, curve: Curve) -> bool {
        self.comparison.curve_visibility[curve.index()]
    }

    pub fn set_curve(&mut self, curve: Curve, on: bool) {
        self.comparison.curve_visibility[curve.index()] = on;
    }

    /// Draws the comparator into `ui`. The widget paints its own canvas.
    pub fn ui(&mut self, ui: &mut Ui) {
        let dark = ui.visuals().dark_mode;
        let p = theme::palette(dark);
        ui.painter().rect_filled(ui.max_rect(), CornerRadius::ZERO, p.canvas);

        self.top_bar(ui, p.panel, p.text);
        ui.horizontal_top(|ui| {
            let height = ui.available_height();
            ui.allocate_ui_with_layout(
                Vec2::new(SIDEBAR_WIDTH, height),
                Layout::top_down(Align::Min),
                |ui| self.sidebar(ui, dark),
            );
            ui.add(egui::Separator::default().vertical());
            ui.vertical(|ui| self.main_column(ui, dark));
        });
    }

    fn top_bar(&mut self, ui: &mut Ui, panel: Color32, text: Color32) {
        Frame::NONE
            .fill(panel)
            .inner_margin(Margin::symmetric(16, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Roast comparator").color(text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for curve in Curve::ALL.into_iter().rev() {
                            let on = self.curve_on(curve);
                            if ui.add(Button::new(curve.label()).selected(on)).clicked() {
                                self.set_curve(curve, !on);
                            }
                        }
                    });
                });
            });
    }

    fn sidebar(&mut self, ui: &mut Ui, dark: bool) {
        let p = theme::palette(dark);
        Frame::NONE
            .fill(p.panel)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.label(RichText::new("Add profile").color(p.secondary));
                let edit = ui.add(
                    TextEdit::singleline(&mut self.path_input)
                        .hint_text("Path to .alog, .json or .csv")
                        .desired_width(f32::INFINITY),
                );
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let clicked = ui.add(Button::new("Add")).clicked();
                if clicked || enter {
                    let path = self.path_input.clone();
                    match self.add_path(&path) {
                        Ok(()) => {
                            self.path_input.clear();
                            self.error = None;
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                if let Some(err) = &self.error {
                    ui.label(RichText::new(err).color(p.text));
                }
                ui.add_space(16.0);
                ui.label(RichText::new("Profiles").color(p.secondary));
                let mut action = None;
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in profile_lines(&self.comparison) {
                            if let Some(a) = self.profile_row(ui, &line, dark) {
                                action = Some(a);
                            }
                        }
                    });
                match action {
                    Some(RowAction::Remove(i)) => self.remove_profile(i),
                    Some(RowAction::SetVisible(i, v)) => self.set_visible(i, v),
                    None => {}
                }
            });
    }

    fn profile_row(&self, ui: &mut Ui, line: &ProfileLine, dark: bool) -> Option<RowAction> {
        let p = theme::palette(dark);
        let mut action = None;
        let tip = self.comparison.tooltip(&self.comparison.profiles[line.index]);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(SWATCH_WIDTH, 16.0), Sense::hover());
            ui.painter()
                .hline(rect.x_range(), rect.center().y, Stroke::new(2.0, line.color));
            ui.label(RichText::new(&line.label).color(p.text)).on_hover_text(tip);
        });
        ui.add(egui::Label::new(RichText::new(&line.title).color(p.secondary)).truncate());
        ui.horizontal(|ui| {
            let shown = if line.visible { "Shown" } else { "Hidden" };
            if ui.add(Button::new(shown).selected(line.visible)).clicked() {
                action = Some(RowAction::SetVisible(line.index, !line.visible));
            }
            if ui.button("Remove").clicked() {
                action = Some(RowAction::Remove(line.index));
            }
            if !line.aligned {
                ui.label(RichText::new("Not aligned").color(p.secondary));
            }
        });
        ui.add_space(8.0);
        ui.separator();
        action
    }

    fn main_column(&mut self, ui: &mut Ui, dark: bool) {
        let p = theme::palette(dark);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Align").color(p.secondary));
            let current = self.align();
            for choice in AlignChoice::ALL {
                if ui.add(Button::new(choice.label()).selected(current == Some(choice))).clicked() {
                    self.set_align(choice);
                }
            }
        });
        ui.add_space(8.0);

        let lines = phase_lines(&self.comparison);
        let reserve = PHASES_CHROME + (lines.len() + 1) as f32 * ROW_HEIGHT;
        let chart_height = (ui.available_height() - reserve).max(MIN_CHART_HEIGHT);
        if self.comparison.profiles.is_empty() {
            ui.allocate_ui(Vec2::new(ui.available_width(), chart_height), |ui| {
                ui.centered_and_justified(|ui| {
                    ui.label(RichText::new("Add a profile to compare roasts").color(p.secondary));
                });
            });
        } else {
            let model = build_chart(&self.comparison, dark);
            self.chart(ui, &model, chart_height, dark);
        }
        ui.add_space(8.0);
        self.phases_table(ui, &lines, dark);
    }

    fn chart(&self, ui: &mut Ui, model: &ChartModel, height: f32, dark: bool) {
        let p = theme::palette(dark);
        let layout = model.layout;
        let (ymin, ymax) = layout.y_bounds();
        let (xmin, xmax) = model.x_range;
        let marks = layout.y_marks();
        let x_marks = time_marks(xmin, xmax, 12);
        let label_step = (ymax - ymin) * EVENT_LABEL_STEP;
        let profiles = &self.comparison.profiles;

        Plot::new("comparator_chart")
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
            .auto_bounds(false)
            .default_x_bounds(xmin, xmax)
            .default_y_bounds(ymin, ymax)
            .custom_x_axes(vec![AxisHints::new_x()
                .formatter(|m, _| artisan_ui::format::format_mmss(m.value))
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
                    .min_thickness(RIGHT_AXIS_WIDTH)
                    .tick_label_color(p.secondary)
                    .formatter(move |m, _| {
                        if layout.in_ror_zone(m.value) {
                            format!("{:.0}", layout.y_to_ror(m.value))
                        } else {
                            String::new()
                        }
                    }),
            ])
            .x_grid_spacer(move |_| {
                x_marks
                    .iter()
                    .map(|&(value, step_size)| egui_plot::GridMark { value, step_size })
                    .collect()
            })
            .y_grid_spacer(move |_| {
                marks
                    .iter()
                    .map(|&(value, step_size)| egui_plot::GridMark { value, step_size })
                    .collect()
            })
            .show(ui, |plot_ui| {
                plot_ui.set_plot_bounds(PlotBounds::from_min_max([xmin, ymin], [xmax, ymax]));
                if let Some(x) = model.align_line {
                    plot_ui.vline(
                        VLine::new("align", x)
                            .color(p.secondary)
                            .style(LineStyle::dashed_loose())
                            .width(1.0),
                    );
                }
                plot_ui.text(
                    Text::new(
                        "rate",
                        PlotPoint::new(xmin, layout.ror_base() + layout.band),
                        RichText::new("RoR \u{00b0}/min").size(EVENT_LABEL_SIZE).color(p.secondary),
                    )
                    .anchor(Align2::LEFT_BOTTOM),
                );
                for ev in &model.events {
                    plot_ui.vline(VLine::new(ev.label, ev.x).color(p.secondary).width(1.0));
                    let y = layout.temp_hi - ev.row as f64 * label_step;
                    plot_ui.text(
                        Text::new(
                            ev.label,
                            PlotPoint::new(ev.x, y),
                            RichText::new(ev.label).size(EVENT_LABEL_SIZE).color(p.secondary),
                        )
                        .anchor(Align2::LEFT_TOP),
                    );
                }
                for trace in &model.traces {
                    let name = profiles[trace.profile].label.as_str();
                    let style = match trace.curve {
                        Curve::Et | Curve::DeltaEt => LineStyle::dashed_dense(),
                        _ => LineStyle::Solid,
                    };
                    for seg in &trace.segments {
                        plot_ui.line(
                            Line::new(name, PlotPoints::new(seg.clone()))
                                .color(trace.color)
                                .style(style)
                                .width(1.5),
                        );
                    }
                    if trace.labelled {
                        if let Some(&[x, y]) = trace.segments.last().and_then(|s| s.last()) {
                            plot_ui.text(
                                Text::new(
                                    name,
                                    PlotPoint::new(x, y),
                                    RichText::new(name).color(trace.color),
                                )
                                .anchor(Align2::RIGHT_BOTTOM),
                            );
                        }
                    }
                }
            });
    }

    fn phases_table(&self, ui: &mut Ui, lines: &[PhaseLine], dark: bool) {
        let p = theme::palette(dark);
        ui.label(RichText::new("Phases").color(p.secondary));
        let header = ["Profile", "Total", "Drying", "Maillard", "Development", "BT at DRY END", "BT at FC START", "BT at DROP"];
        egui::Grid::new("comparator_phases")
            .num_columns(header.len())
            .spacing([24.0, 8.0])
            .show(ui, |ui| {
                for h in header {
                    ui.label(RichText::new(h).color(p.secondary));
                }
                ui.end_row();
                for line in lines {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(SWATCH_WIDTH, 16.0), Sense::hover());
                        ui.painter()
                            .hline(rect.x_range(), rect.center().y, Stroke::new(2.0, line.color));
                        ui.label(RichText::new(&line.label).color(p.text));
                    });
                    ui.monospace(&line.total);
                    for v in &line.phases {
                        ui.monospace(v);
                    }
                    for v in &line.bt {
                        ui.monospace(v);
                    }
                    ui.end_row();
                }
                if lines.is_empty() {
                    ui.label(RichText::new(EMPTY).color(p.secondary));
                    ui.end_row();
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{sample_path, sample_profile};

    fn view_with_pair() -> ComparatorView {
        let mut v = ComparatorView::new(CompareSettings::default());
        let base = sample_profile();
        v.add_profile(&base, &sample_path()).unwrap();
        v.add_profile(&crate::test_support::shifted(&base, 90.0), "shifted.alog").unwrap();
        v
    }

    #[test]
    fn blank_and_missing_paths_leave_the_list_alone() {
        let mut v = ComparatorView::new(CompareSettings::default());
        assert!(v.add_path("  ").is_err());
        assert!(v.add_path("/nonexistent/x.alog").is_err());
        assert!(v.comparison().profiles.is_empty());
    }

    #[test]
    fn same_file_twice_is_refused() {
        let mut v = view_with_pair();
        let err = v.add_profile(&sample_profile(), &sample_path()).unwrap_err();
        assert_eq!(err, "this profile is already in the comparison");
        assert_eq!(v.comparison().profiles.len(), 2);
    }

    #[test]
    fn adding_realigns_the_top_profile_to_charge() {
        let v = view_with_pair();
        let top = &v.comparison().profiles[0];
        let charge = top.timeindex[0] as usize;
        assert!((top.timex[charge] - top.timeoffset).abs() < 1e-9);
        assert!(v.comparison().profiles.iter().all(|p| p.aligned));
    }

    #[test]
    fn removing_returns_the_colour_to_the_pool() {
        let mut v = view_with_pair();
        let before = v.comparison().available_colors.len();
        v.remove_profile(0);
        assert_eq!(v.comparison().profiles.len(), 1);
        assert_eq!(v.comparison().available_colors.len(), before + 1);
        v.remove_profile(9);
        assert_eq!(v.comparison().profiles.len(), 1, "out of range is ignored");
    }

    #[test]
    fn hiding_a_profile_takes_it_off_the_chart() {
        let mut v = view_with_pair();
        v.set_visible(1, false);
        let model = build_chart(v.comparison(), false);
        assert!(model.traces.iter().all(|t| t.profile == 0));
        assert_eq!(crate::model::phase_lines(v.comparison()).len(), 1);
    }

    #[test]
    fn alignment_choice_is_stored_and_realigns() {
        let mut v = view_with_pair();
        assert_eq!(v.align(), Some(AlignChoice::Charge));
        v.set_align(AlignChoice::Drop);
        assert_eq!(v.comparison().settings.align_event, 7);
        assert_eq!(v.align(), Some(AlignChoice::Drop));
        assert!(v.comparison().align_line.is_some());
    }

    #[test]
    fn curve_toggles_store_their_state() {
        let mut v = view_with_pair();
        assert!(v.curve_on(Curve::Bt));
        v.set_curve(Curve::Bt, false);
        assert!(!v.curve_on(Curve::Bt));
        assert!(v.curve_on(Curve::Et));
    }

    #[test]
    fn widget_draws_without_panicking() {
        let ctx = egui::Context::default();
        artisan_ui::theme::apply(&ctx, false);
        let mut v = view_with_pair();
        let mut empty = ComparatorView::new(CompareSettings::default());
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| v.ui(ui));
            out.textures_delta.clear();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| empty.ui(ui));
            out.textures_delta.clear();
        }
    }
}

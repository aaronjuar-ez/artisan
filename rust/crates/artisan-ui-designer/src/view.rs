//! The Designer widget: a chart of the ET and BT control points with their splines and the
//! designed BT rate of rise in a band below, a readout strip, a top bar, and a collapsible side
//! column with the landmark fields, spline degrees and C/F mode.

use crate::editor::{Editor, EditError};
use crate::geometry::{
    band_label_ticks, finite_range, parse_mmss, readout_at, time_range, Readout, ViewMap,
};
use artisan_designer::{Curves, Designer, DesignerError, DesignerOptions, Reproduce, NUM_LANDMARKS};
use artisan_profile::{Profile, RoastEvent};
use artisan_pyliteral::Value;
use artisan_ui::chart::{label_rows, time_marks, ChartLayout};
use artisan_ui::format::{format_mmss, reading, EMPTY};
use artisan_ui::theme::{self, Palette, EVENT_LABEL_SIZE, READOUT_SIZE};
use egui::{Align2, Button, Color32, CursorIcon, FontFamily, FontId, Layout, PointerButton, RichText, Ui};
use egui_plot::{GridMark, HLine, Line, MarkerShape, PlotBounds, PlotPoint, Plot, Points, Text, VLine};

/// Spacing in pixels between event label rows.
const LABEL_ROW_GAP_SECONDS: f64 = 120.0;

/// Text of one editable number and what the model shows for it.
#[derive(Debug, Default, Clone)]
struct Field {
    /// Text the user sees and may be typing.
    text: String,
    /// The model's text when the field was last synced.
    shown: String,
}

/// Outcome of one editable number this frame.
enum Commit {
    /// The field lost focus with changed text.
    Text(String),
    /// Nothing to apply.
    None,
}

/// The Designer widget. Owns an [`Editor`] and the profile that the created profile is based on.
pub struct DesignerView {
    editor: Editor,
    base: Profile,
    /// Curves of the designer last seen, so they are not refitted every frame.
    cache: Option<(Designer, Result<Curves, DesignerError>)>,
    time_fields: [Field; NUM_LANDMARKS],
    et_fields: [Field; NUM_LANDMARKS],
    bt_fields: [Field; NUM_LANDMARKS],
    created: Option<Profile>,
    status: Option<String>,
    details_open: bool,
    /// Time in seconds relative to CHARGE under the pointer on the last frame.
    focus_rel: Option<f64>,
}

impl DesignerView {
    /// Starts a view on `designer`. `base` supplies the other keys of the profile that
    /// [`DesignerView::create_profile`] returns.
    pub fn new(designer: Designer, base: Profile) -> Self {
        DesignerView {
            editor: Editor::new(designer),
            base,
            cache: None,
            time_fields: Default::default(),
            et_fields: Default::default(),
            bt_fields: Default::default(),
            created: None,
            status: None,
            details_open: true,
            focus_rel: None,
        }
    }

    /// Starts a view from an existing profile, fitting its curve with `num_nodes` points as
    /// [`Designer::from_profile`] does. Use `0` to take the landmarks.
    pub fn from_profile(profile: Profile, num_nodes: usize, options: DesignerOptions) -> Result<Self, DesignerError> {
        let designer = Designer::from_profile(&profile, num_nodes, options)?;
        Ok(DesignerView::new(designer, profile))
    }

    /// The designer being edited.
    pub fn designer(&self) -> &Designer {
        self.editor.designer()
    }

    /// Converts the designed curves into a profile based on the base profile. Playback
    /// events are not reproduced.
    pub fn create_profile(&self) -> Result<Profile, DesignerError> {
        let designer = self.editor.designer();
        let base = rebase_special_events(&self.base, designer);
        let mut profile = designer.to_profile(&base, Reproduce::None)?;
        profile.set("mode", Value::Str(designer.mode.to_string()));
        Ok(profile)
    }

    /// Takes the profile made by the last press of "Create profile", if any. Returns it once.
    pub fn take_profile(&mut self) -> Option<Profile> {
        self.created.take()
    }

    /// Draws the widget into `ui`, using the whole of its space.
    pub fn ui(&mut self, ui: &mut Ui) {
        let pal = theme::palette(ui.visuals().dark_mode);
        ui.painter().rect_filled(ui.max_rect(), 0.0, pal.canvas);
        // DESIGN.md: 16 px side gutter, 8 px grid.
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(16, 8))
            .show(ui, |ui| self.ui_inner(ui, &pal));
    }

    fn ui_inner(&mut self, ui: &mut Ui, pal: &Palette) {
        let pal = *pal;
        self.top_bar(ui, &pal);
        ui.separator();

        let curves = self.curves();
        let chart = ChartData::new(&self.editor, curves.as_ref().ok());
        self.readout_strip(ui, &pal, curves.as_ref().ok(), chart.drop_rel);

        if self.details_open {
            egui::Panel::right("designer_side")
                .default_size(264.0)
                .resizable(false)
                .show_separator_line(true)
                .show(ui, |ui| self.side_column(ui, &pal, chart.zone));
        }

        self.chart(ui, &pal, &chart, curves.as_ref().ok());

        if let Err(e) = &curves {
            self.note(e.to_string());
        }
    }

    fn curves(&mut self) -> Result<Curves, DesignerError> {
        let designer = self.editor.designer();
        let fresh = match &self.cache {
            Some((cached, _)) => cached != designer,
            None => true,
        };
        if fresh {
            self.cache = Some((designer.clone(), designer.curves()));
        }
        self.cache.as_ref().map(|(_, r)| r.clone()).unwrap_or(Err(DesignerError::Empty))
    }

    fn note(&mut self, text: String) {
        self.status = Some(text);
    }

    fn top_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Designer").color(pal.text));
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                // right to left: the first added is the rightmost
                if ui.button("Create profile").clicked() {
                    match self.create_profile() {
                        Ok(profile) => {
                            let n = profile.timex().len();
                            self.created = Some(profile);
                            self.note(format!("Profile created with {n} points"));
                        }
                        Err(e) => self.note(e.to_string()),
                    }
                }
                if ui.button("Reset to default").clicked() {
                    match self.editor.reset() {
                        Ok(()) => self.note("Reset to the default roast".to_owned()),
                        Err(e) => self.note(e.to_string()),
                    }
                }
                if ui.add(Button::new("Details").selected(self.details_open)).clicked() {
                    self.details_open = !self.details_open;
                }
            });
        });
    }

    fn readout_strip(&self, ui: &mut Ui, pal: &Palette, curves: Option<&Curves>, drop_rel: Option<f64>) {
        let focus = self.focus_rel.or(drop_rel);
        let charge = self.editor.charge_time();
        let reading_at = focus
            .and_then(|rel| curves.and_then(|c| readout_at(c, rel + charge)));
        let Readout { time, et, bt, ror } = match reading_at {
            Some(r) => r,
            None => Readout { time: focus.map_or(f64::NAN, |rel| rel + charge), et: f64::NAN, bt: f64::NAN, ror: f64::NAN },
        };
        ui.horizontal(|ui| {
            readout(ui, pal, "ET", &reading(Some(et), 1), pal.et);
            readout(ui, pal, "BT", &reading(Some(bt), 1), pal.bt);
            readout(ui, pal, "RoR \u{00b0}/min", &reading(Some(ror), 1), pal.text);
            let elapsed = if time.is_finite() { format_mmss(time - charge) } else { EMPTY.to_owned() };
            readout(ui, pal, "Time", &elapsed, pal.text);
        });
    }

    fn side_column(&mut self, ui: &mut Ui, pal: &Palette, zone: (f64, f64)) {
        ui.label(RichText::new("Landmarks").color(pal.secondary));
        let unit = theme_unit(self.editor.designer().mode);
        egui::Grid::new("designer_landmarks")
            .num_columns(4)
            .spacing([8.0, 6.0])
            .min_col_width(56.0)
            .show(ui, |ui| {
                ui.label("");
                ui.label(RichText::new("time").color(pal.secondary));
                ui.label(RichText::new(format!("ET {unit}")).color(pal.secondary));
                ui.label(RichText::new(format!("BT {unit}")).color(pal.secondary));
                ui.end_row();
                for i in 0..NUM_LANDMARKS {
                    if self.editor.landmark_index(i).is_none() {
                        continue;
                    }
                    ui.label(RichText::new(RoastEvent::ALL[i].label()).color(pal.secondary));
                    self.time_cell(ui, i);
                    self.temp_cell(ui, i, true, zone);
                    self.temp_cell(ui, i, false, zone);
                    ui.end_row();
                }
            });

        ui.add_space(16.0);
        let (et_deg, bt_deg) = (self.editor.designer().options.et_degree, self.editor.designer().options.bt_degree);
        ui.label(RichText::new("ET spline degree").color(pal.secondary));
        self.degree_row(ui, true, et_deg);
        ui.label(RichText::new("BT spline degree").color(pal.secondary));
        self.degree_row(ui, false, bt_deg);

        ui.add_space(16.0);
        ui.label(RichText::new("Temperature").color(pal.secondary));
        ui.horizontal(|ui| {
            let mode = self.editor.designer().mode;
            for m in ['C', 'F'] {
                let label = format!("\u{00b0}{m}");
                if ui.add(Button::new(label).selected(mode == m)).clicked() {
                    self.editor.set_mode(m);
                }
            }
        });

        if let Some(status) = self.status.clone() {
            ui.add_space(16.0);
            ui.label(RichText::new(status).color(pal.secondary));
        }
    }

    fn time_cell(&mut self, ui: &mut Ui, i: usize) {
        let model = if i == 0 {
            // CHARGE is the origin of the relative times
            ui.label(format_mmss(0.0));
            return;
        } else {
            self.editor.landmark_rel_time(i).map_or(EMPTY.to_owned(), format_mmss)
        };
        let field = &mut self.time_fields[i];
        let commit = number_field(ui, field, model.clone(), ("time", i));
        if let Commit::Text(text) = commit {
            let applied = parse_mmss(&text).and_then(|v| self.editor.set_landmark_time(i, v));
            let shown = match applied {
                Some(v) => format_mmss(v),
                None => {
                    self.status = Some("Enter a time as mm:ss".to_owned());
                    model
                }
            };
            set_field(&mut self.time_fields[i], shown);
        }
    }

    fn temp_cell(&mut self, ui: &mut Ui, i: usize, et: bool, zone: (f64, f64)) {
        let model = self.editor.landmark_temp(i, et).map_or(EMPTY.to_owned(), |v| reading(Some(v), 1));
        let field = if et { &mut self.et_fields[i] } else { &mut self.bt_fields[i] };
        let commit = number_field(ui, field, model.clone(), (if et { "et" } else { "bt" }, i));
        if let Commit::Text(text) = commit {
            let applied = text
                .trim()
                .parse::<f64>()
                .ok()
                .and_then(|v| self.editor.set_landmark_temp(i, et, v, zone));
            let shown = match applied {
                Some(v) => reading(Some(v), 1),
                None => {
                    self.status = Some("Enter a temperature".to_owned());
                    model
                }
            };
            let field = if et { &mut self.et_fields[i] } else { &mut self.bt_fields[i] };
            set_field(field, shown);
        }
    }

    fn degree_row(&mut self, ui: &mut Ui, et: bool, current: usize) {
        ui.horizontal(|ui| {
            for d in 1..=5 {
                if ui.add(Button::new(d.to_string()).selected(current == d)).clicked() {
                    self.editor.set_degree(et, d);
                }
            }
        });
    }

    fn chart(&mut self, ui: &mut Ui, pal: &Palette, chart: &ChartData, curves: Option<&Curves>) {
        let layout = chart.layout;
        let charge = chart.charge;
        let (x_lo, x_hi) = chart.x_range;
        let (y_lo, y_hi) = layout.y_bounds();
        let width = ui.available_width().max(1.0);
        let height = ui.available_height().max(1.0);

        let output = Plot::new("designer_plot")
            .width(width)
            .height(height)
            .show_background(false)
            .grid_color(pal.hairline)
            .show_axes([true, true])
            .show_x(false)
            .show_y(false)
            .label_formatter(|_| None)
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_axis_zoom_drag(false)
            .allow_double_click_reset(false)
            .auto_bounds([false, false])
            .x_grid_spacer(|input| {
                time_marks(input.bounds.0, input.bounds.1, 12)
                    .into_iter()
                    .map(|(value, step_size)| GridMark { value, step_size })
                    .collect()
            })
            .y_grid_spacer(move |_| {
                layout
                    .y_marks()
                    .into_iter()
                    .map(|(value, step_size)| GridMark { value, step_size })
                    .collect()
            })
            .x_axis_formatter(|mark, _| format_mmss(mark.value))
            .y_axis_formatter(move |mark, _| {
                if layout.in_temp_zone(mark.value) {
                    format!("{:.0}", mark.value)
                } else {
                    String::new()
                }
            })
            .show(ui, |plot_ui| {
                plot_ui.set_plot_bounds(PlotBounds::from_min_max([x_lo, y_lo], [x_hi, y_hi]));
                let rel = |t: f64| t - charge;

                // separator between the RoR band and the temperatures
                plot_ui.hline(HLine::new("", layout.temp_lo - layout.gap / 2.0).color(pal.hairline));

                if let Some(c) = curves {
                    let et: Vec<[f64; 2]> = c.times.iter().zip(&c.et).map(|(&t, &v)| [rel(t), v]).collect();
                    let bt: Vec<[f64; 2]> = c.times.iter().zip(&c.bt).map(|(&t, &v)| [rel(t), v]).collect();
                    let ror: Vec<[f64; 2]> =
                        c.times.iter().zip(&c.bt_ror).map(|(&t, &r)| [rel(t), layout.ror_to_y(r)]).collect();
                    plot_ui.line(Line::new("ET", et).color(pal.et).width(1.5));
                    plot_ui.line(Line::new("BT", bt).color(pal.bt).width(1.5));
                    plot_ui.line(Line::new("dBT", ror).color(pal.bt_ror).width(1.5));
                }

                let d = &chart.designer;
                let et_pts: Vec<[f64; 2]> = d.timex.iter().zip(&d.temp1).map(|(&t, &v)| [rel(t), v]).collect();
                let bt_pts: Vec<[f64; 2]> = d.timex.iter().zip(&d.temp2).map(|(&t, &v)| [rel(t), v]).collect();
                plot_ui.points(
                    Points::new("ET points", et_pts)
                        .shape(MarkerShape::Square)
                        .filled(false)
                        .radius(4.0)
                        .color(pal.et),
                );
                plot_ui.points(
                    Points::new("BT points", bt_pts)
                        .shape(MarkerShape::Square)
                        .filled(false)
                        .radius(4.0)
                        .color(pal.bt),
                );

                let times: Vec<f64> = chart.events.iter().map(|e| e.0).collect();
                let rows = label_rows(&times, LABEL_ROW_GAP_SECONDS);
                // labels near the right edge hang to the left of their line so they stay visible
                let right_edge = x_lo + (x_hi - x_lo) * 0.85;
                for (&(t, label), &row) in chart.events.iter().zip(&rows) {
                    plot_ui.vline(VLine::new(label, rel(t)).color(pal.secondary).width(1.0));
                    let y = layout.temp_hi - row as f64 * (layout.temp_hi - layout.temp_lo) * 0.06;
                    let anchor = if rel(t) > right_edge { Align2::RIGHT_TOP } else { Align2::LEFT_TOP };
                    plot_ui.text(
                        Text::new(
                            label,
                            PlotPoint::new(rel(t), y),
                            RichText::new(label).size(EVENT_LABEL_SIZE).color(pal.secondary),
                        )
                        .anchor(anchor),
                    );
                }

                // rate ticks inside the band, at its left edge
                let (rate_lo, rate_hi) = (layout.ror_lo, layout.ror_hi);
                for r in band_label_ticks(rate_lo, rate_hi) {
                    plot_ui.text(
                        Text::new(
                            "",
                            PlotPoint::new(x_lo, layout.ror_to_y(r)),
                            RichText::new(format!("{r:.0}")).size(EVENT_LABEL_SIZE).color(pal.secondary),
                        )
                        .anchor(Align2::LEFT_BOTTOM),
                    );
                }
                plot_ui.text(
                    Text::new(
                        "",
                        PlotPoint::new(x_lo, layout.ror_base() + layout.band),
                        RichText::new("dBT rate \u{00b0}/min").size(EVENT_LABEL_SIZE).color(pal.secondary),
                    )
                    .anchor(Align2::LEFT_TOP),
                );

                plot_ui.pointer_coordinate()
            });

        let response = output.response;
        let transform = output.transform;
        let b = transform.bounds();
        let (min, max) = (b.min(), b.max());
        let f = transform.frame();
        let map = ViewMap::new((min[0], max[0]), (min[1], max[1]), [f.left(), f.top(), f.right(), f.bottom()]);
        let zone = chart.zone;

        self.focus_rel = output.inner.map(|p| p.x);

        // Pointer input.
        let hover = response.hover_pos().map(|p| [p.x, p.y]);
        if hover.is_some_and(|p| self.editor.hit_test(&map, p).is_some()) {
            ui.ctx().set_cursor_icon(if self.editor.is_dragging() { CursorIcon::Grabbing } else { CursorIcon::Grab });
        }
        if response.drag_started_by(PointerButton::Primary) {
            if let Some(press) = ui.input(|i| i.pointer.press_origin()) {
                let press = [press.x, press.y];
                if self.editor.begin_drag(&map, press) {
                    self.status = None;
                }
            }
        }
        if response.dragged_by(PointerButton::Primary) && self.editor.is_dragging() {
            if let Some(p) = response.interact_pointer_pos() {
                self.editor.drag_to(&map, [p.x, p.y], zone);
            }
        }
        if response.drag_stopped() {
            self.editor.end_drag();
        }
        if response.clicked_by(PointerButton::Primary) {
            if let Some(p) = response.interact_pointer_pos() {
                let p = [p.x, p.y];
                let modifier = ui.input(|i| i.modifiers.shift || i.modifiers.alt || i.modifiers.ctrl);
                if modifier {
                    let r = self.editor.remove_at(&map, p);
                    self.report(r);
                } else if self.editor.hit_test(&map, p).is_none() {
                    let r = self.editor.add_at(&map, p, zone).map(|_| ());
                    self.report(r);
                }
            }
        }
        if response.secondary_clicked() {
            if let Some(p) = response.interact_pointer_pos() {
                let r = self.editor.remove_at(&map, [p.x, p.y]);
                self.report(r);
            }
        }
    }

    fn report(&mut self, result: Result<(), EditError>) {
        match result {
            Ok(()) => self.status = None,
            Err(e) => self.note(e.to_string()),
        }
    }
}

/// Everything the chart needs from the designer for one frame.
struct ChartData {
    designer: Designer,
    charge: f64,
    layout: ChartLayout,
    /// Temperature zone `(lo, hi)` for dragging and adding.
    zone: (f64, f64),
    x_range: (f64, f64),
    /// Enabled landmarks as (absolute time, label), sorted by time, with their label rows.
    events: Vec<(f64, &'static str)>,
    /// DROP time relative to CHARGE, if DROP is set.
    drop_rel: Option<f64>,
}

impl ChartData {
    fn new(editor: &Editor, curves: Option<&Curves>) -> Self {
        let designer = editor.designer().clone();
        let charge = editor.charge_time();
        let temps = designer.temp1.iter().chain(&designer.temp2).copied();
        let curve_temps = curves.into_iter().flat_map(|c| c.et.iter().chain(&c.bt).copied());
        let temp = finite_range(temps.chain(curve_temps));
        let ror = curves.and_then(|c| finite_range(c.bt_ror.iter().copied()));
        let layout = ChartLayout::new(temp, ror);
        let zone = (layout.temp_lo, layout.temp_hi);

        let times: Vec<f64> = match curves {
            Some(c) => c.times.iter().map(|t| t - charge).collect(),
            None => designer.timex.iter().map(|t| t - charge).collect(),
        };
        let x_range = time_range(&times);

        let mut events: Vec<(f64, &'static str)> = RoastEvent::ALL
            .iter()
            .enumerate()
            .filter_map(|(i, ev)| editor.landmark_index(i).map(|idx| (designer.timex[idx], ev.label())))
            .collect();
        events.sort_by(|a, b| a.0.total_cmp(&b.0));

        let drop_rel = editor.landmark_rel_time(6);
        ChartData { designer, charge, layout, zone, x_range, events, drop_rel }
    }
}

/// Lays out one readout: small grey label above a large monospace value.
fn readout(ui: &mut Ui, pal: &Palette, label: &str, value: &str, color: Color32) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).color(pal.secondary));
        ui.label(
            RichText::new(value)
                .font(FontId::new(READOUT_SIZE, FontFamily::Monospace))
                .color(color),
        );
    });
    ui.add_space(24.0);
}

/// Special events of `base` index its own `timex`, but the model reads them as indices into the
/// control points. Each event is moved to the control point nearest its time. Events whose time
/// is not in the profile are dropped, and the parallel lists are filtered with them.
fn rebase_special_events(base: &Profile, designer: &Designer) -> Profile {
    let mut out = base.clone();
    let Some(indices) = base.get("specialevents").and_then(Value::as_i64_vec) else {
        return out;
    };
    let base_times = base.timex();
    let nearest = |t: f64| {
        designer
            .timex
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - t).abs().total_cmp(&(b.1 - t).abs()))
            .map(|(i, _)| i as i64)
    };
    let mut keep = Vec::with_capacity(indices.len());
    let mut moved = Vec::with_capacity(indices.len());
    for &idx in &indices {
        let time = usize::try_from(idx).ok().and_then(|i| base_times.get(i)).copied();
        let new = time.and_then(nearest);
        keep.push(new.is_some());
        moved.push(new.unwrap_or(0));
    }
    let kept: Vec<i64> = moved.iter().zip(&keep).filter(|(_, k)| **k).map(|(i, _)| *i).collect();
    out.set("specialevents", Value::List(kept.into_iter().map(Value::Int).collect()));
    for key in ["specialeventstype", "specialeventsStrings", "specialeventsvalue"] {
        if let Some(Value::List(items)) = base.get(key).cloned() {
            if items.len() == keep.len() {
                let filtered = items.into_iter().zip(&keep).filter(|(_, k)| **k).map(|(v, _)| v).collect();
                out.set(key, Value::List(filtered));
            }
        }
    }
    out
}

fn theme_unit(mode: char) -> &'static str {
    artisan_ui::format::temp_unit(mode)
}

/// One editable number, synced from the model unless it is being typed in. Returns the typed
/// text when the field lost focus with a change.
fn number_field(ui: &mut Ui, field: &mut Field, model: String, salt: (&str, usize)) -> Commit {
    let response = ui.add(
        egui::TextEdit::singleline(&mut field.text)
            .id_salt(salt)
            .desired_width(56.0)
            .font(egui::TextStyle::Monospace),
    );
    if response.lost_focus() && field.text != field.shown {
        return Commit::Text(field.text.clone());
    }
    if !response.has_focus() {
        field.text = model.clone();
        field.shown = model;
    }
    Commit::None
}

fn set_field(field: &mut Field, text: String) {
    field.text = text.clone();
    field.shown = text;
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Rect, RawInput};

    fn sample() -> Profile {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog");
        Profile::load(path).expect("sample profile loads")
    }

    fn run_frames(view: &mut DesignerView, frames: usize) {
        let ctx = egui::Context::default();
        theme::apply(&ctx, false);
        for _ in 0..frames {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 700.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| view.ui(ui));
            out.textures_delta.clear();
        }
    }

    #[test]
    fn view_renders_sample_profile() {
        let mut view = DesignerView::from_profile(sample(), 0, DesignerOptions::default()).unwrap();
        run_frames(&mut view, 3);
    }

    #[test]
    fn view_renders_default_and_degenerate_designers() {
        let d = Designer::new_default('F', true, true, DesignerOptions::default()).unwrap();
        let mut view = DesignerView::new(d, sample());
        run_frames(&mut view, 2);

        // two points: the spline cannot be fitted; the view must still draw
        let mut tiny = Designer::new_default('C', false, false, DesignerOptions::default()).unwrap();
        tiny.timex.truncate(2);
        tiny.temp1.truncate(2);
        tiny.temp2.truncate(2);
        let mut view = DesignerView::new(tiny, sample());
        run_frames(&mut view, 2);
    }

    #[test]
    fn create_profile_converts_and_keeps_mode() {
        let view = DesignerView::from_profile(sample(), 0, DesignerOptions::default()).unwrap();
        let p = view.create_profile().unwrap();
        assert_eq!(p.mode(), 'C');
        assert_eq!(p.timex().len(), p.temp1().len());
        assert!(p.timex().len() > 100, "one-second grid");
        assert_eq!(p.title(), sample().title(), "other keys kept from the base profile");
    }

    #[test]
    fn take_profile_returns_created_once() {
        let mut view = DesignerView::from_profile(sample(), 0, DesignerOptions::default()).unwrap();
        assert!(view.take_profile().is_none());
        view.created = Some(view.create_profile().unwrap());
        assert!(view.take_profile().is_some());
        assert!(view.take_profile().is_none());
    }
}

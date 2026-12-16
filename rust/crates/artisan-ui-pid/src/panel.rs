//! The software PID panel: an egui widget for [`PidController`], after the Artisan PID dialog.
//!
//! Layout follows `rust/DESIGN.md`: text buttons with hairlines, the active state as
//! an inverted fill, monospace numbers, and hairline separators between sections.
//! Edits are committed to the controller when a field loses focus (numbers) or
//! changes (text), so a half-typed value never reaches the PID.

use crate::controller::{PidController, RampSoakRow, SvMode, MAX_SEGMENTS};
use crate::rs_sets::RS_SETS;
use artisan_pid::Gains;
use artisan_ui::format::{format_mmss, reading, EMPTY};
use artisan_ui::theme::{BODY_SIZE, READOUT_SIZE};
use egui::{vec2, Align, Button, ComboBox, FontId, Grid, Layout, RichText, TextEdit, Ui};
use std::collections::HashMap;

/// Ramp/soak row actions as pid_dialogs.py lists them; the index is the `svActions` code + 1.
/// The slider names use Artisan's default event types (the dialog shows the configured ones).
const ROW_ACTIONS: [&str; 27] = [
    "", "Pop Up", "Call Program", "Event Button", "Slider Air", "Slider Drum", "Slider Damper",
    "Slider Burner", "START", "DRY END", "FC START", "FC END", "SC START", "SC END", "DROP",
    "COOL END", "OFF", "CHARGE", "RampSoak ON", "RampSoak OFF", "PID ON", "PID OFF", "SV",
    "Playback ON", "Playback OFF", "Set Canvas Color", "Reset Canvas Color",
];

/// Label of an `svActions` code; codes outside the list read as their number.
fn action_label(code: i32) -> String {
    usize::try_from(code + 1)
        .ok()
        .and_then(|i| ROW_ACTIONS.get(i))
        .map_or_else(|| code.to_string(), |s| (*s).to_owned())
}

/// Key of one editable field: a name and an index (row or set number).
type FieldKey = (&'static str, usize);

/// Text of one editable field and the model text it was last synced to.
#[derive(Debug, Default, Clone)]
struct Field {
    text: String,
    shown: String,
}

/// The PID panel. Holds only display state; the settings live in [`PidController`].
pub struct PidPanel {
    /// Temperature unit mode, `'C'` or `'F'`, for the readout units.
    pub mode: char,
    /// Input source choices as `(pidSource value, label)` in display order. Extra
    /// curves are added by the caller, with values 3 and up.
    pub sources: Vec<(u32, String)>,
    /// The stored ramp/soak set shown in the set row (0-based).
    rs_set: usize,
    fields: HashMap<FieldKey, Field>,
}

impl Default for PidPanel {
    fn default() -> Self {
        Self::new('C')
    }
}

impl PidPanel {
    /// Creates a panel for the temperature unit `mode`. The input choices are ET and BT.
    pub fn new(mode: char) -> Self {
        Self {
            mode,
            sources: vec![(2, "ET".to_owned()), (1, "BT".to_owned())],
            rs_set: 0,
            fields: HashMap::new(),
        }
    }

    /// Shows the panel. Changes made in it are applied to `ctl` in the same frame.
    pub fn ui(&mut self, ui: &mut Ui, ctl: &mut PidController) {
        let mut s = ctl.settings().clone();
        let on = ctl.is_on();
        let mut toggle = None;
        let mut mode = None;
        let unit = artisan_ui::format::temp_unit(self.mode);
        ui.add_space(8.0);

        // Power and readouts.
        ui.horizontal(|ui| {
            ui.label(RichText::new("PID").weak());
            if ui.add(Button::new(if on { "ON" } else { "OFF" }).selected(on)).clicked() {
                toggle = Some(!on);
            }
        });
        ui.horizontal(|ui| {
            readout(ui, "SV", &format!("{}{}", reading(Some(ctl.sv()), 1), unit));
            ui.add_space(16.0);
            let duty = match ctl.duty() {
                Some(d) => reading(Some(d), 1) + "%",
                None => EMPTY.to_owned(),
            };
            readout(ui, "Duty", &duty);
        });
        ui.separator();

        // Manual SV with steps.
        ui.horizontal(|ui| {
            ui.label(RichText::new("SV").weak());
            if let Some(v) = self.numeric(ui, ("manual_sv", 0), format!("{:.0}", s.manual_sv), 56.0, parse_number) {
                s.manual_sv = v;
            }
            for step in [-5.0, -1.0, 1.0, 5.0] {
                let label = if step > 0.0 { format!("+{step:.0}") } else { format!("\u{2212}{:.0}", -step) };
                if ui.add(Button::new(label)).clicked() {
                    s.manual_sv += step;
                }
            }
        });

        // Mode.
        ui.horizontal(|ui| {
            for m in SvMode::ALL {
                if ui.add(Button::new(m.label()).selected(ctl.mode() == m)).clicked() {
                    mode = Some(m);
                }
            }
        });
        ui.separator();

        // Input source.
        ui.horizontal(|ui| {
            ui.label(RichText::new("Input").weak());
            let selected = self.source_label(s.source);
            ComboBox::from_id_salt("artisan-pid-source").selected_text(selected).show_ui(ui, |ui| {
                for (value, name) in &self.sources {
                    ui.selectable_value(&mut s.source, *value, name.as_str());
                }
            });
        });

        // Gains.
        ui.horizontal(|ui| {
            for (name, key, value) in [
                ("P", "kp", s.gains.kp),
                ("I", "ki", s.gains.ki),
                ("D", "kd", s.gains.kd),
            ] {
                ui.label(RichText::new(name).weak());
                if let Some(v) = self.numeric(ui, (key, 0), format!("{value:.3}"), 64.0, parse_number) {
                    set_gain(&mut s.gains, key, v);
                }
            }
        });

        // Gain scheduling.
        ui.horizontal(|ui| {
            let scheduling = s.schedule.enabled;
            if ui.add(Button::new("Schedule").selected(scheduling)).clicked() {
                s.schedule.enabled = !scheduling;
            }
            ui.add_enabled_ui(scheduling, |ui| {
                if ui.add(Button::new("PV").selected(scheduling && !s.schedule.on_setpoint)).clicked() {
                    s.schedule.on_setpoint = false;
                }
                if ui.add(Button::new("SV").selected(scheduling && s.schedule.on_setpoint)).clicked() {
                    s.schedule.on_setpoint = true;
                }
                if ui.add(Button::new("x").selected(scheduling && !s.schedule.quadratic)).clicked() {
                    s.schedule.quadratic = false;
                }
                if ui.add(Button::new("x\u{00b2}").selected(scheduling && s.schedule.quadratic)).clicked() {
                    s.schedule.quadratic = true;
                }
            });
        });
        if s.schedule.enabled {
            Grid::new("artisan-pid-schedule").num_columns(4).spacing([8.0, 4.0]).show(ui, |ui| {
                ui.label("");
                for set in 0..3 {
                    ui.label(RichText::new(format!("set {set}")).weak());
                }
                ui.end_row();
                ui.label(RichText::new("at").weak());
                for (i, point) in s.schedule.points.iter_mut().enumerate() {
                    if let Some(v) = self.numeric(ui, ("point", i), format!("{:.0}", *point), 56.0, parse_number) {
                        *point = v;
                    }
                }
                ui.end_row();
                let base = s.gains;
                for (name, pick) in [("P", 0usize), ("I", 1), ("D", 2)] {
                    ui.label(RichText::new(name).weak());
                    let base_value = [base.kp, base.ki, base.kd][pick];
                    ui.label(RichText::new(reading(Some(base_value), 3)).monospace().weak());
                    for (set_idx, set) in [(1usize, s.set1), (2, s.set2)] {
                        let key = match pick { 0 => "s_kp", 1 => "s_ki", _ => "s_kd" };
                        let value = [set.kp, set.ki, set.kd][pick];
                        let field_key = (key, set_idx);
                        if let Some(v) = self.numeric(ui, field_key, format!("{value:.3}"), 64.0, parse_number) {
                            let target = if set_idx == 1 { &mut s.set1 } else { &mut s.set2 };
                            set_gain(target, ["kp", "ki", "kd"][pick], v);
                        }
                    }
                    ui.end_row();
                }
            });
        }
        ui.separator();

        // Output limits and duty step.
        ui.horizontal(|ui| {
            ui.label(RichText::new("Output").weak());
            ui.label(RichText::new("min").weak());
            if let Some(v) = self.numeric(ui, ("duty_min", 0), format!("{:.0}", s.duty_min), 48.0, parse_number) {
                s.duty_min = v.clamp(-100.0, 100.0);
            }
            ui.label(RichText::new("max").weak());
            if let Some(v) = self.numeric(ui, ("duty_max", 0), format!("{:.0}", s.duty_max), 48.0, parse_number) {
                s.duty_max = v.clamp(-100.0, 100.0);
            }
            ui.label(RichText::new("step").weak());
            if let Some(v) = self.numeric(ui, ("duty_steps", 0), format!("{:.1}", s.duty_steps), 48.0, parse_number) {
                s.duty_steps = v.max(0.0);
            }
        });
        ui.separator();

        // Ramp/soak table.
        ui.horizontal(|ui| {
            ui.label(RichText::new("Ramp-Soak").weak());
            if let Some(text) = self.text(ui, ("label", 0), s.label.clone(), 160.0) {
                s.label = text;
            }
        });
        let mut remove = None;
        let mut store = None;
        let mut load = None;
        Grid::new("artisan-pid-table").num_columns(6).spacing([8.0, 4.0]).show(ui, |ui| {
            for head in ["SV", "Ramp", "Soak", "Action", "Description", ""] {
                ui.label(RichText::new(head).weak());
            }
            ui.end_row();
            for i in 0..s.rows.len() {
                if let Some(v) = self.numeric(ui, ("row_sv", i), format!("{:.0}", s.rows[i].sv), 48.0, parse_number) {
                    s.rows[i].sv = v.clamp(0.0, 999.0);
                }
                if let Some(v) = self.numeric(ui, ("row_ramp", i), format_mmss(f64::from(s.rows[i].ramp)), 66.0, parse_mmss) {
                    s.rows[i].ramp = v.clamp(0.0, 86_399.0) as u32;
                }
                if let Some(v) = self.numeric(ui, ("row_soak", i), format_mmss(f64::from(s.rows[i].soak)), 66.0, parse_mmss) {
                    s.rows[i].soak = v.clamp(0.0, 86_399.0) as u32;
                }
                ComboBox::from_id_salt(("artisan-pid-row-action", i))
                    .width(120.0)
                    .selected_text(action_label(s.rows[i].action))
                    .show_ui(ui, |ui| {
                        for code in -1..ROW_ACTIONS.len() as i32 - 1 {
                            ui.selectable_value(&mut s.rows[i].action, code, action_label(code));
                        }
                    });
                if let Some(text) = self.text(ui, ("row_desc", i), s.rows[i].description.clone(), 140.0) {
                    s.rows[i].description = text;
                }
                if ui.add(Button::new("\u{00d7}")).on_hover_text("Remove row").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            let full = s.rows.len() >= MAX_SEGMENTS;
            let room = MAX_SEGMENTS.saturating_sub(s.rows.len());
            ui.add_enabled_ui(!full, |ui| {
                if ui.add(Button::new("Add row")).clicked() {
                    s.rows.push(RampSoakRow::default());
                }
            });
            ui.label(RichText::new(format!("{room} free")).weak());
        });

        // Stored ramp/soak sets (RS1..RS3 in the Python dialog).
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Set").weak());
            for n in 0..RS_SETS {
                if ui.add(Button::new(format!("{}", n + 1)).selected(self.rs_set == n)).clicked() {
                    self.rs_set = n;
                }
            }
            let n = self.rs_set;
            let label = s.rs_sets[n].label.clone();
            if let Some(text) = self.text(ui, ("rs_label", n), label, 160.0) {
                s.rs_sets[n].label = text;
            }
            if ui.add(Button::new("Store")).on_hover_text("Copy the table into this set").clicked() {
                store = Some(n);
            }
            if ui.add(Button::new("Load")).on_hover_text("Copy this set into the table").clicked() {
                load = Some(n);
            }
        });

        // Apply.
        if let Some(i) = remove {
            s.rows.remove(i);
        }
        if let Some(n) = store {
            s.store_rs_set(n);
        }
        if let Some(n) = load {
            s.load_rs_set(n);
        }
        if s != *ctl.settings() {
            ctl.set_settings(s);
        }
        if let Some(m) = mode {
            ctl.set_mode(m);
        }
        match toggle {
            Some(true) => ctl.on(),
            Some(false) => ctl.off(),
            None => {}
        }
    }

    fn source_label(&self, source: u32) -> String {
        self.sources
            .iter()
            .find(|(v, _)| *v == source)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| format!("#{source}"))
    }

    /// A numeric text field. Returns the new value when it was committed with valid text.
    fn numeric(
        &mut self,
        ui: &mut Ui,
        key: FieldKey,
        model: String,
        width: f32,
        parse: fn(&str) -> Option<f64>,
    ) -> Option<f64> {
        let id = ui.scope_id().with(key);
        let focused = ui.memory(|m| m.has_focus(id));
        let field = self.fields.entry(key).or_default();
        sync(field, &model, focused);
        let size = vec2(width, ui.spacing().interact_size.y);
        let response = ui.add_sized(
            size,
            TextEdit::singleline(&mut field.text).id(id).font(FontId::monospace(BODY_SIZE)),
        );
        if response.lost_focus() {
            // Force a resync from the model on the next frame, whatever was typed.
            field.shown.clear();
            return parse(&field.text);
        }
        None
    }

    /// A text field that reports every change.
    fn text(&mut self, ui: &mut Ui, key: FieldKey, model: String, width: f32) -> Option<String> {
        let id = ui.scope_id().with(key);
        let focused = ui.memory(|m| m.has_focus(id));
        let field = self.fields.entry(key).or_default();
        sync(field, &model, focused);
        let size = vec2(width, ui.spacing().interact_size.y);
        let response = ui.add_sized(size, TextEdit::singleline(&mut field.text).id(id));
        if response.changed() {
            field.shown = field.text.clone();
            return Some(field.text.clone());
        }
        None
    }
}

/// Replaces the field text with the model text unless the user is typing in it.
fn sync(field: &mut Field, model: &str, focused: bool) {
    if !focused && field.shown != model {
        field.text = model.to_owned();
        field.shown = model.to_owned();
    }
}

fn set_gain(g: &mut Gains, which: &str, v: f64) {
    let v = v.max(0.0);
    match which {
        "kp" => g.kp = v,
        "ki" => g.ki = v,
        _ => g.kd = v,
    }
}

fn readout(ui: &mut Ui, label: &str, value: &str) {
    ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        ui.label(RichText::new(label).weak());
        ui.label(RichText::new(value).font(FontId::monospace(READOUT_SIZE)));
    });
}

fn parse_number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Parses `mm:ss`, or a plain number of seconds.
fn parse_mmss(text: &str) -> Option<f64> {
    let t = text.trim();
    match t.split_once(':') {
        Some((m, s)) => {
            let m: u64 = m.trim().parse().ok()?;
            let s: u64 = s.trim().parse().ok()?;
            if s >= 60 || m > 99_999 {
                return None;
            }
            Some((m * 60 + s) as f64)
        }
        None => t.parse::<u64>().ok().filter(|v| *v <= 99_999 * 60).map(|v| v as f64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_action_labels_follow_the_python_codes() {
        // pid_dialogs.py: combo index = svActions code + 1.
        assert_eq!(action_label(-1), "");
        assert_eq!(action_label(0), "Pop Up");
        assert_eq!(action_label(17), "RampSoak ON");
        assert_eq!(action_label(21), "SV");
        assert_eq!(action_label(25), "Reset Canvas Color");
        assert_eq!(action_label(26), "26");
        assert_eq!(action_label(-5), "-5");
    }

    #[test]
    fn mmss_parses_both_forms() {
        assert_eq!(parse_mmss("01:30"), Some(90.0));
        assert_eq!(parse_mmss(" 2:05 "), Some(125.0));
        assert_eq!(parse_mmss("45"), Some(45.0));
        assert_eq!(parse_mmss("01:75"), None);
        assert_eq!(parse_mmss("x"), None);
    }

    #[test]
    fn sync_keeps_text_while_typing() {
        let mut f = Field::default();
        sync(&mut f, "10", false);
        assert_eq!(f.text, "10");
        f.text = "12".into();
        sync(&mut f, "11", true);
        assert_eq!(f.text, "12", "focused field is not overwritten");
        sync(&mut f, "11", false);
        assert_eq!(f.text, "11");
    }

    #[test]
    fn source_label_falls_back_to_number() {
        let p = PidPanel::new('C');
        assert_eq!(p.source_label(1), "BT");
        assert_eq!(p.source_label(7), "#7");
    }
}

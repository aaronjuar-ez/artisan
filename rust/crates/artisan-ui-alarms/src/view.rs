//! The Alarms dialog as an egui panel: the alarm table, its toolbar, the alarm-set tab and the
//! Apply action. The layout follows `rust/DESIGN.md`: text buttons with hairlines, the active
//! state as an inverted fill, hairlines between rows, no rounded corners.
//!
//! The panel edits a copy of the alarm set. Apply returns the whole state (see
//! [`AlarmDialogState`]); nothing reaches the application before that, as in the dialog.

use crate::file;
use crate::table::{
    action_index, action_labels, condition_index, guard_text, offset_text,
    temperature_text, time_index, AlarmTable, SourceNames, CONDITION_LABELS, TIME_LABELS,
};
use artisan_alarms::{AlarmSet, AlarmSets};
use artisan_ui::theme::{palette, Palette, BODY_SIZE};
use egui::{
    vec2, Align, Button, ComboBox, CornerRadius, DragValue, FontId, Layout, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui,
};
use std::collections::HashMap;
use std::path::Path;

/// Column widths in points, on the 8-point grid. Order: Nr, Status, If Alarm, But Not, From,
/// Time, Source, Condition, Value, Action, Beep, Description.
const WIDTHS: [f32; 12] = [40.0, 56.0, 64.0, 64.0, 96.0, 72.0, 136.0, 64.0, 80.0, 144.0, 48.0, 240.0];

/// Column headers, as `createalarmtable` sets them.
const HEADERS: [&str; 12] = [
    "Nr", "Status", "If Alarm", "But Not", "From", "Time", "Source", "Condition", "Value", "Action",
    "Beep", "Description",
];

/// Everything the Alarms dialog keeps: the table, the alarm sets, the file, and the options that
/// Python's `closealarms` saves. Used both to open the panel and as the result of Apply.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlarmDialogState {
    /// The alarm table. Its label is the current alarm set label (`alarmsetlabel`).
    pub set: AlarmSet,
    /// The ten stored alarm sets (`alarmsets`).
    pub sets: AlarmSets,
    /// The `.alrm` file the table was loaded from (`alarmsfile`), empty when none.
    pub alarms_file: String,
    /// Load alarms from the profile (`loadalarmsfromprofile`).
    pub load_from_profile: bool,
    /// Load alarms from the background profiles (`loadalarmsfrombackground`).
    pub load_from_background: bool,
    /// Pop-up timeout in seconds, 0 to 120 (`alarm_popup_timout`).
    pub popup_timeout: u32,
}

/// What the panel asks the application to do, returned by [`AlarmTableView::ui`].
#[derive(Debug, Clone, PartialEq)]
pub enum AlarmTableOutcome {
    /// Apply was pressed. The state is the table as Python's `savealarms` would store it.
    Apply(AlarmDialogState),
    /// An `.alrm` file was loaded into the table. The path is the one given.
    Loaded(String),
    /// The table was saved to this path.
    Saved(String),
    /// Loading or saving failed. The message is also shown in the panel.
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Table,
    Sets,
}

/// A text cell's buffer and the model text it was last synced to.
#[derive(Debug, Default, Clone)]
struct Text {
    text: String,
    shown: String,
}

/// Cells that are edited as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    Guard,
    NegGuard,
    Offset,
    Temperature,
}

/// The alarm table panel. Holds display state and the edited copy of the alarm sets.
pub struct AlarmTableView {
    table: AlarmTable,
    sources: SourceNames,
    selected: Option<usize>,
    tab: Tab,
    sets: AlarmSets,
    set_selected: Option<usize>,
    alarms_file: String,
    path: String,
    load_from_profile: bool,
    load_from_background: bool,
    popup_timeout: u32,
    status: String,
    fields: HashMap<(Field, usize), Text>,
}

impl AlarmTableView {
    /// Opens the panel on `state`, with the Source and Action names of `sources`.
    pub fn new(state: AlarmDialogState, sources: SourceNames) -> Self {
        Self {
            table: AlarmTable::new(&state.set, &sources),
            sources,
            selected: None,
            tab: Tab::Table,
            sets: state.sets,
            set_selected: None,
            alarms_file: state.alarms_file,
            path: String::new(),
            load_from_profile: state.load_from_profile,
            load_from_background: state.load_from_background,
            popup_timeout: state.popup_timeout.min(120),
            status: String::new(),
            fields: HashMap::new(),
        }
    }

    /// The state Apply returns: the table as it would be saved, with the sets and options.
    pub fn state(&self) -> AlarmDialogState {
        AlarmDialogState {
            set: self.table.to_set(),
            sets: self.sets.clone(),
            alarms_file: self.alarms_file.clone(),
            load_from_profile: self.load_from_profile,
            load_from_background: self.load_from_background,
            popup_timeout: self.popup_timeout,
        }
    }

    /// Changes the Source and Action names, for a different number of extra devices.
    pub fn set_sources(&mut self, sources: SourceNames) {
        self.table.set_sources(&sources);
        self.sources = sources;
        self.fields.clear();
    }

    /// The table being edited.
    pub fn table(&self) -> &AlarmTable {
        &self.table
    }

    /// The selected row, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Selects a row. An index past the end clears the selection.
    pub fn select(&mut self, row: Option<usize>) {
        self.selected = row.filter(|i| *i < self.table.len());
    }

    /// Add: a new row with the default values, selected.
    pub fn add(&mut self) {
        let i = self.table.add_default();
        self.after_structure_change(Some(i));
    }

    /// Duplicate: a copy of the selected row, appended and selected. Nothing if no row is selected.
    pub fn duplicate(&mut self) {
        if let Some(copy) = self.selected.and_then(|s| self.table.duplicate(s)) {
            self.after_structure_change(Some(copy));
        }
    }

    /// Insert: a copy of the selected row, placed before it. Nothing if no row is selected.
    pub fn insert(&mut self) {
        if let Some(at) = self.selected.and_then(|s| self.table.insert_before(s)) {
            self.after_structure_change(Some(at));
        }
    }

    /// Delete: the selected row, or the last row when none is selected.
    pub fn delete(&mut self) {
        let next = self.table.delete(self.selected);
        self.after_structure_change(next);
    }

    /// All On: every row's Status is set.
    pub fn all_on(&mut self) {
        self.table.set_all_enabled(true);
    }

    /// All Off: every row's Status is cleared.
    pub fn all_off(&mut self) {
        self.table.set_all_enabled(false);
    }

    /// Clear: removes every row, the label and the file name.
    pub fn clear(&mut self) {
        self.table.clear();
        self.alarms_file.clear();
        self.after_structure_change(None);
    }

    /// Loads an `.alrm` file into the table, replacing its rows and keeping the label.
    pub fn load_file(&mut self, path: &str) -> Result<(), String> {
        let set = file::load_alrm(Path::new(path), &self.sources)
            .map_err(|e| format!("Error loading alarm file: {e}"))?;
        self.table.replace_alarms(&set, &self.sources);
        self.alarms_file = path.to_owned();
        self.after_structure_change(None);
        Ok(())
    }

    /// Saves the table as an `.alrm` file. The file name shown in the panel does not change.
    pub fn save_file(&mut self, path: &str) -> Result<(), String> {
        file::save_alrm(Path::new(path), &self.table.to_set())
            .map_err(|e| format!("Error saving alarm file: {e}"))
    }

    /// The table as tab-separated text, for Copy Table: header, then one line per row, with the
    /// cells as the panel shows them (Python's `copyAlarmTabletoClipboard`).
    pub fn copy_text(&self) -> String {
        let mut out = HEADERS.join("\t");
        out.push('\n');
        let labels = self.sources.labels();
        let actions = action_labels(&self.sources.sliders);
        for (i, row) in self.table.rows().iter().enumerate() {
            let source = self
                .table
                .source_combo(i)
                .and_then(|k| labels.get(k).cloned())
                .unwrap_or_default();
            let cells = [
                (i + 1).to_string(),
                row.enabled.to_string().replace("true", "True").replace("false", "False"),
                guard_text(row.guard),
                guard_text(row.negguard),
                time_index(row.time).map_or(String::new(), |k| TIME_LABELS[k].to_owned()),
                offset_text(row.offset),
                source,
                condition_index(row.condition).map_or(String::new(), |k| CONDITION_LABELS[k].to_owned()),
                temperature_text(row.temperature),
                action_index(row.action).map_or(String::new(), |k| actions[k].clone()),
                row.beep.to_string().replace("true", "True").replace("false", "False"),
                row.description.clone(),
            ];
            out.push_str(&cells.join("\t"));
            out.push('\n');
        }
        out
    }

    /// Shows the panel. Returns what the application should do, if anything happened that it
    /// must act on (Apply, a load or a save).
    pub fn ui(&mut self, ui: &mut Ui, dark: bool) -> Option<AlarmTableOutcome> {
        let p = palette(dark);
        let mut outcome = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(Button::new("Alarm Table").selected(self.tab == Tab::Table)).clicked() {
                self.tab = Tab::Table;
            }
            if ui.add(Button::new("Alarm Sets").selected(self.tab == Tab::Sets)).clicked() {
                self.tab = Tab::Sets;
            }
        });
        ui.add_space(8.0);
        rule(ui, &p);
        ui.add_space(8.0);
        match self.tab {
            Tab::Table => self.table_tab(ui, &p, &mut outcome),
            Tab::Sets => self.sets_tab(ui, &p),
        }
        ui.add_space(8.0);
        rule(ui, &p);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.status).color(p.secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::new("Apply")).clicked() {
                    outcome = Some(AlarmTableOutcome::Apply(self.state()));
                }
            });
        });
        outcome
    }

    fn after_structure_change(&mut self, selected: Option<usize>) {
        self.selected = selected.filter(|i| *i < self.table.len());
        self.fields.clear();
    }

    fn table_tab(&mut self, ui: &mut Ui, p: &Palette, outcome: &mut Option<AlarmTableOutcome>) {
        let has_selection = self.selected.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::new("Add")).clicked() {
                self.add();
            }
            if ui.add_enabled(has_selection, Button::new("Insert")).clicked() {
                self.insert();
            }
            if ui.add_enabled(has_selection, Button::new("Duplicate")).clicked() {
                self.duplicate();
            }
            if ui.add(Button::new("Delete")).clicked() {
                self.delete();
            }
            if ui.add(Button::new("Copy Table")).clicked() {
                ui.ctx().copy_text(self.copy_text());
                self.status = "Alarm table copied to clipboard".into();
            }
            if ui.add(Button::new("All On")).clicked() {
                self.all_on();
            }
            if ui.add(Button::new("All Off")).clicked() {
                self.all_off();
            }
            if ui.add(Button::new("Clear")).clicked() {
                self.clear();
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.path)
                    .desired_width(240.0)
                    .hint_text("file.alrm")
                    .font(FontId::monospace(BODY_SIZE)),
            );
            let path = self.path.trim().to_owned();
            if ui.add(Button::new("Load")).clicked() && !path.is_empty() {
                *outcome = Some(match self.load_file(&path) {
                    Ok(()) => {
                        self.status = format!("Loaded {path}");
                        AlarmTableOutcome::Loaded(path.clone())
                    }
                    Err(e) => {
                        self.status = e.clone();
                        AlarmTableOutcome::Failed(e)
                    }
                });
            }
            if ui.add(Button::new("Save")).clicked() && !path.is_empty() {
                *outcome = Some(match self.save_file(&path) {
                    Ok(()) => {
                        self.status = format!("Saved {path}");
                        AlarmTableOutcome::Saved(path.clone())
                    }
                    Err(e) => {
                        self.status = e.clone();
                        AlarmTableOutcome::Failed(e)
                    }
                });
            }
            let shown = if self.alarms_file.is_empty() { "No file" } else { &self.alarms_file };
            ui.label(RichText::new(shown).color(p.secondary));
        });
        ui.add_space(8.0);
        self.grid(ui, p);
        ui.add_space(8.0);
        rule(ui, p);
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.load_from_profile, "Load from profile");
            ui.checkbox(&mut self.load_from_background, "Load from background");
            ui.label(RichText::new("Pop Up Timeout").color(p.secondary));
            ui.add(DragValue::new(&mut self.popup_timeout).range(0..=120).suffix("s"));
            ui.label(RichText::new("Label").color(p.secondary));
            let mut label = self.table.label().to_owned();
            if ui.add(TextEdit::singleline(&mut label).desired_width(200.0)).changed() {
                self.table.set_label(label);
            }
        });
    }

    fn grid(&mut self, ui: &mut Ui, p: &Palette) {
        let height = (ui.available_height() - 160.0).clamp(160.0, 480.0);
        ScrollArea::both()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (w, head) in WIDTHS.iter().zip(HEADERS) {
                        cell(ui, *w, |ui| {
                            ui.label(RichText::new(head).color(p.secondary));
                        });
                    }
                });
                rule(ui, p);
                for i in 0..self.table.len() {
                    let response = ui.horizontal(|ui| self.row(ui, i)).response;
                    let r = response.rect;
                    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, p.hairline));
                }
            });
    }

    fn row(&mut self, ui: &mut Ui, i: usize) {
        let row = self.table.rows()[i].clone();
        let labels = self.sources.labels();
        let actions = action_labels(&self.sources.sliders);

        // Nr: selects the row.
        cell(ui, WIDTHS[0], |ui| {
            if ui.selectable_label(self.selected == Some(i), (i + 1).to_string()).clicked() {
                self.selected = Some(i);
            }
        });
        // Status.
        let mut enabled = row.enabled;
        cell(ui, WIDTHS[1], |ui| {
            if ui.checkbox(&mut enabled, "ON").changed() {
                if let Some(r) = self.table.row_mut(i) {
                    r.enabled = enabled;
                }
            }
        });
        // If Alarm, But Not.
        if let Some(text) = self.text_cell(ui, Field::Guard, i, guard_text(row.guard), WIDTHS[2]) {
            self.table.set_guard_text(i, &text);
        }
        if let Some(text) = self.text_cell(ui, Field::NegGuard, i, guard_text(row.negguard), WIDTHS[3]) {
            self.table.set_negguard_text(i, &text);
        }
        // From.
        let from_now = time_index(row.time);
        let mut from = from_now;
        cell(ui, WIDTHS[4], |ui| {
            ComboBox::from_id_salt(("artisan-alarms-from", i))
                .width(WIDTHS[4] - 16.0)
                .selected_text(from_now.map_or("", |k| TIME_LABELS[k]))
                .show_ui(ui, |ui| {
                    for (k, label) in TIME_LABELS.iter().enumerate() {
                        ui.selectable_value(&mut from, Some(k), *label);
                    }
                });
        });
        if from != from_now {
            if let Some(k) = from {
                self.table.set_time_index(i, k as i64);
            }
        }
        // Time (offset).
        if let Some(text) = self.text_cell(ui, Field::Offset, i, offset_text(row.offset), WIDTHS[5]) {
            let _ = self.table.set_offset_text(i, &text);
        }
        // Source.
        let source_now = self.table.source_combo(i);
        let mut source = source_now;
        cell(ui, WIDTHS[6], |ui| {
            ComboBox::from_id_salt(("artisan-alarms-source", i))
                .width(WIDTHS[6] - 16.0)
                .selected_text(source_now.and_then(|k| labels.get(k)).cloned().unwrap_or_default())
                .show_ui(ui, |ui| {
                    for (k, label) in labels.iter().enumerate() {
                        ui.selectable_value(&mut source, Some(k), label.as_str());
                    }
                });
        });
        if source != source_now {
            if let Some(k) = source {
                self.table.set_source_index(i, k as i64);
            }
        }
        // Condition.
        let cond_now = condition_index(row.condition);
        let mut cond = cond_now;
        cell(ui, WIDTHS[7], |ui| {
            ComboBox::from_id_salt(("artisan-alarms-cond", i))
                .width(WIDTHS[7] - 16.0)
                .selected_text(cond_now.map_or("", |k| CONDITION_LABELS[k]))
                .show_ui(ui, |ui| {
                    for (k, label) in CONDITION_LABELS.iter().enumerate() {
                        ui.selectable_value(&mut cond, Some(k), *label);
                    }
                });
        });
        if cond != cond_now {
            if let Some(k) = cond {
                self.table.set_condition_index(i, k as i64);
            }
        }
        // Value.
        if let Some(text) = self.text_cell(ui, Field::Temperature, i, temperature_text(row.temperature), WIDTHS[8]) {
            self.table.set_value_text(i, &text);
        }
        // Action.
        let action_now = action_index(row.action);
        let mut action = action_now;
        cell(ui, WIDTHS[9], |ui| {
            ComboBox::from_id_salt(("artisan-alarms-action", i))
                .width(WIDTHS[9] - 16.0)
                .selected_text(action_now.map_or(String::new(), |k| actions[k].clone()))
                .show_ui(ui, |ui| {
                    for (k, label) in actions.iter().enumerate() {
                        ui.selectable_value(&mut action, Some(k), label.as_str());
                    }
                });
        });
        if action != action_now {
            if let Some(k) = action {
                self.table.set_action_index(i, k as i64);
            }
        }
        // Beep.
        let mut beep = row.beep;
        cell(ui, WIDTHS[10], |ui| {
            if ui.checkbox(&mut beep, "").changed() {
                if let Some(r) = self.table.row_mut(i) {
                    r.beep = beep;
                }
            }
        });
        // Description.
        let mut description = row.description.clone();
        cell(ui, WIDTHS[11], |ui| {
            if ui.add(TextEdit::singleline(&mut description).desired_width(WIDTHS[11] - 16.0)).changed() {
                if let Some(r) = self.table.row_mut(i) {
                    r.description = description.clone();
                }
            }
        });
    }

    /// A text cell that is edited live. Its text follows the model unless it has the focus.
    /// Returns the new text when the user changed it.
    fn text_cell(&mut self, ui: &mut Ui, field: Field, i: usize, model: String, width: f32) -> Option<String> {
        let id = ui.scope_id().with(("artisan-alarms-field", field, i));
        let focused = ui.memory(|m| m.has_focus(id));
        let entry = self.fields.entry((field, i)).or_default();
        if !focused && entry.shown != model {
            entry.text.clone_from(&model);
            entry.shown = model;
        }
        let mut changed = None;
        cell(ui, width, |ui| {
            let edit = TextEdit::singleline(&mut entry.text)
                .id(id)
                .desired_width(width - 16.0)
                .font(FontId::monospace(BODY_SIZE));
            if ui.add(edit).changed() {
                entry.shown.clone_from(&entry.text);
                changed = Some(entry.text.clone());
            }
        });
        changed
    }

    /// The Sets row (`alarms.py`, `alarmsetGrid`): the set number, the label, and the two
    /// transfers. The number lists each set as `"<n> <label>"`, as Python's combo box does, and
    /// nothing is chosen until one is picked.
    fn sets_tab(&mut self, ui: &mut Ui, p: &Palette) {
        let texts: Vec<String> = (0..self.sets.len()).map(|i| self.set_text(i)).collect();
        let shown = self.set_selected.map(|i| texts[i].clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Alarm Sets").color(p.secondary));
            ComboBox::from_id_salt("alarm_set_number")
                .width(200.0)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (i, text) in texts.into_iter().enumerate() {
                        ui.selectable_value(&mut self.set_selected, Some(i), text);
                    }
                });
            ui.label(RichText::new("Label").color(p.secondary));
            let mut label = self.table.label().to_owned();
            if ui.add(TextEdit::singleline(&mut label).desired_width(200.0)).changed() {
                self.table.set_label(label);
            }
            let chosen = self.set_selected.is_some();
            if ui.add_enabled(chosen, Button::new("<< Store Alarm Set")).clicked() {
                self.store_slot();
            }
            if ui.add_enabled(chosen, Button::new("Activate Alarm Set >>")).clicked() {
                self.activate_slot();
            }
        });
    }

    /// The text of set `i` in the number list.
    fn set_text(&self, i: usize) -> String {
        format!("{i} {}", self.sets.as_slice()[i].label)
    }

    /// Store Alarm Set (`setAlarmSet`): copies the table, with its label, into the chosen set and
    /// clears the alarms file name. The choice is then cleared, as Python resets the combo box.
    /// Nothing happens without a choice.
    fn store_slot(&mut self) {
        if let Some(n) = self.set_selected.take() {
            if self.sets.store(n as i64, &self.table.to_set()) {
                self.alarms_file.clear();
            }
        }
    }

    /// Activate Alarm Set (`setAlarmTable`): the table becomes the chosen set, and its label
    /// becomes the set's label. The choice is then cleared. Nothing happens without a choice.
    fn activate_slot(&mut self) {
        if let Some(n) = self.set_selected.take() {
            if let Some(set) = self.sets.activate(n as i64) {
                self.table = AlarmTable::new(&set, &self.sources);
                self.after_structure_change(None);
            }
        }
    }
}

/// A fixed-width cell, vertically centred.
fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    let height = ui.spacing().interact_size.y;
    // The minimum width keeps every cell of a column as wide as its header, so columns line up
    // whatever the content.
    ui.allocate_ui_with_layout(vec2(width, height), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(width);
        add(ui);
    });
}

/// A 1px hairline across the available width.
fn rule(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.hairline);
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_alarms::{Alarm, Condition, Source, StoredAlarmSet, TimeRef, ALARMSET_COUNT};

    fn sample() -> AlarmDialogState {
        let set = AlarmSet {
            label: "Fan".into(),
            alarms: vec![
                Alarm { description: "Start".into(), ..Alarm::default() },
                Alarm {
                    guard: 0,
                    time: TimeRef::Dry,
                    offset: 90,
                    condition: Condition::Below,
                    source: Source::Et,
                    temperature: 180.5,
                    action: 2,
                    beep: true,
                    description: "Dry end".into(),
                    ..Alarm::default()
                },
                Alarm { enabled: false, negguard: 1, source: Source::Extra { device: 0, odd: true }, ..Alarm::default() },
            ],
        };
        AlarmDialogState { set, ..AlarmDialogState::default() }
    }

    fn one_device() -> SourceNames {
        SourceNames { extra_devices: vec![("Air".into(), "Drum".into())], ..SourceNames::default() }
    }

    fn draw(ctx: &egui::Context, view: &mut AlarmTableView, dark: bool) -> Option<AlarmTableOutcome> {
        let mut out = None;
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| out = view.ui(ui, dark));
        full.textures_delta.clear();
        out
    }

    #[test]
    fn panel_draws_both_tabs_in_light_and_dark_mode() {
        let ctx = egui::Context::default();
        artisan_ui::theme::apply(&ctx, false);
        let mut view = AlarmTableView::new(sample(), one_device());
        view.select(Some(1));
        for dark in [false, true] {
            for tab in [Tab::Table, Tab::Sets] {
                view.tab = tab;
                for _ in 0..2 {
                    assert_eq!(draw(&ctx, &mut view, dark), None);
                }
            }
        }
    }

    #[test]
    fn state_round_trips_and_pads_the_alarm_sets() {
        let mut state = sample();
        state.sets = AlarmSets::from_sets(vec![StoredAlarmSet { label: "Drum".into(), ..Default::default() }]);
        state.popup_timeout = 500;
        let view = AlarmTableView::new(state.clone(), one_device());
        let back = view.state();
        assert_eq!(back.sets.len(), ALARMSET_COUNT);
        assert_eq!(back.sets.as_slice()[0].label, "Drum");
        assert_eq!(back.popup_timeout, 120, "clamped to the dialog's range");
        assert_eq!(back.set, state.set);
    }

    #[test]
    fn row_operations_keep_the_selection_on_the_new_row() {
        let mut view = AlarmTableView::new(sample(), one_device());
        view.add();
        assert_eq!(view.table().len(), 4);
        assert_eq!(view.selected(), Some(3));
        view.select(Some(0));
        view.insert();
        assert_eq!(view.table().len(), 5);
        assert_eq!(view.selected(), Some(0));
        view.duplicate();
        assert_eq!(view.table().len(), 6);
        assert_eq!(view.selected(), Some(5));
        view.select(Some(2));
        view.delete();
        assert_eq!(view.table().len(), 5);
        assert_eq!(view.selected(), Some(2));
        view.select(None);
        view.delete();
        assert_eq!(view.table().len(), 4, "no selection deletes the last row");
        assert_eq!(view.selected(), None);
    }

    #[test]
    fn insert_and_duplicate_need_a_selection() {
        let mut view = AlarmTableView::new(sample(), one_device());
        view.insert();
        view.duplicate();
        assert_eq!(view.table().len(), 3);
    }

    #[test]
    fn all_on_and_all_off_change_status_without_losing_other_edits() {
        let mut view = AlarmTableView::new(sample(), one_device());
        view.table.row_mut(0).unwrap().description = "edited".into();
        view.all_on();
        assert!(view.table().rows().iter().all(|r| r.enabled));
        assert_eq!(view.table().rows()[0].description, "edited");
        view.all_off();
        assert!(view.table().rows().iter().all(|r| !r.enabled));
    }

    #[test]
    fn clear_empties_the_table_and_the_file_name() {
        let mut state = sample();
        state.alarms_file = "/tmp/x.alrm".into();
        let mut view = AlarmTableView::new(state, one_device());
        view.clear();
        assert!(view.table().is_empty());
        assert!(view.state().alarms_file.is_empty());
        assert_eq!(view.state().set.label, "");
    }

    #[test]
    fn store_and_activate_move_the_table_through_the_sets() {
        let mut view = AlarmTableView::new(sample(), one_device());
        view.tab = Tab::Sets;
        view.set_selected = Some(4);
        view.store_slot();
        assert_eq!(view.set_selected, None, "the choice is cleared, as Python resets the combo box");
        view.clear();
        view.set_selected = Some(4);
        view.activate_slot();
        let state = view.state();
        assert_eq!(state.set.alarms.len(), 3);
        assert_eq!(state.set.label, "Fan");
        assert_eq!(StoredAlarmSet::from_alarm_set(&state.set), state.sets.as_slice()[4]);
        assert_eq!(view.selected(), None);
        assert_eq!(view.set_selected, None);
    }

    #[test]
    fn store_clears_the_alarms_file_name_and_keeps_the_others() {
        let mut state = sample();
        state.alarms_file = "/tmp/x.alrm".into();
        let mut view = AlarmTableView::new(state, one_device());
        view.set_selected = Some(1);
        view.store_slot();
        assert!(view.state().alarms_file.is_empty(), "setAlarmSet clears alarmsfile");
        assert_eq!(view.state().sets.as_slice()[1].label, "Fan");
        assert_eq!(view.state().sets.as_slice()[0], StoredAlarmSet::default());
    }

    #[test]
    fn activate_keeps_the_alarms_file_name() {
        let mut state = sample();
        state.alarms_file = "/tmp/x.alrm".into();
        state.sets = AlarmSets::from_sets(vec![StoredAlarmSet { label: "Drum".into(), ..Default::default() }]);
        let mut view = AlarmTableView::new(state, one_device());
        view.set_selected = Some(0);
        view.activate_slot();
        assert_eq!(view.state().alarms_file, "/tmp/x.alrm", "selectAlarmSet does not clear alarmsfile");
        assert_eq!(view.state().set.label, "Drum", "the label becomes the set's label");
        assert!(view.table().is_empty(), "an empty set gives an empty table");
    }

    #[test]
    fn transfers_do_nothing_without_a_choice() {
        let mut view = AlarmTableView::new(sample(), one_device());
        let before = view.state();
        view.store_slot();
        view.activate_slot();
        assert_eq!(view.state(), before);
    }

    #[test]
    fn set_numbers_list_each_set_as_python_does() {
        let mut state = sample();
        state.sets = AlarmSets::from_sets(vec![StoredAlarmSet { label: "Fan".into(), ..Default::default() }]);
        let view = AlarmTableView::new(state, one_device());
        assert_eq!(view.set_text(0), "0 Fan");
        assert_eq!(view.set_text(3), "3 ", "an empty label keeps the separating space");
        assert_eq!(view.set_text(9), "9 ");
    }

    #[test]
    fn save_then_load_restores_the_table_and_names_the_file() {
        let dir = std::env::temp_dir().join(format!("artisan-ui-alarms-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fan.alrm");
        let path_text = path.to_string_lossy().into_owned();

        let mut view = AlarmTableView::new(sample(), one_device());
        view.save_file(&path_text).unwrap();
        let saved_text = std::fs::read_to_string(&path).unwrap();
        assert!(saved_text.starts_with("{\"alarmflags\":[1,1,0]"));
        assert!(saved_text.ends_with("}\n"));

        let mut other = AlarmTableView::new(AlarmDialogState::default(), one_device());
        other.load_file(&path_text).unwrap();
        assert_eq!(other.state().alarms_file, path_text);
        assert_eq!(other.table().len(), 3);
        assert_eq!(other.table().rows()[1].offset, 90);
        assert_eq!(other.table().rows()[2].source, Source::Extra { device: 0, odd: true });
        assert_eq!(other.table().label(), "", "loading keeps the label, which is empty here");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_reports_errors_without_changing_the_table() {
        let mut view = AlarmTableView::new(sample(), one_device());
        let err = view.load_file("/nonexistent/dir/missing.alrm").unwrap_err();
        assert!(err.starts_with("Error loading alarm file"), "{err}");
        assert_eq!(view.table().len(), 3);
        let err = view.load_file("profile.alog").unwrap_err();
        assert!(err.contains(".alrm"), "{err}");
    }

    #[test]
    fn copy_text_is_the_table_as_the_panel_shows_it() {
        let view = AlarmTableView::new(sample(), one_device());
        let text = view.copy_text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(
            lines[0],
            "Nr\tStatus\tIf Alarm\tBut Not\tFrom\tTime\tSource\tCondition\tValue\tAction\tBeep\tDescription"
        );
        assert_eq!(lines[2], "2\tTrue\t1\t0\tDRY END\t01:30\tET\t<\t180.5\tEvent Button\tTrue\tDry end");
        assert!(lines[3].starts_with("3\tFalse\t0\t2\tSTART\t00:00\tDrum\t>\t500.0\tPop Up\tFalse\t"));
    }

    #[test]
    fn source_changes_recoerce_rows_as_the_dialog_rebuilds_the_table() {
        let mut view = AlarmTableView::new(sample(), one_device());
        assert_eq!(view.table().rows()[2].source, Source::Extra { device: 0, odd: true });
        view.set_sources(SourceNames::default());
        assert_eq!(view.table().rows()[2].source, Source::Et, "device 0 is gone: shown as ET");
    }

    #[test]
    fn panel_mutations_do_not_reach_the_application_before_apply() {
        let mut view = AlarmTableView::new(sample(), one_device());
        view.delete();
        view.add();
        assert!(view.state().set.alarms.len() == 3, "state is the edited copy");
        assert_eq!(draw(&egui::Context::default(), &mut view, false), None);
    }
}

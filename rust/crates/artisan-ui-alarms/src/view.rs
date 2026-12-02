//! The Alarms dialog as an egui panel: the alarm table, its toolbar, the alarm-set tab and the
//! Apply action. The layout follows `rust/DESIGN.md`: text buttons with hairlines, the active
//! state as an inverted fill, hairlines between rows, no rounded corners.
//!
//! The panel edits a copy of the alarm set. Apply returns the whole state (see
//! [`AlarmDialogState`]); nothing reaches the application before that, as in the dialog.

use crate::file;
use crate::table::{
    action_index, action_labels, condition_index, guard_text, offset_text,
    temperature_text, time_index, AlarmTable, SourceNames, ALARMSET_COUNT, CONDITION_LABELS,
    TIME_LABELS,
};
use artisan_alarms::AlarmSet;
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
#[derive(Debug, Clone, PartialEq)]
pub struct AlarmDialogState {
    /// The alarm table. Its label is the alarm set label (`alarmsetlabel`).
    pub set: AlarmSet,
    /// The alarm sets, [`ALARMSET_COUNT`] of them. Missing entries are empty sets.
    pub slots: Vec<AlarmSet>,
    /// The `.alrm` file the table was loaded from (`alarmsfile`), empty when none.
    pub alarms_file: String,
    /// Load alarms from the profile (`loadalarmsfromprofile`).
    pub load_from_profile: bool,
    /// Load alarms from the background profiles (`loadalarmsfrombackground`).
    pub load_from_background: bool,
    /// Pop-up timeout in seconds, 0 to 120 (`alarm_popup_timout`).
    pub popup_timeout: u32,
}

impl Default for AlarmDialogState {
    fn default() -> Self {
        Self {
            set: AlarmSet::default(),
            slots: vec![AlarmSet::default(); ALARMSET_COUNT],
            alarms_file: String::new(),
            load_from_profile: false,
            load_from_background: false,
            popup_timeout: 0,
        }
    }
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
    slots: Vec<AlarmSet>,
    slot_selected: Option<usize>,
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
        let mut slots = state.slots;
        slots.resize(ALARMSET_COUNT, AlarmSet::default());
        Self {
            table: AlarmTable::new(&state.set, &sources),
            sources,
            selected: None,
            tab: Tab::Table,
            slots,
            slot_selected: None,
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
            slots: self.slots.clone(),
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
            self.table.set_temperature_text(i, &text);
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

    fn sets_tab(&mut self, ui: &mut Ui, p: &Palette) {
        ui.label(RichText::new(format!("Current alarm set: {}", self.table.label())).color(p.secondary));
        ui.add_space(8.0);
        for i in 0..self.slots.len() {
            let text = format!("{i} {}", self.slots[i].label);
            if ui.selectable_label(self.slot_selected == Some(i), text).clicked() {
                self.slot_selected = Some(i);
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let chosen = self.slot_selected.is_some();
            if ui.add_enabled(chosen, Button::new("<< Store Alarm Set")).clicked() {
                if let Some(i) = self.slot_selected {
                    self.slots[i] = self.table.to_set();
                    self.alarms_file.clear();
                }
            }
            if ui.add_enabled(chosen, Button::new("Activate Alarm Set >>")).clicked() {
                if let Some(i) = self.slot_selected {
                    self.table = AlarmTable::new(&self.slots[i], &self.sources);
                    self.after_structure_change(None);
                }
            }
        });
    }
}

/// A fixed-width cell, vertically centred.
fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(vec2(width, height), Layout::left_to_right(Align::Center), add);
}

/// A 1px hairline across the available width.
fn rule(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.hairline);
}

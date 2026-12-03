//! The Events editor as an egui panel: the Buttons and Sliders tabs, their toolbars, the palette
//! file and the Apply action. The layout follows `rust/DESIGN.md`: text buttons, the active tab
//! as an inverted fill, hairlines between rows, no rounded corners. The colours of the buttons
//! are data and show as swatches.
//!
//! The panel edits a copy of the palette. Apply returns the whole state (see
//! [`EventsEditorState`]); nothing reaches the application before that, as in the dialog.

use std::collections::HashMap;
use std::path::Path;

use artisan_events::apal::MAX_PALETTES;
use artisan_events::button::EventButton;
use artisan_events::event::EVENT_SLIDERS;
use artisan_events::slider::EventSlider;
use artisan_events::Palette as EventPalette;
use artisan_ui::theme::{palette, Palette, BODY_SIZE};
use egui::color_picker::{color_edit_button_srgba, Alpha};
use egui::{
    vec2, Align, Button, Color32, ComboBox, CornerRadius, DragValue, FontId, Layout, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui,
};

use crate::file::{load_palette, save_palette};
use crate::labels::{
    label_from_text, label_text, set_type_from_combo, step_combo_index, step_from_combo_index,
    slider_action_sorted, type_combo_index, type_labels, BUTTON_ACTION_LABELS, SLIDER_ACTION_LABELS,
    STEP_LABELS,
};
use crate::labels::button_action_sorted;
use crate::model::{
    add_button, button_action_choice, button_value_text, coerce_sliders,
    delete_button, hex_color, insert_button, parse_color, set_button_action_choice,
    set_button_value_text, set_visibility_combo, visibility_combo_index, EventsEditorState,
    BUTTONS_PER_ROW_MAX, BUTTONS_PER_ROW_MIN, FACTOR_DECIMALS, FACTOR_LIMIT, OFFSET_DECIMALS,
    OFFSET_LIMIT, SLIDER_LIMIT,
};

/// Button table column widths in points, on the 8-point grid. Order: Nr, Label, Description,
/// Type, Value, Action, Documentation, Visibility, Color, Text Color.
const BUTTON_WIDTHS: [f32; 10] = [40.0, 96.0, 160.0, 96.0, 72.0, 160.0, 200.0, 72.0, 112.0, 112.0];

/// Button table headers, as `createEventbuttonTable` sets them.
const BUTTON_HEADERS: [&str; 10] = [
    "Nr", "Label", "Description", "Type", "Value", "Action", "Documentation", "Visibility", "Color",
    "Text Color",
];

/// Slider table column widths. Order: Visibility, Action, Command, Min, Max, Factor, Offset,
/// Bernoulli, Step, Temp, Unit.
const SLIDER_WIDTHS: [f32; 11] = [112.0, 160.0, 200.0, 64.0, 64.0, 80.0, 80.0, 72.0, 64.0, 56.0, 96.0];

/// Slider table headers, in the order of the Python grid (`tab5Layout`).
const SLIDER_HEADERS: [&str; 11] = [
    "Visibility", "Action", "Command", "Min", "Max", "Factor", "Offset", "Bernoulli", "Step", "Temp",
    "Unit",
];

/// What the panel asks the application to do, returned by [`EventsEditorView::ui`].
#[derive(Debug, Clone, PartialEq)]
pub enum EventsEditorOutcome {
    /// Apply was pressed. The state is the palette as Python's save would store it (sliders
    /// coerced, see [`crate::model::coerce_slider`]).
    Apply(EventsEditorState),
    /// A palette was loaded from this `.apal` path into the editor.
    Loaded(String),
    /// The palette was saved to this `.apal` path.
    Saved(String),
    /// Loading or saving failed. The message is also shown in the panel.
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Buttons,
    Sliders,
}

/// The Events editor panel. Holds display state and the edited copy of the palette.
pub struct EventsEditorView {
    buttons: Vec<EventButton>,
    sliders: Vec<EventSlider>,
    label: String,
    buttons_per_row: i64,
    etype_names: [String; 4],
    tab: Tab,
    selected: Option<usize>,
    palette_index: usize,
    path: String,
    status: String,
    /// Value cell text per button row, kept while the cell has the focus.
    values: HashMap<usize, String>,
}

impl EventsEditorView {
    /// Opens the panel on `state`. `etype_names` are the four custom event type names, which
    /// the Type combo and the slider visibility boxes show (`etype0` to `etype3`).
    pub fn new(state: EventsEditorState, etype_names: [String; 4]) -> Self {
        let EventsEditorState { palette, buttons_per_row } = state;
        let mut sliders = palette.sliders;
        sliders.resize(EVENT_SLIDERS, EventSlider::default());
        Self {
            buttons: palette.buttons,
            sliders,
            label: palette.label,
            buttons_per_row: buttons_per_row.clamp(BUTTONS_PER_ROW_MIN, BUTTONS_PER_ROW_MAX),
            etype_names,
            tab: Tab::Buttons,
            selected: None,
            palette_index: 0,
            path: String::new(),
            status: String::new(),
            values: HashMap::new(),
        }
    }

    /// Starts the panel's file field on `path`, for example the palette file in use.
    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();
        self
    }

    /// The text in the panel's file field.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The state Apply returns: the palette as it would be saved, with the sliders coerced.
    pub fn state(&self) -> EventsEditorState {
        let mut sliders = self.sliders.clone();
        coerce_sliders(&mut sliders);
        EventsEditorState {
            palette: EventPalette {
                buttons: self.buttons.clone(),
                sliders,
                label: self.label.clone(),
            },
            buttons_per_row: self.buttons_per_row,
        }
    }

    /// Changes the custom event type names (`etype0` to `etype3`), for example after the Events
    /// dialog's Config tab renamed them.
    pub fn set_event_type_names(&mut self, names: [String; 4]) {
        self.etype_names = names;
    }

    /// The button rows being edited.
    pub fn buttons(&self) -> &[EventButton] {
        &self.buttons
    }

    /// The four sliders being edited.
    pub fn sliders(&self) -> &[EventSlider] {
        &self.sliders
    }

    /// The selected button row, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Selects a button row. An index past the end clears the selection.
    pub fn select(&mut self, row: Option<usize>) {
        self.selected = row.filter(|i| *i < self.buttons.len());
    }

    /// Sets buttons per row, limited to its range.
    pub fn set_buttons_per_row(&mut self, n: i64) {
        self.buttons_per_row = n.clamp(BUTTONS_PER_ROW_MIN, BUTTONS_PER_ROW_MAX);
    }

    /// The most buttons the table takes: buttons per row times the ten palettes.
    pub fn capacity(&self) -> usize {
        self.buttons_per_row as usize * MAX_PALETTES
    }

    /// Add: a row appended to the table, a copy of the selected row when one is selected. The
    /// new row is selected. Nothing happens when the table is full.
    pub fn add(&mut self) {
        let (selected, capacity) = (self.selected, self.capacity());
        let at = add_button(&mut self.buttons, selected, capacity);
        self.after_structure_change(at);
    }

    /// Insert: a copy of the selected row placed before it, or a new row at the end when none is
    /// selected. The new row is selected.
    pub fn insert(&mut self) {
        let (selected, capacity) = (self.selected, self.capacity());
        let at = insert_button(&mut self.buttons, selected, capacity);
        self.after_structure_change(at);
    }

    /// Delete: the selected row, or the last row when none is selected.
    pub fn delete(&mut self) {
        let selected = self.selected;
        let next = delete_button(&mut self.buttons, selected);
        self.after_structure_change(next);
    }

    /// Loads palette `palette_index` of an `.apal` file into the editor. The buttons, sliders,
    /// label and buttons per row are replaced. On error nothing changes.
    pub fn load_file(&mut self, path: &str) -> Result<(), String> {
        let state = load_palette(Path::new(path), self.palette_index)?;
        self.label = state.palette.label;
        self.buttons = state.palette.buttons;
        self.sliders = state.palette.sliders;
        self.buttons_per_row = state.buttons_per_row;
        self.after_structure_change(None);
        Ok(())
    }

    /// Saves the state as palette `palette_index` of an `.apal` file.
    pub fn save_file(&mut self, path: &str) -> Result<(), String> {
        save_palette(Path::new(path), self.palette_index, &self.state())
    }

    fn after_structure_change(&mut self, selected: Option<usize>) {
        self.selected = selected.filter(|i| *i < self.buttons.len());
        self.values.clear();
    }

    /// Shows the panel. Returns what the application should do, if anything happened that it
    /// must act on (Apply, a load or a save).
    pub fn ui(&mut self, ui: &mut Ui, dark: bool) -> Option<EventsEditorOutcome> {
        let p = palette(dark);
        let mut outcome = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(Button::new("Buttons").selected(self.tab == Tab::Buttons)).clicked() {
                self.tab = Tab::Buttons;
            }
            if ui.add(Button::new("Sliders").selected(self.tab == Tab::Sliders)).clicked() {
                self.tab = Tab::Sliders;
            }
        });
        ui.add_space(8.0);
        rule(ui, &p);
        ui.add_space(8.0);
        match self.tab {
            Tab::Buttons => self.buttons_tab(ui, &p, &mut outcome),
            Tab::Sliders => self.sliders_tab(ui, &p),
        }
        ui.add_space(8.0);
        rule(ui, &p);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.status).color(p.secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::new("Apply")).clicked() {
                    outcome = Some(EventsEditorOutcome::Apply(self.state()));
                }
            });
        });
        outcome
    }

    fn buttons_tab(&mut self, ui: &mut Ui, p: &Palette, outcome: &mut Option<EventsEditorOutcome>) {
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::new("Add")).clicked() {
                self.add();
            }
            if ui.add(Button::new("Insert")).clicked() {
                self.insert();
            }
            if ui.add(Button::new("Delete")).clicked() {
                self.delete();
            }
            ui.label(RichText::new("Buttons per row").color(p.secondary));
            let mut per_row = self.buttons_per_row;
            if ui
                .add(DragValue::new(&mut per_row).range(BUTTONS_PER_ROW_MIN..=BUTTONS_PER_ROW_MAX))
                .changed()
            {
                self.set_buttons_per_row(per_row);
            }
            ui.label(
                RichText::new(format!("{} of {}", self.buttons.len(), self.capacity())).color(p.secondary),
            );
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Palette").color(p.secondary));
            let mut index = self.palette_index;
            if ui.add(DragValue::new(&mut index).range(0..=MAX_PALETTES - 1)).changed() {
                self.palette_index = index;
            }
            ui.add(
                TextEdit::singleline(&mut self.path)
                    .desired_width(240.0)
                    .hint_text("palettes.apal")
                    .font(FontId::monospace(BODY_SIZE)),
            );
            let path = self.path.trim().to_owned();
            if ui.add(Button::new("Load")).clicked() && !path.is_empty() {
                *outcome = Some(match self.load_file(&path) {
                    Ok(()) => {
                        self.status = format!("Loaded palette {} from {path}", self.palette_index);
                        EventsEditorOutcome::Loaded(path.clone())
                    }
                    Err(e) => {
                        self.status = e.clone();
                        EventsEditorOutcome::Failed(e)
                    }
                });
            }
            if ui.add(Button::new("Save")).clicked() && !path.is_empty() {
                *outcome = Some(match self.save_file(&path) {
                    Ok(()) => {
                        self.status = format!("Saved palette {} to {path}", self.palette_index);
                        EventsEditorOutcome::Saved(path.clone())
                    }
                    Err(e) => {
                        self.status = e.clone();
                        EventsEditorOutcome::Failed(e)
                    }
                });
            }
        });
        ui.add_space(8.0);
        self.button_grid(ui, p);
    }

    fn button_grid(&mut self, ui: &mut Ui, p: &Palette) {
        let height = (ui.available_height() - 160.0).clamp(160.0, 480.0);
        ScrollArea::both()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (w, head) in BUTTON_WIDTHS.iter().zip(BUTTON_HEADERS) {
                        cell(ui, *w, |ui| {
                            ui.label(RichText::new(head).color(p.secondary));
                        });
                    }
                });
                rule(ui, p);
                for i in 0..self.buttons.len() {
                    let response = ui.horizontal(|ui| self.button_row(ui, i)).response;
                    let r = response.rect;
                    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, p.hairline));
                }
            });
    }

    /// One button row. The row is edited on a copy and written back when a cell changed it.
    fn button_row(&mut self, ui: &mut Ui, i: usize) {
        let original = self.buttons[i].clone();
        let mut b = original.clone();
        let w = BUTTON_WIDTHS;

        // Nr: selects the row.
        cell(ui, w[0], |ui| {
            if ui.selectable_label(self.selected == Some(i), (i + 1).to_string()).clicked() {
                self.selected = Some(i);
            }
        });
        // Label, with `\n` shown as the two characters.
        cell(ui, w[1], |ui| {
            let id = ui.scope_id().with(("artisan-events-label", i));
            let mut text = label_text(&b.label);
            let edit = TextEdit::singleline(&mut text).id(id).desired_width(w[1] - 16.0);
            if ui.add(edit).changed() {
                b.label = label_from_text(&text);
            }
        });
        // Description.
        cell(ui, w[2], |ui| {
            let mut text = b.description.clone();
            if ui.add(TextEdit::singleline(&mut text).desired_width(w[2] - 16.0)).changed() {
                b.description = text;
            }
        });
        // Type.
        let labels = type_labels(&self.etype_names);
        let type_now = type_combo_index(b.event_type);
        let mut type_choice = type_now;
        cell(ui, w[3], |ui| {
            ComboBox::from_id_salt(("artisan-events-type", i))
                .width(w[3] - 16.0)
                .selected_text(type_now.and_then(|k| labels.get(k)).cloned().unwrap_or_default())
                .show_ui(ui, |ui| {
                    for (k, label) in labels.iter().enumerate() {
                        ui.selectable_value(&mut type_choice, Some(k), label.as_str());
                    }
                });
        });
        if type_choice != type_now {
            if let Some(k) = type_choice {
                set_type_from_combo(&mut b, k);
            }
        }
        // Value: free text while the cell has the focus, the external value otherwise.
        if let Some(error) = cell_value(self, ui, i, &mut b, w[4]) {
            self.status = error;
        }
        // Action.
        let sorted = button_action_sorted();
        let action_now = button_action_choice(&b);
        let mut action_choice = action_now;
        cell(ui, w[5], |ui| {
            ComboBox::from_id_salt(("artisan-events-action", i))
                .width(w[5] - 16.0)
                .selected_text(action_now.map_or("", |k| BUTTON_ACTION_LABELS[sorted[k]]))
                .show_ui(ui, |ui| {
                    for (k, p) in sorted.iter().enumerate() {
                        ui.selectable_value(&mut action_choice, Some(k), BUTTON_ACTION_LABELS[*p]);
                    }
                });
        });
        if action_choice != action_now {
            if let Some(k) = action_choice {
                set_button_action_choice(&mut b, k);
            }
        }
        // Documentation: the command template.
        cell(ui, w[6], |ui| {
            let mut text = b.action_string.clone();
            if ui.add(TextEdit::singleline(&mut text).desired_width(w[6] - 16.0)).changed() {
                b.action_string = text;
            }
        });
        // Visibility.
        let vis_now = visibility_combo_index(&b);
        let mut vis = vis_now;
        cell(ui, w[7], |ui| {
            ComboBox::from_id_salt(("artisan-events-visibility", i))
                .width(w[7] - 16.0)
                .selected_text(if vis_now == 1 { "ON" } else { "OFF" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut vis, 0, "OFF");
                    ui.selectable_value(&mut vis, 1, "ON");
                });
        });
        if vis != vis_now {
            set_visibility_combo(&mut b, vis);
        }
        // Colours: the swatch is the picker button, the hex code is shown beside it.
        cell(ui, w[8], |ui| colour_cell(ui, &mut b.color));
        cell(ui, w[9], |ui| colour_cell(ui, &mut b.text_color));

        if b != original {
            self.buttons[i] = b;
        }
    }

    fn sliders_tab(&mut self, ui: &mut Ui, p: &Palette) {
        let height = (ui.available_height() - 160.0).clamp(160.0, 320.0);
        ScrollArea::both()
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (w, head) in SLIDER_WIDTHS.iter().zip(SLIDER_HEADERS) {
                        cell(ui, *w, |ui| {
                            ui.label(RichText::new(head).color(p.secondary));
                        });
                    }
                });
                rule(ui, p);
                for i in 0..self.sliders.len() {
                    let response = ui.horizontal(|ui| self.slider_row(ui, i)).response;
                    let r = response.rect;
                    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, p.hairline));
                }
            });
        ui.add_space(8.0);
        ui.label(
            RichText::new("Min and Max are stored in order. Factor and offset are rounded to their decimals.")
                .color(p.secondary),
        );
    }

    /// One slider row. As in the dialog, the cells other than Visibility are disabled while the
    /// slider is not visible.
    fn slider_row(&mut self, ui: &mut Ui, i: usize) {
        let original = self.sliders[i].clone();
        let mut s = original.clone();
        let w = SLIDER_WIDTHS;
        let visible = s.visibility != 0;
        let name = self.etype_names[i].clone();

        cell(ui, w[0], |ui| {
            let mut on = s.visibility != 0;
            if ui.checkbox(&mut on, name.as_str()).changed() {
                s.visibility = i64::from(on);
            }
        });
        let sorted = slider_action_sorted();
        let action_now = usize::try_from(s.action)
            .ok()
            .and_then(|a| sorted.iter().position(|p| *p == a));
        let mut action_choice = action_now;
        cell(ui, w[1], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                ComboBox::from_id_salt(("artisan-events-slider-action", i))
                    .width(w[1] - 16.0)
                    .selected_text(action_now.map_or("", |k| SLIDER_ACTION_LABELS[sorted[k]]))
                    .show_ui(ui, |ui| {
                        for (k, p) in sorted.iter().enumerate() {
                            ui.selectable_value(&mut action_choice, Some(k), SLIDER_ACTION_LABELS[*p]);
                        }
                    });
            });
        });
        if action_choice != action_now {
            if let Some(k) = action_choice {
                s.action = sorted[k] as i64;
            }
        }
        cell(ui, w[2], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                let mut text = s.command.clone();
                if ui.add(TextEdit::singleline(&mut text).desired_width(w[2] - 16.0)).changed() {
                    s.command = text;
                }
            });
        });
        cell(ui, w[3], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                ui.add(DragValue::new(&mut s.range.min).range(0..=SLIDER_LIMIT));
            });
        });
        cell(ui, w[4], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                ui.add(DragValue::new(&mut s.range.max).range(0..=SLIDER_LIMIT));
            });
        });
        cell(ui, w[5], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                ui.add(
                    DragValue::new(&mut s.factor)
                        .range(-FACTOR_LIMIT..=FACTOR_LIMIT)
                        .max_decimals(FACTOR_DECIMALS as usize),
                );
            });
        });
        cell(ui, w[6], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                ui.add(
                    DragValue::new(&mut s.offset)
                        .range(-OFFSET_LIMIT..=OFFSET_LIMIT)
                        .max_decimals(OFFSET_DECIMALS as usize),
                );
            });
        });
        cell(ui, w[7], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                ui.checkbox(&mut s.bernoulli, "");
            });
        });
        let step_now = step_combo_index(s.range.coarse);
        let mut step_choice = step_now;
        cell(ui, w[8], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                ComboBox::from_id_salt(("artisan-events-slider-step", i))
                    .width(w[8] - 16.0)
                    .selected_text(STEP_LABELS[step_now])
                    .show_ui(ui, |ui| {
                        for (k, label) in STEP_LABELS.iter().enumerate() {
                            ui.selectable_value(&mut step_choice, k, *label);
                        }
                    });
            });
        });
        if step_choice != step_now {
            s.range.coarse = step_from_combo_index(step_choice);
        }
        cell(ui, w[9], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                ui.checkbox(&mut s.temp, "");
            });
        });
        cell(ui, w[10], |ui| {
            ui.add_enabled_ui(visible, |ui| {
                let mut text = s.units.clone();
                if ui.add(TextEdit::singleline(&mut text).desired_width(w[10] - 16.0)).changed() {
                    s.units = text;
                }
            });
        });

        if s != original {
            self.sliders[i] = s;
        }
    }
}

/// The Value cell: text while it has the focus, so that a blank or partly typed value is not
/// overwritten, and the external value otherwise. A refused text leaves the value as it was and
/// returns the message to show.
fn cell_value(
    view: &mut EventsEditorView,
    ui: &mut Ui,
    i: usize,
    b: &mut EventButton,
    width: f32,
) -> Option<String> {
    let id = ui.scope_id().with(("artisan-events-value", i));
    let focused = ui.memory(|m| m.has_focus(id));
    let model = button_value_text(b);
    let text = view.values.entry(i).or_insert_with(|| model.clone());
    if !focused {
        text.clone_from(&model);
    }
    let mut error = None;
    cell(ui, width, |ui| {
        let edit = TextEdit::singleline(text)
            .id(id)
            .desired_width(width - 16.0)
            .font(FontId::monospace(BODY_SIZE));
        if ui.add(edit).changed() && !set_button_value_text(b, text) {
            error = Some(format!("Value must be a whole number from -999 to 999, got \"{text}\""));
        }
    });
    error
}

/// A colour cell: the colour as a swatch, which opens the picker, and its hex code. Picking a
/// colour stores `#rrggbb`. Colours that cannot be read show grey and keep their text.
fn colour_cell(ui: &mut Ui, text: &mut String) {
    let rgb = parse_color(text).unwrap_or((128, 128, 128));
    let mut colour = Color32::from_rgb(rgb.0, rgb.1, rgb.2);
    if color_edit_button_srgba(ui, &mut colour, Alpha::Opaque).changed() {
        *text = hex_color((colour.r(), colour.g(), colour.b()));
    }
    ui.add_space(4.0);
    let shown = if parse_color(text).is_some() { text.clone() } else { format!("{text} (?)") };
    ui.label(RichText::new(shown).small().color(palette(ui.visuals().dark_mode).secondary));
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

    fn sample() -> EventsEditorState {
        let mut palette = EventPalette {
            buttons: vec![
                EventButton {
                    label: "Fan\nup".into(),
                    description: "Fan up".into(),
                    event_type: 5,
                    value: 1.1,
                    action: 1,
                    visibility: 1,
                    action_string: "fan{}".into(),
                    color: "#ff8800".into(),
                    text_color: "white".into(),
                },
                EventButton {
                    label: "Dry".into(),
                    event_type: 9,
                    value: 0.0,
                    action: 8,
                    visibility: 0,
                    action_string: "dry".into(),
                    color: "not a colour".into(),
                    text_color: "#000".into(),
                    ..EventButton::default()
                },
            ],
            label: "Roast".into(),
            ..EventPalette::default()
        };
        palette.sliders[0] = EventSlider {
            visibility: 1,
            action: 2,
            command: "w {}".into(),
            factor: 0.0,
            units: "C".into(),
            ..EventSlider::default()
        };
        palette.sliders[1].action = 40;
        EventsEditorState { palette, buttons_per_row: 14 }
    }

    fn names() -> [String; 4] {
        ["Air".into(), "Drum".into(), "Damper".into(), "Burner".into()]
    }

    fn draw(ctx: &egui::Context, view: &mut EventsEditorView, dark: bool) -> Option<EventsEditorOutcome> {
        let mut out = None;
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| out = view.ui(ui, dark));
        full.textures_delta.clear();
        out
    }

    #[test]
    fn panel_draws_both_tabs_in_light_and_dark_mode() {
        let ctx = egui::Context::default();
        artisan_ui::theme::apply(&ctx, false);
        let mut view = EventsEditorView::new(sample(), names());
        view.select(Some(1));
        for dark in [false, true] {
            for tab in [Tab::Buttons, Tab::Sliders] {
                view.tab = tab;
                for _ in 0..2 {
                    assert_eq!(draw(&ctx, &mut view, dark), None);
                }
            }
        }
    }

    #[test]
    fn apply_returns_the_state_with_coerced_sliders() {
        let view = EventsEditorView::new(sample(), names());
        let state = view.state();
        assert_eq!(state.palette.buttons, sample().palette.buttons, "buttons come back as edited");
        assert_eq!(state.palette.sliders[0].factor, 1.0, "zero factor on slider 0 is saved as 1");
        assert_eq!(state.palette.sliders[1].action, 0, "action past the list is saved as none");
        assert_eq!(state.palette.label, "Roast");
        assert_eq!(state.buttons_per_row, 14);
    }

    #[test]
    fn state_round_trips_and_limits_buttons_per_row() {
        let mut state = sample();
        state.buttons_per_row = 99;
        let view = EventsEditorView::new(state, names());
        assert_eq!(view.state().buttons_per_row, BUTTONS_PER_ROW_MAX);
        assert_eq!(view.state().palette.sliders.len(), EVENT_SLIDERS);
    }

    #[test]
    fn add_copies_the_selected_row_and_selects_the_new_one() {
        let mut view = EventsEditorView::new(sample(), names());
        view.add();
        assert_eq!(view.buttons().len(), 3, "nothing selected: a default row is added");
        assert_eq!(view.buttons()[2].label, "E");
        view.select(Some(0));
        view.add();
        assert_eq!(view.buttons().len(), 4);
        assert_eq!(view.buttons()[3].label, "Fan\nup", "the selected row is copied");
        assert_eq!(view.selected(), Some(3));
    }

    #[test]
    fn insert_and_delete_follow_the_selection() {
        let mut view = EventsEditorView::new(sample(), names());
        view.select(Some(1));
        view.insert();
        assert_eq!(view.buttons().len(), 3);
        assert_eq!(view.selected(), Some(1));
        assert_eq!(view.buttons()[1].label, "Dry");
        view.delete();
        assert_eq!(view.buttons().len(), 2);
        assert_eq!(view.selected(), None);
        view.delete();
        assert_eq!(view.buttons().len(), 1, "no selection deletes the last row");
    }

    #[test]
    fn capacity_follows_buttons_per_row_and_refuses_when_full() {
        let mut state = sample();
        state.buttons_per_row = 1;
        let mut view = EventsEditorView::new(state, names());
        assert_eq!(view.buttons_per_row, BUTTONS_PER_ROW_MIN, "buttons per row is at least 2");
        assert_eq!(view.capacity(), BUTTONS_PER_ROW_MIN as usize * MAX_PALETTES);
        for _ in 0..100 {
            view.add();
        }
        assert_eq!(view.buttons().len(), view.capacity(), "adds stop when the table is full");
        view.insert();
        assert_eq!(view.buttons().len(), view.capacity(), "insert stops too");
    }

    #[test]
    fn load_and_save_round_trip_one_palette_file() {
        let dir = std::env::temp_dir().join(format!("artisan-ui-events-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("roast.apal");
        let path_text = path.to_string_lossy().into_owned();

        let mut view = EventsEditorView::new(sample(), names());
        view.save_file(&path_text).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("{'0': [[5, 9], [1.1, 0.0]"), "{text}");

        let mut other = EventsEditorView::new(EventsEditorState::default(), names());
        other.load_file(&path_text).unwrap();
        assert_eq!(other.state().palette.label, "Roast");
        assert_eq!(other.buttons().len(), 2);
        assert_eq!(other.buttons()[0].label, "Fan\nup");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_reports_errors_without_changing_the_editor() {
        let mut view = EventsEditorView::new(sample(), names());
        let err = view.load_file("/nonexistent/dir/missing.apal").unwrap_err();
        assert!(err.starts_with("Error loading palette file"), "{err}");
        assert_eq!(view.buttons().len(), 2);
    }

    #[test]
    fn panel_edits_stay_on_the_copy_until_apply() {
        let mut view = EventsEditorView::new(sample(), names());
        view.delete();
        assert_eq!(view.state().palette.buttons.len(), 1, "the state is the edited copy");
        assert_eq!(draw(&egui::Context::default(), &mut view, false), None);
    }

    #[test]
    fn set_event_type_names_is_used_by_the_type_labels() {
        let mut view = EventsEditorView::new(sample(), names());
        view.set_event_type_names(["Heat".into(), "Fan".into(), "Mix".into(), "Cool".into()]);
        assert_eq!(view.etype_names[0], "Heat");
        assert_eq!(type_combo_index(5), Some(6));
        assert_eq!(step_combo_index(1), 2, "steps are unaffected by the names");
    }
}

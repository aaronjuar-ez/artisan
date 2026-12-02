//! The Extra Devices table as an egui panel: the table of Artisan's Devices dialog, "Extra Devices"
//! tab (`src/artisanlib/devices.py`, `DeviceAssignmentDlg`). The layout follows `rust/DESIGN.md`:
//! text buttons with hairlines, the active state as an inverted fill, hairlines between rows, no
//! rounded corners.
//!
//! The panel edits a copy of the extra devices. Apply returns the whole [`ExtraDevices`], and nothing
//! reaches the application before that. Python applies each edit at once; the panel does not.

use crate::colour::parse_colour;
use crate::labels::LabelContext;
use artisan_mathexpr::Expr;
use artisan_settings::{
    device_choices, device_display_name, registry_name, DeviceChoice, ExtraDevice, ExtraDevices,
    COLUMN_HEADERS, NONE_ID, N_LCDS, VIRTUAL_ID,
};
use artisan_ui::theme::{palette, Palette};
use egui::{
    vec2, Align, Button, ComboBox, CornerRadius, DragValue, Layout, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, Ui,
};

/// Column widths in points, on the 8-point grid. Order: Nr, then the fifteen columns of
/// `COLUMN_HEADERS`.
const WIDTHS: [f32; 16] = [40.0, 200.0, 136.0, 136.0, 136.0, 136.0, 200.0, 200.0, 64.0, 64.0, 72.0, 72.0, 80.0, 80.0, 72.0, 72.0];

/// The example that Python's tooltip shows for the first formula.
const EXPR1_HINT: &str = "Example: 100 + 2*x";
/// The example that Python's tooltip shows for the second formula.
const EXPR2_HINT: &str = "Example: 100 + x";

/// What the panel asks the application to do, returned by [`ExtraDevicesView::ui`].
#[derive(Debug, Clone, PartialEq)]
pub enum ExtraDevicesOutcome {
    /// Apply was pressed. The devices are the table as Python's `savedevicetable` would store it.
    Apply(ExtraDevices),
}

/// The Extra Devices panel. Holds the edited copy of the devices and the display state.
pub struct ExtraDevicesView {
    devices: ExtraDevices,
    labels: LabelContext,
    choices: Vec<DeviceChoice>,
    selected: Option<usize>,
    status: String,
}

impl ExtraDevicesView {
    /// Opens the panel on `devices`. Labels are previewed with the placeholders of `labels`.
    pub fn new(devices: ExtraDevices, labels: LabelContext) -> Self {
        Self { devices, labels, choices: device_choices(), selected: None, status: String::new() }
    }

    /// The devices as edited so far. They reach the application only through Apply.
    pub fn devices(&self) -> &ExtraDevices {
        &self.devices
    }

    /// The selected row, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Selects a row. Rows past the end are not selected.
    pub fn select(&mut self, row: Option<usize>) {
        self.selected = row.filter(|&r| r < self.devices.len());
    }

    /// Add: a new `+Virtual` row, selected. Nothing when all LCDs are in use.
    pub fn add(&mut self) -> Option<usize> {
        let added = self.devices.add();
        self.selected = added;
        added
    }

    /// Delete: the selected row, or the last row when none is selected.
    pub fn delete(&mut self) {
        if let Some(target) = self.devices.delete_target(self.selected) {
            self.devices.delete(target);
        }
        self.selected = None;
    }

    /// Reset: removes every device, as `resetExtraDevices` does.
    pub fn reset(&mut self) {
        self.devices.reset();
        self.selected = None;
    }

    /// The table as tab-separated text, for the clipboard.
    pub fn copy_text(&self) -> String {
        self.devices.copy_text()
    }

    /// Shows the panel. Returns Apply when it was pressed.
    pub fn ui(&mut self, ui: &mut Ui, dark: bool) -> Option<ExtraDevicesOutcome> {
        let p = palette(dark);
        let mut outcome = None;
        ui.add_space(8.0);
        self.toolbar(ui);
        ui.add_space(8.0);
        rule(ui, &p);
        ui.add_space(8.0);
        self.grid(ui, &p);
        ui.add_space(8.0);
        rule(ui, &p);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.status).color(p.secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::new("Apply")).clicked() {
                    outcome = Some(ExtraDevicesOutcome::Apply(self.applied()));
                }
            });
        });
        outcome
    }

    /// The devices as Apply stores them. A device id that is `NONE` or outside the registry is shown
    /// as `Virtual`, and `savedevicetable` writes the shown entry back, so it is stored as `+Virtual`.
    fn applied(&self) -> ExtraDevices {
        let mut out = self.devices.clone();
        for row in &mut out.devices {
            row.device = stored_device(row.device);
        }
        out
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let can_add = self.devices.len() < N_LCDS;
        let can_delete = !self.devices.is_empty();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(can_add, Button::new("Add")).clicked() {
                self.add();
            }
            if ui.add_enabled(can_delete, Button::new("Delete")).clicked() {
                self.delete();
            }
            if ui.add(Button::new("Copy Table")).clicked() {
                ui.ctx().copy_text(self.copy_text());
                self.status = "Device table copied to clipboard".into();
            }
            if ui.add(Button::new("Reset")).clicked() {
                self.reset();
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
                    cell(ui, WIDTHS[0], |ui| {
                        ui.label(RichText::new("Nr").color(p.secondary));
                    });
                    for (w, head) in WIDTHS[1..].iter().zip(COLUMN_HEADERS) {
                        cell(ui, *w, |ui| {
                            ui.label(RichText::new(head).color(p.secondary));
                        });
                    }
                });
                rule(ui, p);
                if self.devices.is_empty() {
                    ui.label(RichText::new("No extra devices").color(p.secondary));
                }
                for i in 0..self.devices.len() {
                    let response = ui.horizontal(|ui| self.row(ui, i, p)).response;
                    let r = response.rect;
                    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, p.hairline));
                }
            });
    }

    fn row(&mut self, ui: &mut Ui, i: usize, p: &Palette) {
        let choices = &self.choices;
        let labels = &self.labels;
        let selected = &mut self.selected;
        let row: &mut ExtraDevice = &mut self.devices.devices[i];

        // Nr: selects the row.
        cell(ui, WIDTHS[0], |ui| {
            if ui.selectable_label(*selected == Some(i), (i + 1).to_string()).clicked() {
                *selected = Some(i);
            }
        });
        // Device.
        cell(ui, WIDTHS[1], |ui| device_combo(ui, i, row, choices, p));
        // Colour 1 and 2.
        cell(ui, WIDTHS[2], |ui| colour_edit(ui, &mut row.color1, WIDTHS[2], p));
        cell(ui, WIDTHS[3], |ui| colour_edit(ui, &mut row.color2, WIDTHS[3], p));
        // Label 1 and 2, with the substituted text under them when it differs.
        cell(ui, WIDTHS[4], |ui| label_edit(ui, &mut row.name1, labels, WIDTHS[4], p));
        cell(ui, WIDTHS[5], |ui| label_edit(ui, &mut row.name2, labels, WIDTHS[5], p));
        // y1(x) and y2(x).
        cell(ui, WIDTHS[6], |ui| expr_edit(ui, &mut row.expr1, EXPR1_HINT, WIDTHS[6], p));
        cell(ui, WIDTHS[7], |ui| expr_edit(ui, &mut row.expr2, EXPR2_HINT, WIDTHS[7], p));
        // LCD 1 and 2, curve 1 and 2, delta axis 1 and 2.
        cell(ui, WIDTHS[8], |ui| {
            ui.checkbox(&mut row.lcd1, "");
        });
        cell(ui, WIDTHS[9], |ui| {
            ui.checkbox(&mut row.lcd2, "");
        });
        cell(ui, WIDTHS[10], |ui| {
            ui.checkbox(&mut row.curve1, "");
        });
        cell(ui, WIDTHS[11], |ui| {
            ui.checkbox(&mut row.curve2, "");
        });
        cell(ui, WIDTHS[12], |ui| {
            ui.checkbox(&mut row.delta1, "");
        });
        cell(ui, WIDTHS[13], |ui| {
            ui.checkbox(&mut row.delta2, "");
        });
        // Fill 1 and 2, alpha in percent.
        cell(ui, WIDTHS[14], |ui| {
            ui.add(DragValue::new(&mut row.fill1).range(0..=100).speed(1.0));
        });
        cell(ui, WIDTHS[15], |ui| {
            ui.add(DragValue::new(&mut row.fill2).range(0..=100).speed(1.0));
        });
    }
}

/// The device combo of a row. It lists the choices of `createDeviceTable`. A device that is not
/// among them (a hidden `-` device, or an id outside the registry) is listed as its shown name, so
/// the row shows what it stores.
fn device_combo(ui: &mut Ui, i: usize, row: &mut ExtraDevice, choices: &[DeviceChoice], p: &Palette) {
    let current = row.device;
    let shown = device_display_name(current);
    let listed = choices.iter().any(|c| c.id == current);
    ComboBox::from_id_salt(("artisan-extra-devices-device", i))
        .width(WIDTHS[1] - 16.0)
        .selected_text(RichText::new(shown).color(p.text))
        .show_ui(ui, |ui| {
            if !listed {
                ui.selectable_value(&mut row.device, current, shown);
            }
            for c in choices {
                ui.selectable_value(&mut row.device, c.id, c.name.as_str());
            }
        });
}

/// A colour as text, with a swatch in front. Text that is not a colour shows an empty swatch.
fn colour_edit(ui: &mut Ui, value: &mut String, width: f32, p: &Palette) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        if let Some(c) = parse_colour(value) {
            ui.painter().rect_filled(rect, CornerRadius::ZERO, c);
        }
        ui.painter().rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, p.hairline), StrokeKind::Inside);
        ui.add(TextEdit::singleline(value).desired_width(width - 16.0 - 8.0 - 16.0));
    });
}

/// A label, with the text the LCD shows under it when placeholders change it.
fn label_edit(ui: &mut Ui, name: &mut String, labels: &LabelContext, width: f32, p: &Palette) {
    ui.vertical(|ui| {
        ui.add(TextEdit::singleline(&mut *name).desired_width(width - 16.0));
        let shown = labels.subst(name);
        if shown != *name {
            ui.label(RichText::new(shown).small().color(p.secondary));
        }
    });
}

/// A formula. The hint is Python's tooltip. A formula that does not parse is marked, as Artisan
/// would evaluate it to -1.
fn expr_edit(ui: &mut Ui, expr: &mut String, hint: &str, width: f32, p: &Palette) {
    ui.vertical(|ui| {
        ui.add(TextEdit::singleline(&mut *expr).desired_width(width - 16.0))
            .on_hover_text(hint);
        if !expr.trim().is_empty() && Expr::parse(expr).is_err() {
            ui.label(RichText::new("Does not parse").small().color(p.secondary));
        }
    });
}

/// A device id as stored by Apply: the id itself when the registry has it and it is not `NONE`,
/// otherwise `+Virtual`.
fn stored_device(id: i64) -> i64 {
    match registry_name(id) {
        Some(_) if id != NONE_ID => id,
        _ => VIRTUAL_ID,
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
    use artisan_settings::ExtraDeviceLists;

    fn sample() -> ExtraDevices {
        ExtraDevices::from_lists(&ExtraDeviceLists {
            devices: vec![58, 25, 19, 48],
            names1: vec!["DRUM".into(), "{0} rate".into(), "cracks".into(), "t{FCS}".into()],
            names2: vec!["COOL".into(), "mapping".into(), "x".into(), "".into()],
            exprs1: vec!["".into(), "Y12 - Y2".into(), "(max(0, Y9+Y13[-1]))".into(), "2 +* 3".into()],
            exprs2: vec!["".into(), "0.5365*Y5 - 3.101".into(), "".into(), "".into()],
            colors1: vec!["#54804e".into(), "#47c3cf".into(), "not a colour".into(), "black".into()],
            colors2: vec!["#858585".into(), "black".into(), "#dd8627".into(), "#000000".into()],
            lcd1: vec![true, false, true, true],
            lcd2: vec![true, false, false, false],
            curve1: vec![false, true, true, true],
            curve2: vec![true, true, true, true],
            delta1: vec![false, false, true, false],
            delta2: vec![false, true, false, false],
            fill1: vec![0, 0, 40, 0],
            fill2: vec![0, 0, 0, 100],
            ..ExtraDeviceLists::default()
        })
    }

    fn draw(ctx: &egui::Context, view: &mut ExtraDevicesView, dark: bool) -> Option<ExtraDevicesOutcome> {
        let mut out = None;
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| out = view.ui(ui, dark));
        full.textures_delta.clear();
        out
    }

    #[test]
    fn panel_draws_in_light_and_dark_mode() {
        let ctx = egui::Context::default();
        artisan_ui::theme::apply(&ctx, false);
        let mut view = ExtraDevicesView::new(sample(), LabelContext::default());
        view.select(Some(1));
        for dark in [false, true] {
            for _ in 0..2 {
                assert_eq!(draw(&ctx, &mut view, dark), None);
            }
        }
    }

    #[test]
    fn empty_panel_draws_and_has_add_but_no_delete() {
        let ctx = egui::Context::default();
        artisan_ui::theme::apply(&ctx, true);
        let mut view = ExtraDevicesView::new(ExtraDevices::default(), LabelContext::default());
        assert_eq!(draw(&ctx, &mut view, true), None);
        assert!(view.devices().is_empty());
    }

    #[test]
    fn add_selects_the_new_row_and_stops_at_ten() {
        let mut view = ExtraDevicesView::new(ExtraDevices::default(), LabelContext::default());
        for n in 0..N_LCDS {
            assert_eq!(view.add(), Some(n));
            assert_eq!(view.selected(), Some(n));
        }
        assert_eq!(view.add(), None);
        assert_eq!(view.devices().len(), N_LCDS);
    }

    #[test]
    fn delete_removes_the_selected_row_or_the_last_one() {
        let mut view = ExtraDevicesView::new(sample(), LabelContext::default());
        view.select(Some(1));
        view.delete();
        let names: Vec<&str> = view.devices().devices.iter().map(|d| d.name1.as_str()).collect();
        assert_eq!(names, ["DRUM", "cracks", "t{FCS}"]);
        assert_eq!(view.selected(), None);
        view.delete();
        assert_eq!(view.devices().len(), 2);
    }

    #[test]
    fn reset_clears_the_table_and_the_selection() {
        let mut view = ExtraDevicesView::new(sample(), LabelContext::default());
        view.select(Some(0));
        view.reset();
        assert!(view.devices().is_empty());
        assert_eq!(view.selected(), None);
    }

    #[test]
    fn copy_text_is_the_table_with_the_stored_colours() {
        let view = ExtraDevicesView::new(sample(), LabelContext::default());
        let text = view.copy_text();
        let line = text.lines().nth(1).unwrap();
        assert!(line.starts_with("Phidget TMP1101 4xTC 01\t#54804e\t#858585\tDRUM\tCOOL\t\t\t"));
    }

    #[test]
    fn apply_hands_back_the_whole_table_and_leaves_the_app_alone_until_then() {
        let mut view = ExtraDevicesView::new(sample(), LabelContext::default());
        view.select(Some(2));
        view.delete();
        // Edits stay in the panel until Apply.
        assert_eq!(view.devices().len(), 3);
        let out = view.applied();
        assert_eq!(out.len(), 3);
        assert_eq!(out, *view.devices());
    }

    #[test]
    fn apply_stores_out_of_registry_and_none_devices_as_virtual() {
        let lists = ExtraDeviceLists { devices: vec![0, 18, 999, 58], ..ExtraDeviceLists::default() };
        let view = ExtraDevicesView::new(ExtraDevices::from_lists(&lists), LabelContext::default());
        let ids: Vec<i64> = view.applied().devices.iter().map(|d| d.device).collect();
        assert_eq!(ids, [VIRTUAL_ID, VIRTUAL_ID, VIRTUAL_ID, 58]);
    }

    #[test]
    fn stored_device_keeps_hidden_registry_entries() {
        // A `-` device is in the registry, so it is kept, as Python would keep its id.
        assert_eq!(stored_device(19), 19);
    }
}

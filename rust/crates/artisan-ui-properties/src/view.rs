//! The egui view of the Roast Properties form. Drawing only: every change goes through
//! [`RoastForm`], which holds the logic and is unit-tested in `model.rs`.

use crate::model::{DialogContext, Flag, RoastForm};
use crate::radar;
use artisan_profile::Profile;
use artisan_roast_properties::calc::CalcError;
use artisan_roast_properties::roast_properties::COLOR_SYSTEMS;
use artisan_roast_properties::EditEvent;
use artisan_ui::format::EMPTY;
use artisan_ui::theme::palette;
use artisan_units::{VOLUME_UNITS, WEIGHT_UNITS_LOWER};
use egui::{Align, Button, ComboBox, CornerRadius, DragValue, Frame, Layout, Margin, RichText, ScrollArea, Sense, TextEdit, TextStyle, Ui, Vec2};

/// Width of the form column; the chart and fields never stretch past it.
const FORM_WIDTH: f32 = 560.0;
/// Width of the grey field captions.
const LABEL_WIDTH: f32 = 128.0;
/// Edge of the radar chart.
const RADAR_SIZE: f32 = 220.0;

/// What the host receives when the user presses Apply or Cancel.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogResult {
    /// The original profile with the dialog's values written into it.
    Apply(Profile),
    /// The dialog was reset to the profile it opened with.
    Cancel,
}

/// The Roast Properties dialog as an egui widget.
#[derive(Debug, Clone)]
pub struct RoastPropertiesView {
    form: RoastForm,
    /// The profile as it was opened or last applied; Cancel restores it.
    snapshot: Profile,
    ctx: DialogContext,
    result: Option<DialogResult>,
    error: Option<String>,
}

impl RoastPropertiesView {
    /// Opens the dialog on `profile`.
    pub fn new(profile: &Profile, ctx: DialogContext) -> Result<Self, CalcError> {
        let form = RoastForm::from_profile(profile, ctx.clone())?;
        Ok(RoastPropertiesView { form, snapshot: profile.clone(), ctx, result: None, error: None })
    }

    /// The form state, for hosts that need to read it.
    pub fn form(&self) -> &RoastForm {
        &self.form
    }

    /// Returns the result of the last Apply or Cancel, once.
    pub fn take_result(&mut self) -> Option<DialogResult> {
        self.result.take()
    }

    /// Draws the dialog: a slim top bar with the title and actions, then the scrolling form.
    pub fn ui(&mut self, ui: &mut Ui) {
        // paint the panel colour across the whole area, so the form does not sit on the host's clear colour
        let p = palette(ui.visuals().dark_mode);
        ui.painter().rect_filled(ui.max_rect(), CornerRadius::ZERO, p.panel);
        self.top_bar(ui);
        ui.separator();
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
                ui.set_max_width(FORM_WIDTH);
                self.roast_section(ui);
                self.beans_section(ui);
                self.weight_section(ui);
                self.colour_section(ui);
                self.roaster_section(ui);
                self.flags_section(ui);
                self.notes_section(ui);
                self.cupping_section(ui);
            });
        });
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        Frame::new().inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Roast properties");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Button::new("Apply")).clicked() {
                        self.apply();
                    }
                    if ui.add(Button::new("Cancel")).clicked() {
                        self.cancel();
                    }
                    if let Some(err) = &self.error {
                        ui.label(RichText::new(err.as_str()).color(ui.visuals().weak_text_color()));
                    }
                });
            });
        });
    }

    fn apply(&mut self) {
        let mut profile = self.snapshot.clone();
        match self.form.commit_into(&mut profile) {
            Ok(()) => {
                self.error = None;
                self.snapshot = profile.clone();
                self.result = Some(DialogResult::Apply(profile));
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn cancel(&mut self) {
        if let Ok(form) = RoastForm::from_profile(&self.snapshot, self.ctx.clone()) {
            self.form = form;
        }
        self.error = None;
        self.result = Some(DialogResult::Cancel);
    }

    /// Applies an edit event and records an error for the top bar.
    fn edit(&mut self, event: EditEvent) {
        match self.form.apply_edit(event) {
            Ok(()) => self.error = None,
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn roast_section(&mut self, ui: &mut Ui) {
        section(ui, "Roast", |ui| {
            row(ui, "Title", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.props.title).desired_width(300.0));
            });
            row(ui, "Batch", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.props.roastbatchprefix).desired_width(40.0));
                ui.add(TextEdit::singleline(&mut self.form.batch_number).font(TextStyle::Monospace).desired_width(80.0));
            });
            row(ui, "Position", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.batch_position).font(TextStyle::Monospace).desired_width(60.0));
            });
            row(ui, "Date", |ui| {
                let date = if self.form.date.is_empty() { EMPTY } else { self.form.date.as_str() };
                ui.label(date);
            });
        });
    }

    fn beans_section(&mut self, ui: &mut Ui) {
        section(ui, "Beans", |ui| {
            row(ui, "Beans", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.props.beans).desired_width(300.0));
            });
            row(ui, "Screen", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.screen_min).font(TextStyle::Monospace).desired_width(48.0));
                ui.label("/");
                ui.add(TextEdit::singleline(&mut self.form.screen_max).font(TextStyle::Monospace).desired_width(48.0));
                caption(ui, "64\u{2033}");
            });
            row(ui, "Density green", |ui| {
                if ui.add(number(&mut self.form.edits.density_in, 80.0)).lost_focus() {
                    self.edit(EditEvent::DensityIn);
                }
                caption(ui, "g/l");
            });
            row(ui, "Density roasted", |ui| {
                if ui.add(number(&mut self.form.edits.density_out, 80.0)).lost_focus() {
                    self.edit(EditEvent::DensityOut);
                }
                caption(ui, "g/l");
                readout(ui, &self.form.edits.labels.density_percent);
            });
            row(ui, "Moisture green", |ui| {
                if ui.add(number(&mut self.form.edits.moisture_greens, 60.0)).lost_focus() {
                    self.form.edits.check_moisture_out();
                    self.form.edits.calculated_organic_loss();
                }
                caption(ui, "%");
            });
            row(ui, "Moisture roasted", |ui| {
                if ui.add(number(&mut self.form.edits.moisture_roasted, 60.0)).lost_focus() {
                    self.form.edits.check_moisture_out();
                    self.form.edits.calculated_organic_loss();
                }
                caption(ui, "%");
                readout(ui, &self.form.edits.labels.moisture_percent);
            });
        });
    }

    fn weight_section(&mut self, ui: &mut Ui) {
        section(ui, "Weight and volume", |ui| {
            row(ui, "Weight unit", |ui| {
                let mut idx = self.form.edits.weight_unit;
                let before = idx;
                ComboBox::from_id_salt("weight_unit").selected_text(WEIGHT_UNITS_LOWER[idx]).show_ui(ui, |ui| {
                    for (i, name) in WEIGHT_UNITS_LOWER.iter().enumerate() {
                        ui.selectable_value(&mut idx, i, *name);
                    }
                });
                if idx != before {
                    if let Err(e) = self.form.set_weight_unit(idx) {
                        self.error = Some(e.to_string());
                    }
                }
            });
            row(ui, "Volume unit", |ui| {
                let mut idx = self.form.edits.volume_unit;
                let before = idx;
                ComboBox::from_id_salt("volume_unit").selected_text(VOLUME_UNITS[idx]).show_ui(ui, |ui| {
                    for (i, name) in VOLUME_UNITS.iter().enumerate() {
                        ui.selectable_value(&mut idx, i, *name);
                    }
                });
                if idx != before {
                    if let Err(e) = self.form.set_volume_unit(idx) {
                        self.error = Some(e.to_string());
                    }
                }
            });
            let wunit = WEIGHT_UNITS_LOWER[self.form.edits.weight_unit];
            let vunit = VOLUME_UNITS[self.form.edits.volume_unit];
            row(ui, "Green weight", |ui| {
                if ui.add(number(&mut self.form.edits.weight_in, 100.0)).lost_focus() {
                    self.edit(EditEvent::WeightIn);
                }
                caption(ui, wunit);
            });
            row(ui, "Green volume", |ui| {
                if ui.add(number(&mut self.form.edits.volume_in, 100.0)).lost_focus() {
                    self.edit(EditEvent::VolumeIn);
                }
                caption(ui, vunit);
            });
            row(ui, "Roasted weight", |ui| {
                let mut text = self.form.edits.weight_out_text();
                let resp = ui.add(number(&mut text, 100.0).hint_text(self.form.edits.weight_out_placeholder.as_str()));
                if resp.changed() {
                    self.form.edits.weight_out = text;
                }
                if resp.lost_focus() {
                    self.edit(EditEvent::WeightOut);
                }
                caption(ui, wunit);
                if self.form.edits.marks.weight_out {
                    caption(ui, "above green weight");
                }
            });
            row(ui, "Roasted volume", |ui| {
                if ui.add(number(&mut self.form.edits.volume_out, 100.0)).lost_focus() {
                    self.edit(EditEvent::VolumeOut);
                }
                caption(ui, vunit);
                if self.form.edits.marks.volume_out {
                    caption(ui, "below green volume");
                }
            });
            row(ui, "Defects", |ui| {
                if ui.add(number(&mut self.form.edits.defects, 100.0)).lost_focus() {
                    self.edit(EditEvent::Defects);
                }
                caption(ui, wunit);
                readout(ui, &self.form.edits.labels.defect_percent);
            });
            row(ui, "Weight loss", |ui| readout(ui, &self.form.edits.labels.weight_percent));
            row(ui, "Volume gain", |ui| readout(ui, &self.form.edits.labels.volume_percent));
            if !self.form.edits.labels.organic_loss_label.is_empty() {
                row(ui, &self.form.edits.labels.organic_loss_label.clone(), |ui| {
                    readout(ui, &self.form.edits.labels.organic_percent_label)
                });
            }
        });
    }

    fn colour_section(&mut self, ui: &mut Ui) {
        section(ui, "Colour", |ui| {
            row(ui, "Whole bean", |ui| {
                ui.add(DragValue::new(&mut self.form.props.whole_color).range(0.0..=1000.0).speed(0.1).fixed_decimals(1));
            });
            row(ui, "Ground", |ui| {
                ui.add(DragValue::new(&mut self.form.props.ground_color).range(0.0..=1000.0).speed(0.1).fixed_decimals(1));
            });
            row(ui, "Colour system", |ui| {
                let current = self.form.props.color_system_idx;
                let mut idx = current;
                ComboBox::from_id_salt("color_system")
                    .selected_text(COLOR_SYSTEMS[current])
                    .show_ui(ui, |ui| {
                        for (i, name) in COLOR_SYSTEMS.iter().enumerate() {
                            ui.selectable_value(&mut idx, i, *name);
                        }
                    });
                self.form.props.color_system_idx = idx;
            });
        });
    }

    fn roaster_section(&mut self, ui: &mut Ui) {
        section(ui, "Roaster", |ui| {
            row(ui, "Type", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.props.roastertype).desired_width(300.0));
            });
            row(ui, "Size", |ui| {
                ui.add(number(&mut self.form.roaster_size, 80.0));
                caption(ui, "kg");
            });
            row(ui, "Heating", |ui| {
                const HEATING: [&str; 4] = ["Unknown", "LPG", "NG", "Electric"];
                let mut idx = self.form.props.roasterheating.clamp(0, 3) as usize;
                ComboBox::from_id_salt("heating").selected_text(HEATING[idx]).show_ui(ui, |ui| {
                    for (i, name) in HEATING.iter().enumerate() {
                        ui.selectable_value(&mut idx, i, *name);
                    }
                });
                self.form.props.roasterheating = idx as i64;
            });
            row(ui, "Setup", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.props.machinesetup).desired_width(300.0));
            });
            row(ui, "Operator", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.props.operator).desired_width(300.0));
            });
            row(ui, "Organization", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.props.organization).desired_width(300.0));
            });
            row(ui, "Drum speed", |ui| {
                ui.add(TextEdit::singleline(&mut self.form.props.drumspeed).desired_width(120.0));
            });
        });
    }

    fn flags_section(&mut self, ui: &mut Ui) {
        section(ui, "Flags", |ui| {
            ui.horizontal_wrapped(|ui| {
                for flag in Flag::ALL {
                    let on = self.form.flag(flag);
                    if ui.add(Button::new(flag.label()).selected(on)).clicked() {
                        self.form.toggle_flag(flag);
                    }
                }
            });
        });
    }

    fn notes_section(&mut self, ui: &mut Ui) {
        section(ui, "Notes", |ui| {
            caption(ui, "Roasting");
            ui.add(TextEdit::multiline(&mut self.form.props.roastingnotes).desired_width(FORM_WIDTH).desired_rows(4));
            caption(ui, "Cupping");
            ui.add(TextEdit::multiline(&mut self.form.props.cuppingnotes).desired_width(FORM_WIDTH).desired_rows(3));
        });
    }

    fn cupping_section(&mut self, ui: &mut Ui) {
        section(ui, "Cupping", |ui| {
            let dark = ui.visuals().dark_mode;
            let p = palette(dark);
            ui.horizontal_top(|ui| {
                egui::Grid::new("flavors").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                    for i in 0..self.form.cupping.flavors.len() {
                        let label = self.form.cupping.flavorlabels.get(i).cloned().unwrap_or_default().replace('\n', " ");
                        ui.label(RichText::new(label).color(p.secondary));
                        let mut v = self.form.cupping.flavors[i];
                        if ui.add(DragValue::new(&mut v).range(0.0..=10.0).speed(0.05).fixed_decimals(1)).changed() {
                            self.form.set_flavor(i, v);
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(16.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(RADAR_SIZE), Sense::hover());
                let values = self.form.cupping.flavors.clone();
                radar::paint(
                    ui.painter(),
                    rect,
                    &values,
                    self.form.cupping.flavorstartangle as f64,
                    self.form.cupping.flavoraspect,
                    p.hairline,
                    p.secondary,
                );
            });
            row(ui, "Total", |ui| {
                ui.monospace(format!("{:.1}", self.form.cupping_total()));
            });
            row(ui, "Correction", |ui| {
                let mut v = self.form.cupping.flavors_total_correction;
                if ui.add(DragValue::new(&mut v).range(-10.0..=10.0).speed(0.1).fixed_decimals(1)).changed() {
                    self.form.cupping.set_correction(v);
                }
            });
            row(ui, "Aspect", |ui| {
                let mut v = self.form.cupping.flavoraspect;
                if ui.add(DragValue::new(&mut v).range(0.5..=2.0).speed(0.05).fixed_decimals(2)).changed() {
                    self.form.cupping.set_aspect(v);
                }
            });
            row(ui, "Start angle", |ui| {
                ui.add(DragValue::new(&mut self.form.cupping.flavorstartangle).range(-360..=360).speed(1));
            });
        });
    }
}

/// A titled block: a hairline above, a secondary-coloured title, then the rows.
fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);
    ui.label(RichText::new(title).color(ui.visuals().weak_text_color()));
    ui.add_space(4.0);
    body(ui);
    ui.add_space(16.0);
}

/// One field row: a grey caption column, then the controls.
fn row(ui: &mut Ui, label: &str, body: impl FnOnce(&mut Ui)) {
    let grey = ui.visuals().weak_text_color();
    ui.horizontal(|ui| {
        ui.add_sized([LABEL_WIDTH, 20.0], egui::Label::new(RichText::new(label).color(grey)));
        body(ui);
    });
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(ui.visuals().weak_text_color()));
}

/// A derived value such as a percentage label, in monospace digits.
fn readout(ui: &mut Ui, text: &str) {
    if !text.is_empty() {
        ui.monospace(text);
    }
}

/// A numeric text field in monospace, sized for the given width.
fn number(text: &mut String, width: f32) -> TextEdit<'_> {
    TextEdit::singleline(text).font(TextStyle::Monospace).desired_width(width)
}

//! The text-field logic of the Roast Properties dialog, without any widgets.
//!
//! The dialog keeps its numbers as edited text and recomputes linked fields whenever one
//! of them is finished. [`RoastEdits`] holds that text state, and each method mirrors one
//! method of `editGraphDlg` in `src/artisanlib/roast_properties.py` (named in its doc comment).
//!
//! Where Python lets a `float()` exception escape the Qt slot, the method returns
//! [`EditError`] and keeps the changes made so far, which is what the dialog would show.

use crate::calc::{density_text, percent_label, volume_increase, weight_loss, weight_volume_text};
use crate::py::{fmt_rounded, py_fixed2, py_float, py_max, py_min};
use artisan_units::{comma2dot, convert_volume, convert_weight, float2float};

/// A Python exception that would escape the dialog's slot (for example `float("abc")`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditError;

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid number in roast properties edit")
    }
}

impl std::error::Error for EditError {}

/// The derived percentage labels of the dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Labels {
    pub weight_percent: String,
    pub density_percent: String,
    pub volume_percent: String,
    pub moisture_percent: String,
    pub defect_percent: String,
    pub organic_loss_label: String,
    pub organic_percent_label: String,
}

/// Whether a field is marked as inconsistent (for example roasted weight above green weight).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    pub weight_out: bool,
    pub volume_out: bool,
    pub density_out: bool,
    pub moisture_roasted: bool,
}

/// Events that the dialog's slots react to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditEvent {
    WeightIn,
    WeightOut,
    Defects,
    DensityIn,
    DensityOut,
    VolumeIn,
    VolumeOut,
    CalcDensity,
    VolumePercent,
    Percent,
    DefectPercent,
    Organic,
}

/// Text state of the dialog's editable fields and the settings that affect the calculations.
#[derive(Debug, Clone, PartialEq)]
pub struct RoastEdits {
    pub weight_in: String,
    pub weight_out: String,
    /// Placeholder of the roasted weight, shown when the weight is an estimate.
    pub weight_out_placeholder: String,
    pub defects: String,
    pub defects_placeholder: String,
    pub volume_in: String,
    pub volume_out: String,
    pub density_in: String,
    pub density_out: String,
    pub moisture_greens: String,
    pub moisture_roasted: String,
    pub modified_density_in: String,
    pub labels: Labels,
    pub marks: Marks,
    /// Index of the weight unit combo box (`weight_units_lower`: g, kg, lb, oz).
    pub weight_unit: usize,
    /// Index of the volume unit combo box (`volume_units`).
    pub volume_unit: usize,
    /// Index of `qmc.weight[2]` in `weight_units` (g, Kg, lb, oz).
    pub qmc_weight_unit: usize,
    pub roasted_defects_mode: bool,
    /// `aw.percent_decimals`.
    pub percent_decimals: i64,
    /// `qmc.end_weight_est`: the roasted weight is an estimate.
    pub end_weight_est: bool,
}

fn cw(v: f64, from: usize, to: usize) -> Result<f64, EditError> {
    convert_weight(v, from as isize, to as isize).map_err(|_| EditError)
}

fn cv(v: f64, from: usize, to: usize) -> Result<f64, EditError> {
    convert_volume(v, from as isize, to as isize).map_err(|_| EditError)
}

fn pyf(s: &str) -> Result<f64, EditError> {
    py_float(s).ok_or(EditError)
}

fn not_blank_zero(s: &str) -> bool {
    !matches!(s, "0" | "")
}

impl RoastEdits {
    /// `weightoutedit_text()`: the text, or the placeholder when the text is empty.
    pub fn weight_out_text(&self) -> String {
        if self.weight_out.is_empty() {
            self.weight_out_placeholder.clone()
        } else {
            self.weight_out.clone()
        }
    }

    /// `weightouteditSetText(txt)`: sets the roasted weight and the defects placeholder.
    pub fn weight_out_set_text(&mut self, txt: String) {
        self.defects_placeholder = txt.clone();
        self.weight_out = txt;
    }

    /// Dispatch an event to the matching slot.
    pub fn apply(&mut self, event: EditEvent) -> Result<(), EditError> {
        match event {
            EditEvent::WeightIn => self.weight_in_changed(),
            EditEvent::WeightOut => self.weight_out_changed(),
            EditEvent::Defects => {
                self.weight_out_defects_changed();
                Ok(())
            }
            EditEvent::DensityIn => self.density_in_editing_finished(),
            EditEvent::DensityOut => self.density_out_editing_finished(),
            EditEvent::VolumeIn => self.volume_in_editing_finished(),
            EditEvent::VolumeOut => self.volume_out_editing_finished(),
            EditEvent::CalcDensity => {
                self.calculated_density();
                Ok(())
            }
            EditEvent::VolumePercent => {
                self.volume_percent();
                Ok(())
            }
            EditEvent::Percent => {
                self.percent();
                Ok(())
            }
            EditEvent::DefectPercent => {
                self.defect_percent();
                Ok(())
            }
            EditEvent::Organic => {
                self.calculated_organic_loss();
                Ok(())
            }
        }
    }

    /// `percent()`: weight loss label from the green and roasted weights.
    pub fn percent(&mut self) {
        let value = (|| {
            let wo_text = self.weight_out_text();
            if wo_text.is_empty() {
                return None;
            }
            let out = py_float(&comma2dot(&wo_text))?;
            if out == 0.0 {
                return None;
            }
            let inn = py_float(&comma2dot(&self.weight_in))?;
            Some(weight_loss(inn, out))
        })()
        .unwrap_or(0.0);
        self.labels.weight_percent = if value > 0.0 {
            percent_label(value, self.percent_decimals)
        } else {
            String::new()
        };
    }

    /// `defect_percent()`: roasted defects label.
    pub fn defect_percent(&mut self) {
        let label = (|| -> Option<String> {
            let defects = if self.defects.is_empty() {
                0.0
            } else {
                py_float(&comma2dot(&self.defects))?
            };
            let wo_text = self.weight_out_text();
            let weight_out = if wo_text.is_empty() {
                0.0
            } else {
                py_float(&comma2dot(&wo_text))?
            };
            if 0.0 <= defects && defects <= weight_out {
                let percent = if self.roasted_defects_mode {
                    weight_loss(weight_out, weight_out - defects)
                } else {
                    weight_loss(weight_out, defects)
                };
                if percent < 100.0 && percent > 0.0 {
                    return Some(percent_label(percent, self.percent_decimals));
                }
            }
            Some(String::new())
        })();
        self.labels.defect_percent = label.unwrap_or_default();
    }

    /// `density_percent()`: density loss label.
    pub fn density_percent(&mut self) {
        let mut percent = 0.0;
        if !self.density_out.is_empty() {
            if let Some(out) = py_float(&comma2dot(&self.density_out)) {
                if out != 0.0 {
                    if let Some(inn) = py_float(&comma2dot(&self.density_in)) {
                        percent = weight_loss(inn, out);
                    }
                }
            }
        }
        self.labels.density_percent = if percent <= 0.0 {
            String::new()
        } else {
            percent_label(percent, self.percent_decimals)
        };
    }

    /// `moisture_percent()`: moisture loss label (green minus roasted moisture).
    pub fn moisture_percent(&mut self) {
        let mut percent = 0.0;
        if let Some(mr) = py_float(&comma2dot(&self.moisture_roasted)) {
            if mr != 0.0 {
                if let Some(mg) = py_float(&comma2dot(&self.moisture_greens)) {
                    percent = mg - mr;
                }
            }
        }
        self.labels.moisture_percent = if percent <= 0.0 {
            String::new()
        } else {
            percent_label(percent, self.percent_decimals)
        };
    }

    /// `volume_percent()`: volume gain label, then recomputes the density and marks the field.
    pub fn volume_percent(&mut self) {
        self.volume_in = comma2dot(&self.volume_in);
        self.volume_out = comma2dot(&self.volume_out);
        let mut percent = 0.0;
        if !self.volume_out.is_empty() {
            if let Some(out) = py_float(&comma2dot(&self.volume_out)) {
                if out != 0.0 {
                    if let Some(vin) = py_float(&comma2dot(&self.volume_in)) {
                        percent = volume_increase(vin, out);
                    }
                }
            }
        }
        self.labels.volume_percent = if percent == 0.0 {
            String::new()
        } else {
            format!("{}%", py_fixed2(percent))
        };
        self.calculated_density();
        self.check_volume_out();
    }

    /// `calc_density()`: densities in g/l from weight and volume. Returns `(din, dout)`.
    ///
    /// As in Python, a failure in the green block also skips the roasted block.
    pub fn calc_density(&self) -> (f64, f64) {
        let din = match self.density_block_in() {
            Ok(d) => d,
            Err(_) => return (0.0, 0.0),
        };
        let dout = self.density_block_out().unwrap_or(0.0);
        (din, dout)
    }

    fn density_block_in(&self) -> Result<f64, EditError> {
        let mut din = 0.0;
        if !self.volume_in.is_empty() && !self.weight_in.is_empty() {
            let volumein = pyf(&comma2dot(&self.volume_in))?;
            let weightin = pyf(&comma2dot(&self.weight_in))?;
            if volumein != 0.0 && weightin != 0.0 {
                let volumein = cv(volumein, self.volume_unit, 0)?;
                let weightin = cw(weightin, self.weight_unit, 0)?;
                din = weightin / volumein;
            }
        }
        Ok(din)
    }

    fn density_block_out(&self) -> Result<f64, EditError> {
        let mut dout = 0.0;
        let wo = self.weight_out_text();
        if !self.volume_out.is_empty() && !wo.is_empty() {
            let volumeout = pyf(&comma2dot(&self.volume_out))?;
            let weightout = pyf(&comma2dot(&wo))?;
            if volumeout != 0.0 && weightout != 0.0 {
                let volumeout = cv(volumeout, self.volume_unit, 0)?;
                let weightout = cw(weightout, self.weight_unit, 0)?;
                dout = weightout / volumeout;
            }
        }
        Ok(dout)
    }

    /// `calculated_density()`: writes the computed densities and refreshes the dependent labels.
    pub fn calculated_density(&mut self) {
        let (din, dout) = self.calc_density();
        if din > 0.0 {
            self.density_in = density_text(din);
        }
        if dout > 0.0 {
            self.density_out = density_text(dout);
        }
        self.density_percent();
        self.calculated_organic_loss();
        self.check_density_out();
    }

    /// `calc_organic_loss()`: `(moisture loss, organic loss)` read back from the labels.
    pub fn calc_organic_loss(&self) -> (f64, f64) {
        let mut wloss = 0.0;
        let mut mloss = 0.0;
        if !self.labels.weight_percent.is_empty() {
            if let Some(v) = label_value(&self.labels.weight_percent) {
                wloss = v.abs();
            }
        }
        if !self.labels.moisture_percent.is_empty() {
            if let Some(v) = label_value(&self.labels.moisture_percent) {
                mloss = v.abs();
            }
        }
        if mloss != 0.0 && wloss != 0.0 {
            let organic = float2float(py_max(py_min(wloss - mloss, 100.0), 0.0), self.percent_decimals);
            return (mloss, organic);
        }
        (0.0, 0.0)
    }

    /// `calculated_organic_loss()`: organic material label.
    pub fn calculated_organic_loss(&mut self) {
        self.moisture_percent();
        let (mloss, oloss) = self.calc_organic_loss();
        if oloss > 0.0 && mloss > 0.0 {
            self.labels.organic_loss_label = "organic material".to_string();
            self.labels.organic_percent_label = format!("-{}%", fmt_rounded(oloss, self.percent_decimals));
        } else {
            self.labels.organic_loss_label = String::new();
            self.labels.organic_percent_label = String::new();
        }
    }

    /// `checkWeightOut()`
    pub fn check_weight_out(&mut self) {
        let Ok(wi) = pyf(&self.weight_in) else { return };
        let Ok(wo) = pyf(&self.weight_out_text()) else { return };
        self.marks.weight_out = wi != 0.0 && wo != 0.0 && wo > wi;
    }

    /// `checkVolumeOut()`
    pub fn check_volume_out(&mut self) {
        let Ok(vi) = pyf(&self.volume_in) else { return };
        let Ok(vo) = pyf(&self.volume_out) else { return };
        self.marks.volume_out = vi != 0.0 && vo != 0.0 && vo < vi;
    }

    /// `checkDensityOut()`
    pub fn check_density_out(&mut self) {
        let Ok(di) = pyf(&self.density_in) else { return };
        let Ok(do_) = pyf(&self.density_out) else { return };
        self.marks.density_out = di != 0.0 && do_ != 0.0 && do_ > di;
    }

    /// `checkMoistureOut()`
    pub fn check_moisture_out(&mut self) {
        let Ok(mi) = pyf(&self.moisture_greens) else { return };
        let Ok(mo) = pyf(&self.moisture_roasted) else { return };
        self.marks.moisture_roasted = mi != 0.0 && mo != 0.0 && mo > mi;
    }

    /// `weightouteditChanged()`: the roasted weight was edited.
    pub fn weight_out_changed(&mut self) -> Result<(), EditError> {
        let weight_in = caught_or(0.0, &comma2dot(self.weight_in.trim()));
        if self.weight_out == "0" && !self.weight_out_placeholder.is_empty() {
            self.end_weight_est = true;
            self.weight_out.clear();
        } else {
            let weight_out = caught_or(0.0, &comma2dot(self.weight_out_text().trim()));
            if self.qmc_weight_unit == 1 && weight_out > weight_in && weight_in > 0.0 {
                // in kg with weight_out > weight_in, weight_out is interpreted in g
                let v = cw(weight_out, 0, 1)?;
                self.weight_out_set_text(weight_volume_text(v));
            } else {
                let txt = comma2dot(self.weight_out_text().trim());
                self.weight_out_set_text(txt);
            }
        }
        self.percent();
        self.defect_percent();
        let wo_strip = self.weight_out_text().trim().to_string();
        if (matches!(self.density_out.as_str(), "0" | "") && !matches!(self.volume_out.as_str(), "0" | "")
            && not_blank_zero(&wo_strip))
            || (matches!(self.volume_out.as_str(), "0" | "") && not_blank_zero(&wo_strip))
        {
            self.calculated_density();
        }
        self.density_out_editing_finished()?;
        let wo_raw = self.weight_out_text();
        if !wo_raw.is_empty() && pyf(&wo_raw)? != 0.0 {
            self.density_out_editing_finished()?;
        }
        self.check_weight_out();
        Ok(())
    }

    /// `weightoutdefectsChanged()`: the defects entry was edited.
    pub fn weight_out_defects_changed(&mut self) {
        let weight_out = caught_or(0.0, &comma2dot(self.weight_out_text().trim()));
        let weight_in = caught_or(0.0, &comma2dot(self.weight_in.trim()));
        let mut defects = 0.0;
        if let Ok(d) = pyf(&comma2dot(self.defects.trim())) {
            defects = d;
            if self.roasted_defects_mode
                && self.qmc_weight_unit == 1
                && ((defects > weight_out * 0.5 && weight_out * 0.5 > 0.0)
                    || (weight_out == 0.0 && defects > weight_in * 0.5 && weight_in * 0.5 > 0.0))
            {
                // in defects mode with kg, a defects value above half the roasted weight is in g
                if let Ok(v) = cw(defects, 0, 1) {
                    defects = v;
                }
            }
        }
        if weight_out > 0.0 {
            defects = py_min(weight_out, py_max(0.0, defects));
        } else {
            defects = py_min(weight_in, py_max(0.0, defects));
        }
        let dw_txt = weight_volume_text(defects);
        if self.roasted_defects_mode || dw_txt != "0" {
            self.defects = dw_txt;
        } else {
            self.defects.clear();
        }
        self.defect_percent();
    }

    /// `recalc_on_density_in_editing_finished(keep_weight_in)`.
    pub fn recalc_on_density_in(&mut self, keep_weight_in: bool) -> Result<(), EditError> {
        self.density_in = comma2dot(&self.density_in);
        self.modified_density_in = self.density_in.clone();
        if !self.density_in.is_empty() {
            let density_in = pyf(&comma2dot(&self.density_in))?;
            if density_in != 0.0 {
                if !self.weight_in.is_empty() {
                    let mut weight_in = pyf(&comma2dot(&self.weight_in))?;
                    if weight_in != 0.0 {
                        weight_in = cw(weight_in, self.weight_unit, 0)?;
                        let volume_in = weight_in / density_in;
                        let volume_in = cv(volume_in, 0, self.volume_unit)?;
                        self.volume_in = weight_volume_text(volume_in);
                        self.volume_percent();
                    }
                }
                if !keep_weight_in && !self.volume_in.is_empty() && matches!(self.weight_in.trim(), "0" | "") {
                    let mut volume_in = pyf(&comma2dot(&self.volume_in))?;
                    if volume_in != 0.0 {
                        volume_in = cv(volume_in, self.volume_unit, 0)?;
                        let weight_in = volume_in * density_in;
                        let weight_in = cw(weight_in, 0, self.weight_unit)?;
                        self.weight_in = weight_volume_text(weight_in);
                        self.percent();
                        self.calculated_organic_loss();
                    }
                }
            } else {
                self.volume_percent();
            }
        }
        Ok(())
    }

    /// `weightineditChanged()`: the green weight was edited.
    pub fn weight_in_changed(&mut self) -> Result<(), EditError> {
        let weight_in = comma2dot(&self.weight_in);
        self.weight_in = weight_in.clone();
        self.percent();
        self.defect_percent();
        let mut keep = self.modified_density_in.clone();
        let wi_strip = self.weight_in.trim().to_string();
        if (matches!(self.density_in.as_str(), "0" | "") && !matches!(self.volume_in.as_str(), "0" | "")
            && not_blank_zero(&wi_strip))
            || (matches!(self.volume_in.as_str(), "0" | "") && not_blank_zero(&wi_strip))
        {
            self.calculated_density();
            keep = self.modified_density_in.clone();
        }
        self.recalc_on_density_in(true)?;
        self.modified_density_in = keep;
        self.weight_in = weight_in;
        self.check_weight_out();
        Ok(())
    }

    /// `density_in_editing_finished()`
    pub fn density_in_editing_finished(&mut self) -> Result<(), EditError> {
        self.recalc_on_density_in(false)
    }

    /// `density_out_editing_finished()`
    pub fn density_out_editing_finished(&mut self) -> Result<(), EditError> {
        self.density_out = comma2dot(&self.density_out);
        if !self.density_out.is_empty() {
            let density_out = pyf(&self.density_out)?;
            if density_out != 0.0 {
                if !self.weight_out_text().is_empty() {
                    let mut weight_out = pyf(&comma2dot(&self.weight_out_text()))?;
                    if weight_out != 0.0 {
                        weight_out = cw(weight_out, self.weight_unit, 0)?;
                        let volume_out = weight_out / density_out;
                        let volume_out = cv(volume_out, 0, self.volume_unit)?;
                        self.volume_out = weight_volume_text(volume_out);
                        self.volume_percent();
                    }
                }
                if !self.volume_out.is_empty() && matches!(self.weight_out.trim(), "0" | "") {
                    let mut volume_out = pyf(&comma2dot(&self.volume_out))?;
                    if volume_out != 0.0 {
                        volume_out = cv(volume_out, self.volume_unit, 0)?;
                        let weight_out = volume_out * density_out;
                        let weight_out = cw(weight_out, 0, self.weight_unit)?;
                        self.weight_out_set_text(weight_volume_text(weight_out));
                        self.percent();
                        self.calculated_organic_loss();
                    }
                }
            } else {
                self.volume_percent();
            }
        }
        Ok(())
    }

    /// `volume_in_editing_finished()`
    pub fn volume_in_editing_finished(&mut self) -> Result<(), EditError> {
        self.volume_in = comma2dot(&self.volume_in);
        if !self.volume_in.is_empty() {
            let mut volume_in = pyf(&self.volume_in)?;
            volume_in = cv(volume_in, self.volume_unit, 0)?;
            if volume_in != 0.0 {
                if !self.weight_in.is_empty() && matches!(self.density_in.trim(), "0" | "") {
                    let mut weight_in = pyf(&comma2dot(&self.weight_in))?;
                    if weight_in != 0.0 {
                        weight_in = cw(weight_in, self.weight_unit, 0)?;
                        let density_in = weight_in / volume_in;
                        self.density_in = density_text(density_in);
                        self.volume_percent();
                    }
                }
                if !self.density_in.is_empty() && matches!(self.weight_in.trim(), "0" | "") {
                    let density_in = pyf(&comma2dot(&self.density_in))?;
                    if density_in != 0.0 {
                        let weight_in = volume_in * density_in;
                        let weight_in = cw(weight_in, 0, self.weight_unit)?;
                        self.weight_in = weight_volume_text(weight_in);
                        self.percent();
                        self.calculated_organic_loss();
                    }
                }
            } else {
                self.volume_percent();
            }
        }
        Ok(())
    }

    /// `volume_out_editing_finished()`
    pub fn volume_out_editing_finished(&mut self) -> Result<(), EditError> {
        self.volume_out = comma2dot(&self.volume_out);
        if !self.volume_out.is_empty() {
            let mut volume_out = pyf(&self.volume_out)?;
            volume_out = cv(volume_out, self.volume_unit, 0)?;
            if volume_out != 0.0 {
                if !self.weight_out_text().is_empty() && matches!(self.density_out.trim(), "0" | "") {
                    let mut weight_out = pyf(&comma2dot(&self.weight_out_text()))?;
                    if weight_out != 0.0 {
                        weight_out = cw(weight_out, self.weight_unit, 0)?;
                        let density_out = weight_out / volume_out;
                        self.density_out = density_text(density_out);
                        self.volume_percent();
                    }
                }
                if !self.density_out.is_empty() && matches!(self.weight_out_text().trim(), "0" | "") {
                    let density_out = pyf(&comma2dot(&self.density_out))?;
                    if density_out != 0.0 {
                        let weight_out = volume_out * density_out;
                        let weight_out = cw(weight_out, 0, self.weight_unit)?;
                        self.weight_out_set_text(weight_volume_text(weight_out));
                        self.percent();
                        self.calculated_organic_loss();
                    }
                }
            } else {
                self.volume_percent();
            }
        }
        Ok(())
    }
}

/// Value of a percentage label such as `-12.5%`, parsed as the Python code does.
fn label_value(label: &str) -> Option<f64> {
    let head = comma2dot(label);
    py_float(head.split('%').next().unwrap_or(""))
}

fn caught_or(current: f64, text: &str) -> f64 {
    if text.is_empty() {
        current
    } else {
        py_float(text).unwrap_or(current)
    }
}

//! Pure calculations behind the Roast Properties dialog and the computed profile fields.
//!
//! Each function mirrors a Python function by name in the Artisan sources; the source is
//! given in the doc comment. Unit arguments are indices into the `artisan-units` tables.

use crate::py::{fmt_rounded, format_g, py_float};
use artisan_units::{
    comma2dot, convert_volume, convert_weight, float2float, float2float_weight_volume,
    UnitIndexError, VOLUME_UNITS, WEIGHT_UNITS,
};

/// Error for an invalid unit name or index in a calculation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalcError {
    /// A unit index or name is outside the unit tables.
    UnitIndex(UnitIndexError),
    /// A unit name is not one of the known names.
    UnknownUnit(String),
    /// A value that Python would reject (for example text that is not a number).
    InvalidNumber,
}

impl From<UnitIndexError> for CalcError {
    fn from(e: UnitIndexError) -> Self {
        CalcError::UnitIndex(e)
    }
}

impl std::fmt::Display for CalcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CalcError::UnitIndex(e) => write!(f, "{e}"),
            CalcError::UnknownUnit(u) => write!(f, "unknown unit {u:?}"),
            CalcError::InvalidNumber => write!(f, "invalid number"),
        }
    }
}

impl std::error::Error for CalcError {}

/// Index of a weight unit name in the capitalised table (`g`, `Kg`, `lb`, `oz`).
pub fn weight_unit_index(name: &str) -> Result<usize, CalcError> {
    WEIGHT_UNITS
        .iter()
        .position(|u| *u == name)
        .ok_or_else(|| CalcError::UnknownUnit(name.to_string()))
}

/// Index of a volume unit name (`l`, `gal`, `qt`, `pt`, `cup`, `ml`).
pub fn volume_unit_index(name: &str) -> Result<usize, CalcError> {
    VOLUME_UNITS
        .iter()
        .position(|u| *u == name)
        .ok_or_else(|| CalcError::UnknownUnit(name.to_string()))
}

/// `aw.weight_loss(green, roasted)` in `main.py`.
///
/// Returns 0 when green is 0 or less than roasted, otherwise the loss in percent.
pub fn weight_loss(green: f64, roasted: f64) -> f64 {
    if green == 0.0 || green < roasted {
        return 0.0;
    }
    100.0 * ((green - roasted) / green)
}

/// `aw.volume_increase(green, roasted)` in `main.py`.
///
/// Returns 0 when green is 0 or greater than roasted, otherwise the gain in percent.
pub fn volume_increase(green: f64, roasted: f64) -> f64 {
    if green == 0.0 || green > roasted {
        return 0.0;
    }
    100.0 * ((roasted - green) / green)
}

/// `editGraphDlg.calc_volume(density, weight)`: volume in ml from density in g/l and weight in g.
///
/// Python raises `ZeroDivisionError` for a zero density; this returns `None`.
pub fn calc_volume(density: f64, weight: f64) -> Option<f64> {
    if density == 0.0 {
        return None;
    }
    Some((1.0 / density) * weight * 1000.0)
}

/// `volumeCalculatorDlg.resetInVolume` / `resetOutVolume` value computation.
///
/// `weight` is the batch weight in the user's weight unit (`weight_unit` index), `unit_weight_text`
/// the "unit weight" entry (grams), `unit_volume_text` the "unit volume" entry (ml), and the
/// result is in `volume_unit`. Returns `None` where the dialog leaves the field empty.
pub fn calc_unit_volume(
    weight: Option<f64>,
    weight_unit: usize,
    unit_weight_text: &str,
    unit_volume_text: &str,
    volume_unit: usize,
) -> Option<f64> {
    let weight = weight?;
    if unit_weight_text.trim().is_empty() {
        return None;
    }
    let in_weight = py_float(&comma2dot(unit_weight_text))?;
    if in_weight == 0.0 {
        return None;
    }
    let unit_volume = py_float(&comma2dot(unit_volume_text))?;
    let grams = convert_weight(weight, weight_unit as isize, 0).ok()?;
    let ml = grams * unit_volume / in_weight;
    convert_volume(ml, 5, volume_unit as isize).ok()
}

/// Inputs of the "Weight, Volume, Defects, Loss, Gain, Density" block of
/// `ApplicationWindow.computedProfileInformation` in `main.py`.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightVolumeState {
    /// `qmc.weight`: (in, out, unit name as in `weight_units`).
    pub weight: (f64, f64, String),
    /// `qmc.volume`: (in, out, unit name as in `volume_units`).
    pub volume: (f64, f64, String),
    /// `qmc.density`: (value, unit, per, unit).
    pub density: (f64, String, f64, String),
    /// `qmc.roasted_defects_weight`, in the weight unit of `weight`.
    pub roasted_defects_weight: f64,
    pub moisture_greens: f64,
    pub moisture_roasted: f64,
    /// `self.percent_decimals`.
    pub percent_decimals: i64,
}

/// Values written to the computed profile section. `None` marks keys that Python omits.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ComputedWeightVolume {
    pub weight_loss: Option<f64>,
    pub roast_defects_loss: Option<f64>,
    pub volume_gain: Option<f64>,
    pub moisture_loss: Option<f64>,
    pub organic_loss: Option<f64>,
    /// Litres after conversion and rounding to four decimals (always present).
    pub volumein: f64,
    pub volumeout: f64,
    /// Grams after conversion and rounding to one decimal (always present).
    pub weightin: f64,
    pub weightout: f64,
    /// Grams (always present).
    pub roast_defects_weight: f64,
    pub total_yield: Option<f64>,
    pub total_loss: Option<f64>,
    pub green_density: Option<f64>,
    pub roasted_density: Option<f64>,
    pub set_density: Option<f64>,
}

/// Port of the weight, volume, defects, loss, gain and density block of
/// `computedProfileInformation` in `main.py`.
///
/// The Python code mixes units in two places (it subtracts the raw defects weight from the
/// gram-converted weights, and converts the gram-valued yield from the profile unit). Those
/// expressions are kept as they are so that the results match Python.
pub fn computed_weight_volume(s: &WeightVolumeState) -> Result<ComputedWeightVolume, CalcError> {
    let pd = s.percent_decimals;
    let mut c = ComputedWeightVolume::default();
    let widx = weight_unit_index(&s.weight.2)?;
    let vidx = volume_unit_index(&s.volume.2)?;
    let (volumein, volumeout) = (s.volume.0, s.volume.1);
    let (weightin, weightout) = (s.weight.0, s.weight.1);
    let rdw = s.roasted_defects_weight;

    let weight_loss_v = weight_loss(weightin, weightout);
    let roast_defects_loss = weight_loss(weightout, weightout - rdw);
    let volume_gain = volume_increase(volumein, volumeout);
    if weight_loss_v != 0.0 {
        c.weight_loss = Some(float2float(weight_loss_v, pd));
    }
    if roast_defects_loss != 0.0 {
        c.roast_defects_loss = Some(float2float(roast_defects_loss, pd));
    }
    if volume_gain != 0.0 {
        c.volume_gain = Some(float2float(volume_gain, pd));
    }
    if s.moisture_greens != 0.0 && s.moisture_roasted != 0.0 {
        let moisture_loss = s.moisture_greens - s.moisture_roasted;
        c.moisture_loss = Some(float2float(moisture_loss, pd));
        if weight_loss_v != 0.0 {
            c.organic_loss = Some(float2float(weight_loss_v - moisture_loss, pd));
        }
    }

    // standardise volumes to litres and weights to grams
    let mut vin = volumein;
    let mut vout = volumeout;
    if vin != 0.0 {
        vin = float2float(convert_volume(vin, vidx as isize, 0)?, 4);
    }
    if vout != 0.0 {
        vout = float2float(convert_volume(vout, vidx as isize, 0)?, 4);
    }
    c.volumein = vin;
    c.volumeout = vout;

    let mut win = weightin;
    let mut wout = weightout;
    if win != 0.0 {
        win = float2float(convert_weight(win, widx as isize, 0)?, 1);
    }
    if wout != 0.0 {
        wout = float2float(convert_weight(wout, widx as isize, 0)?, 1);
    }
    c.weightin = win;
    c.weightout = wout;

    let mut rdw_g = rdw;
    if rdw != 0.0 {
        rdw_g = float2float(convert_weight(rdw, widx as isize, 0)?, 1);
    }
    c.roast_defects_weight = rdw_g;

    if win != 0.0 {
        // Python: weightin - qmc.roasted_defects_weight (raw) when weightout == 0, else weightout - ...
        let res_weight = if wout == 0.0 { win - rdw } else { wout - rdw };
        c.total_yield = Some(float2float(convert_weight(res_weight, widx as isize, 0)?, 1));
        let total_loss = weight_loss(win, res_weight);
        if total_loss != 0.0 {
            c.total_loss = Some(float2float(total_loss, pd));
        }
    }

    let (mut din, mut dout) = (0.0, 0.0);
    if vin != 0.0 && vout != 0.0 && win != 0.0 && wout != 0.0 {
        din = win / vin;
        dout = wout / vout;
    }
    if din > 0.0 {
        c.green_density = Some(float2float(din, 1));
    }
    if dout > 0.0 {
        c.roasted_density = Some(float2float(dout, 1));
    }

    if s.density.0 != 0.0 && s.density.2 != 0.0 {
        let wu = weight_unit_index(&s.density.1)?;
        let vu = volume_unit_index(&s.density.3)?;
        let set = convert_weight(s.density.0, wu as isize, 0)?
            / convert_volume(s.density.2, vu as isize, 0)?;
        c.set_density = Some(float2float(set, 1));
    }
    Ok(c)
}

/// Text of a rounded percentage as shown in the dialog: `-<value>%`.
pub fn percent_label(percent: f64, decimals: i64) -> String {
    format!("-{}%", fmt_rounded(percent, decimals))
}

/// Text of a grams or litres value as the dialog shows it: `float2floatWeightVolume` then `:g`.
pub fn weight_volume_text(v: f64) -> String {
    format_g(float2float_weight_volume(v))
}

/// Text of a value rounded to one decimal, as the dialog shows densities: `float2float(v):g`.
pub fn density_text(v: f64) -> String {
    format_g(float2float(v, 1))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loss_and_gain() {
        assert_eq!(weight_loss(100.0, 80.0), 20.0);
        assert_eq!(weight_loss(100.0, 120.0), 0.0);
        assert_eq!(weight_loss(0.0, 0.0), 0.0);
        assert_eq!(volume_increase(500.0, 800.0), 60.0);
        assert_eq!(volume_increase(800.0, 500.0), 0.0);
    }

    #[test]
    fn calc_volume_rejects_zero_density() {
        assert_eq!(calc_volume(0.0, 100.0), None);
        assert_eq!(calc_volume(500.0, 100.0), Some(200.0));
    }

    #[test]
    fn unit_volume_uses_weight_and_unit_volume() {
        // 1000 g batch, 100 g per 500 ml unit weight: 1000 g -> 1 kg, 500 ml / 100 g * 1000 g = 5000 ml
        let v = calc_unit_volume(Some(1000.0), 0, "100", "500", 0).unwrap();
        assert!((v - 5.0).abs() < 1e-12, "got {v}");
        assert_eq!(calc_unit_volume(None, 0, "100", "500", 0), None);
        assert_eq!(calc_unit_volume(Some(1.0), 0, "0", "500", 0), None);
    }
}

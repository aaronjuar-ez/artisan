//! Energy and CO2 accounting behind the Energy tab of the Roast Properties dialog and the
//! `BTU_*`, `CO2_*` and `KWH_*` fields of `ComputedProfileInformation`.
//!
//! Ported from `canvas.py` (`calcEnergyuse`, `measureFromprofile`, `calcCO2g`, `convertHeat`),
//! `roast_properties.py` (energy tab defaults and metrics), and `main.py`
//! (`loadEnergyFromProfile` and the energy keys written with a profile).
//!
//! The meter *acquisition* (`getMeterReads`, `conditionMeterData`, `calc_meter_read`) is not
//! ported: it needs the raw extra-device samples and numpy. The meter totals here take the
//! already converted `meterreads` (BTU), exactly as `calcEnergyuse` does.
//!
//! Python list indexing is reproduced: negative indices count from the end, and an out of range
//! index is an error (Python `IndexError`), which the calculation reports the way Python does
//! (the energy totals are then absent, but the entries gathered so far are kept).

use crate::py::{py_float, py_max, py_min};
use artisan_pyliteral::{float_repr, Value};
use artisan_units::{convert_weight, float2float, WEIGHT_UNITS};
use indexmap::IndexMap;

/// `sourcenames`: the index of an energy source (`LPG`, `NG`, `Elec`).
pub const SOURCE_NAMES: [&str; 3] = ["LPG", "NG", "Elec"];
/// Source index of LPG.
pub const SOURCE_LPG: i64 = 0;
/// Source index of natural gas.
pub const SOURCE_NG: i64 = 1;
/// Source index of electricity.
pub const SOURCE_ELEC: i64 = 2;
/// `energyunits`: unit names for the result display.
pub const ENERGY_UNITS: [&str; 6] = ["BTU", "kJ", "kCal", "kWh", "hph", "Wh"];
/// `powerunits`: unit names of the burner ratings (per hour).
pub const POWER_UNITS: [&str; 6] = ["BTU/h", "kJ/h", "kCal/h", "kW", "hp", "W"];
/// `meterunitnames`: unit names of the meter readings.
pub const METER_UNIT_NAMES: [&str; 6] = ["BTU", "kJ", "kCal", "kWh", "thm", "Wh"];
/// `CO2kg_per_BTU_default`: kg CO2 per BTU for LPG, NG and electricity.
pub const CO2KG_PER_BTU_DEFAULT: [f64; 3] = [6.288e-05, 5.291e-05, 2.964e-04];
/// `Biogas_CO2_Reduction_default`.
pub const BIOGAS_CO2_REDUCTION_DEFAULT: f64 = 0.7562;
/// `PID_DUTY_DEVICE_INDEX` in `canvas.py`: the extra device id of `+PID SV/DUTY %`.
pub const PID_DUTY_DEVICE_ID: i64 = 22;

/// Errors of the energy calculation. Each mirrors a Python exception.
#[derive(Debug, Clone, PartialEq)]
pub enum EnergyError {
    /// A list index outside the list (Python `IndexError`). The name is the list.
    Index(&'static str),
    /// `(emax - emin)` is zero (Python `ZeroDivisionError`).
    ZeroDivision,
    /// `math.sqrt` of a negative number (Python `ValueError`).
    MathDomain,
    /// The weight unit is not one of `g`, `Kg`, `lb`, `oz`.
    UnknownWeightUnit(String),
    /// A profile value of the wrong type for its key (Python `TypeError`/`ValueError`).
    ProfileValue(&'static str),
}

impl std::fmt::Display for EnergyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EnergyError::Index(name) => write!(f, "index out of range in {name}"),
            EnergyError::ZeroDivision => write!(f, "division by zero (emax == emin)"),
            EnergyError::MathDomain => write!(f, "math domain error"),
            EnergyError::UnknownWeightUnit(u) => write!(f, "unknown weight unit {u:?}"),
            EnergyError::ProfileValue(k) => write!(f, "invalid value for profile key {k}"),
        }
    }
}

impl std::error::Error for EnergyError {}

/// Python list indexing: negative indices count from the end; out of range is an error.
pub(crate) fn py_pos(len: usize, idx: i64) -> Option<usize> {
    let n = len as i64;
    let i = if idx < 0 { idx + n } else { idx };
    if (0..n).contains(&i) {
        Some(i as usize)
    } else {
        None
    }
}

/// `list[idx]` with Python semantics, reporting `name` on error.
fn get<T: Copy>(list: &[T], idx: i64, name: &'static str) -> Result<T, EnergyError> {
    py_pos(list.len(), idx).map(|i| list[i]).ok_or(EnergyError::Index(name))
}

/// `list[idx]` by reference with Python semantics.
fn get_ref<'a, T>(list: &'a [T], idx: i64, name: &'static str) -> Result<&'a T, EnergyError> {
    py_pos(list.len(), idx).map(|i| &list[i]).ok_or(EnergyError::Index(name))
}

/// `toInt(x)` in `util.py`: `int(round(float(x)))`, `0` on failure.
fn to_int(x: i64) -> i64 {
    x
}

/// `float2float(x, 3)` for the totals.
fn round3(x: f64) -> f64 {
    float2float(x, 3)
}

/// Python `math.sqrt(x)`: an error for a negative argument.
fn py_sqrt(x: f64) -> Result<f64, EnergyError> {
    if x < 0.0 {
        Err(EnergyError::MathDomain)
    } else {
        Ok(x.sqrt())
    }
}

/// Kind of an entry of the energy detail list (`Kind` in `BTU`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 0: preheat, measured value.
    PreheatMeasured,
    /// 1: preheat, percent load times duration.
    PreheatPercent,
    /// 2: between batches, measured value.
    BbpMeasured,
    /// 3: between batches, percent load times duration.
    BbpPercent,
    /// 4: cooling, measured value.
    CoolingMeasured,
    /// 5: cooling, percent load times duration.
    CoolingPercent,
    /// 6: continuous load during roast.
    ContinuousRoast,
    /// 7: event based load during roast.
    EventRoast,
    /// 10: meter read, preheat.
    MeterPreheat,
    /// 11: meter read, between batches.
    MeterBbp,
    /// 12: meter read, roast.
    MeterRoast,
    /// 13: meter read, cooling.
    MeterCooling,
    /// 14: PID duty %, between batches.
    PidDutyBbp,
    /// 15: PID duty %, roast.
    PidDutyRoast,
    /// 16: PID duty %, cooling.
    PidDutyCooling,
    /// 17: event based load, preheat.
    EventPreheat,
    /// 18: event based load, between batches.
    EventBbp,
    /// 19: event based load, cooling.
    EventCooling,
    /// 20: PID duty %, preheat.
    PidDutyPreheat,
    /// 22: continuous load, preheat.
    ContinuousPreheat,
    /// 23: continuous load, between batches.
    ContinuousBbp,
    /// 24: continuous load, cooling.
    ContinuousCooling,
}

/// Phase of a batch an entry is summed into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Preheat.
    Preheat,
    /// Between batches.
    Bbp,
    /// Roast.
    Roast,
    /// Cooling.
    Cooling,
}

impl Kind {
    /// The numeric `Kind` code used in Artisan.
    pub fn code(self) -> i64 {
        match self {
            Kind::PreheatMeasured => 0,
            Kind::PreheatPercent => 1,
            Kind::BbpMeasured => 2,
            Kind::BbpPercent => 3,
            Kind::CoolingMeasured => 4,
            Kind::CoolingPercent => 5,
            Kind::ContinuousRoast => 6,
            Kind::EventRoast => 7,
            Kind::MeterPreheat => 10,
            Kind::MeterBbp => 11,
            Kind::MeterRoast => 12,
            Kind::MeterCooling => 13,
            Kind::PidDutyBbp => 14,
            Kind::PidDutyRoast => 15,
            Kind::PidDutyCooling => 16,
            Kind::EventPreheat => 17,
            Kind::EventBbp => 18,
            Kind::EventCooling => 19,
            Kind::PidDutyPreheat => 20,
            Kind::ContinuousPreheat => 22,
            Kind::ContinuousBbp => 23,
            Kind::ContinuousCooling => 24,
        }
    }

    /// The phase a kind is summed into (`btu_preheat`, `btu_bbp`, `btu_roast`, `btu_cooling`).
    pub fn phase(self) -> Phase {
        match self.code() {
            0 | 1 | 10 | 17 | 20 | 22 => Phase::Preheat,
            2 | 3 | 11 | 14 | 18 | 23 => Phase::Bbp,
            6 | 7 | 12 | 15 => Phase::Roast,
            _ => Phase::Cooling,
        }
    }
}

/// One entry of the energy detail list (`BTU` in `atypes.py`).
#[derive(Debug, Clone, PartialEq)]
pub struct BtuEntry {
    /// Burner load in percent (average for PID duty entries).
    pub load_pct: f64,
    /// Duration in seconds.
    pub duration: f64,
    /// Energy in BTU.
    pub btus: f64,
    /// CO2 in grams.
    pub co2g: f64,
    /// Label, for example `A-Burner`.
    pub load_label: String,
    /// Entry kind.
    pub kind: Kind,
    /// Energy source index (see [`SOURCE_NAMES`]).
    pub source_type: i64,
    /// Sort key of the entry in the list.
    pub sort_order: i64,
}

/// Batch totals (`EnergyMetrics` in `atypes.py`). The keys are those of the Python dict.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnergyMetrics {
    /// `BTU_batch`.
    pub btu_batch: f64,
    /// `BTU_batch_per_green_kg`.
    pub btu_batch_per_green_kg: f64,
    /// `CO2_batch` in grams.
    pub co2_batch: f64,
    /// `BTU_preheat`.
    pub btu_preheat: f64,
    /// `CO2_preheat`.
    pub co2_preheat: f64,
    /// `BTU_bbp`.
    pub btu_bbp: f64,
    /// `CO2_bbp`.
    pub co2_bbp: f64,
    /// `BTU_cooling`.
    pub btu_cooling: f64,
    /// `CO2_cooling`.
    pub co2_cooling: f64,
    /// `BTU_roast`.
    pub btu_roast: f64,
    /// `BTU_roast_per_green_kg`.
    pub btu_roast_per_green_kg: f64,
    /// `CO2_roast`.
    pub co2_roast: f64,
    /// `CO2_batch_per_green_kg`.
    pub co2_batch_per_green_kg: f64,
    /// `CO2_roast_per_green_kg`.
    pub co2_roast_per_green_kg: f64,
    /// `BTU_LPG`.
    pub btu_lpg: f64,
    /// `BTU_NG`.
    pub btu_ng: f64,
    /// `BTU_ELEC`.
    pub btu_elec: f64,
    /// `BTU_METER1`.
    pub btu_meter1: f64,
    /// `BTU_METER2`.
    pub btu_meter2: f64,
    /// `KWH_batch_per_green_kg`.
    pub kwh_batch_per_green_kg: f64,
    /// `KWH_roast_per_green_kg`.
    pub kwh_roast_per_green_kg: f64,
}

impl EnergyMetrics {
    /// The `(key, value)` pairs under the Python key names used in `ComputedProfileInformation`.
    pub fn entries(&self) -> Vec<(&'static str, f64)> {
        vec![
            ("BTU_batch", self.btu_batch),
            ("BTU_batch_per_green_kg", self.btu_batch_per_green_kg),
            ("CO2_batch", self.co2_batch),
            ("BTU_preheat", self.btu_preheat),
            ("CO2_preheat", self.co2_preheat),
            ("BTU_bbp", self.btu_bbp),
            ("CO2_bbp", self.co2_bbp),
            ("BTU_cooling", self.btu_cooling),
            ("CO2_cooling", self.co2_cooling),
            ("BTU_roast", self.btu_roast),
            ("BTU_roast_per_green_kg", self.btu_roast_per_green_kg),
            ("CO2_roast", self.co2_roast),
            ("CO2_batch_per_green_kg", self.co2_batch_per_green_kg),
            ("CO2_roast_per_green_kg", self.co2_roast_per_green_kg),
            ("BTU_LPG", self.btu_lpg),
            ("BTU_NG", self.btu_ng),
            ("BTU_ELEC", self.btu_elec),
            ("BTU_METER1", self.btu_meter1),
            ("BTU_METER2", self.btu_meter2),
            ("KWH_batch_per_green_kg", self.kwh_batch_per_green_kg),
            ("KWH_roast_per_green_kg", self.kwh_roast_per_green_kg),
        ]
    }
}

/// Result of [`calc_energy_use`] (`calcEnergyuse` in `canvas.py`).
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyUse {
    /// Batch totals; `None` when the profile has no time data or the calculation failed.
    pub metrics: Option<EnergyMetrics>,
    /// The detail entries, sorted by sort order when the calculation completed. On failure
    /// these are the entries gathered before the error, unsorted, as in Python.
    pub btu_list: Vec<BtuEntry>,
    /// The error that stopped the calculation, if any. Python logs it and returns what it has.
    pub error: Option<EnergyError>,
}

/// Energy tab settings (the `loadlabels` ... `gasMix` keys of the profile).
///
/// Defaults are those of `tgraphcanvas.__init__` (`*_setup` values). Lists keep the lengths
/// Artisan uses: four per burner, two per meter, three CO2 factors.
#[derive(Debug, Clone, PartialEq)]
pub struct EnergySettings {
    /// `loadlabels`: four burner labels, empty for the default `A`..`D`.
    pub loadlabels: Vec<String>,
    /// `loadratings`: burner ratings in `ratingunits`.
    pub loadratings: Vec<f64>,
    /// `ratingunits`: index into [`POWER_UNITS`].
    pub ratingunits: Vec<i64>,
    /// `sourcetypes`: index into [`SOURCE_NAMES`].
    pub sourcetypes: Vec<i64>,
    /// `load_etypes`: event type that drives the burner (0 continuous, 1-4 events, 6 PID duty).
    pub load_etypes: Vec<i64>,
    /// `presssure_percents`: event values are pressure percents (gas loads only).
    pub presssure_percents: Vec<bool>,
    /// `loadevent_zeropcts`: event value that corresponds to 0 %.
    pub loadevent_zeropcts: Vec<i64>,
    /// `loadevent_hundpcts`: event value that corresponds to 100 %.
    pub loadevent_hundpcts: Vec<i64>,
    /// `meterlabels`: two meter labels.
    pub meterlabels: Vec<String>,
    /// `meterunits`: index into [`METER_UNIT_NAMES`].
    pub meterunits: Vec<i64>,
    /// `meterfuels`: index into [`SOURCE_NAMES`].
    pub meterfuels: Vec<i64>,
    /// `metersources`.
    pub metersources: Vec<i64>,
    /// `meterreads`: per meter `[ON to OFF, CHARGE, ..., DROP]` in BTU (nine values).
    pub meterreads: Vec<Vec<f64>>,
    /// `co2kg_per_btu`: kg CO2 per BTU for each source.
    pub co2kg_per_btu: Vec<f64>,
    /// `biogas_co2_reduction`.
    pub biogas_co2_reduction: f64,
    /// `preheatDuration` in seconds.
    pub preheat_duration: f64,
    /// `preheatenergies`: measured energy (negative values are percent loads).
    pub preheatenergies: Vec<f64>,
    /// `betweenbatchDuration` in seconds.
    pub betweenbatch_duration: f64,
    /// `betweenbatchenergies`.
    pub betweenbatchenergies: Vec<f64>,
    /// `coolingDuration` in seconds.
    pub cooling_duration: f64,
    /// `coolingenergies`.
    pub coolingenergies: Vec<f64>,
    /// `betweenbatch_after_preheat`.
    pub betweenbatch_after_preheat: bool,
    /// `electricEnergyMix`: renewable share of electricity, in percent.
    pub electric_energy_mix: f64,
    /// `gasMix`: renewable share of gas, in percent.
    pub gas_mix: f64,
}

impl Default for EnergySettings {
    fn default() -> Self {
        EnergySettings {
            loadlabels: vec![String::new(); 4],
            loadratings: vec![0.0; 4],
            ratingunits: vec![0; 4],
            sourcetypes: vec![0; 4],
            load_etypes: vec![0; 4],
            presssure_percents: vec![false; 4],
            loadevent_zeropcts: vec![0; 4],
            loadevent_hundpcts: vec![100; 4],
            meterlabels: vec![String::new(); 2],
            meterunits: vec![3; 2],
            meterfuels: vec![2; 2],
            metersources: vec![0; 2],
            meterreads: vec![vec![0.0; 9]; 2],
            co2kg_per_btu: CO2KG_PER_BTU_DEFAULT.to_vec(),
            biogas_co2_reduction: BIOGAS_CO2_REDUCTION_DEFAULT,
            preheat_duration: 0.0,
            preheatenergies: vec![0.0; 4],
            betweenbatch_duration: 0.0,
            betweenbatchenergies: vec![0.0; 4],
            cooling_duration: 0.0,
            coolingenergies: vec![0.0; 4],
            betweenbatch_after_preheat: true,
            electric_energy_mix: 0.0,
            gas_mix: 0.0,
        }
    }
}

/// Python `int(x)` for a profile value.
fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Float(f) if f.is_finite() => Some(f.trunc() as i64),
        Value::Str(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Python `float(x)` for a profile value.
fn py_num(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Float(f) => Some(*f),
        Value::Str(s) => py_float(s),
        _ => None,
    }
}

/// Python `bool(x)` for a profile value.
fn py_bool(v: &Value) -> Option<bool> {
    Some(match v {
        Value::None => false,
        Value::Bool(b) => *b,
        Value::Int(i) => *i != 0,
        Value::Float(f) => *f != 0.0,
        Value::Str(s) => !s.is_empty(),
        Value::List(l) | Value::Tuple(l) | Value::Set(l) => !l.is_empty(),
        Value::Dict(d) => !d.is_empty(),
        _ => return None,
    })
}

/// Python `str(x)` for a profile value.
fn py_str(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => float_repr(*f),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::None => "None".into(),
        other => other.to_repr(),
    }
}

/// The items of a profile list value, or `None` when the value is not a list.
fn seq(v: &Value) -> Option<&[Value]> {
    match v {
        Value::List(l) | Value::Tuple(l) => Some(l),
        _ => None,
    }
}

/// `[conv(x) for x in profile[key]]` when the list has exactly `n` items; `None` otherwise
/// (Artisan then keeps the current value).
fn fixed_list<T>(
    profile: &IndexMap<String, Value>,
    key: &'static str,
    n: usize,
    conv: impl Fn(&Value) -> Option<T>,
) -> Result<Option<Vec<T>>, EnergyError> {
    let Some(v) = profile.get(key) else {
        return Ok(None);
    };
    let Some(items) = seq(v) else {
        return Ok(None);
    };
    if items.len() != n {
        return Ok(None);
    }
    items
        .iter()
        .map(|x| conv(x).ok_or(EnergyError::ProfileValue(key)))
        .collect::<Result<Vec<T>, _>>()
        .map(Some)
}

/// `[conv(x) for x in profile[key]]` of any length (the protocol energies).
fn any_list<T>(
    profile: &IndexMap<String, Value>,
    key: &'static str,
    conv: impl Fn(&Value) -> Option<T>,
) -> Result<Option<Vec<T>>, EnergyError> {
    let Some(v) = profile.get(key) else {
        return Ok(None);
    };
    let items = seq(v).ok_or(EnergyError::ProfileValue(key))?;
    items
        .iter()
        .map(|x| conv(x).ok_or(EnergyError::ProfileValue(key)))
        .collect::<Result<Vec<T>, _>>()
        .map(Some)
}

/// A scalar number of a profile, stored as the number Python would hold.
fn num_value(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 9.0e15 {
        Value::Int(x as i64)
    } else {
        Value::Float(x)
    }
}

impl EnergySettings {
    /// `loadEnergyFromProfile` in `main.py`: applies the energy keys of a profile.
    ///
    /// A list key whose length differs from the Artisan length is ignored, and so is a missing
    /// key, except for `co2kg_per_btu` and `biogas_co2_reduction`, which fall back to their
    /// defaults when absent. The first key whose value has the wrong type stops the load and
    /// is reported, as the Python exception would.
    pub fn apply_profile(&mut self, profile: &IndexMap<String, Value>) -> Result<(), EnergyError> {
        if let Some(v) = fixed_list(profile, "loadlabels", 4, |x| Some(py_str(x)))? {
            self.loadlabels = v;
        }
        if let Some(v) = fixed_list(profile, "loadratings", 4, py_num)? {
            self.loadratings = v;
        }
        if let Some(v) = fixed_list(profile, "ratingunits", 4, py_int)? {
            self.ratingunits = v;
        }
        if let Some(v) = fixed_list(profile, "sourcetypes", 4, py_int)? {
            self.sourcetypes = v;
        }
        if let Some(v) = fixed_list(profile, "load_etypes", 4, py_int)? {
            self.load_etypes = v;
        }
        if let Some(v) = fixed_list(profile, "presssure_percents", 4, py_bool)? {
            self.presssure_percents = v;
        }
        if let Some(v) = fixed_list(profile, "loadevent_zeropcts", 4, py_int)? {
            self.loadevent_zeropcts = v;
        }
        if let Some(v) = fixed_list(profile, "loadevent_hundpcts", 4, py_int)? {
            self.loadevent_hundpcts = v;
        }
        if let Some(v) = fixed_list(profile, "meterlabels", 2, |x| Some(py_str(x)))? {
            self.meterlabels = v;
        }
        if let Some(v) = fixed_list(profile, "meterunits", 2, py_int)? {
            self.meterunits = v;
        }
        if let Some(v) = fixed_list(profile, "meterfuels", 2, py_int)? {
            self.meterfuels = v;
        }
        if let Some(v) = fixed_list(profile, "metersources", 2, py_int)? {
            self.metersources = v;
        }
        if let Some(v) = profile.get("meterreads") {
            if let Some(items) = seq(v).filter(|items| items.len() == 2) {
                self.meterreads = items
                    .iter()
                    .map(|m| {
                        seq(m)
                            .ok_or(EnergyError::ProfileValue("meterreads"))?
                            .iter()
                            .map(|x| py_num(x).ok_or(EnergyError::ProfileValue("meterreads")))
                            .collect::<Result<Vec<f64>, _>>()
                    })
                    .collect::<Result<Vec<Vec<f64>>, _>>()?;
            }
        }
        match fixed_list(profile, "co2kg_per_btu", 3, py_num)? {
            Some(v) => self.co2kg_per_btu = v,
            None => self.co2kg_per_btu = CO2KG_PER_BTU_DEFAULT.to_vec(),
        }
        match profile.get("biogas_co2_reduction") {
            Some(v) => {
                self.biogas_co2_reduction =
                    py_num(v).ok_or(EnergyError::ProfileValue("biogas_co2_reduction"))?
            }
            None => self.biogas_co2_reduction = BIOGAS_CO2_REDUCTION_DEFAULT,
        }
        // profiles created before d76a41d store three meter values and the old CO2 factors
        if self.meterreads.first().map(Vec::len) == Some(3) {
            self.co2kg_per_btu = vec![6.288e-05, 5.291e-05, 2.964e-04];
            self.biogas_co2_reduction = 0.7562;
        }
        if let Some(v) = profile.get("preheatDuration") {
            self.preheat_duration = py_num(v).ok_or(EnergyError::ProfileValue("preheatDuration"))?;
        }
        if let Some(v) = any_list(profile, "preheatenergies", py_num)? {
            self.preheatenergies = v;
        }
        if let Some(v) = profile.get("betweenbatchDuration") {
            self.betweenbatch_duration =
                py_num(v).ok_or(EnergyError::ProfileValue("betweenbatchDuration"))?;
        }
        if let Some(v) = any_list(profile, "betweenbatchenergies", py_num)? {
            self.betweenbatchenergies = v;
        }
        if let Some(v) = profile.get("coolingDuration") {
            self.cooling_duration = py_num(v).ok_or(EnergyError::ProfileValue("coolingDuration"))?;
        }
        if let Some(v) = any_list(profile, "coolingenergies", py_num)? {
            self.coolingenergies = v;
        }
        if let Some(v) = profile.get("betweenbatch_after_preheat") {
            self.betweenbatch_after_preheat =
                py_bool(v).ok_or(EnergyError::ProfileValue("betweenbatch_after_preheat"))?;
        }
        if let Some(v) = profile.get("electricEnergyMix") {
            self.electric_energy_mix =
                py_num(v).ok_or(EnergyError::ProfileValue("electricEnergyMix"))?;
        }
        if let Some(v) = profile.get("gasMix") {
            self.gas_mix = py_num(v).ok_or(EnergyError::ProfileValue("gasMix"))?;
        }
        Ok(())
    }

    /// Writes the energy keys the way the profile save in `main.py` does.
    pub fn write_profile(&self, profile: &mut IndexMap<String, Value>) {
        let ints = |v: &[i64]| Value::List(v.iter().map(|x| Value::Int(*x)).collect());
        let floats = |v: &[f64]| Value::List(v.iter().map(|x| Value::Float(*x)).collect());
        let strs = |v: &[String]| Value::List(v.iter().map(|x| Value::Str(x.clone())).collect());
        profile.insert("loadlabels".into(), strs(&self.loadlabels));
        profile.insert("loadratings".into(), floats(&self.loadratings));
        profile.insert("ratingunits".into(), ints(&self.ratingunits));
        profile.insert("sourcetypes".into(), ints(&self.sourcetypes));
        profile.insert("load_etypes".into(), ints(&self.load_etypes));
        profile.insert(
            "presssure_percents".into(),
            Value::List(self.presssure_percents.iter().map(|b| Value::Bool(*b)).collect()),
        );
        profile.insert("loadevent_zeropcts".into(), ints(&self.loadevent_zeropcts));
        profile.insert("loadevent_hundpcts".into(), ints(&self.loadevent_hundpcts));
        profile.insert("meterlabels".into(), strs(&self.meterlabels));
        profile.insert("meterunits".into(), ints(&self.meterunits));
        profile.insert("meterfuels".into(), ints(&self.meterfuels));
        profile.insert("metersources".into(), ints(&self.metersources));
        profile.insert(
            "meterreads".into(),
            Value::List(self.meterreads.iter().map(|m| floats(m)).collect()),
        );
        profile.insert("co2kg_per_btu".into(), floats(&self.co2kg_per_btu));
        profile.insert("biogas_co2_reduction".into(), Value::Float(self.biogas_co2_reduction));
        profile.insert("preheatDuration".into(), num_value(self.preheat_duration));
        profile.insert("preheatenergies".into(), floats(&self.preheatenergies));
        profile.insert("betweenbatchDuration".into(), num_value(self.betweenbatch_duration));
        profile.insert("betweenbatchenergies".into(), floats(&self.betweenbatchenergies));
        profile.insert("coolingDuration".into(), num_value(self.cooling_duration));
        profile.insert("coolingenergies".into(), floats(&self.coolingenergies));
        profile.insert("betweenbatch_after_preheat".into(), Value::Bool(self.betweenbatch_after_preheat));
        profile.insert("electricEnergyMix".into(), num_value(self.electric_energy_mix));
        profile.insert("gasMix".into(), num_value(self.gas_mix));
    }

    /// `calcCO2g` in `canvas.py`: CO2 in grams for `btus` of the source `energysource`.
    pub fn calc_co2g(&self, btus: f64, energysource: i64) -> Result<f64, EnergyError> {
        let factor = get(&self.co2kg_per_btu, energysource, "co2kg_per_btu")?;
        let mut co2g = btus * factor * 1000.0;
        if energysource == SOURCE_NG {
            co2g -= co2g * (1.0 - self.biogas_co2_reduction) * self.gas_mix / 100.0;
        } else if energysource == SOURCE_ELEC {
            co2g *= 1.0 - self.electric_energy_mix / 100.0;
        }
        Ok(co2g)
    }
}

/// `convertHeat(value, fromUnit, toUnit)` in `canvas.py`.
///
/// Units are matched on their first two lower-case characters (`BTU/h` is `bt`, `kCal` is
/// `kc`, `hph` is `hp`, `thm` is `th`, `Wh` is `wh`). A bare `W` is taken as watt-hours. An
/// unknown unit gives `0`, as Python returns after its `KeyError`. A value of `-1` is returned
/// unchanged, as in Python.
pub fn convert_heat(value: f64, from: &str, to: &str) -> f64 {
    if value == -1.0 {
        return value;
    }
    let from = if from == "w" || from == "W" { "wh" } else { from };
    let to = if to == "w" || to == "W" { "wh" } else { to };
    match (heat_index(from), heat_index(to)) {
        (Some(f), Some(t)) => value * HEAT_CONVERSION[f][t],
        _ => 0.0,
    }
}

fn heat_index(unit: &str) -> Option<usize> {
    let key: String = unit.chars().take(2).collect::<String>().to_ascii_lowercase();
    match key.as_str() {
        "bt" => Some(0),
        "kj" => Some(1),
        "kc" => Some(2),
        "kw" => Some(3),
        "hp" => Some(4),
        "th" => Some(5),
        "wh" => Some(6),
        _ => None,
    }
}

/// `conversion` table of `convertHeat`, rows and columns in the order BTU, kJ, kCal, kWh,
/// hph, thm, Wh; each row is one BTU-like unit expressed in the others.
const HEAT_CONVERSION: [[f64; 7]; 7] = [
    [1., 1.0551E+00, 2.5200E-01, 2.9307E-04, 3.9301E-04, 1.0000E-05, 2.9307E-01],
    [9.4782E-01, 1., 2.3885E-01, 2.7778E-04, 3.7251E-04, 9.4782E-06, 2.7778E-01],
    [3.9683E+00, 4.1868E+00, 1., 1.1630E-03, 1.5596E-03, 3.9683E-05, 1.1630E+00],
    [3.4121E+03, 3.6000E+03, 8.5985E+02, 1., 1.3410E+00, 3.4121E-02, 1.0000E+03],
    [2.5444E+03, 2.6845E+03, 6.4119E+02, 7.4570E-01, 1., 2.5444E-02, 7.4570E+02],
    [1.0000E+05, 1.0551E+05, 2.5200E+04, 2.9307E+01, 3.9301E+01, 1., 2.9307E+04],
    [3.4121E+00, 3.6000E+00, 8.5985E-01, 1.0000E-03, 1.3410E-03, 3.4121E-05, 1.],
];

/// Profile data that the energy calculation reads (the `ProfileData` keys of `calcEnergyuse`).
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyProfile {
    /// `timex`: time of each sample, seconds.
    pub timex: Vec<f64>,
    /// `timeindex`: sample index of CHARGE (0), DROP (6) and the other events.
    pub timeindex: Vec<i64>,
    /// `specialevents`: sample index of each special event.
    pub specialevents: Vec<i64>,
    /// `specialeventstype`: event type of each special event.
    pub specialeventstype: Vec<i64>,
    /// `specialeventsvalue`: burner setting of each special event.
    pub specialeventsvalue: Vec<f64>,
    /// `extradevices`: extra device id of each extra curve.
    pub extradevices: Vec<i64>,
    /// `extraname2`: name of each extra curve.
    pub extraname2: Vec<String>,
    /// `extratimex`: time axis of each extra curve.
    pub extratimex: Vec<Vec<f64>>,
    /// `extratemp2`: second values of each extra curve (the PID duty % for device 22).
    pub extratemp2: Vec<Vec<f64>>,
    /// `roastbatchpos`: position of the roast in its batch session.
    pub roastbatchpos: i64,
    /// `weight[0]`: green weight.
    pub green_weight: f64,
    /// `weight[2]`: weight unit name (`g`, `Kg`, `lb`, `oz`).
    pub weight_unit: String,
    /// `etypes`: event type names (the first four are used).
    pub etypes: Vec<String>,
}

impl Default for EnergyProfile {
    fn default() -> Self {
        EnergyProfile {
            timex: Vec::new(),
            timeindex: vec![-1; 8],
            specialevents: Vec::new(),
            specialeventstype: Vec::new(),
            specialeventsvalue: Vec::new(),
            extradevices: Vec::new(),
            extraname2: Vec::new(),
            extratimex: Vec::new(),
            extratemp2: Vec::new(),
            roastbatchpos: 0,
            green_weight: 0.0,
            weight_unit: "g".into(),
            etypes: Vec::new(),
        }
    }
}

impl EnergyProfile {
    /// Reads the calculation inputs from a profile. Missing keys take the defaults above.
    pub fn from_profile(profile: &IndexMap<String, Value>) -> Result<Self, EnergyError> {
        let mut p = EnergyProfile::default();
        let nums = |key: &'static str| -> Result<Option<Vec<f64>>, EnergyError> { any_list(profile, key, py_num) };
        let ints = |key: &'static str| -> Result<Option<Vec<i64>>, EnergyError> { any_list(profile, key, py_int) };
        if let Some(v) = nums("timex")? {
            p.timex = v;
        }
        if let Some(v) = ints("timeindex")? {
            p.timeindex = v;
        }
        if let Some(v) = ints("specialevents")? {
            p.specialevents = v;
        }
        if let Some(v) = ints("specialeventstype")? {
            p.specialeventstype = v;
        }
        if let Some(v) = nums("specialeventsvalue")? {
            p.specialeventsvalue = v;
        }
        if let Some(v) = ints("extradevices")? {
            p.extradevices = v;
        }
        if let Some(v) = any_list(profile, "extraname2", |x| Some(py_str(x)))? {
            p.extraname2 = v;
        }
        if let Some(v) = any_list(profile, "extratimex", |x| seq(x).map(|s| s.iter().filter_map(py_num).collect()))? {
            p.extratimex = v;
        }
        if let Some(v) = any_list(profile, "extratemp2", |x| seq(x).map(|s| s.iter().filter_map(py_num).collect()))? {
            p.extratemp2 = v;
        }
        if let Some(v) = profile.get("roastbatchpos") {
            p.roastbatchpos = py_int(v).ok_or(EnergyError::ProfileValue("roastbatchpos"))?;
        }
        if let Some(v) = profile.get("weight") {
            let w = seq(v).ok_or(EnergyError::ProfileValue("weight"))?;
            if let Some(g) = w.first() {
                p.green_weight = py_num(g).ok_or(EnergyError::ProfileValue("weight"))?;
            }
            if let Some(u) = w.get(2) {
                p.weight_unit = py_str(u);
            }
        }
        if let Some(v) = any_list(profile, "etypes", |x| Some(py_str(x)))? {
            p.etypes = v;
        }
        Ok(p)
    }
}

/// Index of a weight unit name in `WEIGHT_UNITS`.
fn weight_unit_index(name: &str) -> Result<isize, EnergyError> {
    WEIGHT_UNITS
        .iter()
        .position(|u| *u == name)
        .map(|i| i as isize)
        .ok_or_else(|| EnergyError::UnknownWeightUnit(name.to_string()))
}

/// Python `float(text)` falling back to zero, as `toFloat` does.
fn to_float_or_zero(text: &str) -> f64 {
    py_float(text).unwrap_or(0.0)
}

/// `calcEnergyuse` in `canvas.py`.
///
/// `bean_weight` is the green weight text of the dialog; when empty the profile's green weight
/// is used. The result has the detail entries and batch totals of the Python method.
pub fn calc_energy_use(settings: &EnergySettings, profile: &EnergyProfile, bean_weight: &str) -> EnergyUse {
    let mut out = EnergyUse { metrics: None, btu_list: Vec::new(), error: None };
    // return immediately if there is no time to the profile
    if profile.timex.is_empty() {
        return out;
    }
    let mut calc = Calc { s: settings, p: profile, btu: Vec::new() };
    let result = calc.run(bean_weight);
    out.btu_list = calc.btu;
    match result {
        Ok(m) => out.metrics = Some(m),
        Err(e) => out.error = Some(e),
    }
    out
}

/// State of one `calcEnergyuse` run.
struct Calc<'a> {
    s: &'a EnergySettings,
    p: &'a EnergyProfile,
    btu: Vec<BtuEntry>,
}

impl Calc<'_> {
    /// `ti[k]` with Python semantics.
    fn ti(&self, k: i64) -> Result<i64, EnergyError> {
        get(&self.p.timeindex, k, "timeindex")
    }

    /// `timex[k]` with Python semantics.
    fn tx(&self, k: i64) -> Result<f64, EnergyError> {
        get(&self.p.timex, k, "timex")
    }

    /// Burner label `formatLoadLabel(i)`: the load label, or `A`..`D`.
    fn load_label(&self, i: usize) -> Result<String, EnergyError> {
        let label = get_ref(&self.s.loadlabels, i as i64, "loadlabels")?;
        if label.is_empty() {
            Ok(((b'A' + i as u8) as char).to_string())
        } else {
            Ok(label.clone())
        }
    }

    /// `loadratings[i]` for load `i`.
    fn rating(&self, i: usize) -> Result<f64, EnergyError> {
        get(&self.s.loadratings, i as i64, "loadratings")
    }

    /// The load factor: the duty fraction, with the square root for a gas pressure setting.
    fn load_factor(&self, i: usize, load_pct: f64) -> Result<f64, EnergyError> {
        let pressure = get(&self.s.presssure_percents, i as i64, "presssure_percents")?;
        let source = get(&self.s.sourcetypes, i as i64, "sourcetypes")?;
        if pressure && (source == 0 || source == 1) {
            py_sqrt(load_pct / 100.0)
        } else {
            Ok(load_pct / 100.0)
        }
    }

    /// `record_event_energies` (closure in `calcEnergyuse`).
    fn record_event(&mut self, i: usize, j: usize, kind: Kind, duration: f64) -> Result<(), EnergyError> {
        // scale the burner setting for 0-100%
        let val = (get(&self.p.specialeventsvalue, j as i64, "specialeventsvalue")? - 1.0) * 10.0;
        let emin = to_int(get(&self.s.loadevent_zeropcts, i as i64, "loadevent_zeropcts")?);
        let emax = to_int(get(&self.s.loadevent_hundpcts, i as i64, "loadevent_hundpcts")?);
        if emax - emin == 0 {
            return Err(EnergyError::ZeroDivision);
        }
        let scaled = (val - emin as f64) / ((emax - emin) as f64);
        let load_pct = py_min(1.0, py_max(0.0, scaled)) * 100.0;
        let factor = self.load_factor(i, load_pct)?;
        let btus = self.rating(i)? * factor * (duration / 3600.0) * self.heat_unit_btu(i)?;
        if btus > 0.0 {
            let etype_idx = get(&self.s.load_etypes, i as i64, "load_etypes")?;
            let etype = self.etype_label(etype_idx)?;
            let label = format!("{}-{}", self.load_label(i)?, etype);
            let source = get(&self.s.sourcetypes, i as i64, "sourcetypes")?;
            let co2g = self.s.calc_co2g(btus, source)?;
            self.btu.push(BtuEntry {
                load_pct,
                duration,
                btus,
                co2g,
                load_label: label,
                kind,
                source_type: source,
                sort_order: 2000 * (i as i64 + 1) + j as i64,
            });
        }
        Ok(())
    }

    /// `eTypes[idx]` where `eTypes = [''] + etypes[:4]`.
    fn etype_label(&self, idx: i64) -> Result<String, EnergyError> {
        let mut e_types: Vec<String> = vec![String::new()];
        e_types.extend(self.p.etypes.iter().take(4).cloned());
        get_ref(&e_types, idx, "etypes").cloned()
    }

    /// `record_continuous_energies` (closure in `calcEnergyuse`).
    fn record_continuous(&mut self, i: usize, kind: Kind, duration: f64) -> Result<(), EnergyError> {
        let load_pct = get(&self.s.loadevent_hundpcts, i as i64, "loadevent_hundpcts")? as f64;
        let factor = self.load_factor(i, load_pct)?;
        let btus = self.rating(i)? * factor * (duration / 3600.0) * self.heat_unit_btu(i)?;
        if btus > 0.0 {
            let source = get(&self.s.sourcetypes, i as i64, "sourcetypes")?;
            let co2g = self.s.calc_co2g(btus, source)?;
            self.btu.push(BtuEntry {
                load_pct,
                duration,
                btus,
                co2g,
                load_label: self.load_label(i)?,
                kind,
                source_type: source,
                sort_order: 2000 - i as i64,
            });
        }
        Ok(())
    }

    /// `accumulate_DUTY`: energy and factor sum of the PID duty % curve over `start..end`.
    fn accumulate_duty(&self, i: usize, start: i64, end: i64, pid: usize) -> Result<(f64, f64), EnergyError> {
        let mut acc_btus = 0.0;
        let mut acc_factors = 0.0;
        let timex = get_ref(&self.p.extratimex, pid as i64, "extratimex")?;
        let temp2 = get_ref(&self.p.extratemp2, pid as i64, "extratemp2")?;
        for j in start..end {
            let duration = get(timex, j + 1, "extratimex")? - get(timex, j, "extratimex")?;
            // the PID duty % value
            let load_pct = get(temp2, j, "extratemp2")?;
            let mut factor = self.load_factor(i, load_pct)?;
            // don't accumulate when the PID is OFF, i.e. outside 0-100
            if !(0.0..=100.0).contains(&load_pct) {
                factor = 0.0;
            }
            acc_btus += self.rating(i)? * factor * (duration / 3600.0) * self.heat_unit_btu(i)?;
            acc_factors += factor;
        }
        Ok((acc_btus, acc_factors))
    }

    /// Adds a PID duty % entry for load `i`.
    fn push_duty(
        &mut self,
        i: usize,
        kind: Kind,
        btus: f64,
        label: &str,
        roast_time: f64,
        avg_pct: f64,
    ) -> Result<(), EnergyError> {
        let source = get(&self.s.sourcetypes, i as i64, "sourcetypes")?;
        let co2g = self.s.calc_co2g(btus, source)?;
        self.btu.push(BtuEntry {
            load_pct: avg_pct,
            duration: roast_time,
            btus,
            co2g,
            load_label: format!("{}-{}", self.load_label(i)?, label),
            kind,
            source_type: source,
            sort_order: 200 + i as i64,
        });
        Ok(())
    }

    /// The whole `calcEnergyuse` body after its early return.
    // `i` is the burner number: it indexes several lists and is passed to the helpers
    #[allow(clippy::needless_range_loop)]
    fn run(&mut self, bean_weight_text: &str) -> Result<EnergyMetrics, EnergyError> {
        let p = self.p;
        let s = self.s;
        // the valid green weight, converted to kg
        let w = if !bean_weight_text.is_empty() {
            to_float_or_zero(bean_weight_text)
        } else {
            p.green_weight
        };
        let bean_weight = convert_weight(w, weight_unit_index(&p.weight_unit)?, 1)
            .map_err(|_| EnergyError::Index("weight_units"))?;

        // init the prev_loadtime to the end of profile time
        let last_time = self.tx(-1)?;
        let mut prev_loadtime = [last_time; 4];

        // init for PID DUTY % calculations
        let pid_idx: Option<usize> = p.extradevices.iter().position(|d| *d == PID_DUTY_DEVICE_ID);
        let pid_label: String = match pid_idx {
            Some(k) => get_ref(&p.extraname2, k as i64, "extraname2")?.clone(),
            None => String::new(),
        };
        let pid_index = pid_idx.map_or(-1, |k| k as i64);

        let ti0 = self.ti(0)?;
        let ti6 = self.ti(6)?;

        for i in 0..4usize {
            let ii = i as i64;
            // calculate specialevents, iterate in reverse from DROP to the first event
            let n_events = p.specialevents.len();
            for j in (0..n_events).rev() {
                let etype = get(&s.load_etypes, ii, "load_etypes")?;
                if (1..=4).contains(&etype) && get(&p.specialeventstype, j as i64, "specialeventstype")? == etype - 1 {
                    // skip if loadrating is zero
                    if get(&s.loadratings, ii, "loadratings")? == 0.0 {
                        break; // j loop
                    }
                    let loadtime = self.tx(get(&p.specialevents, j as i64, "specialevents")?)?;

                    // there is no CHARGE or no DROP, events accumulate to Preheat
                    if ti0 == -1 || ti6 == 0 {
                        let duration = prev_loadtime[i] - loadtime;
                        self.record_event(i, j, Kind::EventPreheat, duration)?;
                        prev_loadtime[i] = loadtime;
                        continue;
                    }

                    // from here on we know there is a CHARGE and a DROP event
                    let tdrop = self.tx(ti6)?;
                    let tcharge = self.tx(ti0)?;

                    // Event begins and terminates after DROP
                    if loadtime > tdrop {
                        let duration = prev_loadtime[i] - loadtime;
                        self.record_event(i, j, Kind::EventCooling, duration)?;
                        prev_loadtime[i] = loadtime;
                        continue;
                    }

                    // Event begins before DROP, terminates after DROP
                    if loadtime <= tdrop && prev_loadtime[i] > tdrop {
                        if loadtime >= tcharge {
                            // two portions: before and after DROP
                            self.record_event(i, j, Kind::EventRoast, tdrop - loadtime)?;
                            self.record_event(i, j, Kind::EventCooling, prev_loadtime[i] - tdrop)?;
                            prev_loadtime[i] = loadtime;
                            continue;
                        }
                        if loadtime < tcharge {
                            // three portions: before CHARGE, CHARGE to DROP, after DROP
                            self.record_event(i, j, Kind::EventBbp, tcharge - loadtime)?;
                            self.record_event(i, j, Kind::EventRoast, tdrop - tcharge)?;
                            self.record_event(i, j, Kind::EventCooling, prev_loadtime[i] - tdrop)?;
                            prev_loadtime[i] = loadtime;
                            continue;
                        }
                    }

                    // Event begins and terminates after CHARGE and before DROP
                    if tcharge <= loadtime && loadtime < tdrop && tcharge <= prev_loadtime[i] && prev_loadtime[i] < tdrop {
                        self.record_event(i, j, Kind::EventRoast, prev_loadtime[i] - loadtime)?;
                        prev_loadtime[i] = loadtime;
                        continue;
                    }

                    // Event begins before CHARGE and terminates after CHARGE and before DROP
                    if loadtime < tcharge && tcharge <= prev_loadtime[i] && prev_loadtime[i] < tdrop {
                        self.record_event(i, j, Kind::EventBbp, tcharge - loadtime)?;
                        self.record_event(i, j, Kind::EventRoast, prev_loadtime[i] - tcharge)?;
                        prev_loadtime[i] = loadtime;
                        continue;
                    }

                    // Event begins and terminates before CHARGE
                    if loadtime < tcharge && prev_loadtime[i] < tcharge {
                        self.record_event(i, j, Kind::EventBbp, prev_loadtime[i] - loadtime)?;
                        prev_loadtime[i] = loadtime;
                        continue;
                    }
                }
            }

            // calculate PID DUTY % energy when there is a 'PID DUTY %' extradevice, Load Rating
            let etype = get(&s.load_etypes, ii, "load_etypes")?;
            if etype == 6 && pid_index > -1 && get(&s.loadratings, ii, "loadratings")? > 0.0 {
                let pid = pid_index as usize;
                let ext_len = get_ref(&p.extratimex, pid_index, "extratimex")?.len() as i64;
                // no CHARGE or DROP, accumulate PID DUTY % to Preheat
                if ti0 == -1 || ti6 == 0 {
                    let (btus, factors) = self.accumulate_duty(i, 0, ext_len - 1, pid)?;
                    if btus > 0.0 {
                        let timex = get_ref(&p.extratimex, pid_index, "extratimex")?;
                        let roast_time = get(timex, -1, "extratimex")? - get(timex, 0, "extratimex")?;
                        let avg = if ti0 > 0 { factors * 100.0 / ti0 as f64 } else { 0.0 };
                        self.push_duty(i, Kind::PidDutyPreheat, btus, &pid_label, roast_time, avg)?;
                    }
                } else {
                    // PID DUTY % BBP (includes Preheat)
                    let (btus, factors) = self.accumulate_duty(i, 0, ti0, pid)?;
                    if btus > 0.0 {
                        let timex = get_ref(&p.extratimex, pid_index, "extratimex")?;
                        let roast_time = get(timex, ti0, "extratimex")? - get(timex, 0, "extratimex")?;
                        let avg = if ti0 > 0 { factors * 100.0 / ti0 as f64 } else { 0.0 };
                        self.push_duty(i, Kind::PidDutyBbp, btus, &pid_label, roast_time, avg)?;
                    }

                    // PID DUTY % Roast
                    let (btus, factors) = self.accumulate_duty(i, ti0, ti6, pid)?;
                    if btus > 0.0 {
                        let timex = get_ref(&p.extratimex, pid_index, "extratimex")?;
                        let roast_time = get(timex, ti6, "extratimex")? - get(timex, ti0, "extratimex")?;
                        let span = ti6 - ti0;
                        let avg = if span > 0 { factors * 100.0 / span as f64 } else { 0.0 };
                        self.push_duty(i, Kind::PidDutyRoast, btus, &pid_label, roast_time, avg)?;
                    }

                    // PID DUTY % Cooling (includes DROP to OFF)
                    let (btus, factors) = self.accumulate_duty(i, ti6, ext_len - 1, pid)?;
                    if btus > 0.0 {
                        let timex = get_ref(&p.extratimex, pid_index, "extratimex")?;
                        let roast_time = get(timex, -1, "extratimex")? - get(timex, ti6, "extratimex")?;
                        // the Python code takes the length of extratimex[i] (the load index), not of the PID device
                        let own_len = get_ref(&p.extratimex, ii, "extratimex")?.len() as i64;
                        let span = own_len - ti6;
                        let avg = if span > 0 { factors * 100.0 / span as f64 } else { 0.0 };
                        self.push_duty(i, Kind::PidDutyCooling, btus, &pid_label, roast_time, avg)?;
                    }
                }
            }

            // calculate Continuous loads
            if etype == 0 {
                // no CHARGE or DROP accumulate Continuous to Preheat
                if ti0 == -1 || ti6 == 0 {
                    let duration = self.tx(-1)? - self.tx(0)?;
                    self.record_continuous(i, Kind::ContinuousPreheat, duration)?;
                } else {
                    // BBP portion
                    let duration = self.tx(ti0)? - self.tx(0)?;
                    self.record_continuous(i, Kind::ContinuousBbp, duration)?;
                    // Roast portion
                    let duration = self.tx(ti6)? - self.tx(ti0)?;
                    self.record_continuous(i, Kind::ContinuousRoast, duration)?;
                    // Cooling portion
                    let duration = self.tx(-1)? - self.tx(ti6)?;
                    self.record_continuous(i, Kind::ContinuousCooling, duration)?;
                }
            }

            // calculate preheat
            let pe = get(&s.preheatenergies, ii, "preheatenergies")?;
            if pe != 0.0 && p.roastbatchpos == 1 {
                let (btus, load_pct, duration, kind) = if pe < 0.0 && 0.0 < s.preheat_duration {
                    // percent load multiplied by duration
                    let load_pct = (pe * 1000.0 / 10.0).abs();
                    let factor = self.load_factor(i, load_pct)?;
                    let duration = s.preheat_duration;
                    (self.rating(i)? * factor * (duration / 3600.0) * self.heat_unit_btu(i)?, load_pct, duration, Kind::PreheatPercent)
                } else {
                    // measured value
                    (pe * self.heat_unit_btu(i)?, 0.0, 0.0, Kind::PreheatMeasured)
                };
                if btus > 0.0 {
                    let source = get(&s.sourcetypes, ii, "sourcetypes")?;
                    let co2g = s.calc_co2g(btus, source)?;
                    self.btu.push(BtuEntry {
                        load_pct,
                        duration,
                        btus,
                        co2g,
                        load_label: self.load_label(i)?,
                        kind,
                        source_type: source,
                        sort_order: 100 + ii,
                    });
                }
            }

            // calculate betweenbatch, only when there is both CHARGE and DROP
            let bbe = get(&s.betweenbatchenergies, ii, "betweenbatchenergies")?;
            if bbe != 0.0
                && (p.roastbatchpos > 1 || s.betweenbatch_after_preheat || p.roastbatchpos == 0)
                && ti0 > -1
                && ti6 > 0
            {
                let (btus, load_pct, duration, kind) = if bbe < 0.0 && 0.0 < s.betweenbatch_duration {
                    let load_pct = (bbe * 1000.0 / 10.0).abs();
                    let factor = self.load_factor(i, load_pct)?;
                    let duration = s.betweenbatch_duration;
                    (self.rating(i)? * factor * (duration / 3600.0) * self.heat_unit_btu(i)?, load_pct, duration, Kind::BbpPercent)
                } else {
                    (bbe * self.heat_unit_btu(i)?, 0.0, 0.0, Kind::BbpMeasured)
                };
                if btus > 0.0 {
                    let source = get(&s.sourcetypes, ii, "sourcetypes")?;
                    let co2g = s.calc_co2g(btus, source)?;
                    self.btu.push(BtuEntry {
                        load_pct,
                        duration,
                        btus,
                        co2g,
                        load_label: self.load_label(i)?,
                        kind,
                        source_type: source,
                        sort_order: 400 + ii,
                    });
                }
            }

            // calculate cooling, only when there is both CHARGE and DROP
            let ce = get(&s.coolingenergies, ii, "coolingenergies")?;
            if ce != 0.0 && p.roastbatchpos == 1 && ti0 > -1 && ti6 > 0 {
                let (btus, load_pct, duration, kind) = if ce < 0.0 && 0.0 < s.cooling_duration {
                    let load_pct = (ce * 1000.0 / 10.0).abs();
                    let factor = self.load_factor(i, load_pct)?;
                    let duration = s.cooling_duration;
                    (self.rating(i)? * factor * (duration / 3600.0) * self.heat_unit_btu(i)?, load_pct, duration, Kind::CoolingPercent)
                } else {
                    (ce * self.heat_unit_btu(i)?, 0.0, 0.0, Kind::CoolingMeasured)
                };
                if btus > 0.0 {
                    let source = get(&s.sourcetypes, ii, "sourcetypes")?;
                    let co2g = s.calc_co2g(btus, source)?;
                    self.btu.push(BtuEntry {
                        load_pct,
                        duration,
                        btus,
                        co2g,
                        load_label: self.load_label(i)?,
                        kind,
                        source_type: source,
                        sort_order: 800 + ii,
                    });
                }
            }
        }

        // meter reads, previously conditioned to BTU
        for j in 0..2usize {
            let jj = j as i64;
            let reads = get_ref(&s.meterreads, jj, "meterreads")?;
            if get(reads, 0, "meterreads")? > 0.0 {
                let fueltype = get(&s.meterfuels, jj, "meterfuels")?;
                let label = get_ref(&s.meterlabels, jj, "meterlabels")?.clone();
                let sortorder = jj * 10 + 1; // meter reads at the top of the details table
                let btu_meter_bbp = get(reads, 1, "meterreads")?; // Charge
                let btu_meter_roast = get(reads, 7, "meterreads")? - get(reads, 1, "meterreads")?; // Drop minus Charge
                let btu_meter_cooling = get(reads, 0, "meterreads")? - get(reads, 7, "meterreads")?; // Batch minus Drop
                let btu_meter_batch = get(reads, 0, "meterreads")?; // ON to OFF
                let co2g_bbp = s.calc_co2g(btu_meter_bbp, fueltype)?;
                let co2g_roast = s.calc_co2g(btu_meter_roast, fueltype)?;
                let co2g_cooling = s.calc_co2g(btu_meter_cooling, fueltype)?;
                let co2g_batch = s.calc_co2g(btu_meter_batch, fueltype)?;
                // durations are based on timex[], not on the extratimex
                let dur_bbp = self.tx(ti0)? - self.tx(0)?;
                let dur_roast = self.tx(ti6)? - self.tx(ti0)?;
                let dur_cooling = self.tx(-1)? - self.tx(ti6)?;
                let dur_batch = self.tx(-1)? - self.tx(0)?;

                // there is no CHARGE or no DROP, events accumulate to Preheat
                if ti0 == -1 || ti6 == 0 {
                    self.btu.push(BtuEntry {
                        load_pct: 0.0,
                        duration: dur_batch,
                        btus: btu_meter_batch,
                        co2g: co2g_batch,
                        load_label: label,
                        kind: Kind::MeterPreheat,
                        source_type: fueltype,
                        sort_order: sortorder,
                    });
                    continue;
                }

                // there is a CHARGE and a DROP event
                let parts = [
                    (Kind::MeterBbp, dur_bbp, btu_meter_bbp, co2g_bbp),
                    (Kind::MeterRoast, dur_roast, btu_meter_roast, co2g_roast),
                    (Kind::MeterCooling, dur_cooling, btu_meter_cooling, co2g_cooling),
                ];
                for (kind, duration, btus, co2g) in parts {
                    self.btu.push(BtuEntry {
                        load_pct: 0.0,
                        duration,
                        btus,
                        co2g,
                        load_label: label.clone(),
                        kind,
                        source_type: fueltype,
                        sort_order: sortorder,
                    });
                }
            }
        }

        // sort the entries in btu list per the sort order defined for each entry
        self.btu.sort_by_key(|e| e.sort_order);

        // summarize the batch metrics
        let mut btu_batch = 0.0;
        let mut btu_preheat = 0.0;
        let mut btu_bbp = 0.0;
        let mut btu_cooling = 0.0;
        let mut btu_roast = 0.0;
        let mut co2_batch = 0.0;
        let mut co2_preheat = 0.0;
        let mut co2_bbp = 0.0;
        let mut co2_cooling = 0.0;
        let mut co2_roast = 0.0;
        let mut btu_lpg = 0.0;
        let mut btu_ng = 0.0;
        let mut btu_elec = 0.0;
        for item in &self.btu {
            btu_batch += item.btus;
            match item.kind.phase() {
                Phase::Preheat => {
                    btu_preheat += item.btus;
                    co2_preheat += item.co2g;
                }
                Phase::Bbp => {
                    btu_bbp += item.btus;
                    co2_bbp += item.co2g;
                }
                Phase::Cooling => {
                    btu_cooling += item.btus;
                    co2_cooling += item.co2g;
                }
                Phase::Roast => {
                    btu_roast += item.btus;
                    co2_roast += item.co2g;
                }
            }
            co2_batch += item.co2g;
            if item.source_type == SOURCE_LPG {
                btu_lpg += item.btus;
            }
            if item.source_type == SOURCE_NG {
                btu_ng += item.btus;
            }
            if item.source_type == SOURCE_ELEC {
                btu_elec += item.btus;
            }
        }
        let btu_batch = round3(btu_batch);
        let btu_preheat = round3(btu_preheat);
        let btu_bbp = round3(btu_bbp);
        let btu_cooling = round3(btu_cooling);
        let btu_roast = round3(btu_roast);
        let co2_batch = round3(co2_batch);
        let co2_preheat = round3(co2_preheat);
        let co2_bbp = round3(co2_bbp);
        let co2_cooling = round3(co2_cooling);
        let co2_roast = round3(co2_roast);
        let btu_lpg = round3(btu_lpg);
        let btu_ng = round3(btu_ng);
        let btu_elec = round3(btu_elec);
        let btu_meter1 = round3(get(get_ref(&s.meterreads, 0, "meterreads")?, 0, "meterreads")?);
        let btu_meter2 = round3(get(get_ref(&s.meterreads, 1, "meterreads")?, 0, "meterreads")?);

        let (co2_batch_pg, co2_roast_pg, btu_batch_pg, btu_roast_pg) = if bean_weight > 0.0 {
            (co2_batch / bean_weight, co2_roast / bean_weight, btu_batch / bean_weight, btu_roast / bean_weight)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let co2_batch_pg = round3(co2_batch_pg);
        let co2_roast_pg = round3(co2_roast_pg);
        let btu_batch_pg = round3(btu_batch_pg);
        let btu_roast_pg = round3(btu_roast_pg);
        let kwh_batch_pg = round3(convert_heat(btu_batch_pg, "BTU", "kWh"));
        let kwh_roast_pg = round3(convert_heat(btu_roast_pg, "BTU", "kWh"));

        Ok(EnergyMetrics {
            btu_batch,
            btu_batch_per_green_kg: btu_batch_pg,
            co2_batch,
            btu_preheat,
            co2_preheat,
            btu_bbp,
            co2_bbp,
            btu_cooling,
            co2_cooling,
            btu_roast,
            btu_roast_per_green_kg: btu_roast_pg,
            co2_roast,
            co2_batch_per_green_kg: co2_batch_pg,
            co2_roast_per_green_kg: co2_roast_pg,
            btu_lpg,
            btu_ng,
            btu_elec,
            btu_meter1,
            btu_meter2,
            kwh_batch_per_green_kg: kwh_batch_pg,
            kwh_roast_per_green_kg: kwh_roast_pg,
        })
    }

    /// `convertHeat(1, powerunits[ratingunits[i]], 'BTU')`, the unit factor of a burner rating.
    fn heat_unit_btu(&self, i: usize) -> Result<f64, EnergyError> {
        let unit = get(&self.s.ratingunits, i as i64, "ratingunits")?;
        Ok(convert_heat(1.0, get_ref(&POWER_UNITS, unit, "powerunits")?, "BTU"))
    }
}

/// Result of [`measure_from_profile`] (`measureFromprofile` in `canvas.py`).
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuredEnergy {
    /// Heat energy of each load (`-1` for a continuous load).
    pub heat_energy: [f64; 4],
    /// Cooling energy of each load (`-1` for a continuous load).
    pub cool_energy: [f64; 4],
    /// Seconds from the start to CHARGE.
    pub heat_duration: f64,
    /// Seconds from DROP (or CHARGE) to the end.
    pub cool_duration: f64,
    /// The error that stopped the loop, if any; the values gathered so far are kept.
    pub error: Option<EnergyError>,
}

/// `measureFromprofile` in `canvas.py`: the heating and cooling energy each load delivered.
pub fn measure_from_profile(settings: &EnergySettings, profile: &EnergyProfile) -> MeasuredEnergy {
    if profile.timex.is_empty() {
        return MeasuredEnergy {
            heat_energy: [-1.0; 4],
            cool_energy: [-1.0; 4],
            heat_duration: 0.0,
            cool_duration: 0.0,
            error: None,
        };
    }
    let mut out = MeasuredEnergy {
        heat_energy: [0.0; 4],
        cool_energy: [0.0; 4],
        heat_duration: 0.0,
        cool_duration: 0.0,
        error: None,
    };
    match measure_inner(settings, profile, &mut out) {
        Ok((hd, cd)) => {
            out.heat_duration = hd;
            out.cool_duration = cd;
        }
        Err(e) => out.error = Some(e),
    }
    out
}

fn measure_inner(s: &EnergySettings, p: &EnergyProfile, out: &mut MeasuredEnergy) -> Result<(f64, f64), EnergyError> {
    let tx = |k: i64| get(&p.timex, k, "timex");
    let ti = |k: i64| get(&p.timeindex, k, "timeindex");
    // energy of one event portion, scaled by the burner setting; errors give zero
    let get_energy = |i: usize, j: usize, duration: f64| -> f64 {
        let inner = || -> Result<f64, EnergyError> {
            let val = (get(&p.specialeventsvalue, j as i64, "specialeventsvalue")? - 1.0) * 10.0;
            let emin = to_int(get(&s.loadevent_zeropcts, i as i64, "loadevent_zeropcts")?);
            let emax = to_int(get(&s.loadevent_hundpcts, i as i64, "loadevent_hundpcts")?);
            if emax - emin == 0 {
                return Err(EnergyError::ZeroDivision);
            }
            let scaled = (val - emin as f64) / ((emax - emin) as f64);
            let load_pct = py_min(1.0, py_max(0.0, scaled)) * 100.0;
            let pressure = get(&s.presssure_percents, i as i64, "presssure_percents")?;
            let source = get(&s.sourcetypes, i as i64, "sourcetypes")?;
            let factor = if pressure && (source == 0 || source == 1) {
                py_sqrt(load_pct / 100.0)?
            } else {
                load_pct / 100.0
            };
            Ok(get(&s.loadratings, i as i64, "loadratings")? * factor * (duration / 3600.0))
        };
        inner().unwrap_or(0.0)
    };

    let ti0 = ti(0)?;
    let ti6 = ti(6)?;
    // if there is a DROP event use that for coolstart
    let coolstart = if ti6 > 0 {
        tx(ti6)?
    } else if ti0 > -1 {
        // else if there is a CHARGE event use that for coolstart
        tx(ti0)?
    } else {
        // else use the start of time for coolstart
        tx(0)?
    };
    // if there is a CHARGE event use that for heatend, else the end of time
    let heatend = if ti0 > -1 { tx(ti0)? } else { tx(-1)? };

    let mut prev_loadtime = [tx(-1)?; 4];
    for i in 0..4usize {
        let ii = i as i64;
        let etype = get(&s.load_etypes, ii, "load_etypes")?;
        if etype == 0 {
            out.heat_energy[i] = -1.0;
            out.cool_energy[i] = -1.0;
        } else if get(&s.loadratings, ii, "loadratings")? > 0.0 {
            // iterate specialevents in reverse from end of profile to start
            for j in (0..p.specialevents.len()).rev() {
                if get(&p.specialeventstype, j as i64, "specialeventstype")? == etype - 1 {
                    let loadtime = tx(get(&p.specialevents, j as i64, "specialevents")?)?;
                    if coolstart <= loadtime && loadtime < prev_loadtime[i] {
                        out.cool_energy[i] += get_energy(i, j, prev_loadtime[i] - loadtime);
                    } else if loadtime < coolstart && coolstart <= prev_loadtime[i] {
                        out.cool_energy[i] += get_energy(i, j, prev_loadtime[i] - coolstart);
                    }
                    if loadtime < heatend && heatend <= prev_loadtime[i] {
                        out.heat_energy[i] += get_energy(i, j, heatend - loadtime);
                    } else if loadtime < heatend && prev_loadtime[i] < heatend {
                        out.heat_energy[i] += get_energy(i, j, prev_loadtime[i] - loadtime);
                    }
                    prev_loadtime[i] = loadtime;
                }
            }
        }
    }
    let heat_duration = tx(ti0)?;
    let cool_duration = tx(-1)? - tx(ti6)?;
    Ok((heat_duration, cool_duration))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_indexing() {
        assert_eq!(get(&[1.0, 2.0, 3.0], -1, "x"), Ok(3.0));
        assert_eq!(get(&[1.0, 2.0, 3.0], 3, "x"), Err(EnergyError::Index("x")));
        assert_eq!(get(&[1.0, 2.0, 3.0], -4, "x"), Err(EnergyError::Index("x")));
    }

    #[test]
    fn heat_units_match_python_table() {
        assert_eq!(convert_heat(1.0, "BTU", "BTU"), 1.0);
        assert_eq!(convert_heat(1.0, "kW", "BTU"), 3.4121E+03);
        assert_eq!(convert_heat(1.0, "BTU/h", "kWh"), 2.9307E-04);
        assert_eq!(convert_heat(1.0, "W", "BTU"), 3.4121E+00);
        assert_eq!(convert_heat(1.0, "kCal", "kWh"), 1.1630E-03);
        assert_eq!(convert_heat(1.0, "unknown", "BTU"), 0.0);
        assert_eq!(convert_heat(-1.0, "BTU", "kWh"), -1.0);
    }

    #[test]
    fn co2_factors() {
        let all_renewable = EnergySettings { electric_energy_mix: 100.0, ..EnergySettings::default() };
        assert_eq!(all_renewable.calc_co2g(1000.0, SOURCE_ELEC).unwrap(), 0.0);
        let s = EnergySettings::default();
        assert!((s.calc_co2g(1000.0, SOURCE_LPG).unwrap() - 62.88).abs() < 1e-9);
        assert!(s.calc_co2g(1000.0, 3).is_err());
    }

    #[test]
    fn empty_profile_has_no_metrics() {
        let out = calc_energy_use(&EnergySettings::default(), &EnergyProfile::default(), "");
        assert!(out.metrics.is_none() && out.btu_list.is_empty() && out.error.is_none());
    }

    #[test]
    fn settings_round_trip() {
        let mut profile = IndexMap::new();
        EnergySettings::default().write_profile(&mut profile);
        let mut s = EnergySettings::default();
        s.loadratings[0] = 17346.0;
        s.apply_profile(&profile).unwrap();
        assert_eq!(s, EnergySettings::default());
    }
}

//! The Roast Properties data model and its profile keys.
//!
//! [`RoastProperties`] holds the fields that the dialog edits. [`RoastProperties::apply_profile`]
//! reads them from a profile dictionary with the defaults and unit conversions of
//! `ApplicationWindow.loadProfile` in `main.py`; [`RoastProperties::write_profile`] writes them
//! back under the same keys (see `ProfileData` in `atypes.py`). [`RoastEdits::commit`] applies
//! the dialog's text fields to the model as `editGraphDlg.close_OK` does.

use crate::calc::{weight_unit_index, CalcError};
use crate::edit::{EditError, RoastEdits};
use crate::py::{py_float, py_max, py_min};
use artisan_pyliteral::Value;
use artisan_units::{comma2dot, convert_volume, convert_weight, float2float, VOLUME_UNITS, WEIGHT_UNITS_LOWER};
use indexmap::IndexMap;

/// Colour systems in the order of the dialog's combo box (`qmc.color_systems`).
pub const COLOR_SYSTEMS: [&str; 6] = ["", "Tonino", "ColorTest", "Colorette", "ColorTrack", "Agtron"];

/// A density tuple as stored in the profile: `(value, unit, per, unit)`, e.g. `(550.0, "g", 1.0, "l")`.
#[derive(Debug, Clone, PartialEq)]
pub struct Density {
    pub value: f64,
    pub unit: String,
    pub per: f64,
    pub per_unit: String,
}

impl Density {
    fn default_density() -> Self {
        Density { value: 0.0, unit: "g".into(), per: 1.0, per_unit: "l".into() }
    }
}

/// The Roast Properties fields that the dialog reads and writes.
#[derive(Debug, Clone, PartialEq)]
pub struct RoastProperties {
    pub title: String,
    pub beans: String,
    /// `(green, roasted, unit)`; the unit is one of `g`, `Kg`, `lb`, `oz`.
    pub weight: (f64, f64, String),
    /// 1 when the roasted weight is an estimate.
    pub end_weight_est: bool,
    /// Roasted defects weight, in the weight unit of `weight`.
    pub roasted_defects_weight: f64,
    /// `(green, roasted, unit)`; the unit is one of the volume units.
    pub volume: (f64, f64, String),
    pub density: Density,
    pub density_roasted: Density,
    pub roastertype: String,
    pub machinesetup: String,
    pub operator: String,
    pub organization: String,
    pub drumspeed: String,
    pub roastersize: f64,
    /// 0: unknown, 1: LPG, 2: NG, 3: electric.
    pub roasterheating: i64,
    pub heavy_fc: bool,
    pub low_fc: bool,
    pub light_cut: bool,
    pub dark_cut: bool,
    pub drops: bool,
    pub oily: bool,
    pub uneven: bool,
    pub tipping: bool,
    pub scorching: bool,
    pub divots: bool,
    pub whole_color: f64,
    pub ground_color: f64,
    /// Index into [`COLOR_SYSTEMS`].
    pub color_system_idx: usize,
    pub volume_calc_weight_in: String,
    pub volume_calc_weight_out: String,
    pub roastbatchnr: i64,
    pub roastbatchprefix: String,
    pub roastbatchpos: i64,
    pub beansize_min: i64,
    pub beansize_max: i64,
    pub ambient_temp: f64,
    pub ambient_humidity: f64,
    pub ambient_pressure: f64,
    pub moisture_greens: f64,
    pub moisture_roasted: f64,
    pub greens_temp: f64,
    pub roastingnotes: String,
    pub cuppingnotes: String,
}

impl Default for RoastProperties {
    fn default() -> Self {
        RoastProperties {
            title: String::new(),
            beans: String::new(),
            weight: (0.0, 0.0, "g".into()),
            end_weight_est: false,
            roasted_defects_weight: 0.0,
            volume: (0.0, 0.0, "l".into()),
            density: Density::default_density(),
            density_roasted: Density::default_density(),
            roastertype: String::new(),
            machinesetup: String::new(),
            operator: String::new(),
            organization: String::new(),
            drumspeed: String::new(),
            roastersize: 0.0,
            roasterheating: 0,
            heavy_fc: false,
            low_fc: false,
            light_cut: false,
            dark_cut: false,
            drops: false,
            oily: false,
            uneven: false,
            tipping: false,
            scorching: false,
            divots: false,
            whole_color: 0.0,
            ground_color: 0.0,
            color_system_idx: 0,
            volume_calc_weight_in: String::new(),
            volume_calc_weight_out: String::new(),
            roastbatchnr: 0,
            roastbatchprefix: "#".into(),
            roastbatchpos: 1,
            beansize_min: 0,
            beansize_max: 0,
            ambient_temp: 0.0,
            ambient_humidity: 0.0,
            ambient_pressure: 0.0,
            moisture_greens: 0.0,
            moisture_roasted: 0.0,
            greens_temp: 0.0,
            roastingnotes: String::new(),
            cuppingnotes: String::new(),
        }
    }
}

// ---------------------------------------------------------------- profile value helpers

/// Python `codecs.unicode_escape_decode` for the escapes Artisan writes.
///
/// Returns `None` for an escape this port does not handle, which the caller treats as the
/// `decodeLocalStrict` default.
pub fn decode_unicode_escape(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(n) = it.next() else {
            out.push('\\');
            break;
        };
        match n {
            '\\' => out.push('\\'),
            '\'' => out.push('\''),
            '"' => out.push('"'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\u{b}'),
            '\n' => {}
            'x' | 'u' | 'U' => {
                let len = match n {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let hex: String = (0..len).filter_map(|_| it.next()).collect();
                let code = u32::from_str_radix(&hex, 16).ok()?;
                if hex.len() != len {
                    return None;
                }
                out.push(char::from_u32(code)?);
            }
            '0'..='7' => {
                let mut oct = n.to_string();
                while oct.len() < 3 && matches!(it.peek(), Some('0'..='7')) {
                    oct.push(it.next()?);
                }
                let code = u32::from_str_radix(&oct, 8).ok()?;
                out.push(char::from_u32(code)?);
            }
            'N' => return None,
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    Some(out)
}

/// Python `codecs.unicode_escape_encode` as used by `encodeLocalStrict`.
pub fn encode_unicode_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || (0x7f..0x100).contains(&(c as u32)) => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c if (c as u32) < 0x10000 && (c as u32) >= 0x100 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) >= 0x10000 => out.push_str(&format!("\\U{:08x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// `decodeLocalStrict(x, default)` for a value that is not necessarily present.
fn decoded_default(v: &Value, default: &str) -> String {
    match v {
        Value::Str(s) => decode_unicode_escape(s).unwrap_or_else(|| default.to_string()),
        _ => default.to_string(),
    }
}

/// Python `float(x)` for a profile value.
fn value_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Str(s) => py_float(s),
        _ => None,
    }
}

/// Python `int(x)` for a profile value (floats truncate).
fn value_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Float(f) if f.is_finite() => Some(f.trunc() as i64),
        Value::Str(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Python `int(round(float(x)))` with round-half-even.
fn value_round_i64(v: &Value) -> Option<i64> {
    value_f64(v).filter(|f| f.is_finite()).map(|f| f.round_ties_even() as i64)
}

/// Python `int(text)` as used by the bean size edits.
pub fn py_int(s: &str) -> Option<i64> {
    s.trim().parse::<i64>().ok()
}

/// `max(0, min(30, int(text)))` for the bean size fields, with `0` for unparsable text.
pub fn clamp_beansize(text: &str) -> i64 {
    match py_int(text) {
        Some(v) => v.clamp(0, 30),
        None => 0,
    }
}

/// `float(comma2dot(text))`, or 0 when Python would raise (the `try` blocks in `close_OK`).
fn caught_zero(text: &str) -> f64 {
    py_float(&comma2dot(text)).unwrap_or(0.0)
}

fn volume_idx(name: &str) -> usize {
    VOLUME_UNITS.iter().position(|u| *u == name).unwrap_or(0)
}

impl RoastProperties {
    /// Reads the dialog's fields from a profile, as `ApplicationWindow.loadProfile` does.
    ///
    /// `cur_weight_unit` and `cur_volume_unit` are the units the user has selected; loaded
    /// weights and volumes are converted into them. Keys that Python only assigns when present
    /// keep their current value here too.
    pub fn apply_profile(
        &mut self,
        profile: &IndexMap<String, Value>,
        cur_weight_unit: &str,
        cur_volume_unit: &str,
    ) -> Result<(), CalcError> {
        let cur_w = weight_unit_index(cur_weight_unit).unwrap_or(0);
        let mut weight_unit_idx = 0usize;
        if let Some(Value::List(w)) | Some(Value::Tuple(w)) = profile.get("weight") {
            if w.len() == 3 {
                let unit = decoded_default(&w[2], "g").to_lowercase();
                weight_unit_idx = WEIGHT_UNITS_LOWER.iter().position(|u| *u == unit).unwrap_or(0);
                let g0 = value_f64(&w[0]).ok_or(CalcError::InvalidNumber)?;
                let g1 = value_f64(&w[1]).ok_or(CalcError::InvalidNumber)?;
                self.weight = (
                    convert_weight(g0, weight_unit_idx as isize, cur_w as isize)?,
                    convert_weight(g1, weight_unit_idx as isize, cur_w as isize)?,
                    cur_weight_unit.to_string(),
                );
                self.end_weight_est = profile.get("end_weight_est").and_then(value_i64).unwrap_or(0) != 0;
            } else {
                self.weight = (0.0, 0.0, cur_weight_unit.to_string());
                self.end_weight_est = false;
            }
        } else {
            self.weight = (0.0, 0.0, cur_weight_unit.to_string());
            self.end_weight_est = false;
        }

        if let Some(d) = profile.get("defects_weight") {
            let defects = value_f64(d).ok_or(CalcError::InvalidNumber)?;
            let clamped = py_min(self.weight.1, py_max(0.0, defects));
            self.roasted_defects_weight = convert_weight(clamped, weight_unit_idx as isize, cur_w as isize)?;
        } else {
            self.roasted_defects_weight = 0.0;
        }

        if let Some(Value::List(v)) | Some(Value::Tuple(v)) = profile.get("volume") {
            if v.len() == 3 {
                let unit = decoded_default(&v[2], "l");
                let vi = volume_idx(&unit);
                let cvi = volume_idx(cur_volume_unit);
                let v0 = value_f64(&v[0]).ok_or(CalcError::InvalidNumber)?;
                let v1 = value_f64(&v[1]).ok_or(CalcError::InvalidNumber)?;
                self.volume = (
                    convert_volume(v0, vi as isize, cvi as isize)?,
                    convert_volume(v1, vi as isize, cvi as isize)?,
                    cur_volume_unit.to_string(),
                );
            } else {
                self.volume = (0.0, 0.0, cur_volume_unit.to_string());
            }
        } else {
            self.volume = (0.0, 0.0, cur_volume_unit.to_string());
        }

        self.density = match profile.get("density") {
            Some(Value::List(d)) if d.len() == 4 => density_from(d)?,
            _ => Density::default_density(),
        };
        self.density_roasted = match profile.get("density_roasted") {
            Some(Value::List(d)) => density_from(d)?,
            _ => Density::default_density(),
        };

        if let Some(v) = profile.get("title") {
            self.title = decoded_default(v, &self.title);
        }
        self.beans = profile.get("beans").map(|v| decoded_default(v, "")).unwrap_or_default();
        self.roastertype = profile.get("roastertype").map(|v| decoded_default(v, "")).unwrap_or_default();
        self.machinesetup = profile.get("machinesetup").map(|v| decoded_default(v, "")).unwrap_or_default();
        self.roastersize = py_max(0.0, profile.get("roastersize").and_then(value_f64).unwrap_or(0.0));
        self.roasterheating = profile
            .get("roasterheating")
            .and_then(value_i64)
            .unwrap_or(0)
            .clamp(0, 3);
        self.operator = profile.get("operator").map(|v| decoded_default(v, "")).unwrap_or_default();
        self.organization = profile.get("organization").map(|v| decoded_default(v, "")).unwrap_or_default();
        self.drumspeed = profile.get("drumspeed").map(|v| decoded_default(v, "")).unwrap_or_default();

        // legacy: beansize in mm mapped to beansize_max in 1/64"; the beansize_max branch below overrides it
        if let Some(bs) = profile.get("beansize").and_then(value_f64) {
            self.beansize_max = (bs * 0.0393701 * 61.0).round_ties_even() as i64;
        }
        self.beansize_min = match profile.get("beansize_min") {
            Some(v) => value_round_i64(v).ok_or(CalcError::InvalidNumber)?.max(0),
            None => 0,
        };
        self.beansize_max = match profile.get("beansize_max") {
            Some(v) => value_round_i64(v).ok_or(CalcError::InvalidNumber)?.max(0),
            None => 0,
        };

        for (key, field) in [
            ("heavyFC", &mut self.heavy_fc),
            ("lowFC", &mut self.low_fc),
            ("lightCut", &mut self.light_cut),
            ("darkCut", &mut self.dark_cut),
            ("drops", &mut self.drops),
            ("oily", &mut self.oily),
            ("uneven", &mut self.uneven),
            ("tipping", &mut self.tipping),
            ("scorching", &mut self.scorching),
            ("divots", &mut self.divots),
        ] {
            if let Some(v) = profile.get(key) {
                *field = v.as_bool().unwrap_or(false);
            }
        }

        if let Some(v) = profile.get("whole_color").and_then(value_f64) {
            self.whole_color = float2float(v, 1);
        }
        if let Some(v) = profile.get("ground_color").and_then(value_f64) {
            self.ground_color = float2float(v, 1);
        }
        if let Some(Value::Str(name)) = profile.get("color_system") {
            if let Some(idx) = COLOR_SYSTEMS.iter().position(|c| c == name) {
                self.color_system_idx = idx;
            }
        }
        if let Some(Value::Str(s)) = profile.get("volumeCalcWeightIn") {
            self.volume_calc_weight_in = s.clone();
        }
        if let Some(Value::Str(s)) = profile.get("volumeCalcWeightOut") {
            self.volume_calc_weight_out = s.clone();
        }

        if let Some(v) = profile.get("roastbatchnr").and_then(value_i64) {
            self.roastbatchnr = v;
        }
        if let Some(v) = profile.get("roastbatchprefix") {
            if let Some(s) = decode_unicode_escape_value(v) {
                self.roastbatchprefix = s;
            }
        }
        if let Some(v) = profile.get("roastbatchpos").and_then(value_i64) {
            self.roastbatchpos = v.max(0);
        }

        self.roastingnotes = profile.get("roastingnotes").map(|v| decoded_default(v, "")).unwrap_or_default();
        self.cuppingnotes = profile.get("cuppingnotes").map(|v| decoded_default(v, "")).unwrap_or_default();

        for (key, field) in [
            ("ambientTemp", &mut self.ambient_temp),
            ("ambient_humidity", &mut self.ambient_humidity),
            ("ambient_pressure", &mut self.ambient_pressure),
            ("moisture_greens", &mut self.moisture_greens),
            ("moisture_roasted", &mut self.moisture_roasted),
            ("greens_temp", &mut self.greens_temp),
        ] {
            if let Some(v) = profile.get(key).and_then(value_f64) {
                *field = v;
            }
        }
        Ok(())
    }

    /// Writes the dialog's fields into a profile dictionary, keeping other keys as they are.
    ///
    /// Strings are written with `encodeLocalStrict`-style escaping and weights, volumes and
    /// densities use the same key layout as `main.py` (`weight`, `volume`, `density`, ...).
    pub fn write_profile(&self, profile: &mut IndexMap<String, Value>) {
        let enc = |s: &str| Value::Str(encode_unicode_escape(s));
        profile.insert("title".into(), enc(&self.title));
        profile.insert("beans".into(), enc(&self.beans));
        profile.insert(
            "weight".into(),
            Value::List(vec![
                Value::Float(self.weight.0),
                Value::Float(self.weight.1),
                enc(&self.weight.2),
            ]),
        );
        profile.insert("end_weight_est".into(), Value::Int(i64::from(self.end_weight_est)));
        profile.insert("defects_weight".into(), Value::Float(self.roasted_defects_weight));
        profile.insert(
            "volume".into(),
            Value::List(vec![
                Value::Float(self.volume.0),
                Value::Float(self.volume.1),
                enc(&self.volume.2),
            ]),
        );
        profile.insert("density".into(), density_to(&self.density));
        profile.insert("density_roasted".into(), density_to(&self.density_roasted));
        profile.insert("roastertype".into(), enc(&self.roastertype));
        profile.insert("roastersize".into(), Value::Float(self.roastersize));
        profile.insert("roasterheating".into(), Value::Int(self.roasterheating));
        profile.insert("machinesetup".into(), enc(&self.machinesetup));
        profile.insert("operator".into(), enc(&self.operator));
        profile.insert("organization".into(), enc(&self.organization));
        profile.insert("drumspeed".into(), Value::Str(self.drumspeed.clone()));
        for (key, v) in [
            ("heavyFC", self.heavy_fc),
            ("lowFC", self.low_fc),
            ("lightCut", self.light_cut),
            ("darkCut", self.dark_cut),
            ("drops", self.drops),
            ("oily", self.oily),
            ("uneven", self.uneven),
            ("tipping", self.tipping),
            ("scorching", self.scorching),
            ("divots", self.divots),
        ] {
            profile.insert(key.into(), Value::Bool(v));
        }
        profile.insert("whole_color".into(), Value::Float(float2float(self.whole_color, 1)));
        profile.insert("ground_color".into(), Value::Float(float2float(self.ground_color, 1)));
        profile.insert("color_system".into(), Value::Str(COLOR_SYSTEMS[self.color_system_idx].to_string()));
        profile.insert("volumeCalcWeightIn".into(), Value::Str(self.volume_calc_weight_in.clone()));
        profile.insert("volumeCalcWeightOut".into(), Value::Str(self.volume_calc_weight_out.clone()));
        profile.insert("roastbatchnr".into(), Value::Int(self.roastbatchnr));
        profile.insert("roastbatchprefix".into(), enc(&self.roastbatchprefix));
        profile.insert("roastbatchpos".into(), Value::Int(self.roastbatchpos));
        profile.insert("beansize_min".into(), Value::Str(self.beansize_min.to_string()));
        profile.insert("beansize_max".into(), Value::Str(self.beansize_max.to_string()));
        profile.insert("roastingnotes".into(), enc(&self.roastingnotes));
        profile.insert("cuppingnotes".into(), enc(&self.cuppingnotes));
        profile.insert("ambientTemp".into(), Value::Float(self.ambient_temp));
        profile.insert("ambient_humidity".into(), Value::Float(self.ambient_humidity));
        profile.insert("ambient_pressure".into(), Value::Float(self.ambient_pressure));
        profile.insert("moisture_greens".into(), Value::Float(self.moisture_greens));
        profile.insert("greens_temp".into(), Value::Float(self.greens_temp));
        profile.insert("moisture_roasted".into(), Value::Float(self.moisture_roasted));
    }

    /// Name of the selected colour system (`qmc.color_systems[idx]`).
    pub fn color_system_name(&self) -> &'static str {
        COLOR_SYSTEMS[self.color_system_idx]
    }
}

/// `decodeLocalStrict` on a value that must be a string (used for the batch prefix).
fn decode_unicode_escape_value(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => decode_unicode_escape(s),
        _ => None,
    }
}

fn density_from(d: &[Value]) -> Result<Density, CalcError> {
    let value = value_f64(&d[0]).ok_or(CalcError::InvalidNumber)?;
    let per = value_f64(&d[2]).ok_or(CalcError::InvalidNumber)?;
    Ok(Density {
        value,
        unit: decoded_default(&d[1], "g"),
        per,
        per_unit: decoded_default(&d[3], "l"),
    })
}

fn density_to(d: &Density) -> Value {
    Value::List(vec![
        Value::Float(d.value),
        Value::Str(encode_unicode_escape(&d.unit)),
        Value::Float(d.per),
        Value::Str(encode_unicode_escape(&d.per_unit)),
    ])
}

/// Values that the dialog needs from the application when it closes (`close_OK`).
#[derive(Debug, Clone, PartialEq)]
pub struct CommitContext {
    /// `qmc.weight[2]` before the dialog closes.
    pub current_weight_unit: String,
    /// `qmc.last_batchsize` (grams).
    pub last_batchsize: f64,
    /// `qmc.roastersize_setup` (kg).
    pub roastersize_setup: f64,
    /// Roasted weight when the dialog opened (`org_weight[1]`).
    pub org_weight_out: f64,
}

impl RoastEdits {
    /// The weight unit combo box text (`g`, `kg`, `lb`, `oz`).
    fn weight_combo_name(&self) -> Result<&'static str, EditError> {
        WEIGHT_UNITS_LOWER.get(self.weight_unit).copied().ok_or(EditError)
    }

    /// The volume unit combo box text.
    fn volume_combo_name(&self) -> Result<&'static str, EditError> {
        VOLUME_UNITS.get(self.volume_unit).copied().ok_or(EditError)
    }

    /// The weight, defects, volume, density and moisture parts of `editGraphDlg.close_OK`.
    ///
    /// Writes the results into `p`. The density recalculation runs first, as in Python, so a
    /// failure there is returned as an error and nothing is written.
    pub fn commit(&mut self, p: &mut RoastProperties, ctx: &mut CommitContext) -> Result<(), EditError> {
        let cur_idx = weight_unit_index(&ctx.current_weight_unit).map_err(|_| EditError)?;
        let mut w0 = caught_zero(&self.weight_in);
        if w0 == 0.0 && ctx.last_batchsize == 0.0 {
            ctx.last_batchsize = convert_weight(ctx.roastersize_setup, 1, 0).map_err(|_| EditError)?;
            w0 = convert_weight(ctx.roastersize_setup, 1, cur_idx as isize).map_err(|_| EditError)?;
        } else {
            ctx.last_batchsize = convert_weight(w0, cur_idx as isize, 0).map_err(|_| EditError)?;
        }
        let mut w1 = caught_zero(&self.weight_out_text());
        let mut w2 = self.weight_combo_name()?.to_string();

        let dw = caught_zero(&self.defects);
        let mut rdw = if self.roasted_defects_mode {
            dw
        } else if w1 == 0.0 {
            w1 = dw;
            0.0
        } else {
            py_min(w1, py_max(0.0, w1 - dw))
        };

        if w2 == "kg" {
            w2 = "Kg".to_string();
            if w0 > 140.0 {
                w0 = 0.0;
            }
        } else if (w2 == "g" && w0 > 140.0 * 1000.0)
            || (w2 == "lb" && w0 > 308.5)
            || (w2 == "oz" && w0 > 4938.0)
        {
            w0 = 0.0;
        }
        w1 = py_min(w0, w1);
        rdw = py_min(rdw, w0);
        p.weight = (w0, w1, w2);
        p.roasted_defects_weight = rdw;
        if ctx.org_weight_out != w1 {
            p.end_weight_est = false;
        }

        self.density_in_editing_finished()?;
        self.density_out_editing_finished()?;
        let v0 = caught_zero(&self.volume_in);
        let v1 = caught_zero(&self.volume_out);
        p.volume = (v0, v1, self.volume_combo_name()?.to_string());
        let d0 = caught_zero(&self.density_in);
        p.density = Density { value: d0, unit: "g".into(), per: 1.0, per_unit: "l".into() };
        let dr0 = caught_zero(&self.density_out);
        p.density_roasted = Density { value: dr0, unit: "g".into(), per: 1.0, per_unit: "l".into() };

        p.moisture_greens = caught_zero(&self.moisture_greens);
        p.moisture_roasted = caught_zero(&self.moisture_roasted);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_round_trip() {
        for s in ["plain", "caf\u{e9}", "tab\there", "back\\slash", "new\nline", "\u{20ac}"] {
            let enc = encode_unicode_escape(s);
            assert_eq!(decode_unicode_escape(&enc).as_deref(), Some(s), "enc={enc}");
        }
        assert_eq!(encode_unicode_escape("caf\u{e9}"), "caf\\xe9");
        assert_eq!(encode_unicode_escape("\u{20ac}"), "\\u20ac");
    }

    #[test]
    fn clamp_beansize_matches_python() {
        assert_eq!(clamp_beansize("12"), 12);
        assert_eq!(clamp_beansize("45"), 30);
        assert_eq!(clamp_beansize("-3"), 0);
        assert_eq!(clamp_beansize("12.5"), 0);
        assert_eq!(clamp_beansize(""), 0);
    }
}

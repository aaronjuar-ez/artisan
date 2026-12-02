//! One profile in the comparison: loading (`RoastProfile.__init__`) and the
//! smoothing / RoR / event recomputation (`RoastProfile.recompute`).

use crate::colors::{gray_of, tab10_colors as _};
use crate::format::{fmt_g, py_at};
use crate::settings::CompareSettings;
use artisan_pyliteral::{float_repr, Value};
use artisan_profile::Profile;
use artisan_signal::{compute_deltas, smooth_list, DeltaParams, SmoothParams, Window};
use artisan_units::{
    events_internal_to_external_value, fill_gaps, float2float, float2str, from_c_to_f_strict,
    from_f_to_c_strict,
};

/// A main-event marker (`events1`, `events2`, `events_timex` in Python).
/// `None` fields mean the event is not drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MainEvent {
    pub time: Option<f64>,
    pub et: Option<f64>,
    pub bt: Option<f64>,
}

/// Metadata shown in the profile tooltip (`RoastProfile.metadata`), already formatted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    /// `"<ISO date>, <HH:mm>"`. The time part is empty when the profile has none.
    pub roast_date: Option<String>,
    pub roast_of_the_day: Option<String>,
    pub weight: Option<String>,
    pub beans: Option<String>,
    /// Raw green moisture percentage, formatted in the tooltip.
    pub moisture_greens: Option<f64>,
    pub ambient_temp: Option<String>,
    pub ambient_humidity: Option<String>,
    pub ambient_pressure: Option<String>,
    pub weight_loss: Option<String>,
    pub ground_color: Option<String>,
    pub auc: Option<String>,
    pub roasting_notes: Option<String>,
    pub cupping_notes: Option<String>,
}

/// A loaded profile with its derived curves. Curves are indexed like `timex`;
/// `None` is a gap (Python `None`), and `Some(NaN)` is a NaN value.
#[derive(Debug, Clone, PartialEq)]
pub struct RoastProfile {
    pub filepath: String,
    pub title: String,
    pub label: String,
    pub color: [f64; 4],
    pub gray: [f64; 4],
    /// Shown on the chart (`visible`).
    pub visible: bool,
    /// Placed on the time axis by the last realign (`aligned`).
    pub aligned: bool,
    /// Drawn in colour rather than gray (`active`).
    pub active: bool,
    /// Seconds subtracted from the raw time axis when drawing (`timeoffset`).
    pub timeoffset: f64,
    pub min_time: f64,
    pub max_time: f64,
    pub max_delta_et: f64,
    pub max_delta_bt: f64,
    /// Raw indices of the visible range (`startTimeIdx`, `endTimeIdx`).
    pub start_time_idx: i64,
    pub end_time_idx: i64,
    /// Event indices into `timex`: CHARGE (-1 if unset), then DRY, FCs, FCe, SCs, SCe, DROP, COOL.
    pub timeindex: [i64; 8],
    pub timex: Vec<f64>,
    /// Temperatures after the mode conversion and gap filling.
    pub temp1: Vec<f64>,
    pub temp2: Vec<f64>,
    /// Ambient temperature in the common mode (`ambientTemp`).
    pub ambient_temp: f64,
    pub metadata: Metadata,
    /// Turning point, seconds since CHARGE (`computed.TP_time`).
    pub tp: f64,
    pub stemp1: Vec<Option<f64>>,
    pub stemp2: Vec<Option<f64>>,
    pub delta1: Vec<Option<f64>>,
    pub delta2: Vec<Option<f64>>,
    pub events: Vec<MainEvent>,
    /// Special-event step lines for types 0..3 (`E1`..`E4`), as `(time, value)`.
    pub special_events: [Vec<(f64, f64)>; 4],
    pub specialevents: Option<Vec<i64>>,
    pub specialeventstype: Option<Vec<i64>>,
    pub specialeventsvalue: Option<Vec<f64>>,
}

/// Gap-fill limit used when loading (`fill_gaps` default).
const FILL_GAPS_MAX: usize = 3;

impl RoastProfile {
    /// Loads a profile for the comparison and recomputes its derived curves.
    pub fn new(profile: &Profile, filepath: &str, color: [f64; 4], s: &CompareSettings) -> Self {
        let mut timex = profile.timex();
        let mut temp1 = profile.temp1();
        let mut temp2 = profile.temp2();
        if s.interpolate_drops {
            temp1 = fill_gaps(&temp1, FILL_GAPS_MAX);
            temp2 = fill_gaps(&temp2, FILL_GAPS_MAX);
        }
        let timeindex = profile.timeindex();
        let mode = profile.str_field("mode").map(str::to_string).unwrap_or_else(|| s.mode.to_string());
        let mut ambient_temp = profile.f64_field("ambientTemp").unwrap_or(if mode == "C" { 20.0 } else { 68.0 });
        if s.mode == 'C' && mode == "F" {
            temp1 = temp1.iter().map(|&t| from_f_to_c_strict(t)).collect();
            temp2 = temp2.iter().map(|&t| from_f_to_c_strict(t)).collect();
            ambient_temp = from_f_to_c_strict(ambient_temp);
        } else if s.mode == 'F' && mode == "C" {
            temp1 = temp1.iter().map(|&t| from_c_to_f_strict(t)).collect();
            temp2 = temp2.iter().map(|&t| from_c_to_f_strict(t)).collect();
            ambient_temp = from_c_to_f_strict(ambient_temp);
        }
        timex.shrink_to_fit();

        let tp = profile
            .get("computed")
            .and_then(|c| c.get("TP_time"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);

        let mut rp = Self {
            filepath: filepath.to_string(),
            title: profile.title().to_string(),
            label: String::new(),
            color,
            gray: gray_of(color),
            visible: true,
            aligned: true,
            active: true,
            timeoffset: 0.0,
            min_time: 0.0,
            max_time: 0.0,
            max_delta_et: 1.0,
            max_delta_bt: 1.0,
            start_time_idx: 0,
            end_time_idx: 0,
            timeindex,
            timex,
            temp1,
            temp2,
            ambient_temp,
            metadata: Metadata::default(),
            tp,
            stemp1: Vec::new(),
            stemp2: Vec::new(),
            delta1: Vec::new(),
            delta2: Vec::new(),
            events: Vec::new(),
            special_events: Default::default(),
            specialevents: profile.get("specialevents").and_then(Value::as_i64_vec),
            specialeventstype: profile.get("specialeventstype").and_then(Value::as_i64_vec),
            specialeventsvalue: profile.get("specialeventsvalue").and_then(Value::as_f64_vec),
        };
        rp.label = batch_label(profile);
        rp.metadata = build_metadata(profile, rp.ambient_temp, s);
        rp.recompute(s);
        rp
    }

    /// Recomputes smoothed curves, RoR, cut ranges, maxima and event markers.
    pub fn recompute(&mut self, s: &CompareSettings) {
        let n = self.timex.len();
        let lin = linear_axis(&self.timex);
        let timex = &self.timex;
        let smooth = |b: &[f64], window_len: usize| -> Vec<f64> {
            let p = SmoothParams {
                window_len,
                window: Window::Hanning,
                decay_smoothing: !s.optimal_smoothing,
                a_lin: lin.as_deref(),
                medfilt_factor: s.median_filter_factor,
                filter_dropouts: s.filter_drop_outs,
                ..SmoothParams::default()
            };
            smooth_list(timex, b, &p, true)
        };
        let sm1 = smooth(&self.temp1, s.curve_filter);
        let sm2 = smooth(&self.temp2, s.curve_filter);

        let ti0 = self.timeindex[0];
        let ti6 = self.timeindex[6];
        let (delta1, delta2) = if s.compare_bbp && !s.compare_roast {
            (vec![None; n], vec![None; n])
        } else {
            // RoR uses a window twice as wide as the curve smoothing.
            let cf = s.curve_filter * 2;
            let t1: Vec<Option<f64>> = smooth(&self.temp1, cf).into_iter().map(Some).collect();
            let t2: Vec<Option<f64>> = smooth(&self.temp2, cf).into_iter().map(Some).collect();
            let ror_start: i64 = if ti0 > -1 { (ti0 + 10).min(n as i64 - 1) } else { -1 };
            let roast_start = if ror_start > -1 { ror_start as usize } else { 0 };
            let roast_end = if ti6 > 0 { ti6 as usize } else { usize::MAX };
            let limits = s.ror_limit_flag.then(|| {
                ((-s.max_ror_limit).max(s.ror_limit_m), s.max_ror_limit.min(s.ror_limit))
            });
            let params = |ds: usize, filter: usize| DeltaParams {
                ds: ds.max(1),
                optimal_smoothing: s.optimal_smoothing,
                timex_lin: lin.as_deref(),
                delta_filter: filter,
                roast: roast_start..=roast_end,
                polyfit_ror: s.polyfit_ror,
                medfilt_factor: s.median_filter_factor_ror,
                filter_dropouts: s.filter_drop_outs && !s.flag_on,
                ror_limits: limits,
                replace_error_values: true,
            };
            let d1 = compute_deltas(timex, &t1, &params(s.delta_et_samples, s.delta_et_filter), None);
            let d2 = compute_deltas(timex, &t2, &params(s.delta_bt_samples, s.delta_bt_filter), None);
            (d1, d2)
        };
        self.delta1 = delta1;
        self.delta2 = delta2;

        self.start_time_idx = if ti0 != -1 { ti0 } else { 0 };
        self.end_time_idx = if ti6 != 0 { ti6 } else { n as i64 - 1 };
        let (start, end) = (self.start_time_idx, self.end_time_idx);
        let cut = |i: usize| {
            let i = i as i64;
            (!s.compare_bbp && i < start) || (!s.compare_roast && i > start) || i > end
        };
        self.stemp1 = sm1.iter().enumerate().map(|(i, &v)| (!cut(i)).then_some(v)).collect();
        self.stemp2 = sm2.iter().enumerate().map(|(i, &v)| (!cut(i)).then_some(v)).collect();

        self.max_delta_et = max_delta(&self.delta1);
        self.max_delta_bt = max_delta(&self.delta2);

        self.compute_main_events();
        self.compute_special_events(s);
    }

    /// Main event markers (Python: the loop over `timeindex[:-1]`).
    ///
    /// Quirk kept from Python: the first marker appended is the first event whose
    /// index is not -1, so the list is not positional by event type.
    fn compute_main_events(&mut self) {
        self.events.clear();
        if self.timex.is_empty() {
            return;
        }
        for ti in self.timeindex[..7].iter().copied() {
            if ti < 0 {
                continue;
            }
            let idx = ti as usize;
            let Some(&t) = self.timex.get(idx) else { continue };
            let et = self.stemp1.get(idx).copied().flatten();
            let bt = self.stemp2.get(idx).copied().flatten();
            if (self.events.is_empty() && ti != -1) || ti > 0 {
                self.events.push(MainEvent { time: Some(t), et, bt });
            } else {
                self.events.push(MainEvent { time: None, et: None, bt: None });
            }
        }
    }

    /// Special-event step lines (Python: the `specialevents` block of `recompute`).
    fn compute_special_events(&mut self, s: &CompareSettings) {
        self.special_events = Default::default();
        let (Some(evs), Some(types), Some(vals)) =
            (&self.specialevents, &self.specialeventstype, &self.specialeventsvalue)
        else {
            return;
        };
        let (top, bot) = if s.clamp_events {
            (100.0, 0.0)
        } else {
            (s.step100_temp.unwrap_or(s.phase0), s.ylimit_min)
        };
        let offset = bot;
        let factor = (top - bot) / 100.0;
        let ti0 = self.timeindex[0];
        let ti6 = self.timeindex[6];
        let mut last: [Option<f64>; 4] = [None; 4];
        let mut out: [Vec<(f64, f64)>; 4] = Default::default();
        for (i, &e) in evs.iter().enumerate() {
            let (Some(etime), Some(&etype), Some(&raw)) =
                (py_at(&self.timex, e), types.get(i), vals.get(i))
            else {
                continue;
            };
            let evalue = events_internal_to_external_value(Some(raw)) as f64 * factor + offset;
            let valid = (0..4).contains(&etype);
            if !s.compare_bbp && ti0 != -1 && e < ti0 && valid {
                last[etype as usize] = Some(evalue);
            }
            let in_range = (s.compare_roast
                && (s.compare_bbp || ti0 == -1 || e >= ti0)
                && (ti6 == 0 || e <= ti6))
                || (!s.compare_roast && s.compare_bbp && (ti0 == -1 || e <= ti0));
            if in_range && valid {
                let k = etype as usize;
                if let Some(prev) = last[k] {
                    if prev != evalue {
                        if let Some(t) = py_at(&self.timex, ti0) {
                            out[k].push((t, prev));
                        }
                        last[k] = None;
                    }
                }
                out[k].push((etime, evalue));
            }
        }
        if !self.timex.is_empty() {
            let end_idx = if !s.compare_roast && s.compare_bbp {
                if ti0 == -1 { -1 } else { ti0 }
            } else if ti6 == 0 {
                -1
            } else {
                ti6
            };
            if let Some(end) = py_at(&self.timex, end_idx) {
                for lane in out.iter_mut() {
                    if let Some(&(_, v)) = lane.last() {
                        lane.push((end, v));
                    }
                }
            }
        }
        self.special_events = out;
    }

    /// Time of the first reading (`firstTime`).
    pub fn first_time(&self) -> f64 {
        self.timex.first().copied().unwrap_or(0.0)
    }

    /// Time of the visible start (`startTime`).
    pub fn start_time(&self) -> f64 {
        py_at(&self.timex, self.start_time_idx).unwrap_or(0.0)
    }

    /// Time of the visible end (`endTime`).
    pub fn end_time(&self) -> f64 {
        py_at(&self.timex, self.end_time_idx)
            .unwrap_or_else(|| self.timex.last().copied().unwrap_or(0.0))
    }
}

/// `numpy.linspace(first, last, n)` for the smoothing time axis, or `None` for fewer than two readings.
fn linear_axis(timex: &[f64]) -> Option<Vec<f64>> {
    let n = timex.len();
    if n <= 1 {
        return None;
    }
    let (start, stop) = (timex[0], timex[n - 1]);
    let step = (stop - start) / (n - 1) as f64;
    let mut out: Vec<f64> = (0..n).map(|i| i as f64 * step + start).collect();
    out[n - 1] = stop;
    Some(out)
}

/// Python `max(filter(None, deltas))`, with `1.0` when nothing is left.
fn max_delta(deltas: &[Option<f64>]) -> f64 {
    let mut values = deltas.iter().flatten().copied().filter(|v| *v != 0.0);
    let Some(mut best) = values.next() else { return 1.0 };
    for v in values {
        if v > best {
            best = v;
        }
    }
    best
}

fn batch_label(profile: &Profile) -> String {
    let nr = profile.f64_field("roastbatchnr").unwrap_or(0.0);
    if nr == 0.0 {
        return String::new();
    }
    let Some(prefix) = profile.str_field("roastbatchprefix") else { return String::new() };
    let digits = (nr.trunc() as i64).to_string();
    let digits: String = digits.chars().take(10).collect();
    format!("{prefix}{digits}")
}

fn build_metadata(profile: &Profile, ambient: f64, s: &CompareSettings) -> Metadata {
    let mut m = Metadata::default();
    if let Some(iso) = profile.str_field("roastisodate") {
        // The time is parsed from the first five characters, otherwise left empty (Qt null time).
        let time = profile
            .str_field("roasttime")
            .filter(|t| t.len() >= 5 && t.chars().take(5).all(|c| c.is_ascii_digit() || c == ':'))
            .map(|t| t[..5].to_string())
            .unwrap_or_default();
        m.roast_date = Some(format!("{iso}, {time}"));
    }
    if let Some(pos) = profile.get("roastbatchpos").and_then(Value::as_i64) {
        let suffix = if !s.english_locale {
            ""
        } else {
            match if matches!(pos % 100, 11..=13) { 0 } else { pos % 10 } {
                1 => "st",
                2 => "nd",
                3 => "rd",
                _ => "th",
            }
        };
        let prefix = if s.english_locale { "" } else { "#" };
        m.roast_of_the_day = Some(format!("{prefix}{pos}{suffix} Roast of the Day"));
    }
    if let Some(w) = profile.get("weight").and_then(Value::as_seq) {
        let weight0 = w.first().and_then(Value::as_f64).unwrap_or(0.0);
        let loss = w.get(1).and_then(Value::as_f64).unwrap_or(0.0);
        if weight0 != 0.0 {
            if let Some(unit) = w.get(2).and_then(Value::as_str) {
                let value = if unit != "g" { float2float(weight0, 1) } else { weight0 };
                let repr = float_repr(value);
                let trimmed = repr.trim_end_matches('0').trim_end_matches('.');
                m.weight = Some(format!("{trimmed}{unit}"));
                if loss != 0.0 {
                    if let Some(wl) = profile.get("computed").and_then(|c| c.get("weight_loss")).and_then(Value::as_f64) {
                        m.weight_loss = Some(format!("-{}%", fmt_g(wl)));
                    }
                }
            }
        }
    }
    if let Some(b) = profile.str_field("beans") {
        m.beans = Some(b.to_string());
    }
    if let Some(mg) = profile.f64_field("moisture_greens").filter(|v| *v != 0.0) {
        m.moisture_greens = Some(mg);
    }
    if profile.get("ambientTemp").is_some() && ambient != 0.0 {
        m.ambient_temp = Some(format!("{}{}", fmt_g(float2float(ambient, 1)), s.mode));
    }
    if let Some(h) = profile.f64_field("ambient_humidity").filter(|v| *v != 0.0) {
        m.ambient_humidity = Some(format!("{}%", fmt_g(float2float(h, 1))));
    }
    if let Some(p) = profile.f64_field("ambient_pressure").filter(|v| *v != 0.0) {
        m.ambient_pressure = Some(format!("{}hPa", fmt_g(float2float(p, 1))));
    }
    if let Some(g) = profile.f64_field("ground_color").filter(|v| *v != 0.0) {
        m.ground_color = Some(format!("#{}", float2str(g)));
    }
    if let Some(auc) = profile.get("computed").and_then(|c| c.get("AUC")) {
        let value = match (auc.as_i64(), auc.as_f64()) {
            (Some(i), _) => Some(i.to_string()),
            (None, Some(f)) if f != 0.0 => Some(float_repr(f)),
            _ => None,
        };
        if let Some(v) = value.filter(|_| auc.as_f64() != Some(0.0)) {
            m.auc = Some(format!("{v}C*min"));
        }
    }
    if let Some(n) = profile.str_field("roastingnotes") {
        m.roasting_notes = Some(n.to_string());
    }
    if let Some(n) = profile.str_field("cuppingnotes") {
        m.cupping_notes = Some(n.to_string());
    }
    m
}

fn max_delta_placeholder() {}

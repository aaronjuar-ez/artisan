//! Profile keys for the software PID, as in `artisanlib/main.py`
//! (`loadPIDFromProfile`, `loadRampSoakFromProfile` and the profile writer).
//!
//! Loading follows the Python loader: a key that is absent leaves the current value
//! in place, and `pidKp1`..`pidKd2` fall back to the base gains. Two deliberate
//! differences: the setpoint weights are loaded (Python writes them but does not read
//! them back), and every table row is kept, not padded to eight.

use crate::controller::{PidController, PidSettings, RampSoakRow, MAX_SEGMENTS};
use artisan_profile::Profile;
use artisan_pyliteral::Value;

impl PidController {
    /// Reads the PID settings and ramp/soak table from `profile`. Keys that are absent
    /// keep their current value. Manual SV, SV range and sampling settings are not in
    /// profiles and are not touched.
    pub fn load_profile(&mut self, profile: &Profile) {
        let settings = read_settings(profile, self.settings());
        self.set_settings(settings);
    }

    /// Writes the PID settings and ramp/soak table into `profile`, replacing those keys.
    pub fn save_profile(&self, profile: &mut Profile) {
        write_settings(self.settings(), profile);
    }
}

/// Builds the settings that `profile` describes, starting from `base`.
fn read_settings(p: &Profile, base: &PidSettings) -> PidSettings {
    let mut s = base.clone();
    if let Some(label) = p.str_field("svLabel") {
        s.label = label.to_owned();
    }
    s.rows = read_rows(p, &base.rows);

    if let Some(v) = p.f64_field("pidKp") {
        s.gains.kp = v;
    }
    if let Some(v) = p.f64_field("pidKi") {
        s.gains.ki = v;
    }
    if let Some(v) = p.f64_field("pidKd") {
        s.gains.kd = v;
    }
    s.set1 = read_set(p, "1", s.gains);
    s.set2 = read_set(p, "2", s.gains);

    if let Some(v) = p.f64_field("pidSchedule0") {
        s.schedule.points[0] = v;
    }
    if let Some(v) = p.f64_field("pidSchedule1") {
        s.schedule.points[1] = v;
    }
    if let Some(v) = p.f64_field("pidSchedule2") {
        s.schedule.points[2] = v;
    }
    if let Some(v) = p.get("gain_scheduling").and_then(Value::as_bool) {
        s.schedule.enabled = v;
    }
    if let Some(v) = p.get("gain_scheduling_on_SV").and_then(Value::as_bool) {
        s.schedule.on_setpoint = v;
    }
    if let Some(v) = p.get("gain_scheduling_quadratic").and_then(Value::as_bool) {
        s.schedule.quadratic = v;
    }

    if let Some(v) = p.f64_field("pidPsetpointWeight") {
        s.p_weight = v;
    }
    if let Some(v) = p.f64_field("pidDsetpointWeight") {
        s.d_weight = v;
    }
    if let Some(v) = p.get("pidSource").and_then(Value::as_i64) {
        s.source = u32::try_from(v.max(1)).unwrap_or(u32::MAX);
    }
    if let Some(v) = p.get("svLookahead").and_then(Value::as_i64) {
        s.lookahead = u32::try_from(v.max(0)).unwrap_or(u32::MAX);
    }
    s
}

/// Reads gain set `n` (`pidKp{n}`, `pidKi{n}`, `pidKd{n}`), defaulting to `base`.
fn read_set(p: &Profile, n: &str, base: artisan_pid::Gains) -> artisan_pid::Gains {
    artisan_pid::Gains {
        kp: p.f64_field(&format!("pidKp{n}")).unwrap_or(base.kp),
        ki: p.f64_field(&format!("pidKi{n}")).unwrap_or(base.ki),
        kd: p.f64_field(&format!("pidKd{n}")).unwrap_or(base.kd),
    }
}

/// Reads the parallel ramp/soak lists. The table gets as many rows as the longest
/// list present, capped at [`MAX_SEGMENTS`]. A row takes a field from a list that is
/// present, and otherwise keeps its value from `base`.
fn read_rows(p: &Profile, base: &[RampSoakRow]) -> Vec<RampSoakRow> {
    let svs = p.get("svValues").and_then(Value::as_f64_vec);
    let ramps = p.get("svRamps").and_then(|v| v.as_i64_vec());
    let soaks = p.get("svSoaks").and_then(|v| v.as_i64_vec());
    let actions = p.get("svActions").and_then(|v| v.as_i64_vec());
    let beeps = p.get("svBeeps").and_then(|v| v.as_seq()?.iter().map(Value::as_bool).collect::<Option<Vec<bool>>>());
    let descriptions = p.get("svDescriptions").and_then(Value::as_str_vec);

    let longest = [
        svs.as_ref().map(Vec::len),
        ramps.as_ref().map(Vec::len),
        soaks.as_ref().map(Vec::len),
        actions.as_ref().map(Vec::len),
        beeps.as_ref().map(Vec::len),
        descriptions.as_ref().map(Vec::len),
    ]
    .into_iter()
    .flatten()
    .max();
    let Some(n) = longest else {
        return base.to_vec();
    };
    let n = n.min(MAX_SEGMENTS);

    (0..n)
        .map(|i| {
            let mut row = base.get(i).cloned().unwrap_or_default();
            if let Some(v) = svs.as_ref().and_then(|l| l.get(i)) {
                row.sv = *v;
            }
            if let Some(v) = ramps.as_ref().and_then(|l| l.get(i)) {
                row.ramp = u32::try_from((*v).max(0)).unwrap_or(u32::MAX);
            }
            if let Some(v) = soaks.as_ref().and_then(|l| l.get(i)) {
                row.soak = u32::try_from((*v).max(0)).unwrap_or(u32::MAX);
            }
            if let Some(v) = actions.as_ref().and_then(|l| l.get(i)) {
                row.action = i32::try_from(*v).unwrap_or(-1);
            }
            if let Some(v) = beeps.as_ref().and_then(|l| l.get(i)) {
                row.beep = *v;
            }
            if let Some(v) = descriptions.as_ref().and_then(|l| l.get(i)) {
                row.description = v.clone();
            }
            row
        })
        .collect()
}

/// Writes `s` into the profile keys.
fn write_settings(s: &PidSettings, p: &mut Profile) {
    let list = |items: Vec<Value>| Value::List(items);
    p.set("svLabel", Value::Str(s.label.clone()));
    p.set("svValues", list(s.rows.iter().map(|r| Value::Int(r.sv.round() as i64)).collect()));
    p.set("svRamps", list(s.rows.iter().map(|r| Value::Int(i64::from(r.ramp))).collect()));
    p.set("svSoaks", list(s.rows.iter().map(|r| Value::Int(i64::from(r.soak))).collect()));
    p.set("svActions", list(s.rows.iter().map(|r| Value::Int(i64::from(r.action))).collect()));
    p.set("svBeeps", list(s.rows.iter().map(|r| Value::Bool(r.beep)).collect()));
    p.set("svDescriptions", list(s.rows.iter().map(|r| Value::Str(r.description.clone())).collect()));

    p.set("pidKp", Value::Float(s.gains.kp));
    p.set("pidKi", Value::Float(s.gains.ki));
    p.set("pidKd", Value::Float(s.gains.kd));
    p.set("pidKp1", Value::Float(s.set1.kp));
    p.set("pidKi1", Value::Float(s.set1.ki));
    p.set("pidKd1", Value::Float(s.set1.kd));
    p.set("pidKp2", Value::Float(s.set2.kp));
    p.set("pidKi2", Value::Float(s.set2.ki));
    p.set("pidKd2", Value::Float(s.set2.kd));
    p.set("pidSchedule0", Value::Float(s.schedule.points[0]));
    p.set("pidSchedule1", Value::Float(s.schedule.points[1]));
    p.set("pidSchedule2", Value::Float(s.schedule.points[2]));
    p.set("gain_scheduling", Value::Bool(s.schedule.enabled));
    p.set("gain_scheduling_on_SV", Value::Bool(s.schedule.on_setpoint));
    p.set("gain_scheduling_quadratic", Value::Bool(s.schedule.quadratic));

    p.set("pidPsetpointWeight", Value::Float(s.p_weight));
    p.set("pidDsetpointWeight", Value::Float(s.d_weight));
    p.set("pidSource", Value::Int(i64::from(s.source)));
    p.set("svLookahead", Value::Int(i64::from(s.lookahead)));
}

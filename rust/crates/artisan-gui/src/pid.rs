//! Glue between the software PID and the GUI that needs no egui: the readout text, the messages
//! for controller events, and the PID settings as the preferences store them.

use artisan_pid::{GainSchedule, Gains, RampSoakEvent};
use artisan_ui_pid::{PidEvent, PidSettings, RampSoakRow};
use serde_json::{json, Value};

use crate::format::{reading, EMPTY};

/// Shown once when the PID is on and the device cannot take its output.
pub const UNSUPPORTED: &str = "PID output not supported for this device";

/// The readout line for a PID that is on: its setpoint and duty.
pub fn status_line(sv: f64, duty: Option<f64>, unit: &str) -> String {
    let duty = duty.map_or_else(|| EMPTY.to_owned(), |d| format!("{} %", reading(Some(d), 1)));
    format!("PID SV {} {unit}   duty {duty}", reading(Some(sv), 1))
}

/// The message for a controller event, as the readout strip shows it.
pub fn message(event: PidEvent) -> String {
    match event {
        PidEvent::On => "PID on".to_owned(),
        PidEvent::Off => "PID off".to_owned(),
        PidEvent::ModeChanged(mode) => format!("SV mode: {}", mode.label()),
        PidEvent::RampSoak(event) => ramp_soak_message(event),
    }
}

/// The message for a ramp/soak transition, after the wording of `pid_control.py`.
fn ramp_soak_message(event: RampSoakEvent) -> String {
    match event {
        RampSoakEvent::RampStarted { segment, sv, duration } => {
            format!("Ramp {segment}: in {duration} s to SV {}", reading(Some(sv), 0))
        }
        RampSoakEvent::SoakStarted { segment, sv, duration } => {
            format!("Soak {segment}: for {duration} s at SV {}", reading(Some(sv), 0))
        }
        RampSoakEvent::SegmentPassed { index } => format!("Ramp/soak segment {} passed", index + 1),
        RampSoakEvent::Finished => "Ramp/soak finished".to_owned(),
    }
}

/// The settings as a JSON object. Every field is kept, including those that profiles do not carry
/// (manual SV, SV range, duty limits and sampling interval).
pub fn settings_to_json(s: &PidSettings) -> String {
    let rows: Vec<Value> = s
        .rows
        .iter()
        .map(|r| {
            json!({
                "sv": r.sv,
                "ramp": r.ramp,
                "soak": r.soak,
                "action": r.action,
                "beep": r.beep,
                "description": r.description,
            })
        })
        .collect();
    json!({
        "gains": gains_json(s.gains),
        "set1": gains_json(s.set1),
        "set2": gains_json(s.set2),
        "schedule": {
            "enabled": s.schedule.enabled,
            "on_setpoint": s.schedule.on_setpoint,
            "quadratic": s.schedule.quadratic,
            "points": s.schedule.points,
        },
        "p_weight": s.p_weight,
        "d_weight": s.d_weight,
        "source": s.source,
        "lookahead": s.lookahead,
        "duty_min": s.duty_min,
        "duty_max": s.duty_max,
        "duty_steps": s.duty_steps,
        "sampling_interval": s.sampling_interval,
        "sv_min": s.sv_min,
        "sv_max": s.sv_max,
        "manual_sv": s.manual_sv,
        "sv_smoothing": s.sv_smoothing,
        "label": s.label,
        "rows": rows,
        "derivative_limit": s.derivative_limit,
        "integral_limit_factor": s.integral_limit_factor,
        "integral_windup_prevention": s.integral_windup_prevention,
        "rs_sets": artisan_ui_pid::rs_sets_to_json(s),
    })
    .to_string()
}

fn gains_json(g: Gains) -> Value {
    json!({ "kp": g.kp, "ki": g.ki, "kd": g.kd })
}

/// Reads settings written by [`settings_to_json`]. Missing or unreadable fields keep the value in
/// `base`, so an empty or damaged preference gives `base`.
pub fn settings_from_json(text: &str, base: &PidSettings) -> PidSettings {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return base.clone();
    };
    let mut s = base.clone();
    s.gains = gains(&v, "gains", s.gains);
    s.set1 = gains(&v, "set1", s.set1);
    s.set2 = gains(&v, "set2", s.set2);
    if let Some(sched) = v.get("schedule") {
        let mut schedule: GainSchedule = s.schedule;
        schedule.enabled = flag(sched, "enabled", schedule.enabled);
        schedule.on_setpoint = flag(sched, "on_setpoint", schedule.on_setpoint);
        schedule.quadratic = flag(sched, "quadratic", schedule.quadratic);
        if let Some(points) = sched.get("points").and_then(Value::as_array) {
            for (slot, point) in schedule.points.iter_mut().zip(points) {
                *slot = point.as_f64().unwrap_or(*slot);
            }
        }
        s.schedule = schedule;
    }
    s.p_weight = num(&v, "p_weight", s.p_weight);
    s.d_weight = num(&v, "d_weight", s.d_weight);
    s.source = uint(&v, "source", s.source);
    s.lookahead = uint(&v, "lookahead", s.lookahead);
    s.duty_min = num(&v, "duty_min", s.duty_min);
    s.duty_max = num(&v, "duty_max", s.duty_max);
    s.duty_steps = num(&v, "duty_steps", s.duty_steps);
    s.sampling_interval = num(&v, "sampling_interval", s.sampling_interval);
    s.sv_min = num(&v, "sv_min", s.sv_min);
    s.sv_max = num(&v, "sv_max", s.sv_max);
    s.manual_sv = num(&v, "manual_sv", s.manual_sv);
    s.sv_smoothing = uint(&v, "sv_smoothing", s.sv_smoothing as u32) as usize;
    if let Some(label) = v.get("label").and_then(Value::as_str) {
        s.label = label.to_owned();
    }
    if let Some(rows) = v.get("rows").and_then(Value::as_array) {
        s.rows = rows.iter().map(row).collect();
    }
    s.derivative_limit = num(&v, "derivative_limit", s.derivative_limit);
    s.integral_limit_factor = num(&v, "integral_limit_factor", s.integral_limit_factor);
    s.integral_windup_prevention = flag(&v, "integral_windup_prevention", s.integral_windup_prevention);
    artisan_ui_pid::apply_rs_sets_json(&mut s, v.get("rs_sets").unwrap_or(&Value::Null));
    s
}

fn row(v: &Value) -> RampSoakRow {
    let d = RampSoakRow::default();
    RampSoakRow {
        sv: num(v, "sv", d.sv),
        ramp: uint(v, "ramp", d.ramp),
        soak: uint(v, "soak", d.soak),
        action: v.get("action").and_then(Value::as_i64).map_or(d.action, |a| i32::try_from(a).unwrap_or(-1)),
        beep: flag(v, "beep", d.beep),
        description: v.get("description").and_then(Value::as_str).unwrap_or_default().to_owned(),
    }
}

fn gains(v: &Value, key: &str, base: Gains) -> Gains {
    match v.get(key) {
        Some(g) => Gains {
            kp: num(g, "kp", base.kp),
            ki: num(g, "ki", base.ki),
            kd: num(g, "kd", base.kd),
        },
        None => base,
    }
}

fn num(v: &Value, key: &str, default: f64) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(default)
}

fn uint(v: &Value, key: &str, default: u32) -> u32 {
    v.get(key).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(default)
}

fn flag(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// A background event's Fuji command (`FujiPID.replay` in pid_control.py).
#[derive(Debug, Clone, PartialEq)]
pub enum FujiReplay {
    /// `SETSV::<value>`: set the Fuji setpoint.
    SetSv(f64),
    /// `SETRS::...`: rewrite the Fuji's own ramp/soak segments.
    SetRs,
    /// Any other command; Python ignores it.
    Other,
}

/// Reads a `::` command. `None` when SETSV has no number (Python raises and logs).
pub fn fuji_replay(command: &str) -> Option<FujiReplay> {
    let mut parts = command.split("::");
    match parts.next() {
        Some("SETSV") => parts.next()?.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(FujiReplay::SetSv),
        Some("SETRS") => Some(FujiReplay::SetRs),
        _ => Some(FujiReplay::Other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_ui_pid::{SvMode, MAX_SEGMENTS};

    #[test]
    fn settings_survive_a_json_round_trip() {
        let mut s = PidSettings::for_mode('F');
        s.label = "Set \"A\", with commas".into();
        s.manual_sv = 365.5;
        s.lookahead = 25;
        s.duty_min = 5.0;
        s.duty_max = 80.0;
        s.sv_smoothing = 3;
        s.schedule.enabled = true;
        s.schedule.points = [100.0, 150.0, 200.0];
        s.set1.kp = 3.5;
        s.rows = vec![
            RampSoakRow { sv: 120.0, ramp: 240, soak: 60, action: 4, beep: true, description: "Drying, slowly".into() },
            RampSoakRow { sv: 180.0, ..RampSoakRow::default() },
        ];
        s.rs_sets[1].label = "Light".into();
        s.rs_sets[1].rows[0].sv = 205.0;
        let back = settings_from_json(&settings_to_json(&s), &PidSettings::for_mode('C'));
        assert_eq!(back, s);
    }

    #[test]
    fn damaged_or_empty_text_gives_the_base() {
        let base = PidSettings::for_mode('C');
        assert_eq!(settings_from_json("", &base), base);
        assert_eq!(settings_from_json("{not json", &base), base);
        assert_eq!(settings_from_json("{}", &base), base);
    }

    #[test]
    fn rows_are_read_back_as_written() {
        let mut s = PidSettings::for_mode('C');
        s.rows = (0..MAX_SEGMENTS).map(|i| RampSoakRow { sv: i as f64, ..RampSoakRow::default() }).collect();
        let back = settings_from_json(&settings_to_json(&s), &s);
        assert_eq!(back.rows.len(), MAX_SEGMENTS);
        assert_eq!(back.rows[7].sv, 7.0);
    }

    #[test]
    fn status_line_shows_sv_and_duty() {
        assert_eq!(status_line(150.0, Some(42.26), "\u{00b0}C"), "PID SV 150.0 \u{00b0}C   duty 42.3 %");
        assert_eq!(status_line(150.0, None, "\u{00b0}C"), format!("PID SV 150.0 \u{00b0}C   duty {EMPTY}"));
    }

    #[test]
    fn controller_events_read_as_messages() {
        assert_eq!(message(PidEvent::On), "PID on");
        assert_eq!(message(PidEvent::Off), "PID off");
        assert_eq!(message(PidEvent::ModeChanged(SvMode::Background)), "SV mode: Background");
        assert_eq!(
            message(PidEvent::RampSoak(RampSoakEvent::RampStarted { segment: 2, sv: 160.0, duration: 300 })),
            "Ramp 2: in 300 s to SV 160"
        );
        assert_eq!(
            message(PidEvent::RampSoak(RampSoakEvent::SegmentPassed { index: 0 })),
            "Ramp/soak segment 1 passed"
        );
    }

    #[test]
    fn fuji_replay_reads_setsv_and_setrs() {
        assert_eq!(fuji_replay("SETSV::560.3"), Some(FujiReplay::SetSv(560.3)));
        assert_eq!(fuji_replay("SETSV::abc"), None);
        assert_eq!(fuji_replay("SETSV"), None);
        assert_eq!(fuji_replay("SETRS::440.2::2::0"), Some(FujiReplay::SetRs));
        assert_eq!(fuji_replay("::SETSV::1"), Some(FujiReplay::Other));
    }
}

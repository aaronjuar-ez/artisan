//! Replays the CHARGE timer and TP mark scenarios of `fixtures/timer_reference.json` through the
//! `Recorder` API and compares them with Python's results.
//!
//! The fixture is made by `gen_timer_reference.py` (`python3 -I gen_timer_reference.py <repo root>
//! <out.json>`), which runs `fireChargeTimer`, `markCharge`, `updateLCDtime`, `markTPTrigger` and
//! `markTP` from `src/artisanlib/canvas.py` unchanged. Each scenario is a list of operations. The
//! Rust side maps them as follows: `start` is START, `sample` is one reading at `t` seconds, `fire`
//! moves the clock to `t` and polls the CHARGE timer, `charge` is a manual CHARGE press, `stop` is
//! STOP, `mark_tp` sets the TP mark option and `trigger` is the external TP trigger.

use std::time::Duration;

use artisan_devices::{Device, DeviceError, ManualClock, Sample};
use artisan_recorder::{Recorder, RecorderEvent, RecorderSettings, TempMode};
use serde_json::{json, Value as Json};

const TOL: f64 = 1e-12;

fn fixture() -> Json {
    serde_json::from_str(include_str!("fixtures/timer_reference.json")).expect("fixture parses")
}

struct NoDevice;

impl Device for NoDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
    fn read(&mut self) -> Result<Sample, DeviceError> {
        Err(DeviceError::NotConnected)
    }
    fn disconnect(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
}

/// The `[ "set", index ]` / `[ "undone" ]` form the fixture uses for a change of `timeindex[0]`.
fn event_json(ev: Option<&RecorderEvent>) -> Json {
    match ev {
        Some(RecorderEvent::Set { event, index, .. }) if *event == artisan_profile::RoastEvent::Charge => {
            json!(["set", index])
        }
        Some(RecorderEvent::Undone { event }) if *event == artisan_profile::RoastEvent::Charge => {
            json!(["undone"])
        }
        Some(other) => panic!("unexpected event {other:?}"),
        None => Json::Null,
    }
}

/// Settings of the charge scenarios: the timer on with the period from the fixture, and every
/// other automatic detection off, as in the Python harness (which runs no sampler).
fn charge_settings(period: i64) -> RecorderSettings {
    let mut s = RecorderSettings::new(TempMode::C, 1.0);
    s.auto_charge = false;
    s.auto_drop = false;
    s.auto_dry = false;
    s.auto_fcs = false;
    s.charge_timer = true;
    s.charge_timer_period = period;
    s
}

/// Runs one CHARGE timer scenario. The period is the one the fire steps are placed at (3 s).
fn run_charge(steps: &[Json]) -> Vec<Json> {
    let clock = ManualClock::new();
    let base = Duration::from_secs(100);
    clock.set(base);
    let mut rec = Recorder::new(Box::new(NoDevice), Box::new(clock.clone()), charge_settings(3));
    let at = |t: f64| base + Duration::from_secs_f64(t);
    let mut out = Vec::new();
    for st in steps {
        let op = st["op"].as_str().unwrap();
        let before = rec.timeindex()[0];
        let mut events: Vec<RecorderEvent> = Vec::new();
        match op {
            "start" => rec.start_recording().unwrap(),
            "sample" => {
                let t = st["t"].as_f64().unwrap();
                let bt = st.get("bt").and_then(Json::as_f64);
                clock.set(at(t));
                let tick = rec.push_sample(t, bt, bt, &[]);
                assert!(tick.events.is_empty(), "no automatic event besides the timer");
            }
            "fire" => {
                clock.set(at(st["t"].as_f64().unwrap()));
                events = rec.poll_charge_timer();
            }
            "charge" => events.extend(rec.mark_charge()),
            "stop" => events.extend(rec.stop_recording()),
            other => panic!("unknown op {other}"),
        }
        let after = rec.timeindex()[0];
        // the fixture's event is derived from timeindex[0] (as Python has no event); the Rust
        // event must agree with that derivation and with the stored index
        let derived = if before == -1 && after > -1 {
            json!(["set", after])
        } else if before > -1 && after == -1 {
            json!(["undone"])
        } else {
            Json::Null
        };
        let reported = match events.as_slice() {
            [] => Json::Null,
            [ev] => event_json(Some(ev)),
            many => panic!("more than one event: {many:?}"),
        };
        assert_eq!(reported, derived, "event reported for op {op}");
        out.push(json!({ "ti0": after, "event": derived }));
    }
    out
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOL
}

#[test]
fn charge_fire_scenarios_match_python() {
    let f = fixture();
    for (name, case) in f["charge_fire"].as_object().unwrap() {
        let steps = case["steps"].as_array().unwrap();
        let got = run_charge(steps);
        let want = case["expect"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{name}: step count");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            assert_eq!(g["ti0"], w["ti0"], "{name} step {i}: timeindex[0]");
            assert_eq!(g["event"], w["event"], "{name} step {i}: event");
        }
    }
}

#[test]
fn countdown_matches_python_update_lcd_time() {
    let f = fixture();
    for (name, case) in f["countdown"].as_object().unwrap() {
        let period = case["period"].as_i64().unwrap();
        let flag = case["flag"].as_bool().unwrap();
        let clock = ManualClock::new();
        let base = Duration::from_secs(100);
        clock.set(base);
        let mut s = RecorderSettings::new(TempMode::C, 1.0);
        s.charge_timer = flag;
        s.charge_timer_period = period;
        let mut rec = Recorder::new(Box::new(NoDevice), Box::new(clock.clone()), s);
        rec.start_recording().unwrap();
        let tx = case["tx"].as_array().unwrap();
        let want = case["expect"].as_array().unwrap();
        for (i, (t, w)) in tx.iter().zip(want).enumerate() {
            let t = t.as_f64().unwrap();
            clock.set(base + Duration::from_secs_f64(t));
            // Python shows `ts`: the countdown when the timer gives one, else the plain time tx
            let shown = rec.charge_timer_remaining().unwrap_or(t);
            let expected = w.as_f64().unwrap();
            assert!(
                approx(shown, expected),
                "{name} tx={t} (#{i}): shown {shown}, Python {expected}"
            );
        }
    }
}

/// Runs one TP scenario and returns, after each trigger, the TP index and whether the mark was
/// drawn (`TurningPoint` returned).
fn run_tp(steps: &[Json]) -> Vec<Json> {
    let clock = ManualClock::new();
    let base = Duration::from_secs(100);
    clock.set(base);
    let mut s = RecorderSettings::new(TempMode::C, 1.0);
    s.auto_charge = false;
    s.auto_drop = false;
    s.auto_dry = false;
    s.auto_fcs = false;
    let mut rec = Recorder::new(Box::new(NoDevice), Box::new(clock.clone()), s);
    let mut out = Vec::new();
    let mut t = 0.0;
    for st in steps {
        match st["op"].as_str().unwrap() {
            "start" => rec.start_recording().unwrap(),
            "sample" => {
                t += 1.0;
                let bt = st.get("bt").and_then(Json::as_f64);
                clock.set(base + Duration::from_secs_f64(t));
                rec.push_sample(t, bt, bt, &[]);
            }
            "charge" => {
                rec.mark_charge();
            }
            "stop" => {
                rec.stop_recording();
            }
            "mark_tp" => {
                let mut s = rec.settings().clone();
                s.mark_tp = st["on"].as_bool().unwrap();
                rec.set_settings(s);
            }
            "trigger" => {
                let drawn = matches!(rec.trigger_tp(), Some(RecorderEvent::TurningPoint { .. }));
                out.push(json!({ "tp": rec.tp_index(), "annotated": drawn }));
            }
            other => panic!("unknown op {other}"),
        }
    }
    out
}

#[test]
fn tp_trigger_scenarios_match_python() {
    let f = fixture();
    for (name, case) in f["tp_trigger"].as_object().unwrap() {
        let steps = case["steps"].as_array().unwrap();
        let got = run_tp(steps);
        let want = case["expect"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{name}: trigger count");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            assert_eq!(g, w, "{name} trigger #{i}");
        }
    }
}

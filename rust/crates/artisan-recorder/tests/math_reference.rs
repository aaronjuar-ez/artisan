//! Symbolic math of the recorder against Artisan's own Python code.
//!
//! `fixtures/math_reference.json` holds the series that `canvas.py`'s `sample_processing` gives on
//! `src/test/data/profile1.json` for six formula setups: no formulas, an ET offset, a virtual extra
//! device `Y1-Y2` with a BT `Y2[-1]` smoothing and ΔBT, bad formulas with a ramp device, chained
//! formulas with the drop-duplicates filter, and a virtual device next to a ramp device under the
//! same filter. `fixtures/make_math_reference.py` regenerates it
//! (`python3 -I make_math_reference.py <repo root> <out.json>`, Python 3 with numpy).
//!
//! Each sample is pushed through [`Recorder::push_sample`] with the same readings. Delta values are
//! compared as they are pushed, and ET, BT and the extra channels as final arrays (the input
//! filters repair earlier readings). Everything is compared to 1e-9. Dropouts are -1 on the Python
//! side.

use artisan_devices::simulator::{SimulatorDevice, SimulatorProfile};
use artisan_devices::{ChannelPair, ManualClock};
use artisan_profile::Profile;
use artisan_recorder::{
    ExtraDeviceMath, MathFormula, ParseError, Recorder, RecorderSettings, TempMode,
};
use serde_json::Value;

const TOL: f64 = 1e-9;

fn profile() -> Profile {
    let path = format!("{}/../../../src/test/data/profile1.json", env!("CARGO_MANIFEST_DIR"));
    Profile::load(path).expect("profile1.json loads")
}

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/math_reference.json")).expect("fixture parses")
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("{key} is a string"))
}

/// The settings the Python run used: the RecorderSettings defaults for C at 1 s, with the automatic
/// events off (the reference compares the series only).
fn settings_for(sc: &Value) -> RecorderSettings {
    let st = &sc["settings"];
    let mut s = RecorderSettings::new(TempMode::C, 1.0);
    s.auto_charge = false;
    s.auto_drop = false;
    s.auto_dry = false;
    s.auto_fcs = false;
    s.min_max_limits = st["min_max"].as_bool().unwrap();
    s.drop_spikes = st["drop_spikes"].as_bool().unwrap();
    s.drop_duplicates = st["drop_duplicates"].as_bool().unwrap();
    s.et_function = MathFormula::new(text(st, "et_function"));
    s.bt_function = MathFormula::new(text(st, "bt_function"));
    s.delta_et_function = MathFormula::new(text(st, "delta_et_function"));
    s.delta_bt_function = MathFormula::new(text(st, "delta_bt_function"));
    s.extra_math = sc["extra_devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| ExtraDeviceMath {
            virtual_device: d["readings"] == "virtual",
            expression1: MathFormula::new(text(d, "expression1")),
            expression2: MathFormula::new(text(d, "expression2")),
        })
        .collect();
    s
}

/// The readings the Python run fed in: `comm.virtual()` returns 1.0 on both channels; a ramp device
/// reads 50 + 0.02 k and 80 - 0.01 k at sample k.
fn extra_reading(kind: &str, k: usize) -> ChannelPair {
    if kind == "virtual" {
        ChannelPair { first: Some(1.0), second: Some(1.0) }
    } else {
        ChannelPair {
            first: Some(50.0 + 0.02 * k as f64),
            second: Some(80.0 - 0.01 * k as f64),
        }
    }
}

fn recorder(settings: RecorderSettings) -> Recorder {
    let p = profile();
    let sim = SimulatorProfile {
        timex: p.timex(),
        temp1: p.temp1(),
        temp2: p.temp2(),
        ..Default::default()
    };
    let clock = ManualClock::new();
    let device = SimulatorDevice::new(&sim, Box::new(clock.clone()), 1.0).unwrap();
    let mut rec = Recorder::new(Box::new(device), Box::new(clock.clone()), settings);
    rec.start_recording().unwrap();
    rec
}

fn close(what: &str, k: usize, got: f64, want: f64) {
    assert!(
        (got - want).abs() <= TOL,
        "{what}[{k}]: rust {got} vs python {want} (diff {})",
        got - want
    );
}

/// True while the Python reference has only dropouts (-1) in the channel up to sample `k`.
fn no_reading_yet(channel: &Value, k: usize) -> bool {
    channel.as_array().unwrap()[..=k].iter().all(|v| v.as_f64() == Some(-1.0))
}

fn check_scenario(sc: &Value) {
    let name = text(sc, "name");
    let p = profile();
    let (timex, temp1, temp2) = (p.timex(), p.temp1(), p.temp2());
    let expect = &sc["expect"];
    let kinds: Vec<String> = sc["extra_devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| text(d, "readings").to_string())
        .collect();

    let mut rec = recorder(settings_for(sc));
    for k in 0..timex.len() {
        let extras: Vec<ChannelPair> = kinds.iter().map(|kind| extra_reading(kind, k)).collect();
        let out = rec.push_sample(timex[k], Some(temp1[k]), Some(temp2[k]), &extras);

        // A delta is appended once, so it is compared as the sample is pushed.
        for (label, raw, got, want) in [
            ("delta_et", "et", out.delta_et, &expect["delta_et"][k]),
            ("delta_bt", "bt", out.delta_bt, &expect["delta_bt"][k]),
        ] {
            match (got, want.as_f64()) {
                (None, None) => {}
                (Some(g), Some(w)) => close(&format!("{name}: {label}"), k, g, w),
                // Documented in PORTING_NOTES: Python plots a seeded 0.0 for a channel with no
                // reading yet, and the recorder reports None until the channel has one.
                (None, Some(w)) if w == 0.0 && no_reading_yet(&expect[raw], k) => {}
                (g, w) => panic!("{name}: {label}[{k}]: rust {g:?} vs python {w:?}"),
            }
        }
    }

    // Readings are repaired in place by the input filters, so they are compared as final arrays.
    let finals = |label: &str, got: &[f64], want: &Value| {
        let want = want.as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{name}: {label} length");
        for (k, (g, w)) in got.iter().zip(want).enumerate() {
            close(&format!("{name}: {label}"), k, *g, w.as_f64().unwrap());
        }
    };
    finals("et", rec.et_readings(), &expect["et"]);
    finals("bt", rec.bt_readings(), &expect["bt"]);
    for j in 0..kinds.len() {
        let (c1, c2) = rec.extra_readings(j).expect("extra device");
        finals(&format!("extra1[{j}]"), c1, &expect["extra1"][j]);
        finals(&format!("extra2[{j}]"), c2, &expect["extra2"][j]);
    }
}

#[test]
fn every_scenario_matches_python_sample_processing() {
    let fx = fixture();
    let scenarios = fx["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 6);
    for sc in scenarios {
        check_scenario(sc);
    }
}

#[test]
fn bad_formula_is_reported_and_gives_minus_one() {
    let fx = fixture();
    let bad = fx["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|sc| sc["name"] == "bad_formulas_and_ramp_device")
        .unwrap();
    let settings = settings_for(bad);
    let errors: Vec<String> = settings.formula_errors().into_iter().map(|(k, _)| k).collect();
    assert_eq!(errors, vec!["ETfunction".to_string()], "only the syntax error is reported");
    assert!(matches!(settings.et_function.error(), Some(ParseError::Syntax(_))));
    assert!(settings.bt_function.error().is_none(), "unknown names parse and fail at evaluation");

    // the ET formula is broken, so every ET reading is a dropout, as in Python
    let p = profile();
    let mut rec = recorder(settings);
    let out = rec.push_sample(p.timex()[0], Some(p.temp1()[0]), Some(p.temp2()[0]), &[]);
    assert_eq!(out.et, None);
}

#[test]
fn blank_formulas_are_not_evaluated() {
    let mut s = RecorderSettings::new(TempMode::C, 1.0);
    s.et_function = MathFormula::new("   ");
    s.extra_math = vec![ExtraDeviceMath::default()];
    assert!(s.et_function.is_blank());
    assert!(s.formula_errors().is_empty());
    let p = profile();
    let mut rec = recorder(s);
    let out = rec.push_sample(p.timex()[0], Some(p.temp1()[0]), Some(p.temp2()[0]), &[ChannelPair {
        first: Some(7.0),
        second: Some(8.0),
    }]);
    assert_eq!(out.et, Some(p.temp1()[0]));
    assert_eq!(out.extra, vec![(Some(7.0), Some(8.0))]);
}

#[test]
fn to_profile_saves_formula_keys() {
    let mut s = RecorderSettings::new(TempMode::C, 1.0);
    s.et_function = MathFormula::new("Y1 + 0.5");
    s.delta_bt_function = MathFormula::new("R2*0.9");
    s.extra_math = vec![ExtraDeviceMath {
        virtual_device: true,
        expression1: MathFormula::new("Y1-Y2"),
        expression2: MathFormula::default(),
    }];
    let mut rec = recorder(s);
    let p = profile();
    rec.push_sample(p.timex()[0], Some(p.temp1()[0]), Some(p.temp2()[0]), &[ChannelPair {
        first: Some(1.0),
        second: Some(1.0),
    }]);
    let profile = rec.to_profile();
    assert_eq!(profile.str_field("ETfunction"), Some("Y1 + 0.5"));
    assert_eq!(profile.str_field("BTfunction"), Some(""));
    assert_eq!(profile.str_field("DeltaETfunction"), Some(""));
    assert_eq!(profile.str_field("DeltaBTfunction"), Some("R2*0.9"));
    let list = |key: &str| -> Vec<String> {
        match profile.get(key) {
            Some(artisan_pyliteral::Value::List(items)) => {
                items.iter().map(|v| v.as_str().unwrap().to_string()).collect()
            }
            other => panic!("{key}: {other:?}"),
        }
    };
    assert_eq!(list("extramathexpression1"), vec!["Y1-Y2".to_string()]);
    assert_eq!(list("extramathexpression2"), vec![String::new()]);
}

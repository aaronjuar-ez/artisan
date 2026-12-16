//! Offline recompute of the virtual extra devices against Artisan's own `calcVirtualdevices`.
//!
//! `fixtures/virtual_reference.json` holds, for eleven scenarios on `src/test/data/profile1.alog`, the
//! inputs (device codes, formulas and stored-curve overrides) and the curves that Python's
//! `ApplicationWindow.calcVirtualdevices(update=True)` leaves behind. The fixture is made by
//! `gen_virtual_reference.py` (`python3 -I gen_virtual_reference.py <repo root> <out.json>`). Curves are
//! compared to 1e-9, `None` matches `None`, and the return flag and the abort flag must match too.

use artisan_pyliteral::Value;
use artisan_profile::Profile;
use artisan_recorder::{recompute_virtual_devices, VirtualDeviceSettings};
use serde_json::Value as Json;

const TOL: f64 = 1e-9;

fn profile() -> Profile {
    let path = format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"));
    Profile::load(path).expect("profile1.alog loads")
}

fn fixture() -> Json {
    serde_json::from_str(include_str!("fixtures/virtual_reference.json")).expect("fixture parses")
}

fn str_list(v: &Json) -> Value {
    Value::List(v.as_array().unwrap().iter().map(|s| Value::Str(s.as_str().unwrap().to_owned())).collect())
}

fn int_list(v: &Json) -> Value {
    Value::List(v.as_array().unwrap().iter().map(|n| Value::Int(n.as_i64().unwrap())).collect())
}

/// Applies a scenario's overrides to the loaded profile, as the Python harness does to its copy.
fn apply(p: &mut Profile, sc: &Json) {
    p.set("extradevices", int_list(&sc["extradevices"]));
    p.set("extramathexpression1", str_list(&sc["expression1"]));
    p.set("extramathexpression2", str_list(&sc["expression2"]));
    for i in sc["dropouts_at"].as_array().unwrap() {
        let i = i.as_u64().unwrap() as usize;
        for key in ["temp1", "temp2"] {
            let mut seq = p.get(key).and_then(Value::as_seq).expect("stored list").to_vec();
            seq[i] = Value::Float(-1.0);
            p.set(key, Value::List(seq));
        }
    }
    for i in sc["empty_timex"].as_array().unwrap() {
        let i = i.as_u64().unwrap() as usize;
        for key in ["extratimex", "extratemp1", "extratemp2"] {
            let mut seq = p.get(key).and_then(Value::as_seq).expect("stored list").to_vec();
            seq[i] = Value::List(Vec::new());
            p.set(key, Value::List(seq));
        }
    }
}

fn settings(fx: &Json) -> VirtualDeviceSettings {
    let s = &fx["settings"];
    let ph = s["phases"].as_array().unwrap();
    VirtualDeviceSettings {
        phases: [ph[0].as_i64().unwrap(), ph[1].as_i64().unwrap(), ph[2].as_i64().unwrap(), ph[3].as_i64().unwrap()],
        auto_dry: s["auto_dry"].as_bool().unwrap(),
    }
}

fn compare_curve(what: &str, got: &[Option<f64>], want: &Json) {
    let want = want.as_array().unwrap();
    assert_eq!(got.len(), want.len(), "{what}: length");
    for (k, (g, w)) in got.iter().zip(want).enumerate() {
        match (g, w.as_f64()) {
            (None, None) => {}
            (Some(g), Some(w)) => assert!((g - w).abs() <= TOL, "{what}[{k}]: rust {g} vs python {w}"),
            (g, w) => panic!("{what}[{k}]: rust {g:?} vs python {w:?}"),
        }
    }
}

#[test]
fn recompute_matches_calc_virtualdevices() {
    let fx = fixture();
    let st = settings(&fx);
    let base = profile();
    let timex = base.timex();
    let scenarios = fx["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 11);
    for sc in scenarios {
        let name = sc["name"].as_str().unwrap();
        let mut p = base.clone();
        apply(&mut p, sc);
        let out = recompute_virtual_devices(&p, &st);
        let want = &sc["expect"];
        assert_eq!(out.changed, want["changed"].as_bool().unwrap(), "{name}: changed");
        assert_eq!(out.aborted_at.is_some(), want["aborted"].as_bool().unwrap(), "{name}: aborted");

        let want_devices = want["devices"].as_array().unwrap();
        assert_eq!(out.devices.len(), want_devices.len(), "{name}: device count");
        for (got, want) in out.devices.iter().zip(want_devices) {
            let what = format!("{name} device {}", got.index);
            assert_eq!(got.index as u64, want["index"].as_u64().unwrap(), "{what}: index");
            assert_eq!(got.timex == timex, want["timex_is_profile"].as_bool().unwrap(), "{what}: time array");
            compare_curve(&format!("{what} temp1"), &got.temp1, &want["temp1"]);
            compare_curve(&format!("{what} temp2"), &got.temp2, &want["temp2"]);
        }
    }
}

#[test]
fn unchanged_profile_reports_no_change() {
    // With the stored formulas blanked, the loop changes nothing and returns False.
    let base = profile();
    let mut p = base.clone();
    p.set("extramathexpression1", Value::List(vec![Value::Str(String::new()); 6]));
    p.set("extramathexpression2", Value::List(vec![Value::Str(String::new()); 6]));
    let out = recompute_virtual_devices(&p, &VirtualDeviceSettings::default());
    assert!(!out.changed);
    assert_eq!(out.aborted_at, None);
    // device 1 is the only virtual device, and it keeps its stored curves
    assert_eq!(out.devices.len(), 1);
    let stored: Vec<Option<f64>> = base
        .get("extratemp1")
        .and_then(Value::as_seq)
        .and_then(|seq| seq[1].as_seq())
        .expect("stored curve")
        .iter()
        .map(Value::as_f64)
        .collect();
    assert_eq!(out.devices[0].temp1, stored);
}

/// `eval_math_expression_RT` on the stored profile, as computeDeltas applies the delta formulas.
/// Python binds only `x` to the raw delta: `R1`/`R2` read the canvas's last live RoR (0 here)
/// and shifted names read from the last sample, so most cases do not depend on the value.
#[test]
fn profile_math_matches_eval_math_expression_rt() {
    let fx = fixture();
    let math = artisan_recorder::ProfileMath::new(&profile(), &settings(&fx));
    let cases = fx["rt_cases"].as_array().expect("rt_cases");
    assert!(cases.len() >= 100);
    for c in cases {
        let formula = artisan_recorder::MathFormula::new(c["formula"].as_str().unwrap().to_owned());
        let got = math.eval_rt(&formula, c["t"].as_f64().unwrap(), c["name"].as_str().unwrap(), c["value"].as_f64().unwrap());
        let want = c["expect"].as_f64().expect("Python returned a number");
        assert!((got - want).abs() <= TOL, "{c}: got {got}");
    }
}

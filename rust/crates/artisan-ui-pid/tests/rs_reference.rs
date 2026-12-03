//! `pidRS(...)` and the stored ramp/soak sets, checked against Python's own results.
//!
//! `fixtures/rs_reference.json` is made by `gen_rs_reference.py`, which runs
//! `PIDcontrol.setRSpattern`, `PIDcontrol.findRSset` and the `pidRS` branch of main.py unchanged.
//! Each case gives the stored sets and the active table before the command, the device, the
//! argument, whether Python echoed the command and the active table after it.

use artisan_ui_pid::{PidController, PidRsOutcome, PidSettings, RampSoakRow, RsSet, RS_SETS};
use serde_json::Value;

fn floats(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}

fn ints(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect()
}

/// The rows of a table: `sv`, `ramp` and so on as lists, read into [`RampSoakRow`]s.
fn rows(t: &Value) -> Vec<RampSoakRow> {
    let svs = floats(&t["values"]);
    let ramps = ints(&t["ramps"]);
    let soaks = ints(&t["soaks"]);
    let actions = ints(&t["actions"]);
    let beeps = t["beeps"].as_array().unwrap();
    let descriptions = t["descriptions"].as_array().unwrap();
    (0..svs.len())
        .map(|i| RampSoakRow {
            sv: svs[i],
            ramp: ramps[i] as u32,
            soak: soaks[i] as u32,
            action: actions[i] as i32,
            beep: beeps[i].as_bool().unwrap(),
            description: descriptions[i].as_str().unwrap().to_owned(),
        })
        .collect()
}

fn settings_for(config: &Value) -> PidSettings {
    let mut s = PidSettings::for_mode('C');
    let sets = config["sets"].as_array().unwrap();
    assert_eq!(sets.len(), RS_SETS);
    for (slot, set) in s.rs_sets.iter_mut().zip(sets) {
        *slot = RsSet { label: set["label"].as_str().unwrap().to_owned(), rows: rows(set) };
    }
    let active = &config["active"];
    s.label = active["label"].as_str().unwrap().to_owned();
    s.rows = rows(active);
    s
}

#[test]
fn pid_rs_matches_python() {
    let fx: Value = serde_json::from_str(include_str!("fixtures/rs_reference.json")).unwrap();
    let configs = fx["configs"].as_array().unwrap();
    let cases = fx["cases"].as_array().unwrap();
    assert_eq!(cases.len(), configs.len() * 3 * 30, "one case per config, device and argument");
    let mut loaded = 0;
    for case in cases {
        let name = case["config"].as_str().unwrap();
        let config = configs.iter().find(|c| c["name"] == name).unwrap();
        let device = case["device"].as_i64().unwrap();
        let arg = case["arg"].as_str().unwrap();
        // main.py: devices 0 and 26 ignore numbers.
        let numbers_apply = device != 0 && device != 26;

        let mut ctl = PidController::new(settings_for(config));
        let outcome = ctl.pid_rs_command(arg, numbers_apply);
        let want_echo = case["echo"].as_bool().unwrap();
        let ctx = format!("config {name}, device {device}, pidRS({arg})");
        assert_eq!(outcome.echoes(), want_echo, "echo: {ctx}");
        if matches!(outcome, PidRsOutcome::Loaded(_)) {
            loaded += 1;
        }

        let active = &case["active"];
        assert_eq!(ctl.settings().label, active["label"].as_str().unwrap(), "label: {ctx}");
        assert_eq!(ctl.settings().rows, rows(active), "rows: {ctx}");
    }
    assert!(loaded >= 50, "the fixture should exercise loading, got {loaded}");
}

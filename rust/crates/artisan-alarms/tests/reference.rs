//! Replays cases generated from Artisan's Python alarm loop and compares every decision.
//!
//! `tests/reference/alarm_reference.json` is produced by `tests/reference/gen_alarm_reference.py`,
//! which runs the `for i, aflag in enumerate(self.alarmflag)` block of `canvas.py` itself. Each
//! case is a set of alarms and a sequence of ticks. For each tick the test checks which alarms
//! fire (number, beep, action, text), the `alarmstate` afterwards, and whether Python aborted.

use artisan_alarms::{Alarm, AlarmEngine, AlarmSet, Condition, Source, Tick, TimeRef};
use serde_json::Value;

const FIXTURE: &str = include_str!("reference/alarm_reference.json");

fn i64_of(v: &Value) -> i64 {
    v.as_i64().expect("integer")
}

fn f64_of(v: &Value) -> f64 {
    v.as_f64().expect("number")
}

fn f64s(v: &Value) -> Vec<f64> {
    v.as_array().expect("array").iter().map(f64_of).collect()
}

fn opt_f64s(v: &Value) -> Vec<Option<f64>> {
    v.as_array()
        .expect("array")
        .iter()
        .map(|x| if x.is_null() { None } else { Some(f64_of(x)) })
        .collect()
}

fn alarm_from_json(a: &Value) -> Alarm {
    Alarm {
        enabled: i64_of(&a["flag"]) != 0,
        guard: i64_of(&a["guard"]),
        negguard: i64_of(&a["negguard"]),
        time: TimeRef::from_raw(i64_of(&a["time"])),
        offset: i64_of(&a["offset"]),
        condition: Condition::from_raw(i64_of(&a["cond"])),
        source: Source::from_raw(i64_of(&a["source"])),
        temperature: f64_of(&a["temp"]),
        action: i64_of(&a["action"]),
        beep: i64_of(&a["beep"]) != 0,
        description: a["string"].as_str().expect("string").to_owned(),
    }
}

#[test]
fn engine_matches_python_alarm_loop() {
    let doc: Value = serde_json::from_str(FIXTURE).expect("fixture is valid JSON");
    let cases = doc["cases"].as_array().expect("cases");
    let mut ticks_checked = 0_usize;
    let mut fired_checked = 0_usize;
    let mut aborts_checked = 0_usize;

    for (ci, case) in cases.iter().enumerate() {
        let alarms: Vec<Alarm> = case["alarms"]
            .as_array()
            .expect("alarms")
            .iter()
            .map(alarm_from_json)
            .collect();
        let set = AlarmSet {
            label: String::new(),
            alarms: alarms.clone(),
        };
        let mut engine = AlarmEngine::new(set);
        let initial: Vec<i64> = case["initial_states"]
            .as_array()
            .expect("initial_states")
            .iter()
            .map(i64_of)
            .collect();
        assert!(
            engine.set_states(&initial),
            "case {ci}: initial state length"
        );

        for (ti, (tick_json, expected)) in case["ticks"]
            .as_array()
            .expect("ticks")
            .iter()
            .zip(case["expected"].as_array().expect("expected"))
            .enumerate()
        {
            let timeindex_vec: Vec<i64> = tick_json["timeindex"]
                .as_array()
                .expect("timeindex")
                .iter()
                .map(i64_of)
                .collect();
            let timeindex: [i64; 8] = timeindex_vec.try_into().expect("8 timeindex slots");
            let timex = f64s(&tick_json["timex"]);
            let et = f64s(&tick_json["et"]);
            let bt = f64s(&tick_json["bt"]);
            let delta_et = opt_f64s(&tick_json["delta_et"]);
            let delta_bt = opt_f64s(&tick_json["delta_bt"]);
            let extra1: Vec<Vec<f64>> = tick_json["extra1"]
                .as_array()
                .expect("extra1")
                .iter()
                .map(f64s)
                .collect();
            let extra2: Vec<Vec<f64>> = tick_json["extra2"]
                .as_array()
                .expect("extra2")
                .iter()
                .map(f64s)
                .collect();
            let tp_index = if tick_json["tp"].is_null() {
                None
            } else {
                Some(i64_of(&tick_json["tp"]))
            };
            let tick = Tick {
                // Python: self.timeclock.elapsed() / 1000.
                now: f64_of(&tick_json["elapsed_ms"]) / 1000.0,
                flag_start: tick_json["flag_start"].as_bool().expect("flag_start"),
                timeindex,
                tp_index,
                timex: &timex,
                record_len: usize::try_from(i64_of(&tick_json["record_len"])).expect("record_len"),
                et: &et,
                bt: &bt,
                delta_et: &delta_et,
                delta_bt: &delta_bt,
                extra1: &extra1,
                extra2: &extra2,
            };

            let outcome = engine.evaluate(&tick);
            let label = format!("case {ci} tick {ti}");

            let got: Vec<(usize, bool, i64, String)> = outcome
                .fired
                .iter()
                .map(|f| {
                    (
                        f.number,
                        f.beep,
                        engine.alarms().alarms[f.index].action,
                        engine.alarms().alarms[f.index].description.clone(),
                    )
                })
                .collect();
            let want: Vec<(usize, bool, i64, String)> = expected["fired"]
                .as_array()
                .expect("fired")
                .iter()
                .map(|f| {
                    (
                        usize::try_from(i64_of(&f["number"])).expect("number"),
                        f["beep"].as_bool().expect("beep"),
                        i64_of(&f["action"]),
                        f["string"].as_str().expect("string").to_owned(),
                    )
                })
                .collect();
            assert_eq!(got, want, "{label}: fired alarms differ");
            assert_eq!(
                outcome.error.is_some(),
                expected["aborted"].as_bool().expect("aborted"),
                "{label}: abort differs"
            );
            let want_states: Vec<i64> = expected["states"]
                .as_array()
                .expect("states")
                .iter()
                .map(i64_of)
                .collect();
            assert_eq!(
                engine.states(),
                want_states.as_slice(),
                "{label}: alarmstate differs"
            );

            ticks_checked += 1;
            fired_checked += want.len();
            aborts_checked += usize::from(outcome.error.is_some());
        }
    }

    // Guard against the fixture quietly becoming trivial.
    assert!(ticks_checked > 1000, "only {ticks_checked} ticks checked");
    assert!(fired_checked > 100, "only {fired_checked} firings checked");
    assert!(
        aborts_checked > 10,
        "only {aborts_checked} aborted ticks checked"
    );
}

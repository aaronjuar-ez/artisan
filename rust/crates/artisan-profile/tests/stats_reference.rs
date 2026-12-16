//! The roast statistics text checked against Artisan's own code.
//!
//! `tests/fixtures/stats_reference.json` is written by `tests/gen_stats_reference.py`, which runs
//! `writestatistics` and `statsSummary` from `src/artisanlib/canvas.py` on `profile1.alog` and on
//! modified copies. The modifications are listed in the fixture and applied here. Strings must
//! match exactly and numbers to 1e-9.

use artisan_profile::stats::{phase_bar, summary_text, Row, StatsOptions, SummaryStat};
use artisan_profile::Profile;
use artisan_pyliteral::Value;
use serde_json::Value as Json;

const TOL: f64 = 1e-9;

fn data(name: &str) -> String {
    format!(
        "{}/../../../src/test/data/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn fixture() -> Json {
    let path = format!("{}/tests/fixtures/stats_reference.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn f64_of(v: &Json) -> f64 {
    v.as_f64().expect("number in fixture")
}

fn assert_near(what: &str, ours: f64, python: f64) {
    assert!(
        (ours - python).abs() <= TOL,
        "{what}: rust {ours} != python {python}"
    );
}

/// Applies a case's profile edits (mode, timeindex overrides, greens_temp), as the harness does.
fn edited_profile(case: &Json) -> Profile {
    let mut p = Profile::load(data("profile1.alog")).expect("profile1.alog loads");
    if let Some(mode) = case.get("mode").and_then(Json::as_str) {
        p.set("mode", Value::Str(mode.to_owned()));
    }
    if let Some(over) = case.get("timeindex").and_then(Json::as_object) {
        let mut ti = p.timeindex();
        for (k, v) in over {
            let i: usize = k.parse().expect("timeindex key");
            ti[i] = v.as_i64().expect("timeindex value");
        }
        p.set(
            "timeindex",
            Value::List(ti.iter().map(|&x| Value::Int(x)).collect()),
        );
    }
    if let Some(g) = case.get("greens_temp").and_then(Json::as_f64) {
        p.set("greens_temp", Value::Float(g));
    }
    p
}

fn options(case: &Json) -> StatsOptions {
    let flags: Vec<i64> = case["flags"]
        .as_array()
        .expect("flags")
        .iter()
        .map(|v| v.as_i64().expect("flag"))
        .collect();
    StatsOptions {
        phase_labels: flags[0] != 0,
        ror: flags[4] != 0,
        delta: flags[6] != 0,
        percent_decimals: case["percent_decimals"].as_u64().expect("percent") as usize,
        lcd_decimals: case["lcd_decimals"].as_u64().expect("lcd") as usize,
    }
}

#[test]
fn phase_bar_matches_writestatistics() {
    let fx = fixture();
    let cases = fx["bar_cases"].as_array().expect("bar_cases");
    assert!(cases.len() >= 15, "fixture has {} bar cases", cases.len());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        assert_eq!(case["errors"].as_u64(), Some(0), "{name}: Python logged an error");
        let p = edited_profile(case);
        let py_times: Vec<f64> = case["times"].as_array().unwrap().iter().map(f64_of).collect();
        let py_labels = case["labels"].as_array().unwrap();
        let bar = phase_bar(&p, &options(case));

        if py_times[0] == 0.0 {
            assert!(bar.is_none(), "{name}: Python draws no bar, rust built one");
            assert!(py_labels.is_empty(), "{name}: labels without a bar");
            continue;
        }
        let bar = bar.unwrap_or_else(|| panic!("{name}: rust drew no bar"));
        assert_eq!(
            bar.tp_index,
            case["tp_index"].as_i64().unwrap(),
            "{name}: tp_index"
        );
        for (i, (ours, py)) in bar.times.iter().zip(&py_times).enumerate() {
            assert_near(&format!("{name}: times[{i}]"), *ours, *py);
        }
        if let (Some(ours), Some(py)) = (bar.ror, case.get("ror").and_then(Json::as_array)) {
            for (i, (o, p)) in ours.iter().zip(py).enumerate() {
                assert_near(&format!("{name}: ror[{i}]"), *o, f64_of(p));
            }
        }

        assert_eq!(bar.labels.len(), py_labels.len(), "{name}: label count");
        for (i, (ours, py)) in bar.labels.iter().zip(py_labels).enumerate() {
            let row = match ours.row {
                Row::Times => "times",
                Row::Rates => "rates",
            };
            assert_eq!(row, py["row"].as_str().unwrap(), "{name}: label {i} row");
            assert_near(&format!("{name}: label {i} x"), ours.x, f64_of(&py["x"]));
            assert_eq!(ours.text, py["text"].as_str().unwrap(), "{name}: label {i} text");
        }
    }
}

#[test]
fn summary_text_matches_stats_summary() {
    let fx = fixture();
    let cases = fx["summary_cases"].as_array().expect("summary_cases");
    assert!(cases.len() >= 8, "fixture has {} summary cases", cases.len());
    let base = Profile::load(data("profile1.alog")).expect("profile1.alog loads");
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut info = base.computed();
        for key in case["drop"].as_array().unwrap() {
            match key.as_str().unwrap() {
                "dry_phase_delta_temp" => info.dry_phase_delta_temp = None,
                "AUC" => info.auc = None,
                "AUCbase" => info.auc_base = None,
                "totaltime" => info.totaltime = None,
                other => panic!("{name}: unknown dropped key {other}"),
            }
        }
        let mode = case["mode"].as_str().unwrap().chars().next().unwrap();
        let stats: Vec<SummaryStat> = case["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                SummaryStat::from_code(c.as_i64().unwrap())
                    .unwrap_or_else(|| panic!("{name}: code {c} not ported"))
            })
            .collect();
        let max_chars = case["max_chars"].as_u64().unwrap() as usize;
        let text = summary_text(&info, mode, &stats, max_chars);
        assert_eq!(text, case["text"].as_str().unwrap(), "{name}");
    }
}

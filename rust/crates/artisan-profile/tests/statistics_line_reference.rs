//! The statistics line under the chart, checked against Artisan's own code.
//!
//! `tests/fixtures/statistics_line_reference.json` is written by `tests/gen_statistics_line_reference.py`,
//! which runs `writecharacteristics` from `src/artisanlib/canvas.py` on `profile1.alog` with the
//! settings and edits of each case. Each case lists its edits, and the same edits are made here.
//! The label text must match exactly. `None` must match `None`.

use artisan_profile::stats::{statistics_line, LineMode, StatsLineOptions};
use artisan_profile::{AucBegin, ComputedOptions, Profile};
use artisan_pyliteral::Value;
use serde_json::Value as Json;

fn data(name: &str) -> String {
    format!(
        "{}/../../../src/test/data/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn fixture() -> Json {
    let path = format!(
        "{}/tests/fixtures/statistics_line_reference.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).expect("fixture is JSON")
}

/// A JSON value as the profile stores it. Python's `2000.0` stays a float, `0` an int.
fn to_value(j: &Json) -> Value {
    match j {
        Json::Null => Value::None,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Float(n.as_f64().expect("finite number")),
        },
        Json::String(s) => Value::Str(s.clone()),
        Json::Array(a) => Value::List(a.iter().map(to_value).collect()),
        Json::Object(_) => panic!("objects are not used in the cases"),
    }
}

fn int_list(values: &[i64]) -> Value {
    Value::List(values.iter().map(|&x| Value::Int(x)).collect())
}

fn float_list(values: &[f64]) -> Value {
    Value::List(values.iter().map(|&x| Value::Float(x)).collect())
}

/// The roast profile of a case: `profile1.alog` with the case's whole-key replacements, key
/// removals, zeroed BT, then the timeindex overrides, in the order the harness applies them.
fn case_profile(case: &Json) -> Profile {
    let mut p = Profile::load(data("profile1.alog")).expect("profile1.alog loads");
    if let Some(over) = case["profile"].as_object() {
        for (k, v) in over {
            p.set(k, to_value(v));
        }
    }
    for k in case["profile_remove"].as_array().into_iter().flatten() {
        let k = k.as_str().expect("key");
        p.remove(k);
    }
    if case["bt_zero"].as_bool() == Some(true) {
        let n = p.temp2().len();
        p.set("temp2", float_list(&vec![0.0; n]));
    }
    if let Some(over) = case["timeindex"].as_object() {
        let mut ti = p.timeindex();
        for (k, v) in over {
            let i: usize = k.parse().expect("timeindex key");
            ti[i] = v.as_i64().expect("timeindex value");
        }
        p.set("timeindex", int_list(&ti));
    }
    p
}

/// The background of a case, made from the unedited profile as the harness does: time shifted,
/// ET and BT offset (-1 readings kept), DROP index optionally replaced.
fn background(case: &Json) -> Option<Profile> {
    let bg = case["background"].as_object()?;
    let mut b = Profile::load(data("profile1.alog")).expect("profile1.alog loads");
    let shift = bg["shift"].as_f64().expect("shift");
    let shifted = |values: Vec<f64>, offset: f64| -> Vec<f64> {
        values
            .into_iter()
            .map(|v| if v == -1.0 { v } else { v + offset })
            .collect()
    };
    let timex: Vec<f64> = b.timex().iter().map(|t| t + shift).collect();
    b.set("timex", float_list(&timex));
    let et = shifted(b.temp1(), bg["et_offset"].as_f64().expect("et_offset"));
    b.set("temp1", float_list(&et));
    let bt = shifted(b.temp2(), bg["bt_offset"].as_f64().expect("bt_offset"));
    b.set("temp2", float_list(&bt));
    if let Some(drop) = bg.get("drop").and_then(Json::as_i64) {
        let mut ti = b.timeindex();
        ti[6] = drop;
        b.set("timeindex", int_list(&ti));
    }
    Some(b)
}

fn options(case: &Json) -> StatsLineOptions {
    let auc = &case["auc"];
    let auc_begin = match auc["begin"].as_i64().expect("AUCbegin") {
        0 => AucBegin::Charge,
        1 => AucBegin::Tp,
        2 => AucBegin::DryEnd,
        3 => AucBegin::FcStart,
        other => panic!("AUCbegin {other}"),
    };
    StatsLineOptions {
        show: case["flags3"].as_bool().expect("flags3"),
        mode: match case["statisticsmode"].as_i64().expect("statisticsmode") {
            0 => LineMode::Standard,
            1 => LineMode::RoastProperties,
            other => panic!("statisticsmode {other}"),
        },
        lcd_decimals: case["lcd"].as_bool().expect("lcd"),
        computed: ComputedOptions {
            auc_begin,
            auc_base_from_bt: auc["base_from_bt"].as_bool().expect("base_from_bt"),
            auc_base: Some(auc["base"].as_f64().expect("AUCbase")),
            percent_decimals: case["percent_decimals"].as_u64().expect("percent_decimals") as usize,
        },
        utc_offset_seconds: case["utc_offset"].as_i64().expect("utc_offset") as i32,
    }
}

#[test]
fn statistics_line_matches_python() {
    let fx = fixture();
    let cases = fx["cases"].as_array().expect("cases");
    assert!(cases.len() >= 40, "fixture has {} cases", cases.len());
    let mut checked = 0;
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let profile = case_profile(case);
        let bg = background(case);
        let opts = options(case);
        let got = statistics_line(&profile, bg.as_ref(), &opts);
        let want = case["line"].as_str().map(str::to_owned);
        assert_eq!(got, want, "case {name}");
        checked += 1;
    }
    assert_eq!(checked, cases.len());
}

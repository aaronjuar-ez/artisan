//! Compares Expr::eval with Artisan's own eval_math_expression results.
//! The fixture is produced by tests/fixtures/gen_fixture.py (python3 -I).

use artisan_mathexpr::{Context, Expr, RealTime, Samples};
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/python_parity.json");

fn floats(v: &Value) -> Vec<f64> {
    v.as_array().expect("array").iter().map(|x| x.as_f64().expect("number")).collect()
}

fn readings(v: &Value) -> Vec<Option<f64>> {
    floats(v).into_iter().map(Some).collect()
}

fn ints8(v: &Value) -> [i64; 8] {
    let a = v.as_array().expect("array");
    let mut out = [0i64; 8];
    for (i, x) in a.iter().enumerate().take(8) {
        out[i] = x.as_i64().expect("int");
    }
    out
}

/// Same construction as tests/fixtures/gen_fixture.py make_canvas().
fn build_context(base: &Value, case: &Value) -> Context {
    let timex = floats(&base["timex"]);
    let temp1 = readings(&base["temp1"]);
    let temp2 = readings(&base["temp2"]);
    let delta1 = readings(&base["delta1"]);
    let delta2 = readings(&base["delta2"]);
    let bg = case["bg"].as_bool().expect("bg");
    let auc = case["auc"].as_bool().expect("auc");
    let shift = |v: &[Option<f64>], d: f64| -> Vec<Option<f64>> { v.iter().map(|x| x.map(|y| y + d)).collect() };
    let scale = |v: &[Option<f64>], k: f64| -> Vec<Option<f64>> { v.iter().map(|x| x.map(|y| y * k)).collect() };
    let timeindex = ints8(&base["timeindex"]);
    let p1 = floats(&base["plotter_p1"]);
    let mut plotter_results = vec![p1];
    plotter_results.extend(std::iter::repeat_n(Vec::new(), 8));

    let realtime = case["rt"].as_object().map(|o| RealTime {
        name: o["name"].as_str().unwrap_or_default().to_string(),
        value: o["value"].as_f64(),
        temp1: o["temp1"].as_f64().unwrap_or(0.0),
        temp2: o["temp2"].as_f64().unwrap_or(0.0),
        ror1: o["ror1"].as_f64().unwrap_or(0.0),
        ror2: o["ror2"].as_f64().unwrap_or(0.0),
        extra_temp1: floats(&o["extra_temp1"]),
        extra_temp2: floats(&o["extra_temp2"]),
    });

    let extratimex: Vec<Vec<f64>> = base["extratimex"].as_array().unwrap().iter().map(floats).collect();
    let extratemp1: Vec<Vec<Option<f64>>> = base["extratemp1"].as_array().unwrap().iter().map(readings).collect();
    let extratemp2: Vec<Vec<Option<f64>>> = base["extratemp2"].as_array().unwrap().iter().map(readings).collect();
    let extradevices = extratimex.len();

    Context {
        t: case["t"].as_f64().expect("t"),
        t_offset: case["toff"].as_f64().expect("toff"),
        timex: timex.clone(),
        sample: Samples {
            timex: timex.clone(),
            temp1: temp1.clone(),
            temp2: temp2.clone(),
            delta1: delta1.clone(),
            delta2: delta2.clone(),
            extratimex,
            extratemp1,
            extratemp2,
        },
        realtime,
        timeindex,
        timeindex_b: if bg { timeindex } else { [0; 8] },
        background: bg,
        background_profile: bg,
        time_b: if bg { timex.clone() } else { Vec::new() },
        abs_time_b: if bg { timex.clone() } else { Vec::new() },
        temp1_b: if bg { shift(&temp1, 1.0) } else { Vec::new() },
        temp2_b: if bg { shift(&temp2, -2.0) } else { Vec::new() },
        delta1_b: if bg { scale(&delta1, 0.5) } else { Vec::new() },
        delta2_b: if bg { scale(&delta2, 0.5) } else { Vec::new() },
        special_events: floats(&base["specialevents"]).iter().map(|x| *x as i64).collect(),
        special_events_type: floats(&base["specialeventstype"]).iter().map(|x| *x as i64).collect(),
        special_events_value: floats(&base["specialeventsvalue"]),
        plotter_stack: floats(&base["plotter_stack"]),
        plotter_results,
        channel_tare: floats(&base["tare"]),
        ylimit: 150.0,
        ylimit_min: 50.0,
        zlimit: 50.0,
        zlimit_min: 0.0,
        ambient_temp: Some(20.2),
        ambient_humidity: Some(50.0),
        ambient_pressure: Some(1013.0),
        auc_value: 12.5,
        auc_base_flag: auc,
        auc_begin: if auc { 2 } else { 0 },
        tp_alarm_index: 0,
        auc_base: 100.0,
        auc_target_flag: auc,
        auc_background: if auc { 45.0 } else { 0.0 },
        auc_target: 30.0,
        phases: [90, 148, 193, 207],
        auto_dry: false,
        weight_in_grams: Some(2000.0),
        moisture: Some(9.5),
        mode_celsius: true,
        extradevices,
    }
}

fn expected(v: &Value) -> f64 {
    match v {
        Value::String(s) if s == "nan" => f64::NAN,
        other => other.as_f64().expect("expected number"),
    }
}

fn close(a: f64, b: f64) -> bool {
    if a.is_nan() || b.is_nan() {
        return a.is_nan() && b.is_nan();
    }
    if a.is_infinite() || b.is_infinite() {
        return a == b;
    }
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

#[test]
fn matches_artisan_python_results() {
    let base: Value = serde_json::from_str(FIXTURE).expect("fixture json");
    let cases = base["cases"].as_array().expect("cases");
    let mut mismatches = Vec::new();
    let mut parse_errors = 0usize;
    for case in cases {
        let expr_text = case["e"].as_str().expect("expression");
        let want = expected(&case["r"]);
        let got = match Expr::parse(expr_text) {
            Ok(expr) => expr.eval(&build_context(&base, case)),
            Err(_) => {
                parse_errors += 1;
                -1.0
            }
        };
        if !close(got, want) {
            mismatches.push(format!(
                "{expr_text:?} t={} bg={} auc={} rt={} toff={}: python={want} rust={got}",
                case["t"], case["bg"], case["auc"], !case["rt"].is_null(), case["toff"]
            ));
        }
    }
    eprintln!("checked {} cases ({} rejected at parse time)", cases.len(), parse_errors);
    assert!(mismatches.is_empty(), "{} mismatches:\n{}", mismatches.len(), mismatches.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}

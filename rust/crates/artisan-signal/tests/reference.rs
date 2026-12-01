//! Replays the Python reference outputs stored in `tests/fixtures/reference.json`.
//!
//! The fixture was generated from verbatim copies of `artisanlib/filters.py` and
//! `artisanlib/util.py` (see the generator notes in the crate README-free fixture
//! header: the `inputs` object holds every input array). Values are compared with a
//! relative tolerance of 1e-9, using an absolute floor of 1e-9 for expected values
//! below 1. NaN matches NaN, and `null` matches `None`.

use artisan_signal::{
    array_ror, compute_deltas, medfilt, poly_ror, smooth, smooth_list, smooth_slice, DeltaParams,
    LiveFilter, LiveLFilter, LiveMean, LiveMedian, LiveSosFilter, SmoothParams, Window,
};
use serde_json::Value;
use std::collections::HashMap;

const FIXTURE: &str = include_str!("fixtures/reference.json");
const REL_TOL: f64 = 1e-9;

/// Decodes one JSON number, or the strings `"NaN"`, `"Infinity"` and `"-Infinity"`.
fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().expect("finite JSON number"),
        Value::String(s) => match s.as_str() {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            other => panic!("unexpected string in fixture: {other}"),
        },
        other => panic!("expected a number, found {other}"),
    }
}

fn arr(v: &Value) -> Vec<f64> {
    v.as_array().expect("array").iter().map(num).collect()
}

fn arr_opt(v: &Value) -> Vec<Option<f64>> {
    v.as_array()
        .expect("array")
        .iter()
        .map(|x| if x.is_null() { None } else { Some(num(x)) })
        .collect()
}

/// Resolves an input given either as a key into `inputs` or as an inline array.
fn input(inputs: &Value, v: &Value) -> Vec<f64> {
    match v {
        Value::String(key) => arr(&inputs[key.as_str()]),
        _ => arr(v),
    }
}

fn input_opt(inputs: &Value, v: &Value) -> Vec<Option<f64>> {
    match v {
        Value::String(key) => arr_opt(&inputs[key.as_str()]),
        _ => arr_opt(v),
    }
}

fn window_of(name: &str) -> Window {
    match name {
        "flat" => Window::Flat,
        "hanning" => Window::Hanning,
        "hamming" => Window::Hamming,
        "bartlett" => Window::Bartlett,
        "blackman" => Window::Blackman,
        other => panic!("unknown window {other}"),
    }
}

/// Collects mismatches so one run reports every failing case.
#[derive(Default)]
struct Report {
    failures: Vec<String>,
    checked: usize,
}

impl Report {
    fn check_values(&mut self, name: &str, actual: &[f64], expected: &[f64]) {
        self.checked += 1;
        if actual.len() != expected.len() {
            self.failures.push(format!("{name}: length {} != {}", actual.len(), expected.len()));
            return;
        }
        for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
            let ok = if e.is_nan() {
                a.is_nan()
            } else if e.is_infinite() {
                a == e
            } else {
                (a - e).abs() <= REL_TOL * e.abs().max(1.0)
            };
            if !ok {
                self.failures.push(format!("{name}[{i}]: got {a}, expected {e}"));
                return;
            }
        }
    }

    fn check_opt(&mut self, name: &str, actual: &[Option<f64>], expected: &[Option<f64>]) {
        self.checked += 1;
        if actual.len() != expected.len() {
            self.failures.push(format!("{name}: length {} != {}", actual.len(), expected.len()));
            return;
        }
        for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
            match (a, e) {
                (None, None) => {}
                (Some(a), Some(e)) => {
                    let ok = if e.is_nan() {
                        a.is_nan()
                    } else {
                        (a - e).abs() <= REL_TOL * e.abs().max(1.0)
                    };
                    if !ok {
                        self.failures.push(format!("{name}[{i}]: got {a}, expected {e}"));
                        return;
                    }
                }
                _ => {
                    self.failures.push(format!("{name}[{i}]: got {a:?}, expected {e:?}"));
                    return;
                }
            }
        }
    }

    fn finish(self, section: &str) {
        assert!(
            self.failures.is_empty(),
            "{section}: {} of {} cases failed:\n{}",
            self.failures.len(),
            self.checked,
            self.failures.join("\n")
        );
        assert!(self.checked > 0, "{section}: no cases ran");
    }
}

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("valid fixture JSON")
}

fn cases<'a>(root: &'a Value, section: &str) -> &'a Vec<Value> {
    root[section].as_array().unwrap_or_else(|| panic!("missing section {section}"))
}

#[test]
fn smooth_matches_python() {
    let root = fixture();
    let inputs = &root["inputs"];
    let mut report = Report::default();
    for c in cases(&root, "smooth") {
        let name = c["name"].as_str().unwrap();
        let x = input(inputs, &c["x"]);
        let y = input(inputs, &c["y"]);
        let wl = c["window_len"].as_u64().unwrap() as usize;
        let actual = smooth(&x, &y, wl, window_of(c["window"].as_str().unwrap()));
        report.check_values(name, &actual, &arr(&c["expected"]));
    }
    report.finish("smooth");
}

#[test]
fn medfilt_matches_python() {
    let root = fixture();
    let inputs = &root["inputs"];
    let mut report = Report::default();
    for c in cases(&root, "medfilt") {
        let name = c["name"].as_str().unwrap();
        let x = input(inputs, &c["x"]);
        let k = c["k"].as_u64().unwrap() as usize;
        report.check_values(name, &medfilt(&x, k), &arr(&c["expected"]));
    }
    report.finish("medfilt");
}

fn params_from(c: &Value, inputs: &Value) -> (SmoothParams<'static>, Vec<f64>) {
    let decay: Option<Vec<f64>> = c["decay_weights"].as_array().map(|a| a.iter().map(num).collect());
    let a_lin: Option<Vec<f64>> = c["a_lin"].as_str().map(|k| arr(&inputs[k]));
    let params = SmoothParams {
        window_len: c["window_len"].as_u64().unwrap() as usize,
        window: window_of(c["window"].as_str().unwrap()),
        decay_weights: decay.as_ref().map(|d| Box::leak(d.clone().into_boxed_slice()) as &[f64]),
        decay_smoothing: c["decay_smoothing"].as_bool().unwrap(),
        re_sample: c["re_sample"].as_bool().unwrap(),
        back_sample: c["back_sample"].as_bool().unwrap(),
        a_lin: a_lin.as_ref().map(|v| Box::leak(v.clone().into_boxed_slice()) as &[f64]),
        medfilt_factor: c["medfilt_factor"].as_u64().unwrap() as usize,
        filter_dropouts: c["filter_dropouts"].as_bool().unwrap(),
    };
    (params, Vec::new())
}

#[test]
fn smooth_slice_matches_python() {
    let root = fixture();
    let inputs = &root["inputs"];
    let mut report = Report::default();
    for c in cases(&root, "smooth_slice") {
        let name = c["name"].as_str().unwrap();
        let a = input(inputs, &c["a"]);
        let b = input(inputs, &c["b"]);
        let (params, _) = params_from(c, inputs);
        report.check_values(name, &smooth_slice(&a, &b, &params), &arr(&c["expected"]));
    }
    report.finish("smooth_slice");
}

#[test]
fn smooth_list_matches_python() {
    let root = fixture();
    let inputs = &root["inputs"];
    let mut report = Report::default();
    for c in cases(&root, "smooth_list") {
        let name = c["name"].as_str().unwrap();
        let aa = input(inputs, &c["aa"]);
        let b = input(inputs, &c["b"]);
        let (params, _) = params_from(c, inputs);
        let replace = c["replace_error_values"].as_bool().unwrap();
        report.check_values(name, &smooth_list(&aa, &b, &params, replace), &arr(&c["expected"]));
    }
    report.finish("smooth_list");
}

#[test]
fn live_filters_match_python() {
    let root = fixture();
    let inputs = &root["inputs"];
    let mut report = Report::default();
    for c in cases(&root, "filters") {
        let name = c["name"].as_str().unwrap();
        let xs = input(inputs, &c["x"]);
        let mut filter: Box<dyn LiveFilter> = match c["kind"].as_str().unwrap() {
            "lfilter" => Box::new(LiveLFilter::new(&arr(&c["b"]), &arr(&c["a"]))),
            "sos" => {
                let rows: Vec<[f64; 6]> = c["sos"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| {
                        let v = arr(r);
                        [v[0], v[1], v[2], v[3], v[4], v[5]]
                    })
                    .collect();
                Box::new(LiveSosFilter::new(&rows))
            }
            "median" => Box::new(LiveMedian::new(c["k"].as_u64().unwrap() as usize)),
            "mean" => Box::new(LiveMean::new(c["k"].as_u64().unwrap() as usize)),
            other => panic!("unknown filter kind {other}"),
        };
        let actual: Vec<f64> = xs.iter().map(|&x| filter.process(x)).collect();
        report.check_values(name, &actual, &arr(&c["expected"]));
    }
    report.finish("filters");
}

#[test]
fn ror_helpers_match_python() {
    let root = fixture();
    let inputs = &root["inputs"];
    let mut report = Report::default();
    for c in cases(&root, "ror") {
        let name = c["name"].as_str().unwrap();
        let tx = input(inputs, &c["timex"]);
        let temp = input(inputs, &c["temp"]);
        let w = c["wsize"].as_u64().unwrap() as usize;
        let actual: Vec<f64> = match c["op"].as_str().unwrap() {
            "poly_ror" => (0..temp.len()).map(|i| poly_ror(&tx, &temp, w, i)).collect(),
            "array_ror" => array_ror(&tx, &temp, w),
            other => panic!("unknown op {other}"),
        };
        report.check_values(name, &actual, &arr(&c["expected"]));
    }
    report.finish("ror");
}

#[test]
fn compute_deltas_matches_python() {
    let root = fixture();
    let inputs = &root["inputs"];
    let mut report = Report::default();
    for c in cases(&root, "compute_deltas") {
        let name = c["name"].as_str().unwrap();
        let timex = input(inputs, &c["timex"]);
        let temp = input_opt(inputs, &c["temp"]);
        let timex_lin: Option<Vec<f64>> = c["timex_lin"].as_str().map(|k| arr(&inputs[k]));
        let limits: Option<(f64, f64)> = c["limit_ror"].as_array().map(|v| (num(&v[0]), num(&v[1])));
        let roast = c["roast_start_idx"].as_u64().unwrap() as usize..=c["roast_end_idx"].as_u64().unwrap() as usize;
        let params = DeltaParams {
            ds: c["ds"].as_u64().unwrap() as usize,
            optimal_smoothing: c["optimal_smoothing"].as_bool().unwrap(),
            timex_lin: timex_lin.as_deref(),
            delta_filter: c["delta_filter"].as_u64().unwrap() as usize,
            roast,
            polyfit_ror: c["polyfit_ror"].as_bool().unwrap(),
            medfilt_factor: c["medfilt_factor"].as_u64().unwrap() as usize,
            filter_dropouts: c["filter_dropouts"].as_bool().unwrap(),
            ror_limits: limits,
            replace_error_values: c["replace_error_values"].as_bool().unwrap(),
        };
        // Python's `lambda expr, t, name, d: 2.0 * d + 0.5 * t`
        let symbolic = |t: f64, d: f64| 2.0 * d + 0.5 * t;
        let expr: Option<&dyn Fn(f64, f64) -> f64> =
            if c["symbolic"].as_bool().unwrap() { Some(&symbolic) } else { None };
        let actual = compute_deltas(&timex, &temp, &params, expr);
        let expected: Vec<Option<f64>> = arr_opt(&c["expected"]);
        report.check_opt(name, &actual, &expected);
    }
    report.finish("compute_deltas");
}

/// Keeps the reference's fixture-only type parameters honest: the generated case count
/// should not silently drop to zero if the fixture schema changes.
#[test]
fn fixture_has_expected_sections() {
    let root = fixture();
    let counts: HashMap<&str, usize> = [
        "smooth", "medfilt", "smooth_slice", "smooth_list", "filters", "ror", "compute_deltas",
    ]
    .iter()
    .map(|k| (*k, cases(&root, k).len()))
    .collect();
    assert!(counts.values().all(|&n| n > 0), "{counts:?}");
}

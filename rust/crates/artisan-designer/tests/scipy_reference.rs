//! Compares the FITPACK port with SciPy 1.18.1 reference output (see
//! `tests/fixtures/gen_fixtures.py`). Knots must match exactly in count and to 1e-12 in
//! position. Coefficients, values and derivatives must match to 1e-9 relative (1e-9
//! absolute for values below 1).

use artisan_designer::{splrep, univariate_spline, Spline};
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/scipy_reference.json");
const TOL: f64 = 1e-9;

fn floats(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOL * a.abs().max(b.abs()).max(1.0)
}

fn assert_series(what: &str, got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{what}: length");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(close(*g, *w), "{what}[{i}]: got {g} want {w}");
    }
}

fn assert_spline(case: &str, spl: &Spline, k: usize, t: &[f64], c: &[f64], grid: &[f64], values: &[f64]) {
    assert_eq!(spl.t.len(), t.len(), "{case}: knot count");
    for (i, (g, w)) in spl.t.iter().zip(t).enumerate() {
        assert!((g - w).abs() <= 1e-12 * w.abs().max(1.0), "{case}: knot {i} got {g} want {w}");
    }
    let nc = spl.t.len() - k - 1;
    assert_series(&format!("{case}: coeffs"), &spl.c[..nc], &c[..nc.min(c.len())]);
    let got: Vec<f64> = grid.iter().map(|&x| spl.eval(x)).collect();
    assert_series(&format!("{case}: values"), &got, values);
}

#[test]
fn univariate_matches_scipy() {
    let root: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut checked = 0;
    let mut derivs = 0;
    for case in root["univariate"].as_array().unwrap() {
        if case["kind"] != "univariate" {
            continue;
        }
        let x = floats(&case["x"]);
        let y = floats(&case["y"]);
        let k = case["k"].as_u64().unwrap() as usize;
        let name = format!("univariate m={} k={}", x.len(), k);
        let spl = univariate_spline(&x, &y, k).unwrap_or_else(|e| panic!("{name}: {e}"));
        let t = floats(&case["t"]);
        let c = floats(&case["c"]);
        let grid = floats(&case["grid"]);
        let values = floats(&case["values"]);
        assert_spline(&name, &spl, k, &t, &c, &grid, &values);
        let deriv = floats(&case["deriv"]);
        let d = spl.derivative();
        let got: Vec<f64> = grid.iter().map(|&xv| d.eval(xv)).collect();
        assert_series(&format!("{name}: derivative"), &got, &deriv);
        derivs += 1;
        checked += 1;
    }
    assert!(checked > 150, "only {checked} cases");
    assert_eq!(derivs, checked);
}

#[test]
fn designer_cases_match_scipy() {
    let root: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut checked = 0;
    for case in root["univariate"].as_array().unwrap() {
        if case["kind"] != "designer" {
            continue;
        }
        let x = floats(&case["timex"]);
        let y = floats(&case["temp"]);
        let k = case["k"].as_u64().unwrap() as usize;
        let spl = univariate_spline(&x, &y, k).unwrap();
        let grid = floats(&case["grid"]);
        assert_series("designer values", &grid.iter().map(|&v| spl.eval(v)).collect::<Vec<_>>(), &floats(&case["values"]));
        let d = spl.derivative();
        assert_series(
            "designer ror",
            &grid.iter().map(|&v| d.eval(v) * 60.0).collect::<Vec<_>>(),
            &floats(&case["ror"]),
        );
        checked += 1;
    }
    assert!(checked >= 50, "only {checked} designer cases");
}

#[test]
fn splrep_matches_scipy() {
    let root: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut checked = 0;
    for case in root["splrep"].as_array().unwrap() {
        let x = floats(&case["x"]);
        let y = floats(&case["y"]);
        let k = case["k"].as_u64().unwrap() as usize;
        let s = case["s"].as_f64().unwrap();
        let name = format!("splrep m={} k={} s={s}", x.len(), k);
        let spl = splrep(&x, &y, k, s).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_spline(
            &name,
            &spl,
            k,
            &floats(&case["t"]),
            &floats(&case["c"]),
            &floats(&case["grid"]),
            &floats(&case["values"]),
        );
        checked += 1;
    }
    assert!(checked >= 60, "only {checked} splrep cases");
}

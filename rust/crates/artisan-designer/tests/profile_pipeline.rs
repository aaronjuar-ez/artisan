//! End to end: the designer on the real roast src/test/data/profile1.alog, against the
//! Python reference in tests/fixtures/profile1_designer.json (see gen_profile_fixture.py).

use artisan_designer::{Designer, DesignerOptions};
use artisan_profile::Profile;
use serde_json::Value;

const REFERENCE: &str = include_str!("fixtures/profile1_designer.json");

fn floats(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}

fn ints(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect()
}

fn assert_series(what: &str, got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{what}: length");
    let mut worst = 0.0f64;
    for (g, w) in got.iter().zip(want) {
        let err = (g - w).abs() / w.abs().max(1.0);
        worst = worst.max(err);
    }
    assert!(worst <= 1e-9, "{what}: worst relative error {worst}");
}

#[test]
fn designer_pipeline_matches_python_on_profile1() {
    let path = format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"));
    let profile = Profile::load(&path).expect("load profile1.alog");
    let r: Value = serde_json::from_str(REFERENCE).unwrap();

    let d = Designer::from_profile(&profile, 10, DesignerOptions::default()).unwrap();
    assert_eq!(d.mode, r["mode"].as_str().unwrap().chars().next().unwrap());
    assert_series("fit times", &d.timex, &floats(&r["fit_times"]));
    assert_series("fit ET", &d.temp1, &floats(&r["fit_et"]));
    assert_series("fit BT", &d.temp2, &floats(&r["fit_bt"]));
    assert_eq!(d.timeindex.to_vec(), ints(&r["timeindex"]));

    let c = d.curves().unwrap();
    let cv = &r["curves"];
    assert_series("curve times", &c.times, &floats(&cv["times"]));
    assert_series("curve ET", &c.et, &floats(&cv["et"]));
    assert_series("curve BT", &c.bt, &floats(&cv["bt"]));
    assert_series("ET ror", &c.et_ror, &floats(&cv["et_ror"]));
    assert_series("BT ror", &c.bt_ror, &floats(&cv["bt_ror"]));

    let conv = d.convert(&[]).unwrap();
    let cr = &r["convert"];
    assert_series("convert times", &conv.timex, &floats(&cr["timex"]));
    assert_series("convert ET", &conv.temp1, &floats(&cr["temp1"]));
    assert_series("convert BT", &conv.temp2, &floats(&cr["temp2"]));
    assert_eq!(conv.timeindex.to_vec(), ints(&cr["timeindex"]));
}

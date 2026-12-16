//! `curve_similarity` against Artisan's own `ApplicationWindow.curveSimilarity`.
//!
//! `fixtures/similarity_reference.json` is made by `gen_similarity_reference.py`
//! (`python3 -I gen_similarity_reference.py <repo root> <out.json>`). Each case changes a copy of
//! profile1.alog into the background (and sometimes the roast); this test makes the same changes.

use artisan_profile::similarity::{curve_similarity, SimilarityCurves};
use artisan_profile::{Profile, RoastEvent};
use serde_json::Value as Json;

fn profile() -> Profile {
    Profile::load(format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn wave(i: usize, offset: f64, amp: f64) -> f64 {
    offset + amp * (i as f64 * 0.1).sin()
}

fn f(c: &Json, key: &str, default: f64) -> f64 {
    c.get(key).and_then(Json::as_f64).unwrap_or(default)
}

fn idx(c: &Json, key: &str, default: usize) -> usize {
    c.get(key).and_then(Json::as_u64).map_or(default, |v| v as usize)
}

fn indices(c: &Json, key: &str) -> Vec<usize> {
    c.get(key).and_then(Json::as_array).map_or(Vec::new(), |a| a.iter().map(|v| v.as_u64().unwrap() as usize).collect())
}

#[test]
fn similarity_matches_curve_similarity() {
    let fx: Json = serde_json::from_str(include_str!("fixtures/similarity_reference.json")).unwrap();
    let p = profile();
    let (timex, temp1, temp2) = (p.timex(), p.temp1(), p.temp2());
    let drop = p.event_index(RoastEvent::Drop).unwrap();
    assert_eq!(drop as u64, fx["drop"].as_u64().unwrap());
    let cases = fx["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 18);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let (mut t1, mut t2) = (temp1.clone(), temp2.clone());
        for i in indices(c, "fg_dropouts") {
            t1[i] = -1.0;
            t2[i] = -1.0;
        }
        let (shift, off, amp) = (f(c, "shift", 0.0), f(c, "offset", 0.0), f(c, "amp", 0.0));
        let mut tb: Vec<f64> = timex.iter().map(|t| t + shift).collect();
        let mut t1b: Vec<f64> = temp1.iter().enumerate().map(|(i, v)| v + wave(i, off, amp)).collect();
        let mut t2b: Vec<f64> = temp2.iter().enumerate().map(|(i, v)| v + wave(i, -off, amp * 0.5)).collect();
        for i in indices(c, "bg_dropouts") {
            t1b[i] = -1.0;
            t2b[i] = -1.0;
        }
        if let Some(cut) = c.get("cut").and_then(Json::as_array) {
            let (a, b) = (cut[0].as_u64().unwrap() as usize, cut[1].as_u64().unwrap() as usize);
            tb = tb[a..b].to_vec();
            t1b = t1b[a..b].to_vec();
            t2b = t2b[a..b].to_vec();
        }
        let roast = SimilarityCurves { timex: &timex, temp1: &t1, temp2: &t2, drop: Some(idx(c, "drop", drop)) };
        let background = SimilarityCurves { timex: &tb, temp1: &t1b, temp2: &t2b, drop: Some(idx(c, "drop_b", drop)) };
        let (et, bt) = curve_similarity(&roast, &background, f(c, "bt_limit", 150.0));
        for (what, got, want) in [("et", et, &c["expect"]["et"]), ("bt", bt, &c["expect"]["bt"])] {
            match (got, want.as_f64()) {
                (None, None) => assert!(want.is_null(), "{name} {what}: python gave {want}"),
                (Some(g), Some(w)) => assert!((g - w).abs() <= 1e-9, "{name} {what}: rust {g} vs python {w}"),
                (g, _) => panic!("{name} {what}: rust {g:?} vs python {want}"),
            }
        }
    }
}

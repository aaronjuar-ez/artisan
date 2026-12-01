//! Shared helpers for the importer integration tests.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use artisan_importers::{ImportOptions, Profile};
use serde_json::Value as Json;

pub fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

pub fn read_fixture(rel: &str) -> String {
    fs::read_to_string(fixture(rel)).unwrap_or_else(|e| panic!("reading {rel}: {e}"))
}

/// External 0..=100 control value to internal event value, as in the Python harness.
pub fn event_value(v: i64) -> f64 {
    v as f64 / 10.0
}

pub fn etypes() -> Vec<String> {
    ["Air", "Drum", "Damper", "Burner"].iter().map(|s| s.to_string()).collect()
}

pub fn alt_etypes() -> Vec<String> {
    ["Fan", "Heater", "Other"].iter().map(|s| s.to_string()).collect()
}

pub fn opts<'a>(etypes: &'a [String], alt: &'a [String]) -> ImportOptions<'a> {
    ImportOptions { etypes_default: etypes, alt_etypes_default: alt, event_value: &event_value }
}

fn as_map(obj: impl Iterator<Item = (String, Json)>) -> BTreeMap<String, Json> {
    obj.collect()
}

fn approx_eq(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0)
        }
        (Json::Array(x), Json::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| approx_eq(p, q)),
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| approx_eq(v, w)))
        }
        _ => a == b,
    }
}

/// Compares a profile with the dict the Python importer produced for the same fixture.
/// `skip` lists keys that depend on the local time zone; the caller checks those.
pub fn assert_matches_python(profile: &Profile, expected_rel: &str, skip: &[&str]) {
    let text = read_fixture(expected_rel);
    let expected: Json = serde_json::from_str(&text).expect("expected JSON");
    let want = as_map(
        expected
            .as_object()
            .expect("expected object")
            .iter()
            .map(|(k, v)| (k.clone(), v.clone())),
    );
    let got = as_map(profile.iter().map(|(k, v)| (k.clone(), v.to_json())));
    let keep = |k: &String| !skip.contains(&k.as_str());
    let want: BTreeMap<_, _> = want.into_iter().filter(|(k, _)| keep(k)).collect();
    let got: BTreeMap<_, _> = got.into_iter().filter(|(k, _)| keep(k)).collect();
    let want_keys: Vec<&String> = want.keys().collect();
    let got_keys: Vec<&String> = got.keys().collect();
    assert_eq!(got_keys, want_keys, "key sets differ from the Python output");
    for (k, w) in &want {
        let g = &got[k];
        assert!(approx_eq(g, w), "{k}: got {g}, Python gave {w}");
    }
}

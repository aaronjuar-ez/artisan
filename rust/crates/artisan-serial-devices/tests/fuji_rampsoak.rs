//! Golden test for the background `SETRS` command. `tests/fixtures/fuji_rampsoak.json` holds the
//! frames `FujiPID.replaysetrs` sends in Python, recorded by `tests/gen_fuji_rs_reference.py`. The
//! planner must produce the same bytes, in the same order, for every command of every case.
//!
//! Each case runs its commands in order on one segment cache, as the device does.

use artisan_serial_devices::fuji::PidModel;
use artisan_serial_devices::fuji_rampsoak::{self, RampSoakCache};
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/fuji_rampsoak.json");

fn model(name: &str) -> PidModel {
    match name {
        "pxg4" => PidModel::Pxg4,
        "pxr" => PidModel::Pxr,
        "pxf" => PidModel::Pxf,
        other => panic!("unknown model {other}"),
    }
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex byte"))
        .collect()
}

fn str_field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("field {key} is a string"))
}

#[test]
fn planned_frames_match_python_byte_for_byte() {
    let doc: Value = serde_json::from_str(FIXTURE).expect("fixture JSON");
    let cases = doc["cases"].as_array().expect("cases");
    let mut commands = 0;
    let mut frames = 0;
    let mut stopped = 0;
    for case in cases {
        let name = str_field(case, "name");
        let model = model(str_field(case, "model"));
        let station = case["station"].as_u64().expect("station") as u8;
        let mut cache = RampSoakCache::new(model);
        for entry in case["commands"].as_array().expect("commands") {
            let text = str_field(entry, "command");
            let status = str_field(entry, "status");
            let expected: Vec<Vec<u8>> = entry["frames"]
                .as_array()
                .expect("frames")
                .iter()
                .map(|f| unhex(f.as_str().expect("frame hex")))
                .collect();
            let label = format!("{name}: {text}");
            commands += 1;
            frames += expected.len();
            match fuji_rampsoak::parse(text) {
                Err(error) => {
                    // Only Python's IndexError while padding stops before any row runs.
                    assert_eq!(entry["raised"].as_str(), Some("IndexError"), "{label}: {error}");
                    assert!(expected.is_empty(), "{label}: Python wrote frames");
                    assert_eq!(status, "error", "{label}");
                    stopped += 1;
                }
                Ok(parsed) => {
                    let plan = fuji_rampsoak::plan(&mut cache, station, &parsed);
                    assert_eq!(plan.frames(), expected, "{label}");
                    assert_eq!(plan.error.is_some(), status == "error", "{label}: {:?}", plan.error);
                    if plan.error.is_some() {
                        stopped += 1;
                    }
                }
            }
        }
    }
    // Guard against an empty or truncated fixture passing vacuously.
    assert!(cases.len() >= 30, "{} cases", cases.len());
    assert!(commands >= 35 && frames >= 150, "{commands} commands, {frames} frames");
    assert!(stopped >= 15, "{stopped} commands stopped early");
}

#[test]
fn fixture_covers_each_model() {
    let doc: Value = serde_json::from_str(FIXTURE).expect("fixture JSON");
    let mut seen = std::collections::BTreeSet::new();
    for case in doc["cases"].as_array().expect("cases") {
        seen.insert(str_field(case, "model").to_owned());
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["pxf", "pxg4", "pxr"]);
}

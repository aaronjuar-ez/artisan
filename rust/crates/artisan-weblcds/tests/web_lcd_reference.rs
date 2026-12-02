//! Compares `update_web_lcds` and the JSON it produces with Python's `Canvas.updateWebLCDs`.
//!
//! The cases in `fixtures/update_web_lcds.json` were written by `gen_python_reference.py`, which runs
//! the extracted Python function. Regenerate them with that script if the Python changes.

use artisan_weblcds::{Alert, update_web_lcds};
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/update_web_lcds.json");

fn opt_str(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

#[test]
fn update_payloads_match_python_update_web_lcds() {
    let doc: Value = serde_json::from_str(FIXTURE).expect("fixture parses");
    let cases = doc["cases"].as_array().expect("cases array");
    assert!(cases.len() >= 15, "fixture has {} cases", cases.len());
    for case in cases {
        let name = case["name"].as_str().unwrap_or("?");
        let args = &case["args"];
        let flagon = case["flagon"].as_bool().unwrap_or(false);
        let flagstart = case["flagstart"].as_bool().unwrap_or(false);
        // canvas.py: `self.flagon and not self.flagstart` is the monitoring-only rule.
        let monitoring_only = flagon && !flagstart;
        let alert = args.get("alertText").and_then(opt_str).map(|text| Alert {
            text,
            title: args.get("alertTitle").and_then(opt_str),
            timeout: args.get("alertTimeout").and_then(Value::as_i64),
        });
        let update = update_web_lcds(
            args.get("bt").and_then(opt_str),
            args.get("et").and_then(opt_str),
            args.get("time").and_then(opt_str),
            monitoring_only,
            alert,
        );
        assert_eq!(update.to_json(), case["expected"].as_str().unwrap(), "case: {name}");
    }
}

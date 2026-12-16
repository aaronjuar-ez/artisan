//! Compares the Rust autosave functions with the Python reference in
//! `tests/fixtures/autosave_reference.json`, which `tests/gen_reference.py` writes by running
//! `generateFilename`, `parseAutosaveprefix` and `automaticsave` from src/artisanlib/main.py.

use std::collections::BTreeMap;

use artisan_autosave::{
    generate_filename, plan_automatic_save, AutosaveEvent, AutosaveSettings, PreviewMode, RoastDate, RoastState,
};
use serde_json::{json, Value};

const FIXTURE: &str = include_str!("fixtures/autosave_reference.json");

fn date(v: &Value) -> RoastDate {
    let a: Vec<u32> = v.as_array().expect("date array").iter().map(|x| x.as_u64().expect("int") as u32).collect();
    RoastDate { year: a[0] as i32, month: a[1], day: a[2], hour: a[3], minute: a[4], second: a[5] }
}

fn text(v: &Value) -> String {
    v.as_str().expect("string").to_string()
}

fn float(v: &Value) -> f64 {
    v.as_f64().expect("number")
}

fn tuple3(v: &Value) -> (f64, f64, String) {
    let a = v.as_array().expect("array");
    (float(&a[0]), float(&a[1]), text(&a[2]))
}

fn density(v: &Value) -> (f64, String, f64, String) {
    let a = v.as_array().expect("array");
    (float(&a[0]), text(&a[1]), float(&a[2]), text(&a[3]))
}

/// The base state from the fixture, with the case's overrides applied key by key.
fn state(base: &Value, set: &Value) -> RoastState {
    let mut m = base.as_object().expect("object").clone();
    for (k, v) in set.as_object().expect("object") {
        m.insert(k.clone(), v.clone());
    }
    let v = Value::Object(m);
    let computed: BTreeMap<String, f64> = v["computed"]
        .as_object()
        .expect("computed")
        .iter()
        .map(|(k, x)| (k.clone(), float(x)))
        .collect();
    RoastState {
        title: text(&v["title"]),
        roast_date: date(&v["roast_date"]),
        now: date(&v["now"]),
        beans: text(&v["beans"]),
        roasting_notes: text(&v["roasting_notes"]),
        cupping_notes: text(&v["cupping_notes"]),
        operator: text(&v["operator"]),
        organization: text(&v["organization"]),
        roaster_type: text(&v["roaster_type"]),
        roaster_size: float(&v["roaster_size"]),
        drum_speed: text(&v["drum_speed"]),
        mode: text(&v["mode"]),
        weight: tuple3(&v["weight"]),
        volume: tuple3(&v["volume"]),
        density: density(&v["density"]),
        density_roasted: density(&v["density_roasted"]),
        moisture_greens: float(&v["moisture_greens"]),
        moisture_roasted: float(&v["moisture_roasted"]),
        roasted_defects_weight: float(&v["roasted_defects_weight"]),
        greens_temp: float(&v["greens_temp"]),
        beansize_min: v["beansize_min"].as_i64().expect("int"),
        beansize_max: v["beansize_max"].as_i64().expect("int"),
        whole_color: float(&v["whole_color"]),
        ground_color: float(&v["ground_color"]),
        color_system: text(&v["color_system"]),
        lcd_decimal_places: v["lcd_decimal_places"].as_bool().expect("bool"),
        batch_counter: v["batch_counter"].as_i64().expect("int"),
        batch_prefix: text(&v["batch_prefix"]),
        roast_batch_prefix: text(&v["roast_batch_prefix"]),
        roast_batch_nr: v["roast_batch_nr"].as_i64().expect("int"),
        roast_batch_pos: v["roast_batch_pos"].as_i64().expect("int"),
        flag_on: v["flag_on"].as_bool().expect("bool"),
        computed,
    }
}

fn settings(base: &Value, set: &Value) -> AutosaveSettings {
    let mut m = base.as_object().expect("object").clone();
    for (k, v) in set.as_object().expect("object") {
        m.insert(k.clone(), v.clone());
    }
    let v = Value::Object(m);
    AutosaveSettings {
        enabled: v["enabled"].as_bool().expect("bool"),
        path: text(&v["path"]),
        also_path: text(&v["also_path"]),
        prefix: text(&v["prefix"]),
        add_to_recent: v["add_to_recent"].as_bool().expect("bool"),
        image: v["image"].as_bool().expect("bool"),
        image_format: text(&v["image_format"]),
    }
}

/// The events in the same shape as the Python harness records them.
fn event_json(e: &AutosaveEvent) -> Value {
    match e {
        AutosaveEvent::Alog { path } => json!(["alog", path]),
        AutosaveEvent::Recent { path, add } => json!(["recent", path, add]),
        AutosaveEvent::Clean => json!(["clean"]),
        AutosaveEvent::Image { method, args } => {
            let mut v = vec![json!("image"), json!(method)];
            v.extend(args.iter().map(|a| json!(a)));
            Value::Array(v)
        }
    }
}

#[test]
fn filenames_match_python() {
    let fx: Value = serde_json::from_str(FIXTURE).expect("fixture parses");
    let base = &fx["base_state"];
    let cases = fx["filename_cases"].as_array().expect("cases");
    assert!(cases.len() >= 1000, "fixture has {} filename cases", cases.len());
    let mut failures = Vec::new();
    for c in cases {
        let preview = match c["preview"].as_u64().expect("preview") {
            0 => PreviewMode::Save,
            1 => PreviewMode::Recording,
            _ => PreviewMode::NotRecording,
        };
        let st = state(base, &c["set"]);
        let prefix = text(&c["prefix"]);
        // generateFilename(prefix) is the only entry point the fixture covers here.
        let got = generate_filename(&st, &prefix, preview);
        let want = text(&c["out"]);
        if got != want {
            failures.push(format!("{}: prefix {:?} preview {:?}\n   want {:?}\n   got  {:?}", text(&c["id"]), prefix, preview, want, got));
        }
    }
    assert!(failures.is_empty(), "{} of {} filename cases differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

#[test]
fn automatic_saves_match_python() {
    let fx: Value = serde_json::from_str(FIXTURE).expect("fixture parses");
    let base_state = &fx["base_state"];
    let base_settings = &fx["base_settings"];
    let cases = fx["automatic_cases"].as_array().expect("cases");
    assert!(cases.len() >= 300, "fixture has {} automatic cases", cases.len());
    let mut failures = Vec::new();
    for c in cases {
        let st = state(base_state, &c["set"]);
        let sett = settings(base_settings, &c["settings"]);
        let existing: Vec<String> = c["existing"].as_array().expect("existing").iter().map(text).collect();
        let interactive = c["interactive"].as_bool().expect("bool");
        let events = plan_automatic_save(&sett, &st, interactive, |dir| existing.iter().any(|d| d == dir));
        let got: Vec<Value> = events.iter().map(event_json).collect();
        let want = c["events"].as_array().expect("events");
        if got != *want {
            failures.push(format!("{}:\n   want {}\n   got  {}", text(&c["id"]), Value::Array(want.clone()), Value::Array(got)));
        }
    }
    assert!(failures.is_empty(), "{} of {} automatic cases differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

//! Replays cases from Artisan's Python alarm-set code and compares every field after each step.
//!
//! `tests/reference/alarmsets_reference.json` is produced by `tests/gen_alarmsets_reference.py`,
//! which runs `canvas.py` (`lists2AlarmSet`, `setAlarmSet`, `selectAlarmSet`, `findAlarmSet`, and
//! the rest) and `alarms.py` (Store and Activate) on stub objects. This test runs the same
//! operations through [`AlarmSets`] and [`StoredAlarmSet`] and checks the ten sets, the current
//! label and table, and each result.

use artisan_alarms::{
    Alarm, AlarmSet, AlarmSets, Condition, Source, StoredAlarmSet, TimeRef,
};
use artisan_settings::Variant;
use serde_json::Value;

const FIXTURE: &str = include_str!("reference/alarmsets_reference.json");

fn int(v: &Value) -> i64 {
    v.as_i64().expect("integer")
}

fn ints(v: &Value) -> Vec<i64> {
    v.as_array().expect("array").iter().map(int).collect()
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array().expect("array").iter().map(|x| x.as_f64().expect("number")).collect()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().expect("array").iter().map(|x| x.as_str().expect("string").to_owned()).collect()
}

/// A stored set from its twelve items, as `alarmSet2Lists` writes them.
fn stored_from_json(items: &Value) -> StoredAlarmSet {
    let a = items.as_array().expect("twelve items");
    assert_eq!(a.len(), 12, "fixture sets have twelve items");
    StoredAlarmSet {
        label: a[0].as_str().expect("label").to_owned(),
        flags: ints(&a[1]),
        guards: ints(&a[2]),
        negguards: ints(&a[3]),
        times: ints(&a[4]),
        offsets: ints(&a[5]),
        sources: ints(&a[6]),
        conditions: ints(&a[7]),
        temperatures: floats(&a[8]),
        actions: ints(&a[9]),
        beeps: ints(&a[10]),
        alarmstrings: strings(&a[11]),
    }
}

/// A JSON value as the Qt variant Python would hand to `lists2AlarmSet`.
fn variant_of(v: &Value) -> Variant {
    match v {
        Value::Null => Variant::Invalid,
        Value::Bool(b) => Variant::Bool(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => match i32::try_from(i) {
                Ok(small) => Variant::Int(small),
                Err(_) => Variant::LongLong(i),
            },
            None => Variant::Double(n.as_f64().expect("number")),
        },
        Value::String(s) => Variant::String(s.clone()),
        Value::Array(items) => Variant::List(items.iter().map(variant_of).collect()),
        Value::Object(_) => panic!("no objects in the fixture"),
    }
}

/// One alarm row of a `table` operation, with the raw values savealarms writes.
fn row_alarm(r: &Value) -> Alarm {
    Alarm {
        enabled: r["enabled"].as_bool().expect("enabled"),
        guard: int(&r["guard"]),
        negguard: int(&r["negguard"]),
        time: TimeRef::from_raw(int(&r["time"])),
        offset: int(&r["offset"]),
        condition: Condition::from_raw(int(&r["cond"])),
        source: Source::from_raw(int(&r["source"])),
        temperature: r["temperature"].as_f64().expect("temperature"),
        action: int(&r["action"]),
        beep: r["beep"].as_bool().expect("beep"),
        description: r["description"].as_str().expect("description").to_owned(),
    }
}

/// The table the fixture's `table` operation builds.
fn table_of(op: &Value) -> AlarmSet {
    let alarms = op["rows"].as_array().expect("rows").iter().map(row_alarm).collect();
    AlarmSet { label: op["label"].as_str().expect("label").to_owned(), alarms }
}

fn check_state(sets: &AlarmSets, table: &AlarmSet, expect: &Value, case: usize, step: usize) {
    let at = format!("case {case}, step {step}");
    let expected_sets = expect["sets"].as_array().expect("ten sets");
    assert_eq!(expected_sets.len(), sets.len(), "{at}: set count");
    for (i, (got, want)) in sets.as_slice().iter().zip(expected_sets).enumerate() {
        assert_eq!(got, &stored_from_json(want), "{at}: set {i}");
    }
    assert_eq!(table.label, expect["label"].as_str().unwrap(), "{at}: current label");
    assert_eq!(
        StoredAlarmSet::from_alarm_set(table),
        stored_from_json(&expect["table"]),
        "{at}: current table"
    );
}

#[test]
fn every_python_case_replays_to_the_same_state() {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("fixture is JSON");
    assert_eq!(fixture["count"].as_u64(), Some(10));
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() >= 100, "the fixture has its full set of cases");

    let mut ops_seen = 0;
    for (case_no, case) in cases.iter().enumerate() {
        let mut sets = AlarmSets::default();
        let mut table = AlarmSet::default();
        for (step, entry) in case["ops"].as_array().expect("ops").iter().enumerate() {
            let op = &entry["op"];
            let expect = &entry["expect"];
            let kind = op["op"].as_str().expect("op kind");
            let at = format!("case {case_no}, step {step}");
            match kind {
                "table" => {
                    table = table_of(op);
                }
                "store" => {
                    // The label field is the table label. Python copies it only for a valid
                    // index; the generator passes the current label for an invalid one.
                    let n = int(&op["n"]);
                    table.label = op["label"].as_str().unwrap().to_owned();
                    sets.store(n, &table);
                }
                "activate" | "select" => {
                    if let Some(set) = sets.activate(int(&op["n"])) {
                        table = set;
                    }
                }
                "find" => {
                    let want = expect["result"].as_u64().map(|i| i as usize);
                    let label = op["label"].as_str().unwrap();
                    assert_eq!(sets.find_label(label), want, "{at}: findAlarmSet({label:?})");
                }
                "lists" => {
                    let items = op["items"].as_array().expect("items");
                    let variants: Vec<Variant> = items.iter().map(variant_of).collect();
                    let got = StoredAlarmSet::from_items(&variants);
                    let want = stored_from_json(&expect["result"]);
                    assert_eq!(got, want, "{at}: lists2AlarmSet");
                }
                other => panic!("unknown op {other}"),
            }
            check_state(&sets, &table, expect, case_no, step);
            ops_seen += 1;
        }
    }
    assert!(ops_seen > 1000, "the cases exercise many operations (saw {ops_seen})");
}

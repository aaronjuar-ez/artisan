//! Replays Python's table save and `.alrm` export (tests/gen_export_reference.py) through the
//! port's table, and compares the bytes.
//!
//! Each case lists the cell states the dialog holds. Here they go into the same setters the
//! panel uses, and the table is saved and serialised. The expected text is what
//! `AlarmDlg.exportalarmsJSON` wrote, with `AlarmDlg.savealarms` run against the same cells.

use artisan_alarms::AlarmSet;
use artisan_ui_alarms::{AlarmTable, SourceNames};
use serde_json::Value;

const REFERENCE: &str = include_str!("fixtures/python_export.json");

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_else(|| panic!("'{key}' is not a string"))
}

fn int(v: &Value, key: &str) -> i64 {
    v[key].as_i64().unwrap_or_else(|| panic!("'{key}' is not an int"))
}

#[test]
fn table_save_and_export_match_python_for_every_case() {
    let cases: Vec<Value> = serde_json::from_str(REFERENCE).expect("fixture is JSON");
    assert!(cases.len() >= 8, "fixture has the cases");
    for case in &cases {
        let name = text(case, "name");
        let rows = case["rows"].as_array().expect("rows");
        let mut table = AlarmTable::new(&AlarmSet::default(), &SourceNames::default());
        for _ in rows {
            table.add_default();
        }
        // Guards are checked against the row count, so every row exists before any cell is set.
        for (i, r) in rows.iter().enumerate() {
            table.row_mut(i).unwrap().enabled = r["flag"].as_bool().expect("flag");
            table.set_guard_text(i, text(r, "guard"));
            table.set_negguard_text(i, text(r, "negguard"));
            table.set_time_index(i, int(r, "time_index"));
            assert!(table.set_offset_text(i, text(r, "offset")), "{name}: offset {}", text(r, "offset"));
            table.set_source_index(i, int(r, "source_index"));
            table.set_condition_index(i, int(r, "cond_index"));
            table.set_temperature_text(i, text(r, "temp"));
            table.set_action_index(i, int(r, "action_index"));
            table.row_mut(i).unwrap().beep = r["beep"].as_bool().expect("beep");
            table.row_mut(i).unwrap().description = text(r, "desc").to_owned();
        }
        let saved = table.to_set();
        let exported = saved.to_alrm_json();
        assert_eq!(exported, text(case, "expected_alrm"), "{name}: .alrm text");

        // The Python text reads back to the same rows.
        let read = AlarmSet::from_alrm_json(text(case, "expected_alrm")).expect("Python output parses");
        assert_eq!(read.alarms, saved.alarms, "{name}: rows read back");
    }
}

use super::*;
use crate::controller::{PidController, PidSettings, RampSoakRow, MAX_SEGMENTS};
use serde_json::{json, Value};

fn row(sv: f64) -> RampSoakRow {
    RampSoakRow { sv, ramp: 60, soak: 30, ..RampSoakRow::default() }
}

/// Settings with sets labelled `labels` (each with one row whose sv is 100 * (set + 1)) and an
/// active table labelled `Active` with one row at sv 5.
fn settings(labels: [&str; RS_SETS]) -> PidSettings {
    let mut s = PidSettings::for_mode('C');
    for (n, label) in labels.iter().enumerate() {
        s.rs_sets[n] = RsSet { label: (*label).into(), rows: vec![row(100.0 * (n as f64 + 1.0))] };
    }
    s.label = "Active".into();
    s.rows = vec![row(5.0)];
    s
}

fn ctl(labels: [&str; RS_SETS]) -> PidController {
    PidController::new(settings(labels))
}

#[test]
fn defaults_follow_pid_control_py() {
    // RSLen is 3; each set starts with 8 rows (svLen) and an empty label.
    let s = PidSettings::for_mode('C');
    assert_eq!(s.rs_sets.len(), RS_SETS);
    assert_eq!(RS_SETS, 3);
    for set in &s.rs_sets {
        assert_eq!(set.label, "");
        assert_eq!(set.rows, vec![RampSoakRow::default(); MAX_SEGMENTS]);
    }
}

#[test]
fn find_is_exact_case_sensitive_and_first_match() {
    let s = settings(["Dry", "Roast", "Roast"]);
    assert_eq!(s.find_rs_set("Dry"), Some(0));
    assert_eq!(s.find_rs_set("Roast"), Some(1), "the first of two equal labels");
    assert_eq!(s.find_rs_set("roast"), None);
    assert_eq!(s.find_rs_set("Dry "), None);
    assert_eq!(s.find_rs_set("Cool"), None);
}

#[test]
fn an_empty_label_finds_the_first_empty_set() {
    // findRSset('') matches the first set with an empty label, as list.index does.
    assert_eq!(settings(["", "Dry", ""]).find_rs_set(""), Some(0));
    assert_eq!(settings(["Dry", "", ""]).find_rs_set(""), Some(1));
    assert_eq!(settings(["Dry", "Cool", "Roast"]).find_rs_set(""), None);
}

#[test]
fn load_copies_label_and_rows_only() {
    let mut s = settings(["Dry", "Roast", "Cool"]);
    s.manual_sv = 150.0;
    s.lookahead = 7;
    assert!(s.load_rs_set(1));
    assert_eq!(s.label, "Roast");
    assert_eq!(s.rows, vec![row(200.0)]);
    assert_eq!(s.manual_sv, 150.0, "the manual SV is not part of a set");
    assert_eq!(s.lookahead, 7);
}

#[test]
fn load_out_of_range_does_nothing() {
    let mut s = settings(["Dry", "Roast", "Cool"]);
    let before = s.clone();
    assert!(!s.load_rs_set(RS_SETS));
    assert_eq!(s, before);
}

#[test]
fn store_copies_the_active_table_into_a_set() {
    let mut s = settings(["Dry", "Roast", "Cool"]);
    assert!(s.store_rs_set(2));
    assert_eq!(s.rs_sets[2], RsSet { label: "Active".into(), rows: vec![row(5.0)] });
    assert_eq!(s.rs_sets[0].label, "Dry", "other sets are unchanged");
    assert!(!s.store_rs_set(3));
}

#[test]
fn controller_load_and_store_go_through_the_settings() {
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    assert!(c.load_rs_set(0));
    assert_eq!(c.settings().label, "Dry");
    assert_eq!(c.settings().rows, vec![row(100.0)]);
    assert!(c.store_rs_set(0));
    assert_eq!(c.settings().rs_sets[0].rows, vec![row(100.0)]);
    assert!(!c.load_rs_set(9));
    assert!(!c.store_rs_set(9));
}

#[test]
fn numbers_select_sets_one_based() {
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    assert_eq!(c.pid_rs_command("1", true), PidRsOutcome::Loaded(0));
    assert_eq!(c.settings().label, "Dry");
    assert_eq!(c.pid_rs_command("3", true), PidRsOutcome::Loaded(2));
    assert_eq!(c.settings().label, "Cool");
    assert_eq!(c.pid_rs_command(" 2 ", true), PidRsOutcome::Loaded(1));
    assert_eq!(c.settings().rows, vec![row(200.0)]);
}

#[test]
fn numbers_out_of_range_are_echoed_but_load_nothing() {
    // main.py echoes after setRSpattern, which ignores n >= RSLen (pid_control.py:1827).
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    assert_eq!(c.pid_rs_command("4", true), PidRsOutcome::OutOfRange);
    assert!(PidRsOutcome::OutOfRange.echoes());
    assert_eq!(c.settings().label, "Active");
    assert_eq!(c.pid_rs_command("99999999999999999999999999999999999999999", true), PidRsOutcome::OutOfRange);
}

#[test]
fn zero_and_negative_numbers_do_nothing_and_are_not_echoed() {
    // `rs>0` fails, and no exception is raised, so the label path is not tried either.
    let mut c = ctl(["0", "-1", "Cool"]);
    for arg in ["0", "-1", "-0.5", "0.9", "'0'", "'-1'", "False", "-99999999999999999999999999999999999999999"] {
        assert_eq!(c.pid_rs_command(arg, true), PidRsOutcome::Ignored, "{arg}");
    }
    assert_eq!(c.settings().label, "Active");
    assert!(!PidRsOutcome::Ignored.echoes());
}

#[test]
fn a_fraction_is_truncated_as_int_does() {
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    assert_eq!(c.pid_rs_command("2.9", true), PidRsOutcome::Loaded(1));
    assert_eq!(c.pid_rs_command("1e0", true), PidRsOutcome::Loaded(0));
    assert_eq!(c.pid_rs_command("3.0", true), PidRsOutcome::Loaded(2));
    assert_eq!(c.pid_rs_command("1e400", true), PidRsOutcome::Ignored, "int(inf) fails in Python");
}

#[test]
fn true_and_false_are_numbers() {
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    assert_eq!(c.pid_rs_command("True", true), PidRsOutcome::Loaded(0));
    assert_eq!(c.pid_rs_command("False", true), PidRsOutcome::Ignored);
}

#[test]
fn quoted_numbers_are_numbers() {
    // int('2') works, so pidRS('2') selects set 2 and never looks for a label.
    let mut c = ctl(["2", "Roast", "Cool"]);
    assert_eq!(c.pid_rs_command("'2'", true), PidRsOutcome::Loaded(1));
    assert_eq!(c.settings().label, "Roast");
    assert_eq!(c.pid_rs_command("\" 3 \"", true), PidRsOutcome::Loaded(2));
}

#[test]
fn literal_leading_zeros_and_underscores() {
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    // 010 is a syntax error in Python 3; 1_0 is 10, out of range.
    assert_eq!(c.pid_rs_command("010", true), PidRsOutcome::Ignored);
    assert_eq!(c.pid_rs_command("1_0", true), PidRsOutcome::OutOfRange);
    assert_eq!(c.pid_rs_command("'1_0'", true), PidRsOutcome::OutOfRange);
}

#[test]
fn labels_must_be_quoted_and_are_matched_exactly() {
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    assert_eq!(c.pid_rs_command("'Roast'", true), PidRsOutcome::Loaded(1));
    assert_eq!(c.pid_rs_command("\"Cool\"", true), PidRsOutcome::Loaded(2));
    assert_eq!(c.pid_rs_command("'roast'", true), PidRsOutcome::Ignored);
    assert_eq!(c.pid_rs_command("'Nope'", true), PidRsOutcome::Ignored);
    // A bare name is an undefined name in Python, so nothing is read.
    assert_eq!(c.pid_rs_command("Roast", true), PidRsOutcome::Ignored);
    assert_eq!(c.settings().label, "Cool", "the last successful load stays");
}

#[test]
fn a_label_with_a_space_or_the_other_quote_is_read_as_text() {
    let mut c = ctl(["Ro ast", "it's", "Cool"]);
    assert_eq!(c.pid_rs_command("'Ro ast'", true), PidRsOutcome::Loaded(0));
    assert_eq!(c.pid_rs_command("\"it's\"", true), PidRsOutcome::Loaded(1));
}

#[test]
fn empty_and_unreadable_arguments_do_nothing() {
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    for arg in ["", "   ", "1+1", "2*1", "len('x')", "'a'+'b'", "'it\\'s'", "'Dry", "Dry'", "''''", "None", "1e", "."] {
        assert_eq!(c.pid_rs_command(arg, true), PidRsOutcome::Ignored, "{arg:?}");
    }
    assert_eq!(c.settings().label, "Active");
}

#[test]
fn an_empty_label_selects_the_first_empty_set() {
    let mut c = ctl(["", "Dry", ""]);
    assert_eq!(c.pid_rs_command("''", true), PidRsOutcome::Loaded(0));
}

#[test]
fn devices_0_and_26_ignore_numbers_but_not_labels() {
    // main.py:10443-10448: a number is read and then ignored; a label still goes through.
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    assert_eq!(c.pid_rs_command("1", false), PidRsOutcome::Ignored);
    assert_eq!(c.pid_rs_command("'2'", false), PidRsOutcome::Ignored);
    assert_eq!(c.pid_rs_command("9", false), PidRsOutcome::Ignored, "no echo for a number on these devices");
    assert_eq!(c.pid_rs_command("'Cool'", false), PidRsOutcome::Loaded(2));
}

#[test]
fn only_the_first_300_characters_are_read() {
    // main.py:8563 cuts the argument to eval_limit before eval(). A label whose closing quote
    // is past the cut is a syntax error.
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    let long = format!("{}'Roast'", " ".repeat(295));
    assert_eq!(c.pid_rs_command(&long, true), PidRsOutcome::Ignored);
    let short = format!("{}'Roast'", " ".repeat(200));
    assert_eq!(c.pid_rs_command(&short, true), PidRsOutcome::Loaded(1));
}

#[test]
fn a_huge_number_is_out_of_range_not_an_error() {
    let mut c = ctl(["Dry", "Roast", "Cool"]);
    let digits = "9".repeat(300);
    assert_eq!(c.pid_rs_command(&digits, true), PidRsOutcome::OutOfRange);
    assert_eq!(c.pid_rs_command(&format!("-{digits}"), true), PidRsOutcome::Ignored);
}

#[test]
fn store_then_load_reproduces_the_table() {
    let mut c = ctl(["", "", ""]);
    assert!(c.store_rs_set(1));
    assert!(c.load_rs_set(1));
    assert_eq!(c.settings().rows, vec![row(5.0)]);
    assert_eq!(c.settings().rs_sets[1].rows, vec![row(5.0)]);
}

#[test]
fn sets_are_truncated_to_the_row_limit_on_apply() {
    let mut s = PidSettings::for_mode('C');
    s.rs_sets[0].rows = vec![row(1.0); MAX_SEGMENTS + 3];
    s.rs_sets[1].rows[0].sv = f64::NAN;
    let c = PidController::new(s);
    assert_eq!(c.settings().rs_sets[0].rows.len(), MAX_SEGMENTS);
    assert_eq!(c.settings().rs_sets[1].rows[0].sv, 0.0);
}

#[test]
fn json_round_trip_keeps_sets() {
    let mut s = PidSettings::for_mode('F');
    s.rs_sets[0] = RsSet {
        label: "Dry, \"slow\"".into(),
        rows: vec![RampSoakRow { sv: 300.0, ramp: 240, soak: 60, action: 4, beep: true, description: "x".into() }],
    };
    s.rs_sets[2].label = "Cool".into();
    let json = rs_sets_to_json(&s);
    let mut back = PidSettings::for_mode('F');
    apply_rs_sets_json(&mut back, &json);
    assert_eq!(back.rs_sets, s.rs_sets);
}

#[test]
fn json_without_the_key_keeps_the_defaults() {
    // Preferences written before the sets existed have no "rs_sets" key.
    let base = settings(["Dry", "Roast", "Cool"]);
    let mut s = base.clone();
    apply_rs_sets_json(&mut s, &Value::Null);
    apply_rs_sets_json(&mut s, &json!("not an array"));
    assert_eq!(s, base);
}

#[test]
fn json_partial_and_extra_entries() {
    let mut s = settings(["Dry", "Roast", "Cool"]);
    // Only set 1 is present: its label changes and its rows stay as they were.
    apply_rs_sets_json(&mut s, &json!([{"label": "Light"}]));
    assert_eq!(s.rs_sets[0].label, "Light");
    assert_eq!(s.rs_sets[0].rows, vec![row(100.0)]);
    assert_eq!(s.rs_sets[1].label, "Roast");
    // Entries past RS_SETS are ignored, and rows past the limit are cut.
    let rows: Vec<Value> = (0..MAX_SEGMENTS + 2).map(|_| json!({"sv": 9.0})).collect();
    let many = json!([{}, {"rows": rows}, {"label": "x"}, {"label": "extra"}]);
    apply_rs_sets_json(&mut s, &many);
    assert_eq!(s.rs_sets[1].rows.len(), MAX_SEGMENTS);
    assert_eq!(s.rs_sets[2].label, "x");
    assert_eq!(s.rs_sets.len(), RS_SETS);
}

#[test]
fn json_row_fields_default_like_the_settings_json() {
    let mut s = PidSettings::for_mode('C');
    apply_rs_sets_json(&mut s, &json!([{"rows": [{"sv": 150, "ramp": -4, "action": 9999999999999i64}]}]));
    assert_eq!(s.rs_sets[0].rows, vec![RampSoakRow { sv: 150.0, action: -1, ..RampSoakRow::default() }]);
}

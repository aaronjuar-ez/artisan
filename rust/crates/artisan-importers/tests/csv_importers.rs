//! Giesen, Loring, Petroncini and Rubasse: comparison with the Python output
//! for the same fixtures, plus edge-case behavior.

mod common;

use artisan_importers::{giesen, loring, petroncini, rubasse, ImportError};
use chrono::{Local, TimeZone};
use common::{alt_etypes, assert_matches_python, etypes, fixture, opts, read_fixture};

fn local_epoch(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> i64 {
    Local.with_ymd_and_hms(y, mo, d, h, mi, s).earliest().unwrap().timestamp()
}

#[test]
fn giesen_matches_python() {
    let (e, a) = (etypes(), alt_etypes());
    let text = read_fixture("giesen/roast_basic.csv");
    let p = giesen::parse(&text, "roast_basic.csv", &opts(&e, &a)).unwrap();
    assert_matches_python(&p, "giesen/roast_basic.expected.json", &[]);
}

#[test]
fn giesen_import_file_reads_title_from_stem() {
    let (e, a) = (etypes(), alt_etypes());
    let p = giesen::import_file(&fixture("giesen/roast_basic.csv"), &opts(&e, &a)).unwrap();
    assert_eq!(p["title"].as_str(), Some("roast_basic"));
}

#[test]
fn giesen_short_row_is_an_error_like_python_zip_strict() {
    let (e, a) = (etypes(), alt_etypes());
    let err = giesen::parse("air,beans\n180.0,95.0\n181.0\n", "x.csv", &opts(&e, &a)).unwrap_err();
    assert!(matches!(err, ImportError::Value(_)), "{err:?}");
}

#[test]
fn giesen_empty_input_has_no_header() {
    let (e, a) = (etypes(), alt_etypes());
    assert!(matches!(giesen::parse("", "x.csv", &opts(&e, &a)), Err(ImportError::NoHeader)));
}

#[test]
fn loring_matches_python_celsius() {
    let (e, a) = (etypes(), alt_etypes());
    let text = read_fixture("loring/roast_basic.csv");
    let p = loring::parse(&text, "roast_basic.csv", &opts(&e, &a)).unwrap();
    assert_matches_python(&p, "loring/roast_basic.expected.json", &["roastepoch", "roasttzoffset"]);
    assert_eq!(p["roastepoch"].as_i64(), Some(local_epoch(2019, 6, 6, 23, 11, 0)));
    // time.timezone: seconds west of UTC for standard time
    let std_east = [1, 7]
        .iter()
        .map(|&m| Local.with_ymd_and_hms(2019, m, 1, 12, 0, 0).unwrap().offset().local_minus_utc() as i64)
        .min()
        .unwrap();
    assert_eq!(p["roasttzoffset"].as_i64(), Some(-std_east));
}

#[test]
fn loring_matches_python_fahrenheit() {
    let (e, a) = (etypes(), alt_etypes());
    let text = read_fixture("loring/roast_fahrenheit.csv");
    let p = loring::parse(&text, "roast_fahrenheit.csv", &opts(&e, &a)).unwrap();
    assert_matches_python(&p, "loring/roast_fahrenheit.expected.json", &["roastepoch", "roasttzoffset"]);
}

#[test]
fn loring_skips_rows_without_roasting_state() {
    let (e, a) = (etypes(), alt_etypes());
    let text = "Time,RoastTimeSeconds,RoastingOnOff,BeanTemperature\n\
                6/6/2019 11:11:00 PM,0,,900\n\
                6/6/2019 11:11:06 PM,6,1,910\n";
    let p = loring::parse(text, "t.csv", &opts(&e, &a)).unwrap();
    // the first row has an empty RoastingOnOff and is ignored, so the CHARGE is the second row
    assert_eq!(p["timeindex"].as_i64_vec().unwrap(), vec![1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(p["timex"].as_seq().unwrap().len(), 1);
}

#[test]
fn loring_bad_time_row_is_dropped_not_fatal() {
    let (e, a) = (etypes(), alt_etypes());
    let text = "Time,RoastTimeSeconds,RoastingOnOff,BeanTemperature\n\
                not a time,0,1,900\n\
                6/6/2019 11:11:06 PM,6,1,910\n";
    let p = loring::parse(text, "t.csv", &opts(&e, &a)).unwrap();
    assert_eq!(p["timex"].as_seq().unwrap().len(), 1);
}

#[test]
fn petroncini_matches_python_date_from_file_name() {
    let (e, a) = (etypes(), alt_etypes());
    let text = read_fixture("petroncini/2019_06_06_23_11_00.csv");
    let p = petroncini::parse(&text, "2019_06_06_23_11_00.csv", &opts(&e, &a)).unwrap();
    assert_matches_python(&p, "petroncini/2019_06_06_23_11_00.expected.json", &["roastepoch", "roasttzoffset"]);
    assert_eq!(p["roastepoch"].as_i64(), Some(local_epoch(2019, 6, 6, 23, 11, 0)));
}

#[test]
fn petroncini_matches_python_without_date_in_name() {
    let (e, a) = (etypes(), alt_etypes());
    let text = read_fixture("petroncini/roast_export.csv");
    let p = petroncini::parse(&text, "roast_export.csv", &opts(&e, &a)).unwrap();
    assert_matches_python(&p, "petroncini/roast_export.expected.json", &["roastepoch", "roasttzoffset"]);
}

#[test]
fn petroncini_without_date_columns_or_name_has_no_date() {
    let (e, a) = (etypes(), alt_etypes());
    let text = "Export path\npath\nFoo;Bar\n1;2\n";
    let p = petroncini::parse(text, "export.csv", &opts(&e, &a)).unwrap();
    assert!(!p.contains_key("roastdate"));
    assert!(!p.contains_key("roastepoch"));
}

#[test]
fn rubasse_matches_python() {
    let (e, a) = (etypes(), alt_etypes());
    let text = read_fixture("rubasse/rubasse_sample.csv");
    let p = rubasse::parse(&text, "rubasse_sample.csv", &opts(&e, &a)).unwrap();
    assert_matches_python(&p, "rubasse/rubasse_sample.expected.json", &[]);
    assert_eq!(p["title"].as_str(), Some("rubasse_sample.csv"));
}

#[test]
fn rubasse_uses_alternative_event_types() {
    let (e, a) = (etypes(), alt_etypes());
    let text = read_fixture("rubasse/rubasse_sample.csv");
    let p = rubasse::parse(&text, "rubasse_sample.csv", &opts(&e, &a)).unwrap();
    assert_eq!(p["etypes"].as_str_vec().unwrap(), a);
}

#[test]
fn title_is_unicode_escaped_like_encode_local_strict() {
    let (e, a) = (etypes(), alt_etypes());
    let p = giesen::parse("air\n180.0\n", "Gr\u{fc}n.csv", &opts(&e, &a)).unwrap();
    assert_eq!(p["title"].as_str(), Some("Gr\\xfcn"));
}

#[test]
fn profile_round_trips_through_alog() {
    let (e, a) = (etypes(), alt_etypes());
    let text = read_fixture("loring/roast_basic.csv");
    let p = loring::parse(&text, "roast_basic.csv", &opts(&e, &a)).unwrap();
    let alog = artisan_importers::to_alog(&p);
    let back = artisan_pyliteral::parse(&alog).expect("valid python literal");
    assert_eq!(back.to_repr(), alog);
    assert_eq!(back.get("roastertype").and_then(|v| v.as_str()), Some("Loring"));
}

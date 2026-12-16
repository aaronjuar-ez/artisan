//! Cropster importer: comparison with the original `cropster.py` (run through
//! `tests/fixtures/cropster/tools/harness.py`) for every fixture.
//!
//! - `variants-NN.json`: spec workbooks (every translation entry, comment types,
//!   control curves, edge paths) with the Python output as `expected`.
//! - `files/*.xls|xlsx`: real workbooks read by calamine; the expected output came
//!   from real xlrd on the `.xls` file.
//!
//! The Python output was generated with TZ=UTC. `roastepoch` and `roasttzoffset`
//! depend on the local time zone, so they are checked against chrono instead.

mod common;

use std::fs;
use std::path::Path;

use artisan_importers::cropster::{self, Cell, Sheet, Workbook};
use artisan_importers::{ImportError, Profile};
use chrono::{Local, TimeZone};
use common::{etypes, fixture, opts, read_fixture};
use serde_json::Value as Json;

const TZ_KEYS: [&str; 2] = ["roastepoch", "roasttzoffset"];

/// Converts a fixture spec cell (`null`, `["s", text]`, `["n", x]`, `["d", serial]`,
/// `["b", bool]`, `["e", code]`) into a cell.
fn spec_cell(c: &Json, date_1904: bool) -> Cell {
    let Some(arr) = c.as_array() else {
        return Cell::Empty;
    };
    let v = &arr[1];
    match arr[0].as_str().unwrap() {
        "s" => Cell::Text(v.as_str().unwrap().to_owned()),
        "n" => Cell::Number(v.as_f64().unwrap()),
        "d" => Cell::date(v.as_f64().unwrap(), date_1904),
        "b" => Cell::Bool(v.as_bool().unwrap()),
        "e" => Cell::Error(v.as_i64().unwrap()),
        other => panic!("unknown spec cell kind {other}"),
    }
}

fn workbook_from_spec(spec: &Json) -> Workbook {
    let date_1904 = spec["datemode"].as_i64().unwrap_or(0) == 1;
    let sheets = spec["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sh| {
            let rows = sh["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row.as_array().unwrap().iter().map(|c| spec_cell(c, date_1904)).collect())
                .collect();
            Sheet::new(sh["name"].as_str().unwrap(), rows)
        })
        .collect();
    Workbook::new(sheets)
}

/// Strict JSON comparison: an int and a float with the same value are different,
/// as they are in an `.alog` file. Floats match within 1e-9 (relative).
fn strict_eq(got: &Json, want: &Json) -> bool {
    match (got, want) {
        (Json::Number(a), Json::Number(b)) => {
            if a.is_f64() != b.is_f64() {
                return false;
            }
            let (x, y) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            if a.is_f64() {
                (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0)
            } else {
                a == b
            }
        }
        (Json::Array(x), Json::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| strict_eq(p, q)),
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| strict_eq(v, w)))
        }
        _ => got == want,
    }
}

/// Compares a profile with the Python output, minus the time-zone keys.
/// Returns a description of the first difference.
fn diff(profile: &Profile, want: &serde_json::Map<String, Json>) -> Option<String> {
    let got: serde_json::Map<String, Json> = profile.iter().map(|(k, v)| (k.clone(), v.to_json())).collect();
    let keep = |k: &&String| !TZ_KEYS.contains(&k.as_str());
    let got_keys: Vec<&String> = got.keys().filter(keep).collect();
    let want_keys: Vec<&String> = want.keys().filter(|k| !TZ_KEYS.contains(&k.as_str())).collect();
    let mut gk = got_keys.clone();
    gk.sort();
    let mut wk = want_keys.clone();
    wk.sort();
    if gk != wk {
        return Some(format!("keys differ: got {gk:?}, python {wk:?}"));
    }
    for k in want_keys {
        if !strict_eq(&got[k], &want[k]) {
            return Some(format!("{k}: got {}, python {}", got[k], want[k]));
        }
    }
    None
}

/// `roastepoch` and `roasttzoffset`, as this machine's local time zone gives them.
fn check_time_zone_keys(profile: &Profile) {
    let Some(iso) = profile.get("roastisodate").and_then(|v| v.as_str()) else {
        return;
    };
    let time = profile["roasttime"].as_str().unwrap();
    let naive = chrono::NaiveDateTime::parse_from_str(&format!("{iso} {time}"), "%Y-%m-%d %H:%M:%S").unwrap();
    let epoch = Local.from_local_datetime(&naive).earliest().unwrap().timestamp();
    assert_eq!(profile["roastepoch"].as_i64(), Some(epoch), "roastepoch");
    let std_east = [1, 7]
        .iter()
        .map(|&m| Local.with_ymd_and_hms(naive.date().year_helper(), m, 1, 12, 0, 0).unwrap().offset().local_minus_utc() as i64)
        .min()
        .unwrap();
    assert_eq!(profile["roasttzoffset"].as_i64(), Some(-std_east), "roasttzoffset");
}

/// Small helper: the year of a naive date.
trait YearOf {
    fn year_helper(&self) -> i32;
}

impl YearOf for chrono::NaiveDate {
    fn year_helper(&self) -> i32 {
        chrono::Datelike::year(self)
    }
}

fn variant_chunks() -> Vec<(String, Json)> {
    let dir = fixture("cropster");
    let mut paths: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.starts_with("variants-") && n.ends_with(".json")
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no variants-NN.json chunks in {}", dir.display());
    let mut out = Vec::new();
    for p in paths {
        let doc: Json = serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
        for case in doc["cases"].as_array().unwrap() {
            out.push((case["name"].as_str().unwrap().to_owned(), case.clone()));
        }
    }
    out
}

#[test]
fn spec_variants_match_python() {
    let (e, a) = (etypes(), common::alt_etypes());
    let o = opts(&e, &a);
    let cases = variant_chunks();
    assert!(cases.len() > 900, "expected the full variant set, got {}", cases.len());
    let mut failures = Vec::new();
    for (name, case) in &cases {
        let book = workbook_from_spec(&case["spec"]);
        let result = cropster::parse_workbook(&book, &o);
        let expected = &case["expected"];
        match (result, expected.get("error")) {
            (Err(_), Some(_)) => {}
            (Ok(p), None) => {
                let want = expected.as_object().unwrap();
                if let Some(d) = diff(&p, want) {
                    failures.push(format!("{name}: {d}"));
                } else {
                    check_time_zone_keys(&p);
                }
            }
            (Ok(p), Some(err)) => failures.push(format!("{name}: Rust ok, Python raised {err}; got keys {:?}", p.keys().collect::<Vec<_>>())),
            (Err(err), None) => failures.push(format!("{name}: Rust raised {err}, Python gave a profile")),
        }
    }
    assert!(failures.is_empty(), "{} of {} variants differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

/// Real files: the `.xls` through calamine, and the `.xlsx` with the same content.
#[test]
fn real_files_match_python() {
    let (e, a) = (etypes(), common::alt_etypes());
    let o = opts(&e, &a);
    let names = [
        "en_full",
        "fahrenheit_weights",
        "minimal_general",
        "comments_at_index_1",
        "lang_0",
        "lang_2",
        "lang_8",
        "lang_9",
    ];
    for name in names {
        let want_text = read_fixture(&format!("cropster/files/{name}.expected.json"));
        let want: Json = serde_json::from_str(&want_text).unwrap();
        let want = want.as_object().unwrap();
        for ext in ["xls", "xlsx"] {
            let path = fixture(&format!("cropster/files/{name}.{ext}"));
            let p = cropster::import_file(&path, &o).unwrap_or_else(|err| panic!("{name}.{ext}: {err}"));
            if let Some(d) = diff(&p, want) {
                panic!("{name}.{ext}: {d}");
            }
            check_time_zone_keys(&p);
        }
    }
}

#[test]
fn en_full_has_the_expected_shape() {
    let (e, a) = (etypes(), common::alt_etypes());
    let p = cropster::import_file(&fixture("cropster/files/en_full.xls"), &opts(&e, &a)).unwrap();
    assert_eq!(p["roastdate"].as_str(), Some("Thu Jun 6 2019"));
    assert_eq!(p["roastbatchprefix"].as_str(), Some("AB"));
    assert_eq!(p["roastbatchnr"].as_i64(), Some(12));
    assert_eq!(p["mode"].as_str(), Some("C"));
    assert_eq!(p["weight"].to_json(), serde_json::json!([250.0, 212.0, "g"]));
    assert_eq!(p["etypes"].to_json(), serde_json::json!(["Air", "Drum", "Damper", "Burner"]));
}

#[test]
fn missing_file_is_an_io_error() {
    let (e, a) = (etypes(), common::alt_etypes());
    let err = cropster::import_file(Path::new("/nonexistent/cropster.xls"), &opts(&e, &a)).unwrap_err();
    assert!(matches!(err, ImportError::Io { .. }), "{err:?}");
}

#[test]
fn xls_serial_conversion_matches_xlrd() {
    // 2019-06-06 23:11:00 in both date systems
    let serial = 43622.0 + 23.0 / 24.0 + 11.0 / 1440.0;
    let want = chrono::NaiveDate::from_ymd_opt(2019, 6, 6).unwrap().and_hms_opt(23, 11, 0).unwrap();
    assert_eq!(cropster::xl_serial_to_naive(serial, false), Some(want));
    assert_eq!(cropster::xl_serial_to_naive(serial - 1462.0, true), Some(want));
    // a rounded fraction of a second, and zero and negative serials
    assert_eq!(
        cropster::xl_serial_to_naive(43622.0 + 0.999999999, false),
        Some(chrono::NaiveDate::from_ymd_opt(2019, 6, 7).unwrap().and_hms_opt(0, 0, 0).unwrap())
    );
    assert_eq!(cropster::xl_serial_to_naive(0.0, false), None);
    assert_eq!(cropster::xl_serial_to_naive(-1.0, false), None);
}

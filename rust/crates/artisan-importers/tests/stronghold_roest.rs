//! Stronghold XLSX and ROEST CSV: comparison with the Python extractors.
//!
//! Each input file in `tests/fixtures/{stronghold,roest}` (and `edge/`) has:
//! - `<stem>.python.json`: the output of the unmodified Python extractor, from
//!   `tests/fixtures/tools/harness.py`. Checked in full: the same keys in the same
//!   order and the same values. `{"error": ...}` means the import must fail.
//! - `<stem>.expected.json` (samples only): the Artisan reference export. Checked
//!   the way `src/test/sanity/test_import.py` checks it: every key we produce must be
//!   in the reference, values are compared approximately, and the special events and
//!   extra-device lists are normalised first, as the test does.

use std::fs;
use std::path::{Path, PathBuf};

use artisan_importers::cropster::{Cell, Sheet, Workbook};
use artisan_importers::{roest, stronghold, ImportError, ImportOptions, Profile};
use serde_json::{json, Value as Json};

/// The mocks of `src/test/sanity/test_import.py`.
const ETYPES: [&str; 5] = ["Air", "Drum", "Damper", "Burner", "--"];
const ALT_ETYPES: [&str; 5] = ["Fan", "Drum", "Cooling", "Heater", "--"];
/// The number of extra devices the sanity test pads to.
const NLCDS: usize = 10;

fn event_value(v: i64) -> f64 {
    if v == 0 {
        0.0
    } else if v >= 1 {
        v as f64 / 10.0 + 1.0
    } else {
        v as f64 / 10.0 - 1.0
    }
}

fn opts<'a>(etypes: &'a [String], alt: &'a [String]) -> ImportOptions<'a> {
    ImportOptions { etypes_default: etypes, alt_etypes_default: alt, event_value: &event_value }
}

fn mocks() -> (Vec<String>, Vec<String>) {
    (ETYPES.iter().map(|s| s.to_string()).collect(), ALT_ETYPES.iter().map(|s| s.to_string()).collect())
}

fn fixtures(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

/// Input files with the given extension directly in `rel` (not in subfolders).
fn inputs(rel: &str, ext: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(fixtures(rel))
        .unwrap_or_else(|e| panic!("reading {rel}: {e}"))
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == ext))
        .collect();
    files.sort();
    files
}

/// `<stem><suffix>` next to `path`, e.g. `profile_X1.python.json`.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let stem = path.file_stem().unwrap().to_str().unwrap();
    path.with_file_name(format!("{stem}{suffix}"))
}

fn read_json(path: &Path) -> Json {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parsing {}: {e}", path.display()))
}

/// Imports a Stronghold or ROEST input with the matching importer.
fn import(kind: &str, path: &Path, o: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    match kind {
        "stronghold" => stronghold::import_file(path, o),
        "roest" => roest::import_file(path, o),
        other => panic!("unknown importer {other}"),
    }
}

/// Numbers compare as f64 (Python's int and float compare equal in the test), other
/// values exactly. Floats agree within 1e-9 relative, as the sanity test's approx does.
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

fn as_json(profile: &Profile) -> Vec<(String, Json)> {
    profile.iter().map(|(k, v)| (k.clone(), v.to_json())).collect()
}

/// The normalisation of `test_import.py`: special events sorted by index (stably), and
/// the extra-device visibility/delta/fill lists padded or cut to `NLCDS`.
fn test_import_view(mut keys: Vec<(String, Json)>) -> Vec<(String, Json)> {
    let get = |keys: &Vec<(String, Json)>, k: &str| keys.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    if let (Some(Json::Array(ev)), Some(Json::Array(ty)), Some(Json::Array(st)), Some(Json::Array(va))) = (
        get(&keys, "specialevents"),
        get(&keys, "specialeventstype"),
        get(&keys, "specialeventsStrings"),
        get(&keys, "specialeventsvalue"),
    ) {
        let mut packed: Vec<(Json, Json, Json, Json)> = (0..ev.len())
            .map(|i| (ev[i].clone(), ty[i].clone(), st[i].clone(), va[i].clone()))
            .collect();
        packed.sort_by(|a, b| a.0.as_i64().cmp(&b.0.as_i64()));
        let set = |keys: &mut Vec<(String, Json)>, k: &str, v: Vec<Json>| {
            if let Some(slot) = keys.iter_mut().find(|(n, _)| n == k) {
                slot.1 = Json::Array(v);
            }
        };
        set(&mut keys, "specialevents", packed.iter().map(|t| t.0.clone()).collect());
        set(&mut keys, "specialeventstype", packed.iter().map(|t| t.1.clone()).collect());
        set(&mut keys, "specialeventsStrings", packed.iter().map(|t| t.2.clone()).collect());
        set(&mut keys, "specialeventsvalue", packed.iter().map(|t| t.3.clone()).collect());
    }
    for (tag, default) in [
        ("extraLCDvisibility1", json!(false)),
        ("extraLCDvisibility2", json!(false)),
        ("extraCurveVisibility1", json!(true)),
        ("extraCurveVisibility2", json!(true)),
        ("extraDelta1", json!(false)),
        ("extraDelta2", json!(false)),
        ("extraFill1", json!(0)),
        ("extraFill2", json!(0)),
    ] {
        if let Some((_, Json::Array(items))) = keys.iter_mut().find(|(n, _)| n == tag) {
            items.truncate(NLCDS);
            while items.len() < NLCDS {
                items.push(default.clone());
            }
        }
    }
    keys
}

/// `test_import.py`: every produced key is in the reference, and each value matches.
fn assert_like_test_import(name: &str, profile: &Profile, reference: &Json) {
    let reference = reference.as_object().unwrap();
    for (key, value) in test_import_view(as_json(profile)) {
        assert!(reference.contains_key(&key), "{name}: key {key} is not in the reference");
        let want = &reference[&key];
        assert!(approx_eq(&value, want), "{name}: {key}: got {value}, reference {want}");
    }
}

/// The full Python output: keys in order, values equal.
fn assert_python_parity(name: &str, profile: &Profile, python: &Json) {
    let got = as_json(profile);
    let got_keys: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
    let want_keys: Vec<&str> = python["keys"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
    assert_eq!(got_keys, want_keys, "{name}: keys (order matters for the .alog output)");
    for (key, value) in &got {
        let want = &python["values"][key.as_str()];
        assert!(approx_eq(value, want), "{name}: {key}: got {value}, Python gave {want}");
    }
}

/// Runs one fixture against its `.python.json`: the import must fail when Python raised.
fn check_against_python(kind: &str, path: &Path) {
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    let python = read_json(&sibling(path, ".python.json"));
    let (e, a) = mocks();
    let result = import(kind, path, &opts(&e, &a));
    if let Some(error) = python.get("error") {
        assert!(result.is_err(), "{name}: Python raised {error}, the import succeeded");
    } else {
        let profile = result.unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_python_parity(&name, &profile, &python);
    }
}

#[test]
fn stronghold_samples_match_artisan_json_like_test_import() {
    let files = inputs("stronghold", "xlsx");
    assert_eq!(files.len(), 9, "the nine Stronghold samples");
    let (e, a) = mocks();
    for path in files {
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let profile = stronghold::import_file(&path, &opts(&e, &a)).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_like_test_import(&name, &profile, &read_json(&sibling(&path, ".expected.json")));
    }
}

#[test]
fn stronghold_samples_match_python_extractor() {
    for path in inputs("stronghold", "xlsx") {
        check_against_python("stronghold", &path);
    }
}

#[test]
fn stronghold_edge_cases_match_python_extractor() {
    let files = inputs("stronghold/edge", "xlsx");
    assert_eq!(files.len(), 6);
    for path in files {
        check_against_python("stronghold", &path);
    }
}

#[test]
fn roest_samples_match_artisan_json_like_test_import() {
    let files = inputs("roest", "csv");
    assert_eq!(files.len(), 2, "the two ROEST samples");
    let (e, a) = mocks();
    for path in files {
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let profile = roest::import_file(&path, &opts(&e, &a)).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_like_test_import(&name, &profile, &read_json(&sibling(&path, ".expected.json")));
    }
}

#[test]
fn roest_samples_match_python_extractor() {
    for path in inputs("roest", "csv") {
        check_against_python("roest", &path);
    }
}

#[test]
fn roest_edge_cases_match_python_extractor() {
    let files = inputs("roest/edge", "csv");
    assert_eq!(files.len(), 10);
    for path in files {
        check_against_python("roest", &path);
    }
}

#[test]
fn roest_title_and_batch_come_from_the_file_name() {
    let (e, a) = mocks();
    let text = "Time,Event,Air temp (°C),Bean temp (°C)\n0,Charge,190,187\n";
    let p = roest::parse(text, "Glosli - Batch 995.csv", &opts(&e, &a)).unwrap();
    assert_eq!(p["title"].as_str(), Some("Glosli"));
    assert_eq!(p["roastbatchnr"].as_i64(), Some(995));
    let p = roest::parse(text, "roast.csv", &opts(&e, &a)).unwrap();
    assert!(!p.contains_key("title") && !p.contains_key("roastbatchnr"));
}

#[test]
fn roest_bom_is_dropped_like_utf8_sig() {
    let (e, a) = mocks();
    let text = "Time,Event,Air temp (°C)\n0,Charge,190\n";
    let with_bom = format!("\u{feff}{text}");
    assert_eq!(
        as_json(&roest::parse(&with_bom, "x.csv", &opts(&e, &a)).unwrap()),
        as_json(&roest::parse(text, "x.csv", &opts(&e, &a)).unwrap())
    );
}

#[test]
fn roest_missing_event_column_fails_like_python_keyerror() {
    let (e, a) = mocks();
    let err = roest::parse("Time,Air temp (°C)\n0,190\n", "x.csv", &opts(&e, &a)).unwrap_err();
    assert!(matches!(err, ImportError::Value(ref m) if m.contains("'Event'")), "{err:?}");
}

#[test]
fn roest_row_of_another_width_fails_like_zip_strict() {
    let (e, a) = mocks();
    let err = roest::parse("Time,Event\n0,Charge\n1000\n", "x.csv", &opts(&e, &a)).unwrap_err();
    assert!(matches!(err, ImportError::Value(_)), "{err:?}");
}

#[test]
fn roest_empty_input_has_no_header() {
    let (e, a) = mocks();
    assert!(matches!(roest::parse("", "x.csv", &opts(&e, &a)), Err(ImportError::NoHeader)));
}

#[test]
fn roest_blank_line_is_skipped_unlike_python() {
    // Python's csv.reader yields [] for the blank line, which fails the zip(strict=True).
    // The csv reader here skips blank lines (see lib.rs), so the import succeeds.
    let (e, a) = mocks();
    let text = "Time,Event,Air temp (°C)\n0,Charge,190\n\n1000,N/A,191\n";
    let p = roest::parse(text, "x.csv", &opts(&e, &a)).unwrap();
    assert_eq!(p["timex"].to_json(), json!([0.0, 1.0]));
}

#[test]
fn stronghold_workbook_without_sheets_fails() {
    let (e, a) = mocks();
    let err = stronghold::parse_workbook(&Workbook::new(vec![]), "x.xlsx", &opts(&e, &a)).unwrap_err();
    assert!(matches!(err, ImportError::Value(_)), "{err:?}");
}

#[test]
fn stronghold_unknown_width_keeps_only_the_defaults() {
    let (e, a) = mocks();
    let row = vec![Cell::Number(1.0); 11];
    let sheet = Sheet::new("Sheet1", vec![row.clone(), row]);
    let p = stronghold::parse_workbook(&Workbook::new(vec![sheet]), "x.xlsx", &opts(&e, &a)).unwrap();
    let keys: Vec<&str> = p.keys().map(String::as_str).collect();
    assert_eq!(keys, ["roastertype", "roasterheating"]);
}

#[test]
fn stronghold_time_cells_must_be_text() {
    // a numeric Time cell is skipped (Python's str(number) has no ':' or 'h')
    let (e, a) = mocks();
    let header: Vec<Cell> = ["Time", "ET", "BT", "IT", "", "Air", "Halogen", "DrumSpeed", "Note"]
        .iter()
        .map(|s| Cell::Text((*s).to_owned()))
        .collect();
    let num_row: Vec<Cell> = (0..9).map(|_| Cell::Number(1.0)).collect();
    let text_row: Vec<Cell> = ["00:05", "150", "60", "200", "", "1", "1", "1", ""]
        .iter()
        .map(|s| if s.is_empty() { Cell::Empty } else { Cell::Text((*s).to_owned()) })
        .collect();
    let sheet = Sheet::new("S", vec![header, num_row, text_row]);
    let p = stronghold::parse_workbook(&Workbook::new(vec![sheet]), "x.xlsx", &opts(&e, &a)).unwrap();
    assert_eq!(p["timex"].to_json(), json!([5]));
}

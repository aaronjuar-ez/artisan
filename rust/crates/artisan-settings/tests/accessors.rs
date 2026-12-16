//! Typed accessors checked against Artisan's own `util.py` (toInt, toFloat, toBool,
//! toString, toStringList, toList) run on the same Qt-written file. See `tests/fixtures`.

use artisan_settings::Settings;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn parse_py_float(s: &str) -> f64 {
    match s {
        "inf" => f64::INFINITY,
        "-inf" => f64::NEG_INFINITY,
        "nan" => f64::NAN,
        other => other.parse().unwrap_or_else(|_| panic!("bad float {other}")),
    }
}

fn same_float(got: f64, want: f64) -> bool {
    (got.is_nan() && want.is_nan()) || got == want
}

#[test]
fn accessors_match_artisan_python() {
    let bytes = std::fs::read(format!("{FIX}artisan_coercion.ini")).unwrap();
    let settings = Settings::from_ini_bytes(&bytes);
    let refs: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{FIX}artisan_coercion.json")).unwrap())
            .unwrap();
    let mut checked = 0;
    for rec in refs.as_array().unwrap() {
        let key = rec["key"].as_str().unwrap();
        let ctx = |what: &str| format!("{key} {what}");
        assert_eq!(settings.get_i64(key, 0), rec["int"].as_i64().unwrap(), "{}", ctx("int"));
        let want_f = parse_py_float(rec["float"].as_str().unwrap());
        assert!(same_float(settings.get_f64(key, 0.0), want_f), "{}", ctx("float"));
        assert_eq!(settings.get_bool(key, false), rec["bool"].as_bool().unwrap(), "{}", ctx("bool"));
        if let Some(strlist) = rec.get("strlist") {
            let want: Vec<String> = strlist.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
            assert_eq!(settings.get_str_list(key, &[]), want, "{}", ctx("strlist"));
            let ints: Vec<i64> = rec["int_elems"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
            assert_eq!(settings.get_i64_list(key, &[]), ints, "{}", ctx("int_elems"));
            let floats: Vec<f64> = rec["float_elems"].as_array().unwrap().iter().map(|v| parse_py_float(v.as_str().unwrap())).collect();
            let got = settings.get_f64_list(key, &[]);
            assert_eq!(got.len(), floats.len(), "{}", ctx("float_elems len"));
            for (g, w) in got.iter().zip(floats) {
                assert!(same_float(*g, w), "{}", ctx("float_elems"));
            }
            if let Some(b) = rec.get("bool_elems") {
                let bools: Vec<bool> = b.as_array().unwrap().iter().map(|v| v.as_bool().unwrap()).collect();
                assert_eq!(settings.get_bool_list(key, &[]), bools, "{}", ctx("bool_elems"));
            }
        }
        // str(x) is compared when Python's form is reproduced exactly (scalars and all-text lists).
        let want_str = rec["str"].as_str().unwrap();
        if rec.get("strlist").is_none() || want_str.starts_with("['") || want_str == "[]" {
            assert_eq!(settings.get_str(key, "?"), want_str, "{}", ctx("str"));
        }
        checked += 1;
    }
    assert!(checked >= 55, "only {checked} records");
}

#[test]
fn missing_keys_use_defaults() {
    let s = Settings::new();
    assert_eq!(s.get_i64("nope", 7), 7);
    assert_eq!(s.get_f64("nope", 1.5), 1.5);
    assert!(s.get_bool("nope", true));
    assert_eq!(s.get_str("nope", "d"), "d");
    assert_eq!(s.get_str_list("nope", &["a", "b"]), vec!["a", "b"]);
    assert_eq!(s.get_i64_list("nope", &[1, 2]), vec![1, 2]);
}

#[test]
fn coercion_spot_checks() {
    let s = Settings::from_ini_bytes(b"[General]\nr=42.7\nh=-42.5\nw=  9  \nb=yes\nn=no\ne=@Invalid()\n");
    assert_eq!(s.get_i64("r", 0), 43);
    assert_eq!(s.get_i64("h", 0), -42, "round half to even");
    assert_eq!(s.get_i64("w", 0), 9);
    assert!(s.get_bool("b", false));
    assert!(!s.get_bool("n", true));
    // An @Invalid() value reads as None: toInt(None)=0, toString(None)='None'.
    assert_eq!(s.get_i64("e", 5), 0);
    assert_eq!(s.get_str("e", "x"), "None");
}

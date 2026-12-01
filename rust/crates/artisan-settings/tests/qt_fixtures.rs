//! Byte-for-byte checks against files written by Qt 6.12 (PyQt6 QSettings, IniFormat).

use artisan_settings::{double_to_text, Settings, Theme, Value};

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FIX}{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
}


/// Compares bytes and, on failure, reports the first differing line rather than a byte dump.
fn assert_same(label: &str, got: &[u8], want: &[u8]) {
    if got == want {
        return;
    }
    let g = String::from_utf8_lossy(got);
    let w = String::from_utf8_lossy(want);
    let gl: Vec<&str> = g.split('\n').collect();
    let wl: Vec<&str> = w.split('\n').collect();
    for (i, (a, b)) in gl.iter().zip(wl.iter()).enumerate() {
        if a != b {
            panic!("{label}: first difference at line {}:\n  got:  {a:?}\n  want: {b:?}", i + 1);
        }
    }
    panic!("{label}: lengths differ: got {} lines, want {}", gl.len(), wl.len());
}

fn hex_decode(h: &str) -> Vec<u8> {
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
        .collect()
}

/// Parses a `tsv` line `index<TAB>hex` into the hex payload.
fn tsv_hex_column(name: &str, column: usize) -> Vec<String> {
    let text = String::from_utf8(fixture(name)).unwrap();
    text.lines()
        .map(|l| l.split('\t').nth(column).unwrap().to_string())
        .collect()
}

#[test]
fn values_read_back_as_written() {
    let settings = Settings::from_ini_bytes(&fixture("qt_values.ini"));
    let hexes = tsv_hex_column("qt_values.tsv", 1);
    for (i, h) in hexes.iter().enumerate() {
        let expected = String::from_utf8(hex_decode(h)).unwrap();
        let got = settings.value(&format!("k{i:03}")).expect("key present");
        assert_eq!(got.py_str(), expected, "value {i}");
    }
}

#[test]
fn values_written_match_qt_bytes() {
    let mut settings = Settings::new();
    for (i, h) in tsv_hex_column("qt_values.tsv", 1).iter().enumerate() {
        let expected = String::from_utf8(hex_decode(h)).unwrap();
        settings.set_str(&format!("k{i:03}"), &expected);
    }
    assert_same("values", &settings.to_ini_bytes(), &fixture("qt_values.ini"));
}

#[test]
fn values_file_round_trips() {
    let original = fixture("qt_values.ini");
    assert_same("values", &Settings::from_ini_bytes(&original).to_ini_bytes(), &original);
}

#[test]
fn keys_escape_like_qt() {
    let text = String::from_utf8(fixture("qt_keys.tsv")).unwrap();
    let keys: Vec<String> = text
        .lines()
        .map(|l| String::from_utf8(hex_decode(l.split('\t').nth(1).unwrap())).unwrap())
        .collect();
    let settings = Settings::from_ini_bytes(&fixture("qt_keys.ini"));
    assert_eq!(settings.len(), keys.len());
    for (i, key) in keys.iter().enumerate() {
        assert!(settings.contains(key), "key {i} ({key:?}) missing after reading");
    }
    let mut written = Settings::new();
    for (i, key) in keys.iter().enumerate() {
        written.set_i64(key, i as i64);
    }
    assert_same("keys", &written.to_ini_bytes(), &fixture("qt_keys.ini"));
}

#[test]
fn doubles_format_like_qt() {
    let text = String::from_utf8(fixture("qt_doubles.tsv")).unwrap();
    let mut checked = 0;
    for line in text.lines() {
        let (bits_hex, expected) = line.split_once('\t').unwrap();
        let bits = u64::from_str_radix(bits_hex, 16).unwrap();
        let v = f64::from_bits(bits);
        assert_eq!(double_to_text(v), expected, "bits {bits_hex}");
        checked += 1;
    }
    assert!(checked > 3000);
}

#[test]
fn qt_written_mixed_files_round_trip() {
    for name in [
        "qt_mixed_types.ini",
        "qt_groups_escapes.ini",
        "qt_floats_lists.ini",
        "qt_typed.ini",
    ] {
        let original = fixture(name);
        let parsed = Settings::from_ini_bytes(&original);
        assert_same(name, &parsed.to_ini_bytes(), &original);
    }
}

/// `roest_200.aset` and the shipped `.athm` themes are hand-ordered (not Qt's sorted
/// order, and the theme has a duplicate `[Axis]`). Only their content must survive a round trip.
#[test]
fn hand_ordered_files_keep_content() {
    for name in ["roest_200.aset", "default.athm", "mocha.athm"] {
        let original = fixture(name);
        let parsed = Settings::from_ini_bytes(&original);
        let again = Settings::from_ini_bytes(&parsed.to_ini_bytes());
        assert_eq!(parsed, again, "{name}");
    }
    let original = fixture("roest_200.aset");
    let parsed = Settings::from_ini_bytes(&original);
    let again = Settings::from_ini_bytes(&parsed.to_ini_bytes());
    assert_eq!(parsed, again);
    assert_eq!(parsed.get_str("roastertype_setup", ""), "ROEST 200");
}

#[test]
fn theme_files_keep_colours() {
    let theme = Theme::from_ini_bytes(&fixture("default.athm"));
    let palette = theme.palette();
    assert!(palette.contains_key("canvas"));
    assert!(palette.values().all(|c| c.starts_with('#')));
    assert_eq!(theme.color("BTBColor").as_deref(), Some("#0a5c90"));
    assert_eq!(Value::Text("x".into()).py_str(), "x");
}

//! Typed `AppSettings` read from a Qt-written Artisan-style file, and written back.

use artisan_settings::{AppSettings, Mode, Settings};
use std::collections::BTreeMap;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn load() -> (Vec<u8>, Settings) {
    let bytes = std::fs::read(format!("{FIX}artisan_like.aset")).unwrap();
    let settings = Settings::from_ini_bytes(&bytes);
    (bytes, settings)
}

#[test]
fn reads_typed_values_from_qt_file() {
    let (_, s) = load();
    let a = AppSettings::from_settings(&s);
    assert_eq!(a.mode, Mode::Celsius);
    assert_eq!(a.sampling_interval_ms, 2000);
    assert_eq!(a.phases, vec![150, 160, 190, 205]);
    assert!(!a.phases_button_flag);
    assert!((a.drop_duplicates_limit - 0.25).abs() < 1e-12);
    assert!(a.optimal_smoothing);
    assert!(a.polyfit_ror_calc, "string 'true' read as Artisan toBool");
    assert_eq!(a.autosave_flag, 0);
    assert_eq!(a.autosave_image_format, "SVG");
    assert_eq!(a.autosave_prefix, "Roast ");
    assert_eq!(a.device, 134);
    assert!(a.device_logging);
    assert_eq!(a.elevation, 120);
    assert_eq!(a.comport, "COM7");
    assert_eq!(a.baudrate, 9600);
    assert_eq!(a.parity, "E");
    assert!((a.timeout - 0.75).abs() < 1e-12);
    assert_eq!(a.weight_unit, "g");
    assert_eq!(a.volume_unit, "ml");
    assert_eq!(a.delta_bt_span, 15);
    assert_eq!(a.delta_bt_filter, 5);
    assert!(a.delta_et_flag);
    assert!(!a.delta_bt_flag);
    assert_eq!(a.ror_limit, 60);
    assert_eq!(a.ror_limit_min, -12);
    assert!((a.x_min + 10.5).abs() < 1e-12);
    assert_eq!(a.x_max, 720.0);
    assert_eq!(a.y_max, 300);
    assert_eq!(a.z_min, -5);
    assert!(a.temp_grid);
    assert_eq!(a.alarms_file, "/home/user/alarms.alog");
    assert_eq!(a.alarm_popup_timeout, 7);
    assert_eq!(a.events_button_flag, 1);
    assert!(a.clamp_events);
    assert_eq!(a.events_label_chars, 9);
    // Keys missing from the file keep Artisan's defaults.
    assert_eq!(a.delta_et_span, 20);
    assert_eq!(a.legend_loc, 4);
}

#[test]
fn palette_merges_file_colours_over_defaults() {
    let (_, s) = load();
    let a = AppSettings::from_settings(&s);
    assert_eq!(a.palette["canvas"], "#101010");
    assert_eq!(a.palette["bt"], "#1f4fd6");
    assert_eq!(a.palette["et"], "#d9361e");
    assert_eq!(a.palette["background"], "#ffffff", "not in file, default kept");
    assert_eq!(a.palette.len(), AppSettings::default().palette.len());
}

#[test]
fn unchanged_struct_writes_back_identical_bytes() {
    let (bytes, s) = load();
    let a = AppSettings::from_settings(&s);
    assert_eq!(a.apply_changes(&s).to_ini_bytes(), bytes);
}

#[test]
fn one_change_touches_one_line_and_keeps_unknown_keys() {
    let (bytes, s) = load();
    let mut a = AppSettings::from_settings(&s);
    a.delta_bt_span = 30;
    let out = a.apply_changes(&s).to_ini_bytes();
    let before = String::from_utf8(bytes).unwrap();
    let after = String::from_utf8(out).unwrap();
    let changed: Vec<(&str, &str)> = before
        .lines()
        .zip(after.lines())
        .filter(|(x, y)| x != y)
        .collect();
    assert_eq!(changed, vec![("DeltaSpan=15", "DeltaSpan=30")]);
    assert_eq!(before.lines().count(), after.lines().count());
    assert!(after.contains("unknown_future_key=\"kept, please\""));
    assert!(after.contains("System]\nartisan_version=3.0.0"));
}

#[test]
fn palette_change_round_trips() {
    let (_, s) = load();
    let mut a = AppSettings::from_settings(&s);
    a.palette.insert("bt".into(), "#000001".into());
    let out = a.apply_changes(&s);
    let again = AppSettings::from_settings(&Settings::from_ini_bytes(&out.to_ini_bytes()));
    assert_eq!(again.palette["bt"], "#000001");
    assert_eq!(again, a);
}

#[test]
fn write_all_then_read_is_stable() {
    let (_, s) = load();
    let a = AppSettings::from_settings(&s);
    let full = a.write_all(&s);
    let bytes = full.to_ini_bytes();
    let again = AppSettings::from_settings(&Settings::from_ini_bytes(&bytes));
    assert_eq!(again, a);
    // The full save keeps unknown keys too.
    assert!(full.contains("unknown_future_key"));
}

#[test]
fn defaults_match_artisan_python() {
    let a = AppSettings::from_settings(&Settings::new());
    assert_eq!(a, AppSettings::default());
    assert_eq!(a.mode, Mode::Fahrenheit);
    assert_eq!(a.sampling_interval_ms, 1000);
    assert_eq!(a.phases, vec![300, 300, 390, 450]);
    assert_eq!(a.ror_limit, 81, "45 C/min in F/min");
    assert_eq!(a.ror_limit_min, -18);
    assert_eq!(a.delta_bt_filter, 7);
    assert_eq!(a.delta_bt_span, 20);
    assert_eq!(a.baudrate, 115_200);
    assert_eq!(a.timeout, 0.4);
    assert_eq!(a.weight_unit, "Kg");
    assert_eq!(a.palette["canvas"], "#f8f8f8");
    let expected: BTreeMap<&str, &str> = [("bt", "#0a5c90"), ("et", "#cc0f50")].into_iter().collect();
    for (k, v) in expected {
        assert_eq!(a.palette[k], v);
    }
}

#[test]
fn unknown_unit_falls_back_to_default() {
    let s = Settings::from_ini_bytes(b"[Units]\nweight=stone\nvolume=bucket\n");
    let a = AppSettings::from_settings(&s);
    assert_eq!(a.weight_unit, "Kg");
    assert_eq!(a.volume_unit, "l");
}

//! Loads the sample profiles in `src/test/data` through the public API.
use artisan_ffi::{
    convert_temperature, default_analysis_settings, format_duration, EventKind, FileFormat,
    RoastProfile, TempUnit,
};

fn sample(name: &str) -> String {
    format!("{}/../../../src/test/data/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn loads_all_three_formats() {
    let alog = RoastProfile::from_file(sample("profile1.alog")).unwrap();
    let json = RoastProfile::from_file(sample("profile1.json")).unwrap();
    let csv = RoastProfile::from_file(sample("profile1.csv")).unwrap();
    assert_eq!(alog.summary().title, "Guji Shakiso");
    assert_eq!(json.summary().title, "Guji Shakiso");
    assert_eq!(csv.summary().title, "Imported CSV");
    assert_eq!(alog.summary().roaster, "Probat LG3");
    assert!((alog.summary().weight_in_g - 2000.0).abs() < 1e-6);
    // roastepoch is the true instant (Artisan wrote 17:32:08 local, UTC+2).
    assert_eq!(alog.summary().roast_date, "2025-05-30T15:32:08Z");
    // CSV keeps the header wall time ("Date:30.05.2025 ... Time:17:32") without a zone.
    assert!(csv.summary().roast_date.starts_with("2025-05-30T17:32"), "{}", csv.summary().roast_date);
}

#[test]
fn analysis_series_are_equal_length_and_consistent() {
    for name in ["profile1.alog", "profile1.json", "profile1.csv"] {
        let p = RoastProfile::from_file(sample(name)).unwrap();
        let a = p.analyze(default_analysis_settings());
        let n = a.series.time_s.len();
        assert!(n > 1000, "{name}: {n} samples");
        assert_eq!(a.series.et.len(), n);
        assert_eq!(a.series.bt.len(), n);
        assert_eq!(a.series.ror_et.len(), n);
        assert_eq!(a.series.ror_bt.len(), n);
        let kinds: Vec<EventKind> = a.events.iter().map(|e| e.kind).collect();
        assert!(kinds.contains(&EventKind::Charge), "{name}");
        assert!(kinds.contains(&EventKind::Drop), "{name}");
        let charge = a.events.iter().find(|e| e.kind == EventKind::Charge).unwrap();
        assert_eq!(charge.time_s, 0.0, "{name}: times are relative to CHARGE");
    }
}

#[test]
fn phases_and_dtr() {
    let p = RoastProfile::from_file(sample("profile1.alog")).unwrap();
    let a = p.analyze(default_analysis_settings());
    assert_eq!(a.phases.len(), 3);
    let names: Vec<&str> = a.phases.iter().map(|ph| ph.name.as_str()).collect();
    assert_eq!(names, ["Drying", "Maillard", "Development"]);
    let total: f64 = a.phases.iter().map(|ph| ph.percent).sum();
    assert!((total - 100.0).abs() < 0.5, "percent sum {total}");
    assert!(
        (10.0..=30.0).contains(&a.statistics.dtr_percent),
        "DTR {}",
        a.statistics.dtr_percent
    );
    assert!(a.statistics.total_time_s > 500.0);
    assert!(a.statistics.turning_point_time_s > 0.0 && a.statistics.turning_point_time_s < 180.0);
}

#[test]
fn ror_is_mostly_in_a_sane_range() {
    let p = RoastProfile::from_file(sample("profile1.alog")).unwrap();
    let a = p.analyze(default_analysis_settings());
    let roast: Vec<f64> = a
        .series
        .ror_bt
        .iter()
        .zip(&a.series.time_s)
        .filter(|(_, t)| **t >= 0.0 && **t <= a.statistics.drop_time_s)
        .map(|(r, _)| *r)
        .filter(|r| r.is_finite())
        .collect();
    assert!(roast.len() > 400);
    let sane = roast.iter().filter(|r| (-60.0..=60.0).contains(*r)).count();
    assert!(sane as f64 / roast.len() as f64 > 0.9, "sane {sane}/{}", roast.len());
    // RoR before CHARGE and after DROP is undefined.
    assert!(a.series.ror_bt.iter().zip(&a.series.time_s).all(|(r, t)| !(*t < 0.0 && r.is_finite())));
}

#[test]
fn fahrenheit_analysis_converts_temperatures() {
    let p = RoastProfile::from_file(sample("profile1.alog")).unwrap();
    let c = p.analyze(default_analysis_settings());
    let mut f_settings = default_analysis_settings();
    f_settings.unit = TempUnit::Fahrenheit;
    let f = p.analyze(f_settings);
    assert_eq!(f.unit, TempUnit::Fahrenheit);
    let expect = convert_temperature(c.statistics.drop_bt, TempUnit::Celsius, TempUnit::Fahrenheit);
    assert!((f.statistics.drop_bt - expect).abs() < 1e-6);
}

#[test]
fn export_import_round_trips() {
    let original = RoastProfile::from_file(sample("profile1.alog")).unwrap();
    let base = original.analyze(default_analysis_settings());

    for format in [FileFormat::Alog, FileFormat::Json] {
        let bytes = original.export(format).unwrap();
        let back = RoastProfile::from_bytes(bytes, format).unwrap();
        let a = back.analyze(default_analysis_settings());
        assert_eq!(back.summary().title, "Guji Shakiso");
        assert_eq!(a.series.bt.len(), base.series.bt.len(), "{format:?}");
        assert_eq!(a.events, base.events, "{format:?}");
    }

    let bytes = original.export(FileFormat::Csv).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.starts_with("Date:30.05.2025\tUnit:C\tCHARGE:13:54\t"), "header: {}", text.lines().next().unwrap());
    let back = RoastProfile::from_bytes(bytes, FileFormat::Csv).unwrap();
    let a = back.analyze(default_analysis_settings());
    let charge = a.events.iter().find(|e| e.kind == EventKind::Charge).unwrap();
    let drop = a.events.iter().find(|e| e.kind == EventKind::Drop).unwrap();
    let base_drop = base.events.iter().find(|e| e.kind == EventKind::Drop).unwrap();
    assert_eq!(charge.time_s, 0.0);
    // CSV stores whole seconds, so the drop time moves by at most half a second.
    assert!((drop.time_s - base_drop.time_s).abs() <= 1.0, "drop {} vs {}", drop.time_s, base_drop.time_s);
    assert_eq!(a.events.len(), base.events.len());
}

#[test]
fn set_title_survives_export() {
    let p = RoastProfile::from_file(sample("profile1.json")).unwrap();
    p.set_title("Renamed".into());
    let back = RoastProfile::from_bytes(p.export(FileFormat::Alog).unwrap(), FileFormat::Alog).unwrap();
    assert_eq!(back.title(), "Renamed");
}

#[test]
fn detect_format_by_name_and_content() {
    let csv = std::fs::read(sample("profile1.csv")).unwrap();
    assert_eq!(artisan_ffi::detect_format("roast.CSV".into(), vec![]), Some(FileFormat::Csv));
    assert_eq!(artisan_ffi::detect_format("roast".into(), csv), Some(FileFormat::Csv));
}

#[test]
fn helpers() {
    assert_eq!(format_duration(125.4), "2:05");
    assert_eq!(format_duration(0.0), "0:00");
    assert_eq!(format_duration(-65.0), "-1:05");
    assert_eq!(format_duration(f64::NAN), "--:--");
    assert!((convert_temperature(100.0, TempUnit::Celsius, TempUnit::Fahrenheit) - 212.0).abs() < 1e-9);
    assert!((convert_temperature(212.0, TempUnit::Fahrenheit, TempUnit::Celsius) - 100.0).abs() < 1e-9);
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    assert!(RoastProfile::from_bytes(b"{'a': ".to_vec(), FileFormat::Alog).is_err());
    assert!(RoastProfile::from_bytes(vec![0xff, 0xfe], FileFormat::Json).is_err());
    assert!(RoastProfile::from_file("/nonexistent/x.alog".into()).is_err());
    let empty = RoastProfile::from_bytes(b"{}".to_vec(), FileFormat::Json).unwrap();
    let a = empty.analyze(default_analysis_settings());
    assert!(a.series.time_s.is_empty() && a.phases.is_empty());
    assert!(empty.summary().duration_s.is_nan());
}

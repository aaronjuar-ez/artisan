//! Records a simulated roast through the public API and checks the result.
use artisan_ffi::{
    default_analysis_settings, EventKind, FileFormat, RoastProfile, RoastRecorder, SimulatorDevice,
    TempUnit,
};

#[test]
fn simulated_roast_is_recorded_and_analysed() {
    let sim = SimulatorDevice::new(TempUnit::Celsius, 42);
    let rec = RoastRecorder::new("Simulated".into(), TempUnit::Celsius);
    let settings = default_analysis_settings();
    let charge_t = sim.charge_time_s();
    assert!((charge_t - 30.0).abs() < 1e-9);

    let marks = [
        (charge_t, EventKind::Charge),
        (330.0, EventKind::DryEnd),
        (570.0, EventKind::FcStart),
        (690.0, EventKind::Drop),
    ];
    let mut readout = None;
    for step in 0..=720u32 {
        let t = f64::from(step);
        let s = sim.sample(t);
        readout = Some(rec.push_sample(t, s.et, s.bt, settings.clone()));
        for (at, kind) in marks {
            if (t - at).abs() < 1e-9 {
                assert!(rec.mark_event(kind).is_some(), "mark {kind:?} at {t}");
            }
        }
    }
    let r = readout.unwrap();
    assert!(r.charged && r.dropped);
    assert_eq!(rec.sample_count(), 721);
    assert!(r.bt.is_finite() && r.et.is_finite());

    let a = rec.analysis(settings);
    assert_eq!(a.phases.len(), 3, "phases: {:?}", a.phases.iter().map(|p| &p.name).collect::<Vec<_>>());
    let total: f64 = a.phases.iter().map(|p| p.percent).sum();
    assert!((total - 100.0).abs() < 0.5);
    assert!(a.statistics.turning_point_bt > 80.0 && a.statistics.turning_point_bt < 100.0);

    // The recorded profile saves and reloads as Artisan's .alog.
    let profile = rec.to_profile();
    let bytes = profile.export(FileFormat::Alog).unwrap();
    let back = RoastProfile::from_bytes(bytes, FileFormat::Alog).unwrap();
    assert_eq!(back.summary().title, "Simulated");
    assert_eq!(back.analyze(default_analysis_settings()).phases.len(), 3);
}

#[test]
fn recorder_rejects_out_of_order_marks_and_resets() {
    let rec = RoastRecorder::new("x".into(), TempUnit::Celsius);
    let settings = default_analysis_settings();
    assert!(rec.mark_event(EventKind::Charge).is_none(), "no samples yet");
    rec.push_sample(0.0, 200.0, 150.0, settings.clone());
    // Like Artisan, the engine needs at least two readings before an event can be set.
    assert!(rec.mark_event(EventKind::Charge).is_none(), "one reading only");
    rec.push_sample(0.5, 200.0, 150.0, settings.clone());
    assert!(rec.mark_event(EventKind::Drop).is_none(), "DROP before CHARGE");
    assert!(rec.mark_event(EventKind::Charge).is_some());
    rec.push_sample(1.0, 200.0, 149.0, settings.clone());
    assert!(rec.mark_event(EventKind::Drop).is_some());
    rec.clear_event(EventKind::Charge);
    rec.reset();
    assert_eq!(rec.sample_count(), 0);
}

#[test]
fn fahrenheit_recorder_reports_in_settings_unit() {
    let rec = RoastRecorder::new("f".into(), TempUnit::Fahrenheit);
    let mut settings = default_analysis_settings();
    settings.unit = TempUnit::Celsius;
    let r = rec.push_sample(0.0, 392.0, 212.0, settings); // 200 °C, 100 °C
    assert!((r.et - 200.0).abs() < 1e-6);
    assert!((r.bt - 100.0).abs() < 1e-6);
    assert!(r.elapsed_s == 0.0);
}

#[test]
fn bean_only_probe_has_no_et_rate() {
    // A BT-only device (e.g. BlueDOT) never reports ET: ΔET must be missing, not 0.
    let rec = RoastRecorder::new("bt only".into(), TempUnit::Celsius);
    let settings = default_analysis_settings();
    let mut last = None;
    for i in 0..60 {
        let t = i as f64;
        last = Some(rec.push_sample(t, f64::NAN, 100.0 + t / 6.0, settings.clone()));
    }
    let r = last.unwrap();
    assert!(r.et.is_nan());
    assert!(r.ror_et.is_nan(), "ΔET was {}", r.ror_et);
    assert!(r.ror_bt.is_finite() && (r.ror_bt - 10.0).abs() < 2.0, "ΔBT was {}", r.ror_bt);
}

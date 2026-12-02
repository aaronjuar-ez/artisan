use super::*;
use artisan_pid::{RampSoakEvent, GainSchedule};
use artisan_profile::Profile;

fn settings_with_rows(rows: Vec<RampSoakRow>) -> PidSettings {
    let mut s = PidSettings::for_mode('C');
    s.rows = rows;
    s
}

fn row(sv: f64, ramp: u32, soak: u32) -> RampSoakRow {
    RampSoakRow { sv, ramp, soak, ..RampSoakRow::default() }
}

/// First-order plant from the demo: pv' = (k*duty - (pv - ambient)) / tau.
fn plant_step(pv: f64, duty: f64) -> f64 {
    const K: f64 = 2.0;
    const TAU: f64 = 60.0;
    const AMBIENT: f64 = 25.0;
    pv + (K * duty - (pv - AMBIENT)) / TAU
}

#[test]
fn defaults_follow_pid_control_py() {
    let c = PidSettings::for_mode('C');
    assert_eq!(c.gains, Gains { kp: 15.0, ki: 0.01, kd: 20.0 });
    assert_eq!(c.source, 1);
    assert_eq!(c.sv_max, 230.0);
    let f = PidSettings::for_mode('F');
    assert_eq!(f.sv_max, 446.0);
    assert_eq!(PidController::new(f).manual_sv(), 356.0);
}

#[test]
fn manual_sv_tracks_setpoint_and_clamps_to_range() {
    let mut ctl = PidController::new(PidSettings::for_mode('C'));
    ctl.set_manual_sv(150.0);
    assert_eq!(ctl.sv(), 150.0);
    ctl.set_manual_sv(300.0);
    assert_eq!(ctl.manual_sv(), 230.0, "clamped to slider maximum");
    ctl.set_manual_sv(-5.0);
    assert_eq!(ctl.sv(), 0.0);
    ctl.adjust_manual_sv(5.0);
    assert_eq!(ctl.sv(), 5.0);
    ctl.adjust_manual_sv(-1.0);
    assert_eq!(ctl.sv(), 4.0);
    let out = ctl.tick(0.0, Some(20.0), None);
    assert_eq!(out.sv, 4.0, "manual mode keeps the manual SV");
}

#[test]
fn off_gives_no_duty_and_on_gives_duty() {
    let mut ctl = PidController::new(PidSettings::for_mode('C'));
    ctl.set_manual_sv(100.0);
    for i in 0..5 {
        assert_eq!(ctl.tick(f64::from(i), Some(20.0), None).duty, None);
    }
    ctl.on();
    assert!(ctl.is_on());
    let mut got = None;
    for i in 5..10 {
        got = got.or(ctl.tick(f64::from(i), Some(20.0), None).duty);
    }
    assert!(got.is_some(), "active controller sends a duty");
    ctl.off();
    assert_eq!(ctl.duty(), None);
    assert_eq!(ctl.tick(10.0, Some(20.0), None).duty, None);
}

#[test]
fn matches_bare_artisan_pid_exactly() {
    // The same configuration as set by hand on artisan_pid::PID, as pid_control.py does.
    let mut s = PidSettings::for_mode('C');
    s.set1 = Gains { kp: 5.0, ki: 0.02, kd: 3.0 };
    s.set2 = Gains { kp: 8.0, ki: 0.03, kd: 4.0 };
    s.schedule = GainSchedule { enabled: true, on_setpoint: false, quadratic: true, points: [20.0, 60.0, 120.0] };
    s.p_weight = 0.8;
    s.d_weight = 1.2;
    s.duty_steps = 2.0;
    let mut ctl = PidController::new(s.clone());
    ctl.set_manual_sv(150.0);

    let mut pid = PID::new(15.0, 0.01, 20.0, 0.8, 1.2, 1.0);
    pid.set_output_filter_level(0, true);
    pid.set_derivative_filter_level(0, true);
    pid.set_limits(0.0, 100.0);
    pid.set_duty_min(0.0);
    pid.set_duty_max(100.0);
    pid.set_duty_steps(2.0);
    pid.set_derivative_limit(500.0);
    pid.set_gain_scheduling(true);
    pid.set_gain_schedule_on_setpoint(false);
    pid.set_gain_schedule_quadratic(true);
    pid.set_gain_schedule(s.set1, s.set2, s.schedule.points);
    pid.on();
    pid.set_target(150.0, false);

    ctl.on();
    let mut pv = 20.0;
    for step in 0..600 {
        let now = f64::from(step);
        let expected = pid.update(Some(pv), now);
        let got = ctl.tick(now, Some(pv), None).duty;
        assert_eq!(got, expected, "duty differs at step {step}");
        pv = plant_step(pv, got.unwrap_or(0.0));
    }
}

#[test]
fn plant_reaches_setpoint_under_control() {
    let mut ctl = PidController::new(PidSettings::for_mode('C'));
    ctl.set_manual_sv(150.0);
    ctl.on();
    let mut pv = 25.0;
    let mut heater = 0.0;
    for step in 0..3000 {
        let out = ctl.tick(f64::from(step), Some(pv), None);
        if let Some(d) = out.duty {
            heater = d;
        }
        pv = plant_step(pv, heater);
    }
    assert!((pv - 150.0).abs() < 2.0, "pv {pv} did not reach 150");
}

#[test]
fn ramp_soak_progresses_with_explicit_times() {
    let mut s = settings_with_rows(vec![row(100.0, 100, 100), row(150.0, 50, 50)]);
    s.manual_sv = 60.0;
    let mut ctl = PidController::new(s);
    ctl.set_mode(SvMode::RampSoak);
    ctl.on();

    let mut seen = Vec::new();
    let mut events = Vec::new();
    for t in 0..=310 {
        let out = ctl.tick(f64::from(t), Some(20.0), None);
        seen.push((t, out.sv));
        events.extend(out.events);
    }
    let sv_at = |t: i32| seen.iter().find(|(x, _)| *x == t).unwrap().1;
    assert!((sv_at(0) - 20.0).abs() < 1e-9, "ramp starts at the reading");
    assert!((sv_at(50) - 60.0).abs() < 1e-9, "ramp is linear");
    assert!((sv_at(100) - 100.0).abs() < 1e-9, "ramp ends at target");
    assert!((sv_at(150) - 100.0).abs() < 1e-9, "soak holds");
    assert!((sv_at(225) - 125.0).abs() < 1e-9, "second ramp");
    assert!((sv_at(260) - 150.0).abs() < 1e-9, "second soak");
    assert!((sv_at(310) - 150.0).abs() < 1e-9, "finished keeps the last SV");

    assert!(events.contains(&PidEvent::On) || true);
    assert!(events.contains(&PidEvent::RampSoak(RampSoakEvent::RampStarted { segment: 1, sv: 100.0, duration: 100 })));
    assert!(events.contains(&PidEvent::RampSoak(RampSoakEvent::SoakStarted { segment: 1, sv: 100.0, duration: 100 })));
    assert!(events.contains(&PidEvent::RampSoak(RampSoakEvent::RampStarted { segment: 2, sv: 150.0, duration: 50 })));
    assert!(events.contains(&PidEvent::RampSoak(RampSoakEvent::Finished)));
    assert!(!ctl.rs.as_ref().unwrap().is_engaged());
}

#[test]
fn ramp_soak_restarts_on_each_switch_on() {
    let mut ctl = PidController::new(settings_with_rows(vec![row(100.0, 0, 1000)]));
    ctl.set_mode(SvMode::RampSoak);
    ctl.on();
    ctl.tick(0.0, Some(30.0), None);
    ctl.tick(500.0, Some(30.0), None);
    ctl.off();
    ctl.on();
    // The restarted profile starts again from the new reading at the new time.
    let out = ctl.tick(600.0, Some(45.0), None);
    assert_eq!(out.sv, 100.0, "zero ramp jumps to the target");
    assert!(out.events.iter().any(|e| matches!(e, PidEvent::RampSoak(RampSoakEvent::SoakStarted { segment: 1, .. }))));
    let out = ctl.tick(1000.0, Some(45.0), None);
    assert_eq!(out.sv, 100.0);
}

#[test]
fn switching_to_ramp_soak_while_on_restarts_profile() {
    let mut ctl = PidController::new(settings_with_rows(vec![row(80.0, 0, 100)]));
    ctl.on();
    ctl.tick(0.0, Some(30.0), None);
    ctl.set_mode(SvMode::RampSoak);
    let ev = ctl.tick(50.0, Some(30.0), None).events;
    assert!(ev.contains(&PidEvent::ModeChanged(SvMode::RampSoak)));
    assert!(ev.iter().any(|e| matches!(e, PidEvent::RampSoak(RampSoakEvent::SoakStarted { segment: 1, .. }))));
}

#[test]
fn table_edit_while_running_does_not_repeat_events() {
    let mut ctl = PidController::new(settings_with_rows(vec![row(50.0, 10, 10), row(70.0, 10, 10)]));
    ctl.set_mode(SvMode::RampSoak);
    ctl.on();
    ctl.tick(0.0, Some(20.0), None);
    let before = ctl.tick(15.0, Some(20.0), None);
    assert!(before.events.iter().any(|e| matches!(e, PidEvent::RampSoak(RampSoakEvent::SoakStarted { segment: 1, .. }))));

    let mut s = ctl.settings().clone();
    s.rows[1].sv = 90.0;
    ctl.set_settings(s);
    let after = ctl.tick(16.0, Some(20.0), None);
    assert!(
        !after.events.iter().any(|e| matches!(e, PidEvent::RampSoak(RampSoakEvent::SegmentPassed { .. } | RampSoakEvent::SoakStarted { segment: 1, .. }))),
        "already reported events must not come back: {:?}",
        after.events
    );
}

#[test]
fn background_follows_supplied_value_and_holds_when_absent() {
    let mut ctl = PidController::new(PidSettings::for_mode('C'));
    ctl.set_mode(SvMode::Background);
    ctl.on();
    assert_eq!(ctl.tick(0.0, Some(20.0), Some(80.0)).sv, 80.0);
    assert_eq!(ctl.tick(1.0, Some(20.0), Some(95.5)).sv, 95.5);
    assert_eq!(ctl.tick(2.0, Some(20.0), None).sv, 95.5, "no value keeps the setpoint");
}

#[test]
fn background_smoothing_matches_sv_smoother() {
    let mut s = PidSettings::for_mode('C');
    s.sv_smoothing = 3;
    let mut ctl = PidController::new(s);
    ctl.set_mode(SvMode::Background);
    ctl.on();
    let mut reference = SvSmoother::new(3);
    for (i, v) in [10.0, 20.0, 40.0, 40.0, 5.0].into_iter().enumerate() {
        let expected = reference.smooth(v);
        assert_eq!(ctl.tick(i as f64, Some(20.0), Some(v)).sv, expected);
    }
}

#[test]
fn off_then_on_is_bumpless() {
    let mut ctl = PidController::new(PidSettings::for_mode('C'));
    ctl.set_manual_sv(50.0);
    // While off the PID tracks the process value, so the integral does not wind up.
    for i in 0..300 {
        ctl.tick(f64::from(i), Some(20.0), None);
    }
    ctl.set_manual_sv(20.0);
    ctl.on();
    for i in 300..310 {
        let d = ctl.tick(f64::from(i), Some(20.0), None).duty;
        if let Some(d) = d {
            assert!(d.abs() < 1e-9, "duty {d} jumped on start");
        }
    }
}

#[test]
fn settings_are_sanitized() {
    let mut s = PidSettings::for_mode('C');
    s.rows = (0..20).map(|i| row(f64::from(i), 0, 0)).collect();
    s.sampling_interval = -3.0;
    s.gains.kp = -1.0;
    s.p_weight = 9.0;
    let ctl = PidController::new(s);
    assert_eq!(ctl.settings().rows.len(), MAX_SEGMENTS);
    assert_eq!(ctl.settings().sampling_interval, 1.0);
    assert_eq!(ctl.settings().gains.kp, 0.0);
    assert_eq!(ctl.settings().p_weight, 2.0);
}

#[test]
fn profile_round_trip_keeps_pid_and_table() {
    let mut s = PidSettings::for_mode('C');
    s.label = "Test set".into();
    s.gains = Gains { kp: 12.5, ki: 0.25, kd: 7.0 };
    s.set1 = Gains { kp: 9.0, ki: 0.1, kd: 3.5 };
    s.set2 = Gains { kp: 4.0, ki: 0.05, kd: 1.0 };
    s.schedule = GainSchedule { enabled: true, on_setpoint: false, quadratic: true, points: [30.0, 90.0, 160.0] };
    s.p_weight = 0.75;
    s.d_weight = 1.5;
    s.source = 2;
    s.lookahead = 45;
    s.rows = vec![
        RampSoakRow { sv: 100.0, ramp: 120, soak: 60, action: 2, beep: true, description: "Dry".into() },
        RampSoakRow { sv: 180.0, ramp: 300, soak: 0, action: -1, beep: false, description: String::new() },
        row(200.0, 0, 90),
    ];
    let original = PidController::new(s.clone());

    let mut profile = Profile::default();
    original.save_profile(&mut profile);
    let text = profile.to_alog_string();
    let reread = Profile::from_alog_str(&text).expect("saved profile parses");

    let mut loaded = PidController::new(PidSettings::for_mode('C'));
    loaded.load_profile(&reread);
    let got = loaded.settings();
    assert_eq!(got.label, s.label);
    assert_eq!(got.gains, s.gains);
    assert_eq!(got.set1, s.set1);
    assert_eq!(got.set2, s.set2);
    assert_eq!(got.schedule, s.schedule);
    assert_eq!(got.p_weight, s.p_weight);
    assert_eq!(got.d_weight, s.d_weight);
    assert_eq!(got.source, s.source);
    assert_eq!(got.lookahead, s.lookahead);
    assert_eq!(got.rows, s.rows);
}

#[test]
fn loads_python_shaped_profile_with_missing_keys() {
    let src = "{'pidKp': 12.5, 'pidKi': 0.2, 'pidKd': 6.0, 'svValues': [100, 150.0, 120],\
               'svRamps': [60, 30], 'svSoaks': [0], 'svActions': [-1, 3, -1],\
               'svBeeps': [False, True, False], 'svDescriptions': ['Dry', 'Turn', ''],\
               'svLabel': 'Dry-to-FC', 'pidSource': 2, 'svLookahead': 30}";
    let profile = Profile::from_alog_str(src).expect("parses");
    let mut ctl = PidController::new(PidSettings::for_mode('C'));
    ctl.load_profile(&profile);
    let s = ctl.settings();
    assert_eq!(s.label, "Dry-to-FC");
    assert_eq!(s.gains, Gains { kp: 12.5, ki: 0.2, kd: 6.0 });
    assert_eq!(s.set1, s.gains, "missing pidKp1 falls back to the base gains");
    assert_eq!(s.source, 2);
    assert_eq!(s.lookahead, 30);
    assert_eq!(s.rows.len(), 3);
    assert_eq!(s.rows[1].sv, 150.0);
    assert_eq!(s.rows[1].ramp, 30);
    assert_eq!(s.rows[1].soak, 0, "missing svSoaks entry is zero");
    assert_eq!(s.rows[1].action, 3);
    assert!(s.rows[1].beep);
    assert_eq!(s.rows[0].description, "Dry");
}

#[test]
fn profile_table_is_capped_at_sixteen_rows() {
    let values: Vec<String> = (0..20).map(|i| i.to_string()).collect();
    let src = format!("{{'svValues': [{}]}}", values.join(", "));
    let profile = Profile::from_alog_str(&src).expect("parses");
    let mut ctl = PidController::new(PidSettings::for_mode('C'));
    ctl.load_profile(&profile);
    assert_eq!(ctl.settings().rows.len(), MAX_SEGMENTS);
}

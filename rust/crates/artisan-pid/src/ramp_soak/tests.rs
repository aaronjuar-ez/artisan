//! Tests for ramp/soak evaluation and SV smoothing.
//!
//! The golden cases replay profiles run through the original `svRampSoak` (from
//! `pid_control.py`, with its Qt side effects stubbed). Each step compares the
//! setpoint, the messages the original sent, the alarms it raised and the engaged
//! flag.

use super::golden::{RsCase, RAMP_CASES, SMOOTH_CASES};
use super::*;

fn close(actual: f64, expected: f64) -> bool {
    if actual.is_nan() || expected.is_nan() {
        return actual.is_nan() && expected.is_nan();
    }
    actual == expected || (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0)
}

/// Messages as the original formats them (`Ramp k: in Ns to SV V`, etc.).
fn message(event: &RampSoakEvent) -> Option<String> {
    match *event {
        RampSoakEvent::RampStarted {
            segment,
            sv,
            duration,
        } => Some(format!(
            "Ramp {segment}: in {duration}s to SV {}",
            sv.round() as i64
        )),
        RampSoakEvent::SoakStarted {
            segment,
            sv,
            duration,
        } => Some(format!(
            "Soak {segment}: for {duration}s at SV {}",
            sv.round() as i64
        )),
        RampSoakEvent::Finished => Some("Ramp/Soak pattern finished".to_string()),
        RampSoakEvent::SegmentPassed { .. } => None,
    }
}

fn run_case(case: &RsCase) {
    let segments: Vec<Segment> = case.segments.to_vec();
    let mut runner = RampSoakRunner::new(RampSoakProfile::new(segments));
    runner.start(case.source);
    for step in case.steps {
        let evaluation = runner.evaluate(step.t);
        let ctx = format!("t={}", step.t);
        match (evaluation.sv, step.sv) {
            (None, None) => {}
            (Some(a), Some(e)) => assert!(close(a, e), "{ctx}: sv {a} != {e}"),
            (a, e) => panic!("{ctx}: sv {a:?} != {e:?}"),
        }
        let messages: Vec<String> = evaluation.events.iter().filter_map(message).collect();
        let expected_messages: Vec<String> = step.messages.iter().map(|m| m.to_string()).collect();
        assert_eq!(messages, expected_messages, "{ctx}: messages");
        // alarms are raised by the original only for segments whose action is not -1
        let alarms: Vec<i32> = evaluation
            .events
            .iter()
            .filter_map(|e| match *e {
                RampSoakEvent::SegmentPassed { index } if case.actions[index] > -1 => {
                    Some(case.actions[index])
                }
                _ => None,
            })
            .collect();
        assert_eq!(alarms, step.alarms.to_vec(), "{ctx}: alarms");
        assert_eq!(runner.is_engaged(), step.engaged, "{ctx}: engaged");
    }
}

#[test]
fn golden_profiles_match_python_reference() {
    for case in RAMP_CASES {
        run_case(case);
    }
}

#[test]
fn golden_smoothing_matches_python_reference() {
    for (factor, values, expected) in SMOOTH_CASES {
        let mut smoother = SvSmoother::new(*factor);
        for (value, want) in values.iter().zip(expected.iter()) {
            let got = smoother.smooth(*value);
            assert!(close(got, *want), "factor {factor}: {got} != {want}");
        }
    }
}

#[test]
fn total_time_sums_ramps_and_soaks() {
    let profile = RampSoakProfile::new(vec![
        Segment {
            sv: 100.0,
            ramp: 60,
            soak: 30,
        },
        Segment {
            sv: 150.0,
            ramp: 120,
            soak: 0,
        },
    ]);
    assert_eq!(profile.total_time(), 210);
    assert_eq!(RampSoakProfile::default().total_time(), 0);
}

#[test]
fn profile_time_before_and_after_charge() {
    // not recording: measured from PID on
    assert_eq!(profile_time(100.0, false, true, 40.0, Some(10.0)), 60.0);
    // recording, profile not tied to CHARGE: measured from PID on
    assert_eq!(profile_time(100.0, true, false, 40.0, Some(10.0)), 60.0);
    // recording and tied to CHARGE: measured from CHARGE
    assert_eq!(profile_time(100.0, true, true, 40.0, Some(10.0)), 90.0);
    // tied to CHARGE but no CHARGE recorded yet: the sample time is used as is
    assert_eq!(profile_time(100.0, true, true, 40.0, None), 100.0);
}

#[test]
fn ramp_interpolates_linearly_from_source_reading() {
    let mut runner = RampSoakRunner::new(RampSoakProfile::new(vec![Segment {
        sv: 100.0,
        ramp: 60,
        soak: 0,
    }]));
    runner.start(20.0);
    let evaluation = runner.evaluate(30.0);
    assert!((evaluation.sv.expect("sv") - 60.0).abs() < 1e-12);
}

#[test]
fn evaluate_is_inert_when_not_engaged() {
    let mut runner = RampSoakRunner::new(RampSoakProfile::new(vec![Segment {
        sv: 100.0,
        ramp: 60,
        soak: 0,
    }]));
    let evaluation = runner.evaluate(10.0);
    assert_eq!(evaluation.sv, None);
    assert!(evaluation.events.is_empty());
    assert!(!runner.is_engaged());
}

#[test]
fn finished_profile_disengages_runner() {
    let mut runner = RampSoakRunner::new(RampSoakProfile::new(vec![Segment {
        sv: 100.0,
        ramp: 0,
        soak: 10,
    }]));
    runner.start(20.0);
    assert_eq!(runner.evaluate(5.0).sv, Some(100.0));
    let end = runner.evaluate(10.0);
    assert_eq!(end.sv, None);
    assert_eq!(end.events.last(), Some(&RampSoakEvent::Finished));
    assert!(!runner.is_engaged());
}

#[test]
fn start_resets_segment_tracking() {
    let mut runner = RampSoakRunner::new(RampSoakProfile::new(vec![Segment {
        sv: 100.0,
        ramp: 60,
        soak: 0,
    }]));
    runner.start(20.0);
    let first = runner.evaluate(30.0);
    assert!(matches!(
        first.events.first(),
        Some(RampSoakEvent::RampStarted { segment: 1, .. })
    ));
    // the same segment is not announced twice
    assert!(runner.evaluate(31.0).events.is_empty());
    // a restart announces it again
    runner.start(20.0);
    assert!(matches!(
        runner.evaluate(30.0).events.first(),
        Some(RampSoakEvent::RampStarted { segment: 1, .. })
    ));
}

#[test]
fn stop_disengages_without_finish_event() {
    let mut runner = RampSoakRunner::new(RampSoakProfile::new(vec![Segment {
        sv: 100.0,
        ramp: 60,
        soak: 0,
    }]));
    runner.start(20.0);
    runner.stop();
    assert_eq!(runner.evaluate(30.0).sv, None);
}

#[test]
fn smoother_uses_linear_weights_after_window_fills() {
    let mut smoother = SvSmoother::new(3);
    assert_eq!(smoother.smooth(1.0), 1.0);
    assert_eq!(smoother.smooth(2.0), 2.0);
    // (1*1 + 2*2 + 3*3) / (1 + 2 + 3)
    assert!((smoother.smooth(3.0) - 14.0 / 6.0).abs() < 1e-12);
}

#[test]
fn smoother_with_zero_factor_is_identity() {
    let mut smoother = SvSmoother::new(0);
    assert_eq!(smoother.smooth(42.0), 42.0);
}

#[test]
fn smoother_factor_can_change_at_runtime() {
    let mut smoother = SvSmoother::new(2);
    smoother.smooth(10.0);
    smoother.smooth(20.0);
    smoother.set_factor(0);
    assert_eq!(smoother.smooth(7.0), 7.0);
}

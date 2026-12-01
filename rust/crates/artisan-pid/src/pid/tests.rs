#![allow(clippy::field_reassign_with_default)] // tests set internal state directly on a default controller

//! Tests for the PID controller.
//!
//! Ports the behavioural cases of `src/test/unitary/artisanlib/test_pid.py` (same
//! inputs and expected values; Qt mocks are replaced by explicit time arguments),
//! plus replays of reference traces recorded from the original Python controller
//! (`golden.rs`).

use super::*;
use crate::filter;

#[path = "golden.rs"]
mod golden;

/// Configuration used to rebuild a controller for a golden trace.
pub(super) struct Setup {
    pub p: f64,
    pub i: f64,
    pub d: f64,
    pub beta: f64,
    pub gamma: f64,
    pub sampling_rate: f64,
    pub target: f64,
    pub out_min: f64,
    pub out_max: f64,
    pub duty_steps: f64,
    pub duty_min: f64,
    pub duty_max: f64,
    pub force_duty: u32,
    pub derivative_limit: f64,
    pub derivative_filter_level: u32,
    pub output_filter_level: u32,
    pub integral_limit_factor: f64,
    pub integral_windup_prevention: bool,
    pub integral_reset_on_setpoint: bool,
    pub setpoint_change_threshold: f64,
    pub gain_schedule: Option<GsSetup>,
}

/// Gain-schedule part of a [`Setup`].
pub(super) struct GsSetup {
    pub kp1: f64,
    pub ki1: f64,
    pub kd1: f64,
    pub kp2: f64,
    pub ki2: f64,
    pub kd2: f64,
    pub s0: f64,
    pub s1: f64,
    pub s2: f64,
    pub on_setpoint: bool,
    pub quadratic: bool,
}

/// One recorded call on the controller.
#[derive(Clone, Copy)]
pub(super) enum Op {
    /// `update(measurement, time)`.
    Update(f64, Option<f64>),
    On,
    Off,
    /// `set_target(target, reinit)`.
    SetTarget(f64, bool),
}

/// Observable state after an [`Op`].
pub(super) struct Expect {
    pub ctrl: Option<f64>,
    pub p: f64,
    pub i: f64,
    pub d: f64,
    pub last_output: Option<f64>,
    pub last_error: Option<f64>,
}

/// A recorded run of the original controller.
pub(super) struct Scenario {
    pub name: &'static str,
    pub setup: Setup,
    pub ops: &'static [Op],
    pub expect: &'static [Expect],
}

/// One gain-schedule interpolation case from the original `getParameter`.
pub(super) struct GainCase {
    pub quadratic: bool,
    pub points: [f64; 3],
    /// Base, set 1 and set 2 values of the gain being scheduled.
    pub gains: [f64; 3],
    pub target: f64,
    pub pv: f64,
    pub on_setpoint: bool,
    pub expected: f64,
}

/// Relative comparison with the tolerance used for all golden values.
fn close(actual: f64, expected: f64) -> bool {
    if actual.is_nan() || expected.is_nan() {
        return actual.is_nan() && expected.is_nan();
    }
    if actual == expected {
        return true;
    }
    (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0)
}

fn assert_close(actual: f64, expected: f64, context: &str) {
    assert!(
        close(actual, expected),
        "{context}: got {actual}, expected {expected}"
    );
}

fn assert_close_opt(actual: Option<f64>, expected: Option<f64>, context: &str) {
    match (actual, expected) {
        (None, None) => {}
        (Some(a), Some(e)) => assert_close(a, e, context),
        _ => panic!("{context}: got {actual:?}, expected {expected:?}"),
    }
}

fn build(setup: &Setup) -> PID {
    let mut pid = PID::new(
        setup.p,
        setup.i,
        setup.d,
        setup.beta,
        setup.gamma,
        setup.sampling_rate,
    );
    pid.set_limits(setup.out_min, setup.out_max);
    pid.set_duty_steps(setup.duty_steps);
    pid.set_duty_min(setup.duty_min);
    pid.set_duty_max(setup.duty_max);
    pid.set_force_duty(setup.force_duty);
    pid.set_derivative_limit(setup.derivative_limit);
    pid.set_derivative_filter_level(setup.derivative_filter_level, true);
    pid.set_output_filter_level(setup.output_filter_level, true);
    pid.set_integral_limit_factor(setup.integral_limit_factor);
    pid.set_integral_windup_prevention(setup.integral_windup_prevention);
    pid.set_integral_reset_on_setpoint_change(setup.integral_reset_on_setpoint);
    pid.set_setpoint_change_threshold(setup.setpoint_change_threshold);
    if let Some(gs) = &setup.gain_schedule {
        pid.set_gain_schedule(
            Gains {
                kp: gs.kp1,
                ki: gs.ki1,
                kd: gs.kd1,
            },
            Gains {
                kp: gs.kp2,
                ki: gs.ki2,
                kd: gs.kd2,
            },
            [gs.s0, gs.s1, gs.s2],
        );
        pid.set_gain_scheduling(true);
        pid.set_gain_schedule_on_setpoint(gs.on_setpoint);
        pid.set_gain_schedule_quadratic(gs.quadratic);
    }
    pid.set_target(setup.target, true);
    pid
}

// ---------------------------------------------------------------------------
// Golden traces recorded from the Python implementation
// ---------------------------------------------------------------------------

#[test]
fn golden_traces_match_python_reference() {
    for scenario in golden::SCENARIOS {
        let mut pid = build(&scenario.setup);
        assert_eq!(
            scenario.ops.len(),
            scenario.expect.len(),
            "{}",
            scenario.name
        );
        for (step, (op, exp)) in scenario.ops.iter().zip(scenario.expect.iter()).enumerate() {
            let ctx = format!("{}[{}]", scenario.name, step);
            let ctrl = match *op {
                Op::Update(time, measurement) => pid.update(measurement, time),
                Op::On => {
                    pid.on();
                    None
                }
                Op::Off => {
                    pid.off();
                    None
                }
                Op::SetTarget(target, reinit) => {
                    pid.set_target(target, reinit);
                    None
                }
            };
            assert_close_opt(ctrl, exp.ctrl, &format!("{ctx} control"));
            assert_close(pid.pterm(), exp.p, &format!("{ctx} P"));
            assert_close(pid.iterm(), exp.i, &format!("{ctx} I"));
            assert_close(pid.dterm(), exp.d, &format!("{ctx} D"));
            assert_close_opt(
                pid.last_output(),
                exp.last_output,
                &format!("{ctx} lastOutput"),
            );
            assert_close_opt(pid.last_error, exp.last_error, &format!("{ctx} lastError"));
        }
    }
}

#[test]
fn gain_schedule_matches_python_reference() {
    for case in golden::GAIN_CASES {
        let mut pid = PID::default();
        pid.gains[0].kp = case.gains[0];
        pid.set_gain_schedule(
            Gains {
                kp: case.gains[1],
                ki: 0.1,
                kd: 0.1,
            },
            Gains {
                kp: case.gains[2],
                ki: 0.2,
                kd: 0.2,
            },
            case.points,
        );
        pid.set_gain_scheduling(true);
        pid.set_gain_schedule_on_setpoint(case.on_setpoint);
        pid.set_gain_schedule_quadratic(case.quadratic);
        pid.set_target(case.target, false);
        assert_close(
            pid.kp_at(case.pv),
            case.expected,
            &format!("schedule {:?} {:?}", case.points, case.gains),
        );
    }
}

// ---------------------------------------------------------------------------
// test_pid.py: initialization
// ---------------------------------------------------------------------------

#[test]
fn init_default_parameters() {
    let pid = PID::default();
    assert_eq!(pid.base_gains().kp, 2.0);
    assert_eq!(pid.base_gains().ki, 0.03);
    assert_eq!(pid.base_gains().kd, 0.0);
    assert_eq!(pid.out_min(), 0.0);
    assert_eq!(pid.out_max(), 100.0);
    assert_eq!(pid.target(), 0.0);
    assert!(!pid.is_active());
    assert_eq!(pid.duty(), None);
    assert_eq!(pid.sampling_rate(), 1.0);
}

#[test]
fn init_custom_parameters() {
    let pid = PID::new(5.0, 0.1, 2.0, 1.0, 1.0, 1.0);
    assert_eq!(
        pid.base_gains(),
        Gains {
            kp: 5.0,
            ki: 0.1,
            kd: 2.0
        }
    );
}

#[test]
fn init_internal_state() {
    let pid = PID::default();
    assert_eq!(pid.pterm(), 0.0);
    assert_eq!(pid.iterm(), 0.0);
    assert_eq!(pid.dterm(), 0.0);
    assert_eq!(pid.last_error, None);
    assert_eq!(pid.last_input, None);
    assert_eq!(pid.last_output(), None);
    assert_eq!(pid.last_time, None);
    assert_eq!(pid.beta, 1.0);
    assert_eq!(pid.gamma, 1.0);
}

#[test]
fn init_smoothing_parameters() {
    let pid = PID::default();
    assert_eq!(pid.force_duty, 3);
    assert_eq!(pid.iterations_since_duty(), 0);
}

// ---------------------------------------------------------------------------
// test_pid.py: activation
// ---------------------------------------------------------------------------

#[test]
fn on_activates_pid() {
    let mut pid = PID::default();
    assert!(!pid.is_active());
    pid.on();
    assert!(pid.is_active());
}

#[test]
fn off_deactivates_pid() {
    let mut pid = PID::default();
    pid.on();
    assert!(pid.is_active());
    pid.off();
    assert!(!pid.is_active());
}

#[test]
fn is_active_returns_correct_state() {
    let mut pid = PID::default();
    assert!(!pid.is_active());
    pid.on();
    assert!(pid.is_active());
    pid.off();
    assert!(!pid.is_active());
}

#[test]
fn on_resets_last_output() {
    let mut pid = PID::default();
    pid.last_output = Some(50.0);
    pid.on();
    assert_eq!(pid.last_output(), None);
}

// ---------------------------------------------------------------------------
// test_pid.py: setters
// ---------------------------------------------------------------------------

#[test]
fn set_pid_updates_parameters() {
    let mut pid = PID::default();
    pid.set_pid(10.0, 0.5, 3.0);
    assert_eq!(
        pid.base_gains(),
        Gains {
            kp: 10.0,
            ki: 0.5,
            kd: 3.0
        }
    );
}

#[test]
fn set_pid_enforces_non_negative_values() {
    let mut pid = PID::default();
    pid.set_pid(-5.0, -0.1, -2.0);
    assert_eq!(
        pid.base_gains(),
        Gains {
            kp: 0.0,
            ki: 0.0,
            kd: 0.0
        }
    );
}

#[test]
fn set_target_updates_target() {
    let mut pid = PID::default();
    pid.set_target(100.0, true);
    assert_eq!(pid.target(), 100.0);
}

#[test]
fn set_limits_updates_output_limits() {
    let mut pid = PID::default();
    pid.set_limits(-50.0, 150.0);
    assert_eq!(pid.out_min(), -50.0);
    assert_eq!(pid.out_max(), 150.0);
}

#[test]
fn set_duty_steps_min_max_update() {
    let mut pid = PID::default();
    pid.set_duty_steps(5.0);
    pid.set_duty_min(10.0);
    pid.set_duty_max(90.0);
    assert_eq!(pid.duty_steps, 5.0);
    assert_eq!(pid.duty_min, 10.0);
    assert_eq!(pid.duty_max, 90.0);
}

#[test]
fn set_derivative_filter_level_updates_level() {
    let mut pid = PID::default();
    pid.set_derivative_filter_level(2, true);
    assert_eq!(pid.derivative_filter_level, 2);
}

#[test]
fn set_derivative_limit_updates_limit() {
    let mut pid = PID::default();
    pid.set_derivative_limit(50.0);
    assert_eq!(pid.derivative_limit(), 50.0);
}

#[test]
fn integral_windup_prevention_setter_round_trips() {
    let mut pid = PID::default();
    pid.set_integral_windup_prevention(false);
    assert!(!pid.integral_windup_prevention());
    pid.set_integral_windup_prevention(true);
    assert!(pid.integral_windup_prevention());
}

#[test]
fn integral_reset_on_sp_setter_round_trips() {
    let mut pid = PID::default();
    pid.set_integral_reset_on_setpoint_change(false);
    assert!(!pid.integral_reset_on_setpoint_change());
    pid.set_integral_reset_on_setpoint_change(true);
    assert!(pid.integral_reset_on_setpoint_change());
}

#[test]
fn set_integral_limit_factor_updates_factor() {
    let mut pid = PID::default();
    pid.set_integral_limit_factor(0.3);
    assert_eq!(pid.integral_limit_factor(), 0.3);
    pid.set_integral_limit_factor(0.6);
    assert_eq!(pid.integral_limit_factor(), 0.6);
}

#[test]
fn set_integral_limit_factor_clamps_to_unit_range() {
    let mut pid = PID::default();
    pid.set_integral_limit_factor(-0.5);
    assert_eq!(pid.integral_limit_factor(), 0.0);
    pid.set_integral_limit_factor(1.5);
    assert_eq!(pid.integral_limit_factor(), 1.0);
}

#[test]
fn set_setpoint_change_threshold_updates_and_clamps() {
    let mut pid = PID::default();
    pid.set_setpoint_change_threshold(55.0);
    assert_eq!(pid.setpoint_change_threshold(), 55.0);
    pid.set_setpoint_change_threshold(10.0);
    assert_eq!(pid.setpoint_change_threshold(), 10.0);
    pid.set_setpoint_change_threshold(-5.0);
    assert_eq!(pid.setpoint_change_threshold(), 0.0);
}

// ---------------------------------------------------------------------------
// test_pid.py: smoothing
// ---------------------------------------------------------------------------

#[test]
fn smooth_output_without_filter_is_identity() {
    let mut pid = PID::default();
    assert_eq!(pid.smooth_output(10.0), 10.0);
}

#[test]
fn smooth_output_with_filter_matches_reference_values() {
    let mut pid = PID::default();
    pid.set_output_filter_level(1, true);
    assert!((pid.smooth_output(10.0) - 6.62459).abs() < 1e-3);
    assert!((pid.smooth_output(20.0) - 17.7213).abs() < 1e-3);
    assert!((pid.smooth_output(30.0) - 27.3649).abs() < 1e-3);
    assert!((pid.smooth_output(40.0) - 37.4807).abs() < 1e-3);
}

#[test]
fn smoothing_filter_is_rebuilt_on_reset() {
    let mut pid = PID::default();
    pid.set_output_filter_level(1, true);
    pid.smooth_output(10.0);
    pid.smooth_output(20.0);
    // a fresh filter gives the same first value as before
    pid.init();
    assert!((pid.smooth_output(10.0) - 6.62459).abs() < 1e-3);
}

// ---------------------------------------------------------------------------
// test_pid.py: control loop
// ---------------------------------------------------------------------------

#[test]
fn update_rejects_invalid_input() {
    let mut pid = PID::default();
    pid.on();
    assert_eq!(pid.update(Some(-1.0), 1000.0), None);
    assert_eq!(pid.update(None, 1001.0), None);
    assert_eq!(
        pid.last_time, None,
        "rejected readings must not start the clock"
    );
}

#[test]
fn update_first_call_initialization() {
    let mut pid = PID::default();
    pid.set_target(100.0, true);
    pid.on();
    assert_eq!(pid.update(Some(50.0), 1000.0), None);
    assert_eq!(pid.last_time, Some(1000.0));
    assert_eq!(pid.last_error, Some(50.0)); // target - input
    assert_eq!(pid.last_input, Some(50.0));
}

#[test]
fn update_proportional_term_calculation() {
    let mut pid = PID::new(2.0, 0.03, 0.0, 1.0, 1.0, 1.0);
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    pid.update(Some(60.0), 1001.0);
    // error = 100 - 60 = 40, P = 2.0 * 40 = 80
    assert!((pid.pterm() - 80.0).abs() < 1e-10);
}

#[test]
fn update_integral_term_calculation() {
    let mut pid = PID::new(2.0, 0.1, 0.0, 1.0, 1.0, 1.0);
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    pid.update(Some(60.0), 1001.0);
    // I += Ki * error * dt = 0.1 * 40 * 1.0
    assert!((pid.iterm() - 4.0).abs() < 1e-10);
}

#[test]
fn update_derivative_term_on_error_and_measurement() {
    // derror = ((gamma*target - x2) - (gamma*target - x1)) / dt = -10; D = 0.5 * -10
    let mut pid = PID::new(2.0, 0.0, 0.5, 1.0, 1.0, 1.0);
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    pid.update(Some(60.0), 1001.0);
    assert!((pid.dterm() + 5.0).abs() < 1e-10, "D = {}", pid.dterm());
}

#[test]
fn control_behavior_patterns() {
    type Case = (f64, f64, f64, f64, [f64; 3], &'static str);
    let cases: [Case; 3] = [
        (1.0, 0.0, 0.0, 100.0, [50.0, 60.0, 70.0], "decreasing"),
        (0.0, 0.1, 0.0, 100.0, [50.0, 50.0, 50.0], "increasing"),
        (1.0, 0.1, 0.1, 100.0, [50.0, 60.0, 70.0], "positive"),
    ];
    for (kp, ki, kd, target, inputs, trend) in cases {
        let mut pid = PID::new(kp, ki, kd, 1.0, 1.0, 1.0);
        pid.set_target(target, true);
        pid.on();
        let mut outputs = Vec::new();
        for (i, input) in inputs.iter().enumerate() {
            if let Some(duty) = pid.update(Some(*input), 1000.0 + i as f64) {
                outputs.push(duty);
            }
        }
        match trend {
            "decreasing" => {
                assert!(outputs.len() >= 2, "{trend}: {outputs:?}");
                assert!(outputs.last() < outputs.first(), "{trend}: {outputs:?}");
            }
            "increasing" => {
                assert!(outputs.len() > 1, "{trend}: {outputs:?}");
                assert!(outputs.last() > outputs.first(), "{trend}: {outputs:?}");
            }
            _ => assert!(outputs.iter().all(|&o| o >= 0.0), "{trend}: {outputs:?}"),
        }
    }
}

#[test]
fn update_output_clamping() {
    let mut pid = PID::new(10.0, 0.03, 0.0, 1.0, 1.0, 1.0);
    pid.set_limits(0.0, 100.0);
    pid.set_target(1000.0, true);
    pid.on();
    pid.update(Some(0.0), 1000.0);
    let duty = pid.update(Some(0.0), 1001.0).expect("control output");
    assert!(duty <= 100.0);
    assert!(duty == 100.0);
}

#[test]
fn update_integral_windup_prevention_inactive() {
    // Not enabled: bumpless transfer keeps the setpoint on the reading, so no windup occurs.
    let mut pid = PID::new(2.0, 1.0, 0.0, 1.0, 1.0, 1.0);
    pid.set_limits(0.0, 100.0);
    pid.set_target(1000.0, false);
    for i in 0..100 {
        pid.update(Some(0.0), 1000.0 + i as f64);
    }
    assert!(pid.iterm() <= 100.0);
    assert!(pid.iterm() >= 0.0);
}

#[test]
fn integral_stays_within_output_range_when_active() {
    let mut pid = PID::new(2.0, 1.0, 0.0, 1.0, 1.0, 1.0);
    pid.set_limits(0.0, 100.0);
    pid.set_target(1000.0, false);
    pid.on();
    for i in 0..100 {
        pid.update(Some(0.0), 1000.0 + i as f64);
        assert!(
            pid.iterm() >= 0.0 && pid.iterm() <= 100.0,
            "I = {}",
            pid.iterm()
        );
    }
}

// ---------------------------------------------------------------------------
// test_pid.py: duty control
// ---------------------------------------------------------------------------

#[test]
fn duty_none_when_no_output() {
    assert_eq!(PID::default().duty(), None);
}

#[test]
fn duty_clamps_to_maximum() {
    let mut pid = PID::default();
    pid.set_duty_min(10.0);
    pid.set_duty_max(90.0);
    pid.last_output = Some(150.0);
    assert_eq!(pid.duty(), Some(90.0));
}

#[test]
fn duty_clamps_below_minimum() {
    let mut pid = PID::default();
    pid.set_duty_min(20.0);
    pid.set_duty_max(80.0);
    pid.last_output = Some(5.0);
    assert_eq!(pid.duty(), Some(20.0));
}

#[test]
fn duty_steps_threshold_suppresses_small_changes() {
    // P-only controller so every output is exactly 100 - measurement
    let mut pid = PID::new(1.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    pid.set_duty_steps(5.0);
    pid.set_target(100.0, true);
    pid.on();
    assert_eq!(pid.update(Some(50.0), 1000.0), None); // initialises
    assert_eq!(pid.update(Some(50.0), 1001.0), Some(50.0)); // first output is always sent
    assert_eq!(pid.update(Some(52.0), 1002.0), None); // 48 is within 5 of 50
    assert_eq!(pid.update(Some(40.0), 1003.0), Some(60.0)); // 60 >= 50 + 5
}

#[test]
fn force_duty_resends_unchanged_output() {
    let mut pid = PID::new(1.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    pid.set_force_duty(2);
    pid.set_target(100.0, true);
    pid.on();
    let sent: Vec<Option<f64>> = (0..6)
        .map(|i| pid.update(Some(50.0), 1000.0 + i as f64))
        .collect();
    // step 0 initialises, step 1 is the first output, then every third step (force_duty 2)
    let indices: Vec<usize> = sent
        .iter()
        .enumerate()
        .filter_map(|(i, v)| v.map(|_| i))
        .collect();
    assert_eq!(indices, vec![1, 4]);
}

#[test]
fn inactive_pid_never_returns_output() {
    let mut pid = PID::new(1.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    pid.set_target(100.0, true);
    assert_eq!(pid.update(Some(50.0), 1000.0), None);
    assert_eq!(pid.update(Some(60.0), 1001.0), None);
    // the controller still computes while off, so lastOutput tracks it
    assert!(pid.last_output().is_some());
}

#[test]
fn update_time_threshold_skips_short_intervals() {
    // The original skips control steps closer than 0.05 s (the test comment there says 0.2 s;
    // the code is authoritative).
    let mut pid = PID::default();
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    assert_eq!(pid.update(Some(60.0), 1000.01), None);
    assert_eq!(
        pid.last_time,
        Some(1000.0),
        "clock must not advance on a skipped step"
    );
    assert!(pid.update(Some(60.0), 1000.1).is_some());
    assert_eq!(pid.last_time, Some(1000.1));
}

// ---------------------------------------------------------------------------
// test_pid.py: reset and init
// ---------------------------------------------------------------------------

#[test]
fn reset_calls_init() {
    let mut pid = PID::default();
    pid.pterm = 10.0;
    pid.iterm = 20.0;
    pid.last_error = Some(5.0);
    pid.reset();
    assert_eq!(pid.pterm(), 0.0);
    assert_eq!(pid.iterm(), 0.0);
    assert_eq!(pid.last_error, Some(0.0));
}

#[test]
fn init_resets_all_state() {
    let mut pid = PID::default();
    pid.last_error = Some(10.0);
    pid.last_input = Some(25.0);
    pid.last_time = Some(1000.0);
    pid.pterm = 30.0;
    pid.iterm = 40.0;
    pid.last_output = Some(50.0);
    pid.init();
    assert_eq!(pid.last_error, Some(0.0));
    assert_eq!(pid.last_input, None);
    assert_eq!(pid.last_time, None);
    assert_eq!(pid.pterm(), 0.0);
    assert_eq!(pid.iterm(), 0.0);
    assert_eq!(pid.last_output(), None);
}

#[test]
fn init_resets_derivative_filter_state() {
    let mut pid = PID::default();
    pid.set_derivative_filter_level(1, true);
    pid.derivative_filter
        .as_mut()
        .expect("filter")
        .process(100.0);
    pid.init();
    let mut fresh = filter::derivative_filter(1.0);
    let after_init = pid.derivative_filter.as_mut().expect("filter").process(1.0);
    assert_eq!(after_init, fresh.process(1.0));
}

#[test]
fn set_target_with_init_clears_integral() {
    let mut pid = PID::default();
    pid.iterm = 50.0;
    pid.set_target(200.0, true);
    assert_eq!(pid.target(), 200.0);
    assert_eq!(pid.iterm(), 0.0);
}

#[test]
fn set_target_without_init_keeps_integral() {
    let mut pid = PID::default();
    pid.iterm = 50.0;
    pid.set_target(200.0, false);
    assert_eq!(pid.target(), 200.0);
    assert_eq!(pid.iterm(), 50.0);
}

// ---------------------------------------------------------------------------
// test_pid.py: edge cases
// ---------------------------------------------------------------------------

fn assert_duty_in_range(duty: Option<f64>) {
    if let Some(d) = duty {
        assert!((0.0..=100.0).contains(&d), "duty {d} outside [0, 100]");
    }
}

#[test]
fn update_with_zero_time_difference_is_skipped() {
    let mut pid = PID::default();
    pid.set_target(100.0, true);
    pid.update(Some(50.0), 1000.0);
    assert_eq!(pid.update(Some(60.0), 1000.0), None);
}

#[test]
fn update_with_very_small_time_difference_is_skipped() {
    let mut pid = PID::default();
    pid.set_target(100.0, true);
    pid.update(Some(50.0), 1000.0);
    assert_eq!(pid.update(Some(60.0), 1000.0001), None);
}

#[test]
fn update_with_very_large_time_difference() {
    let mut pid = PID::default();
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    let duty = pid.update(Some(60.0), 2000.0);
    assert!(pid.pterm().is_finite());
    assert_duty_in_range(duty);
}

#[test]
fn update_with_extreme_input_values() {
    for value in [f64::INFINITY, f64::NEG_INFINITY, 1e10, -1e10, 1e-10, -1e-10] {
        let mut pid = PID::default();
        pid.set_target(100.0, true);
        pid.on();
        pid.update(Some(50.0), 1000.0);
        let duty = pid.update(Some(value), 1001.0);
        assert_duty_in_range(duty);
    }
}

#[test]
fn update_with_extreme_target_values() {
    for target in [1e10, -1e10, 0.0, f64::INFINITY, f64::NEG_INFINITY] {
        let mut pid = PID::default();
        pid.set_target(target, true);
        pid.on();
        pid.update(Some(50.0), 1000.0);
        let duty = pid.update(Some(60.0), 1001.0);
        assert_duty_in_range(duty);
    }
}

#[test]
fn update_with_nan_input_is_handled() {
    let mut pid = PID::default();
    pid.set_target(100.0, true);
    pid.on();
    assert_eq!(pid.update(Some(f64::NAN), 1000.0), None);
    pid.update(Some(50.0), 1001.0);
    let duty = pid.update(Some(f64::NAN), 1002.0);
    assert_duty_in_range(duty);
}

#[test]
fn set_pid_with_extreme_parameters() {
    let mut pid = PID::default();
    pid.set_pid(1e10, 1e10, 1e10);
    assert_eq!(
        pid.base_gains(),
        Gains {
            kp: 1e10,
            ki: 1e10,
            kd: 1e10
        }
    );
    pid.set_pid(1e-10, 1e-10, 1e-10);
    assert_eq!(
        pid.base_gains(),
        Gains {
            kp: 1e-10,
            ki: 1e-10,
            kd: 1e-10
        }
    );
}

#[test]
fn set_limits_with_inverted_limits_is_stored_as_given() {
    let mut pid = PID::default();
    pid.set_limits(100.0, 0.0);
    assert_eq!(pid.out_min(), 100.0);
    assert_eq!(pid.out_max(), 0.0);
}

#[test]
fn set_limits_with_equal_limits() {
    let mut pid = PID::default();
    pid.set_limits(50.0, 50.0);
    assert_eq!(pid.out_min(), 50.0);
    assert_eq!(pid.out_max(), 50.0);
}

#[test]
fn derivative_filter_level_change_rebuilds_filter() {
    let mut pid = PID::default();
    pid.set_derivative_filter_level(5, true);
    assert_eq!(pid.derivative_filter_level, 5);
    assert!(pid.derivative_filter.is_some());
}

#[test]
fn smoothing_without_filter_is_identity_for_many_values() {
    let mut pid = PID::default();
    assert_eq!(pid.smooth_output(10.0), 10.0);
    for i in 0..10 {
        assert_eq!(pid.smooth_output(f64::from(i)), f64::from(i));
    }
}

#[test]
fn sequential_api_calls_are_safe() {
    let mut pid = PID::default();
    pid.on();
    pid.set_pid(1.0, 0.1, 0.01);
    pid.set_target(100.0, true);
    pid.update(Some(50.0), 1000.0);
    pid.off();
    assert!(!pid.is_active());
}

#[test]
fn control_output_is_returned_instead_of_invoked() {
    // the original calls a callback that may raise; here the duty is simply returned
    let mut pid = PID::default();
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    assert!(pid.update(Some(60.0), 1001.0).is_some());
    assert_eq!(pid.iterations_since_duty(), 0);
}

// ---------------------------------------------------------------------------
// test_pid.py: derivative filter
// ---------------------------------------------------------------------------

#[test]
fn derivative_filter_returns_filter() {
    let mut f = filter::derivative_filter(1.0);
    assert!(f.process(1.0).is_finite());
}

#[test]
fn derivative_filter_integration() {
    let mut pid = PID::new(2.0, 0.03, 1.0, 1.0, 1.0, 1.0);
    pid.set_derivative_filter_level(1, true);
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    pid.update(Some(60.0), 1001.0);
    assert!(pid.dterm().is_finite());
}

#[test]
fn derivative_filter_disabled() {
    let mut pid = PID::new(2.0, 0.03, 1.0, 1.0, 1.0, 1.0);
    pid.set_derivative_filter_level(0, true);
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    pid.update(Some(60.0), 1001.0);
    // unfiltered derivative: derror = (40 - 50) / 1 = -10, D = 1.0 * -10
    assert!((pid.dterm() + 10.0).abs() < 1e-10);
}

// ---------------------------------------------------------------------------
// test_pid.py: numerical stability
// ---------------------------------------------------------------------------

#[test]
fn long_running_stability_inactive() {
    let mut pid = PID::new(1.0, 0.1, 0.01, 1.0, 1.0, 1.0);
    pid.set_target(100.0, false);
    for i in 0..1000 {
        let noise = f64::from(i % 10 - 5) * 0.1;
        pid.update(Some(100.0 + noise), 1000.0 + f64::from(i) * 0.1);
    }
    assert!(pid.pterm().is_finite());
    assert!(pid.iterm().is_finite());
    assert!(pid.last_output().unwrap_or(0.0).is_finite());
}

#[test]
fn long_running_stability_active() {
    let mut pid = PID::new(1.0, 0.1, 0.01, 1.0, 1.0, 1.0);
    pid.set_target(100.0, true);
    pid.on();
    for i in 0..1000 {
        let noise = f64::from(i % 10 - 5) * 0.1;
        let duty = pid.update(Some(100.0 + noise), 1000.0 + f64::from(i) * 0.1);
        assert_duty_in_range(duty);
    }
    assert!(pid.iterm().is_finite());
}

#[test]
fn precision_with_small_values() {
    let mut pid = PID::new(1e-6, 1e-8, 1e-10, 1.0, 1.0, 1.0);
    pid.set_target(1e-5, true);
    pid.on();
    pid.update(Some(1e-6), 1000.0);
    pid.update(Some(2e-6), 1001.0);
    assert!(pid.pterm() != 0.0 || pid.target() == 0.0);
}

#[test]
fn precision_with_large_values() {
    let mut pid = PID::new(1e6, 1e4, 1e8, 1.0, 1.0, 1.0);
    pid.set_target(1e9, true);
    pid.update(Some(1e8), 1000.0);
    pid.update(Some(2e8), 1001.0);
    assert!(pid.pterm().is_finite());
    assert!(pid.iterm().is_finite());
}

// ---------------------------------------------------------------------------
// test_pid.py: derivative kick prevention
// ---------------------------------------------------------------------------

#[test]
fn derivative_limit_initialization() {
    let pid = PID::default();
    assert_eq!(pid.derivative_limit(), 100.0);
    assert_eq!(pid.last_target, 0.0);
    assert!(pid.measurement_history().is_empty());
    assert!(!pid.setpoint_changed_significantly());
}

#[test]
fn set_derivative_limit_enforces_non_negative() {
    let mut pid = PID::default();
    pid.set_derivative_limit(-10.0);
    assert_eq!(pid.derivative_limit(), 0.0);
}

#[test]
fn measurement_history_tracking() {
    let mut pid = PID::default();
    pid.set_target(100.0, false);
    let measurements = [50.0, 52.0, 54.0, 56.0, 58.0, 60.0];
    for (i, m) in measurements.iter().enumerate() {
        pid.update(Some(*m), 1000.0 + i as f64);
    }
    assert_eq!(pid.measurement_history(), &measurements[1..]);
}

#[test]
fn setpoint_change_detection() {
    let mut pid = PID::default();
    pid.on();
    pid.update(Some(50.0), 1000.0);
    pid.set_target(100.0, false);
    pid.update(Some(52.0), 1001.0);
    assert!(pid.setpoint_changed_significantly());
    assert_eq!(pid.last_target, 100.0);
}

#[test]
fn setpoint_change_flag_clearing() {
    let mut pid = PID::default();
    pid.update(Some(50.0), 1000.0);
    pid.set_target(100.0, false);
    pid.update(Some(52.0), 1001.0);
    assert!(pid.setpoint_changed_significantly());
    pid.update(Some(54.0), 1002.0);
    assert!(!pid.setpoint_changed_significantly());
}

#[test]
fn measurement_discontinuity_detection() {
    let mut pid = PID::default();
    for m in [50.0, 51.0, 52.0, 53.0] {
        pid.update_measurement_history(m);
    }
    assert!(!pid.detect_measurement_discontinuity(54.0));
    assert!(pid.detect_measurement_discontinuity(70.0));
}

#[test]
fn derivative_reduced_after_setpoint_change() {
    let mut pid = PID::new(2.0, 0.03, 1.0, 1.0, 1.0, 1.0);
    pid.setpoint_changed_significantly = true;
    pid.last_input = Some(0.0);
    pid.gamma = 1.0;
    let d = pid.calculate_derivative(60.0, 1.0);
    // -1.0 * 60 halved by the 50% setpoint damping
    assert!((d + 30.0).abs() < 1e-10, "{d}");
}

#[test]
fn derivative_reduced_on_discontinuity() {
    let mut pid = PID::new(2.0, 0.03, 1.0, 1.0, 1.0, 1.0);
    pid.last_input = Some(50.0);
    pid.gamma = 0.0;
    pid.measurement_history = vec![50.0, 51.0, 52.0, 53.0];
    let d = pid.calculate_derivative(80.0, 1.0);
    // -30 * 0.3
    assert!((d + 9.0).abs() < 1e-10, "{d}");
}

#[test]
fn derivative_limited() {
    let mut pid = PID::new(2.0, 0.03, 1.0, 1.0, 1.0, 1.0);
    pid.derivative_limit = 20.0;
    pid.last_input = Some(0.0);
    pid.gamma = 0.0;
    let d = pid.calculate_derivative(100.0, 1.0);
    assert!((d + 20.0).abs() < 1e-10, "{d}");
}

#[test]
fn enhanced_derivative_on_error_limiting_is_bounded() {
    let mut pid = PID::new(2.0, 0.03, 2.0, 1.0, 1.0, 1.0);
    pid.derivative_limit = 30.0;
    pid.set_target(100.0, true);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    pid.update(Some(10.0), 1001.0);
    // derror would be (90 - 50) = 40, limited to 30; D = 2.0 * 30 at most
    assert!(pid.dterm().abs() <= 60.0 + 1e-10, "{}", pid.dterm());
}

#[test]
fn init_resets_enhanced_attributes() {
    let mut pid = PID::default();
    pid.last_target = 50.0;
    pid.measurement_history = vec![1.0, 2.0, 3.0];
    pid.setpoint_changed_significantly = true;
    pid.init();
    assert_eq!(pid.last_target, pid.target());
    assert!(pid.measurement_history().is_empty());
    assert!(!pid.setpoint_changed_significantly());
}

#[test]
fn enhanced_features_integrate_with_control() {
    let mut pid = PID::new(1.0, 0.1, 0.5, 1.0, 1.0, 1.0);
    pid.set_derivative_limit(25.0);
    pid.set_target(100.0, true);
    pid.on();
    let measurements = [20.0, 25.0, 30.0, 35.0, 40.0];
    let mut sent = 0;
    for (i, m) in measurements.iter().enumerate() {
        if i == 2 {
            pid.set_target(150.0, false);
        }
        if pid.update(Some(*m), 1000.0 + i as f64).is_some() {
            sent += 1;
        }
    }
    assert!(sent > 0);
    assert!(pid.measurement_history().len() <= 5);
    assert_eq!(pid.last_target, 150.0);
}

// ---------------------------------------------------------------------------
// test_pid.py: integral windup
// ---------------------------------------------------------------------------

#[test]
fn integral_windup_prevention_defaults() {
    let pid = PID::default();
    assert!(pid.integral_windup_prevention());
    assert_eq!(pid.integral_limit_factor(), 1.0);
    assert_eq!(pid.setpoint_change_threshold(), 25.0);
    assert!(!pid.integral_reset_on_setpoint_change());
    assert_eq!(pid.back_calculation_factor, 0.5);
}

#[test]
fn should_integrate_prevents_windup() {
    let mut pid = PID::default();
    pid.set_limits(0.0, 100.0);
    pid.integral_just_reset = false;
    assert!(!pid.should_integrate(10.0, 150.0));
    assert!(!pid.should_integrate(-10.0, -50.0));
    assert!(pid.should_integrate(-10.0, 150.0));
    assert!(pid.should_integrate(10.0, -50.0));
    assert!(pid.should_integrate(10.0, 50.0));
}

#[test]
fn should_integrate_disabled_windup_prevention() {
    let mut pid = PID::default();
    pid.set_integral_windup_prevention(false);
    assert!(pid.should_integrate(10.0, 150.0));
    assert!(pid.should_integrate(-10.0, -50.0));
}

#[test]
fn integral_limits_positive_range() {
    assert_eq!(integral_limits(0.0, 100.0, 1.0), (0.0, 100.0));
}

#[test]
fn integral_limits_negative_range() {
    let (lo, hi) = integral_limits(-100.0, 0.0, 0.6);
    assert!((lo + 60.0).abs() < 1e-10);
    assert_eq!(hi, 0.0);
}

#[test]
fn integral_limits_symmetric_range() {
    assert_eq!(integral_limits(-50.0, 50.0, 1.0), (-50.0, 50.0));
}

#[test]
fn setpoint_change_large_resets_integral() {
    let mut pid = PID::default();
    pid.iterm = 50.0;
    pid.setpoint_change_threshold = 10.0;
    pid.integral_reset_on_setpoint_change = true;
    pid.handle_setpoint_change_integral(15.0);
    assert_eq!(pid.iterm(), 0.0);
}

#[test]
fn setpoint_change_moderate_halves_integral() {
    let mut pid = PID::default();
    pid.iterm = 50.0;
    pid.setpoint_change_threshold = 10.0;
    pid.integral_reset_on_setpoint_change = true;
    pid.handle_setpoint_change_integral(7.0);
    assert_eq!(pid.iterm(), 25.0);
}

#[test]
fn setpoint_change_small_keeps_integral() {
    let mut pid = PID::default();
    pid.iterm = 50.0;
    pid.setpoint_change_threshold = 10.0;
    pid.handle_setpoint_change_integral(2.0);
    assert_eq!(pid.iterm(), 50.0);
}

#[test]
fn setpoint_change_handling_disabled() {
    let mut pid = PID::default();
    pid.iterm = 50.0;
    pid.integral_reset_on_setpoint_change = false;
    pid.handle_setpoint_change_integral(20.0);
    assert_eq!(pid.iterm(), 50.0);
}

#[test]
fn back_calculation_with_clamping() {
    let mut pid = PID::new(2.0, 1.0, 0.0, 1.0, 1.0, 1.0);
    pid.iterm = 50.0;
    pid.back_calculation_factor = 0.5;
    pid.back_calculate_integral(0.0, 120.0, 100.0);
    // 50 - (120 - 100) * 0.5
    assert!((pid.iterm() - 40.0).abs() < 1e-10);
}

#[test]
fn back_calculation_without_clamping() {
    let mut pid = PID::new(2.0, 1.0, 0.0, 1.0, 1.0, 1.0);
    pid.iterm = 50.0;
    pid.back_calculate_integral(0.0, 80.0, 80.0);
    assert_eq!(pid.iterm(), 50.0);
}

#[test]
fn back_calculation_disabled() {
    let mut pid = PID::new(2.0, 1.0, 0.0, 1.0, 1.0, 1.0);
    pid.iterm = 50.0;
    pid.set_integral_windup_prevention(false);
    pid.back_calculate_integral(0.0, 120.0, 100.0);
    assert_eq!(pid.iterm(), 50.0);
}

#[test]
fn back_calculation_zero_ki() {
    let mut pid = PID::new(2.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    pid.iterm = 50.0;
    pid.back_calculate_integral(0.0, 120.0, 100.0);
    assert_eq!(pid.iterm(), 50.0);
}

#[test]
fn integration_with_setpoint_changes() {
    let mut pid = PID::new(1.0, 0.5, 0.1, 1.0, 1.0, 1.0);
    pid.set_limits(0.0, 100.0);
    pid.set_setpoint_change_threshold(10.0);
    pid.set_target(50.0, true);
    pid.on();
    pid.update(Some(30.0), 1000.0);
    pid.update(Some(30.0), 1001.0);
    assert!(pid.iterm() > 0.0);
    pid.set_target(80.0, false);
    pid.update(Some(32.0), 1002.0);
    assert_eq!(pid.last_target, 80.0);
}

#[test]
fn integration_with_output_saturation() {
    let mut pid = PID::new(2.0, 1.0, 0.0, 1.0, 1.0, 1.0);
    pid.set_limits(0.0, 100.0);
    pid.set_target(200.0, false);
    pid.on();
    pid.update(Some(50.0), 1000.0);
    for i in 0..5 {
        pid.update(Some(50.0), 1001.0 + f64::from(i));
    }
    let (lo, hi) = integral_limits(0.0, 100.0, 1.0);
    assert!(
        lo <= pid.iterm() && pid.iterm() <= hi,
        "I = {}",
        pid.iterm()
    );
}

// ---------------------------------------------------------------------------
// gain scheduling (no Python test exists; checked against numpy.polyfit values)
// ---------------------------------------------------------------------------

#[test]
fn gain_scheduling_disabled_returns_base_gain() {
    let mut pid = PID::default();
    pid.set_pid(3.0, 0.0, 0.0);
    pid.set_gain_schedule(
        Gains {
            kp: 5.0,
            ki: 0.0,
            kd: 0.0,
        },
        Gains {
            kp: 9.0,
            ki: 0.0,
            kd: 0.0,
        },
        [40.0, 100.0, 0.0],
    );
    assert_eq!(pid.kp_at(70.0), 3.0);
}

#[test]
fn gain_scheduling_linear_on_setpoint_interpolates() {
    let mut pid = PID::default();
    pid.set_gain_schedule(
        Gains {
            kp: 5.0,
            ki: 0.0,
            kd: 0.0,
        },
        Gains {
            kp: 9.0,
            ki: 0.0,
            kd: 0.0,
        },
        [40.0, 100.0, 0.0],
    );
    pid.set_gain_scheduling(true);
    pid.set_gain_schedule_on_setpoint(true);
    pid.set_target(70.0, false);
    // line through (40, base 2) and (100, 5) at 70: 2 + 3 * 30/60 = 3.5 (base gain is 2.0)
    assert!((pid.kp_at(0.0) - 3.5).abs() < 1e-9, "{}", pid.kp_at(0.0));
}

#[test]
fn gain_schedule_default_is_disabled_without_points() {
    let s = GainSchedule::default();
    assert!(!s.enabled);
    assert!(s.on_setpoint);
    assert!(!s.quadratic);
    assert_eq!(s.points, [0.0; 3]);
}

#[test]
fn gain_schedule_state_and_derivative_gain() {
    let mut pid = PID::default();
    pid.set_gain_schedule(
        Gains {
            kp: 0.0,
            ki: 0.0,
            kd: 4.0,
        },
        Gains {
            kp: 0.0,
            ki: 0.0,
            kd: 8.0,
        },
        [0.0, 10.0, 20.0],
    );
    pid.set_gain_scheduling(true);
    pid.set_gain_schedule_quadratic(false);
    pid.set_gain_schedule_on_setpoint(false);
    // base (kd 0) at point 0, set 1 (kd 4) at point 10: the line gives 0.4 * PV, so 4 at PV 10
    assert!((pid.kd_at(10.0) - 4.0).abs() < 1e-9);
    assert_eq!(pid.gain_schedule().points, [0.0, 10.0, 20.0]);
}

// ---------------------------------------------------------------------------
// integral limits from the original helper
// ---------------------------------------------------------------------------

#[test]
fn default_pid_is_equivalent_to_python_default_constructor() {
    assert_eq!(PID::default(), PID::new(2.0, 0.03, 0.0, 1.0, 1.0, 1.0));
}

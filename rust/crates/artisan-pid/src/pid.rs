//! Software PID controller (port of `artisanlib/pid.py`).
//!
//! The controller is driven by calling [`PID::update`] with each new measurement
//! and the current time in seconds. The method returns the duty to apply when the
//! controller is active and the output has changed enough (or has been held for
//! `force_duty` cycles). The caller then forwards that value to the heater, so
//! the controller itself performs no I/O.
//!
//! Features (all as in the original):
//!
//! * Proportional, integral and derivative terms with setpoint weighting `beta`
//!   (proportional) and `gamma` (derivative).
//! * Derivative on measurement, with a derivative limit, an optional low-pass
//!   filter, damping after large setpoint changes and damping on measurement
//!   discontinuities.
//! * Optional low-pass smoothing of the output.
//! * Output limits and duty clamping, with a `dutySteps` change threshold and a
//!   `force_duty` refresh interval.
//! * Integral anti-windup: conditional integration, back-calculation when the
//!   output is clamped, dynamic integral limits, and optional integral reset or
//!   halving on large setpoint changes.
//! * Gain scheduling over a linear or quadratic interpolation of up to three gain
//!   sets, scheduled on the setpoint or on the process value.
//!
//! The original guards every accessor with a semaphore because Qt calls it from
//! several threads. In Rust, `&mut self` already gives exclusive access, so no
//! lock is needed. Share a controller between threads by wrapping it in a `Mutex`.

use crate::filter::{self, LiveSosFilter};
use crate::num::{py_max, py_min};
use crate::polyfit::polyfit;

/// Minimum time in seconds between two control computations. Calls that arrive
/// sooner are ignored.
const MIN_SAMPLE_INTERVAL: f64 = 0.05;
/// Number of recent measurements kept for discontinuity detection.
const MEASUREMENT_HISTORY_LEN: usize = 5;
/// Default setpoint change (in process units) above which the derivative is damped.
const SIGNIFICANT_SETUP_CHANGE_LIMIT_DEFAULT: f64 = 15.0;

/// One set of proportional, integral and derivative gains.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gains {
    /// Proportional gain.
    pub kp: f64,
    /// Integral gain.
    pub ki: f64,
    /// Derivative gain.
    pub kd: f64,
}

/// Gain scheduling configuration.
///
/// The three gain sets are the base set held by the controller (scheduled point
/// `points[0]`), set 1 (`points[1]`) and set 2 (`points[2]`). Set 2 only takes part
/// in quadratic scheduling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GainSchedule {
    /// When `false` the base gains are used unconditionally.
    pub enabled: bool,
    /// When `true` the scheduling variable is the setpoint, otherwise the process value.
    pub on_setpoint: bool,
    /// When `true` a quadratic through all three points is used, otherwise a line
    /// through the first two.
    pub quadratic: bool,
    /// Values of the scheduling variable at which the three gain sets apply.
    pub points: [f64; 3],
}

impl Default for GainSchedule {
    fn default() -> Self {
        Self {
            enabled: false,
            on_setpoint: true,
            quadratic: false,
            points: [0.0; 3],
        }
    }
}

/// PID controller state and configuration.
///
/// Create one with [`PID::new`] (or [`PID::default`]), configure it through the
/// setters, call [`PID::on`] to enable output, and feed measurements to
/// [`PID::update`].
///
/// # Example
///
/// ```
/// use artisan_pid::PID;
///
/// let mut pid = PID::new(2.0, 0.03, 0.0, 1.0, 1.0, 1.0);
/// pid.set_limits(0.0, 100.0);
/// pid.set_target(100.0, true);
/// pid.on();
/// assert_eq!(pid.update(Some(50.0), 1000.0), None); // first sample only initialises
/// let duty = pid.update(Some(60.0), 1001.0);
/// assert!(duty.is_some());
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct PID {
    sampling_rate: f64,

    out_min: f64,
    out_max: f64,
    duty_steps: f64,
    duty_min: f64,
    duty_max: f64,

    /// Index 0 holds the base gains (set with [`PID::set_pid`]); indices 1 and 2
    /// hold the scheduled gain sets (set with [`PID::set_gain_schedule`]).
    gains: [Gains; 3],
    schedule: GainSchedule,

    beta: f64,
    gamma: f64,

    pterm: f64,
    iterm: f64,
    dterm: f64,

    last_error: Option<f64>,
    last_input: Option<f64>,
    last_output: Option<f64>,
    last_time: Option<f64>,

    target: f64,
    last_target: f64,
    active: bool,

    output_filter_level: u32,
    output_filter: Option<LiveSosFilter>,
    derivative_filter_level: u32,
    derivative_filter: Option<LiveSosFilter>,

    force_duty: u32,
    iterations_since_duty: u32,

    derivative_limit: f64,
    measurement_history: Vec<f64>,
    setpoint_changed_significantly: bool,
    significant_setup_change_limit: f64,

    integral_windup_prevention: bool,
    integral_limit_factor: f64,
    setpoint_change_threshold: f64,
    integral_reset_on_setpoint_change: bool,
    back_calculation_factor: f64,
    integral_just_reset: bool,
}

impl Default for PID {
    /// Equivalent to `PID()` in the original: `p=2.0, i=0.03, d=0.0`, weights 1,
    /// sampling rate 1 s.
    fn default() -> Self {
        Self::new(2.0, 0.03, 0.0, 1.0, 1.0, 1.0)
    }
}

impl PID {
    /// Creates a controller with the given base gains, setpoint weights and sampling rate.
    ///
    /// `beta` weights the setpoint in the proportional term and `gamma` weights it
    /// in the derivative term. Both should be non-negative; the setters clamp them
    /// to zero. `sampling_rate` is the expected interval between samples in seconds.
    ///
    /// # Panics
    ///
    /// Panics if `sampling_rate` is not positive, since the smoothing filters
    /// cannot be designed for a non-positive rate.
    pub fn new(p: f64, i: f64, d: f64, beta: f64, gamma: f64, sampling_rate: f64) -> Self {
        assert!(sampling_rate > 0.0, "sampling_rate must be positive");
        let base = Gains {
            kp: p,
            ki: i,
            kd: d,
        };
        Self {
            sampling_rate,
            out_min: 0.0,
            out_max: 100.0,
            duty_steps: 1.0,
            duty_min: 0.0,
            duty_max: 100.0,
            gains: [base, base, base],
            schedule: GainSchedule::default(),
            beta,
            gamma,
            pterm: 0.0,
            iterm: 0.0,
            dterm: 0.0,
            last_error: None,
            last_input: None,
            last_output: None,
            last_time: None,
            target: 0.0,
            last_target: 0.0,
            active: false,
            output_filter_level: 0,
            output_filter: None,
            derivative_filter_level: 0,
            derivative_filter: None,
            force_duty: 3,
            iterations_since_duty: 0,
            derivative_limit: 100.0,
            measurement_history: Vec::new(),
            setpoint_changed_significantly: false,
            significant_setup_change_limit: SIGNIFICANT_SETUP_CHANGE_LIMIT_DEFAULT,
            integral_windup_prevention: true,
            integral_limit_factor: 1.0,
            setpoint_change_threshold: 25.0,
            integral_reset_on_setpoint_change: false,
            back_calculation_factor: 0.5,
            integral_just_reset: true,
        }
    }

    // ----------------------------------------------------------------------
    // Activation
    // ----------------------------------------------------------------------

    /// Enables the output. The next computed duty is always sent, because
    /// `last_output` is cleared.
    pub fn on(&mut self) {
        self.last_output = None;
        self.active = true;
    }

    /// Disables the output. The controller keeps computing, but
    /// [`PID::update`] returns `None` until it is enabled again.
    pub fn off(&mut self) {
        self.active = false;
    }

    /// Returns `true` while the output is enabled.
    pub fn is_active(&self) -> bool {
        self.active
    }

    // ----------------------------------------------------------------------
    // Control loop
    // ----------------------------------------------------------------------

    /// Processes one measurement and returns the duty to apply, if any.
    ///
    /// * `measurement`: the process value. `None` and `-1.0` are rejected as
    ///   invalid readings; no control step runs for them. While the controller is
    ///   inactive, any reading that is not `None` (including `-1.0`) first moves the
    ///   setpoint onto the reading, which gives a bumpless transfer when the controller
    ///   is enabled.
    /// * `now`: the current time in seconds. Successive calls must use the same
    ///   clock. A control step runs only if at least 0.05 s has passed since the
    ///   last one; the first valid call only records the initial state.
    ///
    /// Returns `Some(duty)` when the controller is active and the duty should be
    /// sent to the heater, otherwise `None`. The duty is already clamped to the
    /// duty limits. Callers that want a callback can call this and invoke their
    /// function on `Some`.
    pub fn update(&mut self, measurement: Option<f64>, now: f64) -> Option<f64> {
        if let Some(reading) = measurement {
            if !self.active {
                // bumpless transfer: track the process value while off
                self.target = reading;
            }
        }
        // reject error values (-1 is the sentinel used by the device drivers)
        let input = match measurement {
            Some(value) if value != -1.0 => value,
            _ => return None,
        };

        let err = self.target - input;
        let last_time = match (self.last_time, self.last_error) {
            (Some(t), Some(_)) => t,
            _ => {
                self.last_time = Some(now);
                self.last_error = Some(err);
                self.last_input = Some(input);
                return None;
            }
        };

        let dt = now - last_time;
        if dt >= MIN_SAMPLE_INTERVAL {
            self.control_step(input, err, dt, now)
        } else {
            None
        }
    }

    /// One control computation for a measurement taken `dt` seconds after the previous one.
    fn control_step(&mut self, input: f64, err: f64, dt: f64, now: f64) -> Option<f64> {
        // setpoint change: adjust the derivative flag and the integral term
        let setpoint_change = self.target - self.last_target;
        if setpoint_change.abs() > 0.001 {
            self.setpoint_changed_significantly = setpoint_change.abs()
                > self.significant_setup_change_limit
                && self.significant_setup_change_limit > 0.0;
            self.handle_setpoint_change_integral(setpoint_change);
        } else {
            // gradually clear the setpoint changed flag
            self.setpoint_changed_significantly = false;
        }

        // proportional term first; needed for the saturation check
        self.pterm = self.kp_at(input) * (self.beta * self.target - input);

        // integrate only if that cannot worsen saturation
        let output_before_integration = self.pterm + self.iterm;
        if self.should_integrate(err, output_before_integration) {
            self.iterm += self.ki_at(input) * err * dt;
            self.iterm = self.apply_integral_limits(input, self.iterm);
        }
        self.integral_just_reset = false;

        self.dterm = self.calculate_derivative(input, dt);
        // recorded after the derivative, because the derivative checks for discontinuities
        self.update_measurement_history(input);

        self.last_time = Some(now);
        self.last_error = Some(err);
        self.last_input = Some(input);
        self.last_target = self.target;

        let mut output = self.pterm + self.iterm + self.dterm;
        output = self.smooth_output(output);

        // clamp to the output range and back-calculate the integral on clamping
        let output_before_clamp = output;
        if output > self.out_max {
            output = self.out_max;
        } else if output < self.out_min {
            output = self.out_min;
        }
        self.back_calculate_integral(input, output_before_clamp, output);

        let final_output = py_min(self.duty_max, py_max(self.duty_min, output));
        let should_send = match self.last_output {
            None => true,
            Some(last) => {
                self.iterations_since_duty >= self.force_duty
                    || final_output >= last + self.duty_steps
                    || final_output <= last - self.duty_steps
            }
        };
        let mut result = None;
        if should_send {
            if self.active {
                result = Some(final_output);
            }
            // kept to initialise the integral term when the controller is re-enabled
            self.last_output = Some(output);
        }
        self.iterations_since_duty = if result.is_some() {
            0
        } else {
            self.iterations_since_duty.saturating_add(1)
        };
        result
    }

    /// Resets the controller to its initial state while keeping its configuration.
    pub fn reset(&mut self) {
        self.init();
    }

    /// Clears the integrator, the derivative history and the filters. Configuration
    /// (gains, limits, filter levels and anti-windup settings) is kept.
    pub fn init(&mut self) {
        // filters are rebuilt on each init, as in the original
        self.derivative_filter = Some(filter::derivative_filter(self.sampling_rate));
        self.output_filter = Some(filter::output_filter(self.sampling_rate));

        self.last_error = Some(0.0);
        self.last_input = None;
        self.last_time = None;
        self.pterm = 0.0;
        self.iterm = 0.0;
        self.last_output = None;

        self.last_target = self.target;
        self.measurement_history.clear();
        self.setpoint_changed_significantly = false;
        self.integral_just_reset = false;
    }

    /// Sets the setpoint. If `reinit` is `true`, the controller state is cleared
    /// as well, as [`PID::init`] does. Otherwise only the setpoint changes, and the
    /// next update treats the change as a setpoint step.
    pub fn set_target(&mut self, target: f64, reinit: bool) {
        self.target = target;
        if reinit {
            self.init();
        }
    }

    /// Current setpoint.
    pub fn target(&self) -> f64 {
        self.target
    }

    // ----------------------------------------------------------------------
    // Gains and gain scheduling
    // ----------------------------------------------------------------------

    /// Sets the base gains. Negative values are clamped to zero.
    pub fn set_pid(&mut self, p: f64, i: f64, d: f64) {
        self.gains[0] = Gains {
            kp: py_max(p, 0.0),
            ki: py_max(i, 0.0),
            kd: py_max(d, 0.0),
        };
    }

    /// Base gains (without scheduling).
    pub fn base_gains(&self) -> Gains {
        self.gains[0]
    }

    /// Sets the setpoint weights. `None` leaves a weight unchanged. Negative values
    /// are clamped to zero.
    pub fn set_weights(&mut self, beta: Option<f64>, gamma: Option<f64>) {
        if let Some(b) = beta {
            self.beta = py_max(b, 0.0);
        }
        if let Some(g) = gamma {
            self.gamma = py_max(g, 0.0);
        }
    }

    /// Sets the gain sets used by gain scheduling and the points at which they
    /// apply. `set1` and `set2` correspond to `points[1]` and `points[2]`; the base
    /// gains (`points[0]`) are set with [`PID::set_pid`].
    pub fn set_gain_schedule(&mut self, set1: Gains, set2: Gains, points: [f64; 3]) {
        self.gains[1] = set1;
        self.gains[2] = set2;
        self.schedule.points = points;
    }

    /// Enables or disables gain scheduling.
    pub fn set_gain_scheduling(&mut self, enabled: bool) {
        self.schedule.enabled = enabled;
    }

    /// Chooses the scheduling variable: `true` for the setpoint, `false` for the process value.
    pub fn set_gain_schedule_on_setpoint(&mut self, on_setpoint: bool) {
        self.schedule.on_setpoint = on_setpoint;
    }

    /// Chooses linear (`false`) or quadratic (`true`) interpolation between the gain sets.
    pub fn set_gain_schedule_quadratic(&mut self, quadratic: bool) {
        self.schedule.quadratic = quadratic;
    }

    /// Current gain scheduling configuration.
    pub fn gain_schedule(&self) -> GainSchedule {
        self.schedule
    }

    /// Proportional gain at process value `pv`, after scheduling.
    pub fn kp_at(&self, pv: f64) -> f64 {
        self.scheduled(pv, [self.gains[0].kp, self.gains[1].kp, self.gains[2].kp])
    }

    /// Integral gain at process value `pv`, after scheduling.
    pub fn ki_at(&self, pv: f64) -> f64 {
        self.scheduled(pv, [self.gains[0].ki, self.gains[1].ki, self.gains[2].ki])
    }

    /// Derivative gain at process value `pv`, after scheduling.
    pub fn kd_at(&self, pv: f64) -> f64 {
        self.scheduled(pv, [self.gains[0].kd, self.gains[1].kd, self.gains[2].kd])
    }

    /// Interpolates one gain across the schedule.
    ///
    /// `y` holds the gain value of each of the three sets. The result is the line
    /// (or quadratic) through the schedule points evaluated at the setpoint or the
    /// process value, clamped to the range of the gain values. Without a usable fit
    /// the first value is returned.
    fn scheduled(&self, pv: f64, y: [f64; 3]) -> f64 {
        if !self.schedule.enabled {
            return y[0];
        }
        let s = self.schedule.points;
        let all_zero = s[0] == 0.0 && s[1] == 0.0 && s[2] == 0.0;
        let coefficients = if self.schedule.quadratic && !all_zero {
            polyfit(&s, &y, 2)
        } else if !(s[0] == 0.0 && s[1] == 0.0) {
            polyfit(&s[..2], &y[..2], 1)
        } else {
            None
        };
        let Some(coefficients) = coefficients else {
            return y[0];
        };
        let x = if self.schedule.on_setpoint {
            self.target
        } else {
            pv
        };
        // Horner evaluation, highest power first, as numpy.poly1d does.
        let mapped = coefficients.iter().fold(0.0, |acc, &c| acc * x + c);
        let (max_param, min_param) = if self.schedule.quadratic {
            (
                py_max(py_max(y[0], y[1]), y[2]),
                py_min(py_min(y[0], y[1]), y[2]),
            )
        } else {
            (py_max(y[0], y[1]), py_min(y[0], y[1]))
        };
        py_max(min_param, py_min(max_param, mapped))
    }

    // ----------------------------------------------------------------------
    // Integral and derivative helpers
    // ----------------------------------------------------------------------

    /// Integral limits for the current output range, widened for `beta != 1`.
    ///
    /// The result is `max(lower, min(upper, iterm))`. The upper limit is shifted by
    /// `kp * (1 - beta) * target` because a negative proportional term (`beta < 0`)
    /// must be compensated by the integral.
    pub fn apply_integral_limits(&self, pv: f64, iterm: f64) -> f64 {
        let (integral_min, integral_max) =
            integral_limits(self.out_min, self.out_max, self.integral_limit_factor);
        let integral_max = integral_max + self.kp_at(pv) * (1.0 - self.beta) * self.target;
        py_max(integral_min, py_min(integral_max, iterm))
    }

    /// Whether the integral may be updated this cycle (anti-windup).
    fn should_integrate(&self, error: f64, output_before_clamp: f64) -> bool {
        if !self.integral_windup_prevention {
            return true;
        }
        // do not integrate right after an integral reset
        if self.integral_just_reset {
            return false;
        }
        // do not integrate when saturated and the error would drive it further
        !(output_before_clamp > self.out_max && error > 0.0)
            && !(output_before_clamp < self.out_min && error < 0.0)
    }

    /// Resets or halves the integral term on a large setpoint change, if enabled.
    fn handle_setpoint_change_integral(&mut self, setpoint_change: f64) {
        if !self.integral_reset_on_setpoint_change {
            return;
        }
        if setpoint_change.abs() > self.setpoint_change_threshold {
            self.iterm = 0.0;
            self.integral_just_reset = true;
        } else if setpoint_change.abs() > self.setpoint_change_threshold * 0.5 {
            self.iterm *= 0.5;
        }
    }

    /// Reduces the integral by the clamped excess (back-calculation anti-windup).
    fn back_calculate_integral(
        &mut self,
        pv: f64,
        output_before_clamp: f64,
        output_after_clamp: f64,
    ) {
        if !self.integral_windup_prevention {
            return;
        }
        if (output_before_clamp - output_after_clamp).abs() > 0.001 {
            let excess = output_before_clamp - output_after_clamp;
            if self.ki_at(pv) != 0.0 {
                self.iterm -= excess * self.back_calculation_factor;
                self.iterm = self.apply_integral_limits(pv, self.iterm);
            }
        }
    }

    /// Derivative term on the measurement, with the kick-prevention steps.
    fn calculate_derivative(&mut self, current: f64, dt: f64) -> f64 {
        let Some(last_input) = self.last_input else {
            return 0.0;
        };
        let error = self.gamma * self.target - current;
        let last_error = self.gamma * self.last_target - last_input;
        let mut derror = (error - last_error) / dt;

        // filter before the limits, as the original does
        if self.derivative_filter_level > 0 {
            let sampling_rate = self.sampling_rate;
            let f = self
                .derivative_filter
                .get_or_insert_with(|| filter::derivative_filter(sampling_rate));
            derror = f.process(derror);
        }

        if derror.abs() > self.derivative_limit {
            derror = if derror > 0.0 {
                self.derivative_limit
            } else {
                -self.derivative_limit
            };
        }

        // damp the derivative after a significant setpoint change:
        // by up to 50% when gamma >= 1, by 0% when gamma = 0
        if self.setpoint_changed_significantly {
            derror *= 1.0 - py_max(0.0, py_min(1.0, self.gamma)) / 2.0;
        }

        // damp on a measurement discontinuity
        if self.detect_measurement_discontinuity(current) {
            derror *= 0.3;
        }

        self.kd_at(current) * derror
    }

    /// Whether the new measurement jumps far beyond the recent rate of change.
    fn detect_measurement_discontinuity(&self, current: f64) -> bool {
        let history = &self.measurement_history;
        if history.len() < 2 {
            return false;
        }
        let len = history.len();
        // changes between the most recent pairs, at most MEASUREMENT_HISTORY_LEN - 1 of them
        let count = len.min(MEASUREMENT_HISTORY_LEN - 1) - 1;
        let total: f64 = (1..=count)
            .map(|i| (history[len - i] - history[len - i - 1]).abs())
            .sum();
        let avg_recent_change = total / count as f64;
        let current_change = (current - history[len - 1]).abs();
        current_change > 2.5 * avg_recent_change && current_change > 1.0
    }

    fn update_measurement_history(&mut self, current: f64) {
        self.measurement_history.push(current);
        if self.measurement_history.len() > MEASUREMENT_HISTORY_LEN {
            self.measurement_history.remove(0);
        }
    }

    fn smooth_output(&mut self, output: f64) -> f64 {
        if self.output_filter_level > 0 {
            let sampling_rate = self.sampling_rate;
            let f = self
                .output_filter
                .get_or_insert_with(|| filter::output_filter(sampling_rate));
            return f.process(output);
        }
        output
    }

    // ----------------------------------------------------------------------
    // Output and duty configuration
    // ----------------------------------------------------------------------

    /// Sets the output range. The integral limits are derived from it.
    pub fn set_limits(&mut self, out_min: f64, out_max: f64) {
        self.out_min = out_min;
        self.out_max = out_max;
    }

    /// Minimum output value.
    pub fn out_min(&self) -> f64 {
        self.out_min
    }

    /// Maximum output value.
    pub fn out_max(&self) -> f64 {
        self.out_max
    }

    /// Minimum duty change needed to send a new duty to the heater.
    pub fn set_duty_steps(&mut self, steps: f64) {
        self.duty_steps = steps;
    }

    /// Lower duty clamp.
    pub fn set_duty_min(&mut self, min: f64) {
        self.duty_min = min;
    }

    /// Upper duty clamp.
    pub fn set_duty_max(&mut self, max: f64) {
        self.duty_max = max;
    }

    /// The last duty sent, clamped to the duty limits. `None` before any output has been computed.
    pub fn duty(&self) -> Option<f64> {
        self.last_output
            .map(|last| py_min(self.duty_max, py_max(self.duty_min, last)))
    }

    /// Sets how many update cycles may pass before the duty is re-sent even if unchanged.
    pub fn set_force_duty(&mut self, cycles: u32) {
        self.force_duty = cycles;
    }

    // ----------------------------------------------------------------------
    // Observers
    // ----------------------------------------------------------------------

    /// Proportional term of the last control step.
    pub fn pterm(&self) -> f64 {
        self.pterm
    }

    /// Integral term of the last control step.
    pub fn iterm(&self) -> f64 {
        self.iterm
    }

    /// Derivative term of the last control step.
    pub fn dterm(&self) -> f64 {
        self.dterm
    }

    /// Setpoint minus measurement at the last control step, or zero if none has run.
    pub fn error(&self) -> f64 {
        self.last_error.unwrap_or(0.0)
    }

    /// Output of the last control step before duty clamping. `None` after
    /// [`PID::on`], [`PID::init`] or before the first step.
    pub fn last_output(&self) -> Option<f64> {
        self.last_output
    }

    /// Iterations since the duty was last sent.
    pub fn iterations_since_duty(&self) -> u32 {
        self.iterations_since_duty
    }

    /// Recent measurements (at most five) used for discontinuity detection.
    pub fn measurement_history(&self) -> &[f64] {
        &self.measurement_history
    }

    /// Whether the last setpoint change exceeded the significant-change limit.
    pub fn setpoint_changed_significantly(&self) -> bool {
        self.setpoint_changed_significantly
    }

    // ----------------------------------------------------------------------
    // Filters
    // ----------------------------------------------------------------------

    /// Sets the output smoothing level. `0` disables smoothing. With `reset`, the
    /// output filter is rebuilt and its state cleared.
    pub fn set_output_filter_level(&mut self, level: u32, reset: bool) {
        self.output_filter_level = level;
        if reset {
            self.output_filter = Some(filter::output_filter(self.sampling_rate));
        }
    }

    /// Sets the derivative smoothing level. `0` disables filtering. With `reset`,
    /// the derivative filter is rebuilt and its state cleared.
    pub fn set_derivative_filter_level(&mut self, level: u32, reset: bool) {
        self.derivative_filter_level = level;
        if reset {
            self.derivative_filter = Some(filter::derivative_filter(self.sampling_rate));
        }
    }

    /// Sets the sampling interval in seconds. Non-positive values are ignored.
    pub fn set_sampling_rate(&mut self, sampling_rate: f64) {
        if sampling_rate > 0.0 {
            self.sampling_rate = sampling_rate;
        }
    }

    /// Sampling interval in seconds.
    pub fn sampling_rate(&self) -> f64 {
        self.sampling_rate
    }

    // ----------------------------------------------------------------------
    // Derivative and integral anti-windup settings
    // ----------------------------------------------------------------------

    /// Maximum absolute derivative contribution. Negative values are clamped to zero.
    pub fn set_derivative_limit(&mut self, limit: f64) {
        self.derivative_limit = py_max(0.0, limit);
    }

    /// Maximum absolute derivative contribution.
    pub fn derivative_limit(&self) -> f64 {
        self.derivative_limit
    }

    /// Setpoint change (process units) above which the derivative is damped.
    /// Non-positive values disable the damping.
    pub fn set_significant_setup_change_limit(&mut self, limit: f64) {
        self.significant_setup_change_limit = limit;
    }

    /// Enables or disables conditional integration and back-calculation.
    pub fn set_integral_windup_prevention(&mut self, enabled: bool) {
        self.integral_windup_prevention = enabled;
    }

    /// Whether conditional integration and back-calculation are enabled.
    pub fn integral_windup_prevention(&self) -> bool {
        self.integral_windup_prevention
    }

    /// Enables or disables clearing the integral on large setpoint changes.
    pub fn set_integral_reset_on_setpoint_change(&mut self, enabled: bool) {
        self.integral_reset_on_setpoint_change = enabled;
    }

    /// Whether the integral is cleared on large setpoint changes.
    pub fn integral_reset_on_setpoint_change(&self) -> bool {
        self.integral_reset_on_setpoint_change
    }

    /// Fraction of the output range the integral may cover, clamped to `[0, 1]`.
    pub fn set_integral_limit_factor(&mut self, factor: f64) {
        self.integral_limit_factor = py_max(0.0, py_min(1.0, factor));
    }

    /// Fraction of the output range the integral may cover.
    pub fn integral_limit_factor(&self) -> f64 {
        self.integral_limit_factor
    }

    /// Setpoint change (process units) that counts as large for the integral
    /// handling. Negative values are clamped to zero.
    pub fn set_setpoint_change_threshold(&mut self, threshold: f64) {
        self.setpoint_change_threshold = py_max(0.0, threshold);
    }

    /// Setpoint change threshold for the integral handling.
    pub fn setpoint_change_threshold(&self) -> f64 {
        self.setpoint_change_threshold
    }
}

/// Integral limits `(min, max)` for an output range and limit factor.
///
/// A non-negative range gets `[0, range]`, a non-positive range gets `[-range, 0]`,
/// and a range spanning zero is symmetric around zero, using half the range on each side.
fn integral_limits(out_min: f64, out_max: f64, factor: f64) -> (f64, f64) {
    let range = (out_max - out_min) * factor;
    if out_min >= 0.0 {
        (0.0, range)
    } else if out_max <= 0.0 {
        (-range, 0.0)
    } else {
        let half = range / 2.0;
        (-half, half)
    }
}

#[cfg(test)]
mod tests;

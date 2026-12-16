//! Setpoint selection and PID driving (the software PID of `artisanlib/pid_control.py`).
//!
//! The controller keeps no clock of its own. The caller passes `now` (seconds, the
//! same clock as the PID) and the process value to [`PidController::tick`]. Calls to
//! [`PidController::on`], [`PidController::off`] and [`PidController::set_mode`] only
//! change state; the resulting events are returned by the next tick, and a
//! ramp/soak profile starts at the time of that tick.

use crate::rs_sets::{RsSet, RS_SETS};
use artisan_pid::{GainSchedule, Gains, RampSoakEvent, RampSoakProfile, RampSoakRunner, Segment, SvSmoother, PID};

#[cfg(test)]
mod tests;

/// Most ramp/soak rows the table holds.
/// Ramp/soak rows, as Python's `svLen` (pid_control.py: "should stay at 8 for
/// compatibility reasons"); more rows would be dropped when Python loads the profile.
pub const MAX_SEGMENTS: usize = 8;

/// Derivative limit used by `pid_control.py` (`pidDlimit`).
const DERIVATIVE_LIMIT: f64 = 500.0;

/// Where the setpoint comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvMode {
    /// The manual SV value.
    Manual,
    /// The ramp/soak table, from the moment the controller is switched on.
    RampSoak,
    /// A background profile, supplied by the caller on every tick.
    Background,
}

impl SvMode {
    /// All modes in display order.
    pub const ALL: [SvMode; 3] = [SvMode::Manual, SvMode::RampSoak, SvMode::Background];

    /// Button label.
    pub fn label(self) -> &'static str {
        match self {
            SvMode::Manual => "Manual",
            SvMode::RampSoak => "Ramp-Soak",
            SvMode::Background => "Background",
        }
    }
}

/// One row of the ramp/soak table (the `svValues`, `svRamps`, ... lists at index `i`).
#[derive(Debug, Clone, PartialEq)]
pub struct RampSoakRow {
    /// Target setpoint.
    pub sv: f64,
    /// Ramp duration in seconds.
    pub ramp: u32,
    /// Soak duration in seconds.
    pub soak: u32,
    /// Alarm action index (`svActions`), -1 for none. Raised once the segment has passed.
    pub action: i32,
    /// Alarm beep flag (`svBeeps`). Kept for profiles; not shown in the panel (no sound output).
    pub beep: bool,
    /// Alarm description (`svDescriptions`): the action's argument, or the popup text.
    pub description: String,
}

impl Default for RampSoakRow {
    fn default() -> Self {
        Self {
            sv: 0.0,
            ramp: 0,
            soak: 0,
            action: -1,
            beep: false,
            description: String::new(),
        }
    }
}

/// Configuration of the software PID. Everything here can be changed through
/// [`PidController::set_settings`]; the profile keys are a subset (see `profile.rs`).
#[derive(Debug, Clone, PartialEq)]
pub struct PidSettings {
    /// Base gains (`pidKp`, `pidKi`, `pidKd`).
    pub gains: Gains,
    /// Gain set 1 (`pidKp1`, ...), used by gain scheduling at `schedule.points[1]`.
    pub set1: Gains,
    /// Gain set 2 (`pidKp2`, ...), used by quadratic gain scheduling at `schedule.points[2]`.
    pub set2: Gains,
    /// Gain scheduling flags and points (`gain_scheduling*`, `pidSchedule0..2`).
    pub schedule: GainSchedule,
    /// Proportional setpoint weight (`pidPsetpointWeight`).
    pub p_weight: f64,
    /// Derivative setpoint weight (`pidDsetpointWeight`).
    pub d_weight: f64,
    /// Process value input (`pidSource`): 1 is BT, 2 is ET, 3 and up are extra curves.
    pub source: u32,
    /// Background follow lookahead in seconds (`svLookahead`). The caller applies it.
    pub lookahead: u32,
    /// Lower clamp of the duty (also the output minimum).
    pub duty_min: f64,
    /// Upper clamp of the duty (also the output maximum).
    pub duty_max: f64,
    /// Minimum duty change before a new duty is sent.
    pub duty_steps: f64,
    /// Expected interval between control steps in seconds (`delay` / 1000).
    pub sampling_interval: f64,
    /// Lower end of the manual SV range (slider minimum).
    pub sv_min: f64,
    /// Upper end of the manual SV range (slider maximum).
    pub sv_max: f64,
    /// Manual setpoint (`svValue`).
    pub manual_sv: f64,
    /// Window of the background SV smoother; 0 disables smoothing.
    pub sv_smoothing: usize,
    /// Ramp/soak table label (`svLabel`).
    pub label: String,
    /// Ramp/soak table, at most [`MAX_SEGMENTS`] rows.
    pub rows: Vec<RampSoakRow>,
    /// The stored ramp/soak sets (`RS_sv*` in pid_control.py), [`RS_SETS`] of them.
    /// See `rs_sets.rs`.
    pub rs_sets: [RsSet; RS_SETS],
    /// Derivative limit (`pidDlimit`): the largest derivative error counted, `>= 0`.
    pub derivative_limit: f64,
    /// Integral limit factor (`pidIlimitFactor`), in `[0, 1]`.
    pub integral_limit_factor: f64,
    /// Advanced integral windup prevention (`pidIWP`).
    pub integral_windup_prevention: bool,
}

impl PidSettings {
    /// Defaults from `pid_control.py` for the temperature unit `mode` (`'C'` or `'F'`).
    pub fn for_mode(mode: char) -> Self {
        let fahrenheit = mode == 'F';
        let gains = if fahrenheit {
            Gains { kp: 8.3334, ki: 0.00556, kd: 11.1111 }
        } else {
            Gains { kp: 15.0, ki: 0.01, kd: 20.0 }
        };
        let (sv_max, manual_sv) = if fahrenheit { (446.0, 356.0) } else { (230.0, 180.0) };
        Self {
            gains,
            set1: gains,
            set2: gains,
            schedule: GainSchedule::default(),
            p_weight: 1.0,
            d_weight: 1.0,
            source: 1,
            lookahead: 0,
            duty_min: 0.0,
            duty_max: 100.0,
            duty_steps: 1.0,
            sampling_interval: 1.0,
            sv_min: 0.0,
            sv_max,
            manual_sv,
            sv_smoothing: 0,
            label: String::new(),
            rows: Vec::new(),
            rs_sets: std::array::from_fn(|_| RsSet::default()),
            derivative_limit: DERIVATIVE_LIMIT,
            integral_limit_factor: 1.0,
            integral_windup_prevention: true,
        }
    }

    /// The ramp/soak table as an `artisan_pid` profile.
    pub fn profile(&self) -> RampSoakProfile {
        RampSoakProfile::new(
            self.rows
                .iter()
                .map(|r| Segment { sv: r.sv, ramp: r.ramp, soak: r.soak })
                .collect(),
        )
    }

    /// Clamps every field to the range the controller and the dialog accept.
    fn sanitized(mut self) -> Self {
        fn finite_or(v: f64, fallback: f64) -> f64 {
            if v.is_finite() { v } else { fallback }
        }
        fn clamp_gains(g: Gains) -> Gains {
            Gains {
                kp: finite_or(g.kp, 0.0).max(0.0),
                ki: finite_or(g.ki, 0.0).max(0.0),
                kd: finite_or(g.kd, 0.0).max(0.0),
            }
        }
        self.gains = clamp_gains(self.gains);
        self.set1 = clamp_gains(self.set1);
        self.set2 = clamp_gains(self.set2);
        self.schedule.points = self.schedule.points.map(|p| finite_or(p, 0.0));
        self.p_weight = finite_or(self.p_weight, 1.0).clamp(0.0, 2.0);
        self.d_weight = finite_or(self.d_weight, 1.0).clamp(0.0, 2.0);
        self.source = self.source.max(1);
        self.duty_min = finite_or(self.duty_min, 0.0).clamp(-100.0, 100.0);
        self.duty_max = finite_or(self.duty_max, 100.0).clamp(self.duty_min, 100.0);
        self.duty_steps = finite_or(self.duty_steps, 1.0).max(0.0);
        self.sampling_interval = if self.sampling_interval.is_finite() && self.sampling_interval > 0.0 {
            self.sampling_interval
        } else {
            1.0
        };
        self.sv_min = finite_or(self.sv_min, 0.0).clamp(0.0, 999.0);
        self.sv_max = finite_or(self.sv_max, 999.0).clamp(self.sv_min, 999.0);
        self.manual_sv = finite_or(self.manual_sv, self.sv_min).clamp(self.sv_min, self.sv_max);
        self.derivative_limit = finite_or(self.derivative_limit, DERIVATIVE_LIMIT).max(0.0);
        self.integral_limit_factor = finite_or(self.integral_limit_factor, 1.0).clamp(0.0, 1.0);
        self.rows.truncate(MAX_SEGMENTS);
        for row in &mut self.rows {
            row.sv = finite_or(row.sv, 0.0);
        }
        for set in &mut self.rs_sets {
            set.rows.truncate(MAX_SEGMENTS);
            for row in &mut set.rows {
                row.sv = finite_or(row.sv, 0.0);
            }
        }
        self
    }
}

/// Something the controller reports from [`PidController::tick`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PidEvent {
    /// The controller was switched on.
    On,
    /// The controller was switched off.
    Off,
    /// The SV mode changed.
    ModeChanged(SvMode),
    /// A ramp/soak transition, as reported by [`RampSoakRunner`].
    RampSoak(RampSoakEvent),
}

/// Result of one [`PidController::tick`].
#[derive(Debug, Clone, PartialEq)]
pub struct PidOutput {
    /// The setpoint in use after this tick.
    pub sv: f64,
    /// The duty sent by the PID on this tick, if it sent one. [`PidController::duty`]
    /// keeps the last one.
    pub duty: Option<f64>,
    /// Events since the previous tick, in order.
    pub events: Vec<PidEvent>,
}

/// Software PID with setpoint selection. See the module docs for the clock model.
pub struct PidController {
    settings: PidSettings,
    pid: PID,
    mode: SvMode,
    sv: f64,
    rs: Option<RampSoakRunner>,
    rs_started_at: f64,
    rs_start_reading: f64,
    rs_pending: bool,
    last_now: Option<f64>,
    smoother: SvSmoother,
    duty: Option<f64>,
    queued: Vec<PidEvent>,
}

impl PidController {
    /// Creates a switched-off controller in manual mode with the given settings.
    pub fn new(settings: PidSettings) -> Self {
        let settings = settings.sanitized();
        let mut pid = PID::new(
            settings.gains.kp,
            settings.gains.ki,
            settings.gains.kd,
            settings.p_weight,
            settings.d_weight,
            settings.sampling_interval,
        );
        pid.set_output_filter_level(0, true);
        pid.set_derivative_filter_level(0, true);
        apply_pid(&mut pid, &settings);
        Self {
            sv: settings.manual_sv,
            smoother: SvSmoother::new(settings.sv_smoothing),
            settings,
            pid,
            mode: SvMode::Manual,
            rs: None,
            rs_started_at: 0.0,
            rs_start_reading: 0.0,
            rs_pending: false,
            last_now: None,
            duty: None,
            queued: Vec::new(),
        }
    }

    /// Current settings.
    pub fn settings(&self) -> &PidSettings {
        &self.settings
    }

    /// Replaces the settings. Values are clamped (see `PidSettings::sanitized`). A
    /// changed manual SV becomes the setpoint at once. A table edit while ramp/soak
    /// is running resynchronises the runner silently, so segments already passed do
    /// not fire their events again.
    pub fn set_settings(&mut self, settings: PidSettings) {
        let new = settings.sanitized();
        let rows_changed = new.rows != self.settings.rows;
        let manual_changed = new.manual_sv != self.settings.manual_sv;
        apply_pid(&mut self.pid, &new);
        self.smoother.set_factor(new.sv_smoothing);
        self.settings = new;
        if manual_changed {
            self.sv = self.settings.manual_sv;
            if self.pid.is_active() {
                self.pid.set_target(self.sv, false);
            }
        }
        if rows_changed {
            self.resync_ramp_soak();
        }
    }

    /// Current SV mode.
    pub fn mode(&self) -> SvMode {
        self.mode
    }

    /// Changes the SV mode. Switching to ramp/soak while on restarts the profile at the next tick.
    pub fn set_mode(&mut self, mode: SvMode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.queued.push(PidEvent::ModeChanged(mode));
        self.rs = None;
        self.rs_pending = false;
        if self.pid.is_active() {
            match mode {
                SvMode::RampSoak => self.rs_pending = true,
                SvMode::Manual => {
                    self.sv = self.settings.manual_sv;
                    self.pid.set_target(self.sv, false);
                }
                SvMode::Background => {}
            }
        }
    }

    /// The manual SV.
    pub fn manual_sv(&self) -> f64 {
        self.settings.manual_sv
    }

    /// Sets the manual SV (clamped to the SV range).
    pub fn set_manual_sv(&mut self, sv: f64) {
        let mut s = self.settings.clone();
        s.manual_sv = sv;
        self.set_settings(s);
    }

    /// Moves the manual SV by `diff` (the panel's -5, -1, +1 and +5 buttons).
    pub fn adjust_manual_sv(&mut self, diff: f64) {
        self.set_manual_sv(self.settings.manual_sv + diff);
    }

    /// The setpoint in use.
    pub fn sv(&self) -> f64 {
        self.sv
    }

    /// Whether the output is enabled.
    pub fn is_on(&self) -> bool {
        self.pid.is_active()
    }

    /// Last duty sent to the heater, `None` while off.
    pub fn duty(&self) -> Option<f64> {
        self.duty
    }

    /// Switches the output on. The next tick starts ramp/soak from its time and process value.
    pub fn on(&mut self) {
        if self.pid.is_active() {
            return;
        }
        self.pid.on();
        self.pid.set_target(self.sv, false);
        self.duty = None;
        self.rs = None;
        self.rs_pending = self.mode == SvMode::RampSoak;
        self.queued.push(PidEvent::On);
    }

    /// Switches the output off. The PID keeps tracking the process value, so
    /// switching on again gives a bumpless start.
    pub fn off(&mut self) {
        if !self.pid.is_active() {
            return;
        }
        self.pid.off();
        self.rs = None;
        self.rs_pending = false;
        self.duty = None;
        self.queued.push(PidEvent::Off);
    }

    /// Runs one control step.
    ///
    /// * `now`: time in seconds. Must not run backwards between calls.
    /// * `pv`: the process value of the selected source, `None` if there is no reading.
    /// * `background_sv`: in background mode, the background value at `now + lookahead`,
    ///   or `None` when there is none. The setpoint is then kept.
    pub fn tick(&mut self, now: f64, pv: Option<f64>, background_sv: Option<f64>) -> PidOutput {
        self.last_now = Some(now);
        let mut events = std::mem::take(&mut self.queued);
        let active = self.pid.is_active();

        if active && self.rs_pending {
            self.rs_pending = false;
            let reading = pv.unwrap_or(0.0);
            let mut rs = RampSoakRunner::new(self.settings.profile());
            rs.start(reading);
            self.rs = Some(rs);
            self.rs_started_at = now;
            self.rs_start_reading = reading;
        }

        if active {
            match self.mode {
                SvMode::Manual => self.sv = self.settings.manual_sv,
                SvMode::RampSoak => {
                    if let Some(rs) = self.rs.as_mut() {
                        let evaluation = rs.evaluate((now - self.rs_started_at).max(0.0));
                        events.extend(evaluation.events.into_iter().map(PidEvent::RampSoak));
                        if let Some(sv) = evaluation.sv {
                            self.sv = sv;
                        }
                    }
                }
                SvMode::Background => {
                    if let Some(bg) = background_sv {
                        self.sv = self.smoother.smooth(bg);
                    }
                }
            }
            self.pid.set_target(self.sv, false);
        } else if self.mode == SvMode::Background {
            if let Some(bg) = background_sv {
                self.sv = self.smoother.smooth(bg);
            }
        }

        let sent = self.pid.update(pv, now);
        if let Some(d) = sent {
            self.duty = Some(d);
        }
        PidOutput { sv: self.sv, duty: sent, events }
    }

    /// Rebuilds the runner from the edited table, keeping its position in time.
    fn resync_ramp_soak(&mut self) {
        let Some(old) = self.rs.as_ref() else { return };
        if !old.is_engaged() {
            return;
        }
        let Some(now) = self.last_now else { return };
        let mut rs = RampSoakRunner::new(self.settings.profile());
        rs.start(self.rs_start_reading);
        // Consume the events of the catch-up silently: they were already reported.
        let _ = rs.evaluate((now - self.rs_started_at).max(0.0));
        self.rs = Some(rs);
    }
}

/// Copies the PID-related settings into `pid`.
fn apply_pid(pid: &mut PID, s: &PidSettings) {
    pid.set_pid(s.gains.kp, s.gains.ki, s.gains.kd);
    pid.set_weights(Some(s.p_weight), Some(s.d_weight));
    pid.set_sampling_rate(s.sampling_interval);
    pid.set_limits(s.duty_min, s.duty_max);
    pid.set_duty_min(s.duty_min);
    pid.set_duty_max(s.duty_max);
    pid.set_duty_steps(s.duty_steps);
    pid.set_derivative_limit(s.derivative_limit);
    pid.set_integral_windup_prevention(s.integral_windup_prevention);
    pid.set_integral_limit_factor(s.integral_limit_factor);
    pid.set_gain_scheduling(s.schedule.enabled);
    pid.set_gain_schedule_on_setpoint(s.schedule.on_setpoint);
    pid.set_gain_schedule_quadratic(s.schedule.quadratic);
    pid.set_gain_schedule(s.set1, s.set2, s.schedule.points);
}

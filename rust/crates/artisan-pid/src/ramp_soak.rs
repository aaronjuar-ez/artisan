//! Ramp/soak profile evaluation and SV smoothing (port of the pure logic in
//! `artisanlib/pid_control.py`).
//!
//! A profile is a list of segments. Each segment ramps linearly from the end
//! value of the previous segment to its target `sv` over `ramp` seconds, then holds
//! that target for `soak` seconds. Zero-length ramps and soaks are skipped, as in
//! the original.
//!
//! [`RampSoakRunner`] keeps the state that the original spreads over the PID
//! controller object (current segment, passed-segment flags, engagement) and reports
//! what happened as [`RampSoakEvent`]s. The caller turns those into messages,
//! alarms and display updates. Only the evaluation logic is here, so it can be
//! tested without a GUI.

/// One ramp/soak segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Target setpoint of the segment.
    pub sv: f64,
    /// Ramp duration in seconds towards `sv`. Zero means no ramp.
    pub ramp: u32,
    /// Hold duration in seconds at `sv`. Zero means no soak.
    pub soak: u32,
}

/// A complete ramp/soak profile.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RampSoakProfile {
    /// Segments in execution order.
    pub segments: Vec<Segment>,
}

impl RampSoakProfile {
    /// Creates a profile from its segments.
    pub fn new(segments: Vec<Segment>) -> Self {
        Self { segments }
    }

    /// Total duration in seconds: the sum of all ramps and soaks (`RStotalTime`).
    pub fn total_time(&self) -> u32 {
        self.segments.iter().map(|s| s.ramp + s.soak).sum()
    }
}

/// Something that happened while evaluating a profile at some time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RampSoakEvent {
    /// A ramp segment became active for the first time. `segment` is 1-based.
    /// The original message reads "Ramp {segment}: in {duration}s to SV {sv}".
    RampStarted {
        /// 1-based segment number.
        segment: usize,
        /// Target setpoint of the ramp.
        sv: f64,
        /// Ramp duration in seconds.
        duration: u32,
    },
    /// A soak segment became active for the first time. `segment` is 1-based.
    /// The original message reads "Soak {segment}: for {duration}s at SV {sv}".
    SoakStarted {
        /// 1-based segment number.
        segment: usize,
        /// Setpoint held during the soak.
        sv: f64,
        /// Soak duration in seconds.
        duration: u32,
    },
    /// The profile has moved past the segment at `index` (0-based) for the first
    /// time. The original raises that segment's alarm here when its action is not
    /// negative, so the caller decides whether to raise it.
    SegmentPassed {
        /// 0-based segment index.
        index: usize,
    },
    /// The profile has run to the end. The runner is disengaged.
    Finished,
}

/// Result of [`RampSoakRunner::evaluate`].
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    /// Setpoint at the requested time. `None` when the runner is not engaged or the
    /// profile has finished.
    pub sv: Option<f64>,
    /// Events in the order they occurred during this evaluation.
    pub events: Vec<RampSoakEvent>,
}

/// Stateful evaluator of a ramp/soak profile.
///
/// Call [`RampSoakRunner::start`] when the controller is switched on. Then call
/// [`RampSoakRunner::evaluate`] with the elapsed profile time, in non-decreasing
/// order, on every control step.
#[derive(Debug, Clone, PartialEq)]
pub struct RampSoakRunner {
    profile: RampSoakProfile,
    engaged: bool,
    source_reading_on: f64,
    /// 1-based number of the ramp segment shown most recently; 0 means none yet.
    current_ramp_segment: usize,
    /// 1-based number of the soak segment shown most recently; 0 means none yet.
    current_soak_segment: usize,
    passed: Vec<bool>,
}

impl RampSoakRunner {
    /// Creates a runner for `profile`. It stays idle until [`RampSoakRunner::start`] is called.
    pub fn new(profile: RampSoakProfile) -> Self {
        let passed = vec![false; profile.segments.len()];
        Self {
            profile,
            engaged: false,
            source_reading_on: 0.0,
            current_ramp_segment: 0,
            current_soak_segment: 0,
            passed,
        }
    }

    /// Engages the profile. Resets the segment tracking and the passed flags. The
    /// `source_reading_on` value is the process reading when the controller was
    /// switched on. It is the starting point of a first ramp.
    pub fn start(&mut self, source_reading_on: f64) {
        self.engaged = true;
        self.source_reading_on = source_reading_on;
        self.current_ramp_segment = 0;
        self.current_soak_segment = 0;
        self.passed = vec![false; self.profile.segments.len()];
    }

    /// Disengages the profile. [`RampSoakRunner::evaluate`] returns no setpoint until
    /// the profile is started again.
    pub fn stop(&mut self) {
        self.engaged = false;
    }

    /// Whether the profile is currently engaged.
    pub fn is_engaged(&self) -> bool {
        self.engaged
    }

    /// The profile being evaluated.
    pub fn profile(&self) -> &RampSoakProfile {
        &self.profile
    }

    /// Setpoint at profile time `t` seconds, along with the events triggered.
    ///
    /// Ramps are linear interpolations from the previous segment's setpoint, which
    /// is the source reading at start for the first ramp. Soaks hold their setpoint.
    /// When `t` is past the end of the profile the runner disengages and returns
    /// [`RampSoakEvent::Finished`].
    pub fn evaluate(&mut self, t: f64) -> Evaluation {
        let mut events = Vec::new();
        if !self.engaged {
            return Evaluation { sv: None, events };
        }

        let mut segment_end_time = 0.0_f64; // end time of the current segment
        let mut prev_segment_end_time = 0.0_f64; // end time of the previous segment
        let mut segment_start_sv = 0.0_f64; // target setpoint of the current segment
                                            // target setpoint of the previous segment; the source reading at start for the first one
        let mut prev_segment_start_sv = self.source_reading_on;

        for (i, segment) in self.profile.segments.iter().enumerate() {
            let sv = segment.sv;

            // ramp
            if segment.ramp != 0 {
                segment_end_time += f64::from(segment.ramp);
                segment_start_sv = sv;
                if segment_end_time > t {
                    // t is inside this ramp
                    let slope = (segment_start_sv - prev_segment_start_sv)
                        / (segment_end_time - prev_segment_end_time);
                    if self.current_ramp_segment != i + 1 {
                        events.push(RampSoakEvent::RampStarted {
                            segment: i + 1,
                            sv,
                            duration: segment.ramp,
                        });
                        self.current_ramp_segment = i + 1;
                    }
                    return Evaluation {
                        sv: Some(prev_segment_start_sv + slope * (t - prev_segment_end_time)),
                        events,
                    };
                }
            }
            // The original also copies the segment end and start here. Nothing reads
            // those values before the soak branch below overwrites or re-derives them,
            // so the copy is omitted.

            // soak
            if segment.soak != 0 {
                segment_end_time += f64::from(segment.soak);
                segment_start_sv = sv;
                if segment_end_time > t {
                    // t is inside this soak; the soak holds its setpoint even if the ramp was zero
                    prev_segment_start_sv = segment_start_sv;
                    if self.current_soak_segment != i + 1 {
                        self.current_soak_segment = i + 1;
                        events.push(RampSoakEvent::SoakStarted {
                            segment: i + 1,
                            sv,
                            duration: segment.soak,
                        });
                    }
                    return Evaluation {
                        sv: Some(prev_segment_start_sv),
                        events,
                    };
                }
            }
            prev_segment_end_time = segment_end_time;
            prev_segment_start_sv = segment_start_sv;

            // segments that have been passed
            if (self.current_ramp_segment > i || self.current_soak_segment > 1) && !self.passed[i] {
                self.passed[i] = true;
                events.push(RampSoakEvent::SegmentPassed { index: i });
            }
        }

        events.push(RampSoakEvent::Finished);
        self.engaged = false;
        Evaluation { sv: None, events }
    }
}

/// Maps a timestamp onto the profile clock, as `PIDcontrol.calcSV` does in ramp/soak mode.
///
/// * `tx`: timestamp of the sample.
/// * `flag_start`: whether recording has started (after CHARGE).
/// * `rs_time_after_charge`: whether the profile runs from CHARGE rather than from PID ON.
/// * `time_pid_on`: time at which the controller was switched on.
/// * `charge_time`: the CHARGE timestamp, if one has been recorded.
///
/// Without recording, or when the profile does not start at CHARGE, the profile
/// starts at PID ON. With CHARGE but no recorded CHARGE event, `tx` is used
/// unchanged.
pub fn profile_time(
    tx: f64,
    flag_start: bool,
    rs_time_after_charge: bool,
    time_pid_on: f64,
    charge_time: Option<f64>,
) -> f64 {
    if !flag_start || !rs_time_after_charge {
        tx - time_pid_on
    } else if let Some(charge) = charge_time {
        tx - charge
    } else {
        tx
    }
}

/// Exponentially weighted moving average of the setpoint over the last `factor` values.
///
/// The weights rise linearly from 1 (oldest) to `factor` (newest). Until `factor`
/// values have been seen the input is returned unchanged. A factor of zero disables smoothing.
#[derive(Debug, Clone, PartialEq)]
pub struct SvSmoother {
    factor: usize,
    previous: Vec<f64>,
}

impl SvSmoother {
    /// Creates a smoother with the given window length (`0` disables smoothing).
    pub fn new(factor: usize) -> Self {
        Self {
            factor,
            previous: Vec::new(),
        }
    }

    /// Changes the window length. Stored values are kept, and trimmed on the next call.
    pub fn set_factor(&mut self, factor: usize) {
        self.factor = factor;
    }

    /// Adds `sv` to the window and returns the smoothed setpoint.
    pub fn smooth(&mut self, sv: f64) -> f64 {
        if self.factor == 0 {
            return sv;
        }
        self.previous.push(sv);
        let excess = self.previous.len().saturating_sub(self.factor);
        self.previous.drain(..excess);
        if self.previous.len() >= self.factor {
            let mut weighted = 0.0;
            let mut total_weight = 0.0;
            for (k, value) in self.previous.iter().enumerate() {
                let weight = (k + 1) as f64;
                weighted += value * weight;
                total_weight += weight;
            }
            return weighted / total_weight;
        }
        sv
    }
}

#[cfg(test)]
#[path = "ramp_soak/golden.rs"]
mod golden;

#[cfg(test)]
mod tests;

//! Rust port of the software PID controller and the ramp/soak logic from Artisan.
//!
//! The crate contains three parts:
//!
//! * [`pid`]: the PID controller itself (`artisanlib/pid.py`), including gain
//!   scheduling, setpoint weighting, derivative filtering, output smoothing,
//!   output limits with duty clamping and integral anti-windup.
//! * [`filter`]: the first-order Butterworth low-pass filters used for smoothing,
//!   matching `scipy.signal.iirfilter` followed by `LiveSosFilter`.
//! * [`ramp_soak`]: the pure segment evaluation of ramp/soak profiles and the SV
//!   smoothing from `artisanlib/pid_control.py`.
//!
//! Nothing here depends on a GUI toolkit. Time is passed explicitly as a number of
//! seconds, so every computation is deterministic and testable.

pub mod filter;
pub mod pid;
pub mod ramp_soak;

mod num;
mod polyfit;

pub use pid::{GainSchedule, Gains, PID};
pub use ramp_soak::{
    profile_time, Evaluation, RampSoakEvent, RampSoakProfile, RampSoakRunner, Segment, SvSmoother,
};

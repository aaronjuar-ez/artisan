//! Artisan's software PID dialog as a widget plus a pure controller.
//!
//! * [`PidController`] owns an [`artisan_pid::PID`], the ramp/soak runner and the SV
//!   smoother. It picks the setpoint from manual SV, the ramp/soak table or a
//!   background profile (the caller supplies the background value, already looked
//!   ahead by [`PidSettings::lookahead`]). It has no egui dependency.
//! * [`PidPanel`] is the egui widget for it, following `rust/DESIGN.md`.
//! * Profile keys are read and written by [`PidController::load_profile`] and
//!   [`PidController::save_profile`], using the names from `artisanlib/atypes.py`.

mod controller;
mod panel;
mod profile;
mod rs_sets;

pub use controller::{
    PidController, PidEvent, PidOutput, PidSettings, RampSoakRow, SvMode, MAX_SEGMENTS,
};
pub use panel::PidPanel;
pub use rs_sets::{apply_rs_sets_json, rs_sets_to_json, PidRsOutcome, RsSet, RS_SETS};

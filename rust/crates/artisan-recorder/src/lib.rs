//! Live recording engine for Artisan, ported from `artisanlib/canvas.py`.
//!
//! The crate has no Qt and no plotting. A [`Recorder`] takes readings in one of two ways:
//!
//! * [`Recorder::tick`] reads an injected [`artisan_devices::Device`] once, using an
//!   injected [`artisan_devices::Clock`] for timestamps when the device has none.
//! * [`Recorder::push_sample`] takes readings supplied by the caller, for example BLE data
//!   received outside Rust. It runs the same pipeline and never spawns threads.
//!
//! Each sample goes through the input filters (dropouts, duplicates, min/max, spikes), the
//! curve smoothing, the live ΔET and ΔBT, and the automatic CHARGE, TP, DROP, DRY END and
//! FC START detection, which is ported from `sample_processing`. Manual marks follow the
//! `markX` functions. Symbolic formulas (ET/BT adjustments, ΔET/ΔBT functions and the extra
//! device formulas) are evaluated with `artisan-mathexpr`. [`Recorder::to_profile`] builds a
//! [`artisan_profile::Profile`].

mod breaks;
mod filters;
mod phases;
mod recorder;
mod settings;

pub use phases::{PhaseLcd, PhasesLcd};
pub use recorder::{Phase, Readout, Recorder, RecorderEvent, TickOutput};
pub use settings::{ExtraDeviceMath, MathFormula, PhasesLcdMode, RecorderSettings, Sensitivity, TempMode};

pub use artisan_mathexpr::ParseError;

pub use artisan_profile::RoastEvent;

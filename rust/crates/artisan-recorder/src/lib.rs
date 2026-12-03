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
//! [`artisan_profile::Profile`]. [`recompute_virtual_devices`] re-evaluates the virtual-device
//! formulas over a loaded profile, as `calcVirtualdevices` does.

mod breaks;
mod filters;
mod phases;
mod profile_math;
mod recorder;
mod settings;
mod virtual_devices;

pub use phases::{PhaseLcd, PhasesLcd};
pub use profile_math::ProfileMath;
pub use recorder::{Phase, Readout, Recorder, RecorderEvent, TickOutput, TARE_CHANNELS};
pub use settings::{ExtraDeviceMath, MathFormula, PhasesLcdMode, RecorderSettings, Sensitivity, TempMode};
pub use virtual_devices::{
    recompute_virtual_devices, VirtualDeviceCurves, VirtualDeviceRecompute, VirtualDeviceSettings,
};

pub use artisan_mathexpr::ParseError;

pub use artisan_profile::RoastEvent;

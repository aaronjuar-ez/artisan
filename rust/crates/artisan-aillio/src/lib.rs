//! Aillio Bullet R1 and R2 roaster drivers, ported from `artisanlib/aillio_r1.py` and
//! `artisanlib/aillio_r2.py`.
//!
//! Each driver is split in two:
//!
//! * `r1::protocol` / `r2::protocol` (pure): USB identifiers, command bytes, status and frame decoding,
//!   state labels, and the R2 CRC-32 and JSON command parsing. No I/O.
//! * `r1::device` / `r2::device` (I/O): the driver struct, generic over a [`UsbLink`]. It implements
//!   [`artisan_devices::Device`] and exposes the control commands as methods.
//!
//! # Differences from the Python drivers
//!
//! * Python runs a worker thread that polls the roaster and passes frames over a pipe.
//!   Here the caller drives the same loop by calling `poll()` (or `read()`, which polls
//!   once). Each poll does one status exchange (R1) or reads one frame (R2), then sends
//!   at most one queued command, which is the same rate the Python worker used.
//! * Control methods only queue packets. They are sent on the next poll, as the Python
//!   worker did. Queuing happens only while connected, as with the Python pipe.
//! * The Python `time.sleep` pacing (between R2 PRS presses and around commands) is
//!   not reproduced. The caller's polling cadence provides that pacing.
//! * `Device::read` reports `None` for bean and drum temperature until the first valid
//!   frame arrives. Python reported `0` there.
//! * `Device::send_command` keeps the default `Unsupported`, because the shared
//!   [`artisan_devices::Command`] enum has no Aillio variant. The text interface
//!   (`send_text` on R1, `send_json` on R2) takes its place.
//! * The `simulated` mode of the Python R1 driver is not ported.

pub mod link;
pub mod r1;
pub mod r2;
mod wire;
#[cfg(feature = "usb")]
pub mod usb;

pub use link::{UsbError, UsbLink};

/// Errors from the text (JSON) command interface.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    /// The text was not the expected JSON object, or a field had the wrong type.
    #[error("malformed command: {0}")]
    Malformed(String),
    /// The command name is not one this driver knows.
    #[error("unknown command: {0}")]
    Unknown(String),
    /// A numeric argument is outside the range the device accepts.
    #[error("{command} value {value} is out of range {min}..={max}")]
    OutOfRange {
        command: &'static str,
        value: i64,
        min: i64,
        max: i64,
    },
    /// The command is valid but the roaster is not in a state that allows it.
    #[error("{0}")]
    WrongState(&'static str),
    /// The command could not be queued or the link failed.
    #[error(transparent)]
    Device(#[from] artisan_devices::DeviceError),
}

/// Rounds to one decimal place exactly as Python's `round(x, 1)` does: the decimal
/// conversion is exact, ties go to even, and non-finite values pass through.
pub fn round1(x: f64) -> f64 {
    if x.is_finite() {
        format!("{x:.1}").parse().unwrap_or(x)
    } else {
        x
    }
}

/// Clamps a Python-style `int(value)` (truncation toward zero) into `min..=max`.
pub(crate) fn clamp_truncated(value: f64, min: i64, max: i64) -> i64 {
    (value as i64).clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round1_matches_python() {
        // Expected values were produced by Python's round(x, 1).
        assert_eq!(round1(0.25), 0.2);
        assert_eq!(round1(0.35), 0.3);
        assert_eq!(round1(1.45), 1.4);
        assert_eq!(round1(200.46), 200.5);
        assert_eq!(round1(-0.04), 0.0);
        assert!(round1(f64::NAN).is_nan());
        assert_eq!(round1(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn clamp_truncates_toward_zero_then_clamps() {
        assert_eq!(clamp_truncated(7.9, 0, 9), 7);
        assert_eq!(clamp_truncated(-0.5, 0, 9), 0);
        assert_eq!(clamp_truncated(20.0, 0, 9), 9);
        assert_eq!(clamp_truncated(f64::NAN, 1, 12), 1);
    }
}

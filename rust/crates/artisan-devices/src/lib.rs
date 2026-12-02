//! Device layer for Artisan's hardware inputs, ported from `artisanlib/comm.py`,
//! `devices.py`, `device_registry.py`, `simulator.py`, `hottop.py` and `santoker.py`.
//!
//! # Model
//!
//! Python devices return a `(time, ET, BT)` triple per read, with `-1` meaning "no
//! valid value". The Rust model keeps the same information without the sentinel:
//!
//! * [`Sample`] carries `et` and `bt` as `Option<f64>` (`None` is the Python `-1`),
//!   an optional `time` in seconds, and any extra channels as [`ChannelPair`]s
//!   (the Python "extra devices" that return two channels).
//! * [`Device`] is the object-safe trait the logger talks to: `connect`, `read`,
//!   `disconnect`, and an optional `send_command` for control devices.
//! * [`Transport`] abstracts the byte stream underneath a device. Real hardware uses
//!   the `serial` feature; tests use [`mock::MockTransport`].
//! * [`Clock`] is injected wherever Python read `time.time()`, so timing behaviour
//!   (send intervals, simulator replay) is testable without sleeping.
//!
//! Module map:
//!
//! | module       | contents                                                         |
//! |--------------|------------------------------------------------------------------|
//! | `transport`  | `Transport` trait and `TransportError`                           |
//! | `serial_config` | `SerialSettings` and the line types (no feature needed)        |
//! | `serial`     | `SerialTransport` and `available_ports` over `serialport` (feature `serial`) |
//! | `mock`       | in-memory `MockTransport` for tests                              |
//! | `clock`      | `Clock` trait, `SystemClock`, `ManualClock`                      |
//! | `framing`    | stream framing helpers (`Parse`, `FrameReader`), Modbus CRC-16    |
//! | `registry`   | device id/name table and metadata; id to `DeviceKind` mapping    |
//! | `simulator`  | profile replay (`Simulator`, `SimulatorDevice`)                  |
//! | `hottop`     | Hottop 2k+ codec (`decode_message`, `encode_control`) and device |
//! | `santoker`   | Santoker codec (`parse_stream`, `encode`) and device             |

pub mod clock;
pub mod framing;
pub mod hottop;
pub mod mock;
pub mod registry;
pub mod santoker;
pub mod serial_config;
#[cfg(feature = "serial")]
pub mod serial;
pub mod simulator;
pub mod transport;

pub use clock::{Clock, ManualClock, SystemClock};
pub use transport::{Transport, TransportError};

/// The sentinel Python devices use for "no valid reading".
pub const PY_ERROR_VALUE: f64 = -1.0;

/// Maps the Python `-1` error sentinel to `None`.
pub fn from_error_value(value: f64) -> Option<f64> {
    if value == PY_ERROR_VALUE {
        None
    } else {
        Some(value)
    }
}

/// Two channels returned together by an extra device (Python: a `(x, y)` tuple from
/// `readextra`-style methods). The order is the order the Python device returns them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChannelPair {
    pub first: Option<f64>,
    pub second: Option<f64>,
}

/// One reading from a device.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sample {
    /// Seconds on the device's own timeline, if the device stamps its readings.
    /// `None` means the caller should stamp the sample.
    pub time: Option<f64>,
    /// Environmental temperature (Python `ET`), in the device's unit.
    pub et: Option<f64>,
    /// Bean temperature (Python `BT`), in the device's unit.
    pub bt: Option<f64>,
    /// Extra channel pairs, in device order.
    pub extra: Vec<ChannelPair>,
}

/// Commands a control device accepts. Variants are grouped by device family so a
/// device can reject commands that belong to another family with
/// [`DeviceError::Unsupported`].
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Hottop heater, fan, drum and solenoid settings. Applied only while the device
    /// holds control; see [`hottop::HottopDevice::take_control`].
    Hottop(hottop::HottopSettings),
    /// Santoker write of a 24-bit value to a target register (e.g. `santoker::target::POWER`).
    SantokerSet { target: u8, value: u32 },
}

/// Errors from device operations.
#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("device is not connected")]
    NotConnected,
    #[error("command not supported by this device")]
    Unsupported,
    #[error("invalid configuration: {0}")]
    Config(&'static str),
}

/// A measuring or control device.
///
/// Implementations are used from one thread at a time. `read` blocks until a
/// reading is available or the transport times out.
pub trait Device: Send {
    /// Opens the underlying transport.
    fn connect(&mut self) -> Result<(), DeviceError>;
    /// Returns the next reading, pumping the transport as needed.
    fn read(&mut self) -> Result<Sample, DeviceError>;
    /// Closes the underlying transport.
    fn disconnect(&mut self) -> Result<(), DeviceError>;
    /// Sends a control command. Read-only devices keep the default, which rejects every command.
    fn send_command(&mut self, _command: Command) -> Result<(), DeviceError> {
        Err(DeviceError::Unsupported)
    }
}

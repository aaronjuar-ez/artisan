//! Error type of the MODBUS port.

use std::fmt;
use std::io;

use tokio_modbus::{ExceptionCode, ProtocolError};

/// Errors returned by [`crate::ModbusPort`] and the value conversions.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The communication type or its cargo feature is not available in this build
    /// (ASCII, binary and UDP are not implemented, RTU needs the `rtu` feature).
    Unsupported(&'static str),
    /// A setting has a value the link cannot use (for example 9 data bits).
    InvalidSettings(&'static str),
    /// Opening or connecting the link failed. This is not counted as a communication error.
    Connect(io::Error),
    /// The link is not connected.
    NotConnected,
    /// Transport failure (timeout, reset, I/O). Counted as a communication error.
    Transport(io::Error),
    /// The response could not be matched to the request. Counted as a communication error.
    Protocol(ProtocolError),
    /// The device answered with a MODBUS exception. Not a communication error.
    Exception(ExceptionCode),
    /// The device returned a different number of registers than requested.
    ShortResponse { expected: usize, actual: usize },
    /// A value does not fit the register it is written to.
    OutOfRange { value: f64 },
    /// NaN or infinity cannot be written to a register.
    NonFiniteValue,
}

impl Error {
    /// True for failures of the link itself, the kind Artisan counts towards a disconnect.
    #[must_use]
    pub fn is_link_error(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::Protocol(_))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(what) => write!(f, "MODBUS: unsupported: {what}"),
            Self::InvalidSettings(what) => write!(f, "MODBUS: invalid setting: {what}"),
            Self::Connect(e) => write!(f, "MODBUS: connect failed: {e}"),
            Self::NotConnected => write!(f, "MODBUS: not connected"),
            Self::Transport(e) => write!(f, "MODBUS: transport error: {e}"),
            Self::Protocol(e) => write!(f, "MODBUS: protocol error: {e}"),
            Self::Exception(code) => write!(f, "MODBUS: device exception: {code:?}"),
            Self::ShortResponse { expected, actual } => {
                write!(f, "MODBUS: expected {expected} registers, got {actual}")
            }
            Self::OutOfRange { value } => write!(f, "MODBUS: value {value} out of register range"),
            Self::NonFiniteValue => write!(f, "MODBUS: value is not finite"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connect(e) | Self::Transport(e) => Some(e),
            Self::Protocol(e) => Some(e),
            _ => None,
        }
    }
}

impl From<tokio_modbus::Error> for Error {
    fn from(e: tokio_modbus::Error) -> Self {
        match e {
            tokio_modbus::Error::Transport(io) => Self::Transport(io),
            tokio_modbus::Error::Protocol(p) => Self::Protocol(p),
        }
    }
}

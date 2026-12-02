//! Error type for the S7 port and client.

use std::fmt;
use std::io;

/// Errors produced by the S7 client and the synchronous port facade.
#[derive(Debug)]
pub enum S7Error {
    /// Underlying socket I/O failed.
    Io(io::Error),
    /// The peer sent something that does not follow ISO-on-TCP / COTP / S7comm.
    Protocol(String),
    /// The PLC answered with a non-success return or error code.
    Plc { context: &'static str, code: u8 },
    /// A read returned fewer bytes than requested.
    ShortRead { expected: usize, got: usize },
    /// No connection is established (and connecting failed or was not attempted).
    NotConnected,
    /// A caller supplied a value outside what the protocol or codec can express.
    InvalidArgument(String),
}

impl fmt::Display for S7Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            S7Error::Io(e) => write!(f, "I/O error: {e}"),
            S7Error::Protocol(m) => write!(f, "protocol error: {m}"),
            S7Error::Plc { context, code } => write!(f, "PLC returned error 0x{code:02X} ({context})"),
            S7Error::ShortRead { expected, got } => {
                write!(f, "read returned {got} bytes, expected {expected}")
            }
            S7Error::NotConnected => write!(f, "not connected to PLC"),
            S7Error::InvalidArgument(m) => write!(f, "invalid argument: {m}"),
        }
    }
}

impl std::error::Error for S7Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            S7Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for S7Error {
    fn from(e: io::Error) -> Self {
        S7Error::Io(e)
    }
}

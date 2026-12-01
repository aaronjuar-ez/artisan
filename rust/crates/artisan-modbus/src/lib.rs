//! MODBUS client port ported from Artisan's `modbusport.py`.
//!
//! The crate has three layers:
//! - [`config`]: the settings (comm type, serial/TCP parameters, per-channel
//!   slave/register/function/format/divider/mode, word and byte order, PID).
//! - [`decode`]: pure conversions between register words and values, BCD, divider
//!   and temperature scale. These are unit tested against Artisan's Python tests.
//! - [`ModbusPort`]: a blocking client built on `tokio-modbus`. It reads the input
//!   channels, combining nearby registers into block requests, and sends the write
//!   commands.
//!
//! Serial RTU needs the `rtu` cargo feature. ASCII, binary serial and UDP are not
//! implemented and return [`Error::Unsupported`].

pub mod config;
pub mod decode;
pub mod error;

mod blocks;
mod client;

pub use client::ModbusPort;
pub use config::{
    effective_timeout, ByteOrder, Channel, ChannelMode, CommType, DataFormat, DisplayScale,
    Divider, Multiplier, Order, Parity, PidSettings, ReadFunction, SerialSettings, Settings,
    SvWrite, TcpSettings, WordOrder, CHANNELS, MAX_REGISTERS_PER_REQUEST, MAX_REGISTER_SEGMENT,
};
pub use error::Error;
pub use tokio_modbus::ExceptionCode;

/// Result type of this crate.
pub type Result<T> = std::result::Result<T, Error>;

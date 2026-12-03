//! Siemens S7 support for artisan: S7comm client over ISO-on-TCP, the read optimizer, and the
//! synchronous port facade ported from `artisanlib/s7port.py`.

pub mod blocks;
pub mod client;
pub mod codec;
pub mod error;
pub mod port;
pub mod settings;

pub use client::S7Client;
pub use codec::{Divider, TempUnit};
pub use error::S7Error;
pub use port::{S7Port, MAX_REGISTER_SEGMENT};
pub use settings::{ChannelSettings, PidSettings, S7Area, S7Settings, ValueType, CHANNELS, DEFAULT_HOST};

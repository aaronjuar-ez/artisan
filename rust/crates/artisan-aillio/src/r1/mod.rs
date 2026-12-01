//! Aillio Bullet R1. [`protocol`] is pure; [`device`] is the driver over a [`crate::UsbLink`].

pub mod device;
pub mod protocol;

pub use device::{Snapshot, R1};
pub use protocol::DeviceInfo;

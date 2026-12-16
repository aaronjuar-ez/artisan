//! Aillio Bullet R2. [`protocol`] is pure; [`device`] is the driver over a [`crate::UsbLink`].

pub mod device;
pub mod protocol;

pub use device::{Snapshot, R2};

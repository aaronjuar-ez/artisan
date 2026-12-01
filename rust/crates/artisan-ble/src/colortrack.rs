//! ColorTrack RT BLE bean colour sensor. Port of the BLE part of `artisanlib/colortrack.py`.
//!
//! Each laser notification is a sequence of big-endian u16 values, each mapped to a colour
//! value in 0-100. The mean and median smoothing of the Python source (`artisanlib.filters`)
//! is not part of this codec: the caller receives the raw samples and applies its filters.

use uuid::{uuid, Uuid};

use crate::{BleDevice, NameSpec, Reading, ServiceSpec, Write};

pub const NAME: &str = "ColorTrack";
pub const SERVICE: Uuid = uuid!("713D0000-503E-4C75-BA94-3148F18D941E");
pub const LASER_NOTIFY: Uuid = uuid!("713D0002-503E-4C75-BA94-3148F18D9410");
/// Temperature/humidity characteristic. Not subscribed (no callbacks observed in Artisan).
pub const TEMP_HUM_NOTIFY: Uuid = uuid!("713D0004-503E-4C75-BA94-3148F18D9410");

pub static SERVICES: &[ServiceSpec] = &[ServiceSpec {
    service: Some(SERVICE),
    names: &[NameSpec {
        prefix: NAME,
        manufacturer_key: None,
    }],
    notify: &[LASER_NOTIFY],
    write: &[],
}];

/// Maps a raw u16 laser value to a colour reading in the range 0-100.
pub fn map_reading(x: u16) -> f64 {
    let x = x as f64;
    let v = 3.402e-8 * x * x + 1.028e-6 * x - 0.0069;
    v.clamp(0.0, 100.0)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ColorTrack;

impl ColorTrack {
    pub fn new() -> Self {
        Self
    }
}

impl BleDevice for ColorTrack {
    fn services(&self) -> &[ServiceSpec] {
        SERVICES
    }

    fn on_connected(&mut self) -> Vec<Write> {
        Vec::new()
    }

    fn feed(&mut self, _characteristic: Uuid, data: &[u8]) -> Vec<Reading> {
        // pairs of bytes; a trailing odd byte is ignored
        data.chunks_exact(2)
            .map(|p| Reading::ColorSample(map_reading(u16::from_be_bytes([p[0], p[1]]))))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_reading_is_clamped() {
        assert_eq!(map_reading(0), 0.0);
        assert!(map_reading(1000) >= 0.0);
        assert_eq!(map_reading(u16::MAX), 100.0);
        assert!(map_reading(10000) > 0.0 && map_reading(10000) < 100.0);
    }

    #[test]
    fn pairs_are_big_endian_and_odd_byte_ignored() {
        let mut c = ColorTrack::new();
        let out = c.feed(LASER_NOTIFY, &[0x27, 0x10, 0xFF]);
        assert_eq!(out, vec![Reading::ColorSample(map_reading(10000))]);
        assert!(c.feed(LASER_NOTIFY, &[0x01]).is_empty());
    }
}

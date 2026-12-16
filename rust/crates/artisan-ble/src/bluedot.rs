//! ThermoWorks BlueDOT thermometer. Port of `artisanlib/bluedot.py`.
//!
//! Notifications carry a little-endian u32 at bytes 1..5 (tenths of a degree). Readings
//! arrive about every 0.5 s and are smoothed with `(2*new + old) / 3`.
//! The source only ever reports bean temperature (ET is never set), so only BT is emitted.

use uuid::{uuid, Uuid};

use crate::{BleDevice, NameSpec, Reading, ServiceSpec, Write};

pub const NAME: &str = "BlueDOT";
pub const NOTIFY: Uuid = uuid!("783f2991-23e0-4bdc-ac16-78601bd84b39");

/// The service UUID is not known, so the device is matched by name only.
pub static SERVICES: &[ServiceSpec] = &[ServiceSpec {
    service: None,
    names: &[NameSpec {
        prefix: NAME,
        manufacturer_key: None,
    }],
    notify: &[NOTIFY],
    write: &[],
}];

#[derive(Debug, Clone, Default)]
pub struct BlueDot {
    bt: Option<f64>,
}

impl BlueDot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Smoothed bean temperature, or `None` before the first reading (Python returns -1).
    pub fn bean_temperature(&self) -> Option<f64> {
        self.bt
    }
}

impl BleDevice for BlueDot {
    fn services(&self) -> &[ServiceSpec] {
        SERVICES
    }

    fn on_connected(&mut self) -> Vec<Write> {
        Vec::new()
    }

    fn on_disconnected(&mut self) {
        self.bt = None;
    }

    fn feed(&mut self, _characteristic: Uuid, data: &[u8]) -> Vec<Reading> {
        if data.len() <= 4 {
            return Vec::new();
        }
        let raw = (data[1] as u32)
            | ((data[2] as u32) << 8)
            | ((data[3] as u32) << 16)
            | ((data[4] as u32) << 24);
        let raw = raw as f64;
        let smoothed = match self.bt {
            None => raw,
            Some(prev) => (2.0 * raw + prev) / 3.0,
        };
        self.bt = Some(smoothed);
        vec![Reading::BeanTemperature(smoothed)]
    }
}

#[cfg(test)]
mod tests {
    //! Behavioural port of the source expectations in `test/unitary/artisanlib/test_bluedot.py`.
    use super::*;

    fn notify(raw: u32) -> Vec<u8> {
        let b = raw.to_le_bytes();
        vec![0x00, b[0], b[1], b[2], b[3]]
    }

    #[test]
    fn little_endian_parsing() {
        let mut d = BlueDot::new();
        assert_eq!(
            d.feed(NOTIFY, &[0x00, 0xD5, 0x07, 0x00, 0x00, 0x00]),
            vec![Reading::BeanTemperature(2005.0)]
        );
        let mut d = BlueDot::new();
        assert_eq!(
            d.feed(NOTIFY, &[0x00, 0x0B, 0x07, 0x00, 0x00, 0x00]),
            vec![Reading::BeanTemperature(1803.0)]
        );
    }

    #[test]
    fn short_payload_is_ignored() {
        let mut d = BlueDot::new();
        assert!(d.feed(NOTIFY, &[0x00, 0xD5, 0x07]).is_empty());
        assert!(d.feed(NOTIFY, &[0x00, 0xD5, 0x07, 0x00]).is_empty());
        assert!(d.feed(NOTIFY, &[0x00, 0xD5, 0x07, 0x00, 0x00]).len() == 1);
        assert_eq!(d.bean_temperature(), Some(2005.0));
    }

    #[test]
    fn averaging_formula() {
        let mut d = BlueDot::new();
        assert_eq!(
            d.feed(NOTIFY, &notify(2005))[0],
            Reading::BeanTemperature(2005.0)
        );
        // (2*2100 + 2005) / 3
        let v = match d.feed(NOTIFY, &notify(2100))[0] {
            Reading::BeanTemperature(v) => v,
            _ => panic!(),
        };
        assert!((v - (2.0 * 2100.0 + 2005.0) / 3.0).abs() < 1e-9);
        assert_eq!(d.bean_temperature(), Some(v));
    }

    #[test]
    fn disconnect_resets_smoothing() {
        let mut d = BlueDot::new();
        d.feed(NOTIFY, &notify(2000));
        d.on_disconnected();
        assert_eq!(d.bean_temperature(), None);
        assert_eq!(
            d.feed(NOTIFY, &notify(1500))[0],
            Reading::BeanTemperature(1500.0)
        );
    }

    #[test]
    fn matches_by_name_only() {
        let d = BlueDot::new();
        assert_eq!(d.services()[0].service, None);
        assert_eq!(d.services()[0].notify, &[NOTIFY]);
        assert_eq!(
            NOTIFY,
            Uuid::parse_str("783f2991-23e0-4bdc-ac16-78601bd84b39").unwrap()
        );
    }
}

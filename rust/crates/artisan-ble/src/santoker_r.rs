//! Santoker R (manual version) BLE thermometer. Port of `artisanlib/santoker_r.py`.
//!
//! Notifications carry BT and ET as big-endian u16 values in tenths of a degree, each
//! smoothed with `(2*new + old) / 3`.

use uuid::{uuid, Uuid};

use crate::{BleDevice, NameSpec, Reading, ServiceSpec, Write};

pub const NAME: &str = "Santoker";
pub const SERVICE: Uuid = uuid!("0000fff0-0000-1000-8000-00805f9b34fb");
pub const NOTIFY: Uuid = uuid!("0000fff5-0000-1000-8000-00805f9b34fb");

pub static SERVICES: &[ServiceSpec] = &[ServiceSpec {
    service: Some(SERVICE),
    names: &[NameSpec {
        prefix: NAME,
        manufacturer_key: None,
    }],
    notify: &[NOTIFY],
    write: &[],
}];

#[derive(Debug, Clone, Default)]
pub struct SantokerR {
    bt: Option<f64>,
    et: Option<f64>,
}

impl SantokerR {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bean_temperature(&self) -> Option<f64> {
        self.bt
    }

    pub fn environment_temperature(&self) -> Option<f64> {
        self.et
    }
}

fn smooth(prev: Option<f64>, new: f64) -> f64 {
    match prev {
        None => new,
        Some(p) => (2.0 * new + p) / 3.0,
    }
}

impl BleDevice for SantokerR {
    fn services(&self) -> &[ServiceSpec] {
        SERVICES
    }

    fn on_connected(&mut self) -> Vec<Write> {
        Vec::new()
    }

    fn on_disconnected(&mut self) {
        self.bt = None;
        self.et = None;
    }

    fn feed(&mut self, _characteristic: Uuid, data: &[u8]) -> Vec<Reading> {
        if data.len() <= 3 {
            return Vec::new();
        }
        let bt = u16::from_be_bytes([data[0], data[1]]) as f64 / 10.0;
        let et = u16::from_be_bytes([data[2], data[3]]) as f64 / 10.0;
        let bt = smooth(self.bt, bt);
        let et = smooth(self.et, et);
        self.bt = Some(bt);
        self.et = Some(et);
        vec![
            Reading::BeanTemperature(bt),
            Reading::EnvironmentTemperature(et),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_smooths_bt_and_et() {
        let mut s = SantokerR::new();
        // BT 200.5, ET 180.0 (tenths, big endian)
        let out = s.feed(NOTIFY, &[0x07, 0xD5, 0x07, 0x08]);
        assert_eq!(
            out,
            vec![
                Reading::BeanTemperature(200.5),
                Reading::EnvironmentTemperature(180.0)
            ]
        );
        let out = s.feed(NOTIFY, &[0x07, 0xD5, 0x07, 0x08]);
        assert_eq!(
            out[0],
            Reading::BeanTemperature((2.0 * 200.5 + 200.5) / 3.0)
        );
    }

    #[test]
    fn short_frame_ignored() {
        let mut s = SantokerR::new();
        assert!(s.feed(NOTIFY, &[0x07, 0xD5, 0x07]).is_empty());
        assert_eq!(s.bean_temperature(), None);
    }
}

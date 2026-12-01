//! Serial line settings per device id. Values are the ones `devices.py` applies when a device is
//! selected (`self.aw.ser.baudrate = ...`, `bytesize`, `parity`, `stopbits`, `timeout`).
//!
//! `artisan_devices::serial::SerialSettings` has no parity, data bits or stop bits, so callers
//! that open a real port need to apply these fields themselves.

use std::time::Duration;

/// Parity as Python's single-letter codes: `'N'`, `'E'`, `'O'`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parity {
    None,
    Even,
    Odd,
}

/// Line settings for one device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineSettings {
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: Parity,
    pub stop_bits: u8,
    /// Read timeout. Python stores it in seconds, and every value here is a whole number of milliseconds.
    pub timeout: Duration,
}

const fn line(baud_rate: u32, data_bits: u8, parity: Parity, timeout_ms: u64) -> LineSettings {
    LineSettings {
        baud_rate,
        data_bits,
        parity,
        stop_bits: 1,
        timeout: Duration::from_millis(timeout_ms),
    }
}

/// The defaults of Python's `serialport.__init__` before any device is selected:
/// 9600 baud, 8 data bits, odd parity, one stop bit and a 0.4 s timeout.
pub const SERIALPORT_DEFAULT: LineSettings = line(9600, 8, Parity::Odd, 400);

/// Settings for a device id from the registry, or `None` if this crate has no driver for the id
/// or Python gives no fixed settings for it.
pub fn line_settings(id: u16) -> Option<LineSettings> {
    use Parity::{Even, None as NoParity, Odd};
    Some(match id {
        // Fuji PID (device 0): the 9600 8O1 default that devices.py applies when the device is selected.
        0 => line(9600, 8, Odd, 1000),
        // Omega HH806AU, HH802U.
        1 | 16 => line(19200, 8, Even, 700),
        // Omega HH506RA, EXTECH 421509.
        2 | 15 => line(2400, 7, Even, 700),
        // CENTER 300-309, VOLTCRAFT K201/K202/K204/302KJ, Omega HH309, Mastech and the CENTER 304 family.
        3..=12 | 14 | 17 | 30 | 39 | 56 | 162 | 163 => line(9600, 8, NoParity, 700),
        // VOLTCRAFT 300K.
        13 => line(9600, 8, NoParity, 500),
        // Delta DTA PID.
        26 => line(2400, 8, NoParity, 1000),
        // Amprobe TMD-56.
        31 => line(19200, 8, Even, 700),
        // Arduino TC4.
        19 => line(115200, 8, NoParity, 800),
        // EXTECH 755.
        57 => line(9600, 8, NoParity, 700),
        // VOLTCRAFT PL-125-T2 and PL-125-T4.
        67 | 77 => line(9600, 8, NoParity, 700),
        // Behmor BT/CT and its extra channel devices.
        101 | 102 | 104 | 105 => line(57600, 8, NoParity, 700),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tc4_and_dta_settings() {
        let tc4 = line_settings(19).unwrap();
        assert_eq!(tc4.baud_rate, 115_200);
        assert_eq!(tc4.parity, Parity::None);
        assert_eq!(tc4.timeout, Duration::from_millis(800));
        let dta = line_settings(26).unwrap();
        assert_eq!(dta.baud_rate, 2400);
        assert_eq!(dta.timeout, Duration::from_secs(1));
    }

    #[test]
    fn seven_bit_meters_use_even_parity() {
        for id in [2, 15] {
            let s = line_settings(id).unwrap();
            assert_eq!((s.data_bits, s.parity), (7, Parity::Even), "id {id}");
        }
        assert_eq!(line_settings(1).unwrap().parity, Parity::Even);
        assert_eq!(line_settings(0).unwrap().parity, Parity::Odd);
    }

    #[test]
    fn serialport_defaults_match_python_init() {
        // test_comm.py::test_serialport_initialization
        assert_eq!(SERIALPORT_DEFAULT.baud_rate, 9600);
        assert_eq!(SERIALPORT_DEFAULT.data_bits, 8);
        assert_eq!(SERIALPORT_DEFAULT.parity, Parity::Odd);
        assert_eq!(SERIALPORT_DEFAULT.stop_bits, 1);
        assert_eq!(SERIALPORT_DEFAULT.timeout, Duration::from_millis(400));
    }

    #[test]
    fn unported_ids_have_no_settings() {
        assert_eq!(line_settings(53), None);
        assert_eq!(line_settings(18), None);
        assert_eq!(line_settings(58), None);
    }
}

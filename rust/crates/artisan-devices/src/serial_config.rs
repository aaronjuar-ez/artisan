//! Serial line configuration: plain data with no dependency on the `serialport` crate, so
//! device tables can build a [`SerialSettings`] without the `serial` feature. Opening the port
//! is in [`crate::serial`], which re-exports these types.
//!
//! Defaults follow Python's `serialport.__init__` in `artisanlib/comm.py`, and the per-device
//! values follow `devices.py`. Parity and flow control use the same letters and names as pyserial.

use std::time::Duration;

/// Data bits per character (pyserial `bytesize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataBits {
    Five,
    Six,
    Seven,
    Eight,
}

impl DataBits {
    /// The variant for a bit count of 5 to 8. `None` for any other count.
    pub fn from_count(bits: u8) -> Option<Self> {
        Some(match bits {
            5 => Self::Five,
            6 => Self::Six,
            7 => Self::Seven,
            8 => Self::Eight,
            _ => return None,
        })
    }

    /// The bit count, 5 to 8.
    pub fn count(self) -> u8 {
        match self {
            Self::Five => 5,
            Self::Six => 6,
            Self::Seven => 7,
            Self::Eight => 8,
        }
    }
}

/// Stop bits (pyserial `stopbits`, 1 or 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopBits {
    One,
    Two,
}

impl StopBits {
    /// The variant for 1 or 2 stop bits. `None` for any other count.
    pub fn from_count(bits: u8) -> Option<Self> {
        Some(match bits {
            1 => Self::One,
            2 => Self::Two,
            _ => return None,
        })
    }

    /// The stop bit count, 1 or 2.
    pub fn count(self) -> u8 {
        match self {
            Self::One => 1,
            Self::Two => 2,
        }
    }
}

/// Parity (pyserial `parity`: `N`, `O`, `E`, `M`, `S`).
///
/// `Mark` and `Space` are part of the config, but the `serialport` crate cannot set them, so
/// [`crate::serial::SerialTransport::open`] refuses them with `ErrorKind::Unsupported`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parity {
    None,
    Odd,
    Even,
    Mark,
    Space,
}

/// Flow control (pyserial `xonxoff` and `rtscts`). DSR/DTR is not offered: the `serialport` crate
/// has no equivalent. Python never sets flow control, so [`SerialSettings::new`] uses `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowControl {
    None,
    /// XON/XOFF (pyserial `xonxoff=True`).
    Software,
    /// RTS/CTS (pyserial `rtscts=True`).
    Hardware,
}

/// Everything needed to open one serial port.
#[derive(Debug, Clone, PartialEq)]
pub struct SerialSettings {
    pub port: String,
    pub baud_rate: u32,
    pub data_bits: DataBits,
    pub parity: Parity,
    pub stop_bits: StopBits,
    pub flow_control: FlowControl,
    /// Read timeout.
    pub timeout: Duration,
}

impl SerialSettings {
    /// 8N1 with no flow control and a 0.3 s read timeout, as Artisan's Hottop and Santoker
    /// settings (Python `hottop.py`: 9600 8N1). Callers that need another line setting set the
    /// fields, or convert a per-meter `LineSettings` in `artisan-serial-devices`.
    pub fn new(port: impl Into<String>, baud_rate: u32) -> Self {
        Self {
            port: port.into(),
            baud_rate,
            data_bits: DataBits::Eight,
            parity: Parity::None,
            stop_bits: StopBits::One,
            flow_control: FlowControl::None,
            timeout: Duration::from_millis(300),
        }
    }

    /// Python's `serialport.__init__` defaults before any device is selected (`comm.py`):
    /// 9600 baud, 8 data bits, odd parity, one stop bit, no flow control and a 0.4 s timeout.
    pub fn python_default(port: impl Into<String>) -> Self {
        Self {
            port: port.into(),
            baud_rate: 9600,
            data_bits: DataBits::Eight,
            parity: Parity::Odd,
            stop_bits: StopBits::One,
            flow_control: FlowControl::None,
            timeout: Duration::from_millis(400),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_and_stop_bits_round_trip_and_reject_other_counts() {
        for bits in 5..=8 {
            assert_eq!(DataBits::from_count(bits).map(DataBits::count), Some(bits));
        }
        assert_eq!(DataBits::from_count(4), None);
        assert_eq!(DataBits::from_count(9), None);
        assert_eq!(StopBits::from_count(1).map(StopBits::count), Some(1));
        assert_eq!(StopBits::from_count(2).map(StopBits::count), Some(2));
        assert_eq!(StopBits::from_count(0), None);
        assert_eq!(StopBits::from_count(3), None);
    }

    #[test]
    fn python_default_matches_serialport_init() {
        // test_comm.py::test_serialport_initialization: baudrate 9600, bytesize 8,
        // parity 'O', stopbits 1, timeout 0.4.
        let s = SerialSettings::python_default("COM4");
        assert_eq!(s.port, "COM4");
        assert_eq!(s.baud_rate, 9600);
        assert_eq!(s.data_bits, DataBits::Eight);
        assert_eq!(s.parity, Parity::Odd);
        assert_eq!(s.stop_bits, StopBits::One);
        assert_eq!(s.flow_control, FlowControl::None);
        assert_eq!(s.timeout, Duration::from_millis(400));
    }

    #[test]
    fn new_keeps_hottop_8n1_defaults() {
        let s = SerialSettings::new("/dev/ttyUSB0", 9600);
        assert_eq!(s.data_bits, DataBits::Eight);
        assert_eq!(s.parity, Parity::None);
        assert_eq!(s.stop_bits, StopBits::One);
        assert_eq!(s.flow_control, FlowControl::None);
        assert_eq!(s.timeout, Duration::from_millis(300));
    }
}

//! EXTECH 755 meter. Port of `EXTECH755pressure` and `EXTECH755` in `comm.py`.
//!
//! The meter is polled with `56 AA 01`. The 10-byte reply carries an ASCII float in bytes 5 to 9, and
//! the wrapper reports that value as both ET and BT. A short reply or a non-numeric tail is retried.
//! After the retries, the last good value is returned once, then the sentinel.

use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{from_error_value, Device, DeviceError, Sample};

use crate::io::{ensure_open, py_float, read_up_to, reset_buffers};

/// Python device id `EXTECH 755`.
pub const DEVICE_ID: u16 = 57;
/// The request frame.
pub const REQUEST: [u8; 3] = [0x56, 0xAA, 0x01];
const REPLY_LEN: usize = 10;

/// Decodes the value from a complete 10-byte reply (bytes 5 onward). `None` where Python's `float()` raises.
pub fn decode(reply: &[u8]) -> Option<f64> {
    if reply.len() != REPLY_LEN {
        return None;
    }
    py_float(&String::from_utf8_lossy(&reply[5..]))
}

/// An EXTECH 755 meter through a [`Transport`].
pub struct Extech755Device {
    transport: Box<dyn Transport>,
    prev: Option<f64>,
    retry: u8,
}

impl Extech755Device {
    pub fn new(transport: Box<dyn Transport>) -> Self {
        Self {
            transport,
            prev: None,
            retry: 2,
        }
    }

    fn measure(&mut self) -> Result<Option<f64>, TransportError> {
        let mut retry = self.retry;
        loop {
            ensure_open(&mut *self.transport)?;
            reset_buffers(&mut *self.transport)?;
            self.transport.write_all(&REQUEST)?;
            let reply = read_up_to(&mut *self.transport, REPLY_LEN)?;
            if let Some(value) = decode(&reply) {
                self.prev = Some(value);
                return Ok(Some(value));
            }
            if retry == 0 {
                break;
            }
            retry -= 1;
        }
        Ok(self.prev.take())
    }
}

impl Device for Extech755Device {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    /// The meter reports one value, which is both ET and BT.
    fn read(&mut self) -> Result<Sample, DeviceError> {
        let value = self.measure()?.and_then(from_error_value);
        Ok(Sample {
            time: None,
            et: value,
            bt: value,
            extra: Vec::new(),
        })
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.transport.close()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::ScriptedPort;

    #[test]
    fn decode_reads_ascii_float_from_byte_5() {
        let mut reply = vec![0x56, 0xAA, 0x01, 0x00, 0x00];
        reply.extend_from_slice(b"12.50");
        assert_eq!(decode(&reply), Some(12.5));
        assert_eq!(decode(b"short"), None);
    }

    #[test]
    fn reading_reports_value_as_et_and_bt() {
        let mut reply = vec![0x56, 0xAA, 0x01, 0x00, 0x00];
        reply.extend_from_slice(b"12.50");
        let port = ScriptedPort::new().expect(&REQUEST, Some(&reply));
        let mut dev = Extech755Device::new(Box::new(port.clone()));
        let s = dev.read().unwrap();
        assert_eq!((s.et, s.bt), (Some(12.5), Some(12.5)));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn failure_falls_back_to_previous_once() {
        let mut reply = vec![0x56, 0xAA, 0x01, 0x00, 0x00];
        reply.extend_from_slice(b"7.000");
        let port = ScriptedPort::new()
            .expect(&REQUEST, Some(&reply))
            .expect(&REQUEST, None)
            .expect(&REQUEST, None)
            .expect(&REQUEST, None)
            .expect(&REQUEST, None)
            .expect(&REQUEST, None)
            .expect(&REQUEST, None);
        let mut dev = Extech755Device::new(Box::new(port.clone()));
        assert_eq!(dev.read().unwrap().et, Some(7.0));
        assert_eq!(dev.read().unwrap().et, Some(7.0));
        assert_eq!(dev.read().unwrap().et, None);
    }
}

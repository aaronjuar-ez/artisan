//! Omega HH806AU, HH802U and Amprobe TMD-56 (`HH806AUtemperature`), and Omega HH506RA and
//! EXTECH 421509 (`HH506RAtemperature`, with `HH506RAGetID`). Port of `comm.py`.
//!
//! * HH806AU family: send `#0A0000NA2\r\n`, reply with 16 bytes. The reply starts `0x3E 0x0F`.
//!   Channel 1 is at bytes 5-6 and channel 2 at bytes 10-11, both big-endian tenths. A reply
//!   shifted by up to four bytes is resynchronised on the header.
//! * HH506RA family: the meter needs an ID first. Send `\r\n` until it answers `Err\r\n`, then
//!   `%000R`, and keep the first three bytes of the reply. Each reading is `#<id>N`, answered by
//!   14 ASCII bytes with channel 1 at 1-4 and channel 2 at 7-10 in hex tenths. Spaces read as `0`.

use std::time::Duration;

use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{from_error_value, Device, DeviceError, Sample};

use crate::io::{be16, ensure_open, read_up_to};

/// `HH806AU` (device 1).
pub const HH806AU_ID: u16 = 1;
/// `Omega HH802U` (device 16).
pub const HH802U_ID: u16 = 16;
/// `Amprobe TMD-56` (device 31).
pub const TMD56_ID: u16 = 31;
/// `Omega HH506RA` (device 2).
pub const HH506RA_ID: u16 = 2;
/// `EXTECH 421509` (device 15).
pub const EXTECH421509_ID: u16 = 15;

/// Request for the HH806AU family.
pub const HH806AU_REQUEST: &[u8] = b"#0A0000NA2\r\n";
const HH806AU_REPLY_LEN: usize = 16;
const HH506RA_REPLY_LEN: usize = 14;
/// Attempts to sync with an HH506RA before giving up. Python loops until it syncs.
const HH506RA_SYNC_ATTEMPTS: usize = 10;

/// Decodes an HH806AU-family reply. Returns `(channel 1, channel 2)`.
pub fn decode_hh806au(r: &[u8]) -> Option<(f64, f64)> {
    if r.len() == HH806AU_REPLY_LEN && r[0] == 0x3E && r[1] == 0x0F {
        return Some((
            f64::from(be16(r[5], r[6])) / 10.0,
            f64::from(be16(r[10], r[11])) / 10.0,
        ));
    }
    // The reply may be shifted by up to four bytes. Find the header in that window.
    for i in 0..4 {
        if r.len() > 12 + i && r[1 + i] == 0x3E && r[2 + i] == 0x0F {
            return Some((
                f64::from(be16(r[6 + i], r[7 + i])) / 10.0,
                f64::from(be16(r[11 + i], r[12 + i])) / 10.0,
            ));
        }
    }
    None
}

/// An HH806AU-family meter through a [`Transport`].
pub struct Hh806auDevice {
    transport: Box<dyn Transport>,
    retry: u8,
}

impl Hh806auDevice {
    pub fn new(transport: Box<dyn Transport>) -> Self {
        Self {
            transport,
            retry: 2,
        }
    }

    /// Retries after a bad reply: the Python default is 2. The port is closed and reopened before the
    /// last retry, as Python does.
    pub fn with_retry(mut self, retry: u8) -> Self {
        self.retry = retry;
        self
    }

    fn measure(&mut self) -> Result<Option<(f64, f64)>, TransportError> {
        let mut retry = self.retry;
        loop {
            ensure_open(&mut *self.transport)?;
            self.transport.write_all(HH806AU_REQUEST)?;
            let reply = read_up_to(&mut *self.transport, HH806AU_REPLY_LEN)?;
            if let Some(values) = decode_hh806au(&reply) {
                return Ok(Some(values));
            }
            if retry == 0 {
                return Ok(None);
            }
            if retry == 1 {
                self.transport.close()?;
            }
            retry -= 1;
        }
    }
}

impl Device for Hh806auDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    /// Channel 1 is ET and channel 2 is BT, as the Python wrapper maps them.
    fn read(&mut self) -> Result<Sample, DeviceError> {
        let values = self.measure()?;
        Ok(Sample {
            time: None,
            et: values.and_then(|(et, _)| from_error_value(et)),
            bt: values.and_then(|(_, bt)| from_error_value(bt)),
            extra: Vec::new(),
        })
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.transport.close()?;
        Ok(())
    }
}

/// Decodes an HH506RA reply. Returns `(channel 1, channel 2)`, or `None` if the hex fields are bad.
pub fn decode_hh506ra(reply: &[u8]) -> Option<(f64, f64)> {
    if reply.len() != HH506RA_REPLY_LEN {
        return None;
    }
    let text: String = reply
        .iter()
        .map(|&b| if b == b' ' { '0' } else { b as char })
        .collect();
    let channel = |range: std::ops::Range<usize>| {
        i64::from_str_radix(text.get(range)?.trim(), 16)
            .ok()
            .map(|v| v as f64 / 10.0)
    };
    Some((channel(1..5)?, channel(7..11)?))
}

/// An HH506RA (or EXTECH 421509) meter through a [`Transport`].
pub struct Hh506raDevice {
    transport: Box<dyn Transport>,
    id: Option<String>,
    retry: u8,
}

impl Hh506raDevice {
    pub fn new(transport: Box<dyn Transport>) -> Self {
        Self {
            transport,
            id: None,
            retry: 2,
        }
    }

    /// The meter ID, once it has been read.
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// Syncs with the meter and reads its ID (Python `HH506RAGetID`). Gives up after
    /// [`HH506RA_SYNC_ATTEMPTS`] syncs, where Python would loop forever. The Python sleeps between
    /// attempts are left out.
    fn fetch_id(&mut self) -> Result<(), TransportError> {
        ensure_open(&mut *self.transport)?;
        for _ in 0..HH506RA_SYNC_ATTEMPTS {
            self.transport.write_all(b"\r\n")?;
            let sync = read_up_to(&mut *self.transport, 5)?;
            if sync == b"Err\r\n" {
                self.transport.write_all(b"%000R")?;
                let id = read_up_to(&mut *self.transport, 5)?;
                if id.len() == 5 {
                    self.id = Some(String::from_utf8_lossy(&id[..3]).into_owned());
                }
                return Ok(());
            }
        }
        Ok(())
    }

    fn measure(&mut self) -> Result<Option<(f64, f64)>, TransportError> {
        if self.id.is_none() {
            self.fetch_id()?;
        }
        let Some(id) = self.id.clone() else {
            return Ok(None);
        };
        let request = format!("#{id}N");
        let mut retry = self.retry;
        loop {
            ensure_open(&mut *self.transport)?;
            self.transport.write_all(request.as_bytes())?;
            let reply = read_up_to(&mut *self.transport, HH506RA_REPLY_LEN)?;
            if reply.len() == HH506RA_REPLY_LEN {
                return match decode_hh506ra(&reply) {
                    Some(values) => Ok(Some(values)),
                    None => {
                        self.transport.close()?;
                        Ok(None)
                    }
                };
            }
            if retry == 0 {
                return Ok(None);
            }
            retry -= 1;
        }
    }
}

impl Device for Hh506raDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        // Python resets the ID on a settings change, so a new connection asks for it again.
        self.id = None;
        Ok(())
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        let values = self.measure()?;
        Ok(Sample {
            time: None,
            et: values.and_then(|(et, _)| from_error_value(et)),
            bt: values.and_then(|(_, bt)| from_error_value(bt)),
            extra: Vec::new(),
        })
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.transport.close()?;
        Ok(())
    }
}

/// Default pause that the Python drivers insert before a retry. The Rust drivers do not sleep,
/// so this is exported for callers that want to pace their own polling.
pub const RETRY_PAUSE: Duration = Duration::from_millis(50);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::ScriptedPort;

    fn frame16(ch1: u16, ch2: u16) -> Vec<u8> {
        let mut r = vec![0u8; 16];
        r[0] = 0x3E;
        r[1] = 0x0F;
        r[5..7].copy_from_slice(&ch1.to_be_bytes());
        r[10..12].copy_from_slice(&ch2.to_be_bytes());
        r
    }

    #[test]
    fn hh806au_decodes_tenths_from_bytes_5_and_10() {
        assert_eq!(decode_hh806au(&frame16(200, 300)), Some((20.0, 30.0)));
    }

    #[test]
    fn hh806au_resyncs_when_shifted() {
        // Header at index 1, so channel 1 is at 6+0 and 7+0, channel 2 at 11 and 12.
        let mut r = vec![0u8; 16];
        r[1] = 0x3E;
        r[2] = 0x0F;
        r[6..8].copy_from_slice(&50u16.to_be_bytes());
        r[11..13].copy_from_slice(&100u16.to_be_bytes());
        assert_eq!(decode_hh806au(&r), Some((5.0, 10.0)));
    }

    #[test]
    fn hh806au_rejects_garbage() {
        assert_eq!(decode_hh806au(&[0u8; 16]), None);
        assert_eq!(decode_hh806au(&[0x3E, 0x0F]), None);
    }

    #[test]
    fn hh806au_device_reads_channels_as_et_and_bt() {
        let port = ScriptedPort::new().expect(HH806AU_REQUEST, Some(&frame16(200, 300)));
        let mut dev = Hh806auDevice::new(Box::new(port.clone()));
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(20.0));
        assert_eq!(s.bt, Some(30.0));
    }

    #[test]
    fn hh806au_retries_and_closes_before_last_attempt() {
        // Retry 2 means three attempts. The port is closed after the second failure, and the
        // third attempt's write reopens it.
        let port = ScriptedPort::new()
            .expect(HH806AU_REQUEST, Some(&[0u8; 16]))
            .expect(HH806AU_REQUEST, Some(&[0u8; 16]))
            .expect(HH806AU_REQUEST, Some(&frame16(100, 110)));
        let mut dev = Hh806auDevice::new(Box::new(port.clone()));
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(10.0));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn hh806au_all_failures_are_sentinel() {
        let port = ScriptedPort::new()
            .expect(HH806AU_REQUEST, None)
            .expect(HH806AU_REQUEST, None)
            .expect(HH806AU_REQUEST, None);
        let mut dev = Hh806auDevice::new(Box::new(port.clone()));
        let s = dev.read().unwrap();
        assert_eq!((s.et, s.bt), (None, None));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn hh506ra_decodes_hex_tenths_and_spaces() {
        // Channel 1 "0A5F" = 2655 -> 265.5. Channel 2 "01F4" = 500 -> 50.0. Spaces read as 0.
        let r = b"X0A5F  01F4   ";
        assert_eq!(decode_hh506ra(r), Some((265.5, 50.0)));
    }

    #[test]
    fn hh506ra_bad_hex_fails() {
        assert_eq!(decode_hh506ra(b"X0ZZZ  01F4   "), None);
    }

    #[test]
    fn hh506ra_id_then_reading() {
        let port = ScriptedPort::new()
            .expect(b"\r\n", Some(b"Err\r\n"))
            .expect(b"%000R", Some(b"ABC\r\n"))
            .expect(b"#ABCN", Some(b"X0A5F  01F4   "));
        let mut dev = Hh506raDevice::new(Box::new(port.clone()));
        let s = dev.read().unwrap();
        assert_eq!(dev.id(), Some("ABC"));
        assert_eq!(s.et, Some(265.5));
        assert_eq!(s.bt, Some(50.0));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn hh506ra_without_id_gives_sentinel_and_no_reading() {
        let port = ScriptedPort::new().expect(b"\r\n", None);
        let mut dev = Hh506raDevice::new(Box::new(port.clone()));
        let mut results = Vec::new();
        // Each sync attempt is one write; after the attempts run out, the read gives up.
        for _ in 0..HH506RA_SYNC_ATTEMPTS {
            results.push(dev.read());
        }
        assert!(results.iter().all(|r| matches!(r, Ok(s) if s.et.is_none())));
        assert_eq!(dev.id(), None);
    }

    #[test]
    fn hh506ra_short_reply_is_retried_without_closing() {
        let port = ScriptedPort::new()
            .expect(b"\r\n", Some(b"Err\r\n"))
            .expect(b"%000R", Some(b"ABC\r\n"))
            .expect(b"#ABCN", Some(b"X0A5"))
            .expect(b"#ABCN", Some(b"X0A5F  01F4   "));
        let mut dev = Hh506raDevice::new(Box::new(port.clone()));
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(265.5));
        assert_eq!(port.remaining(), 0);
    }
}

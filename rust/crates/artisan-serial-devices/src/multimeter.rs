//! Mastech MS6514 and Apollo DT301 meters. Port of `MS6514temperature` and `DT301temperature` in
//! `comm.py`.
//!
//! **MS6514** streams 18-byte frames without a request. A frame starts `0x65 0x14` and ends `0x0D 0x0A`.
//! Channel 1 is at bytes 5-6 and channel 2 at bytes 7-8, both big-endian tenths. Byte 11 is a status
//! code that says which channel is open, not connected, or swapped. Byte 12 `0x40` means channel 2 is
//! not connected. When a frame cannot be read, the last good pair is returned once, then the sentinel.
//!
//! **DT301** is polled with `EC D0 F3`. The 11-byte reply starts `FC 13` and ends `F3`, and bytes 2-5
//! each hold one decimal digit in their low nibble. Only ET is measured. The last good value is used once
//! when every attempt fails, as in Python.

use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{from_error_value, Device, DeviceError, Sample};

use crate::io::{be16, ensure_open, read_up_to, reset_buffers};

/// Python device id `Mastech MS6514`.
pub const MS6514_ID: u16 = 39;
/// Python device id `Apollo DT301`.
pub const DT301_ID: u16 = 56;

const MS6514_HEADER: [u8; 2] = [0x65, 0x14];
const MS6514_FRAME_LEN: usize = 18;
const DT301_REQUEST: [u8; 3] = [0xEC, 0xD0, 0xF3];
const DT301_REPLY_LEN: usize = 11;

/// Decodes one 18-byte MS6514 frame that starts at its header. Returns `(channel 1, channel 2)`.
///
/// The status-code branches follow the Python literally. In the `10` and `138` cases Python reads
/// the value it has just overwritten, so `10` gives channel 2 of zero, and `138` doubles channel 2.
/// These are kept as they are, and the `139` and `11` cases are the usual ones.
pub fn decode_ms6514(frame: &[u8]) -> (f64, f64) {
    let mut s1 = f64::from(be16(frame[5], frame[6])) / 10.0;
    let mut s2 = f64::from(be16(frame[7], frame[8])) / 10.0;
    let flag = frame[11];
    if (64..=67).contains(&flag) || (194..=195).contains(&flag) {
        s1 = -1.0;
    }
    if frame[12] == 64 {
        s2 = -1.0;
    }
    match flag {
        9 | 65 => std::mem::swap(&mut s1, &mut s2),
        10 => {
            // Python: ts1 = s1; s1 = s2; s2 = s2 - s1. The new s1 is the old s2, so s2 becomes 0.
            s1 = s2;
            s2 -= s1;
        }
        138 => {
            // Python: s1 = s2; s2 = s1 + s2. The new s1 is the old s2, so s2 becomes twice the old s2.
            s1 = s2;
            s2 += s1;
        }
        66 | 194 => {
            s1 = s2;
            s2 = -1.0;
        }
        11 => s1 += s2,
        139 => s1 = s2 - s1,
        _ => {}
    }
    (s1, s2)
}

/// Decodes a DT301 reply to the temperature in degrees (tenths applied), or `None` if it is malformed.
pub fn decode_dt301(reply: &[u8]) -> Option<f64> {
    if reply.len() != DT301_REPLY_LEN || reply[0] != 0xFC || reply[1] != 0x13 || reply[10] != 0xF3 {
        return None;
    }
    let digits = reply[2..6]
        .iter()
        .fold(0u32, |acc, &b| (acc << 4) | u32::from(b & 0x0F));
    Some(f64::from(digits) / 10.0)
}

/// A Mastech MS6514 meter. It only reads the stream, so it sends nothing.
pub struct Ms6514Device {
    transport: Box<dyn Transport>,
    prev: (f64, f64),
    retry: u8,
}

impl Ms6514Device {
    pub fn new(transport: Box<dyn Transport>) -> Self {
        Self {
            transport,
            prev: (-1.0, -1.0),
            retry: 2,
        }
    }

    /// Reads one frame. Python reads 18 bytes. If the header is further in, it reads the missing
    /// bytes so the frame is complete.
    fn take_frame(&mut self) -> Result<Option<(f64, f64)>, TransportError> {
        ensure_open(&mut *self.transport)?;
        // Python clears the input before reading the frame. It does not clear the output.
        self.transport.reset_input_buffer()?;
        let transport = &mut *self.transport;
        let mut r = read_up_to(transport, MS6514_FRAME_LEN)?;
        let mut index: Option<usize> = None;
        if r.len() == MS6514_FRAME_LEN && r[..2] == MS6514_HEADER {
            index = Some(0);
        } else {
            if r.len() >= 9 {
                index = find_header(&r);
            }
            match index {
                Some(i) if i > 0 => r.extend(read_up_to(transport, i)?),
                _ => {
                    r.extend(read_up_to(transport, MS6514_FRAME_LEN - 1)?);
                    if r.len() >= 9 {
                        if let Some(i) = find_header(&r) {
                            index = Some(i);
                        }
                    }
                }
            }
        }
        let Some(i) = index else {
            return Ok(None);
        };
        if r.len() < i + MS6514_FRAME_LEN || r[i + 16] != 13 || r[i + 17] != 10 {
            return Ok(None);
        }
        Ok(Some(decode_ms6514(&r[i..i + MS6514_FRAME_LEN])))
    }

    fn measure(&mut self) -> Result<(f64, f64), TransportError> {
        let mut retry = self.retry;
        loop {
            if let Some(values) = self.take_frame()? {
                self.prev = values;
                return Ok(values);
            }
            if retry == 0 {
                break;
            }
            retry -= 1;
        }
        if self.prev != (-1.0, -1.0) {
            let values = self.prev;
            self.prev = (-1.0, -1.0);
            return Ok(values);
        }
        Ok((-1.0, -1.0))
    }
}

/// Index of the first `0x65 0x14` header in `r`.
fn find_header(r: &[u8]) -> Option<usize> {
    r.windows(2).position(|w| w == MS6514_HEADER)
}

impl Device for Ms6514Device {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        let (s1, s2) = self.measure()?;
        Ok(Sample {
            time: None,
            et: from_error_value(s1),
            bt: from_error_value(s2),
            extra: Vec::new(),
        })
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.transport.close()?;
        Ok(())
    }
}

/// An Apollo DT301 thermometer. Only ET is measured.
pub struct Dt301Device {
    transport: Box<dyn Transport>,
    prev: f64,
    retry: u8,
}

impl Dt301Device {
    pub fn new(transport: Box<dyn Transport>) -> Self {
        Self {
            transport,
            prev: -1.0,
            retry: 2,
        }
    }

    /// Returns `(temperature, -1)` on success, as Python does. Falls back to `(previous, 0)` once,
    /// then `(-1, -1)`.
    fn measure(&mut self) -> Result<(f64, f64), TransportError> {
        let mut retry = self.retry;
        loop {
            ensure_open(&mut *self.transport)?;
            self.transport.write_all(&DT301_REQUEST)?;
            let reply = read_up_to(&mut *self.transport, DT301_REPLY_LEN)?;
            if let Some(temp) = decode_dt301(&reply) {
                self.prev = temp;
                return Ok((temp, -1.0));
            }
            if retry == 0 {
                break;
            }
            retry -= 1;
            // Python clears both buffers before it retries the DT301 request.
            reset_buffers(&mut *self.transport)?;
        }
        if self.prev != -1.0 {
            let temp = self.prev;
            self.prev = -1.0;
            return Ok((temp, 0.0));
        }
        Ok((-1.0, -1.0))
    }
}

impl Device for Dt301Device {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        let (et, bt) = self.measure()?;
        Ok(Sample {
            time: None,
            et: from_error_value(et),
            bt: from_error_value(bt),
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

    /// An 18-byte MS6514 frame with channel values in tenths, a status byte and the CRLF tail.
    fn frame(ch1: u16, ch2: u16, status: u8, ch2_flag: u8) -> Vec<u8> {
        let mut f = vec![0u8; MS6514_FRAME_LEN];
        f[0] = 0x65;
        f[1] = 0x14;
        f[5..7].copy_from_slice(&ch1.to_be_bytes());
        f[7..9].copy_from_slice(&ch2.to_be_bytes());
        f[11] = status;
        f[12] = ch2_flag;
        f[16] = 13;
        f[17] = 10;
        f
    }

    #[test]
    fn ms6514_plain_frame_gives_both_channels() {
        assert_eq!(decode_ms6514(&frame(240, 100, 0x08, 0)), (24.0, 10.0));
    }

    #[test]
    fn ms6514_status_9_swaps_channels() {
        assert_eq!(decode_ms6514(&frame(240, 100, 9, 0)), (10.0, 24.0));
    }

    #[test]
    fn ms6514_status_66_moves_channel_2_to_1() {
        assert_eq!(decode_ms6514(&frame(240, 100, 66, 0)), (10.0, -1.0));
    }

    #[test]
    fn ms6514_status_11_sums_channels() {
        assert_eq!(decode_ms6514(&frame(240, 100, 11, 0)), (34.0, 10.0));
    }

    #[test]
    fn ms6514_status_139_subtracts() {
        assert_eq!(decode_ms6514(&frame(240, 100, 139, 0)), (-14.0, 10.0));
    }

    #[test]
    fn ms6514_status_10_gives_zero_channel_2_as_python() {
        assert_eq!(decode_ms6514(&frame(240, 100, 10, 0)), (10.0, 0.0));
    }

    #[test]
    fn ms6514_status_138_doubles_channel_2_as_python() {
        assert_eq!(decode_ms6514(&frame(240, 100, 138, 0)), (10.0, 20.0));
    }

    #[test]
    fn ms6514_not_connected_codes_give_sentinels() {
        assert_eq!(decode_ms6514(&frame(240, 100, 0x40, 0)).0, -1.0);
        assert_eq!(decode_ms6514(&frame(240, 100, 0x08, 0x40)).1, -1.0);
    }

    #[test]
    fn ms6514_reads_frame_after_leading_garbage() {
        // Three bytes of noise, then a full frame. The header is found at index 3.
        let mut stream = vec![0xAA, 0xBB, 0xCC];
        stream.extend(frame(240, 100, 0x08, 0));
        let port = ScriptedPort::new();
        port.push_after_reset(&stream);
        let mut dev = Ms6514Device::new(Box::new(port.clone()));
        dev.connect().unwrap();
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(24.0));
        assert_eq!(s.bt, Some(10.0));
    }

    #[test]
    fn ms6514_falls_back_to_previous_value_once() {
        let port = ScriptedPort::new();
        port.push_after_reset(&frame(240, 100, 0x08, 0));
        let mut dev = Ms6514Device::new(Box::new(port.clone()));
        dev.connect().unwrap();
        assert_eq!(dev.read().unwrap().et, Some(24.0));
        // No data: the reads fail, so the previous pair comes back once, then the sentinel.
        assert_eq!(dev.read().unwrap().et, Some(24.0));
        assert_eq!(dev.read().unwrap().et, None);
    }

    #[test]
    fn dt301_decodes_nibbles_as_decimal_digits() {
        // Digits 1, 2, 3, 4 give 0x1234 = 4660, so 466.0.
        let reply = [
            0xFC, 0x13, 0x01, 0x02, 0x03, 0x04, 0x00, 0x00, 0x00, 0x00, 0xF3,
        ];
        assert_eq!(decode_dt301(&reply), Some(466.0));
    }

    #[test]
    fn dt301_rejects_bad_framing() {
        let mut reply = [0xFC, 0x13, 0x01, 0x02, 0x03, 0x04, 0, 0, 0, 0, 0xF3];
        reply[0] = 0x00;
        assert_eq!(decode_dt301(&reply), None);
        assert_eq!(decode_dt301(&[0xFC, 0x13]), None);
    }

    #[test]
    fn dt301_reading_reports_et_with_bt_minus_one() {
        let reply = vec![0xFC, 0x13, 0x01, 0x02, 0x03, 0x04, 0, 0, 0, 0, 0xF3];
        let port = ScriptedPort::new().expect(&DT301_REQUEST, Some(&reply));
        let mut dev = Dt301Device::new(Box::new(port.clone()));
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(466.0));
        assert_eq!(s.bt, None);
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn dt301_fallback_returns_previous_with_bt_zero() {
        // Nibbles 0, 0, 1, 0 give 0x0010 = 16, so 1.6.
        let good = vec![0xFC, 0x13, 0x00, 0x00, 0x01, 0x00, 0, 0, 0, 0, 0xF3];
        let port = ScriptedPort::new()
            .expect(&DT301_REQUEST, Some(&good))
            .expect(&DT301_REQUEST, None)
            .expect(&DT301_REQUEST, None)
            .expect(&DT301_REQUEST, None)
            .expect(&DT301_REQUEST, None)
            .expect(&DT301_REQUEST, None)
            .expect(&DT301_REQUEST, None)
            .expect(&DT301_REQUEST, None);
        let mut dev = Dt301Device::new(Box::new(port.clone()));
        assert_eq!(dev.read().unwrap().et, Some(1.6));
        let s = dev.read().unwrap();
        assert_eq!((s.et, s.bt), (Some(1.6), Some(0.0)));
        let s = dev.read().unwrap();
        assert_eq!((s.et, s.bt), (None, None));
    }
}

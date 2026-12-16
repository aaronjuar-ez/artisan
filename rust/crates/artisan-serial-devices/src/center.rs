//! CENTER 302, 303, 306 and 309 thermometers, and the meters that share their protocol. Port of
//! `CENTER302temperature`, `CENTER303temperature`, `CENTER306temperature` and `CENTER309temperature`
//! in `comm.py`.
//!
//! Each meter is polled by sending the single byte `0x41` (`A`). The reply length depends on the
//! model: 7 bytes (CENTER 302), 8 (303), 10 (306) or 45 (309).
//!
//! Byte 2 of the 302, 303 and 306 replies holds decimal-point flags. Bit 2 is set when channel 1 has
//! no decimal point, and bit 5 when channel 2 has none. A channel with a decimal point is divided by
//! ten. Each reading is four hex digits. A leading non-digit is dropped and the rest is read as a
//! decimal number, which is what Python's `float(hexlify(...))` does.
//!
//! Models and the device ids that use them:
//!
//! | model   | device ids                                                                   |
//! |---------|------------------------------------------------------------------------------|
//! | CENTER302 | 8 `CENTER 302`, 10 `CENTER 300`, 13 `VOLTCRAFT 300K`, 30 `VOLTCRAFT K201`   |
//! | CENTER303 | 7 `CENTER 303`, 9 `CENTER 301`, 14 `VOLTCRAFT 302KJ`                        |
//! | CENTER306 | 4 `CENTER 306`, 5 `CENTER 305`, 12 `VOLTCRAFT K202`                         |
//! | CENTER309 | 3 `CENTER 309`, 6 `CENTER 304`, 11 `VOLTCRAFT K204`, 17 `Omega HH309`, 162 `Digi-Sense 20250-07`, 163 `Extech 42570` |

use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{from_error_value, ChannelPair, Device, DeviceError, Sample};

use crate::io::{ensure_open, py_float, read_up_to, reset_buffers};

/// The request byte, `A` (`'\x41'`), that asks the meter for a reading.
pub const REQUEST: [u8; 1] = [0x41];

/// Which decoder a meter uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CenterModel {
    C302,
    C303,
    C306,
    C309,
}

/// A decoded reading. `extra` is `(T4, T3)` for the CENTER309 model, where the `+CENTER 309 34` extra
/// device reports T4 in its ET slot and T3 in its BT slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CenterReading {
    pub t1: f64,
    pub t2: f64,
    pub extra: Option<(f64, f64)>,
}

impl CenterModel {
    /// Reply length to read.
    pub fn reply_len(self) -> usize {
        match self {
            CenterModel::C302 => 7,
            CenterModel::C303 => 8,
            CenterModel::C306 => 10,
            CenterModel::C309 => 45,
        }
    }

    /// Retries after a short reply. Python: CENTER302, 303 and 306 default to 2, and CENTER309 to 1.
    pub fn default_retry(self) -> u8 {
        match self {
            CenterModel::C309 => 1,
            _ => 2,
        }
    }
}

/// True when bit `bit` of `byte` is clear. Python tests `binary(byte)[7 - bit] == '0'`.
fn bit_clear(byte: u8, bit: u8) -> bool {
    byte & (1 << bit) == 0
}

/// Python `float(hexlify(hi, lo))`, with the leading-non-digit rule. `None` where Python raises.
fn decimal_field(hi: u8, lo: u8) -> Option<f64> {
    let hex = format!("{hi:02x}{lo:02x}");
    let digits = if hex.starts_with(|c: char| c.is_ascii_digit()) {
        hex.as_str()
    } else {
        &hex[1..]
    };
    py_float(digits)
}

/// Decodes a 302 reply (7 bytes). The second channel is `0`, as Python returns.
pub fn decode_302(r: &[u8]) -> Option<CenterReading> {
    let mut t1 = decimal_field(r[3], r[4])?;
    if bit_clear(r[2], 2) {
        t1 /= 10.0;
    }
    Some(CenterReading {
        t1,
        t2: 0.0,
        extra: None,
    })
}

/// Decodes a 303 reply (8 bytes): channel 1 from bytes 3-4, channel 2 from bytes 5-6.
pub fn decode_303(r: &[u8]) -> Option<CenterReading> {
    let mut t1 = decimal_field(r[3], r[4])?;
    let mut t2 = decimal_field(r[5], r[6])?;
    if bit_clear(r[2], 2) {
        t1 /= 10.0;
    }
    if bit_clear(r[2], 5) {
        t2 /= 10.0;
    }
    Some(CenterReading {
        t1,
        t2,
        extra: None,
    })
}

/// Decodes a 306 reply (10 bytes): channel 1 from bytes 3-4, channel 2 from bytes 7-8.
pub fn decode_306(r: &[u8]) -> Option<CenterReading> {
    let mut t1 = decimal_field(r[3], r[4])?;
    let mut t2 = decimal_field(r[7], r[8])?;
    if bit_clear(r[2], 2) {
        t1 /= 10.0;
    }
    if bit_clear(r[2], 5) {
        t2 /= 10.0;
    }
    Some(CenterReading {
        t1,
        t2,
        extra: None,
    })
}

/// Decodes a 309 reply (45 bytes). Each channel is a big-endian 16-bit value in tenths.
pub fn decode_309(r: &[u8]) -> Option<CenterReading> {
    let word = |i: usize| f64::from(crate::io::be16(r[i], r[i + 1])) / 10.0;
    Some(CenterReading {
        t1: word(7),
        t2: word(9),
        extra: Some((word(13), word(11))),
    })
}

/// Decodes a reply for `model`. `None` means Python would raise, and the reply is discarded.
pub fn decode(model: CenterModel, reply: &[u8]) -> Option<CenterReading> {
    match model {
        CenterModel::C302 => decode_302(reply),
        CenterModel::C303 => decode_303(reply),
        CenterModel::C306 => decode_306(reply),
        CenterModel::C309 => decode_309(reply),
    }
}

/// A CENTER meter through a [`Transport`].
pub struct CenterDevice {
    transport: Box<dyn Transport>,
    model: CenterModel,
    retry: u8,
}

impl CenterDevice {
    pub fn new(transport: Box<dyn Transport>, model: CenterModel) -> Self {
        Self {
            transport,
            model,
            retry: model.default_retry(),
        }
    }

    /// Overrides the number of retries after a short reply.
    pub fn with_retry(mut self, retry: u8) -> Self {
        self.retry = retry;
        self
    }

    /// Asks for a reading, retrying after short replies. A decode failure closes the port, as
    /// Python's `closeport()` does, and the next read reopens it.
    fn measure(&mut self) -> Result<Option<CenterReading>, TransportError> {
        let expected = self.model.reply_len();
        let mut retry = self.retry;
        loop {
            ensure_open(&mut *self.transport)?;
            reset_buffers(&mut *self.transport)?;
            self.transport.write_all(&REQUEST)?;
            let reply = read_up_to(&mut *self.transport, expected)?;
            if reply.len() == expected {
                return match decode(self.model, &reply) {
                    Some(reading) => Ok(Some(reading)),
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

impl Device for CenterDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        let reading = self.measure()?;
        let (et, bt, extra) = match reading {
            Some(r) => (r.t1, r.t2, r.extra),
            None => (-1.0, -1.0, None),
        };
        let extra = match (self.model, extra) {
            // The +CENTER 309 34 extra device shares this read.
            (CenterModel::C309, Some((t4, t3))) => vec![ChannelPair {
                first: from_error_value(t4),
                second: from_error_value(t3),
            }],
            _ => Vec::new(),
        };
        Ok(Sample {
            time: None,
            et: from_error_value(et),
            bt: from_error_value(bt),
            extra,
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

    /// A 7-byte 302 reply with the given flags byte and channel field bytes.
    fn r302(flags: u8, hi: u8, lo: u8) -> Vec<u8> {
        vec![0, 0, flags, hi, lo, 0, 0]
    }

    #[test]
    fn decode_302_divides_when_bit2_is_clear() {
        // bytes 0x01 0x23 read as "0123" = 123, and bit 2 clear gives 12.3.
        let r = decode_302(&r302(0x00, 0x01, 0x23)).unwrap();
        assert!((r.t1 - 12.3).abs() < 1e-9);
        assert_eq!(r.t2, 0.0);
    }

    #[test]
    fn decode_302_no_division_when_bit2_is_set() {
        let r = decode_302(&r302(0x04, 0x01, 0x23)).unwrap();
        assert_eq!(r.t1, 123.0);
    }

    #[test]
    fn decode_302_drops_a_leading_letter() {
        // "f123": the leading f is dropped, leaving 123.
        let r = decode_302(&r302(0x04, 0xF1, 0x23)).unwrap();
        assert_eq!(r.t1, 123.0);
    }

    #[test]
    fn decode_302_bad_digits_fail() {
        assert_eq!(decode_302(&r302(0x00, 0xFA, 0xBC)), None);
    }

    #[test]
    fn decode_303_flags_are_per_channel() {
        // Bit 2 set (0x04): channel 1 has no decimal point. Bit 5 clear: channel 2 divides.
        let r = decode_303(&[0, 0, 0x04, 0x01, 0x23, 0x00, 0x21]).unwrap();
        assert_eq!(r.t1, 123.0);
        assert!((r.t2 - 2.1).abs() < 1e-9);
        // Bit 5 set (0x20) and bit 2 clear (0x00 in bit 2): channel 1 divides, channel 2 does not.
        let r = decode_303(&[0, 0, 0x20, 0x01, 0x23, 0x00, 0x21]).unwrap();
        assert!((r.t1 - 12.3).abs() < 1e-9);
        assert_eq!(r.t2, 21.0);
    }

    #[test]
    fn decode_306_reads_channel_two_from_bytes_7_and_8() {
        // Flags 0x20: bit 2 clear, so channel 1 divides; bit 5 set, so channel 2 does not.
        let r = decode_306(&[0, 0, 0x20, 0x01, 0x00, 0x00, 0x00, 0x00, 0x21, 0]).unwrap();
        assert_eq!(r.t1, 10.0);
        assert_eq!(r.t2, 21.0);
        // Flags 0x00: both channels divide.
        let r = decode_306(&[0, 0, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x21, 0]).unwrap();
        assert_eq!(r.t1, 10.0);
        assert!((r.t2 - 2.1).abs() < 1e-9);
    }

    #[test]
    fn decode_309_is_big_endian_tenths_and_extras() {
        let mut r = vec![0u8; 45];
        r[7..9].copy_from_slice(&[0x01, 0x2C]); // T1 300 -> 30.0
        r[9..11].copy_from_slice(&[0x01, 0x90]); // T2 400 -> 40.0
        r[11..13].copy_from_slice(&[0x00, 0x00]); // T3 0
        r[13..15].copy_from_slice(&[0x00, 0x64]); // T4 100 -> 10.0
        let reading = decode_309(&r).unwrap();
        assert_eq!(reading.t1, 30.0);
        assert_eq!(reading.t2, 40.0);
        assert_eq!(reading.extra, Some((10.0, 0.0)));
    }

    #[test]
    fn retry_defaults_match_python() {
        assert_eq!(CenterModel::C302.default_retry(), 2);
        assert_eq!(CenterModel::C303.default_retry(), 2);
        assert_eq!(CenterModel::C306.default_retry(), 2);
        assert_eq!(CenterModel::C309.default_retry(), 1);
    }

    #[test]
    fn reading_through_device_maps_to_sample() {
        let port = ScriptedPort::new().expect(&REQUEST, Some(&r302(0x00, 0x01, 0x23)));
        let mut dev = CenterDevice::new(Box::new(port.clone()), CenterModel::C302);
        let s = dev.read().unwrap();
        assert!((s.et.unwrap() - 12.3).abs() < 1e-9);
        assert_eq!(s.bt, Some(0.0));
        assert!(s.extra.is_empty());
    }

    #[test]
    fn short_reply_is_retried() {
        let port = ScriptedPort::new()
            .expect(&REQUEST, Some(&[0x00, 0x00]))
            .expect(&REQUEST, Some(&r302(0x04, 0x00, 0x50)));
        let mut dev = CenterDevice::new(Box::new(port.clone()), CenterModel::C302);
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(50.0));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn silence_after_all_retries_is_sentinel() {
        // CENTER309 default retry is 1: two attempts, then the sentinel.
        let port = ScriptedPort::new()
            .expect(&REQUEST, None)
            .expect(&REQUEST, None);
        let mut dev = CenterDevice::new(Box::new(port.clone()), CenterModel::C309);
        let s = dev.read().unwrap();
        assert_eq!((s.et, s.bt), (None, None));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn decode_failure_closes_the_port_and_next_read_reopens_it() {
        let bad = r302(0x00, 0xFA, 0xBC);
        let good = r302(0x04, 0x00, 0x50);
        let port = ScriptedPort::new()
            .expect(&REQUEST, Some(&bad))
            .expect(&REQUEST, Some(&good));
        let mut dev = CenterDevice::new(Box::new(port.clone()), CenterModel::C302);
        assert_eq!(dev.read().unwrap().et, None);
        assert_eq!(dev.read().unwrap().et, Some(50.0));
    }

    #[test]
    fn c309_read_reports_extra_pair_in_et_then_bt_order() {
        let mut r = vec![0u8; 45];
        r[7..9].copy_from_slice(&[0x00, 0x0A]);
        r[13..15].copy_from_slice(&[0x00, 0xC8]); // T4 20.0
        r[11..13].copy_from_slice(&[0x00, 0x64]); // T3 10.0
        let port = ScriptedPort::new().expect(&REQUEST, Some(&r));
        let mut dev = CenterDevice::new(Box::new(port), CenterModel::C309);
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(1.0));
        assert_eq!(
            s.extra,
            vec![ChannelPair {
                first: Some(20.0),
                second: Some(10.0)
            }]
        );
    }
}

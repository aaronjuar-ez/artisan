//! VOLTCRAFT PL-125-T2 and PL-125-T4 thermometers. Port of `VOLTCRAFTPL125T2temperature` and
//! `VOLTCRAFTPL125T4temperature` in `comm.py`.
//!
//! Request: `F4 FF` followed by 13 zero bytes (15 bytes). Reply: 26 bytes starting `AA 55`. Values are
//! little-endian 16-bit tenths: bytes 18-19 are channel T3, 20-21 are T4, 22-23 are T1 (ET for the T4)
//! and 24-25 are T2 (BT). The T2 model has no T3 or T4 and reads its two channels from bytes 18-21.
//!
//! A reply that does not start `AA 55` is retried, as Python does. No Fahrenheit conversion is done.

use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{from_error_value, ChannelPair, Device, DeviceError, Sample};

use crate::io::{be16, ensure_open, read_up_to, reset_buffers};

/// Python device id `VOLTCRAFT PL-125-T2`.
pub const PL125_T2_ID: u16 = 67;
/// Python device id `VOLTCRAFT PL-125-T4`.
pub const PL125_T4_ID: u16 = 77;
/// Python device id `+VOLTCRAFT PL-125-T4 34`, the T4 extra channels.
pub const PL125_T4_EXTRA_ID: u16 = 78;

/// The request frame, `F4 FF` and 13 zeros.
pub const REQUEST: [u8; 15] = [0xF4, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const REPLY_LEN: usize = 26;
const HEADER: u16 = 43_605; // 0xAA55, big-endian in the first two bytes

/// Which PL-125 model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pl125Model {
    T2,
    T4,
}

/// A decoded PL-125 reply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pl125Reading {
    pub et: f64,
    pub bt: f64,
    /// `(T4, T3)` for the T4 model: the `+VOLTCRAFT PL-125-T4 34` extra reports T4 as its ET slot.
    pub extra: Option<(f64, f64)>,
}

/// Decodes a 26-byte reply. `None` when the header is wrong or the reply is the wrong length.
pub fn decode(model: Pl125Model, r: &[u8]) -> Option<Pl125Reading> {
    if r.len() != REPLY_LEN || be16(r[0], r[1]) != HEADER {
        return None;
    }
    let word = |hi: usize, lo: usize| f64::from(be16(r[hi], r[lo])) / 10.0;
    match model {
        Pl125Model::T2 => Some(Pl125Reading {
            et: word(19, 18),
            bt: word(21, 20),
            extra: None,
        }),
        Pl125Model::T4 => Some(Pl125Reading {
            et: word(23, 22),
            bt: word(25, 24),
            extra: Some((word(21, 20), word(19, 18))),
        }),
    }
}

/// A PL-125 thermometer through a [`Transport`].
pub struct Pl125Device {
    transport: Box<dyn Transport>,
    model: Pl125Model,
    retry: u8,
}

impl Pl125Device {
    pub fn new(transport: Box<dyn Transport>, model: Pl125Model) -> Self {
        Self {
            transport,
            model,
            retry: 2,
        }
    }

    fn measure(&mut self) -> Result<Option<Pl125Reading>, TransportError> {
        let mut retry = self.retry;
        loop {
            ensure_open(&mut *self.transport)?;
            reset_buffers(&mut *self.transport)?;
            self.transport.write_all(&REQUEST)?;
            let reply = read_up_to(&mut *self.transport, REPLY_LEN)?;
            if let Some(reading) = decode(self.model, &reply) {
                return Ok(Some(reading));
            }
            if retry == 0 {
                return Ok(None);
            }
            retry -= 1;
        }
    }
}

impl Device for Pl125Device {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        let reading = self.measure()?;
        let (et, bt, extra) = match reading {
            Some(r) => (r.et, r.bt, r.extra),
            None => (-1.0, -1.0, None),
        };
        let extra = match extra {
            Some((t4, t3)) => vec![ChannelPair {
                first: from_error_value(t4),
                second: from_error_value(t3),
            }],
            None => Vec::new(),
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

    fn reply(t1: u16, t2: u16, t3: u16, t4: u16) -> Vec<u8> {
        // Little-endian words: T3 at 18, T4 at 20, T1 at 22, T2 at 24.
        let mut r = vec![0u8; REPLY_LEN];
        r[0] = 0xAA;
        r[1] = 0x55;
        r[18..20].copy_from_slice(&t3.to_le_bytes());
        r[20..22].copy_from_slice(&t4.to_le_bytes());
        r[22..24].copy_from_slice(&t1.to_le_bytes());
        r[24..26].copy_from_slice(&t2.to_le_bytes());
        r
    }

    #[test]
    fn t4_decodes_channels_and_extras() {
        let r = decode(Pl125Model::T4, &reply(300, 400, 500, 600)).unwrap();
        assert_eq!(r.et, 30.0);
        assert_eq!(r.bt, 40.0);
        assert_eq!(r.extra, Some((60.0, 50.0)));
    }

    #[test]
    fn t2_reads_t1_and_t2_from_bytes_18_to_21() {
        // The T2 model reads bytes 19:18 as T1 and 21:20 as T2.
        let r = decode(Pl125Model::T2, &reply(0, 0, 300, 400)).unwrap();
        assert_eq!(r.et, 30.0);
        assert_eq!(r.bt, 40.0);
        assert_eq!(r.extra, None);
    }

    #[test]
    fn bad_header_or_length_is_rejected() {
        let mut r = reply(1, 2, 3, 4);
        r[0] = 0x00;
        assert_eq!(decode(Pl125Model::T4, &r), None);
        assert_eq!(decode(Pl125Model::T4, &[0xAA, 0x55]), None);
    }

    #[test]
    fn request_frame_is_f4_ff_then_zeros() {
        assert_eq!(REQUEST.len(), 15);
        assert_eq!(&REQUEST[..2], &[0xF4, 0xFF]);
        assert!(REQUEST[2..].iter().all(|&b| b == 0));
    }

    #[test]
    fn t4_device_reports_et_bt_and_extra_pair() {
        let port = ScriptedPort::new().expect(&REQUEST, Some(&reply(300, 400, 500, 600)));
        let mut dev = Pl125Device::new(Box::new(port), Pl125Model::T4);
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(30.0));
        assert_eq!(s.bt, Some(40.0));
        assert_eq!(
            s.extra,
            vec![ChannelPair {
                first: Some(60.0),
                second: Some(50.0)
            }]
        );
    }

    #[test]
    fn bad_reply_is_retried_then_sentinel() {
        let mut bad = reply(1, 2, 3, 4);
        bad[0] = 0;
        let port = ScriptedPort::new()
            .expect(&REQUEST, Some(&bad))
            .expect(&REQUEST, Some(&bad))
            .expect(&REQUEST, Some(&bad));
        let mut dev = Pl125Device::new(Box::new(port.clone()), Pl125Model::T2);
        let s = dev.read().unwrap();
        assert_eq!((s.et, s.bt), (None, None));
        assert_eq!(port.remaining(), 0);
    }
}

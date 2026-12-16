//! Behmor BT/CT roaster meter. Port of `BEHMORtemperatures` and the `BEHMOR_BTET`, `BEHMOR_34`,
//! `BEHMOR_56` and `BEHMOR_78` wrappers in `comm.py`.
//!
//! Each channel is read with `gts,<n>\r\n`. The reply is a decimal number ending in `\r`, which is
//! read up to that byte. A failed channel is `-1`. With Fahrenheit selected, each value is converted
//! from Celsius.
//!
//! The Python wrappers take their two channels in the order `(first, second)` and return `(ET, BT)`
//! with ET from the second channel and BT from the first. The main device is `(8, 9)`, so BT is
//! channel 8 and ET is channel 9.

use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{from_error_value, ChannelPair, Device, DeviceError, Sample};

use crate::io::{c_to_f, ensure_open, py_float, read_until, reset_buffers};

/// Python device id `Behmor BT/CT`.
pub const DEVICE_ID: u16 = 101;
/// `+Behmor 34`: channels 10 and 11.
pub const EXTRA_34_ID: u16 = 102;
/// `+Behmor 56`: channels 1 and 2.
pub const EXTRA_56_ID: u16 = 104;
/// `+Behmor 78`: channels 3 and 4.
pub const EXTRA_78_ID: u16 = 105;

/// Channel pair of the main device, `(BT, ET)`.
pub const MAIN_CHANNELS: (u8, u8) = (8, 9);
/// Channel pair of `+Behmor 34`.
pub const EXTRA_34_CHANNELS: (u8, u8) = (10, 11);
/// Channel pair of `+Behmor 56`.
pub const EXTRA_56_CHANNELS: (u8, u8) = (1, 2);
/// Channel pair of `+Behmor 78`.
pub const EXTRA_78_CHANNELS: (u8, u8) = (3, 4);

/// The request for one channel.
pub fn channel_request(channel: u8) -> String {
    format!("gts,{channel}\r\n")
}

/// Parses one channel's reply (the text before `\r`). `None` where Python's `float()` raises.
pub fn decode_channel(reply: &[u8], fahrenheit: bool) -> Option<f64> {
    let text = String::from_utf8_lossy(reply);
    py_float(&text).map(|t| if fahrenheit { c_to_f(t) } else { t })
}

/// Which extra pairs are configured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BehmorConfig {
    pub fahrenheit: bool,
    pub extra_34: bool,
    pub extra_56: bool,
    pub extra_78: bool,
}

/// A Behmor meter through a [`Transport`].
pub struct BehmorDevice {
    transport: Box<dyn Transport>,
    config: BehmorConfig,
}

impl BehmorDevice {
    pub fn new(transport: Box<dyn Transport>, config: BehmorConfig) -> Self {
        Self { transport, config }
    }

    /// Reads one channel. A timeout or a bad number is `None`.
    fn channel(&mut self, channel: u8) -> Result<Option<f64>, TransportError> {
        reset_buffers(&mut *self.transport)?;
        self.transport
            .write_all(channel_request(channel).as_bytes())?;
        let reply = read_until(&mut *self.transport, b"\r")?;
        Ok(decode_channel(&reply, self.config.fahrenheit))
    }

    /// Reads a channel pair in Python's order, `first` then `second`. Returns `(ET, BT)`, where ET
    /// is the second channel.
    fn pair(&mut self, channels: (u8, u8)) -> Result<(Option<f64>, Option<f64>), TransportError> {
        let bt = self.channel(channels.0)?;
        let et = self.channel(channels.1)?;
        Ok((et, bt))
    }
}

impl Device for BehmorDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        ensure_open(&mut *self.transport)?;
        let (et, bt) = self.pair(MAIN_CHANNELS)?;
        let mut extra = Vec::with_capacity(3);
        for (enabled, channels) in [
            (self.config.extra_34, EXTRA_34_CHANNELS),
            (self.config.extra_56, EXTRA_56_CHANNELS),
            (self.config.extra_78, EXTRA_78_CHANNELS),
        ] {
            extra.push(if enabled {
                let (et, bt) = self.pair(channels)?;
                ChannelPair {
                    first: et,
                    second: bt,
                }
            } else {
                ChannelPair::default()
            });
        }
        Ok(Sample {
            time: None,
            et: et.and_then(from_error_value),
            bt: bt.and_then(from_error_value),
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

    #[test]
    fn request_format() {
        assert_eq!(channel_request(8), "gts,8\r\n");
        assert_eq!(channel_request(11), "gts,11\r\n");
    }

    #[test]
    fn decode_reads_decimal_with_trailing_cr() {
        assert_eq!(decode_channel(b"23.5\r", false), Some(23.5));
        assert_eq!(decode_channel(b" 150 \r", false), Some(150.0));
        assert_eq!(decode_channel(b"abc\r", false), None);
        assert_eq!(decode_channel(b"", false), None);
    }

    #[test]
    fn decode_converts_to_fahrenheit_when_selected() {
        assert_eq!(decode_channel(b"100\r", true), Some(212.0));
    }

    #[test]
    fn main_device_reads_bt_from_channel_8_and_et_from_channel_9() {
        let port = ScriptedPort::new()
            .expect(b"gts,8\r\n", Some(b"23.5\r"))
            .expect(b"gts,9\r\n", Some(b"150.0\r"));
        let mut dev = BehmorDevice::new(Box::new(port.clone()), BehmorConfig::default());
        dev.connect().unwrap();
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(150.0));
        assert_eq!(s.bt, Some(23.5));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn silent_channel_is_sentinel_for_that_value_only() {
        let port = ScriptedPort::new()
            .expect(b"gts,8\r\n", None)
            .expect(b"gts,9\r\n", Some(b"150.0\r"));
        let mut dev = BehmorDevice::new(Box::new(port.clone()), BehmorConfig::default());
        let s = dev.read().unwrap();
        assert_eq!(s.bt, None);
        assert_eq!(s.et, Some(150.0));
    }

    #[test]
    fn fahrenheit_applies_to_every_channel() {
        let port = ScriptedPort::new()
            .expect(b"gts,8\r\n", Some(b"100\r"))
            .expect(b"gts,9\r\n", Some(b"0\r"));
        let config = BehmorConfig {
            fahrenheit: true,
            ..BehmorConfig::default()
        };
        let mut dev = BehmorDevice::new(Box::new(port), config);
        let s = dev.read().unwrap();
        assert_eq!(s.bt, Some(212.0));
        assert_eq!(s.et, Some(32.0));
    }

    #[test]
    fn extra_pairs_are_et_slot_then_bt_slot_in_34_56_78_order() {
        let port = ScriptedPort::new()
            .expect(b"gts,8\r\n", Some(b"20\r"))
            .expect(b"gts,9\r\n", Some(b"21\r"))
            .expect(b"gts,10\r\n", Some(b"30\r"))
            .expect(b"gts,11\r\n", Some(b"31\r"))
            .expect(b"gts,1\r\n", Some(b"40\r"))
            .expect(b"gts,2\r\n", Some(b"41\r"))
            .expect(b"gts,3\r\n", Some(b"50\r"))
            .expect(b"gts,4\r\n", Some(b"51\r"));
        let config = BehmorConfig {
            extra_34: true,
            extra_56: true,
            extra_78: true,
            ..BehmorConfig::default()
        };
        let mut dev = BehmorDevice::new(Box::new(port.clone()), config);
        let s = dev.read().unwrap();
        assert_eq!(
            s.extra[0],
            ChannelPair {
                first: Some(31.0),
                second: Some(30.0)
            }
        );
        assert_eq!(
            s.extra[1],
            ChannelPair {
                first: Some(41.0),
                second: Some(40.0)
            }
        );
        assert_eq!(
            s.extra[2],
            ChannelPair {
                first: Some(51.0),
                second: Some(50.0)
            }
        );
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn unconfigured_extras_send_no_commands() {
        let port = ScriptedPort::new()
            .expect(b"gts,8\r\n", Some(b"20\r"))
            .expect(b"gts,9\r\n", Some(b"21\r"));
        let mut dev = BehmorDevice::new(Box::new(port.clone()), BehmorConfig::default());
        let s = dev.read().unwrap();
        assert!(s.extra.iter().all(|p| *p == ChannelPair::default()));
        assert_eq!(port.written().len(), 2);
    }
}

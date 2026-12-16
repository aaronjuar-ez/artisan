//! Arduino TC4 thermocouple board. Port of `ARDUINOTC4temperature` and the `ARDUINOTC4_34`,
//! `_56` and `_78` extra-channel wrappers in `artisanlib/comm.py`.
//!
//! Protocol (ASCII, one reply line per command, ending `\r\n`):
//!
//! * `CHAN;<et><bt><x><y>\n` assigns the channels. `0` means no channel. With the
//!   `+ArduinoTC4 34` extra enabled the board reads all four channels, so `<x><y>` are the two
//!   channels that are neither ET nor BT.
//! * `UNITS;<C|F>\n` and `FILT;<f1>,<f2>,<f3>,<f4>\n` set the unit and per-channel filters.
//! * `READ\n` replies `<ambient>,<ch1>,<ch2>[,<ch3>,<ch4>[,<ch5>,<ch6>]]`. An empty field reads as `-1`.
//!
//! A reply starting with `#` means the board accepted the command. Any other non-empty reply is an
//! error. An empty reply is a timeout, which Python tolerates: it skips the unit and filter commands
//! and still sends `READ`.
//!
//! Python keeps the extra channel values in shared globals (`extraArduinoT1` to `T6`) that the extra
//! devices read back. Here one [`Tc4Device::read`] returns every value in [`Sample`].

use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{from_error_value, ChannelPair, Device, DeviceError, Sample};

use crate::io::{c_to_f, drop_last2, ensure_open, f_to_c, py_float, read_until, reset_buffers};

/// Python device id of the main ArduinoTC4 device (`-ARDUINOTC4`).
pub const DEVICE_ID: u16 = 19;
/// `+ArduinoTC4 34`: channels 3 and 4 (`extraArduinoT1`, `T2`).
pub const EXTRA_34_ID: u16 = 28;
/// `+ArduinoTC4 56`: channels 5 and 6 (`extraArduinoT3`, `T4`).
pub const EXTRA_56_ID: u16 = 32;
/// `+ArduinoTC4 78`: PID SV (`T5`) and the ambient temperature (`T6`).
pub const EXTRA_78_ID: u16 = 44;

/// Which reply field overrides a real channel or an extra value (Python `arduinoATChannel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtChannel {
    T1,
    T2,
    T3,
    T4,
    T5,
    T6,
}

/// Settings that shape the commands and how the reply is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tc4Config {
    /// ET channel, 1 to 4. `None` is Python `'None'`: the ET reading is not used.
    pub et_channel: Option<u8>,
    /// BT channel, 1 to 4. `None` is Python `'None'`.
    pub bt_channel: Option<u8>,
    /// Ambient-temperature override (Python `arduinoATChannel`).
    pub at_channel: Option<AtChannel>,
    /// `+ArduinoTC4 34` is present, so all four channels are read.
    pub extra_34: bool,
    /// `+ArduinoTC4 56` is present.
    pub extra_56: bool,
    /// `+ArduinoTC4 78` is present.
    pub extra_78: bool,
    /// Filter per channel, in percent (Python `ArduinoFILT`).
    pub filters: [u8; 4],
    /// The logger's unit is Fahrenheit (Python `qmc.mode == 'F'`).
    pub fahrenheit: bool,
}

impl Default for Tc4Config {
    /// Python defaults: ET on channel 1, BT on channel 2, filters 70%, Celsius, no extras.
    fn default() -> Self {
        Self {
            et_channel: Some(1),
            bt_channel: Some(2),
            at_channel: None,
            extra_34: false,
            extra_56: false,
            extra_78: false,
            filters: [70; 4],
            fahrenheit: false,
        }
    }
}

/// Values from one `READ`, before the sentinel is mapped to `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct Tc4Temps {
    /// ET (`-1` when unused or unreadable).
    pub et: f64,
    /// BT (`-1` when unused or unreadable).
    pub bt: f64,
    /// `extraArduinoT1` to `T6`. `None` means this reading leaves the value alone, which Python does
    /// by keeping the previous global.
    pub extra: [Option<f64>; 6],
}

/// The `CHAN;` command for the configured channels, with its newline (Python `command + '\n'`).
pub fn chan_command(config: &Tc4Config) -> String {
    let et = config.et_channel.unwrap_or(0);
    let bt = config.bt_channel.unwrap_or(0);
    if config.extra_34 {
        let mut free: Vec<u8> = vec![1, 2, 3, 4];
        for channel in [config.et_channel, config.bt_channel].into_iter().flatten() {
            if let Some(pos) = free.iter().position(|&c| c == channel) {
                free.remove(pos);
            }
        }
        format!("CHAN;{et}{bt}{}{}\n", free[0], free[1])
    } else {
        format!("CHAN;{et}{bt}00\n")
    }
}

/// The `UNITS;` command with its newline.
pub fn unit_command(config: &Tc4Config) -> String {
    format!("UNITS;{}\n", if config.fahrenheit { 'F' } else { 'C' })
}

/// The `FILT;` command with its newline.
pub fn filter_command(config: &Tc4Config) -> String {
    let filters: Vec<String> = config.filters.iter().map(u8::to_string).collect();
    format!("FILT;{}\n", filters.join(","))
}

/// Splits a `READ` reply into fields. The trailing `\r\n` is dropped, and an empty field reads as `"-1"`.
pub fn split_response(line: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(line);
    drop_last2(&text)
        .split(',')
        .map(|field| {
            if field.trim().is_empty() {
                "-1".to_owned()
            } else {
                field.to_owned()
            }
        })
        .collect()
}

/// Reads a field that Python parses with `float()`, returning `default` when it cannot.
fn field_or(res: &[String], index: usize, default: f64) -> f64 {
    res.get(index).and_then(|s| py_float(s)).unwrap_or(default)
}

/// Turns the split reply into temperatures. Port of the value logic in `ARDUINOTC4temperature`.
///
/// `chan_mode` is true for the single-channel `CHAN;<x>` path. It follows the extra-value
/// branches of the Python code. Returns `None` where Python raises and returns `(-1, -1)`, which
/// happens only when the ambient override is not a number.
pub fn decode_read(res: &[String], config: &Tc4Config, chan_mode: bool) -> Option<Tc4Temps> {
    let mut t1 = if config.et_channel.is_none() {
        -1.0
    } else {
        field_or(res, 1, -1.0)
    };
    let mut t2 = if config.bt_channel.is_none() {
        -1.0
    } else {
        field_or(res, 2, -1.0)
    };
    let mut extra: [Option<f64>; 6] = [None; 6];

    if !chan_mode && config.extra_34 {
        // Full read with +ArduinoTC4 34: the channels come after ambient, ET and BT.
        extra[0] = Some(field_or(res, 3, 0.0));
        extra[1] = Some(field_or(res, 4, 0.0));
        if config.extra_56 {
            extra[2] = Some(field_or(res, 5, 0.0));
            extra[3] = Some(field_or(res, 6, 0.0));
        }
        if config.extra_78 {
            extra[4] = Some(field_or(res, 7, 0.0));
            extra[5] = Some(field_or(res, 0, 0.0));
        }
    } else {
        if chan_mode && res.len() >= 5 {
            extra[0] = Some(field_or(res, 3, 0.0));
            extra[1] = Some(field_or(res, 4, 0.0));
        } else {
            extra[0] = Some(-1.0);
            extra[1] = Some(-1.0);
        }
        // Python reads fields 3 and 4 here, not 5 and 6. This matches that.
        if config.extra_56 {
            extra[2] = Some(field_or(res, 3, 0.0));
            extra[3] = Some(field_or(res, 4, 0.0));
        } else {
            extra[2] = Some(-1.0);
            extra[3] = Some(-1.0);
        }
        if config.extra_78 {
            extra[4] = Some(field_or(res, 5, 0.0));
            extra[5] = Some(field_or(res, 0, 0.0));
        }
    }

    if let Some(at) = config.at_channel {
        // Python's float() here is not guarded: a non-number in the override fails the whole read.
        let ambient = || py_float(res.first()?);
        let any_extra_34_or_56 = config.extra_34 || config.extra_56;
        match at {
            AtChannel::T1 => t1 = ambient()?,
            AtChannel::T2 => t2 = ambient()?,
            AtChannel::T3 if any_extra_34_or_56 => extra[0] = Some(ambient()?),
            AtChannel::T4 if any_extra_34_or_56 => extra[1] = Some(ambient()?),
            AtChannel::T5 if config.extra_34 && config.extra_56 => extra[2] = Some(ambient()?),
            AtChannel::T6 if config.extra_34 && config.extra_56 => extra[3] = Some(ambient()?),
            _ => {}
        }
    }

    if chan_mode {
        // The board appends "F" as the last field when it reports Fahrenheit.
        let len = res.len();
        let marker_is_f = (len == 4 && res[3] == "F") || (len == 6 && res[5] == "F");
        let marker_is_not_f = (len == 4 && res[3] != "F") || (len == 6 && res[5] != "F");
        if marker_is_f && !config.fahrenheit {
            t1 = f_to_c(t1);
            t2 = f_to_c(t2);
            convert_extra(&mut extra, f_to_c);
        } else if marker_is_not_f && config.fahrenheit {
            t1 = c_to_f(t1);
            t2 = c_to_f(t2);
            convert_extra(&mut extra, c_to_f);
        }
    }

    Some(Tc4Temps {
        et: t1,
        bt: t2,
        extra,
    })
}

/// Converts the values that Python converts with the ET/BT readings: `T1`, `T2` and `T6`.
fn convert_extra(extra: &mut [Option<f64>; 6], convert: fn(f64) -> f64) {
    for index in [0, 1, 5] {
        extra[index] = extra[index].map(convert);
    }
}

/// An ArduinoTC4 board reached through a [`Transport`].
pub struct Tc4Device {
    transport: Box<dyn Transport>,
    config: Tc4Config,
    initialized: bool,
}

impl Tc4Device {
    pub fn new(transport: Box<dyn Transport>, config: Tc4Config) -> Self {
        Self {
            transport,
            config,
            initialized: false,
        }
    }

    pub fn config(&self) -> &Tc4Config {
        &self.config
    }

    /// Replaces the configuration. The next read sends CHAN, UNITS and FILT again, as Python does
    /// when the settings change (`ArduinoIsInitialized = 0`).
    pub fn set_config(&mut self, config: Tc4Config) {
        self.config = config;
        self.initialized = false;
    }

    /// The single-channel path (Python `ARDUINOTC4temperature(chan=...)`). It sends `CHAN;<chan>`
    /// and does not send UNITS or FILT. Returns `None` when the board rejects the channel list.
    pub fn read_with_channels(&mut self, chan: &str) -> Result<Option<Tc4Temps>, TransportError> {
        ensure_open(&mut *self.transport)?;
        self.initialized = true;
        let reply = self.reply_to(&format!("CHAN;{chan}\n"))?;
        if !reply.is_empty() && !reply.starts_with('#') {
            return Ok(None);
        }
        let res = self.read_values()?;
        Ok(decode_read(&res, &self.config, true))
    }

    /// Writes one command and returns its reply line without the `\r\n`.
    fn reply_to(&mut self, command: &str) -> Result<String, TransportError> {
        // Python clears both buffers before CHAN, UNITS and FILT.
        reset_buffers(&mut *self.transport)?;
        self.transport.write_all(command.as_bytes())?;
        let line = read_until(&mut *self.transport, b"\n")?;
        Ok(drop_last2(&String::from_utf8_lossy(&line)).to_owned())
    }

    /// Sends `READ` and splits the reply.
    fn read_values(&mut self) -> Result<Vec<String>, TransportError> {
        // Python clears both buffers before READ.
        reset_buffers(&mut *self.transport)?;
        self.transport.write_all(b"READ\n")?;
        let line = read_until(&mut *self.transport, b"\n")?;
        Ok(split_response(&line))
    }

    /// Sends CHAN, then UNITS and FILT when CHAN is accepted. Returns `false` where Python raises.
    fn initialize(&mut self) -> Result<bool, TransportError> {
        let command = chan_command(&self.config);
        let reply = self.reply_to(&command)?;
        if !reply.is_empty() && !reply.starts_with('#') {
            return Ok(false);
        }
        if reply.starts_with('#') {
            let command = unit_command(&self.config);
            let reply = self.reply_to(&command)?;
            if !reply.is_empty() && !reply.starts_with('#') {
                return Ok(false);
            }
            let command = filter_command(&self.config);
            let reply = self.reply_to(&command)?;
            if !reply.is_empty() && !reply.starts_with('#') {
                return Ok(false);
            }
            self.initialized = true;
        }
        Ok(true)
    }

    fn measure(&mut self) -> Result<Option<Tc4Temps>, TransportError> {
        if !self.initialized && !self.initialize()? {
            return Ok(None);
        }
        let res = self.read_values()?;
        Ok(decode_read(&res, &self.config, false))
    }

    fn sample(&self, temps: Option<Tc4Temps>) -> Sample {
        let config = &self.config;
        let empty = ChannelPair::default();
        let Some(t) = temps else {
            return Sample {
                time: None,
                et: None,
                bt: None,
                extra: vec![empty, empty, empty],
            };
        };
        // Python returns (time, T2, T1) for +ArduinoTC4 34, so the ET slot holds T2 and the BT slot holds T1.
        let pair = |first: usize, second: usize| ChannelPair {
            first: t.extra[first].and_then(from_error_value),
            second: t.extra[second].and_then(from_error_value),
        };
        Sample {
            time: None,
            et: from_error_value(t.et),
            bt: from_error_value(t.bt),
            extra: vec![
                if config.extra_34 { pair(1, 0) } else { empty },
                if config.extra_56 { pair(3, 2) } else { empty },
                if config.extra_78 { pair(5, 4) } else { empty },
            ],
        }
    }
}

impl Device for Tc4Device {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        self.initialized = false;
        Ok(())
    }

    /// Returns ET and BT, plus the extra pairs in the order `[+34, +56, +78]`. Each pair is
    /// `(ET slot, BT slot)`, the same convention as Python's `(time, ET, BT)` tuples. Pairs for
    /// extras that are not configured stay empty.
    fn read(&mut self) -> Result<Sample, DeviceError> {
        ensure_open(&mut *self.transport)?;
        let temps = self.measure()?;
        Ok(self.sample(temps))
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.transport.close()?;
        self.initialized = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::ScriptedPort;

    fn res(fields: &[&str]) -> Vec<String> {
        fields.iter().map(|s| (*s).to_owned()).collect()
    }

    fn default_device(port: &ScriptedPort) -> Tc4Device {
        Tc4Device::new(Box::new(port.clone()), Tc4Config::default())
    }

    #[test]
    fn default_config_matches_python_serialport_init() {
        // test_comm.py::test_serialport_arduino_initialization
        let config = Tc4Config::default();
        assert_eq!(config.et_channel, Some(1));
        assert_eq!(config.bt_channel, Some(2));
        assert_eq!(config.at_channel, None);
        assert_eq!(config.filters, [70, 70, 70, 70]);
    }

    #[test]
    fn chan_command_default_is_two_channels_and_two_zeros() {
        assert_eq!(chan_command(&Tc4Config::default()), "CHAN;1200\n");
    }

    #[test]
    fn chan_command_without_et_uses_zero() {
        let config = Tc4Config {
            et_channel: None,
            ..Tc4Config::default()
        };
        assert_eq!(chan_command(&config), "CHAN;0200\n");
    }

    #[test]
    fn chan_command_with_34_reads_the_two_free_channels() {
        let config = Tc4Config {
            extra_34: true,
            ..Tc4Config::default()
        };
        assert_eq!(chan_command(&config), "CHAN;1234\n");
        let config = Tc4Config {
            et_channel: Some(3),
            bt_channel: Some(4),
            extra_34: true,
            ..Tc4Config::default()
        };
        assert_eq!(chan_command(&config), "CHAN;3412\n");
        let config = Tc4Config {
            et_channel: Some(2),
            bt_channel: Some(1),
            extra_34: true,
            ..Tc4Config::default()
        };
        assert_eq!(chan_command(&config), "CHAN;2134\n");
    }

    #[test]
    fn unit_and_filter_commands() {
        let mut config = Tc4Config::default();
        assert_eq!(unit_command(&config), "UNITS;C\n");
        config.fahrenheit = true;
        assert_eq!(unit_command(&config), "UNITS;F\n");
        assert_eq!(filter_command(&config), "FILT;70,70,70,70\n");
        config.filters = [5, 10, 20, 0];
        assert_eq!(filter_command(&config), "FILT;5,10,20,0\n");
    }

    #[test]
    fn split_response_drops_crlf_and_fills_empty_fields() {
        assert_eq!(
            split_response(b"25.1,150.2,200.3\r\n"),
            res(&["25.1", "150.2", "200.3"])
        );
        assert_eq!(
            split_response(b"25.1,,200\r\n"),
            res(&["25.1", "-1", "200"])
        );
        assert_eq!(split_response(b"\r\n"), res(&["-1"]));
    }

    #[test]
    fn decode_basic_read_maps_et_and_bt() {
        let t = decode_read(
            &res(&["25.1", "150.2", "200.3"]),
            &Tc4Config::default(),
            false,
        )
        .unwrap();
        assert_eq!(t.et, 150.2);
        assert_eq!(t.bt, 200.3);
        // Python sets extraArduinoT1..T4 to -1 when no extra device is present; T5 and T6 are untouched.
        assert_eq!(
            t.extra,
            [Some(-1.0), Some(-1.0), Some(-1.0), Some(-1.0), None, None]
        );
    }

    #[test]
    fn decode_unused_et_channel_is_sentinel() {
        let config = Tc4Config {
            et_channel: None,
            ..Tc4Config::default()
        };
        let t = decode_read(&res(&["25", "150", "200"]), &config, false).unwrap();
        assert_eq!(t.et, -1.0);
        assert_eq!(t.bt, 200.0);
    }

    #[test]
    fn decode_missing_or_bad_field_is_sentinel() {
        let t = decode_read(&res(&["25", "150"]), &Tc4Config::default(), false).unwrap();
        assert_eq!(t.bt, -1.0);
        let t = decode_read(&res(&["25", "abc", "200"]), &Tc4Config::default(), false).unwrap();
        assert_eq!(t.et, -1.0);
    }

    #[test]
    fn decode_34_extra_pairs_use_fields_3_and_4() {
        let config = Tc4Config {
            extra_34: true,
            ..Tc4Config::default()
        };
        let t = decode_read(&res(&["20", "150", "200", "300", "310"]), &config, false).unwrap();
        assert_eq!(t.extra[0], Some(300.0));
        assert_eq!(t.extra[1], Some(310.0));
        assert_eq!(t.extra[2], None);
    }

    #[test]
    fn decode_all_extras_reads_fields_5_to_7_and_ambient() {
        let config = Tc4Config {
            extra_34: true,
            extra_56: true,
            extra_78: true,
            ..Tc4Config::default()
        };
        let fields = res(&["20", "150", "200", "300", "310", "400", "410", "500"]);
        let t = decode_read(&fields, &config, false).unwrap();
        assert_eq!(
            t.extra,
            [
                Some(300.0),
                Some(310.0),
                Some(400.0),
                Some(410.0),
                Some(500.0),
                Some(20.0)
            ]
        );
    }

    #[test]
    fn decode_56_without_34_uses_fields_3_and_4_as_python_does() {
        let config = Tc4Config {
            extra_56: true,
            ..Tc4Config::default()
        };
        let t = decode_read(&res(&["20", "150", "200", "300", "310"]), &config, false).unwrap();
        assert_eq!(t.extra[0], Some(-1.0));
        assert_eq!(t.extra[2], Some(300.0));
        assert_eq!(t.extra[3], Some(310.0));
        assert_eq!(t.extra[4], None);
    }

    #[test]
    fn chan_mode_with_short_reply_sets_extras_to_sentinel() {
        let config = Tc4Config {
            extra_34: true,
            ..Tc4Config::default()
        };
        let t = decode_read(&res(&["20", "150", "200"]), &config, true).unwrap();
        assert_eq!(t.extra[0], Some(-1.0));
        assert_eq!(t.extra[1], Some(-1.0));
    }

    #[test]
    fn chan_mode_long_reply_reads_channels_3_and_4() {
        let t = decode_read(
            &res(&["a", "1", "2", "3", "4"]),
            &Tc4Config::default(),
            true,
        )
        .unwrap();
        assert_eq!(t.extra[0], Some(3.0));
        assert_eq!(t.extra[1], Some(4.0));
        assert_eq!(t.extra[2], Some(-1.0));
    }

    #[test]
    fn ambient_override_replaces_et() {
        let config = Tc4Config {
            at_channel: Some(AtChannel::T1),
            ..Tc4Config::default()
        };
        let t = decode_read(&res(&["99", "150", "200"]), &config, false).unwrap();
        assert_eq!(t.et, 99.0);
        assert_eq!(t.bt, 200.0);
    }

    #[test]
    fn ambient_override_t3_targets_extra_slot_only_with_extras() {
        let config = Tc4Config {
            at_channel: Some(AtChannel::T3),
            ..Tc4Config::default()
        };
        // Without an extra device the override does nothing, so a non-number is not an error.
        let t = decode_read(&res(&["x", "150", "200"]), &config, false).unwrap();
        assert_eq!(t.extra[0], Some(-1.0));

        let config = Tc4Config {
            at_channel: Some(AtChannel::T3),
            extra_34: true,
            ..Tc4Config::default()
        };
        let t = decode_read(&res(&["42", "150", "200", "1", "2"]), &config, false).unwrap();
        assert_eq!(t.extra[0], Some(42.0));
    }

    #[test]
    fn ambient_override_with_non_number_fails_the_read() {
        let config = Tc4Config {
            at_channel: Some(AtChannel::T2),
            ..Tc4Config::default()
        };
        assert_eq!(
            decode_read(&res(&["x", "150", "200"]), &config, false),
            None
        );
    }

    #[test]
    fn chan_mode_converts_fahrenheit_marker_to_celsius() {
        // 212 F is 100 C; the trailing "F" marks Fahrenheit data.
        let t = decode_read(&res(&["a", "212", "212", "F"]), &Tc4Config::default(), true).unwrap();
        assert!((t.et - 100.0).abs() < 1e-9);
        assert!((t.bt - 100.0).abs() < 1e-9);
    }

    #[test]
    fn chan_mode_converts_celsius_to_fahrenheit_when_logging_f() {
        let config = Tc4Config {
            fahrenheit: true,
            ..Tc4Config::default()
        };
        let t = decode_read(&res(&["a", "100", "0", "C"]), &config, true).unwrap();
        assert!((t.et - 212.0).abs() < 1e-9);
        assert!((t.bt - 32.0).abs() < 1e-9);
    }

    #[test]
    fn chan_mode_keeps_sentinel_through_conversion() {
        let config = Tc4Config {
            et_channel: None,
            ..Tc4Config::default()
        };
        let t = decode_read(&res(&["a", "1", "2", "F"]), &config, true).unwrap();
        assert_eq!(t.et, -1.0);
    }

    #[test]
    fn initialisation_sequence_then_read() {
        let port = ScriptedPort::new()
            .expect(b"CHAN;1200\n", Some(b"#\r\n"))
            .expect(b"UNITS;C\n", Some(b"#\r\n"))
            .expect(b"FILT;70,70,70,70\n", Some(b"#\r\n"))
            .expect(b"READ\n", Some(b"25.1,150.2,200.3\r\n"));
        let mut dev = default_device(&port);
        dev.connect().unwrap();
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(150.2));
        assert_eq!(s.bt, Some(200.3));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn second_read_only_sends_read() {
        let port = ScriptedPort::new()
            .expect(b"CHAN;1200\n", Some(b"#\r\n"))
            .expect(b"UNITS;C\n", Some(b"#\r\n"))
            .expect(b"FILT;70,70,70,70\n", Some(b"#\r\n"))
            .expect(b"READ\n", Some(b"25.1,150.2,200.3\r\n"))
            .expect(b"READ\n", Some(b"25.1,151.0,201.0\r\n"));
        let mut dev = default_device(&port);
        dev.connect().unwrap();
        dev.read().unwrap();
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(151.0));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn rejected_channels_skip_read_and_return_sentinels() {
        let port = ScriptedPort::new().expect(b"CHAN;1200\n", Some(b"ERR\r\n"));
        let mut dev = default_device(&port);
        dev.connect().unwrap();
        let s = dev.read().unwrap();
        assert_eq!((s.et, s.bt), (None, None));
        assert_eq!(port.written(), vec![b"CHAN;1200\n".to_vec()]);
    }

    #[test]
    fn silent_channel_reply_still_sends_read_without_units_or_filters() {
        // Python sets ArduinoIsInitialized only after UNITS and FILT succeed. A silent CHAN reply
        // therefore leaves the board uninitialised, and the next read sends CHAN again.
        let port = ScriptedPort::new()
            .expect(b"CHAN;1200\n", None)
            .expect(b"READ\n", Some(b"25.1,150.2,200.3\r\n"))
            .expect(b"CHAN;1200\n", None)
            .expect(b"READ\n", Some(b"25.1,150.2,200.3\r\n"));
        let mut dev = default_device(&port);
        dev.connect().unwrap();
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(150.2));
        dev.read().unwrap();
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn full_extras_sample_pairs_are_et_slot_then_bt_slot() {
        let config = Tc4Config {
            extra_34: true,
            extra_56: true,
            extra_78: true,
            ..Tc4Config::default()
        };
        let port = ScriptedPort::new()
            .expect(b"CHAN;1234\n", Some(b"#\r\n"))
            .expect(b"UNITS;C\n", Some(b"#\r\n"))
            .expect(b"FILT;70,70,70,70\n", Some(b"#\r\n"))
            .expect(b"READ\n", Some(b"20,150,200,300,310,400,410,500\r\n"));
        let mut dev = Tc4Device::new(Box::new(port), config);
        dev.connect().unwrap();
        let s = dev.read().unwrap();
        assert_eq!(s.extra.len(), 3);
        assert_eq!(
            s.extra[0],
            ChannelPair {
                first: Some(310.0),
                second: Some(300.0)
            }
        );
        assert_eq!(
            s.extra[1],
            ChannelPair {
                first: Some(410.0),
                second: Some(400.0)
            }
        );
        assert_eq!(
            s.extra[2],
            ChannelPair {
                first: Some(20.0),
                second: Some(500.0)
            }
        );
    }

    #[test]
    fn unconfigured_extras_are_empty_pairs() {
        let port = ScriptedPort::new()
            .expect(b"CHAN;1200\n", Some(b"#\r\n"))
            .expect(b"UNITS;C\n", Some(b"#\r\n"))
            .expect(b"FILT;70,70,70,70\n", Some(b"#\r\n"))
            .expect(b"READ\n", Some(b"25,150,200\r\n"));
        let mut dev = default_device(&port);
        dev.connect().unwrap();
        let s = dev.read().unwrap();
        assert!(s.extra.iter().all(|p| *p == ChannelPair::default()));
    }

    #[test]
    fn set_config_forces_reinitialisation() {
        let port = ScriptedPort::new()
            .expect(b"CHAN;1200\n", Some(b"#\r\n"))
            .expect(b"UNITS;C\n", Some(b"#\r\n"))
            .expect(b"FILT;70,70,70,70\n", Some(b"#\r\n"))
            .expect(b"READ\n", Some(b"25,150,200\r\n"))
            .expect(b"CHAN;1200\n", Some(b"#\r\n"))
            .expect(b"UNITS;F\n", Some(b"#\r\n"))
            .expect(b"FILT;70,70,70,70\n", Some(b"#\r\n"))
            .expect(b"READ\n", Some(b"25,150,200\r\n"));
        let mut dev = default_device(&port);
        dev.connect().unwrap();
        dev.read().unwrap();
        dev.set_config(Tc4Config {
            fahrenheit: true,
            ..Tc4Config::default()
        });
        dev.read().unwrap();
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn read_with_channels_sends_only_chan_then_read() {
        let port = ScriptedPort::new()
            .expect(b"CHAN;12\n", Some(b"#\r\n"))
            .expect(b"READ\n", Some(b"25,150,200\r\n"));
        let mut dev = default_device(&port);
        dev.connect().unwrap();
        let t = dev.read_with_channels("12").unwrap().unwrap();
        assert_eq!(t.et, 150.0);
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn unexpected_request_is_a_transport_error() {
        // No scripted expectation: the first write is refused and the read reports it.
        let port = ScriptedPort::new();
        let mut dev = default_device(&port);
        assert!(dev.read().is_err());
    }

    #[test]
    fn read_opens_a_closed_port_like_python_openport() {
        let port = ScriptedPort::new()
            .expect(b"CHAN;1200\n", Some(b"#\r\n"))
            .expect(b"UNITS;C\n", Some(b"#\r\n"))
            .expect(b"FILT;70,70,70,70\n", Some(b"#\r\n"))
            .expect(b"READ\n", Some(b"25,150,200\r\n"));
        let mut dev = default_device(&port);
        // No connect() call: the read opens the port.
        assert_eq!(dev.read().unwrap().et, Some(150.0));
    }
}

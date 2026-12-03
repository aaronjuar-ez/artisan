//! Fuji PXG4, PXR and PXF PID controllers. Port of `FujiPID` in `pid_control.py` and of
//! `sendFUJIcommand`, `fujitemperature` and `piddutycycle` in `comm.py`.
//!
//! Request frame (binary, Modbus-like):
//!
//! ```text
//! station | function | register-1 | [00 if count < 257] | count | CRC-16 low | CRC-16 high
//! ```
//!
//! Each number is written as minimal big-endian bytes (Python `dec2HexRaw`). The CRC is CRC-16/MODBUS
//! over the bytes before it, sent low byte first. Function 4 reads a word (reply is 7 bytes: station,
//! function, byte count, value hi, value lo, CRC). Function 6 writes a word (the controller echoes the
//! 8-byte request when it accepts the write).
//!
//! Values are tenths of a unit: a reply word of `843` is 84.3. The duty-cycle word is in hundredths
//! of a percent, offset so that `65236..=65535` is -3% to 0% and `0..=10300` is 0% to 103%.
//!
//! Background `SETRS` commands (ramp/soak segments) are in [`crate::fuji_rampsoak`]; the device
//! sends them with [`FujiDevice::replay_setrs`].
//!
//! Only the serial path is ported. Python's Modbus-RTU alternative (`useModbusPort`) is left to the
//! Modbus crate.

use std::time::Duration;

use artisan_devices::framing::crc16_modbus;
use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{Device, DeviceError, Sample};

use crate::fuji_rampsoak::{self, RampSoakCache, SetRs, Step};
use crate::io::{be16, ensure_open, read_up_to, reset_buffers};

/// Python `qmc.device == 0`, the Fuji PID. The registry has no name for this id (0 is its section
/// header), so this crate's constant is the only definition.
pub const DEVICE_ID: u16 = 0;

/// Pause after each command, so Fujis get at least 35 ms between readings (Python `sleep(0.035)`).
pub const DEFAULT_GAP: Duration = Duration::from_millis(35);

/// Pause between the SV, ramp and soak writes of one segment (Python `libtime.sleep(0.11)`, "important
/// time between writings"). Python does not pause after the last of the three.
pub const DEFAULT_WRITE_PAUSE: Duration = Duration::from_millis(110);

/// The message Python adds when a segment's writes do not all get an 8-byte reply.
pub const SEGMENT_NOT_WRITTEN: &str = "Segment values could not be written into PID";

/// The message Python adds when the ramp/soak switch-on does not echo its request.
pub const RAMP_SOAK_NOT_CHANGED: &str = "RampSoak could not be changed";

/// Python's default control PID: `controlETpid = [0, 1]`, a PXG4 at unit 1.
pub const DEFAULT_CONTROL: PidUnit = PidUnit {
    model: PidModel::Pxg4,
    station: 1,
};

/// Python's default BT PID: `readBTpid = [1, 2]`, a PXR at unit 2.
pub const DEFAULT_BT: PidUnit = PidUnit {
    model: PidModel::Pxr,
    station: 2,
};

/// The three controller models Artisan drives over serial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PidModel {
    /// PXG4 (Python `controlETpid[0] == 0`).
    Pxg4,
    /// PXR (Python `1`). Its SV write goes to register 41003 whatever the selected SV.
    Pxr,
    /// PXF (Python `4`). Same register map as the PXG4, offset by +1000.
    Pxf,
}

/// A controller on the line: its model and its station number (Python `controlETpid[1]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PidUnit {
    pub model: PidModel,
    pub station: u8,
}

impl PidModel {
    /// Process value register (`pv?`).
    fn pv_register(self) -> u32 {
        match self {
            PidModel::Pxg4 | PidModel::Pxr => 31001,
            PidModel::Pxf => 32001,
        }
    }

    /// Current SV readback register (`sv?`).
    fn sv_readback_register(self) -> u32 {
        match self {
            PidModel::Pxg4 | PidModel::Pxr => 31002,
            PidModel::Pxf => 32002,
        }
    }

    /// Duty-cycle register (`mv1`).
    fn duty_register(self) -> u32 {
        match self {
            PidModel::Pxg4 => 31042,
            PidModel::Pxr => 31004,
            PidModel::Pxf => 32042,
        }
    }

    /// SV write register. PXG4 and PXF write the selected SV (`sv1` at 41241, +10 for each further
    /// SV); PXR writes `sv0` at 41003.
    fn sv_write_register(self, selected_sv: u8) -> u32 {
        match self {
            PidModel::Pxg4 => 41241 + 10 * (u32::from(selected_sv) - 1),
            PidModel::Pxf => 42241 + 10 * (u32::from(selected_sv) - 1),
            PidModel::Pxr => 41003,
        }
    }
}

/// Python `dec2HexRaw`: the minimal big-endian bytes of `n`, with `0` as one zero byte.
fn dec2hex_raw(n: u32) -> Vec<u8> {
    let bytes = n.to_be_bytes();
    let first = bytes.iter().position(|&b| b != 0).unwrap_or(3);
    bytes[first..].to_vec()
}

/// Builds a request frame (Python `message2send`). `memory` is the Fuji register number, such as
/// 31001, and the frame uses `memory % 10000 - 1`. `count` is the number of words to read or the
/// value to write.
///
/// Returns `None` when `memory % 10000` is 0, because Python would loop forever on the negative
/// address. The CRC always has two bytes. Python drops the CRC's low byte when it is zero and sends
/// one byte, which the controller rejects.
pub fn message2send(station: u8, function: u8, memory: u32, count: u32) -> Option<Vec<u8>> {
    let address = (memory % 10_000).checked_sub(1)?;
    let mut frame = Vec::with_capacity(8);
    frame.extend(dec2hex_raw(u32::from(station)));
    frame.extend(dec2hex_raw(u32::from(function)));
    frame.extend(dec2hex_raw(address));
    if count < 257 {
        frame.push(0);
    }
    frame.extend(dec2hex_raw(count));
    let crc = crc16_modbus(&frame);
    frame.push((crc & 0xFF) as u8);
    frame.push((crc >> 8) as u8);
    Some(frame)
}

/// Checks a reply (Python `sendFUJIcommand`). Returns `None` for a reply that is empty, too short,
/// or has a bad CRC. An exception reply (function byte `0x80`) is returned as-is, so the caller
/// sees a wrong length.
fn verified(reply: Vec<u8>) -> Option<Vec<u8>> {
    if reply.len() < 2 {
        return None;
    }
    if reply[1] == 0x80 {
        return Some(reply);
    }
    if reply.len() < 3 {
        return None;
    }
    let n = reply.len();
    // Python hex2int(r[-1], r[-2]): the CRC arrives low byte first.
    let received = be16(reply[n - 1], reply[n - 2]);
    (crc16_modbus(&reply[..n - 2]) == received).then_some(reply)
}

/// Decodes a 7-byte read reply to its word, or `None` when the length is wrong.
pub fn decode_word(reply: &[u8]) -> Option<u16> {
    (reply.len() == 7).then(|| be16(reply[3], reply[4]))
}

/// Decodes the duty-cycle word (Python `readdutycycle`): `None` for out-of-range values.
pub fn decode_duty(word: u16) -> Option<f64> {
    if word >= 65_236 {
        // -3% to 0%: reported as 0%.
        Some(0.0)
    } else if word <= 10_300 {
        Some(f64::from(word) / 100.0)
    } else {
        None
    }
}

/// A Fuji PID reached through a [`Transport`]. Reads ET from the control unit, BT from an optional
/// second Fuji on the same line, and the duty cycle.
pub struct FujiDevice {
    transport: Box<dyn Transport>,
    control: PidUnit,
    bt: Option<PidUnit>,
    selected_sv: u8,
    gap: Duration,
    write_pause: Duration,
    duty: Option<f64>,
    sv_read: Option<f64>,
    rampsoak: RampSoakCache,
}

impl FujiDevice {
    /// A device that reads ET from `control`, with no BT source. SV 1 is selected, as in Python.
    pub fn new(transport: Box<dyn Transport>, control: PidUnit) -> Self {
        Self {
            transport,
            control,
            bt: None,
            selected_sv: 1,
            gap: DEFAULT_GAP,
            write_pause: DEFAULT_WRITE_PAUSE,
            duty: None,
            sv_read: None,
            rampsoak: RampSoakCache::new(control.model),
        }
    }

    /// Reads BT from another Fuji on the same line.
    pub fn with_bt(mut self, bt: PidUnit) -> Self {
        self.bt = Some(bt);
        self
    }

    /// Changes the pause after each command (default 35 ms). Tests use zero.
    pub fn with_gap(mut self, gap: Duration) -> Self {
        self.gap = gap;
        self
    }

    /// Changes the pause between the three writes of a segment (default 110 ms). Tests use zero.
    pub fn with_write_pause(mut self, pause: Duration) -> Self {
        self.write_pause = pause;
        self
    }

    /// Selects the SV that [`FujiDevice::set_sv`] writes to, from 1 to 7 (Python `selectsv`).
    /// Values outside that range are ignored.
    pub fn select_sv(&mut self, n: u8) {
        if (1..=7).contains(&n) {
            self.selected_sv = n;
        }
    }

    /// The last valid duty cycle, in percent.
    pub fn duty(&self) -> Option<f64> {
        self.duty
    }

    /// The SV read during the last `read`.
    pub fn sv_read(&self) -> Option<f64> {
        self.sv_read
    }

    /// Sends one request and returns the bytes that came back, without checking them (Python
    /// `sendFUJIcommand`). The caller decides what a reply means.
    fn raw_exchange(&mut self, request: &[u8], expect: usize) -> Result<Vec<u8>, TransportError> {
        ensure_open(&mut *self.transport)?;
        reset_buffers(&mut *self.transport)?;
        self.transport.write_all(request)?;
        let reply = read_up_to(&mut *self.transport, expect)?;
        if !self.gap.is_zero() {
            std::thread::sleep(self.gap);
        }
        Ok(reply)
    }

    /// Sends one request and returns the verified reply, or `None` if it failed.
    fn exchange(
        &mut self,
        request: &[u8],
        expect: usize,
    ) -> Result<Option<Vec<u8>>, TransportError> {
        Ok(verified(self.raw_exchange(request, expect)?))
    }

    /// Python `readoneword`: a word read, or `None` on any failure.
    fn read_word(&mut self, station: u8, register: u32) -> Result<Option<u16>, TransportError> {
        let Some(request) = message2send(station, 4, register, 1) else {
            return Ok(None);
        };
        Ok(self
            .exchange(&request, 7)?
            .and_then(|reply| decode_word(&reply)))
    }

    /// Process value of `unit`, in the controller's unit (tenths already applied).
    pub fn read_pv(&mut self, unit: PidUnit) -> Result<Option<f64>, TransportError> {
        let word = self.read_word(unit.station, unit.model.pv_register())?;
        Ok(word.map(|w| f64::from(w) / 10.0))
    }

    /// Current SV of `unit`. The readback is the value on the display, which changes during ramp-soak.
    pub fn read_sv(&mut self, unit: PidUnit) -> Result<Option<f64>, TransportError> {
        let word = self.read_word(unit.station, unit.model.sv_readback_register())?;
        Ok(word.map(|w| f64::from(w) / 10.0))
    }

    /// Duty cycle of `unit`, in percent.
    pub fn read_duty(&mut self, unit: PidUnit) -> Result<Option<f64>, TransportError> {
        let word = self.read_word(unit.station, unit.model.duty_register())?;
        Ok(word.and_then(decode_duty))
    }

    /// Writes a background `SETRS` command to the control unit (Python `replaysetrs`).
    ///
    /// The plan comes from [`fuji_rampsoak::plan`], against this device's segment cache. The steps
    /// are then sent in order: each changed segment's SV, ramp and soak (with a pause after the
    /// first two), then ramp/soak on. A failed segment write or a switch-on without an echo is
    /// reported after the rest has run, as in Python. A planning error stops after the writes
    /// before it, so ramp/soak is not switched on.
    ///
    /// `Err` holds every problem, joined by `"; "`. A transport failure stops at once.
    pub fn replay_setrs(&mut self, command: &SetRs) -> Result<(), String> {
        let plan = fuji_rampsoak::plan(&mut self.rampsoak, self.control.station, command);
        let mut problems = Vec::new();
        for step in &plan.steps {
            match step {
                Step::Segment { frames, .. } => {
                    let mut written = true;
                    for (i, frame) in frames.iter().enumerate() {
                        let reply = self.raw_exchange(frame, 8).map_err(|e| e.to_string())?;
                        // Python checks the length only, not the echo.
                        written &= reply.len() == 8;
                        if i < 2 && !self.write_pause.is_zero() {
                            std::thread::sleep(self.write_pause);
                        }
                    }
                    if !written {
                        problems.push(SEGMENT_NOT_WRITTEN.to_owned());
                    }
                }
                Step::RampSoakOn(frame) => {
                    let reply = self.raw_exchange(frame, 8).map_err(|e| e.to_string())?;
                    if reply != *frame {
                        problems.push(RAMP_SOAK_NOT_CHANGED.to_owned());
                    }
                }
            }
        }
        if let Some(error) = plan.error {
            problems.push(error.to_string());
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }

    /// Writes an SV to the control unit (Python `setsv`). Succeeds when the controller echoes the
    /// request, and then records the value as the device's current SV.
    ///
    /// The value is sent as `int(value * 10)`, clamped to 0..=65535.
    pub fn set_sv(&mut self, value: f64) -> Result<bool, TransportError> {
        let register = self.control.model.sv_write_register(self.selected_sv);
        let count = (value * 10.0).trunc().clamp(0.0, f64::from(u16::MAX)) as u32;
        let Some(request) = message2send(self.control.station, 6, register, count) else {
            return Ok(false);
        };
        let echoed = self.exchange(&request, 8)?.as_deref() == Some(request.as_slice());
        Ok(echoed)
    }
}

impl Device for FujiDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    /// Reads, in Python's order: SV, ET, BT, then duty. A failed value is `None`, and the duty keeps
    /// its last good value (Python `if dc != -1`).
    fn read(&mut self) -> Result<Sample, DeviceError> {
        self.sv_read = self.read_sv(self.control)?;
        let et = self.read_pv(self.control)?;
        let bt = match self.bt {
            Some(unit) => self.read_pv(unit)?,
            None => None,
        };
        if let Some(duty) = self.read_duty(self.control)? {
            self.duty = Some(duty.clamp(0.0, 100.0));
        }
        Ok(Sample {
            time: None,
            et,
            bt,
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

    /// A complete reply: the payload followed by its CRC, low byte first.
    fn framed(payload: &[u8]) -> Vec<u8> {
        let crc = crc16_modbus(payload);
        let mut out = payload.to_vec();
        out.push((crc & 0xFF) as u8);
        out.push((crc >> 8) as u8);
        out
    }

    fn hex(bytes: &[u8]) -> String {
        bytes
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn unit(model: PidModel) -> PidUnit {
        PidUnit { model, station: 1 }
    }

    fn device(port: &ScriptedPort, control: PidUnit) -> FujiDevice {
        FujiDevice::new(Box::new(port.clone()), control)
            .with_gap(Duration::ZERO)
            .with_write_pause(Duration::ZERO)
    }

    // Golden vectors generated by running the Python `FujiPID.message2send` (see report).

    #[test]
    fn defaults_match_python_serialport_init() {
        // test_comm.py::test_serialport_pid_initialization
        assert_eq!(
            DEFAULT_CONTROL,
            PidUnit {
                model: PidModel::Pxg4,
                station: 1
            }
        );
        assert_eq!(
            DEFAULT_BT,
            PidUnit {
                model: PidModel::Pxr,
                station: 2
            }
        );
    }

    #[test]
    fn pv_read_frame_matches_python() {
        let f = message2send(1, 4, 31001, 1).unwrap();
        assert_eq!(hex(&f), "01 04 03 e8 00 01 b1 ba");
    }

    #[test]
    fn sv_readback_frame_matches_python() {
        assert_eq!(
            hex(&message2send(1, 4, 31002, 1).unwrap()),
            "01 04 03 e9 00 01 e0 7a"
        );
    }

    #[test]
    fn duty_frame_matches_python() {
        assert_eq!(
            hex(&message2send(1, 4, 31042, 1).unwrap()),
            "01 04 04 11 00 01 60 ff"
        );
    }

    #[test]
    fn pxr_and_pxf_frames_match_python() {
        assert_eq!(
            hex(&message2send(2, 4, 31001, 1).unwrap()),
            "02 04 03 e8 00 01 b1 89"
        );
        assert_eq!(
            hex(&message2send(1, 4, 32001, 1).unwrap()),
            "01 04 07 d0 00 01 31 47"
        );
    }

    #[test]
    fn write_frame_matches_python_for_pxr_sv0() {
        // PXR SV0 (41003) = 157.5 -> 1575 on station 3.
        assert_eq!(
            hex(&message2send(3, 6, 41003, 1575).unwrap()),
            "03 06 03 ea 06 27 ea 22"
        );
    }

    #[test]
    fn count_zero_and_256_follow_python_padding() {
        assert_eq!(
            hex(&message2send(1, 4, 31001, 0).unwrap()),
            "01 04 03 e8 00 00 70 7a"
        );
        // 256 is below 257, so Python pads; 256 itself is the two bytes 01 00.
        assert_eq!(
            hex(&message2send(1, 4, 31001, 0x100).unwrap()),
            "01 04 03 e8 00 01 00 7a 74"
        );
    }

    #[test]
    fn memory_numbers_use_the_last_four_digits() {
        // Python: divmod(memory, 10000)[1] - 1. PXF register 32001 has the same low digits as 2001.
        assert_eq!(message2send(1, 4, 32001, 1), message2send(1, 4, 2001, 1));
    }

    #[test]
    fn zero_register_has_no_frame() {
        assert_eq!(message2send(1, 4, 10_000, 1), None);
    }

    #[test]
    fn crc_is_sent_low_byte_first_and_always_two_bytes() {
        // Some frame CRC has a zero low byte. The Python code would send only one byte. We send both.
        let mut found = None;
        for register in 10_001_u32..20_000 {
            let f = message2send(1, 4, register, 1).unwrap();
            if f[f.len() - 2] == 0 {
                found = Some(f);
                break;
            }
        }
        let f = found.expect("some register gives a CRC with a zero low byte");
        assert_eq!(f.len(), 8);
        let crc = crc16_modbus(&f[..6]);
        assert_eq!(f[6], 0);
        assert_eq!(u16::from(f[7]), crc >> 8);
    }

    #[test]
    fn verified_accepts_good_crc_and_rejects_bad() {
        let good = framed(&[0x01, 0x04, 0x02, 0x03, 0x84]);
        assert_eq!(verified(good.clone()), Some(good.clone()));
        let mut bad = good;
        bad[5] ^= 0xFF;
        assert_eq!(verified(bad), None);
    }

    #[test]
    fn exception_reply_is_returned_but_has_the_wrong_length() {
        let reply = verified(vec![0x01, 0x80, 0x02, 0x00, 0x00]).unwrap();
        assert_eq!(decode_word(&reply), None);
    }

    #[test]
    fn decode_word_and_duty_ranges() {
        assert_eq!(decode_duty(3000), Some(30.0));
        assert_eq!(decode_duty(10_300), Some(103.0));
        assert_eq!(decode_duty(65_236), Some(0.0));
        assert_eq!(decode_duty(65_535), Some(0.0));
        assert_eq!(decode_duty(10_301), None);
        assert_eq!(decode_duty(40_000), None);
        assert_eq!(decode_word(&[1, 4, 2, 0x03, 0x84, 0, 0]), Some(900));
    }

    #[test]
    fn read_pv_scales_by_ten() {
        let port = ScriptedPort::new().expect(
            &message2send(1, 4, 31001, 1).unwrap(),
            Some(&framed(&[0x01, 0x04, 0x02, 0x03, 0x84])),
        );
        let mut dev = device(&port, unit(PidModel::Pxg4));
        assert_eq!(dev.read_pv(unit(PidModel::Pxg4)).unwrap(), Some(90.0));
    }

    #[test]
    fn bad_crc_reply_is_sentinel() {
        let mut reply = framed(&[0x01, 0x04, 0x02, 0x03, 0x84]);
        reply[3] ^= 0x01;
        let port = ScriptedPort::new().expect(&message2send(1, 4, 31001, 1).unwrap(), Some(&reply));
        let mut dev = device(&port, unit(PidModel::Pxg4));
        assert_eq!(dev.read_pv(unit(PidModel::Pxg4)).unwrap(), None);
    }

    #[test]
    fn silent_controller_is_sentinel() {
        let port = ScriptedPort::new().expect(&message2send(1, 4, 31001, 1).unwrap(), None);
        let mut dev = device(&port, unit(PidModel::Pxg4));
        assert_eq!(dev.read_pv(unit(PidModel::Pxg4)).unwrap(), None);
    }

    #[test]
    fn pxf_uses_offset_registers() {
        let port = ScriptedPort::new().expect(
            &message2send(1, 4, 32001, 1).unwrap(),
            Some(&framed(&[0x01, 0x04, 0x02, 0x00, 0xC8])),
        );
        let mut dev = device(&port, unit(PidModel::Pxf));
        assert_eq!(dev.read_pv(unit(PidModel::Pxf)).unwrap(), Some(20.0));
    }

    #[test]
    fn set_sv_writes_selected_sv_and_checks_echo() {
        // PXG4 sv1 at 41241: value 100.0 is sent as 1000.
        let request = message2send(1, 6, 41241, 1000).unwrap();
        let port = ScriptedPort::new().expect(&request, Some(&request));
        let mut dev = device(&port, unit(PidModel::Pxg4));
        assert!(dev.set_sv(100.0).unwrap());
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn set_sv_uses_selected_sv_register() {
        // sv3 is 41261 on the PXG4.
        let request = message2send(1, 6, 41261, 2500).unwrap();
        let port = ScriptedPort::new().expect(&request, Some(&request));
        let mut dev = device(&port, unit(PidModel::Pxg4));
        dev.select_sv(3);
        assert!(dev.set_sv(250.0).unwrap());
    }

    #[test]
    fn select_sv_ignores_out_of_range() {
        // Out-of-range selections are ignored, so the write still goes to SV1 at 41241.
        let request = message2send(1, 6, 41241, 500).unwrap();
        let port = ScriptedPort::new().expect(&request, Some(&request));
        let mut dev = device(&port, unit(PidModel::Pxg4));
        dev.select_sv(0);
        dev.select_sv(8);
        assert!(dev.set_sv(50.0).unwrap());
    }

    #[test]
    fn pxr_writes_sv0_regardless_of_selection() {
        let request = message2send(3, 6, 41003, 1575).unwrap();
        let port = ScriptedPort::new().expect(&request, Some(&request));
        let pxr = PidUnit {
            model: PidModel::Pxr,
            station: 3,
        };
        let mut dev = device(&port, pxr);
        dev.select_sv(5);
        assert!(dev.set_sv(157.5).unwrap());
    }

    #[test]
    fn set_sv_fails_when_reply_is_not_an_echo() {
        let request = message2send(1, 6, 41241, 1000).unwrap();
        let other = framed(&[0x01, 0x06, 0x04, 0xD8, 0x00, 0x00]);
        let port = ScriptedPort::new().expect(&request, Some(&other));
        let mut dev = device(&port, unit(PidModel::Pxg4));
        assert!(!dev.set_sv(100.0).unwrap());
    }

    #[test]
    fn read_sequence_is_sv_pv_bt_duty() {
        let control = PidUnit {
            model: PidModel::Pxg4,
            station: 1,
        };
        let bt = PidUnit {
            model: PidModel::Pxr,
            station: 2,
        };
        let port = ScriptedPort::new()
            .expect(
                &message2send(1, 4, 31002, 1).unwrap(),
                Some(&framed(&[0x01, 0x04, 0x02, 0x03, 0xE8])), // SV 100.0
            )
            .expect(
                &message2send(1, 4, 31001, 1).unwrap(),
                Some(&framed(&[0x01, 0x04, 0x02, 0x03, 0x84])), // ET 90.0
            )
            .expect(
                &message2send(2, 4, 31001, 1).unwrap(),
                Some(&framed(&[0x02, 0x04, 0x02, 0x02, 0x58])), // BT 60.0
            )
            .expect(
                &message2send(1, 4, 31042, 1).unwrap(),
                Some(&framed(&[0x01, 0x04, 0x02, 0x0B, 0xB8])), // duty 30.0
            );
        let mut dev = device(&port, control).with_bt(bt);
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(90.0));
        assert_eq!(s.bt, Some(60.0));
        assert_eq!(dev.sv_read(), Some(100.0));
        assert_eq!(dev.duty(), Some(30.0));
        assert!(s.extra.is_empty());
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn duty_keeps_last_good_value_on_failure() {
        let control = unit(PidModel::Pxg4);
        let port = ScriptedPort::new()
            .expect(
                &message2send(1, 4, 31002, 1).unwrap(),
                Some(&framed(&[0x01, 0x04, 0x02, 0x00, 0x00])),
            )
            .expect(
                &message2send(1, 4, 31001, 1).unwrap(),
                Some(&framed(&[0x01, 0x04, 0x02, 0x00, 0x00])),
            )
            .expect(&message2send(1, 4, 31042, 1).unwrap(), None);
        let mut dev = device(&port, control);
        dev.duty = Some(12.0);
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(0.0));
        assert_eq!(s.bt, None);
        assert_eq!(dev.duty(), Some(12.0));
    }

    #[test]
    fn stale_bytes_are_discarded_before_the_request() {
        // A late reply to an earlier request is queued before this read. The reset clears it, so
        // the reply to this request is the one read.
        let port = ScriptedPort::new().expect(
            &message2send(1, 4, 31001, 1).unwrap(),
            Some(&framed(&[0x01, 0x04, 0x02, 0x03, 0x84])),
        );
        port.push_incoming(&framed(&[0x01, 0x04, 0x02, 0x00, 0x01]));
        let mut dev = device(&port, unit(PidModel::Pxg4));
        assert_eq!(dev.read_pv(unit(PidModel::Pxg4)).unwrap(), Some(90.0));
        assert_eq!(port.input_resets(), 1);
    }
}

#[cfg(test)]
mod rampsoak_tests {
    use super::*;
    use crate::fuji_rampsoak::parse;
    use crate::testing::ScriptedPort;

    fn frame(station: u8, register: u32, count: u32) -> Vec<u8> {
        message2send(station, 6, register, count).unwrap()
    }

    /// A port that echoes every request, as a controller does when it accepts a write.
    fn echoing(frames: &[Vec<u8>]) -> ScriptedPort {
        frames
            .iter()
            .fold(ScriptedPort::new(), |port, f| port.expect(f, Some(f)))
    }

    fn device(port: &ScriptedPort, control: PidUnit) -> FujiDevice {
        FujiDevice::new(Box::new(port.clone()), control)
            .with_gap(Duration::ZERO)
            .with_write_pause(Duration::ZERO)
    }

    fn pxg4_station_1() -> PidUnit {
        PidUnit { model: PidModel::Pxg4, station: 1 }
    }

    #[test]
    fn segment_writes_then_switch_on_go_out_in_python_order() {
        let frames = vec![
            frame(1, 41_581, 2_800), // SV 280.0 * 10
            frame(1, 41_582, 3),     // ramp
            frame(1, 41_583, 0),     // soak
            frame(1, 41_082, 1),     // ramp/soak on
        ];
        let port = echoing(&frames);
        let mut dev = device(&port, pxg4_station_1());
        let cmd = parse("SETRS::280.0::3::0").unwrap();
        assert_eq!(dev.replay_setrs(&cmd), Ok(()));
        assert_eq!(port.written(), frames);
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn a_second_identical_command_only_switches_on() {
        let first = vec![frame(1, 41_581, 2_800), frame(1, 41_582, 3), frame(1, 41_583, 0), frame(1, 41_082, 1)];
        let port = echoing(&first);
        let mut dev = device(&port, pxg4_station_1());
        let cmd = parse("SETRS::280.0::3::0").unwrap();
        dev.replay_setrs(&cmd).unwrap();
        let port2 = echoing(&[frame(1, 41_082, 1)]);
        let mut dev2 = device(&port2, pxg4_station_1());
        dev2.rampsoak = dev.rampsoak.clone();
        assert_eq!(dev2.replay_setrs(&cmd), Ok(()));
        assert_eq!(port2.written(), vec![frame(1, 41_082, 1)]);
    }

    #[test]
    fn a_silent_segment_is_reported_and_the_rest_still_runs() {
        let sv = frame(1, 41_581, 2_800);
        let port = ScriptedPort::new()
            .expect(&sv, None)
            .expect(&frame(1, 41_582, 3), Some(&frame(1, 41_582, 3)))
            .expect(&frame(1, 41_583, 0), Some(&frame(1, 41_583, 0)))
            .expect(&frame(1, 41_082, 1), Some(&frame(1, 41_082, 1)));
        let mut dev = device(&port, pxg4_station_1());
        let cmd = parse("SETRS::280.0::3::0").unwrap();
        assert_eq!(dev.replay_setrs(&cmd), Err(SEGMENT_NOT_WRITTEN.to_owned()));
        assert_eq!(port.remaining(), 0, "ramp and soak and the switch-on were still sent");
    }

    #[test]
    fn a_switch_on_without_an_echo_is_reported() {
        let frames = vec![frame(1, 41_581, 2_800), frame(1, 41_582, 3), frame(1, 41_583, 0)];
        let mut port = echoing(&frames);
        port = port.expect(&frame(1, 41_082, 1), Some(&[1, 6, 0, 0, 0, 0, 0, 0]));
        let mut dev = device(&port, pxg4_station_1());
        let cmd = parse("SETRS::280.0::3::0").unwrap();
        assert_eq!(dev.replay_setrs(&cmd), Err(RAMP_SOAK_NOT_CHANGED.to_owned()));
    }

    #[test]
    fn a_planning_error_keeps_earlier_writes_and_skips_the_switch_on() {
        let frames = vec![frame(1, 41_581, 2_800), frame(1, 41_582, 3), frame(1, 41_583, 0)];
        let port = echoing(&frames);
        let mut dev = device(&port, pxg4_station_1());
        let cmd = parse("SETRS::280.0::3::0::SETRS::300::3").unwrap();
        let err = dev.replay_setrs(&cmd).unwrap_err();
        assert!(err.contains("replaysetrs()"), "{err}");
        assert_eq!(port.written(), frames, "no ramp/soak switch-on after the error");
    }

    #[test]
    fn a_count_rejection_writes_nothing() {
        let port = ScriptedPort::new();
        let mut dev = device(&port, pxg4_station_1());
        let cmd = parse("SETRS::270.0::3::0::SETRS::300.0::3::0::SETRS::350.0::3::0::SETRS::400.0::3::0").unwrap();
        let err = dev.replay_setrs(&cmd).unwrap_err();
        assert_eq!(err, "Exception: PXG4 replaysetrs(): 4");
        assert!(port.written().is_empty());
    }

    #[test]
    fn pxr_writes_its_own_registers_on_its_station() {
        let pxr = PidUnit { model: PidModel::Pxr, station: 2 };
        let frames = vec![
            frame(2, 41_057, 1_200), // PXR segment 1 SV
            frame(2, 41_065, 4),     // ramp
            frame(2, 41_066, 1),     // soak
            frame(2, 41_082, 1),     // ramp/soak on
        ];
        let port = echoing(&frames);
        let mut dev = device(&port, pxr);
        assert_eq!(dev.replay_setrs(&parse("SETRS::120.0::4::1").unwrap()), Ok(()));
        assert_eq!(port.written(), frames);
    }

    #[test]
    fn pxf_rejects_a_four_field_row_and_switches_on_at_its_offset_register() {
        let pxf = PidUnit { model: PidModel::Pxf, station: 3 };
        let port = ScriptedPort::new();
        let mut dev = device(&port, pxf);
        let err = dev.replay_setrs(&parse("SETRS::300::3::0::5").unwrap()).unwrap_err();
        assert!(err.contains("replaysetrs()"), "{err}");
        assert!(port.written().is_empty(), "the error stops before any write");

        let port = echoing(&[frame(3, 42_082, 1)]);
        let mut dev = device(&port, pxf);
        assert_eq!(dev.replay_setrs(&parse("SETRS::abc::x::y").unwrap()), Ok(()));
        assert_eq!(port.written(), vec![frame(3, 42_082, 1)]);
    }
}

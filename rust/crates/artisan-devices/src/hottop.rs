//! Hottop 2k+ roaster protocol. Port of `artisanlib/hottop.py`.
//!
//! The machine streams 36-byte status frames starting with `A5 96`. Byte 35 is a
//! checksum: the sum of bytes 0..35 modulo 256. The host answers with 36-byte control
//! frames of the same shape, which the machine expects at least every 1 s (after that
//! it ejects the beans), so [`HottopDevice`] resends at [`SEND_INTERVAL`].
//!
//! Layout used here (offsets into the 36-byte frame):
//!
//! | offset | status frame                 | control frame                  |
//! |--------|------------------------------|--------------------------------|
//! | 0-1    | header `A5 96`               | header `A5 96`                 |
//! | 2-6    | fixed (version byte at 4)    | fixed `B0 A0 01 01 24`         |
//! | 10     | heater, percent              | heater, percent                |
//! | 11     | fan, 0-10 wire scale         | fan, percent in, 0-10 wire out |
//! | 12     | main fan, 0-10 wire scale    | main fan, percent in, 0-10 out |
//! | 16-18  | solenoid, drum, cooling      | solenoid, drum, cooling (0/1)  |
//! | 23-24  | ET, big-endian u16           | -                              |
//! | 25-26  | BT, big-endian u16           | -                              |
//! | 35     | checksum                     | checksum                       |

use std::time::Duration;

use crate::clock::Clock;
use crate::framing::{FrameReader, Parse};
use crate::transport::Transport;
use crate::{Command, Device, DeviceError, Sample};

pub const HEADER: [u8; 2] = [0xA5, 0x96];
pub const FRAME_LEN: usize = 36;
/// Minimum interval between control frames (Python `SEND_INTERVAL`).
pub const SEND_INTERVAL: Duration = Duration::from_millis(300);
/// Safety cut-off BT in degrees C (Python `BTcutoff`). At or above it, the safety
/// profile is applied and control is refused.
pub const BT_CUTOFF: u16 = 220;
/// BT in degrees C below which control can be released (Python `BTleaveControl`).
pub const BT_LEAVE_CONTROL: u16 = 180;

/// Checksum: the sum of `bytes` modulo 256.
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b))
}

/// Fields decoded from one status frame. Fan values keep the wire scale (0-10) for
/// `fan`; `main_fan` is multiplied by 10 to percent, as in Python.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reading {
    pub heater: u8,
    pub fan: u8,
    pub main_fan: u16,
    pub solenoid: u8,
    pub drum_motor: u8,
    pub cooling_motor: u8,
    pub et: u16,
    pub bt: u16,
}

/// Whether `msg` is a valid status frame: length 36, header `A5 96`, and (when
/// `verify_crc` is set) a correct checksum.
pub fn is_valid(msg: &[u8], verify_crc: bool) -> bool {
    msg.len() == FRAME_LEN
        && msg[0..2] == HEADER
        && (!verify_crc || msg[35] == checksum(&msg[..35]))
}

/// Decodes one 36-byte status frame.
pub fn decode_message(msg: &[u8], verify_crc: bool) -> Option<Reading> {
    if !is_valid(msg, verify_crc) {
        return None;
    }
    Some(Reading {
        heater: msg[10],
        fan: msg[11],
        main_fan: u16::from(msg[12]) * 10,
        solenoid: msg[16],
        drum_motor: msg[17],
        cooling_motor: msg[18],
        et: u16::from(msg[23]) * 256 + u16::from(msg[24]),
        bt: u16::from(msg[25]) * 256 + u16::from(msg[26]),
    })
}

/// Stream parser for status frames. Discards bytes before the header. A frame with a
/// bad checksum is dropped one byte at a time, so a good frame that starts inside it
/// is still found.
pub fn parse_stream(buf: &[u8], verify_crc: bool) -> Parse<Reading> {
    let Some(start) = buf.windows(2).position(|w| w == HEADER) else {
        // Keep a trailing 0xA5 in case the second header byte arrives in the next read.
        let keep = usize::from(buf.last() == Some(&HEADER[0]));
        return if buf.len() > keep {
            Parse::Skip(buf.len() - keep)
        } else {
            Parse::Incomplete
        };
    };
    if start > 0 {
        return Parse::Skip(start);
    }
    if buf.len() < FRAME_LEN {
        return Parse::Incomplete;
    }
    match decode_message(&buf[..FRAME_LEN], verify_crc) {
        Some(value) => Parse::Frame {
            value,
            len: FRAME_LEN,
        },
        None => Parse::Skip(1),
    }
}

/// Output values for a control frame, already resolved from set values and current readings.
/// `fan` and `main_fan` are percentages (0-100); they are converted to the 0-10 wire scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Outputs {
    pub heater: u8,
    pub fan: u16,
    pub main_fan: u16,
    pub solenoid: u8,
    pub drum_motor: u8,
    pub cooling_motor: u8,
}

/// Percent to wire scale. Python `int(round(v / 10.))` rounds half to even, so 25 maps to 2 and 35 to 4.
fn fan_wire(percent: u16) -> u8 {
    (f64::from(percent) / 10.0).round_ties_even() as u8
}

/// Encodes a control frame.
pub fn encode_control(out: &Outputs) -> [u8; FRAME_LEN] {
    let mut cmd = [0u8; FRAME_LEN];
    cmd[0] = 0xA5;
    cmd[1] = 0x96;
    cmd[2] = 0xB0;
    cmd[3] = 0xA0;
    cmd[4] = 0x01;
    cmd[5] = 0x01;
    cmd[6] = 0x24;
    cmd[10] = out.heater;
    cmd[11] = fan_wire(out.fan);
    cmd[12] = fan_wire(out.main_fan);
    cmd[16] = out.solenoid;
    cmd[17] = out.drum_motor;
    cmd[18] = out.cooling_motor;
    cmd[35] = checksum(&cmd[..35]);
    cmd
}

/// Requested control settings. `None` leaves a value unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HottopSettings {
    /// Heater percent, clamped to 0-100.
    pub heater: Option<i32>,
    /// Fan percent, clamped to 0-100. Sent as 0-10 on the wire.
    pub fan: Option<i32>,
    /// Main fan percent, clamped to 0-100. Sent as 0-10 on the wire.
    pub main_fan: Option<i32>,
    pub solenoid: Option<bool>,
    pub drum_motor: Option<bool>,
    pub cooling_motor: Option<bool>,
}

/// Last known machine state. Mirrors Python's `reset_readings` defaults: temperatures
/// unknown (`None`), outputs zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HottopState {
    pub et: Option<u16>,
    pub bt: Option<u16>,
    pub heater: u8,
    pub fan: u8,
    pub main_fan: u16,
    pub solenoid: u8,
    pub drum_motor: u8,
    pub cooling_motor: u8,
}

/// A Hottop roaster reached through a [`Transport`].
pub struct HottopDevice {
    transport: Box<dyn Transport>,
    clock: Box<dyn Clock>,
    reader: FrameReader,
    verify_crc: bool,
    state: HottopState,
    control_active: bool,
    set_heater: Option<u8>,
    set_fan: Option<u16>,
    set_main_fan: Option<u16>,
    set_solenoid: Option<u8>,
    set_drum_motor: Option<u8>,
    set_cooling_motor: Option<u8>,
    last_write: Duration,
}

impl HottopDevice {
    pub fn new(transport: Box<dyn Transport>, clock: Box<dyn Clock>) -> Self {
        let last_write = clock.now();
        Self {
            transport,
            clock,
            reader: FrameReader::new(),
            verify_crc: true,
            state: HottopState::default(),
            control_active: false,
            set_heater: None,
            set_fan: None,
            set_main_fan: None,
            set_solenoid: None,
            set_drum_motor: None,
            set_cooling_motor: None,
            last_write,
        }
    }

    /// Enables or disables checksum verification of incoming frames (default on).
    pub fn set_verify_crc(&mut self, verify: bool) {
        self.verify_crc = verify;
    }

    pub fn state(&self) -> &HottopState {
        &self.state
    }

    /// Clears temperatures and outputs to their defaults. Control state is kept.
    pub fn reset_readings(&mut self) {
        self.state = HottopState::default();
    }

    /// Starts control if BT is known and below [`BT_CUTOFF`]. Returns whether control was taken.
    ///
    /// Python allowed control when BT had never been read (its sentinel is `-1`). This port refuses
    /// it, because control without a temperature reading is unsafe.
    pub fn take_control(&mut self) -> bool {
        match self.state.bt {
            Some(bt) if bt <= BT_CUTOFF => {
                self.control_active = true;
                true
            }
            _ => false,
        }
    }

    /// Ends control if BT is below [`BT_LEAVE_CONTROL`] or unknown. Returns whether control was released.
    pub fn release_control(&mut self) -> bool {
        if self.state.bt.is_some_and(|bt| bt >= BT_LEAVE_CONTROL) {
            return false;
        }
        self.control_active = false;
        true
    }

    pub fn has_control(&self) -> bool {
        self.control_active
    }

    /// Stores requested settings. Ignored unless control is active, as in Python.
    pub fn set_hottop(&mut self, settings: &HottopSettings) {
        if !self.control_active {
            return;
        }
        if let Some(v) = settings.heater {
            self.set_heater = Some(v.clamp(0, 100) as u8);
        }
        if let Some(v) = settings.fan {
            self.set_fan = Some(v.clamp(0, 100) as u16);
        }
        if let Some(v) = settings.main_fan {
            self.set_main_fan = Some(v.clamp(0, 100) as u16);
        }
        if let Some(v) = settings.solenoid {
            self.set_solenoid = Some(u8::from(v));
        }
        if let Some(v) = settings.drum_motor {
            self.set_drum_motor = Some(u8::from(v));
        }
        if let Some(v) = settings.cooling_motor {
            self.set_cooling_motor = Some(u8::from(v));
        }
    }

    /// The outputs the next control frame would carry: the set value where one exists, otherwise the current reading.
    pub fn outputs(&self) -> Outputs {
        Outputs {
            heater: self.set_heater.unwrap_or(self.state.heater),
            // Python feeds the current fan reading (wire scale, 0-10) into the percent-to-wire
            // conversion. This port keeps that behaviour, which the Python tests rely on.
            fan: self.set_fan.unwrap_or(u16::from(self.state.fan)),
            main_fan: self.set_main_fan.unwrap_or(self.state.main_fan),
            solenoid: self.set_solenoid.unwrap_or(self.state.solenoid),
            drum_motor: self.set_drum_motor.unwrap_or(self.state.drum_motor),
            cooling_motor: self.set_cooling_motor.unwrap_or(self.state.cooling_motor),
        }
    }

    /// The next control frame (Python `create_msg`).
    pub fn create_msg(&self) -> [u8; FRAME_LEN] {
        encode_control(&self.outputs())
    }

    fn apply_reading(&mut self, r: Reading) -> Result<(), DeviceError> {
        self.state = HottopState {
            et: Some(r.et),
            bt: Some(r.bt),
            heater: r.heater,
            fan: r.fan,
            main_fan: r.main_fan,
            solenoid: r.solenoid,
            drum_motor: r.drum_motor,
            cooling_motor: r.cooling_motor,
        };
        if self.control_active {
            if self.state.bt.is_some_and(|bt| bt >= BT_CUTOFF) {
                // Safety profile. Python sets main fan to 10, which the wire encoding sends as 1 (10%).
                // Kept as-is because the Python tests assert this value.
                self.set_heater = Some(0);
                self.set_main_fan = Some(10);
                self.set_solenoid = Some(1);
                self.set_drum_motor = Some(1);
                self.set_cooling_motor = Some(1);
            }
            if self.clock.now() > self.last_write + SEND_INTERVAL {
                self.send_control()?;
            }
        }
        Ok(())
    }

    /// Writes one control frame and records the time.
    ///
    /// Python never updates `_last_write` after `__init__`, so it sends a control frame on every status
    /// frame once 300 ms have passed since start. This port rate-limits to `SEND_INTERVAL`, which is what
    /// the constant's comment describes.
    fn send_control(&mut self) -> Result<(), DeviceError> {
        let msg = self.create_msg();
        self.transport.write_all(&msg)?;
        self.last_write = self.clock.now();
        Ok(())
    }

    fn sample(&self) -> Sample {
        Sample {
            time: None,
            et: self.state.et.map(f64::from),
            bt: self.state.bt.map(f64::from),
            extra: Vec::new(),
        }
    }
}

impl Device for HottopDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    /// Waits for one valid status frame, applies it, and returns the current temperatures.
    fn read(&mut self) -> Result<Sample, DeviceError> {
        let verify = self.verify_crc;
        loop {
            if let Some(reading) = self.reader.next_frame(|b| parse_stream(b, verify)) {
                self.apply_reading(reading)?;
                return Ok(self.sample());
            }
            self.reader.fill(self.transport.as_mut())?;
        }
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.transport.close()?;
        Ok(())
    }

    fn send_command(&mut self, command: Command) -> Result<(), DeviceError> {
        match command {
            Command::Hottop(settings) => {
                self.set_hottop(&settings);
                Ok(())
            }
            Command::SantokerSet { .. } => Err(DeviceError::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests {
    //! Ports of `src/test/unitary/artisanlib/test_hottop.py`. Python's `_bt`, `_set_heater`
    //! and similar private fields are read through the public `state()` and `outputs()`
    //! accessors where possible.

    use super::*;
    use crate::clock::ManualClock;
    use crate::mock::MockTransport;

    fn device() -> (HottopDevice, MockTransport, ManualClock) {
        let t = MockTransport::new();
        let c = ManualClock::new();
        let mut d = HottopDevice::new(Box::new(t.clone()), Box::new(c.clone()));
        d.connect().unwrap();
        (d, t, c)
    }

    fn status_frame(build: impl FnOnce(&mut [u8; 36])) -> Vec<u8> {
        let mut m = [0u8; 36];
        m[0] = 0xA5;
        m[1] = 0x96;
        build(&mut m);
        m[35] = checksum(&m[..35]);
        m.to_vec()
    }

    // --- constants and init (TestHottopConstants / TestHottopInitialization) ---

    #[test]
    fn constants_match_python() {
        assert_eq!(HEADER, [0xA5, 0x96]);
        assert_eq!(SEND_INTERVAL, Duration::from_millis(300));
        assert_eq!(BT_CUTOFF, 220);
        assert_eq!(BT_LEAVE_CONTROL, 180);
    }

    #[test]
    fn defaults_match_python_init() {
        let d = HottopDevice::new(Box::new(MockTransport::new()), Box::new(ManualClock::new()));
        assert_eq!(*d.state(), HottopState::default());
        assert_eq!(d.state().bt, None);
        assert_eq!(d.state().et, None);
        assert!(!d.has_control());
        let out = d.outputs();
        assert_eq!(out, Outputs::default());
    }

    // --- message validation (TestHottopMessageValidation) ---

    #[test]
    fn valid_message_without_crc_check() {
        let msg = [&[0xA5, 0x96][..], &[0u8; 34][..]].concat();
        assert!(is_valid(&msg, false));
    }

    #[test]
    fn invalid_length_rejected() {
        let msg = [&[0xA5, 0x96][..], &[0u8; 10][..]].concat();
        assert!(!is_valid(&msg, true));
        assert!(!is_valid(&msg, false));
    }

    #[test]
    fn invalid_header_rejected() {
        let msg = [&[0xFF, 0xFF][..], &[0u8; 34][..]].concat();
        assert!(!is_valid(&msg, false));
    }

    #[test]
    fn crc_verification_accepts_correct_checksum() {
        let mut msg = vec![0xA5, 0x96];
        msg.extend([0u8; 33]);
        msg.push(checksum(&msg[..35]));
        assert!(is_valid(&msg, true));
    }

    #[test]
    fn crc_verification_rejects_wrong_checksum() {
        let mut msg = vec![0xA5, 0x96];
        msg.extend([0u8; 33]);
        msg.push(0xFF);
        assert!(!is_valid(&msg, true));
        // Same frame passes when verification is off.
        assert!(is_valid(&msg, false));
    }

    // --- static helpers (TestHottopStaticMethods) ---

    #[test]
    fn checksum_is_sum_mod_256() {
        assert_eq!(checksum(&[0xFF, 0x02]), 0x01);
        assert_eq!(checksum(&[]), 0);
    }

    // --- reset (TestHottopResetReadings) ---

    #[test]
    fn reset_readings_clears_everything() {
        let (mut d, t, _) = device();
        t.push_incoming(&status_frame(|m| {
            m[10] = 50;
            m[11] = 3;
            m[12] = 3;
            m[16] = 1;
            m[17] = 1;
            m[18] = 1;
            m[25] = 0;
            m[26] = 150;
        }));
        d.read().unwrap();
        d.reset_readings();
        assert_eq!(*d.state(), HottopState::default());
    }

    // --- message creation (TestHottopMessageCreation) ---

    #[test]
    fn create_msg_fixed_bytes() {
        let (d, _, _) = device();
        let m = d.create_msg();
        assert_eq!(m.len(), 36);
        assert_eq!(&m[0..7], &[0xA5, 0x96, 0xB0, 0xA0, 0x01, 0x01, 0x24]);
    }

    #[test]
    fn create_msg_default_values_are_zero() {
        let (d, _, _) = device();
        let m = d.create_msg();
        assert_eq!(m[10], 0);
        assert_eq!(m[11], 0);
        assert_eq!(m[12], 0);
        assert_eq!(m[16], 0);
        assert_eq!(m[17], 0);
        assert_eq!(m[18], 0);
    }

    #[test]
    fn create_msg_with_set_values() {
        let (mut d, _, _) = device();
        d.control_active = true;
        d.set_hottop(&HottopSettings {
            heater: Some(50),
            fan: Some(80),
            main_fan: Some(60),
            solenoid: Some(true),
            drum_motor: Some(true),
            cooling_motor: Some(true),
        });
        let m = d.create_msg();
        assert_eq!(m[10], 50);
        assert_eq!(m[11], 8);
        assert_eq!(m[12], 6);
        assert_eq!(m[16], 1);
        assert_eq!(m[17], 1);
        assert_eq!(m[18], 1);
    }

    #[test]
    fn create_msg_uses_current_values_when_unset() {
        // Port of test_create_msg_with_current_values_when_set_is_minus_one: current fan 40, main fan 50.
        let (mut d, _, _) = device();
        d.state = HottopState {
            heater: 30,
            fan: 40,
            main_fan: 50,
            solenoid: 1,
            drum_motor: 0,
            cooling_motor: 1,
            ..Default::default()
        };
        let m = d.create_msg();
        assert_eq!(m[10], 30);
        assert_eq!(m[11], 4);
        assert_eq!(m[12], 5);
        assert_eq!(m[16], 1);
        assert_eq!(m[17], 0);
        assert_eq!(m[18], 1);
    }

    #[test]
    fn current_reading_is_used_for_control_frame() {
        // A status frame's values feed the next control frame when no set value exists.
        let (mut d, t, _) = device();
        t.push_incoming(&status_frame(|m| {
            m[10] = 33;
            m[16] = 1;
        }));
        d.read().unwrap();
        let m = d.create_msg();
        assert_eq!(m[10], 33);
        assert_eq!(m[16], 1);
    }

    #[test]
    fn create_msg_checksum() {
        let (d, _, _) = device();
        let m = d.create_msg();
        assert_eq!(m[35], checksum(&m[..35]));
    }

    #[test]
    fn create_msg_fan_conversion_rounds_half_to_even() {
        let (mut d, _, _) = device();
        d.control_active = true;
        let cases = [
            (0, 0),
            (10, 1),
            (25, 2),
            (35, 4),
            (50, 5),
            (95, 10),
            (100, 10),
        ];
        for (pct, wire) in cases {
            d.set_hottop(&HottopSettings {
                fan: Some(pct),
                main_fan: Some(pct),
                ..Default::default()
            });
            let m = d.create_msg();
            assert_eq!(m[11], wire, "fan {pct}%");
            assert_eq!(m[12], wire, "main fan {pct}%");
        }
    }

    // --- control state (TestHottopControlMethods) ---

    fn set_bt(d: &mut HottopDevice, t: &MockTransport, bt: u16) {
        let hi = (bt >> 8) as u8;
        let lo = (bt & 0xFF) as u8;
        t.push_incoming(&status_frame(|m| {
            m[25] = hi;
            m[26] = lo;
        }));
        d.read().unwrap();
    }

    #[test]
    fn take_control_when_bt_safe() {
        let (mut d, t, _) = device();
        set_bt(&mut d, &t, 200);
        assert!(d.take_control());
        assert!(d.has_control());
    }

    #[test]
    fn take_control_refused_when_bt_too_high() {
        let (mut d, t, _) = device();
        set_bt(&mut d, &t, 250);
        assert!(!d.take_control());
        assert!(!d.has_control());
    }

    #[test]
    fn take_control_refused_without_reading() {
        let (mut d, _, _) = device();
        assert!(!d.take_control());
    }

    #[test]
    fn release_control_when_bt_low() {
        let (mut d, t, _) = device();
        set_bt(&mut d, &t, 170);
        assert!(d.take_control());
        set_bt(&mut d, &t, 170);
        assert!(d.release_control());
        assert!(!d.has_control());
    }

    #[test]
    fn release_control_refused_when_bt_high() {
        let (mut d, t, _) = device();
        set_bt(&mut d, &t, 200);
        assert!(d.take_control());
        set_bt(&mut d, &t, 190);
        assert!(!d.release_control());
        assert!(d.has_control());
    }

    // --- setHottop (TestHottopSetHottopMethod) ---

    #[test]
    fn set_hottop_ignored_when_control_inactive() {
        let (mut d, _, _) = device();
        d.set_hottop(&HottopSettings {
            heater: Some(50),
            fan: Some(60),
            main_fan: Some(70),
            ..Default::default()
        });
        assert_eq!(d.set_heater, None);
        assert_eq!(d.set_fan, None);
        assert_eq!(d.set_main_fan, None);
    }

    #[test]
    fn set_hottop_sets_values_when_active() {
        let (mut d, _, _) = device();
        d.control_active = true;
        d.set_hottop(&HottopSettings {
            heater: Some(50),
            fan: Some(60),
            main_fan: Some(70),
            solenoid: Some(true),
            drum_motor: Some(true),
            cooling_motor: Some(false),
        });
        let out = d.outputs();
        assert_eq!(out.heater, 50);
        assert_eq!(out.fan, 60);
        assert_eq!(out.main_fan, 70);
        assert_eq!(out.solenoid, 1);
        assert_eq!(out.drum_motor, 1);
        assert_eq!(out.cooling_motor, 0);
    }

    #[test]
    fn set_hottop_clamps_percentages() {
        let (mut d, _, _) = device();
        d.control_active = true;
        d.set_hottop(&HottopSettings {
            heater: Some(-10),
            fan: Some(-5),
            main_fan: Some(120),
            ..Default::default()
        });
        assert_eq!(d.outputs().heater, 0);
        assert_eq!(d.outputs().fan, 0);
        assert_eq!(d.outputs().main_fan, 100);
        d.set_hottop(&HottopSettings {
            heater: Some(150),
            fan: Some(120),
            ..Default::default()
        });
        assert_eq!(d.outputs().heater, 100);
        assert_eq!(d.outputs().fan, 100);
        d.set_hottop(&HottopSettings {
            heater: Some(75),
            fan: Some(85),
            main_fan: Some(90),
            ..Default::default()
        });
        assert_eq!(d.outputs().heater, 75);
        assert_eq!(d.outputs().fan, 85);
        assert_eq!(d.outputs().main_fan, 90);
    }

    #[test]
    fn set_hottop_partial_update_leaves_others() {
        let (mut d, _, _) = device();
        d.control_active = true;
        d.set_hottop(&HottopSettings {
            heater: Some(30),
            fan: Some(40),
            main_fan: Some(50),
            ..Default::default()
        });
        d.set_hottop(&HottopSettings {
            heater: Some(60),
            ..Default::default()
        });
        assert_eq!(d.set_heater, Some(60));
        assert_eq!(d.set_fan, Some(40));
        assert_eq!(d.set_main_fan, Some(50));
    }

    #[test]
    fn send_command_routes_hottop_settings() {
        let (mut d, t, _) = device();
        d.control_active = true;
        d.send_command(Command::Hottop(HottopSettings {
            heater: Some(42),
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(d.outputs().heater, 42);
        assert!(
            t.written().is_empty(),
            "settings alone do not write; the read loop does"
        );
        assert!(matches!(
            d.send_command(Command::SantokerSet {
                target: 0xFA,
                value: 1
            }),
            Err(DeviceError::Unsupported)
        ));
    }

    // --- read path (TestHottopAsyncMessageReading) ---

    #[test]
    fn read_parses_valid_status_frame() {
        let (mut d, t, _) = device();
        t.push_incoming(&status_frame(|m| {
            m[10] = 45;
            m[11] = 6;
            m[12] = 8;
            m[16] = 1;
            m[17] = 0;
            m[18] = 1;
            m[23] = 0;
            m[24] = 100;
            m[25] = 0;
            m[26] = 150;
        }));
        let sample = d.read().unwrap();
        let s = d.state();
        assert_eq!(s.heater, 45);
        assert_eq!(s.fan, 6);
        assert_eq!(s.main_fan, 80);
        assert_eq!(s.solenoid, 1);
        assert_eq!(s.drum_motor, 0);
        assert_eq!(s.cooling_motor, 1);
        assert_eq!(s.et, Some(100));
        assert_eq!(s.bt, Some(150));
        assert_eq!(sample.et, Some(100.0));
        assert_eq!(sample.bt, Some(150.0));
    }

    #[test]
    fn read_skips_invalid_header_and_finds_next_frame() {
        let (mut d, t, _) = device();
        let mut junk = vec![0xA5, 0xFF];
        junk.extend([0u8; 34]);
        t.push_incoming(&junk);
        t.push_incoming(&status_frame(|m| {
            m[10] = 7;
            m[26] = 99;
        }));
        d.read().unwrap();
        assert_eq!(d.state().heater, 7);
        assert_eq!(d.state().bt, Some(99));
    }

    #[test]
    fn read_drops_bad_checksum_frame() {
        let (mut d, t, _) = device();
        let mut bad = status_frame(|m| m[10] = 9);
        bad[35] ^= 0xFF;
        t.push_incoming(&bad);
        t.push_incoming(&status_frame(|m| m[10] = 11));
        d.read().unwrap();
        assert_eq!(d.state().heater, 11);
    }

    #[test]
    fn read_times_out_without_data() {
        let (mut d, _, _) = device();
        assert!(matches!(
            d.read(),
            Err(DeviceError::Transport(crate::TransportError::Timeout))
        ));
    }

    #[test]
    fn read_ignores_crc_when_verification_disabled() {
        let (mut d, t, _) = device();
        d.set_verify_crc(false);
        let mut bad = status_frame(|m| m[26] = 77);
        bad[35] = 0;
        t.push_incoming(&bad);
        d.read().unwrap();
        assert_eq!(d.state().bt, Some(77));
    }

    // --- safety cut-off (test_read_msg_safety_cutoff_activation) ---

    #[test]
    fn safety_cutoff_activates_when_bt_too_high() {
        let (mut d, t, c) = device();
        set_bt(&mut d, &t, 190);
        assert!(d.take_control());
        t.take_written();
        c.advance(Duration::from_secs(1));
        t.push_incoming(&status_frame(|m| {
            m[25] = 1;
            m[26] = 0; // 256 C
        }));
        d.read().unwrap();
        assert_eq!(d.state().bt, Some(256));
        let out = d.outputs();
        assert_eq!(out.heater, 0);
        assert_eq!(out.main_fan, 10);
        assert_eq!(out.solenoid, 1);
        assert_eq!(out.drum_motor, 1);
        assert_eq!(out.cooling_motor, 1);
        // The safety profile was sent in the same read.
        assert_eq!(t.take_written().len(), FRAME_LEN);
    }

    #[test]
    fn control_frame_not_sent_within_interval() {
        let (mut d, t, c) = device();
        set_bt(&mut d, &t, 100);
        assert!(d.take_control());
        t.take_written();
        // 200 ms after construction is below the 300 ms interval (Python: time.time() > last + SEND_INTERVAL).
        c.advance(Duration::from_millis(200));
        t.push_incoming(&status_frame(|m| m[26] = 100));
        d.read().unwrap();
        assert!(t.take_written().is_empty());
        c.advance(Duration::from_millis(150));
        t.push_incoming(&status_frame(|m| m[26] = 100));
        d.read().unwrap();
        assert_eq!(t.take_written().len(), FRAME_LEN);
    }

    #[test]
    fn control_frame_sent_only_while_control_active() {
        let (mut d, t, c) = device();
        c.advance(Duration::from_secs(5));
        t.push_incoming(&status_frame(|m| m[26] = 100));
        d.read().unwrap();
        assert!(t.written().is_empty());
    }

    // --- framing (parse_stream) ---

    #[test]
    fn parse_stream_waits_for_full_frame() {
        let full = status_frame(|_| {});
        assert_eq!(parse_stream(&full[..20], true), Parse::Incomplete);
        assert!(matches!(
            parse_stream(&full, true),
            Parse::Frame { len: 36, .. }
        ));
    }

    #[test]
    fn parse_stream_keeps_trailing_header_byte() {
        assert_eq!(parse_stream(&[0x01, 0x02, 0xA5], true), Parse::Skip(2));
        assert_eq!(parse_stream(&[0xA5], true), Parse::Incomplete);
    }

    #[test]
    fn decode_message_fields() {
        let msg = status_frame(|m| {
            m[23] = 0x01;
            m[24] = 0x02;
            m[25] = 0x00;
            m[26] = 0xC8; // 200
            m[12] = 9;
        });
        let r = decode_message(&msg, true).unwrap();
        assert_eq!(r.et, 258);
        assert_eq!(r.bt, 200);
        assert_eq!(r.main_fan, 90);
    }

    // --- encode_control ---

    #[test]
    fn encode_control_layout() {
        let m = encode_control(&Outputs {
            heater: 10,
            fan: 20,
            main_fan: 30,
            solenoid: 1,
            drum_motor: 0,
            cooling_motor: 1,
        });
        assert_eq!(m[10], 10);
        assert_eq!(m[11], 2);
        assert_eq!(m[12], 3);
        assert_eq!(m[16], 1);
        assert_eq!(m[18], 1);
        assert_eq!(m[35], checksum(&m[..35]));
        assert!(is_valid(&m, true));
    }
}

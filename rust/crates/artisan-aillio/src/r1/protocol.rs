//! Pure Aillio Bullet R1 protocol: identifiers, command bytes, frame decoding and state
//! labels. Nothing here touches USB.
//!
//! Multi-byte fields are little-endian, except the roast counter, which is big-endian.
//! Python's `struct.unpack` used native order, which is little-endian on every host
//! Artisan targets.

use crate::round1;
use crate::wire::{array, f32_at, i16_at, i32_at, u16_at};

pub const VID: u16 = 0x0483;
pub const PID: u16 = 0x5741;
pub const PID_REV3: u16 = 0xa27e;
pub const ENDPOINT_WR: u8 = 0x03;
pub const ENDPOINT_RD: u8 = 0x81;
pub const INTERFACE: u8 = 0x01;
pub const CONFIGURATION: u8 = 0x01;

/// Bytes in the reply to `INFO1`.
pub const INFO1_REPLY_LEN: usize = 32;
/// Bytes in the reply to `INFO2`.
pub const INFO2_REPLY_LEN: usize = 36;
/// Bytes in one status reply. A status frame is two of these, `STATUS1` then `STATUS2`.
pub const STATUS_REPLY_LEN: usize = 64;
/// Bytes in a complete status frame.
pub const STATUS_FRAME_LEN: usize = 2 * STATUS_REPLY_LEN;
/// Value of byte 41 in a frame the roaster considers valid.
pub const VALID_MARKER: u8 = 10;

/// Command packets, exactly as the Python driver sends them (no CRC on the R1).
pub mod cmd {
    pub const INFO1: [u8; 2] = [0x30, 0x02];
    pub const INFO2: [u8; 2] = [0x89, 0x01];
    pub const STATUS1: [u8; 2] = [0x30, 0x01];
    pub const STATUS2: [u8; 2] = [0x30, 0x03];
    pub const PRS: [u8; 4] = [0x30, 0x01, 0x00, 0x00];
    pub const HEATER_INCR: [u8; 4] = [0x34, 0x01, 0xaa, 0xaa];
    pub const HEATER_DECR: [u8; 4] = [0x34, 0x02, 0xaa, 0xaa];
    pub const FAN_INCR: [u8; 4] = [0x31, 0x01, 0xaa, 0xaa];
    pub const FAN_DECR: [u8; 4] = [0x31, 0x02, 0xaa, 0xaa];

    /// Sets the drum speed to `value` (1..=9). Unlike heater and fan this is absolute,
    /// not a step.
    pub fn drum_set(value: u8) -> [u8; 4] {
        [0x32, 0x01, value, 0x00]
    }
}

/// Roaster state codes (`r1state` in the status frame).
pub mod state {
    pub const OFF: u8 = 0x00;
    pub const PH: u8 = 0x02;
    pub const CHARGE: u8 = 0x04;
    pub const ROASTING: u8 = 0x06;
    pub const COOLING: u8 = 0x08;
    pub const SHUTDOWN: u8 = 0x09;
}

/// Human-readable state label, built as the Python driver builds it. Returns `None` for
/// codes Python does not label; in that case the previous label is kept.
pub fn state_label(code: u8, preheat_temp: u16) -> Option<String> {
    match code {
        state::OFF => Some("off".to_owned()),
        state::PH => Some(format!("pre-heating to {preheat_temp}C")),
        state::CHARGE => Some("charge".to_owned()),
        state::ROASTING => Some("roasting".to_owned()),
        state::COOLING => Some("cooling".to_owned()),
        state::SHUTDOWN => Some("shutdown".to_owned()),
        _ => None,
    }
}

/// One decoded status frame. Fields are as the device reports them, with the
/// Python rounding applied. Only the readings are gated on `valid`; the rest is always
/// meaningful, as in the Python driver.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StatusFrame {
    /// `true` when byte 41 is [`VALID_MARKER`]. Python ignores the readings of other
    /// frames, which the roaster sends about every 15 seconds when idle.
    pub valid: bool,
    pub bt: f64,
    pub bt_ror: f64,
    /// Drum temperature (`DT`).
    pub dt: f64,
    pub exit_temp: f64,
    pub minutes: u8,
    pub seconds: u8,
    pub fan: u8,
    pub heater: u8,
    pub drum: u8,
    pub state: u8,
    /// IR temperature.
    pub irt: f64,
    /// PCB temperature.
    pub pcbt: f64,
    pub fan_rpm: i16,
    pub voltage: i16,
    pub coil_fan: i32,
    pub coil_fan2: i32,
    pub preheat_temp: u16,
}

/// Decodes a 128-byte status frame (`STATUS1` reply followed by `STATUS2` reply).
/// Returns `None` if the length is wrong.
pub fn parse_status(frame: &[u8]) -> Option<StatusFrame> {
    if frame.len() != STATUS_FRAME_LEN {
        return None;
    }
    Some(StatusFrame {
        valid: frame[41] == VALID_MARKER,
        bt: round1(f32_at(frame, 0)),
        bt_ror: round1(f32_at(frame, 4)),
        dt: round1(f32_at(frame, 8)),
        exit_temp: round1(f32_at(frame, 16)),
        minutes: frame[24],
        seconds: frame[25],
        fan: frame[26],
        heater: frame[27],
        drum: frame[28],
        state: frame[29],
        irt: round1(f32_at(frame, 32)),
        pcbt: round1(f32_at(frame, 36)),
        fan_rpm: i16_at(frame, 44),
        voltage: i16_at(frame, 48),
        coil_fan: i32_at(frame, 52),
        // The second 64-byte reply starts at offset 64.
        coil_fan2: i32_at(frame, 64 + 32),
        preheat_temp: u16_at(frame, 64 + 40),
    })
}

/// Identity read at connect time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeviceInfo {
    pub serial: i16,
    pub firmware: i16,
    /// Number of roasts recorded on the machine.
    pub roast_count: u32,
}

/// Serial number and firmware from the `INFO1` reply.
pub fn parse_info1(reply: &[u8]) -> Option<(i16, i16)> {
    if reply.len() < INFO1_REPLY_LEN {
        return None;
    }
    Some((i16_at(reply, 0), i16_at(reply, 24)))
}

/// Roast count from the `INFO2` reply (big-endian, bytes 27..31).
pub fn parse_info2(reply: &[u8]) -> Option<u32> {
    if reply.len() < INFO2_REPLY_LEN {
        return None;
    }
    Some(u32::from_be_bytes(array(reply, 27)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn put_f32(frame: &mut [u8], at: usize, value: f32) {
        frame[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// A full status frame with the given readings. Byte 41 is set to the valid marker
    /// only when `valid` is true.
    pub(crate) fn status_frame(valid: bool, state: u8, preheat: u16) -> Vec<u8> {
        let mut f = vec![0u8; STATUS_FRAME_LEN];
        put_f32(&mut f, 0, 200.46); // bt
        put_f32(&mut f, 4, 2.25); // bt_ror
        put_f32(&mut f, 8, 180.0); // dt
        put_f32(&mut f, 16, 150.04); // exit
        f[24] = 3; // minutes
        f[25] = 42; // seconds
        f[26] = 10; // fan
        f[27] = 7; // heater
        f[28] = 5; // drum
        f[29] = state;
        put_f32(&mut f, 32, 33.33); // irt
        put_f32(&mut f, 36, 44.44); // pcbt
        f[44..46].copy_from_slice(&(-1200i16).to_le_bytes()); // fan_rpm
        f[48..50].copy_from_slice(&240i16.to_le_bytes()); // voltage
        f[52..56].copy_from_slice(&(-7i32).to_le_bytes()); // coil_fan
        f[64 + 32..64 + 36].copy_from_slice(&9i32.to_le_bytes()); // coil_fan2
        f[64 + 40..64 + 42].copy_from_slice(&preheat.to_le_bytes()); // preheat temp
        if valid {
            f[41] = VALID_MARKER;
        }
        f
    }

    #[test]
    fn usb_identifiers_and_endpoints() {
        assert_eq!(VID, 0x0483);
        assert_eq!(PID, 0x5741);
        assert_eq!(PID_REV3, 0xa27e);
        assert_eq!(ENDPOINT_WR, 0x03);
        assert_eq!(ENDPOINT_RD, 0x81);
        assert_eq!(INTERFACE, 0x01);
        assert_eq!(CONFIGURATION, 0x01);
    }

    #[test]
    fn state_codes() {
        assert_eq!(state::OFF, 0x00);
        assert_eq!(state::PH, 0x02);
        assert_eq!(state::CHARGE, 0x04);
        assert_eq!(state::ROASTING, 0x06);
        assert_eq!(state::COOLING, 0x08);
        assert_eq!(state::SHUTDOWN, 0x09);
    }

    #[test]
    fn command_bytes() {
        assert_eq!(cmd::INFO1, [0x30, 0x02]);
        assert_eq!(cmd::INFO2, [0x89, 0x01]);
        assert_eq!(cmd::STATUS1, [0x30, 0x01]);
        assert_eq!(cmd::STATUS2, [0x30, 0x03]);
        assert_eq!(cmd::PRS, [0x30, 0x01, 0x00, 0x00]);
        assert_eq!(cmd::HEATER_INCR, [0x34, 0x01, 0xaa, 0xaa]);
        assert_eq!(cmd::HEATER_DECR, [0x34, 0x02, 0xaa, 0xaa]);
        assert_eq!(cmd::FAN_INCR, [0x31, 0x01, 0xaa, 0xaa]);
        assert_eq!(cmd::FAN_DECR, [0x31, 0x02, 0xaa, 0xaa]);
        assert_eq!(cmd::drum_set(7), [0x32, 0x01, 7, 0x00]);
    }

    #[test]
    fn state_labels() {
        assert_eq!(state_label(state::OFF, 0).as_deref(), Some("off"));
        assert_eq!(
            state_label(state::PH, 180).as_deref(),
            Some("pre-heating to 180C")
        );
        assert_eq!(state_label(state::CHARGE, 0).as_deref(), Some("charge"));
        assert_eq!(state_label(state::ROASTING, 0).as_deref(), Some("roasting"));
        assert_eq!(state_label(state::COOLING, 0).as_deref(), Some("cooling"));
        assert_eq!(state_label(state::SHUTDOWN, 0).as_deref(), Some("shutdown"));
        // Unlabelled codes keep the previous label in Python.
        assert_eq!(state_label(0x01, 0), None);
        assert_eq!(state_label(0xff, 0), None);
    }

    #[test]
    fn parse_status_decodes_every_field() {
        let frame = status_frame(true, state::ROASTING, 180);
        let s = parse_status(&frame).expect("128 bytes");
        assert!(s.valid);
        assert_eq!(s.bt, 200.5);
        // 2.25 is exact in binary, so this is a tie, which rounds to even (as in Python).
        assert_eq!(s.bt_ror, 2.2);
        assert_eq!(s.dt, 180.0);
        assert_eq!(s.exit_temp, 150.0);
        assert_eq!((s.minutes, s.seconds), (3, 42));
        assert_eq!((s.fan, s.heater, s.drum), (10, 7, 5));
        assert_eq!(s.state, state::ROASTING);
        assert_eq!(s.irt, 33.3);
        assert_eq!(s.pcbt, 44.4);
        assert_eq!(s.fan_rpm, -1200);
        assert_eq!(s.voltage, 240);
        assert_eq!(s.coil_fan, -7);
        assert_eq!(s.coil_fan2, 9);
        assert_eq!(s.preheat_temp, 180);
    }

    #[test]
    fn valid_marker_is_byte_41_of_the_first_reply() {
        assert!(!parse_status(&status_frame(false, 0, 0)).unwrap().valid);
        let mut frame = status_frame(false, 0, 0);
        frame[41] = 11;
        assert!(!parse_status(&frame).unwrap().valid);
    }

    #[test]
    fn parse_status_rejects_wrong_length() {
        assert!(parse_status(&[0u8; 127]).is_none());
        assert!(parse_status(&[0u8; 129]).is_none());
    }

    #[test]
    fn info1_gives_serial_and_firmware_little_endian() {
        let mut reply = vec![0u8; INFO1_REPLY_LEN];
        reply[0..2].copy_from_slice(&1234i16.to_le_bytes());
        reply[24..26].copy_from_slice(&(-2i16).to_le_bytes());
        assert_eq!(parse_info1(&reply), Some((1234, -2)));
        assert_eq!(parse_info1(&reply[..31]), None);
    }

    #[test]
    fn info2_gives_roast_count_big_endian() {
        let mut reply = vec![0u8; INFO2_REPLY_LEN];
        reply[27..31].copy_from_slice(&0x0001_0203u32.to_be_bytes());
        assert_eq!(parse_info2(&reply), Some(0x0001_0203));
        assert_eq!(parse_info2(&reply[..30]), None);
    }
}

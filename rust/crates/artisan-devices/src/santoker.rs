//! Santoker roaster protocol (WiFi and BLE variants). Port of the codec and device logic in
//! `artisanlib/santoker.py`. The BLE transport (`SantokerCube_BLE`) is not ported; a BLE
//! link would be a [`Transport`] implementation.
//!
//! Frame layout:
//!
//! ```text
//! HEADER(2) | target(1) | CODE_HEADER(2) | len(1) | data(len) | crc16(2) | TAIL(4)
//! ```
//!
//! `HEADER` is `EE A5` (WiFi) or `EE B5` (BLE). The device may answer with either, and
//! the host replies with the header it last received. The CRC is CRC-16/MODBUS over
//! `CODE_HEADER | len | data`, sent big-endian. Python checks only the low CRC byte, and
//! this port does the same.

use crate::framing::{crc16_modbus, FrameReader, Parse};
use crate::transport::Transport;
use crate::{Command, Device, DeviceError, Sample};

pub const HEADER_WIFI: [u8; 2] = [0xEE, 0xA5];
pub const HEADER_BT: [u8; 2] = [0xEE, 0xB5];
pub const CODE_HEADER: [u8; 2] = [0x02, 0x04];
pub const TAIL: [u8; 4] = [0xFF, 0xFC, 0xFF, 0xFF];

/// Data-target bytes (Python `Santoker.BOARD`, `BT`, ...).
pub mod target {
    pub const BOARD: u8 = 0xF0;
    pub const LEGACY_BT: u8 = 0xF1;
    pub const LEGACY_ET: u8 = 0xF2;
    pub const BT: u8 = 0xF3;
    pub const ET: u8 = 0xF4;
    pub const BT_ROR: u8 = 0xF5;
    pub const ET_ROR: u8 = 0xF6;
    pub const IR: u8 = 0xF8;
    pub const POWER: u8 = 0xFA;
    pub const AIR: u8 = 0xCA;
    pub const DRUM: u8 = 0xC0;
    pub const CHARGE: u8 = 0x80;
    pub const DRY: u8 = 0x81;
    pub const FCS: u8 = 0x82;
    pub const SCS: u8 = 0x83;
    pub const DROP: u8 = 0x84;
}

/// Roast milestones reported as rising edges of the event flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoastEvent {
    Charge,
    Dry,
    FcStart,
    ScStart,
    Drop,
}

/// One decoded frame, before its data is interpreted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub header: [u8; 2],
    pub target: u8,
    pub data: Vec<u8>,
}

/// Stream parser for frames. Accepts either header. Resynchronises one byte at a time on bad frames.
pub fn parse_stream(buf: &[u8], verify_crc: bool) -> Parse<Frame> {
    let Some(start) = (0..buf.len().saturating_sub(1)).find(|&i| {
        buf[i] == HEADER_WIFI[0] && (buf[i + 1] == HEADER_WIFI[1] || buf[i + 1] == HEADER_BT[1])
    }) else {
        let keep = usize::from(buf.last() == Some(&HEADER_WIFI[0]));
        return if buf.len() > keep {
            Parse::Skip(buf.len() - keep)
        } else {
            Parse::Incomplete
        };
    };
    if start > 0 {
        return Parse::Skip(start);
    }
    // header(2) + target(1) + code(2) + len(1) is the fixed prefix.
    if buf.len() < 6 {
        return Parse::Incomplete;
    }
    if buf[3..5] != CODE_HEADER {
        return Parse::Skip(1);
    }
    let data_len = usize::from(buf[5]);
    let total = 6 + data_len + 2 + TAIL.len();
    if buf.len() < total {
        return Parse::Incomplete;
    }
    let crc_bytes = &buf[6 + data_len..8 + data_len];
    let tail = &buf[8 + data_len..total];
    if verify_crc {
        // Python sends pymodbus' byte-swapped CRC (`compute_CRC(..).to_bytes(2, 'big')`),
        // i.e. the standard CRC-16/MODBUS low byte first, and checks only the second
        // byte on receive (the CRC's high byte).
        let expected_high = (crc16_modbus(&buf[3..6 + data_len]) >> 8) as u8;
        if crc_bytes[1] != expected_high {
            return Parse::Skip(1);
        }
    }
    if tail != TAIL {
        return Parse::Skip(1);
    }
    Parse::Frame {
        value: Frame {
            header: [buf[0], buf[1]],
            target: buf[2],
            data: buf[6..6 + data_len].to_vec(),
        },
        len: total,
    }
}

/// Encodes a write frame carrying a 24-bit unsigned `value`. Returns `None` if the value does not fit in 3 bytes.
pub fn encode(header: [u8; 2], target: u8, value: u32) -> Option<Vec<u8>> {
    if value > 0x00FF_FFFF {
        return None;
    }
    let v = value.to_be_bytes();
    let body = [CODE_HEADER[0], CODE_HEADER[1], 3, v[1], v[2], v[3]];
    // Low byte first, as Python's pymodbus `compute_CRC(..).to_bytes(2, 'big')` sends it.
    let crc = crc16_modbus(&body).to_le_bytes();
    let mut out = Vec::with_capacity(2 + 1 + body.len() + 2 + TAIL.len());
    out.extend_from_slice(&header);
    out.push(target);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc);
    out.extend_from_slice(&TAIL);
    Some(out)
}

/// Interprets a 2-byte RoR field: the top nibble of byte 0 is a sign marker (0xB = positive), and the low 12 bits are the magnitude. Result is in tenths.
pub fn parse_ror(data: &[u8]) -> Option<f64> {
    if data.len() != 2 {
        return None;
    }
    let magnitude = i64::from(data[0] & 0x0F) * 256 + i64::from(data[1]);
    let signed = if data[0] & 0xF0 == 0xB0 {
        magnitude
    } else {
        -magnitude
    };
    Some(signed as f64 / 10.0)
}

/// Big-endian unsigned integer of up to 8 bytes (Python `int.from_bytes(data, 'big')`).
fn be_uint(data: &[u8]) -> Option<u64> {
    if data.len() > 8 {
        return None;
    }
    Some(data.iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b)))
}

/// Python's `(2*new + old)/3` smoothing. The first value is taken as-is.
fn smooth(previous: Option<f64>, new: f64) -> f64 {
    match previous {
        None => new,
        Some(old) => (2.0 * new + old) / 3.0,
    }
}

/// Last known readings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SantokerState {
    pub board: Option<f64>,
    pub legacy_bt: Option<f64>,
    pub legacy_et: Option<f64>,
    pub bt: Option<f64>,
    pub et: Option<f64>,
    pub bt_ror: Option<f64>,
    pub et_ror: Option<f64>,
    pub ir: Option<f64>,
    pub power: Option<u64>,
    pub air: Option<u64>,
    pub drum: Option<u64>,
    charge: bool,
    dry: bool,
    fcs: bool,
    scs: bool,
    drop: bool,
}

/// A Santoker roaster reached through a [`Transport`].
pub struct SantokerDevice {
    transport: Box<dyn Transport>,
    reader: FrameReader,
    verify_crc: bool,
    header: [u8; 2],
    state: SantokerState,
    events: Vec<RoastEvent>,
}

impl SantokerDevice {
    /// `ble` selects the header used for writes before the first frame arrives.
    /// The header is adopted from incoming frames afterwards.
    pub fn new(transport: Box<dyn Transport>, ble: bool) -> Self {
        Self {
            transport,
            reader: FrameReader::new(),
            verify_crc: true,
            header: if ble { HEADER_BT } else { HEADER_WIFI },
            state: SantokerState::default(),
            events: Vec::new(),
        }
    }

    pub fn set_verify_crc(&mut self, verify: bool) {
        self.verify_crc = verify;
    }

    /// Header used for outgoing frames.
    pub fn header(&self) -> [u8; 2] {
        self.header
    }

    pub fn state(&self) -> &SantokerState {
        &self.state
    }

    /// Clears temperatures, RoR, IR and machine outputs. Legacy readings and event flags are kept, as in Python.
    pub fn reset_readings(&mut self) {
        let s = &mut self.state;
        s.board = None;
        s.bt = None;
        s.et = None;
        s.bt_ror = None;
        s.et_ror = None;
        s.ir = None;
        s.power = None;
        s.air = None;
        s.drum = None;
    }

    /// Returns the roast events seen since the last call, in the order they occurred.
    pub fn take_events(&mut self) -> Vec<RoastEvent> {
        std::mem::take(&mut self.events)
    }

    /// Applies one decoded frame (Python `register_reading`).
    pub fn register_reading(&mut self, target: u8, data: &[u8]) {
        if target == target::BT_ROR || target == target::ET_ROR {
            // RoR has its own sign encoding, so it is parsed before the generic integer path.
            if let Some(v) = parse_ror(data) {
                if target == target::BT_ROR {
                    self.state.bt_ror = Some(v);
                } else {
                    self.state.et_ror = Some(v);
                }
            }
            return;
        }
        let Some(value) = be_uint(data) else {
            return;
        };
        let tenths = value as f64 / 10.0;
        let s = &mut self.state;
        match target {
            target::BOARD => s.board = Some(tenths),
            target::LEGACY_BT => s.legacy_bt = Some(smooth(s.legacy_bt, tenths)),
            target::LEGACY_ET => s.legacy_et = Some(smooth(s.legacy_et, tenths)),
            target::BT => s.bt = Some(smooth(s.bt, tenths)),
            target::ET => s.et = Some(smooth(s.et, tenths)),
            target::IR => s.ir = Some(smooth(s.ir, tenths)),
            target::POWER => s.power = Some(value),
            target::AIR => s.air = Some(value),
            target::DRUM => s.drum = Some(value),
            target::CHARGE => Self::edge(
                &mut s.charge,
                value != 0,
                RoastEvent::Charge,
                &mut self.events,
            ),
            target::DRY => Self::edge(&mut s.dry, value != 0, RoastEvent::Dry, &mut self.events),
            target::FCS => Self::edge(
                &mut s.fcs,
                value != 0,
                RoastEvent::FcStart,
                &mut self.events,
            ),
            target::SCS => Self::edge(
                &mut s.scs,
                value != 0,
                RoastEvent::ScStart,
                &mut self.events,
            ),
            target::DROP => Self::edge(&mut s.drop, value != 0, RoastEvent::Drop, &mut self.events),
            _ => {}
        }
    }

    /// Records a flag transition, emitting the event on a rising edge only.
    fn edge(flag: &mut bool, now: bool, event: RoastEvent, events: &mut Vec<RoastEvent>) {
        if now && !*flag {
            events.push(event);
        }
        *flag = now;
    }

    /// Encodes a write frame with the current header.
    pub fn create_msg(&self, target: u8, value: u32) -> Option<Vec<u8>> {
        encode(self.header, target, value)
    }

    fn sample(&self) -> Sample {
        Sample {
            time: None,
            et: self.state.et,
            bt: self.state.bt,
            extra: Vec::new(),
        }
    }
}

impl Device for SantokerDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    /// Waits for one valid frame, applies it, and returns the current temperatures.
    fn read(&mut self) -> Result<Sample, DeviceError> {
        let verify = self.verify_crc;
        loop {
            if let Some(frame) = self.reader.next_frame(|b| parse_stream(b, verify)) {
                // Adopt the header the machine uses, so writes match it.
                self.header = frame.header;
                self.register_reading(frame.target, &frame.data);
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
            Command::SantokerSet { target, value } => {
                let frame = self.create_msg(target, value).ok_or(DeviceError::Config(
                    "santoker value does not fit in 24 bits",
                ))?;
                self.transport.write_all(&frame)?;
                Ok(())
            }
            Command::Hottop(_) => Err(DeviceError::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests {
    //! The live Python tests in `test_santoker.py` only check source text, and the
    //! behavioural ones are commented out (they re-implement the logic locally). The
    //! cases below test the real codec against the behaviour those commented tests describe.

    use super::*;
    use crate::mock::MockTransport;

    fn device() -> (SantokerDevice, MockTransport) {
        let t = MockTransport::new();
        let mut d = SantokerDevice::new(Box::new(t.clone()), false);
        d.connect().unwrap();
        (d, t)
    }

    /// Builds an incoming frame the way the machine would.
    fn incoming(header: [u8; 2], target: u8, data: &[u8]) -> Vec<u8> {
        let body = [CODE_HEADER[0], CODE_HEADER[1], data.len() as u8];
        let mut crc_input = body.to_vec();
        crc_input.extend_from_slice(data);
        let crc = crc16_modbus(&crc_input).to_le_bytes();
        let mut out = header.to_vec();
        out.push(target);
        out.extend_from_slice(&body);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc);
        out.extend_from_slice(&TAIL);
        out
    }

    // --- constants ---

    #[test]
    fn constants_match_python_source() {
        assert_eq!(HEADER_WIFI, [0xEE, 0xA5]);
        assert_eq!(HEADER_BT, [0xEE, 0xB5]);
        assert_eq!(CODE_HEADER, [0x02, 0x04]);
        assert_eq!(TAIL, [0xFF, 0xFC, 0xFF, 0xFF]);
        assert_eq!(target::BOARD, 0xF0);
        assert_eq!(target::LEGACY_BT, 0xF1);
        assert_eq!(target::BT, 0xF3);
        assert_eq!(target::ET, 0xF4);
        assert_eq!(target::BT_ROR, 0xF5);
        assert_eq!(target::IR, 0xF8);
        assert_eq!(target::POWER, 0xFA);
        assert_eq!(target::AIR, 0xCA);
        assert_eq!(target::DRUM, 0xC0);
        assert_eq!(target::CHARGE, 0x80);
        assert_eq!(target::DROP, 0x84);
    }

    #[test]
    fn header_selection_wifi_and_ble() {
        let t = MockTransport::new();
        assert_eq!(
            SantokerDevice::new(Box::new(t.clone()), false).header(),
            HEADER_WIFI
        );
        assert_eq!(SantokerDevice::new(Box::new(t), true).header(), HEADER_BT);
    }

    // --- encoding ---

    #[test]
    fn encode_value_is_big_endian_24_bit() {
        let frame = encode(HEADER_WIFI, target::POWER, 2005).unwrap();
        assert_eq!(&frame[..2], &HEADER_WIFI);
        assert_eq!(frame[2], target::POWER);
        assert_eq!(&frame[3..5], &CODE_HEADER);
        assert_eq!(frame[5], 3);
        assert_eq!(&frame[6..9], &[0x00, 0x07, 0xD5]);
        assert_eq!(&frame[frame.len() - 4..], &TAIL);
        assert_eq!(frame.len(), 2 + 1 + 2 + 1 + 3 + 2 + 4);
    }

    #[test]
    fn encode_checksum_is_valid_modbus_crc() {
        let frame = encode(HEADER_WIFI, target::DRUM, 0x12_3456).unwrap();
        let crc_pos = frame.len() - 6;
        let expected = crc16_modbus(&frame[3..6 + 3]).to_le_bytes();
        assert_eq!(&frame[crc_pos..crc_pos + 2], &expected);
    }

    /// Frame produced by the real Python `create_msg` (pymodbus CRC), captured while
    /// porting the BLE Santoker Cube: header EE B5, target FA, value 1000.
    #[test]
    fn encode_matches_python_wire_bytes() {
        let frame = encode([0xEE, 0xB5], 0xFA, 1000).unwrap();
        let hex: String = frame.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "eeb5fa0204030003e8f0c3fffcffff");
    }

    #[test]
    fn encode_rejects_values_over_24_bits() {
        assert!(encode(HEADER_WIFI, target::POWER, 0x00FF_FFFF).is_some());
        assert!(encode(HEADER_WIFI, target::POWER, 0x0100_0000).is_none());
    }

    #[test]
    fn send_command_writes_frame_with_adopted_header() {
        let (mut d, t) = device();
        // Machine answers over BLE, so the next write must use the BLE header.
        t.push_incoming(&incoming(HEADER_BT, target::BT, &[0x00, 0xC8]));
        d.read().unwrap();
        d.send_command(Command::SantokerSet {
            target: target::POWER,
            value: 1000,
        })
        .unwrap();
        let written = t.take_written();
        assert_eq!(&written[..2], &HEADER_BT);
        assert_eq!(written[2], target::POWER);
        assert_eq!(&written[6..9], &[0x00, 0x03, 0xE8]);
    }

    #[test]
    fn send_command_rejects_out_of_range_value() {
        let (mut d, t) = device();
        let err = d
            .send_command(Command::SantokerSet {
                target: target::POWER,
                value: 0x0100_0000,
            })
            .unwrap_err();
        assert!(matches!(err, DeviceError::Config(_)));
        assert!(t.written().is_empty());
    }

    #[test]
    fn send_command_rejects_hottop_command() {
        let (mut d, _) = device();
        assert!(matches!(
            d.send_command(Command::Hottop(Default::default())),
            Err(DeviceError::Unsupported)
        ));
    }

    // --- RoR ---

    #[test]
    fn ror_positive_and_negative() {
        // Positive: high nibble 0xB, magnitude 0x1F4 = 500 -> 50.0
        assert_eq!(parse_ror(&[0xB1, 0xF4]), Some(50.0));
        // Negative: high nibble not 0xB, same magnitude -> -50.0
        assert_eq!(parse_ror(&[0xA1, 0xF4]), Some(-50.0));
    }

    #[test]
    fn ror_wrong_length_ignored() {
        assert_eq!(parse_ror(&[0xB1]), None);
        assert_eq!(parse_ror(&[0xB1, 0x00, 0x00]), None);
    }

    // --- register_reading ---

    #[test]
    fn bt_and_et_are_tenths_and_smoothed() {
        let (mut d, _) = device();
        // 2005 = 200.5 C, first value taken as-is.
        d.register_reading(target::BT, &[0x07, 0xD5]);
        assert_eq!(d.state().bt, Some(200.5));
        // (2*180.3 + 200.5) / 3 = 187.0
        d.register_reading(target::BT, &1803u16.to_be_bytes());
        let bt = d.state().bt.unwrap();
        assert!((bt - (2.0 * 180.3 + 200.5) / 3.0).abs() < 1e-9);
        d.register_reading(target::ET, &1000u16.to_be_bytes());
        assert_eq!(d.state().et, Some(100.0));
    }

    #[test]
    fn board_is_not_smoothed() {
        let (mut d, _) = device();
        d.register_reading(target::BOARD, &500u16.to_be_bytes());
        d.register_reading(target::BOARD, &1000u16.to_be_bytes());
        assert_eq!(d.state().board, Some(100.0));
    }

    #[test]
    fn legacy_and_ir_are_smoothed() {
        let (mut d, _) = device();
        d.register_reading(target::LEGACY_BT, &1000u16.to_be_bytes());
        d.register_reading(target::LEGACY_BT, &1300u16.to_be_bytes());
        assert!((d.state().legacy_bt.unwrap() - (2.0 * 130.0 + 100.0) / 3.0).abs() < 1e-9);
        d.register_reading(target::LEGACY_ET, &900u16.to_be_bytes());
        assert_eq!(d.state().legacy_et, Some(90.0));
        d.register_reading(target::IR, &1500u16.to_be_bytes());
        assert_eq!(d.state().ir, Some(150.0));
    }

    #[test]
    fn ror_stored_without_smoothing() {
        let (mut d, _) = device();
        d.register_reading(target::BT_ROR, &[0xB1, 0xF4]);
        d.register_reading(target::BT_ROR, &[0xB0, 0x64]); // 100 -> 10.0
        assert_eq!(d.state().bt_ror, Some(10.0));
        d.register_reading(target::ET_ROR, &[0x90, 0x0A]); // negative: -10 -> -1.0
        assert_eq!(d.state().et_ror, Some(-1.0));
    }

    #[test]
    fn power_air_drum_are_raw_integers() {
        let (mut d, _) = device();
        d.register_reading(target::POWER, &[0x03, 0xE8]);
        d.register_reading(target::AIR, &[0x00, 0x32]);
        d.register_reading(target::DRUM, &[0x00, 0x64]);
        assert_eq!(d.state().power, Some(1000));
        assert_eq!(d.state().air, Some(50));
        assert_eq!(d.state().drum, Some(100));
    }

    #[test]
    fn events_fire_on_rising_edge_only() {
        let (mut d, _) = device();
        d.register_reading(target::CHARGE, &[1]);
        d.register_reading(target::CHARGE, &[1]); // still high, no new event
        d.register_reading(target::CHARGE, &[0]);
        d.register_reading(target::CHARGE, &[1]); // rising again
        d.register_reading(target::DRY, &[1]);
        d.register_reading(target::FCS, &[1]);
        d.register_reading(target::SCS, &[1]);
        d.register_reading(target::DROP, &[1]);
        assert_eq!(
            d.take_events(),
            vec![
                RoastEvent::Charge,
                RoastEvent::Charge,
                RoastEvent::Dry,
                RoastEvent::FcStart,
                RoastEvent::ScStart,
                RoastEvent::Drop
            ]
        );
        assert!(d.take_events().is_empty());
    }

    #[test]
    fn unknown_target_and_oversized_data_are_ignored() {
        let (mut d, _) = device();
        let before = d.state().clone();
        d.register_reading(0x99, &[1, 2]);
        d.register_reading(target::BT, &[0; 9]);
        assert_eq!(*d.state(), before);
    }

    #[test]
    fn reset_readings_keeps_legacy_and_flags() {
        let (mut d, _) = device();
        d.register_reading(target::BT, &[0x00, 0x64]);
        d.register_reading(target::LEGACY_BT, &[0x00, 0x64]);
        d.register_reading(target::CHARGE, &[1]);
        d.reset_readings();
        assert_eq!(d.state().bt, None);
        assert_eq!(d.state().legacy_bt, Some(10.0));
        // Flag is still high, so a repeat does not fire Charge again.
        d.register_reading(target::CHARGE, &[1]);
        assert_eq!(d.take_events(), vec![RoastEvent::Charge]);
    }

    // --- stream decode ---

    #[test]
    fn read_decodes_bt_frame() {
        let (mut d, t) = device();
        t.push_incoming(&incoming(HEADER_WIFI, target::BT, &[0x07, 0xD5]));
        let s = d.read().unwrap();
        assert_eq!(s.bt, Some(200.5));
        assert_eq!(s.et, None);
    }

    #[test]
    fn read_skips_bad_crc_frame() {
        let (mut d, t) = device();
        d.set_verify_crc(true);
        let mut bad = incoming(HEADER_WIFI, target::BT, &[0x00, 0x64]);
        let n = bad.len();
        bad[n - 5] ^= 0xFF; // corrupt the low CRC byte (index n-5)
        t.push_incoming(&bad);
        t.push_incoming(&incoming(HEADER_WIFI, target::ET, &[0x00, 0xC8]));
        let s = d.read().unwrap();
        assert_eq!(s.bt, None);
        assert_eq!(s.et, Some(20.0));
    }

    #[test]
    fn read_checks_only_low_crc_byte() {
        // Python compares only crc[1]. A frame with a wrong high CRC byte still passes.
        let (mut d, t) = device();
        let mut frame = incoming(HEADER_WIFI, target::BT, &[0x00, 0x64]);
        let n = frame.len();
        frame[n - 6] ^= 0xFF; // high CRC byte (index n-6); only the low byte is checked
        t.push_incoming(&frame);
        d.read().unwrap();
        assert_eq!(d.state().bt, Some(10.0));
    }

    #[test]
    fn read_rejects_bad_tail() {
        let (mut d, t) = device();
        let mut frame = incoming(HEADER_WIFI, target::BT, &[0x00, 0x64]);
        let n = frame.len();
        frame[n - 1] = 0x00;
        t.push_incoming(&frame);
        t.push_incoming(&incoming(HEADER_WIFI, target::ET, &[0x00, 0x32]));
        let s = d.read().unwrap();
        assert_eq!(s.bt, None);
        assert_eq!(s.et, Some(5.0));
    }

    #[test]
    fn parse_stream_waits_for_partial_frame() {
        // A partial frame is Incomplete, so the device keeps reading until the rest arrives.
        let frame = incoming(HEADER_WIFI, target::BT, &[0x00, 0x64]);
        assert_eq!(parse_stream(&frame[..4], true), Parse::Incomplete);
        assert_eq!(
            parse_stream(&frame[..frame.len() - 1], true),
            Parse::Incomplete
        );
        assert!(matches!(parse_stream(&frame, true), Parse::Frame { .. }));
    }

    #[test]
    fn read_times_out_without_data() {
        let (mut d, _) = device();
        assert!(matches!(
            d.read(),
            Err(DeviceError::Transport(crate::TransportError::Timeout))
        ));
    }

    #[test]
    fn parse_stream_accepts_both_headers() {
        let wifi = incoming(HEADER_WIFI, target::BT, &[0x00, 0x01]);
        let ble = incoming(HEADER_BT, target::ET, &[0x00, 0x02]);
        assert!(matches!(parse_stream(&wifi, true), Parse::Frame { .. }));
        assert!(matches!(parse_stream(&ble, true), Parse::Frame { .. }));
    }

    #[test]
    fn round_trip_encode_then_parse() {
        let frame = encode(HEADER_BT, target::AIR, 777).unwrap();
        match parse_stream(&frame, true) {
            Parse::Frame { value, len } => {
                assert_eq!(len, frame.len());
                assert_eq!(value.header, HEADER_BT);
                assert_eq!(value.target, target::AIR);
                assert_eq!(value.data, vec![0x00, 0x03, 0x09]);
            }
            other => panic!("expected frame, got {other:?}"),
        }
    }
}

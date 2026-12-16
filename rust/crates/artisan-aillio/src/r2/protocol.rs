//! Pure Aillio Bullet R2 protocol: identifiers, CRC-32 command framing, the PRS button
//! sequence, frame decoding and the JSON command dialect. Nothing here touches USB.
//!
//! The R2 streams 64-byte frames whose first byte is the frame type. Multi-byte fields
//! are little-endian. Commands carry a 4-byte CRC-32 in their last four bytes.

use serde_json::Value;

use crate::wire::{f32_at, u16_at, u32_at, u8_at};
use crate::{round1, CommandError};

pub const VID: u16 = 0x0483;
pub const PID: u16 = 0xa4cd;
pub const PROTOCOL: u8 = 2;
pub const MODEL: &str = "Aillio Bullet R2";
pub const INTERFACE: u8 = 0x01;
pub const CONFIGURATION: u8 = 0x01;
/// USB transfer timeout the Python driver uses.
pub const TIMEOUT_MS: u64 = 1000;
/// Bytes in one frame, and in one bulk read.
pub const FRAME_SIZE: usize = 64;

/// A USB device the R2 driver accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    pub vid: u16,
    pub pid: u16,
    pub protocol: u8,
    pub model: &'static str,
}

pub const VARIANTS: [Variant; 1] = [Variant {
    vid: VID,
    pid: PID,
    protocol: PROTOCOL,
    model: MODEL,
}];

pub const FRAME_TEMPERATURE: u8 = 0xA0;
pub const FRAME_FAN: u8 = 0xA1;
pub const FRAME_POWER: u8 = 0xA2;

/// Name of a frame type, for the frame kinds the Python driver names.
pub fn frame_name(kind: u8) -> Option<&'static str> {
    match kind {
        FRAME_TEMPERATURE => Some("Temperature Frame"),
        FRAME_FAN => Some("Fan Control Frame"),
        FRAME_POWER => Some("Power Frame"),
        0xA3 => Some("A3 Frame"),
        0xA4 => Some("A4 Frame"),
        _ => None,
    }
}

/// Command packets before the CRC is appended.
pub mod cmd {
    pub const PRS: [u8; 4] = [0x30, 0x01, 0x00, 0x00];
    pub const HEATER_INCR: [u8; 4] = [0x34, 0x01, 0xaa, 0xaa];
    pub const HEATER_DECR: [u8; 4] = [0x34, 0x02, 0xaa, 0xaa];
    pub const DRUM_INCR: [u8; 4] = [0x32, 0x01, 0xaa, 0xaa];
    pub const DRUM_DECR: [u8; 4] = [0x32, 0x02, 0xaa, 0xaa];
    pub const FAN_INCR: [u8; 4] = [0x31, 0x01, 0xaa, 0xaa];
    pub const FAN_DECR: [u8; 4] = [0x31, 0x02, 0xaa, 0xaa];

    /// Preheat setpoint packet: `0x35 0x00`, then the temperature big-endian.
    pub fn preheat(temp: u16) -> [u8; 4] {
        [0x35, 0x00, (temp >> 8) as u8, (temp & 0xff) as u8]
    }
}

/// Roaster state codes (`r1state` in the temperature frame).
pub mod state {
    pub const OFF: u8 = 0x00;
    pub const PH: u8 = 0x02;
    pub const STABILIZING: u8 = 0x03;
    pub const CHARGE: u8 = 0x04;
    pub const READY_TO_ROAST: u8 = 0x04;
    pub const ROASTING: u8 = 0x06;
    pub const COOLDOWN: u8 = 0x07;
    pub const COOLING: u8 = 0x08;
    pub const BACK_TO_BACK: u8 = 0x08;
    pub const SHUTDOWN: u8 = 0x09;
    pub const POWER_ON_RESET: u8 = 0x0B;
}

/// States the PRS button steps through, in order. Presses wrap around.
pub const VALID_STATES: [u8; 5] = [state::OFF, state::PH, state::CHARGE, state::ROASTING, state::COOLDOWN];

/// Label for a state code, as the Python driver builds it. Unknown codes are shown in hex.
pub fn state_label(code: u8) -> String {
    match code {
        state::OFF => "off".to_owned(),
        state::PH => "pre-heating".to_owned(),
        state::CHARGE => "charge".to_owned(),
        state::ROASTING => "roasting".to_owned(),
        state::COOLING => "cooling".to_owned(),
        state::COOLDOWN => "cooldown".to_owned(),
        state::SHUTDOWN => "shutdown".to_owned(),
        other => format!("unknown-{other:02x}"),
    }
}

/// Number of PRS presses that move the roaster from `current` to `target`. Returns 0
/// when the states are equal or either is not in [`VALID_STATES`], as Python does.
pub fn prs_presses(current: u8, target: u8) -> usize {
    if current == target {
        return 0;
    }
    let (Some(from), Some(to)) = (position(current), position(target)) else {
        return 0;
    };
    if to > from {
        to - from
    } else {
        VALID_STATES.len() - from + to
    }
}

fn position(code: u8) -> Option<usize> {
    VALID_STATES.iter().position(|&s| s == code)
}

/// The CRC-32 lookup table from the Python driver (polynomial 0x04C11DB7, MSB first).
const CRC_TABLE: [u32; 16] = [
    0x0000_0000, 0x04c1_1db7, 0x0982_3b6e, 0x0d43_26d9, 0x1304_76dc, 0x17c5_6b6b, 0x1a86_4db2,
    0x1e47_5005, 0x2608_edb8, 0x22c9_f00f, 0x2f8a_d6d6, 0x2b4b_cb61, 0x350c_9b64, 0x31cd_86d3,
    0x3c8e_a00a, 0x384f_bdbd,
];

/// One 32-bit word of the CRC: four rounds of nibble-at-a-time shifting.
fn crc32_fast(arg1: u32, arg2: u32) -> u32 {
    let mut value = arg1 ^ arg2;
    for _ in 0..4 {
        let index = (value >> 28) as usize;
        value = (value << 4) ^ CRC_TABLE[index];
    }
    value
}

/// The device's CRC-32 over `data`, with the last four bytes treated as zero.
///
/// The data is read as big-endian 32-bit words (a short final word is read as its
/// own bytes). Input shorter than four bytes is replaced by four zero bytes, which
/// is what the Python slice assignment does.
pub fn crc32(data: &[u8]) -> u32 {
    let mut copy = data.to_vec();
    let len = copy.len();
    if len >= 4 {
        copy[len - 4..].fill(0);
    } else {
        copy = vec![0; 4];
    }
    let mut result = 0xffff_ffffu32;
    for chunk in copy.chunks(4) {
        let word = chunk
            .iter()
            .fold(0u32, |acc, &byte| (acc << 8) | u32::from(byte));
        result = crc32_fast(result, word);
    }
    result
}

/// Appends the CRC-32 (little-endian) to a command. The result is `command.len() + 4` bytes.
pub fn prepare_command(command: &[u8]) -> Vec<u8> {
    let mut framed = command.to_vec();
    framed.extend_from_slice(&[0; 4]);
    let crc = crc32(&framed);
    let len = framed.len();
    framed[len - 4..].copy_from_slice(&crc.to_le_bytes());
    framed
}

/// Bean and drum temperatures, airflow, and roaster settings (frame `0xA0`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TemperatureFrame {
    /// Bean temperature from the IBTS probe (`BT`).
    pub ibts_bean_temp: f64,
    pub ibts_bean_temp_rate: f64,
    pub ibts_ambient_temp: f64,
    /// Bean probe temperature (`DT`).
    pub bean_probe_temp: f64,
    pub bean_probe_temp_rate: f64,
    pub energy_used_this_roast: f64,
    pub differential_air_pressure: f64,
    pub exhaust_fan_rpm: u16,
    pub inlet_air_temp: f64,
    pub hot_air_temp: f64,
    /// Exhaust air temperature (the Python `exitt`).
    pub exhaust_air_temp: f64,
    pub absolute_atmospheric_pressure: f64,
    pub humidity_roaster: f64,
    pub humidity_temp: f64,
    pub minutes: u8,
    pub button_crack_mark: u8,
    pub seconds: u8,
    /// Heater setpoint (`PSet`).
    pub heater: u8,
    /// Fan setpoint (`FSet`).
    pub fan: u8,
    /// Hot-air setpoint (`HASet`).
    pub ha_set: u8,
    /// Drum setpoint (`DSet`).
    pub drum: u8,
    pub r_count: u8,
    pub fc_sample_index: u8,
    pub fc_number_cracks: u8,
    pub roasting_method: u8,
    pub status: u8,
    /// Roaster state code (`StateMachine`); see [`state`].
    pub state: u8,
}

/// Fan and blower duties, speeds, errors and the button bits (frame `0xA1`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FanFrame {
    pub error_counts: u8,
    pub extra_u8_1: u8,
    pub extra_u8_2: u8,
    pub extra_u8_3: u8,
    pub error_category1: u8,
    pub error_type1: u8,
    pub error_info1: u8,
    pub error_value1: u8,
    pub error_category2: u8,
    pub error_type2: u8,
    pub error_info2: u8,
    pub error_value2: u8,
    pub coil_fan1_duty: u16,
    pub coil_fan2_duty: u16,
    pub induction_fan1_duty: u16,
    pub induction_fan2_duty: u16,
    pub induction_blower_duty: u16,
    pub icf1_fan_duty: u16,
    pub exhaust_blower_duty: u16,
    pub vibrator_motor_duty: u16,
    pub reserved_u16_1: u16,
    /// Coil fan 1 speed (`CoilFan1Rpm`).
    pub coil_fan: u16,
    /// Coil fan 2 speed (`CoilFan2Rpm`).
    pub coil_fan2: u16,
    pub induction_fan1_rpm: u16,
    pub induction_fan2_rpm: u16,
    pub induction_blower_rpm: u16,
    pub icf1_fan_rpm: u16,
    pub ibts_fan_rpm: u16,
    pub roast_drum_rpm: u16,
    pub reserved_u16_3: u16,
    pub control_board_critical: u16,
    /// Raw button bits.
    pub buttons: u16,
}

/// Electrical readings (frame `0xA2`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PowerFrame {
    pub power_setpoint_watt: u16,
    pub line_frequency_hz: f64,
    pub igbt_frequency_hz: u16,
    pub igbt_error: u16,
    pub igbt_temp1: f64,
    pub igbt_temp2: f64,
    pub state_runtime: u16,
    pub status_register: u16,
    pub status_error: u16,
    pub active_power: f64,
    pub reactive_power: f64,
    pub apparent_power: f64,
    pub voltage_rms: f64,
    pub current_rms: f64,
    pub accumulator_energy: u16,
    pub extra_u16_1: u16,
    pub extra_u16_2: u16,
    pub extra_u16_3: u16,
    pub extra_u16_4: u16,
    pub extra_u8_5: u8,
    pub extra_u8_6: u8,
    pub extra_u32_7: u32,
    pub extra_f32_8: f64,
    pub extra_f32_9: f64,
    pub extra_f32_10: f64,
}

/// One decoded frame. Frame types the driver does not parse are [`Frame::Other`].
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Temperature(TemperatureFrame),
    Fan(FanFrame),
    Power(PowerFrame),
    Other(u8),
}

/// Decodes a 64-byte frame. Returns `None` for any other length.
pub fn parse_frame(data: &[u8]) -> Option<Frame> {
    if data.len() != FRAME_SIZE {
        return None;
    }
    Some(match data[0] {
        FRAME_TEMPERATURE => Frame::Temperature(parse_temperature(data)),
        FRAME_FAN => Frame::Fan(parse_fan(data)),
        FRAME_POWER => Frame::Power(parse_power(data)),
        other => Frame::Other(other),
    })
}

/// `u16 / 10` as the device scales tenths.
fn tenths(data: &[u8], at: usize) -> f64 {
    f64::from(u16_at(data, at)) / 10.0
}

fn parse_temperature(d: &[u8]) -> TemperatureFrame {
    TemperatureFrame {
        ibts_bean_temp: round1(f32_at(d, 4)),
        ibts_bean_temp_rate: round1(f32_at(d, 8)),
        ibts_ambient_temp: f32_at(d, 12),
        bean_probe_temp: round1(f32_at(d, 16)),
        bean_probe_temp_rate: f32_at(d, 20),
        energy_used_this_roast: f32_at(d, 24),
        differential_air_pressure: f32_at(d, 28),
        exhaust_fan_rpm: u16_at(d, 32),
        inlet_air_temp: tenths(d, 34),
        hot_air_temp: tenths(d, 36),
        exhaust_air_temp: tenths(d, 38),
        absolute_atmospheric_pressure: tenths(d, 40),
        humidity_roaster: tenths(d, 42),
        humidity_temp: tenths(d, 44),
        minutes: u8_at(d, 46),
        button_crack_mark: u8_at(d, 47),
        seconds: u8_at(d, 48),
        heater: u8_at(d, 50),
        fan: u8_at(d, 51),
        ha_set: u8_at(d, 52),
        drum: u8_at(d, 53),
        r_count: u8_at(d, 54),
        fc_sample_index: u8_at(d, 55),
        fc_number_cracks: u8_at(d, 56),
        roasting_method: u8_at(d, 57),
        status: u8_at(d, 58),
        state: u8_at(d, 59),
    }
}

fn parse_fan(d: &[u8]) -> FanFrame {
    FanFrame {
        error_counts: u8_at(d, 4),
        extra_u8_1: u8_at(d, 5),
        extra_u8_2: u8_at(d, 6),
        extra_u8_3: u8_at(d, 7),
        error_category1: u8_at(d, 8),
        error_type1: u8_at(d, 9),
        error_info1: u8_at(d, 10),
        error_value1: u8_at(d, 11),
        error_category2: u8_at(d, 12),
        error_type2: u8_at(d, 13),
        error_info2: u8_at(d, 14),
        error_value2: u8_at(d, 15),
        coil_fan1_duty: u16_at(d, 16),
        coil_fan2_duty: u16_at(d, 18),
        induction_fan1_duty: u16_at(d, 20),
        induction_fan2_duty: u16_at(d, 22),
        induction_blower_duty: u16_at(d, 24),
        icf1_fan_duty: u16_at(d, 26),
        exhaust_blower_duty: u16_at(d, 28),
        vibrator_motor_duty: u16_at(d, 30),
        reserved_u16_1: u16_at(d, 32),
        coil_fan: u16_at(d, 34),
        coil_fan2: u16_at(d, 36),
        induction_fan1_rpm: u16_at(d, 38),
        induction_fan2_rpm: u16_at(d, 40),
        induction_blower_rpm: u16_at(d, 42),
        icf1_fan_rpm: u16_at(d, 44),
        ibts_fan_rpm: u16_at(d, 46),
        roast_drum_rpm: u16_at(d, 48),
        reserved_u16_3: u16_at(d, 50),
        control_board_critical: u16_at(d, 52),
        buttons: u16_at(d, 58),
    }
}

fn parse_power(d: &[u8]) -> PowerFrame {
    PowerFrame {
        power_setpoint_watt: u16_at(d, 4),
        line_frequency_hz: f64::from(u16_at(d, 6)) / 100.0,
        igbt_frequency_hz: u16_at(d, 8),
        igbt_error: u16_at(d, 10),
        igbt_temp1: tenths(d, 12),
        igbt_temp2: tenths(d, 14),
        state_runtime: u16_at(d, 16),
        status_register: u16_at(d, 18),
        status_error: u16_at(d, 20),
        active_power: tenths(d, 22),
        reactive_power: tenths(d, 24),
        apparent_power: tenths(d, 26),
        voltage_rms: tenths(d, 28),
        current_rms: f64::from(u16_at(d, 30)) / 1000.0,
        accumulator_energy: u16_at(d, 32),
        extra_u16_1: u16_at(d, 34),
        extra_u16_2: u16_at(d, 36),
        extra_u16_3: u16_at(d, 38),
        extra_u16_4: u16_at(d, 40),
        extra_u8_5: u8_at(d, 42),
        extra_u8_6: u8_at(d, 43),
        extra_u32_7: u32_at(d, 44),
        extra_f32_8: f32_at(d, 48),
        extra_f32_9: f32_at(d, 52),
        extra_f32_10: f32_at(d, 56),
    }
}

/// A parsed command from the JSON text interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Prs,
    Start,
    DoPreheat,
    Drop,
    CoolEnd,
    Preheat(i64),
    Fan(i64),
    Heater(i64),
    Drum(i64),
    /// Accepted and ignored, as in the Python driver (`reset`, `on`, `off`, `sync`,
    /// `charge`, `dryend`, `fcstart`, `fcend`, `scstart`, `scend`).
    Ignored,
    /// A command name the driver does not know (lowercased).
    Unknown(String),
}

/// Parses the JSON text command, e.g. `{"command": "heater", "value": 7}`, optionally
/// wrapped as `send({...})`. Names are case-insensitive. A missing `value` is 0.
pub fn parse_command(text: &str) -> Result<Request, CommandError> {
    let body = text
        .strip_prefix("send(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(text);
    let json: Value =
        serde_json::from_str(body).map_err(|e| CommandError::Malformed(e.to_string()))?;
    let object = json
        .as_object()
        .ok_or_else(|| CommandError::Malformed("expected a JSON object".to_owned()))?;

    let name = match object.get("command") {
        None => String::new(),
        Some(Value::String(name)) => name.trim().to_lowercase(),
        Some(_) => {
            return Err(CommandError::Malformed(
                "command must be a string".to_owned(),
            ))
        }
    };
    let value = || int_value(object.get("value"));

    Ok(match name.as_str() {
        "prs" => Request::Prs,
        "start" => Request::Start,
        "dopreheat" => Request::DoPreheat,
        "drop" => Request::Drop,
        "coolend" => Request::CoolEnd,
        "preheat" => Request::Preheat(value()?),
        "fan" => Request::Fan(value()?),
        "heater" => Request::Heater(value()?),
        "drum" => Request::Drum(value()?),
        "reset" | "on" | "off" | "sync" | "charge" | "dryend" | "fcstart" | "fcend"
        | "scstart" | "scend" => Request::Ignored,
        _ => Request::Unknown(name),
    })
}

/// Python `int(value)` for the JSON value, with a missing value counting as 0.
fn int_value(value: Option<&Value>) -> Result<i64, CommandError> {
    let malformed = || CommandError::Malformed("value must be a number".to_owned());
    match value {
        None => Ok(0),
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .ok_or_else(malformed),
        Some(Value::String(s)) => s.trim().parse::<i64>().map_err(|_| malformed()),
        Some(Value::Bool(b)) => Ok(i64::from(*b)),
        Some(_) => Err(malformed()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A zeroed 64-byte frame whose first byte is `kind`.
    pub(crate) fn frame(kind: u8) -> Vec<u8> {
        let mut f = vec![0u8; FRAME_SIZE];
        f[0] = kind;
        f
    }

    pub(crate) fn put(f: &mut [u8], at: usize, bytes: &[u8]) {
        f[at..at + bytes.len()].copy_from_slice(bytes);
    }

    #[test]
    fn usb_identity_and_timing() {
        assert_eq!(VID, 0x0483);
        assert_eq!(PID, 0xa4cd);
        assert_eq!(INTERFACE, 0x01);
        assert_eq!(CONFIGURATION, 0x01);
        assert_eq!(TIMEOUT_MS, 1000);
        assert_eq!(FRAME_SIZE, 64);
        assert_eq!(VARIANTS.len(), 1);
        assert_eq!(VARIANTS[0].vid, 0x0483);
        assert_eq!(VARIANTS[0].pid, 0xa4cd);
        assert_eq!(VARIANTS[0].protocol, 2);
        assert_eq!(VARIANTS[0].model, "Aillio Bullet R2");
    }

    #[test]
    fn frame_type_names() {
        assert_eq!(frame_name(0xA0), Some("Temperature Frame"));
        assert_eq!(frame_name(0xA1), Some("Fan Control Frame"));
        assert_eq!(frame_name(0xA2), Some("Power Frame"));
        assert_eq!(frame_name(0xA3), Some("A3 Frame"));
        assert_eq!(frame_name(0xA4), Some("A4 Frame"));
        assert_eq!(frame_name(0x00), None);
    }

    #[test]
    fn state_codes_and_prs_sequence() {
        assert_eq!(state::OFF, 0x00);
        assert_eq!(state::PH, 0x02);
        assert_eq!(state::STABILIZING, 0x03);
        assert_eq!(state::CHARGE, 0x04);
        assert_eq!(state::READY_TO_ROAST, state::CHARGE);
        assert_eq!(state::ROASTING, 0x06);
        assert_eq!(state::COOLDOWN, 0x07);
        assert_eq!(state::COOLING, 0x08);
        assert_eq!(state::BACK_TO_BACK, state::COOLING);
        assert_eq!(state::SHUTDOWN, 0x09);
        assert_eq!(state::POWER_ON_RESET, 0x0B);
        assert_eq!(VALID_STATES, [0x00, 0x02, 0x04, 0x06, 0x07]);
    }

    #[test]
    fn state_labels() {
        assert_eq!(state_label(0x00), "off");
        assert_eq!(state_label(0x02), "pre-heating");
        assert_eq!(state_label(0x04), "charge");
        assert_eq!(state_label(0x06), "roasting");
        assert_eq!(state_label(0x07), "cooldown");
        assert_eq!(state_label(0x08), "cooling");
        assert_eq!(state_label(0x09), "shutdown");
        assert_eq!(state_label(0xFF), "unknown-ff");
        assert_eq!(state_label(0x03), "unknown-03");
    }

    #[test]
    fn prs_presses_walk_the_sequence_and_wrap() {
        assert_eq!(prs_presses(0x00, 0x02), 1, "OFF to PH");
        assert_eq!(prs_presses(0x02, 0x06), 2, "PH to ROASTING");
        assert_eq!(prs_presses(0x07, 0x00), 1, "COOLDOWN to OFF wraps");
        assert_eq!(prs_presses(0x06, 0x02), 3, "ROASTING to PH wraps");
        assert_eq!(prs_presses(0x04, 0x04), 0, "same state");
        assert_eq!(prs_presses(0xFF, 0x02), 0, "invalid current state");
        assert_eq!(prs_presses(0x00, 0x08), 0, "COOLING is not in the sequence");
    }

    #[test]
    fn crc_lookup_table_values() {
        assert_eq!(CRC_TABLE.len(), 16);
        assert_eq!(CRC_TABLE[0], 0x0000_0000);
        assert_eq!(CRC_TABLE[1], 0x04C1_1DB7);
        assert_eq!(CRC_TABLE[15], 0x384F_BDBD);
    }

    #[test]
    fn crc32_fast_known_values() {
        // Values computed from the Python crc32_fast.
        assert_eq!(crc32_fast(0xFFFF_FFFF, 0x1234_5678), 0x215A_7A2D);
        assert_eq!(crc32_fast(0x0000_0000, 0xABCD_EF00), 0xD9CB_E475);
        assert_eq!(crc32_fast(0xFFFF_FFFF, 0x0000_0000), 0x00B7_647D);
    }

    #[test]
    fn crc32_matches_python_known_answers() {
        // Vectors from the Python calculate_crc32.
        assert_eq!(crc32(&[0x30, 0x02, 0, 0, 0x12, 0x34, 0x56, 0x78]), 0xD948_EF27);
        assert_eq!(crc32(&[0, 0, 0, 0]), 0x00B7_647D);
        assert_eq!(crc32(&[1, 2, 3]), 0x00B7_647D, "short input becomes four zeros");
        assert_eq!(crc32(&[1, 2, 3, 4, 5]), 0x1B69_47CC);
    }

    #[test]
    fn prepare_command_appends_little_endian_crc() {
        // Python prepare_command outputs, command bytes then CRC bytes.
        assert_eq!(prepare_command(&cmd::HEATER_INCR), hex("3401aaaa90e5e4f1"));
        assert_eq!(prepare_command(&cmd::HEATER_DECR), hex("3402aaaa19108df3"));
        assert_eq!(prepare_command(&cmd::DRUM_INCR), hex("3201aaaa4c810b31"));
        assert_eq!(prepare_command(&cmd::DRUM_DECR), hex("3202aaaac5746233"));
        assert_eq!(prepare_command(&cmd::FAN_INCR), hex("3101aaaa22337c51"));
        assert_eq!(prepare_command(&cmd::FAN_DECR), hex("3102aaaaabc61553"));
        assert_eq!(prepare_command(&cmd::PRS), hex("30010000ae1a21db"));
        assert_eq!(prepare_command(&[0x30, 0x02]), hex("300227ef48d9"));
        assert_eq!(prepare_command(&cmd::HEATER_INCR).len(), 8);
    }

    #[test]
    fn preheat_command_encoding() {
        assert_eq!(cmd::preheat(250), [0x35, 0x00, 0x00, 0xFA]);
        assert_eq!(cmd::preheat(300), [0x35, 0x00, 0x01, 0x2C]);
        assert_eq!(prepare_command(&cmd::preheat(250)), hex("350000fa444b53dc"));
        assert_eq!(prepare_command(&cmd::preheat(300)), hex("3500012cc38c5705"));
    }

    #[test]
    fn parse_frame_rejects_wrong_length_and_names_unknown_kinds() {
        assert!(parse_frame(&[0xA0; 63]).is_none());
        assert_eq!(parse_frame(&frame(0xA3)), Some(Frame::Other(0xA3)));
        assert_eq!(parse_frame(&frame(0xFF)), Some(Frame::Other(0xFF)));
    }

    #[test]
    fn temperature_frame_fields_and_scaling() {
        let mut f = frame(FRAME_TEMPERATURE);
        put(&mut f, 4, &200.46f32.to_le_bytes()); // ibts_bean_temp (rounded)
        put(&mut f, 8, &2.25f32.to_le_bytes()); // ibts_bean_temp_rate (tie to even)
        put(&mut f, 12, &25.5f32.to_le_bytes()); // ibts_ambient_temp (raw)
        put(&mut f, 16, &195.04f32.to_le_bytes()); // bean_probe_temp (rounded)
        put(&mut f, 20, &1.75f32.to_le_bytes()); // bean_probe_temp_rate (raw)
        put(&mut f, 24, &1500.0f32.to_le_bytes()); // energy_used_this_roast (raw)
        put(&mut f, 32, &1234u16.to_le_bytes()); // exhaust_fan_rpm
        put(&mut f, 34, &2500u16.to_le_bytes()); // inlet /10
        put(&mut f, 36, &2100u16.to_le_bytes()); // hot air /10
        put(&mut f, 38, &1800u16.to_le_bytes()); // exhaust air /10
        put(&mut f, 42, &455u16.to_le_bytes()); // humidity /10
        f[46] = 3;
        f[47] = 4;
        f[48] = 42;
        f[50] = 7; // heater
        f[51] = 5; // fan
        f[52] = 1;
        f[53] = 6; // drum
        f[54] = 2;
        f[55] = 9;
        f[56] = 15; // cracks
        f[57] = 1;
        f[58] = 8;
        f[59] = state::ROASTING;

        let Some(Frame::Temperature(t)) = parse_frame(&f) else {
            panic!("temperature frame expected");
        };
        assert_eq!(t.ibts_bean_temp, 200.5);
        assert_eq!(t.ibts_bean_temp_rate, 2.2);
        assert_eq!(t.ibts_ambient_temp, f64::from(25.5f32));
        assert_eq!(t.bean_probe_temp, 195.0);
        assert_eq!(t.bean_probe_temp_rate, f64::from(1.75f32));
        assert_eq!(t.energy_used_this_roast, 1500.0);
        assert_eq!(t.exhaust_fan_rpm, 1234);
        assert_eq!(t.inlet_air_temp, 250.0);
        assert_eq!(t.hot_air_temp, 210.0);
        assert_eq!(t.exhaust_air_temp, 180.0);
        assert_eq!(t.humidity_roaster, 45.5);
        assert_eq!((t.minutes, t.button_crack_mark, t.seconds), (3, 4, 42));
        assert_eq!((t.heater, t.fan, t.drum), (7, 5, 6));
        assert_eq!((t.fc_sample_index, t.fc_number_cracks), (9, 15));
        assert_eq!(t.state, state::ROASTING);
    }

    #[test]
    fn fan_frame_fields_and_buttons() {
        let mut f = frame(FRAME_FAN);
        f[4] = 2; // error_counts
        put(&mut f, 16, &100u16.to_le_bytes()); // coil_fan1_duty
        put(&mut f, 34, &3450u16.to_le_bytes()); // coil_fan
        put(&mut f, 36, &3300u16.to_le_bytes()); // coil_fan2
        put(&mut f, 48, &900u16.to_le_bytes()); // roast_drum_rpm
        put(&mut f, 58, &0x0005u16.to_le_bytes()); // buttons
        let Some(Frame::Fan(fan)) = parse_frame(&f) else {
            panic!("fan frame expected");
        };
        assert_eq!(fan.error_counts, 2);
        assert_eq!(fan.coil_fan1_duty, 100);
        assert_eq!(fan.coil_fan, 3450);
        assert_eq!(fan.coil_fan2, 3300);
        assert_eq!(fan.roast_drum_rpm, 900);
        assert_eq!(fan.buttons, 5);
    }

    #[test]
    fn power_frame_scaling_factors() {
        let mut f = frame(FRAME_POWER);
        put(&mut f, 4, &1500u16.to_le_bytes()); // power setpoint (raw)
        put(&mut f, 6, &5000u16.to_le_bytes()); // line frequency /100
        put(&mut f, 12, &2500u16.to_le_bytes()); // igbt temp /10
        put(&mut f, 22, &2500u16.to_le_bytes()); // active power /10
        put(&mut f, 28, &2400u16.to_le_bytes()); // voltage /10
        put(&mut f, 30, &1500u16.to_le_bytes()); // current /1000
        put(&mut f, 44, &7u32.to_le_bytes());
        let Some(Frame::Power(p)) = parse_frame(&f) else {
            panic!("power frame expected");
        };
        assert_eq!(p.power_setpoint_watt, 1500);
        assert_eq!(p.line_frequency_hz, 50.0);
        assert_eq!(p.igbt_temp1, 250.0);
        assert_eq!(p.active_power, 250.0);
        assert_eq!(p.voltage_rms, 240.0);
        assert_eq!(p.current_rms, 1.5);
        assert_eq!(p.extra_u32_7, 7);
    }

    #[test]
    fn parse_command_accepts_plain_and_wrapped_json() {
        assert_eq!(parse_command(r#"{"command": "prs"}"#).unwrap(), Request::Prs);
        assert_eq!(
            parse_command(r#"send({"command": "heater", "value": 7})"#).unwrap(),
            Request::Heater(7)
        );
        assert_eq!(
            parse_command(r#"{"command": "FAN", "value": 10}"#).unwrap(),
            Request::Fan(10)
        );
        assert_eq!(
            parse_command(r#"{"command": "preheat", "value": "250"}"#).unwrap(),
            Request::Preheat(250)
        );
        assert_eq!(
            parse_command(r#"{"command": "drum", "value": 4.9}"#).unwrap(),
            Request::Drum(4),
            "float values truncate like int()"
        );
        assert_eq!(
            parse_command(r#"{"command": "fan"}"#).unwrap(),
            Request::Fan(0),
            "missing value defaults to 0"
        );
    }

    #[test]
    fn parse_command_names() {
        for name in ["reset", "on", "off", "sync", "charge", "dryend", "fcstart", "fcend", "scstart", "scend"] {
            assert_eq!(
                parse_command(&format!(r#"{{"command": "{name}"}}"#)).unwrap(),
                Request::Ignored
            );
        }
        assert_eq!(parse_command(r#"{"command": "start"}"#).unwrap(), Request::Start);
        assert_eq!(parse_command(r#"{"command": "dopreheat"}"#).unwrap(), Request::DoPreheat);
        assert_eq!(parse_command(r#"{"command": "drop"}"#).unwrap(), Request::Drop);
        assert_eq!(parse_command(r#"{"command": "coolend"}"#).unwrap(), Request::CoolEnd);
        assert_eq!(
            parse_command(r#"{"command": "Jump"}"#).unwrap(),
            Request::Unknown("jump".to_owned())
        );
        assert_eq!(
            parse_command(r#"{}"#).unwrap(),
            Request::Unknown(String::new()),
            "missing command is the empty name"
        );
    }

    #[test]
    fn parse_command_rejects_malformed_input() {
        assert!(matches!(
            parse_command("invalid json"),
            Err(CommandError::Malformed(_))
        ));
        assert!(matches!(parse_command("[1, 2]"), Err(CommandError::Malformed(_))));
        assert!(matches!(
            parse_command(r#"{"command": 5}"#),
            Err(CommandError::Malformed(_))
        ));
        assert!(matches!(
            parse_command(r#"{"command": "heater", "value": "abc"}"#),
            Err(CommandError::Malformed(_))
        ));
        assert!(matches!(
            parse_command(r#"{"command": "heater", "value": null}"#),
            Err(CommandError::Malformed(_))
        ));
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
            .collect()
    }
}

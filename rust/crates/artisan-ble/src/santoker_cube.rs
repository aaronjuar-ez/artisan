//! Santoker Cube (RFstar) BLE roaster codec. Port of `SantokerCube_BLE` and the BLE path of
//! `Santoker` in `artisanlib/santoker.py`.
//!
//! The device uses the Nordic UART service. Its notifications carry a byte stream of frames:
//!
//! ```text
//! HEADER(2) | target(1) | CODE_HEADER(2) | len(1) | data(len) | crc16(2) | TAIL(4)
//! ```
//!
//! [`SantokerCube::feed`] accepts notifications in arrival order and keeps any partial frame
//! between calls, as the Python `read_msg` does over its stream reader. Values are big-endian
//! unsigned integers. Temperatures are in tenths of a degree; BT, ET, legacy BT/ET and IR are
//! smoothed with `(2*new + old) / 3`.
//!
//! Framing rules, as in the Python code:
//!
//! * bytes before `0xEE` are discarded; an unknown second header byte drops the two bytes read;
//! * the second header byte selects the header used for outgoing messages (BT or WiFi);
//! * a wrong code header drops the bytes read so far;
//! * only the second CRC byte is checked (`crc16_modbus` of code header, length and data,
//!   transmitted little-endian);
//! * a frame with a wrong tail is consumed but not decoded.
//!
//! The BLE link is not part of this codec. The host performs the writes returned by
//! [`SantokerCube::send_msg`].

use uuid::{uuid, Uuid};

use crate::{chunked_writes, BleDevice, NameSpec, Reading, ServiceSpec, Write, DEFAULT_WRITE_CHUNK};

pub const NAME: &str = "SANTOKER";
pub const SERVICE: Uuid = uuid!("6e400001-b5a3-f393-e0a9-e50e24dcca9e");
pub const NOTIFY: Uuid = uuid!("6e400003-b5a3-f393-e0a9-e50e24dcca9e");
pub const WRITE: Uuid = uuid!("6e400002-b5a3-f393-e0a9-e50e24dcca9e");

pub const HEADER_WIFI: [u8; 2] = [0xEE, 0xA5];
pub const HEADER_BT: [u8; 2] = [0xEE, 0xB5];
pub const CODE_HEADER: [u8; 2] = [0x02, 0x04];
pub const TAIL: [u8; 4] = [0xFF, 0xFC, 0xFF, 0xFF];
const START: u8 = 0xEE;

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

pub static SERVICES: &[ServiceSpec] = &[ServiceSpec {
    service: Some(SERVICE),
    names: &[NameSpec {
        prefix: NAME,
        manufacturer_key: None,
    }],
    notify: &[NOTIFY],
    write: &[WRITE],
}];

/// Roast milestones, reported on the rising edge of their flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoastEvent {
    Charge,
    Dry,
    FcStart,
    ScStart,
    Drop,
}

/// Decoded values other than BT and ET, which are reported as [`Reading::BeanTemperature`] and
/// [`Reading::EnvironmentTemperature`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Board temperature in degrees Celsius.
    Board(f64),
    /// Legacy bean temperature in degrees Celsius, smoothed.
    LegacyBeanTemperature(f64),
    /// Legacy environment temperature in degrees Celsius, smoothed.
    LegacyEnvironmentTemperature(f64),
    /// IR temperature in degrees Celsius, smoothed.
    InfraRed(f64),
    /// Bean temperature rate of rise in degrees per minute (not smoothed).
    BeanTemperatureRoR(f64),
    /// Environment temperature rate of rise in degrees per minute (not smoothed).
    EnvironmentTemperatureRoR(f64),
    /// Heater power, as sent by the device.
    Power(u64),
    /// Fan (air) speed in percent, as sent by the device.
    Air(u64),
    /// Drum speed in percent, as sent by the device.
    Drum(u64),
    /// A roast milestone: emitted once per rising edge.
    Roast(RoastEvent),
}

/// Stateful codec. Feed every notification into [`BleDevice::feed`] in order.
#[derive(Debug, Clone, PartialEq)]
pub struct SantokerCube {
    /// Header used for outgoing messages. Follows the header of the last received frame.
    header: [u8; 2],
    /// Unconsumed bytes of the stream, starting at the next candidate frame.
    buf: Vec<u8>,
    bt: Option<f64>,
    et: Option<f64>,
    legacy_bt: Option<f64>,
    legacy_et: Option<f64>,
    ir: Option<f64>,
    board: Option<f64>,
    bt_ror: Option<f64>,
    et_ror: Option<f64>,
    power: Option<u64>,
    air: Option<u64>,
    drum: Option<u64>,
    charge: bool,
    dry: bool,
    fcs: bool,
    scs: bool,
    drop: bool,
}

impl Default for SantokerCube {
    fn default() -> Self {
        Self::new()
    }
}

impl SantokerCube {
    /// Starts with the BT header, as the Python BLE variant does.
    pub fn new() -> Self {
        Self {
            header: HEADER_BT,
            buf: Vec::new(),
            bt: None,
            et: None,
            legacy_bt: None,
            legacy_et: None,
            ir: None,
            board: None,
            bt_ror: None,
            et_ror: None,
            power: None,
            air: None,
            drum: None,
            charge: false,
            dry: false,
            fcs: false,
            scs: false,
            drop: false,
        }
    }

    /// Header used for outgoing messages.
    pub fn header(&self) -> [u8; 2] {
        self.header
    }

    pub fn bean_temperature(&self) -> Option<f64> {
        self.bt
    }

    pub fn environment_temperature(&self) -> Option<f64> {
        self.et
    }

    pub fn legacy_bean_temperature(&self) -> Option<f64> {
        self.legacy_bt
    }

    pub fn legacy_environment_temperature(&self) -> Option<f64> {
        self.legacy_et
    }

    pub fn infrared(&self) -> Option<f64> {
        self.ir
    }

    pub fn board(&self) -> Option<f64> {
        self.board
    }

    pub fn bean_ror(&self) -> Option<f64> {
        self.bt_ror
    }

    pub fn environment_ror(&self) -> Option<f64> {
        self.et_ror
    }

    pub fn power(&self) -> Option<u64> {
        self.power
    }

    pub fn air(&self) -> Option<u64> {
        self.air
    }

    pub fn drum(&self) -> Option<u64> {
        self.drum
    }

    /// Clears the readings the device reports as values (`resetReadings`). The legacy readings
    /// are kept, as in the Python code.
    pub fn reset_readings(&mut self) {
        self.board = None;
        self.bt = None;
        self.et = None;
        self.bt_ror = None;
        self.et_ror = None;
        self.ir = None;
        self.power = None;
        self.air = None;
        self.drum = None;
    }

    /// Builds the frame for a write of a 24-bit unsigned `value` to `target` (`create_msg`).
    /// Returns `None` if the value does not fit in three bytes.
    pub fn command_frame(&self, target: u8, value: u32) -> Option<Vec<u8>> {
        if value > 0x00FF_FFFF {
            return None;
        }
        let v = value.to_be_bytes();
        let body = [CODE_HEADER[0], CODE_HEADER[1], 3, v[1], v[2], v[3]];
        let crc = crc16_modbus(&body).to_le_bytes();
        let mut out = Vec::with_capacity(self.header.len() + 1 + body.len() + crc.len() + TAIL.len());
        out.extend_from_slice(&self.header);
        out.push(target);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc);
        out.extend_from_slice(&TAIL);
        Some(out)
    }

    /// Writes for a `send_msg(target, value)` call, split into 20-byte chunks without response.
    /// Returns `None` if the value does not fit in three bytes.
    pub fn send_msg(&self, target: u8, value: u32) -> Option<Vec<Write>> {
        let frame = self.command_frame(target, value)?;
        Some(chunked_writes(WRITE, &frame, DEFAULT_WRITE_CHUNK))
    }

    /// Consumes as many complete frames from the buffer as possible. Mirrors `read_msg`.
    fn process(&mut self, data: &[u8]) -> Vec<Reading> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            // readuntil(header[0]): discard everything before the next start byte.
            let Some(start) = self.buf.iter().position(|&b| b == START) else {
                self.buf.clear();
                break;
            };
            self.buf.drain(..start);
            if self.buf.len() < 2 {
                break;
            }
            let snd = self.buf[1];
            if snd != HEADER_BT[1] && snd != HEADER_WIFI[1] {
                self.buf.drain(..2);
                continue;
            }
            self.header = [START, snd];
            if self.buf.len() < 5 {
                break;
            }
            if self.buf[3..5] != CODE_HEADER {
                self.buf.drain(..5);
                continue;
            }
            if self.buf.len() < 6 {
                break;
            }
            let tgt = self.buf[2];
            let len = usize::from(self.buf[5]);
            let crc_end = 8 + len;
            if self.buf.len() < crc_end {
                break;
            }
            // Only the second CRC byte is checked. It is the high byte of the Modbus CRC, which
            // is transmitted second in little-endian order.
            let crc = crc16_modbus(&self.buf[3..6 + len]).to_le_bytes();
            if self.buf[7 + len] != crc[1] {
                self.buf.drain(..crc_end);
                continue;
            }
            let tail_end = crc_end + TAIL.len();
            if self.buf.len() < tail_end {
                break;
            }
            let tail_ok = self.buf[crc_end..tail_end] == TAIL;
            let data = self.buf[6..6 + len].to_vec();
            self.buf.drain(..tail_end);
            if tail_ok {
                out.extend(self.register(tgt, &data));
            }
        }
        out
    }

    /// Decodes one frame's data (`register_reading`).
    fn register(&mut self, tgt: u8, data: &[u8]) -> Vec<Reading> {
        match tgt {
            target::BT_ROR => match ror_value(data) {
                Some(v) => {
                    self.bt_ror = Some(v);
                    event(Event::BeanTemperatureRoR(v))
                }
                None => Vec::new(),
            },
            target::ET_ROR => match ror_value(data) {
                Some(v) => {
                    self.et_ror = Some(v);
                    event(Event::EnvironmentTemperatureRoR(v))
                }
                None => Vec::new(),
            },
            _ => {
                let Some(value) = be_uint(data) else {
                    return Vec::new();
                };
                let tenths = value as f64 / 10.0;
                match tgt {
                    target::BT => {
                        let v = smooth(self.bt, tenths);
                        self.bt = Some(v);
                        vec![Reading::BeanTemperature(v)]
                    }
                    target::ET => {
                        let v = smooth(self.et, tenths);
                        self.et = Some(v);
                        vec![Reading::EnvironmentTemperature(v)]
                    }
                    target::LEGACY_BT => {
                        let v = smooth(self.legacy_bt, tenths);
                        self.legacy_bt = Some(v);
                        event(Event::LegacyBeanTemperature(v))
                    }
                    target::LEGACY_ET => {
                        let v = smooth(self.legacy_et, tenths);
                        self.legacy_et = Some(v);
                        event(Event::LegacyEnvironmentTemperature(v))
                    }
                    target::IR => {
                        let v = smooth(self.ir, tenths);
                        self.ir = Some(v);
                        event(Event::InfraRed(v))
                    }
                    target::BOARD => {
                        self.board = Some(tenths);
                        event(Event::Board(tenths))
                    }
                    target::POWER => {
                        self.power = Some(value);
                        event(Event::Power(value))
                    }
                    target::AIR => {
                        self.air = Some(value);
                        event(Event::Air(value))
                    }
                    target::DRUM => {
                        self.drum = Some(value);
                        event(Event::Drum(value))
                    }
                    target::CHARGE => roast_edge(&mut self.charge, value, RoastEvent::Charge),
                    target::DRY => roast_edge(&mut self.dry, value, RoastEvent::Dry),
                    target::FCS => roast_edge(&mut self.fcs, value, RoastEvent::FcStart),
                    target::SCS => roast_edge(&mut self.scs, value, RoastEvent::ScStart),
                    target::DROP => roast_edge(&mut self.drop, value, RoastEvent::Drop),
                    // MIN_POWER, MAX_POWER, BT_CALIB, ET_CALIB and unknown targets are not decoded.
                    _ => Vec::new(),
                }
            }
        }
    }
}

impl BleDevice for SantokerCube {
    fn services(&self) -> &[ServiceSpec] {
        SERVICES
    }

    fn on_connected(&mut self) -> Vec<Write> {
        Vec::new()
    }

    fn on_disconnected(&mut self) {
        // The Python reader discards its stream on reconnect, so any partial frame is dropped.
        self.buf.clear();
    }

    fn feed(&mut self, _characteristic: Uuid, data: &[u8]) -> Vec<Reading> {
        self.process(data)
    }
}

fn event(e: Event) -> Vec<Reading> {
    vec![Reading::SantokerCube(e)]
}

fn roast_edge(prev: &mut bool, value: u64, which: RoastEvent) -> Vec<Reading> {
    let now = value != 0;
    let rising = now && !*prev;
    *prev = now;
    if rising {
        event(Event::Roast(which))
    } else {
        Vec::new()
    }
}

/// Python `(2*new + old)/3`, with the first value taken as-is.
fn smooth(prev: Option<f64>, new: f64) -> f64 {
    match prev {
        None => new,
        Some(p) => (2.0 * new + p) / 3.0,
    }
}

/// Rate-of-rise value: the top nibble of byte 0 is a sign marker (0xB = positive), and the low 12
/// bits are the magnitude in tenths. Data of any other length is ignored.
fn ror_value(data: &[u8]) -> Option<f64> {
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

/// Big-endian unsigned integer of up to 8 bytes (empty data reads as 0). Longer values are not
/// decoded.
fn be_uint(data: &[u8]) -> Option<u64> {
    if data.len() > 8 {
        return None;
    }
    Some(data.iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b)))
}

/// CRC-16/MODBUS (reflected polynomial 0xA001, initial value 0xFFFF).
pub fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

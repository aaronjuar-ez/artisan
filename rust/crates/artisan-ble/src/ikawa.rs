//! IKAWA roaster BLE protocol. Port of the BLE part of `artisanlib/ikawa.py`.
//!
//! Requests are protobuf `Message`s (`proto/IkawaCmd.proto`) followed by a CRC-16 and framed
//! between `0x7E` markers. Bytes `0x7D` and `0x7E` inside the frame are escaped as `0x7D` followed
//! by the byte minus 32. The device answers with `IkawaResponse` frames in the same framing. A
//! `MACH_STATUS_GET_ALL` response yields a [`Status`] snapshot.
//!
//! Polling is host-driven: perform the writes returned by [`BleDevice::heartbeat`] every
//! [`BleDevice::heartbeat_interval`]. If no response arrives within [`RECEIVE_TIMEOUT`], call
//! [`Ikawa::clear_data`], as the Python `getData` does.
//!
//! As in the protobuf runtime used by the Python code, required fields are not enforced on decode:
//! an absent required field reads as zero.

use std::time::Duration;

use prost::Message as _;
use uuid::{uuid, Uuid};

use crate::{
    py_round, BleDevice, NameSpec, Reading, ServiceSpec, Write, DEFAULT_WRITE_CHUNK,
};

pub const NAME: &str = "IKAWA";
pub const SERVICE: Uuid = uuid!("C92A6046-6C8D-4116-9D1D-D20A8F6A245F");
pub const NOTIFY: Uuid = uuid!("948C5059-7F00-46D9-AC55-BF090AE066E3");
pub const WRITE: Uuid = uuid!("851A4582-19C1-4E6C-AB37-E7A03766BA16");

/// Interval between status polls. This is the `samplinginterval` Artisan uses for IKAWA profiles;
/// the sampling loop that calls `getData` is not part of `ikawa.py`.
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Response timeout of the Python `getData` (`receiveTimeout`).
pub const RECEIVE_TIMEOUT: Duration = Duration::from_millis(400);

/// `cmd_type` of `MACH_STATUS_GET_ALL` requests.
pub const CMD_MACH_STATUS_GET_ALL: i32 = 11;

const FRAME_CHAR: u8 = 0x7E;
const ESCAPE_CHAR: u8 = 0x7D;
const ESCAPE_OFFSET: u8 = 32;
/// Sequence numbers run 1..=32766, then 0, then repeat (as `IKAWA_BLE.seqNum`).
const SEQ_MODULUS: i32 = 32767;

pub static SERVICES: &[ServiceSpec] = &[ServiceSpec {
    service: Some(SERVICE),
    names: &[NameSpec {
        prefix: NAME,
        manufacturer_key: None,
    }],
    notify: &[NOTIFY],
    write: &[WRITE],
}];

/// Human-readable names of the machine states (`state` field), from the comments in `ikawa.py`.
pub fn state_name(state: u32) -> &'static str {
    match state {
        0 => "IDLE",
        1 => "START",
        2 => "READY_TO_ROAST",
        3 => "ROASTING",
        4 => "BUSY",
        5 => "COOLING",
        6 => "DOSER_OPEN",
        7 => "ERROR",
        8 => "READY_TO_BLOW",
        9 => "TEST_MODE",
        10 => "DETECTING",
        11 => "DEVELOPMENT",
        _ => "UNKNOWN",
    }
}

/// Protobuf messages used by the BLE codec, declared with prost derives to mirror
/// `proto/IkawaCmd.proto`. Only the fields the codec reads or writes are declared. Other fields
/// are skipped on decode.
pub mod pb {
    /// `Message`: request envelope. Both fields are required in the .proto, so they are always
    /// encoded.
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Request {
        #[prost(int32, required, tag = "1")]
        pub cmd_type: i32,
        #[prost(int32, required, tag = "2")]
        pub seq: i32,
    }

    /// `IkawaResponse`.
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Response {
        #[prost(int32, required, tag = "1")]
        pub seq: i32,
        /// `Resp` enum value. Not validated, as the Python code does not check it either.
        #[prost(int32, required, tag = "2")]
        pub resp: i32,
        #[prost(message, optional, tag = "13")]
        pub resp_mach_status_get_all: Option<StatusGetAll>,
    }

    /// `RespMachStatusGetAll`.
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct StatusGetAll {
        /// Inlet temperature on PRO machines, exhaust temperature on HOME machines (tenths of a degree).
        #[prost(uint32, optional, tag = "12")]
        pub temp_below: Option<u32>,
        /// Bean temperature (tenths of a degree).
        #[prost(uint32, optional, tag = "2")]
        pub temp_above: Option<u32>,
        #[prost(uint32, required, tag = "3")]
        pub fan: u32,
        #[prost(uint32, optional, tag = "10")]
        pub fan_measured: Option<u32>,
        #[prost(uint32, required, tag = "4")]
        pub state: u32,
        #[prost(uint32, required, tag = "5")]
        pub heater: u32,
        #[prost(uint32, required, tag = "9")]
        pub setpoint: u32,
        #[prost(uint32, optional, tag = "11")]
        pub board_temp: Option<u32>,
        #[prost(uint32, optional, tag = "22")]
        pub temp_above_filtered: Option<u32>,
        #[prost(uint32, optional, tag = "23")]
        pub temp_below_filtered: Option<u32>,
        #[prost(uint32, optional, tag = "26")]
        pub humidity_abs: Option<u32>,
        #[prost(sint32, optional, tag = "27")]
        pub humidity_roc: Option<i32>,
        #[prost(uint32, optional, tag = "28")]
        pub humidity_roc_direction: Option<u32>,
        #[prost(uint32, optional, tag = "29")]
        pub pressure_amb: Option<u32>,
    }
}

/// Machine status from one `MACH_STATUS_GET_ALL` response. `None` means the field is not
/// available (the Python code uses -1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    /// Bean temperature in degrees Celsius (`BT`).
    pub bean_temperature: Option<f64>,
    /// Environment temperature in degrees Celsius (`ET`).
    pub environment_temperature: Option<f64>,
    /// Setpoint in degrees Celsius.
    pub setpoint: Option<f64>,
    /// Measured fan speed in RPM.
    pub fan_rpm: Option<f64>,
    /// Heater power, raw value times two (percent, as the Python code reports it).
    pub heater: Option<u64>,
    /// Fan setting in percent, rounded.
    pub fan: Option<u32>,
    /// Raw machine state, see [`state_name`].
    pub state: Option<u32>,
    /// Running average of the ambient pressure readings in mbar.
    pub ambient_pressure: Option<f64>,
    /// Absolute humidity in g/m^3.
    pub absolute_humidity: Option<f64>,
    /// Humidity rate of change in (g/m^3)/min.
    pub humidity_roc: Option<f64>,
    /// Humidity rate-of-change direction: 1 down, 2 up.
    pub humidity_roc_direction: Option<u32>,
    /// Board temperature in degrees Celsius.
    pub board_temperature: Option<f64>,
}

/// Stateful codec. Feed every notification into [`BleDevice::feed`] in order.
#[derive(Debug, Clone)]
pub struct Ikawa {
    seq: i32,
    connected: bool,
    /// Partial frame, starting with [`FRAME_CHAR`], or `None` when no frame is in progress.
    rcv_buffer: Option<Vec<u8>>,
    status: Status,
}

impl Default for Ikawa {
    fn default() -> Self {
        Self::new()
    }
}

impl Ikawa {
    pub fn new() -> Self {
        Self {
            seq: 1,
            connected: false,
            rcv_buffer: None,
            status: Status::default(),
        }
    }

    /// The latest status. Fields keep their last value until the next status response, or until
    /// [`Self::clear_data`].
    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Resets all readings to unavailable, as `clearData` does. Call on response timeout.
    pub fn clear_data(&mut self) {
        self.status = Status::default();
    }

    /// Returns the next `MACH_STATUS_GET_ALL` request frame (`requestDataMessage`). Each call
    /// consumes one sequence number.
    pub fn status_request(&mut self) -> Vec<u8> {
        let seq = self.next_seq();
        let payload = pb::Request {
            cmd_type: CMD_MACH_STATUS_GET_ALL,
            seq,
        }
        .encode_to_vec();
        frame(&payload)
    }

    fn next_seq(&mut self) -> i32 {
        let current = self.seq;
        self.seq = (self.seq + 1) % SEQ_MODULUS;
        current
    }

    fn process(&mut self, data: &[u8]) -> Vec<Reading> {
        let Some(&first) = data.first() else {
            return Vec::new();
        };
        if self.rcv_buffer.is_none() && first == FRAME_CHAR {
            self.rcv_buffer = Some(Vec::new());
        }
        let Some(buf) = self.rcv_buffer.as_mut() else {
            return Vec::new();
        };
        buf.extend_from_slice(data);
        if buf.len() <= 3 || buf[0] != FRAME_CHAR || buf[buf.len() - 1] != FRAME_CHAR {
            return Vec::new();
        }
        // On an unescape failure the Python code keeps the buffer, so this path does too.
        let Some(message) = unescape(&buf[1..buf.len() - 1]) else {
            return Vec::new();
        };
        self.rcv_buffer = None;

        let (payload, crc) = message.split_at(message.len().saturating_sub(2));
        let expected = crc16(payload, 0xFFFF).to_be_bytes();
        if crc != expected.as_slice() {
            return Vec::new();
        }
        let Ok(response) = pb::Response::decode(payload) else {
            return Vec::new();
        };
        let Some(status) = response.resp_mach_status_get_all else {
            return Vec::new();
        };
        self.apply_status(&status);

        let mut out = Vec::with_capacity(3);
        if let Some(bt) = self.status.bean_temperature {
            out.push(Reading::BeanTemperature(bt));
        }
        if let Some(et) = self.status.environment_temperature {
            out.push(Reading::EnvironmentTemperature(et));
        }
        out.push(Reading::Ikawa(self.status.clone()));
        out
    }

    fn apply_status(&mut self, s: &pb::StatusGetAll) {
        // Python: ET from temp_below, else temp_below_filtered; likewise BT from temp_above.
        let environment_temperature = s
            .temp_below
            .or(s.temp_below_filtered)
            .map(|v| f64::from(v) / 10.0);
        let bean_temperature = s
            .temp_above
            .or(s.temp_above_filtered)
            .map(|v| f64::from(v) / 10.0);
        // The ambient pressure is averaged over successive readings (the first one is taken as-is).
        let ambient_pressure = match s.pressure_amb {
            None => self.status.ambient_pressure,
            Some(p) => Some(match self.status.ambient_pressure {
                None => f64::from(p),
                Some(prev) => (prev + f64::from(p)) / 2.0,
            }),
        };
        self.status = Status {
            bean_temperature,
            environment_temperature,
            setpoint: Some(f64::from(s.setpoint) / 10.0),
            fan_rpm: s
                .fan_measured
                .map(|v| (f64::from(v) / 12.0) * 60.0),
            heater: Some(u64::from(s.heater) * 2),
            fan: Some(py_round(f64::from(s.fan) / 2.55) as u32),
            state: Some(s.state),
            ambient_pressure,
            absolute_humidity: s.humidity_abs.map(|v| f64::from(v) / 100.0),
            humidity_roc: s.humidity_roc.map(|v| f64::from(v) / 10.0),
            humidity_roc_direction: s.humidity_roc_direction,
            board_temperature: s.board_temp.map(|v| f64::from(v) / 10.0),
        };
    }
}

impl BleDevice for Ikawa {
    fn services(&self) -> &[ServiceSpec] {
        SERVICES
    }

    fn on_connected(&mut self) -> Vec<Write> {
        // The Python code resets the receive buffer when sampling starts.
        self.connected = true;
        self.rcv_buffer = None;
        Vec::new()
    }

    fn on_disconnected(&mut self) {
        self.connected = false;
    }

    fn feed(&mut self, _characteristic: Uuid, data: &[u8]) -> Vec<Reading> {
        self.process(data)
    }

    fn heartbeat_interval(&self) -> Option<Duration> {
        Some(POLL_INTERVAL)
    }

    fn heartbeat(&mut self) -> Vec<Write> {
        if !self.connected {
            return Vec::new();
        }
        let data = self.status_request();
        // The Python code writes with response.
        data.chunks(DEFAULT_WRITE_CHUNK)
            .map(|c| Write {
                characteristic: WRITE,
                data: c.to_vec(),
                with_response: true,
            })
            .collect()
    }
}

/// CRC-16 used by the IKAWA framing (`IKAWA_BLE.crc16`). `init` is 0xFFFF for frames.
pub fn crc16(data: &[u8], init: u16) -> u16 {
    let mut i = init;
    for &b in data {
        let i3 = b ^ (i & 0xFF) as u8;
        let i4 = i3 ^ (i3 << 4);
        i = ((i >> 8) | (u16::from(i4) << 8)) ^ u16::from(i4 >> 4) ^ (u16::from(i4) << 3);
    }
    i
}

/// Escapes `0x7D` and `0x7E` in `msg`.
pub fn escape(msg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(msg.len());
    for &b in msg {
        if b == ESCAPE_CHAR || b == FRAME_CHAR {
            out.push(ESCAPE_CHAR);
            out.push(b - ESCAPE_OFFSET);
        } else {
            out.push(b);
        }
    }
    out
}

/// Reverses [`escape`]. A trailing escape byte is kept as-is. Returns `None` if an unescaped
/// value would not fit in a byte (the Python `bytearray.append` raises in that case).
pub fn unescape(msg: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(msg.len());
    let mut i = 0;
    while i < msg.len() {
        if msg[i] == ESCAPE_CHAR && msg.len() > i + 1 {
            let v = u16::from(msg[i + 1]) + u16::from(ESCAPE_OFFSET);
            out.push(u8::try_from(v).ok()?);
            i += 1;
        } else {
            out.push(msg[i]);
        }
        i += 1;
    }
    Some(out)
}

/// Frames a payload: appends its CRC, escapes, and wraps in `0x7E` markers.
pub fn frame(payload: &[u8]) -> Vec<u8> {
    let mut body = payload.to_vec();
    body.extend_from_slice(&crc16(payload, 0xFFFF).to_be_bytes());
    let mut out = vec![FRAME_CHAR];
    out.extend(escape(&body));
    out.push(FRAME_CHAR);
    out
}

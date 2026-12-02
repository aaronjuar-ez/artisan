//! Lebrew RoastSee NEXT BLE roast monitor. Port of the decoder in `artisanlib/lebrew.py`.
//!
//! Measurements arrive as NUL-terminated frames of ASCII text: seven comma-separated numbers.
//! Characters other than digits, `,` and `.` are stripped before parsing (as in the source,
//! which also removes minus signs). Frames that do not contain exactly seven numbers are ignored.

use uuid::{uuid, Uuid};

use crate::{BleDevice, NameSpec, Reading, ServiceSpec, Write};

pub const NAME: &str = "RoastSeeNEXT";
pub const SERVICE: Uuid = uuid!("000000bb-0000-1000-8000-00805f9b34fb");
pub const CHARACTERISTIC: Uuid = uuid!("0000bb01-0000-1000-8000-00805f9b34fb");
pub const SEPARATOR: u8 = 0x00;

pub static SERVICES: &[ServiceSpec] = &[ServiceSpec {
    service: Some(SERVICE),
    names: &[NameSpec {
        prefix: NAME,
        manufacturer_key: None,
    }],
    notify: &[CHARACTERISTIC],
    write: &[CHARACTERISTIC],
}];

/// The seven values of one Lebrew measurement frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Snapshot {
    pub agtron: f64,
    pub crack: f64,
    pub ror: f64,
    /// `_FoR` in the Python source (meaning not documented there).
    pub for_value: f64,
    pub distance: f64,
    pub time: f64,
    pub yellow: f64,
}

/// Decodes one frame (without its NUL separator). Returns `None` if it is not seven numbers.
pub fn decode_frame(frame: &[u8]) -> Option<Snapshot> {
    let text = std::str::from_utf8(frame).ok()?;
    let cleaned: String = text
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
        .collect();
    let values: Vec<f64> = cleaned
        .split(',')
        .map(|v| v.parse::<f64>().ok())
        .collect::<Option<Vec<f64>>>()?;
    match values.as_slice() {
        [agtron, crack, ror, for_value, distance, time, yellow] => Some(Snapshot {
            agtron: *agtron,
            crack: *crack,
            ror: *ror,
            for_value: *for_value,
            distance: *distance,
            time: *time,
            yellow: *yellow,
        }),
        _ => None,
    }
}

/// Command frames sent to the device (`start_measuring` / `stop_measuring`). Sent with response.
pub fn start_measuring_writes() -> Vec<Write> {
    [b"roasting\r\n".as_slice(), b"start\r\n".as_slice()]
        .into_iter()
        .map(|d| Write {
            characteristic: CHARACTERISTIC,
            data: d.to_vec(),
            with_response: true,
        })
        .collect()
}

pub fn stop_measuring_writes() -> Vec<Write> {
    vec![Write {
        characteristic: CHARACTERISTIC,
        data: b"stop\r\n".to_vec(),
        with_response: true,
    }]
}

/// Bytes kept while waiting for a NUL separator. Real frames are well under
/// 100 bytes; past this the buffer is dropped so a misbehaving peripheral
/// cannot grow it without limit.
pub const MAX_PENDING: usize = 1024;

#[derive(Debug, Clone, Default)]
pub struct Lebrew {
    pending: Vec<u8>,
}

impl Lebrew {
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes that start a measurement (also sent on connect, as Python's
    /// `connected_handler` does).
    pub fn start_measuring(&self) -> Vec<Write> {
        start_measuring_writes()
    }

    /// Writes that stop a measurement.
    pub fn stop_measuring(&self) -> Vec<Write> {
        stop_measuring_writes()
    }
}

impl BleDevice for Lebrew {
    fn services(&self) -> &[ServiceSpec] {
        SERVICES
    }

    fn on_connected(&mut self) -> Vec<Write> {
        // lebrew.py: connected_handler() calls start_measuring().
        start_measuring_writes()
    }

    fn on_disconnected(&mut self) {
        self.pending.clear();
    }

    fn feed(&mut self, _characteristic: Uuid, data: &[u8]) -> Vec<Reading> {
        self.pending.extend_from_slice(data);
        let mut out = Vec::new();
        if !self.pending.contains(&SEPARATOR) && self.pending.len() > MAX_PENDING {
            self.pending.clear();
            return out;
        }
        while let Some(pos) = self.pending.iter().position(|&b| b == SEPARATOR) {
            let frame: Vec<u8> = self.pending.drain(..=pos).collect();
            if let Some(s) = decode_frame(&frame[..frame.len() - 1]) {
                out.push(Reading::Lebrew(s));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_seven_values() {
        let s = decode_frame(b"80.5,120.0,15.2,3.5,4.0,600.0,40.0").unwrap();
        assert_eq!(s.agtron, 80.5);
        assert_eq!(s.yellow, 40.0);
    }

    #[test]
    fn strips_disallowed_characters_before_parsing() {
        // a minus sign is removed, as in the source
        let s = decode_frame(b"-80,120,15,3,4,600,40").unwrap();
        assert_eq!(s.agtron, 80.0);
    }

    #[test]
    fn wrong_count_is_ignored() {
        assert!(decode_frame(b"1,2,3").is_none());
        assert!(decode_frame(b"1,2,3,4,5,6,7,8").is_none());
        assert!(decode_frame(b"1,,3,4,5,6,7").is_none());
    }

    #[test]
    fn splits_frames_on_nul() {
        let mut l = Lebrew::new();
        let mut out = l.feed(CHARACTERISTIC, b"80,120,15,3,4,6");
        assert!(out.is_empty());
        out = l.feed(CHARACTERISTIC, b"00,40\x00");
        assert_eq!(out.len(), 1);
        assert!(matches!(out[0], Reading::Lebrew(_)));
    }

    #[test]
    fn connect_starts_measuring_like_python() {
        let mut d = Lebrew::new();
        assert_eq!(d.on_connected(), start_measuring_writes());
        assert_eq!(d.stop_measuring(), stop_measuring_writes());
    }

    #[test]
    fn unterminated_input_is_bounded() {
        let mut d = Lebrew::new();
        for _ in 0..100 {
            assert!(d.feed(CHARACTERISTIC, &[b'x'; 64]).is_empty());
        }
        assert!(d.pending.len() <= MAX_PENDING + 64);
        // A good frame after the overflow still decodes.
        let frame = b"1,2,3,4,5,6,7\0";
        assert_eq!(d.feed(CHARACTERISTIC, frame).len(), 1);
    }

    #[test]
    fn commands_are_written_with_response() {
        let w = start_measuring_writes();
        assert_eq!(w.len(), 2);
        assert!(w.iter().all(|x| x.with_response));
        assert_eq!(w[0].data, b"roasting\r\n");
        assert_eq!(stop_measuring_writes()[0].data, b"stop\r\n");
    }
}

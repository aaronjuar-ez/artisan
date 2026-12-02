//! Delta DTA PID controllers, ASCII Modbus frames. Port of `DtaPID` in `pid_control.py` and of
//! `DTAtemperature`, `sendDTAcommand` and `writeDTE` in `comm.py`.
//!
//! Frame: `:` + unit (decimal, at least 2 digits) + function (decimal, 2 digits) + address (4 hex
//! digits) + data (4 characters) + LRC (2 hex digits, upper case) + `\r\n`.
//!
//! The LRC is not the usual two's complement. It is computed from the sum `v` of the byte values:
//! `(-v)` masked to the bit length of `v`, with bit 7 forced on when `v` has no bit 7 set.
//! Golden values were checked against the Python `DtaPID.DTACalcChecksum`.
//!
//! Reads (function 3) get a 15-byte reply, `:<unit><func><bytecount><hi><lo><lrc>`. The value is the
//! 4 hex digits at characters 7 to 10, divided by 10. Writes (function 6) are sent with the value as
//! hex digits, not decimal, as Python does.

use std::time::Duration;

use artisan_devices::transport::{Transport, TransportError};
use artisan_devices::{Device, DeviceError, Sample};

use crate::io::{ensure_open, read_up_to};

/// Python device id `-DTAtemperature`.
pub const DEVICE_ID: u16 = 26;
/// Process value register (`pv`).
pub const PV_ADDRESS: &str = "4700";
/// Set point register (`sv`).
const SV_ADDRESS: &str = "4701";
/// Length of every reply Python reads.
pub const REPLY_LEN: usize = 15;
/// Pause after the SV read (Python `sleep(.1)`).
pub const DEFAULT_GAP: Duration = Duration::from_millis(100);

/// The DTA checksum of an even-length hex string (Python `DTACalcChecksum`). Can exceed 255 for some
/// inputs, in which case the frame carries three hex digits, as Python does.
pub fn checksum(text: &str) -> u32 {
    let mut sum: i64 = 0;
    for pair in text.as_bytes().chunks(2) {
        let digits = std::str::from_utf8(pair).unwrap_or("0");
        sum += i64::from_str_radix(digits, 16).unwrap_or(0);
    }
    // Bit length of `sum`. Python's bin(0) is "0b0", which counts as one bit.
    let bits = if sum == 0 {
        1
    } else {
        64 - (sum as u64).leading_zeros()
    };
    let mask = (1_i64 << bits) - 1;
    let negated = (-sum) & mask;
    let value = if sum & 0x80 == 0 {
        negated | 0x80
    } else {
        negated
    };
    value as u32
}

/// Builds a request frame (Python `DtaPID.message2send`). `ndata` is padded on the left with `0` to
/// four characters, as `str.zfill(4)` does.
pub fn message2send(unit: u8, function: u8, address: &str, ndata: &str) -> String {
    let body = format!("{unit:0>2}{function:0>2}{address}{ndata:0>4}");
    let lrc = checksum(&body);
    format!(":{body}{lrc:02X}\r\n")
}

/// Decodes a read reply to its value, or `None` if the reply is the wrong length or not hex.
pub fn decode_value(reply: &[u8]) -> Option<f64> {
    if reply.len() != REPLY_LEN {
        return None;
    }
    let digits = std::str::from_utf8(&reply[7..11]).ok()?;
    i64::from_str_radix(digits, 16).ok().map(|v| v as f64 * 0.1)
}

/// A Delta DTA controller through a [`Transport`]. Reads SV and PV of `station`, and BT from
/// `bt_station` when set.
pub struct DeltaDevice {
    transport: Box<dyn Transport>,
    station: u8,
    bt_station: Option<u8>,
    gap: Duration,
    sv_read: Option<f64>,
}

impl DeltaDevice {
    pub fn new(transport: Box<dyn Transport>, station: u8) -> Self {
        Self {
            transport,
            station,
            bt_station: None,
            gap: DEFAULT_GAP,
            sv_read: None,
        }
    }

    /// Reads BT from another DTA on the line. Without it, BT is the SV, as in Python's
    /// `else: t2 = currentpidsv`.
    pub fn with_bt_station(mut self, station: u8) -> Self {
        self.bt_station = Some(station);
        self
    }

    /// Changes the pause after the SV read. Tests use zero.
    pub fn with_gap(mut self, gap: Duration) -> Self {
        self.gap = gap;
        self
    }

    /// The SV read during the last `read`.
    pub fn sv_read(&self) -> Option<f64> {
        self.sv_read
    }

    /// Sends a request and reads the 15-byte reply. A short reply is `None`.
    fn exchange(&mut self, request: &str) -> Result<Option<Vec<u8>>, TransportError> {
        ensure_open(&mut *self.transport)?;
        // Python clears the input twice before a DTA request. Once has the same effect.
        self.transport.reset_input_buffer()?;
        self.transport.write_all(request.as_bytes())?;
        let reply = read_up_to(&mut *self.transport, REPLY_LEN)?;
        Ok((reply.len() == REPLY_LEN).then_some(reply))
    }

    /// Reads a register of `station` (function 3, one word).
    pub fn read_register(
        &mut self,
        station: u8,
        address: &str,
    ) -> Result<Option<f64>, TransportError> {
        let request = message2send(station, 3, address, "1");
        Ok(self
            .exchange(&request)?
            .and_then(|reply| decode_value(&reply)))
    }

    /// Writes a set point to `station` (function 6) (Python `writeDTE`). The value is truncated
    /// toward zero, its absolute value is written as hex digits, and the reply is not checked.
    pub fn write_sv(&mut self, station: u8, value: f64) -> Result<(), TransportError> {
        let digits = format!("{:X}", value.abs().trunc() as u64);
        let request = message2send(station, 6, SV_ADDRESS, &digits);
        self.exchange(&request)?;
        Ok(())
    }
}

impl Device for DeltaDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.transport.open()?;
        Ok(())
    }

    /// Reads SV, then PV, then BT. Python sleeps between the SV and PV reads.
    fn read(&mut self) -> Result<Sample, DeviceError> {
        let sv = self.read_register(self.station, SV_ADDRESS)?;
        self.sv_read = sv;
        if !self.gap.is_zero() {
            std::thread::sleep(self.gap);
        }
        let et = self.read_register(self.station, PV_ADDRESS)?;
        let bt = match self.bt_station {
            Some(station) => self.read_register(station, PV_ADDRESS)?,
            None => sv,
        };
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

    // Golden values generated by running the Python `DtaPID.message2send` and `DTACalcChecksum`.

    #[test]
    fn checksum_matches_python() {
        assert_eq!(checksum("010347000001"), 0xB4);
        assert_eq!(checksum("010347010001"), 0xB3);
        assert_eq!(checksum("0106470100C8"), 0xE9);
        assert_eq!(checksum("120347000001"), 0xA3);
        assert_eq!(checksum("000000000000"), 0x80);
        assert_eq!(checksum("01030000FFFF"), 0x1FE);
    }

    #[test]
    fn frames_match_python() {
        assert_eq!(message2send(1, 3, PV_ADDRESS, "1"), ":010347000001B4\r\n");
        assert_eq!(message2send(1, 3, SV_ADDRESS, "1"), ":010347010001B3\r\n");
        assert_eq!(
            message2send(1, 6, SV_ADDRESS, "00C8"),
            ":0106470100C8E9\r\n"
        );
        assert_eq!(message2send(12, 3, PV_ADDRESS, "1"), ":120347000001A3\r\n");
    }

    #[test]
    fn unit_is_decimal_text_not_hex() {
        // Unit 10 is "10", not "0A".
        assert_eq!(message2send(10, 3, PV_ADDRESS, "1"), {
            let body = "100347000001";
            format!(":{body}{:02X}\r\n", checksum(body))
        });
    }

    #[test]
    fn decode_value_reads_characters_7_to_10() {
        assert_eq!(decode_value(b":01030401900067"), Some(40.0));
        assert_eq!(decode_value(b":01030401900067\r\n"), None);
        assert_eq!(decode_value(b":0103040190006"), None);
        assert_eq!(decode_value(b":010304ZZZZ0067"), None);
    }

    #[test]
    fn write_sv_uses_hex_digits_of_truncated_value() {
        let port = ScriptedPort::new().expect(b":0106470100C8E9\r\n", Some(b":0106470100C8E9\r\n"));
        let mut dev = DeltaDevice::new(Box::new(port.clone()), 1).with_gap(Duration::ZERO);
        dev.write_sv(1, 200.0).unwrap();
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn write_sv_255_is_ff() {
        let request = message2send(1, 6, SV_ADDRESS, "00FF");
        let port = ScriptedPort::new().expect(request.as_bytes(), None);
        let mut dev = DeltaDevice::new(Box::new(port.clone()), 1);
        dev.write_sv(1, 255.9).unwrap();
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn read_sequence_is_sv_then_pv_then_sv_as_bt() {
        let port = ScriptedPort::new()
            .expect(b":010347010001B3\r\n", Some(b":01030401900067"))
            .expect(b":010347000001B4\r\n", Some(b":01030401F40067"));
        let mut dev = DeltaDevice::new(Box::new(port.clone()), 1).with_gap(Duration::ZERO);
        let s = dev.read().unwrap();
        // SV 40.0; PV 0x01F4 = 500, so 50.0; no BT station, so BT is the SV.
        assert_eq!(dev.sv_read(), Some(40.0));
        assert_eq!(s.et, Some(50.0));
        assert_eq!(s.bt, Some(40.0));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn bt_station_is_read_separately() {
        let port = ScriptedPort::new()
            .expect(b":010347010001B3\r\n", Some(b":01030401900067"))
            .expect(b":010347000001B4\r\n", Some(b":01030401900067"))
            .expect(b":020347000001B3\r\n", Some(b":02030401F40067"));
        let mut dev = DeltaDevice::new(Box::new(port.clone()), 1)
            .with_bt_station(2)
            .with_gap(Duration::ZERO);
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(40.0));
        assert_eq!(s.bt, Some(50.0));
        assert_eq!(port.remaining(), 0);
    }

    #[test]
    fn short_reply_is_sentinel() {
        let port = ScriptedPort::new()
            .expect(b":010347010001B3\r\n", Some(b":0103040"))
            .expect(b":010347000001B4\r\n", None);
        let mut dev = DeltaDevice::new(Box::new(port.clone()), 1).with_gap(Duration::ZERO);
        let s = dev.read().unwrap();
        assert_eq!(s.et, None);
        assert_eq!(s.bt, None);
    }

    #[test]
    fn stale_bytes_are_discarded_and_each_request_resets_input() {
        let port = ScriptedPort::new()
            .expect(b":010347010001B3\r\n", Some(b":01030401900067"))
            .expect(b":010347000001B4\r\n", Some(b":01030401F40067"));
        port.push_incoming(b":01030401111166\r\n");
        let mut dev = DeltaDevice::new(Box::new(port.clone()), 1).with_gap(Duration::ZERO);
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(50.0));
        assert_eq!(port.input_resets(), 2);
    }
}

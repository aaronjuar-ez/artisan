//! Mugma roaster status line decoder. Port of the text decoder in `artisanlib/mugma.py`.
//!
//! The device sends comma-separated status lines over TCP. A line whose first field is `1`
//! carries system status. The source reports a value per field but silently ignores a line on
//! any parse error, which this port also does (all-or-nothing per line).

/// Latest machine readings. `-1` means "not received yet", as in the source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Readings {
    /// Environmental temperature, °C.
    pub et: f64,
    /// Bean temperature, °C.
    pub bt: f64,
    /// Fan speed, %.
    pub fan: i64,
    /// Heater power, %.
    pub heater: f64,
    /// Catalyzer heating power, %.
    pub catalyzer: f64,
    /// Target temperature (SV), °C.
    pub sv: f64,
}

impl Default for Readings {
    fn default() -> Self {
        Self {
            et: -1.0,
            bt: -1.0,
            fan: -1,
            heater: -1.0,
            catalyzer: -1.0,
            sv: -1.0,
        }
    }
}

impl Readings {
    /// Applies one status line. Returns `true` if the line was a valid system status.
    pub fn apply_line(&mut self, line: &[u8]) -> bool {
        match decode_status_line(line) {
            Some(r) => {
                *self = r;
                true
            }
            None => false,
        }
    }
}

fn field(parts: &[&str], i: usize) -> Option<f64> {
    parts.get(i)?.trim().parse::<f64>().ok()
}

/// Decodes a status line into a full set of readings, or `None` if it is not a valid status line.
/// Values are divided by 10 as in the source, except the fan speed.
pub fn decode_status_line(line: &[u8]) -> Option<Readings> {
    let text = std::str::from_utf8(line).ok()?;
    let parts: Vec<&str> = text.trim().split(',').collect();
    if parts.len() <= 9 || parts[0] != "1" {
        return None;
    }
    let fan = parts[6].trim().parse::<i64>().ok()?;
    Some(Readings {
        et: field(&parts, 4)? / 10.0,
        bt: field(&parts, 5)? / 10.0,
        fan,
        heater: field(&parts, 7)? / 10.0,
        catalyzer: field(&parts, 8)? / 10.0,
        sv: field(&parts, 9)? / 10.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_status_line() {
        let r = decode_status_line(b"1,0,0,0,2005,1803,50,755,120,2000\r\n").unwrap();
        assert_eq!(r.et, 200.5);
        assert_eq!(r.bt, 180.3);
        assert_eq!(r.fan, 50);
        assert_eq!(r.heater, 75.5);
        assert_eq!(r.catalyzer, 12.0);
        assert_eq!(r.sv, 200.0);
    }

    #[test]
    fn ignores_other_and_malformed_lines() {
        assert!(decode_status_line(b"2,0,0,0,2005,1803,50,755,120,2000").is_none());
        assert!(decode_status_line(b"1,0,0,0,2005").is_none());
        assert!(decode_status_line(b"1,0,0,0,x,1803,50,755,120,2000").is_none());
        assert!(decode_status_line(b"1,0,0,0,2005,1803,5.0,755,120,2000").is_none());
        let mut r = Readings::default();
        assert!(!r.apply_line(b"garbage"));
        assert_eq!(r, Readings::default());
    }
}

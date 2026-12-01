//! Date and time handling that replaces the Qt (`QDateTime`) and `dateutil` calls.
//!
//! Qt formats are parsed for the specific patterns the importers use. Naive
//! times are interpreted in the local time zone, as Qt and `datetime.timestamp()`
//! do.

use chrono::{DateTime, FixedOffset, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};

use crate::util::{PyResult, Raise};

/// Reads `s` as `min..=max` ASCII digits.
fn digits(s: &str, min: usize, max: usize) -> Option<u32> {
    if s.len() < min || s.len() > max || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn naive(y: u32, mo: u32, d: u32, h: u32, mi: u32, sec: u32) -> Option<NaiveDateTime> {
    let date = NaiveDate::from_ymd_opt(i32::try_from(y).ok()?, mo, d)?;
    let time = NaiveTime::from_hms_opt(h, mi, sec)?;
    Some(NaiveDateTime::new(date, time))
}

/// Qt `QDateTime.fromString(s, 'M/d/yyyy h:mm:ss AP')`, as used by the Loring CSV.
pub(crate) fn parse_qt_mdy_hms_ampm(s: &str) -> Option<NaiveDateTime> {
    let (date, time) = s.trim().split_once(' ')?;
    let mut dp = date.split('/');
    let month = digits(dp.next()?, 1, 2)?;
    let day = digits(dp.next()?, 1, 2)?;
    let year = digits(dp.next()?, 4, 4)?;
    if dp.next().is_some() {
        return None;
    }
    let mut tp = time.split_whitespace();
    let hms = tp.next()?;
    let ampm = tp.next()?;
    if tp.next().is_some() {
        return None;
    }
    let mut hp = hms.split(':');
    let hour = digits(hp.next()?, 1, 2)?;
    let minute = digits(hp.next()?, 1, 2)?;
    let second = digits(hp.next()?, 1, 2)?;
    if hp.next().is_some() || !(1..=12).contains(&hour) {
        return None;
    }
    let pm = match ampm.to_ascii_uppercase().as_str() {
        "AM" => false,
        "PM" => true,
        _ => return None,
    };
    let hour24 = hour % 12 + if pm { 12 } else { 0 };
    naive(year, month, day, hour24, minute, second)
}

/// Qt `QDateTime.fromString(s, 'yyyy_MM_dd_HH_mm_ss')`, as used by the Petroncini file name.
pub(crate) fn parse_qt_underscored(s: &str) -> Option<NaiveDateTime> {
    let parts: Vec<&str> = s.split('_').collect();
    if parts.len() != 6 {
        return None;
    }
    naive(
        digits(parts[0], 4, 4)?,
        digits(parts[1], 1, 2)?,
        digits(parts[2], 1, 2)?,
        digits(parts[3], 1, 2)?,
        digits(parts[4], 1, 2)?,
        digits(parts[5], 1, 2)?,
    )
}

/// Qt `QDateTime.fromString(s, 'yyyy-MM-ddhh:mm')` applied to the RoastPATH
/// header date, where the date and time tokens were joined without a space.
pub(crate) fn parse_roastpath_joined(s: &str) -> Option<NaiveDateTime> {
    if !s.is_char_boundary(10) {
        return None;
    }
    let (date, time) = s.split_at(10);
    let mut dp = date.split('-');
    let year = digits(dp.next()?, 4, 4)?;
    let month = digits(dp.next()?, 2, 2)?;
    let day = digits(dp.next()?, 2, 2)?;
    if dp.next().is_some() {
        return None;
    }
    let (h, m) = time.split_once(':')?;
    naive(year, month, day, digits(h, 1, 2)?, digits(m, 1, 2)?, 0)
}

/// Interprets a naive local time as a `DateTime<Local>`. Ambiguous times take
/// the earlier instant; times in a DST gap are rejected.
pub(crate) fn local_from_naive(n: NaiveDateTime) -> Option<DateTime<Local>> {
    Local.from_local_datetime(&n).earliest()
}

/// A timestamp as `dateutil.parser.parse` returns it: aware or naive.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stamp {
    Aware(DateTime<FixedOffset>),
    Naive(NaiveDateTime),
}

impl Stamp {
    /// Seconds since the epoch, like `datetime.timestamp()`. Naive values are local time.
    pub fn epoch(&self) -> PyResult<f64> {
        let (secs, nanos) = match self {
            Stamp::Aware(dt) => (dt.timestamp(), dt.timestamp_subsec_nanos()),
            Stamp::Naive(n) => {
                let dt = local_from_naive(*n).ok_or_else(|| Raise("non-existent local time".into()))?;
                (dt.timestamp(), dt.timestamp_subsec_nanos())
            }
        };
        Ok(secs as f64 + f64::from(nanos) * 1e-9)
    }

    /// The same instant in local time.
    pub fn to_local(&self) -> PyResult<DateTime<Local>> {
        match self {
            Stamp::Aware(dt) => Ok(dt.with_timezone(&Local)),
            Stamp::Naive(n) => local_from_naive(*n).ok_or_else(|| Raise("non-existent local time".into())),
        }
    }
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// Parses a timestamp, covering the forms the importers see: ISO 8601, and
/// free text such as `Thu, Jun 6th, 2019 11:11 PM` or `6/6/2019 23:11`.
/// This is a subset of `dateutil.parser.parse`.
pub(crate) fn parse_stamp(text: &str) -> PyResult<Stamp> {
    let t = text.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Ok(Stamp::Aware(dt));
    }
    // ISO with a space separator
    let iso = if t.len() > 10 && t.as_bytes()[10] == b' ' {
        format!("{}T{}", &t[..10], &t[11..])
    } else {
        t.to_owned()
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(&iso) {
        return Ok(Stamp::Aware(dt));
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(&iso, fmt) {
            return Ok(Stamp::Naive(n));
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        if let Some(n) = d.and_hms_opt(0, 0, 0) {
            return Ok(Stamp::Naive(n));
        }
    }
    parse_loose(t)
        .map(Stamp::Naive)
        .ok_or_else(|| Raise(format!("Unknown string format: {text:?}")))
}

fn strip_ordinal(word: &str) -> &str {
    for suffix in ["st", "nd", "rd", "th"] {
        if let Some(num) = word.strip_suffix(suffix) {
            if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) {
                return num;
            }
        }
    }
    word
}

fn parse_clock(word: &str) -> Option<(u32, u32, u32, u32)> {
    let mut parts = word.split(':');
    let h: u32 = digits(parts.next()?, 1, 2)?;
    let m: u32 = digits(parts.next()?, 1, 2)?;
    let (sec, nano) = match parts.next() {
        None => (0, 0),
        Some(sp) => {
            let (whole, frac) = match sp.split_once('.') {
                Some((w, f)) => (w, Some(f)),
                None => (sp, None),
            };
            let sec = digits(whole, 1, 2)?;
            let nano = match frac {
                None => 0,
                Some(f) => {
                    let f = if f.len() > 9 { &f[..9] } else { f };
                    let v = digits(f, 1, 9)?;
                    v * 10u32.pow(9 - f.len() as u32)
                }
            };
            (sec, nano)
        }
    };
    if parts.next().is_some() {
        return None;
    }
    Some((h, m, sec, nano))
}

/// Free-text timestamp parser (month names, weekday names, 12/24 hour clock).
fn parse_loose(text: &str) -> Option<NaiveDateTime> {
    let cleaned = text.replace(',', " ").to_ascii_lowercase();
    let mut month: Option<u32> = None;
    let mut numbers: Vec<(u32, usize)> = Vec::new();
    let mut date_sep: Option<(u32, u32, u32)> = None;
    let mut clock: Option<(u32, u32, u32, u32)> = None;
    let mut meridian: Option<bool> = None;

    for raw in cleaned.split_whitespace() {
        let mut word = raw;
        if let Some(stripped) = word.strip_suffix("am") {
            meridian = Some(false);
            word = stripped;
        } else if let Some(stripped) = word.strip_suffix("pm") {
            meridian = Some(true);
            word = stripped;
        }
        if word.contains(':') {
            clock = Some(parse_clock(word)?);
        } else if word.is_empty() {
            continue;
        } else if word.bytes().all(|b| b.is_ascii_alphabetic()) {
            if word.len() < 3 {
                return None;
            }
            let p3 = &word[..3];
            if let Some(idx) = MONTHS.iter().position(|m| *m == p3) {
                month = Some(idx as u32 + 1);
            } else if !WEEKDAYS.contains(&p3) {
                return None;
            }
        } else if word.contains('/') || word.contains('-') {
            let sep = if word.contains('/') { '/' } else { '-' };
            let parts: Vec<&str> = word.split(sep).collect();
            if parts.len() != 3 {
                return None;
            }
            let a = digits(parts[0], 1, 4)?;
            let b = digits(parts[1], 1, 2)?;
            let c = digits(parts[2], 1, 4)?;
            // (year, month, day): Y/M/D when the first field is a 4-digit year, else M/D/Y
            date_sep = Some(if parts[0].len() == 4 { (a, b, c) } else { (c, a, b) });
        } else {
            let num = strip_ordinal(word);
            numbers.push((digits(num, 1, 4)?, num.len()));
        }
    }

    let (year, mo, day) = if let Some(ymd) = date_sep {
        ymd
    } else if let Some(mo) = month {
        if numbers.len() != 2 {
            return None;
        }
        let is_year = |(v, len): (u32, usize)| len == 4 || v > 31;
        let (year, day) = match (is_year(numbers[0]), is_year(numbers[1])) {
            (true, false) => (numbers[0].0, numbers[1].0),
            (false, true) => (numbers[1].0, numbers[0].0),
            _ => return None,
        };
        (year, mo, day)
    } else if numbers.len() == 3 {
        if numbers[0].1 == 4 {
            (numbers[0].0, numbers[1].0, numbers[2].0)
        } else {
            (numbers[2].0, numbers[0].0, numbers[1].0)
        }
    } else {
        return None;
    };

    let (mut h, mi, sec, nano) = clock.unwrap_or((0, 0, 0, 0));
    if let Some(pm) = meridian {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + if pm { 12 } else { 0 };
    }
    let date = NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, mo, day)?;
    let time = NaiveTime::from_hms_nano_opt(h, mi, sec, nano)?;
    Some(NaiveDateTime::new(date, time))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qt_loring_format() {
        let n = parse_qt_mdy_hms_ampm("6/6/2019 11:11:05 PM").unwrap();
        assert_eq!(n.to_string(), "2019-06-06 23:11:05");
        let n = parse_qt_mdy_hms_ampm("1/2/2020 12:00:00 AM").unwrap();
        assert_eq!(n.to_string(), "2020-01-02 00:00:00");
        assert!(parse_qt_mdy_hms_ampm("2019-06-06 23:11:05").is_none());
    }

    #[test]
    fn qt_petroncini_and_roastpath_formats() {
        assert_eq!(parse_qt_underscored("2019_06_06_23_11_00").unwrap().to_string(), "2019-06-06 23:11:00");
        assert!(parse_qt_underscored("2019_13_06_23_11_00").is_none());
        assert_eq!(parse_roastpath_joined("2019-06-0611:11").unwrap().to_string(), "2019-06-06 11:11:00");
        assert_eq!(parse_roastpath_joined("2019-06-069:05").unwrap().to_string(), "2019-06-06 09:05:00");
    }

    #[test]
    fn stamps() {
        assert!(matches!(parse_stamp("2020-01-01T10:00:00Z").unwrap(), Stamp::Aware(_)));
        assert_eq!(
            parse_stamp("2020-01-01 10:00:00.5").unwrap(),
            Stamp::Naive(NaiveDateTime::parse_from_str("2020-01-01 10:00:00.5", "%Y-%m-%d %H:%M:%S%.f").unwrap())
        );
        let s = parse_stamp("Thu, Jun 6th, 2019 11:11 PM").unwrap();
        assert_eq!(s, Stamp::Naive(naive(2019, 6, 6, 23, 11, 0).unwrap()));
        let s = parse_stamp("6/6/2019 23:11").unwrap();
        assert_eq!(s, Stamp::Naive(naive(2019, 6, 6, 23, 11, 0).unwrap()));
        assert!(parse_stamp("not a date").is_err());
    }
}

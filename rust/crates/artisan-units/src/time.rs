//! Time helpers ported from `artisanlib/util.py` and `artisanlib/time.py`.
//!
//! Covers the clock-string conversions used by the LCD timer and the roasting
//! dialogs, plus [`ArtisanTime`], the high-resolution elapsed-time clock.

use std::error::Error;
use std::fmt;
use std::num::ParseIntError;
use std::time::Instant;

/// Error returned by [`string_to_seconds`] for input that is not `mm:ss`, `-mm:ss`,
/// `hhhmm` or `-hhhmm`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeParseError {
    /// The string does not split into exactly two parts on `:` or on `h`.
    Format(String),
    /// The first part is empty, so its sign cannot be inspected (Python raises `IndexError`).
    EmptyField,
    /// One of the two parts is not an integer.
    Number(ParseIntError),
    /// The result does not fit into an `i64`.
    Overflow,
}

impl fmt::Display for TimeParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimeParseError::Format(s) => write!(
                f,
                "the string '{s}' is not a properly formatted time string of format xx:xx or -xx:xx or xxhxx or -xxhxx"
            ),
            TimeParseError::EmptyField => write!(f, "the first time component is empty"),
            TimeParseError::Number(e) => write!(f, "invalid number in time string: {e}"),
            TimeParseError::Overflow => write!(f, "time value overflows i64"),
        }
    }
}

impl Error for TimeParseError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            TimeParseError::Number(e) => Some(e),
            _ => None,
        }
    }
}

impl From<ParseIntError> for TimeParseError {
    fn from(e: ParseIntError) -> Self {
        TimeParseError::Number(e)
    }
}

/// Formats a number of seconds as a clock string, like the LCD clock timer.
///
/// Values with an absolute value above one hour are shown in minutes with an
/// `h` separator (`"01h01"`). The value is rounded half-up before splitting
/// (`floor(x + 0.5)`). Negative values get a leading `-`.
///
/// `leadingzero` controls whether the leading part is zero-padded to two digits.
///
/// NaN is not an error here: it is treated as `0` (Python raises `ValueError`).
///
/// ```
/// use artisan_units::string_from_seconds;
/// assert_eq!(string_from_seconds(90.0, true), "01:30");
/// assert_eq!(string_from_seconds(3661.0, true), "01h01");
/// ```
pub fn string_from_seconds(seconds_raw: f64, leadingzero: bool) -> String {
    let mut sep = ':';
    let mut value = seconds_raw;
    if value.abs() > 60.0 * 60.0 {
        value /= 60.0;
        sep = 'h';
    }
    let seconds = (value + 0.5).floor() as i64;
    let sign = if seconds < 0 { "-" } else { "" };
    let magnitude = seconds.unsigned_abs();
    let minutes_part = magnitude / 60;
    let seconds_part = magnitude % 60;
    let major = if leadingzero {
        format!("{minutes_part:02}")
    } else {
        format!("{minutes_part}")
    };
    format!("{sign}{major}{sep}{seconds_part:02}")
}

/// Parses a clock string into a number of seconds, the inverse of [`string_from_seconds`].
///
/// Accepted forms are `mm:ss`, `-mm:ss`, `hhhmm` and `-hhhmm`. For the `h` form the
/// first part counts hours (as in `"99h21"`, which is 99 hours 21 minutes). A leading
/// `-` negates the whole value.
///
/// # Errors
///
/// * [`TimeParseError::Format`] if the string does not have exactly two parts.
/// * [`TimeParseError::EmptyField`] if the first part is empty (for example `":"`).
/// * [`TimeParseError::Number`] if either part is not an integer.
/// * [`TimeParseError::Overflow`] if the result does not fit into `i64`.
pub fn string_to_seconds(string: &str) -> Result<i64, TimeParseError> {
    let mut parts: Vec<&str> = string.split(':').collect();
    let mut hours = false;
    if parts.len() != 2 {
        parts = string.split('h').collect();
        if parts.len() != 2 {
            return Err(TimeParseError::Format(string.to_string()));
        }
        hours = true;
    }
    let (first, second) = (parts[0], parts[1]);
    if first.is_empty() {
        return Err(TimeParseError::EmptyField);
    }
    let overflow = || TimeParseError::Overflow;
    let mut seconds = if !first.starts_with('-') {
        let s: i64 = second.trim().parse()?;
        let m: i64 = first.trim().parse()?;
        s.checked_add(m.checked_mul(60).ok_or_else(overflow)?)
            .ok_or_else(overflow)?
    } else {
        let m: i64 = first.trim().parse()?;
        let s: i64 = second.trim().parse()?;
        m.checked_mul(60).ok_or_else(overflow)?
            .checked_sub(s)
            .ok_or_else(overflow)?
    };
    if hours {
        seconds = seconds.checked_mul(60).ok_or_else(overflow)?;
    }
    Ok(seconds)
}

/// Formats an event time (in seconds) as `mm:ss`, as shown next to special events.
///
/// Returns an empty string for exactly `0.0`. Minutes are not wrapped into hours, so
/// `3600` gives `"60:00"`. Seconds are rounded half-even like Python's `%02.0f`.
///
/// Non-finite input yields `"nan:nan"`, matching Python's `divmod` result.
///
/// ```
/// use artisan_units::event_time_to_string;
/// assert_eq!(event_time_to_string(125.0), "02:05");
/// assert_eq!(event_time_to_string(0.0), "");
/// ```
pub fn event_time_to_string(time: f64) -> String {
    if time == 0.0 {
        return String::new();
    }
    if !time.is_finite() {
        return "nan:nan".to_string();
    }
    let minutes_part = time.rem_euclid(60.0);
    let hours_part = ((time - minutes_part) / 60.0).round_ties_even();
    format!("{hours_part:02.0}:{minutes_part:02.0}")
}

/// Returns the signed number of seconds from `from` to `to` (negative if `to` is earlier).
fn signed_secs_between(from: Instant, to: Instant) -> f64 {
    if to >= from {
        to.duration_since(from).as_secs_f64()
    } else {
        -from.duration_since(to).as_secs_f64()
    }
}

/// High-resolution elapsed-time clock, the port of `artisanlib.time.ArtisanTime`.
///
/// The Python version keeps an absolute `perf_counter` value in `clock`. Here the
/// clock is an [`Instant`] anchor plus a floating-point `offset` in seconds, so
/// [`add_clock`](Self::add_clock) can take any `f64` (including infinities and NaN)
/// without needing an `Instant` that can represent it.
///
/// Elapsed values are `(now - clock) * base`, where `base` is a scale factor
/// (default `1000.0`, so elapsed time is in milliseconds).
///
/// Each time-reading method has an `_at` variant taking an explicit `Instant`, which
/// makes the clock deterministic in tests.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArtisanTime {
    anchor: Instant,
    offset: f64,
    base: f64,
}

impl Default for ArtisanTime {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtisanTime {
    /// Creates a clock anchored at the current instant with base `1000.0`.
    pub fn new() -> Self {
        Self::new_at(Instant::now())
    }

    /// Creates a clock anchored at `now` with base `1000.0`.
    pub fn new_at(now: Instant) -> Self {
        Self {
            anchor: now,
            offset: 0.0,
            base: 1000.0,
        }
    }

    /// Sets the scale factor applied by [`elapsed`](Self::elapsed).
    pub fn set_base(&mut self, base: f64) {
        self.base = base;
    }

    /// Returns the current scale factor.
    pub fn base(&self) -> f64 {
        self.base
    }

    /// Re-anchors the clock at the current instant, discarding any added offset.
    pub fn start(&mut self) {
        self.start_at(Instant::now());
    }

    /// Re-anchors the clock at `now`, discarding any added offset.
    pub fn start_at(&mut self, now: Instant) {
        self.anchor = now;
        self.offset = 0.0;
    }

    /// Moves the clock forward by `period` seconds (negative values move it back).
    pub fn add_clock(&mut self, period: f64) {
        self.offset += period;
    }

    /// Scaled time since the clock, measured now.
    pub fn elapsed(&self) -> f64 {
        self.elapsed_at(Instant::now())
    }

    /// Scaled time since the clock, measured at `now`.
    pub fn elapsed_at(&self, now: Instant) -> f64 {
        (signed_secs_between(self.anchor, now) - self.offset) * self.base
    }

    /// Like [`elapsed`](Self::elapsed) but divided by 1000 (the base is applied first).
    pub fn elapsed_milli(&self) -> f64 {
        self.elapsed_milli_at(Instant::now())
    }

    /// Like [`elapsed_at`](Self::elapsed_at) but divided by 1000 (the base is applied first).
    pub fn elapsed_milli_at(&self, now: Instant) -> f64 {
        (signed_secs_between(self.anchor, now) - self.offset) * self.base / 1000.0
    }

    /// The clock offset from its anchor, in seconds. Mirrors Python's `clock` attribute
    /// relative to the anchor.
    pub fn offset_secs(&self) -> f64 {
        self.offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Returns `t0` shifted by `secs` (negative shifts go backwards).
    fn at(t0: Instant, secs: f64) -> Instant {
        if secs >= 0.0 {
            t0 + Duration::from_secs_f64(secs)
        } else {
            t0 - Duration::from_secs_f64(-secs)
        }
    }

    #[test]
    fn string_from_seconds_table() {
        let cases: &[(f64, bool, &str)] = &[
            (0.0, true, "00:00"),
            (0.0, false, "0:00"),
            (5.0, false, "0:05"),
            (59.4, true, "00:59"),
            (59.5, true, "01:00"),
            (60.0, true, "01:00"),
            (60.0, false, "1:00"),
            (60.4, true, "01:00"),
            (60.6, true, "01:01"),
            (61.0, true, "01:01"),
            (61.0, false, "1:01"),
            (90.0, true, "01:30"),
            (3600.0, true, "60:00"),
            (3600.0, false, "60:00"),
            (3661.0, true, "01h01"),
            (-1.0, true, "-00:01"),
            (-1.0, false, "-0:01"),
            (-60.0, true, "-01:00"),
            (-61.0, true, "-01:01"),
            (-61.0, false, "-1:01"),
            (-90.0, true, "-01:30"),
            (-90.0, false, "-1:30"),
            (-3600.0, true, "-60:00"),
            (-3600.0, false, "-60:00"),
            (-3661.0, true, "-01h01"),
            (125.7, true, "02:06"),
            (125.7, false, "2:06"),
            (-125.7, true, "-02:06"),
            (-125.7, false, "-2:06"),
        ];
        for &(raw, lz, expected) in cases {
            assert_eq!(string_from_seconds(raw, lz), expected, "seconds={raw} lz={lz}");
        }
    }

    #[test]
    fn string_to_seconds_table() {
        let cases: &[(&str, i64)] = &[
            ("00:00", 0),
            ("-00:00", 0),
            ("0:05", 5),
            ("00:59", 59),
            ("01:00", 60),
            ("01:01", 61),
            ("01:30", 90),
            ("10:05", 605),
            ("60:00", 3600),
            ("61:01", 3661),
            ("999:59", 59999),
            ("99h21", 357660),
            ("-00:01", -1),
            ("-00:30", -30),
            ("-01:00", -60),
            ("-01:30", -90),
            ("-05:30", -330),
            ("-10:30", -630),
            ("-60:00", -3600),
            ("-61:01", -3661),
            ("-999:59", -59999),
        ];
        for &(s, expected) in cases {
            assert_eq!(string_to_seconds(s), Ok(expected), "input={s}");
        }
    }

    #[test]
    fn string_to_seconds_invalid_input() {
        for s in ["", "invalid", "1:2:3", "1:2:3:4", "1", "::"] {
            assert!(
                matches!(string_to_seconds(s), Err(TimeParseError::Format(_))),
                "input={s:?}"
            );
        }
        for s in ["ab:cd", "1:ab", "ab:1"] {
            assert!(
                matches!(string_to_seconds(s), Err(TimeParseError::Number(_))),
                "input={s:?}"
            );
        }
        // Python raises IndexError for an empty first component.
        assert_eq!(string_to_seconds(":"), Err(TimeParseError::EmptyField));
    }

    #[test]
    fn string_to_seconds_overflow_is_reported() {
        let huge = format!("{}:00", i64::MAX);
        assert_eq!(string_to_seconds(&huge), Err(TimeParseError::Overflow));
    }

    #[test]
    fn event_time_to_string_various_times() {
        let cases: &[(f64, &str)] = &[
            (0.0, ""),
            (45.0, "00:45"),
            (60.0, "01:00"),
            (125.0, "02:05"),
            (3600.0, "60:00"),
            (3665.0, "61:05"),
        ];
        for &(t, expected) in cases {
            assert_eq!(event_time_to_string(t), expected, "time={t}");
        }
    }

    #[test]
    fn event_time_to_string_non_finite_matches_python() {
        assert_eq!(event_time_to_string(f64::NAN), "nan:nan");
        assert_eq!(event_time_to_string(f64::INFINITY), "nan:nan");
    }

    #[test]
    fn artisan_time_init_captures_anchor() {
        let t0 = Instant::now();
        let clock = ArtisanTime::new_at(t0);
        assert_eq!(clock.base(), 1000.0);
        assert_eq!(clock.offset_secs(), 0.0);
        assert_eq!(clock.anchor, t0);
    }

    #[test]
    fn artisan_time_default_base_and_real_clock() {
        let clock = ArtisanTime::default();
        assert_eq!(clock.base(), 1000.0);
        assert!(clock.elapsed() >= 0.0);
        assert!(clock.elapsed_milli() >= 0.0);
    }

    #[test]
    fn artisan_time_set_base_roundtrip() {
        let mut clock = ArtisanTime::new();
        for base in [0.0, 1e-10, 1e15, -100.0, 0.001, 1.0, 1000.0, 1e6, -1000.0] {
            clock.set_base(base);
            assert_eq!(clock.base(), base);
        }
        clock.set_base(f64::INFINITY);
        assert!(clock.base().is_infinite() && clock.base() > 0.0);
        clock.set_base(f64::NEG_INFINITY);
        assert!(clock.base().is_infinite() && clock.base() < 0.0);
        clock.set_base(f64::NAN);
        assert!(clock.base().is_nan());
    }

    #[test]
    fn artisan_time_start_resets_anchor() {
        let mut clock = ArtisanTime::new();
        let before = clock.anchor;
        std::thread::sleep(Duration::from_millis(1));
        clock.start();
        assert!(clock.anchor > before);
        assert_eq!(clock.offset_secs(), 0.0);
    }

    #[test]
    fn artisan_time_start_at_uses_given_instant() {
        let t0 = Instant::now();
        let mut clock = ArtisanTime::new_at(t0);
        let t1 = at(t0, 99999.123);
        clock.start_at(t1);
        assert_eq!(clock.anchor, t1);
    }

    #[test]
    fn artisan_time_multiple_start_calls() {
        let t0 = Instant::now();
        let mut clock = ArtisanTime::new_at(t0);
        clock.start_at(at(t0, 100.0));
        assert_eq!(clock.anchor, at(t0, 100.0));
        clock.start_at(at(t0, 200.0));
        assert_eq!(clock.anchor, at(t0, 200.0));
    }

    #[test]
    fn artisan_time_add_clock_cases() {
        let mut clock = ArtisanTime::new();
        clock.add_clock(5.5);
        assert_eq!(clock.offset_secs(), 5.5);
        clock.add_clock(-2.5);
        assert_eq!(clock.offset_secs(), 3.0);
        clock.add_clock(0.0);
        assert_eq!(clock.offset_secs(), 3.0);
    }

    #[test]
    fn artisan_time_add_clock_edge_cases() {
        let cases = [1e-10, 1e10, -1e10, f64::INFINITY, f64::NEG_INFINITY, f64::NAN];
        for period in cases {
            let mut clock = ArtisanTime::new();
            clock.add_clock(period);
            if period.is_nan() {
                assert!(clock.offset_secs().is_nan());
            } else {
                assert_eq!(clock.offset_secs(), period);
            }
        }
    }

    #[test]
    fn artisan_time_elapsed_calculates_difference() {
        let t0 = Instant::now();
        let clock = ArtisanTime::new_at(t0);
        assert_eq!(clock.elapsed_at(at(t0, 5.5)), 5500.0);
    }

    #[test]
    fn artisan_time_elapsed_with_custom_base() {
        let t0 = Instant::now();
        let mut clock = ArtisanTime::new_at(t0);
        clock.set_base(500.0);
        assert_eq!(clock.elapsed_at(at(t0, 2.0)), 1000.0);
    }

    #[test]
    fn artisan_time_elapsed_with_zero_and_negative_base() {
        let t0 = Instant::now();
        let mut clock = ArtisanTime::new_at(t0);
        clock.set_base(0.0);
        assert_eq!(clock.elapsed_at(at(t0, 5.0)), 0.0);
        clock.set_base(-1000.0);
        assert_eq!(clock.elapsed_at(at(t0, 3.0)), -3000.0);
    }

    #[test]
    fn artisan_time_elapsed_milli() {
        let t0 = Instant::now();
        let clock = ArtisanTime::new_at(t0);
        assert_eq!(clock.elapsed_milli_at(at(t0, 5.5)), 5.5);

        let mut scaled = ArtisanTime::new_at(t0);
        scaled.set_base(2000.0);
        assert_eq!(scaled.elapsed_milli_at(at(t0, 2.0)), 4.0);
    }

    #[test]
    fn artisan_time_clock_in_future_gives_negative_elapsed() {
        let t0 = Instant::now();
        let mut clock = ArtisanTime::new_at(t0);
        clock.add_clock(10.0);
        assert_eq!(clock.elapsed_at(t0), -10000.0);
        assert_eq!(clock.elapsed_milli_at(t0), -10.0);
    }

    #[test]
    fn artisan_time_small_and_large_differences() {
        let t0 = Instant::now();
        let clock = ArtisanTime::new_at(t0);
        let small = clock.elapsed_at(at(t0, 1e-9));
        assert!((small - 1e-6).abs() < 1e-9, "small={small}");

        let big = ArtisanTime::new_at(t0).elapsed_at(at(t0, 1e10));
        assert_eq!(big, 1e13);
    }

    #[test]
    fn artisan_time_infinite_and_nan_base() {
        let t0 = Instant::now();
        let mut inf = ArtisanTime::new_at(t0);
        inf.set_base(f64::INFINITY);
        let e = inf.elapsed_at(at(t0, 1.0));
        assert!(e.is_infinite() && e > 0.0);

        let mut nan = ArtisanTime::new_at(t0);
        nan.set_base(f64::NAN);
        assert!(nan.elapsed_at(at(t0, 1.0)).is_nan());
    }

    #[test]
    fn artisan_time_zero_difference() {
        let t0 = Instant::now();
        let clock = ArtisanTime::new_at(t0);
        assert_eq!(clock.elapsed_at(t0), 0.0);
        assert_eq!(clock.elapsed_milli_at(t0), 0.0);
    }

    #[test]
    fn artisan_time_zero_base_elapsed_milli_is_zero() {
        let t0 = Instant::now();
        let mut clock = ArtisanTime::new_at(t0);
        clock.set_base(0.0);
        assert_eq!(clock.elapsed_milli_at(at(t0, 1.0)), 0.0);
    }

    #[test]
    fn artisan_time_offset_precision_accumulation() {
        let mut clock = ArtisanTime::new();
        for _ in 0..1000 {
            clock.add_clock(0.001);
        }
        assert!((clock.offset_secs() - 1.0).abs() < 1e-8);
    }

    #[test]
    fn artisan_time_offset_overflow_is_stored() {
        let mut clock = ArtisanTime::new();
        let max = f64::MAX;
        clock.add_clock(max);
        assert_eq!(clock.offset_secs(), max);
    }

    #[test]
    fn artisan_time_base_changes_affect_later_reads() {
        let t0 = Instant::now();
        let mut clock = ArtisanTime::new_at(t0);
        assert_eq!(clock.elapsed_at(at(t0, 1.0)), 1000.0);
        clock.set_base(500.0);
        assert_eq!(clock.elapsed_at(at(t0, 1.0)), 500.0);
    }

    #[test]
    fn artisan_time_elapsed_matrix() {
        let cases: &[(f64, f64, f64)] = &[
            (1000.0, 1.0, 1000.0),
            (1.0, 1.0, 1.0),
            (0.0, 1.0, 0.0),
            (-1000.0, 1.0, -1000.0),
            (1000.0, 0.0, 0.0),
            (1000.0, -1.0, -1000.0),
        ];
        for &(base, diff, expected) in cases {
            let t0 = Instant::now();
            let mut clock = ArtisanTime::new_at(t0);
            clock.set_base(base);
            assert_eq!(clock.elapsed_at(at(t0, diff)), expected, "base={base} diff={diff}");
        }
    }

    #[test]
    fn artisan_time_add_clock_after_start() {
        let t0 = Instant::now();
        let mut clock = ArtisanTime::new_at(t0);
        clock.start_at(t0);
        clock.add_clock(5.0);
        assert_eq!(clock.offset_secs(), 5.0);
    }
}

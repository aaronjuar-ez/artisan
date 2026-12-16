//! Helpers shared by the importers.
//!
//! These mirror the Python helpers in `artisanlib/util.py` (`replace_duplicates`,
//! `fill_gaps`, `encodeLocalStrict`, `fromFtoCstrict`, `RoRfromFtoCstrict`,
//! `stringtoseconds`) and the CPython builtins the importers rely on
//! (`float()`, `int()`, `round()`).

use std::fmt;

/// An exception the Python code would raise (ValueError, IndexError, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Raise(pub String);

impl fmt::Display for Raise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) type PyResult<T> = Result<T, Raise>;

pub(crate) fn raise<T>(msg: impl Into<String>) -> PyResult<T> {
    Err(Raise(msg.into()))
}

/// Removes `_` digit separators the way `float()` and `int()` accept them.
fn strip_underscores(s: &str) -> PyResult<String> {
    if !s.contains('_') {
        return Ok(s.to_owned());
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        if c == '_' {
            let prev = i > 0 && bytes[i - 1].is_ascii_digit();
            let next = bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
            if !(prev && next) {
                return raise(format!("invalid literal {s:?}"));
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

/// Python `float(s)` for a `str` argument.
pub(crate) fn py_float(s: &str) -> PyResult<f64> {
    let t = strip_underscores(s.trim())?;
    t.parse::<f64>()
        .map_err(|_| Raise(format!("could not convert string to float: {s:?}")))
}

/// Python `int(s)` for a `str` argument.
pub(crate) fn py_int(s: &str) -> PyResult<i64> {
    let t = strip_underscores(s.trim())?;
    t.parse::<i64>()
        .map_err(|_| Raise(format!("invalid literal for int() with base 10: {s:?}")))
}

/// Python `int(round(v))`: round half to even, then truncate. Raises on NaN/inf.
pub(crate) fn py_round(v: f64) -> PyResult<i64> {
    if !v.is_finite() {
        return raise("cannot convert float NaN or infinity to integer");
    }
    Ok(v.round_ties_even() as i64)
}

/// Python `codecs.unicode_escape_encode(s)[0].decode('utf8')`, which is what
/// `encodeLocalStrict` does. Non-ASCII characters become `\xNN`, `\uNNNN` or `\UNNNNNNNN`.
pub(crate) fn encode_local_strict(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            ' '..='~' => out.push(c),
            c if (c as u32) < 0x100 => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c if (c as u32) < 0x1_0000 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => {
                let _ = write!(out, "\\U{:08x}", c as u32);
            }
        }
    }
    out
}

/// A JSON value read as a number, as `float()` would accept it.
pub(crate) fn json_number(v: &serde_json::Value) -> PyResult<f64> {
    v.as_f64().ok_or_else(|| Raise(format!("not a number: {v}")))
}

/// A JSON array, for the places where the Python code iterates over a list.
pub(crate) fn json_items(v: &serde_json::Value) -> PyResult<&Vec<serde_json::Value>> {
    v.as_array().ok_or_else(|| Raise(format!("not a list: {v}")))
}

/// `fromFtoCstrict`: converts a Fahrenheit temperature to Celsius. -1 is a sentinel and passes through.
pub(crate) fn from_f_to_c_strict(f: f64) -> f64 {
    if f == -1.0 {
        f
    } else {
        (f - 32.0) * (5.0 / 9.0)
    }
}

/// `RoRfromFtoCstrict`: converts a Fahrenheit rate of rise to Celsius. -1 passes through.
pub(crate) fn ror_from_f_to_c_strict(f: f64) -> f64 {
    if f == -1.0 {
        f
    } else {
        f * (5.0 / 9.0)
    }
}

/// `stringtoseconds`: parses `mm:ss`, `-mm:ss`, `hh h mm` style strings into seconds.
pub(crate) fn string_to_seconds(s: &str) -> PyResult<i64> {
    let mut parts: Vec<&str> = s.split(':').collect();
    let mut hours = false;
    if parts.len() != 2 {
        parts = s.split('h').collect();
        if parts.len() != 2 {
            return raise(format!("'{s}' is not a properly formatted time string"));
        }
        hours = true;
    }
    let first = parts[0]
        .chars()
        .next()
        .ok_or_else(|| Raise("string index out of range".into()))?;
    let mut seconds = if first != '-' {
        let mut sec = py_int(parts[1])?;
        sec += py_int(parts[0])? * 60;
        sec
    } else {
        let mut sec = py_int(parts[0])? * 60;
        sec -= py_int(parts[1])?;
        sec
    };
    if hours {
        seconds *= 60;
    }
    Ok(seconds)
}

/// `fill_gaps` from `util.py`: replaces -1 sentinels by interpolation, up to
/// `interpolate_max` samples per gap. Output values are always floats.
pub(crate) fn fill_gaps(ll: &[f64], interpolate_max: usize) -> Vec<f64> {
    let mut res: Vec<f64> = Vec::with_capacity(ll.len());
    let mut last_val: f64 = -1.0;
    let mut skip: usize = 0;
    let n = ll.len();
    for i in 0..n {
        if i < skip {
            continue;
        }
        let e = ll[i];
        if i == 0 && e == -1.0 && last_val == -1.0 {
            // a prefix of -1 is replaced by the first non -1 value among the first five
            let mut s = -1.0;
            for &ee in ll.iter().take(5) {
                if ee != -1.0 {
                    s = ee;
                    break;
                }
            }
            res.push(s);
            last_val = s;
        } else if e == -1.0 && last_val != -1.0 {
            let next = (i + 1..n).find(|&j| ll[j] != -1.0);
            match next {
                None => {
                    // no further valid values, append the tail
                    res.extend_from_slice(&ll[i..]);
                    return res;
                }
                Some(next_idx) => {
                    let next_val = ll[next_idx];
                    if interpolate_max < next_idx - i {
                        // gap too big
                        res.extend_from_slice(&ll[i..next_idx]);
                    } else {
                        let step = (next_val - last_val) / ((next_idx - i) as f64 + 1.0);
                        for _ in 0..(next_idx - i) {
                            last_val += step;
                            res.push(last_val);
                        }
                    }
                    skip = next_idx;
                }
            }
        } else {
            res.push(e);
            last_val = e;
        }
    }
    res
}

/// `replace_duplicates` from `util.py`: blanks repeated readings (keeping at most
/// 20 in a row), restores the last reading and fills small gaps.
pub(crate) fn replace_duplicates(data: &[f64]) -> Vec<f64> {
    const MAX_ELIMINATIONS: usize = 20;
    let mut lv: f64 = -1.0;
    let mut core: Vec<f64> = Vec::with_capacity(data.len());
    for &v in data {
        let tail = &core[core.len().saturating_sub(MAX_ELIMINATIONS)..];
        if v == lv && !tail.iter().all(|&x| x == -1.0) {
            core.push(-1.0);
        } else {
            core.push(v);
            lv = v;
        }
    }
    if let (Some(last), Some(slot)) = (data.last(), core.last_mut()) {
        *slot = *last;
    }
    fill_gaps(&core, 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_float_and_int() {
        assert_eq!(py_float(" 1_000.5 ").unwrap(), 1000.5);
        assert!(py_float("1__0").is_err());
        assert!(py_float("").is_err());
        assert_eq!(py_int("+7").unwrap(), 7);
        assert!(py_int("7.0").is_err());
    }

    #[test]
    fn python_round_is_half_even() {
        assert_eq!(py_round(0.5).unwrap(), 0);
        assert_eq!(py_round(1.5).unwrap(), 2);
        assert_eq!(py_round(2.5).unwrap(), 2);
        assert!(py_round(f64::NAN).is_err());
    }

    #[test]
    fn unicode_escape_matches_python() {
        assert_eq!(encode_local_strict("Gr\u{fc}n"), "Gr\\xfcn");
        assert_eq!(encode_local_strict("a\\b\n"), "a\\\\b\\n");
        assert_eq!(encode_local_strict("\u{20ac}"), "\\u20ac");
        assert_eq!(encode_local_strict("\u{1f600}"), "\\U0001f600");
    }

    #[test]
    fn stringtoseconds_matches_python() {
        assert_eq!(string_to_seconds("03:15").unwrap(), 195);
        assert_eq!(string_to_seconds("-01:30").unwrap(), -90);
        assert_eq!(string_to_seconds("2h05").unwrap(), 7500);
        assert!(string_to_seconds("3").is_err());
    }

    #[test]
    fn replace_duplicates_blanks_repeats_and_fills() {
        // repeated 200.0 readings become -1 and the gap is interpolated
        let out = replace_duplicates(&[100.0, 100.0, 100.0, 110.0]);
        let expected = [100.0, 100.0 + 10.0 / 3.0, 100.0 + 20.0 / 3.0, 110.0];
        assert_eq!(out.len(), 4);
        for (a, b) in out.iter().zip(expected) {
            assert!((a - b).abs() < 1e-9, "{a} != {b}");
        }
        // a leading -1 prefix takes the first valid value
        assert_eq!(replace_duplicates(&[-1.0, 50.0])[0], 50.0);
        assert!(replace_duplicates(&[]).is_empty());
    }

    #[test]
    fn fill_gaps_big_gap_is_kept() {
        let out = fill_gaps(&[1.0, -1.0, -1.0, -1.0, 5.0], 2);
        assert_eq!(out, vec![1.0, -1.0, -1.0, -1.0, 5.0]);
        let out = fill_gaps(&[1.0, -1.0, 3.0], 100);
        assert_eq!(out, vec![1.0, 2.0, 3.0]);
    }
}

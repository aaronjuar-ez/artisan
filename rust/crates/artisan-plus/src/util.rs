//! Helpers for preparing profile values for the server, ported from `plus/util.py`.
//!
//! The `add_*2dict` functions read a profile value by key and, if it is set and in
//! range, write the converted value under a target key. Missing, falsy and
//! out-of-range values are dropped, as in Python.

use crate::py::{json_truthy, num_of, number_json, truthy};
use artisan_pyliteral::Value;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, Offset, TimeZone, Utc};
use serde_json::{Map, Value as Json};

/// Temperature unit of a profile or of the running application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempMode {
    /// Celsius.
    C,
    /// Fahrenheit.
    F,
}

impl TempMode {
    /// Parses Artisan's `'C'` / `'F'` mode string.
    #[must_use]
    pub fn from_str_code(s: &str) -> Option<Self> {
        match s {
            "C" => Some(Self::C),
            "F" => Some(Self::F),
            _ => None,
        }
    }
}

// Timestamps

/// Splits an epoch into whole seconds and microseconds, as Python's
/// `datetime.fromtimestamp` does (round half to even on the fraction).
fn split_epoch(epoch: f64) -> (i64, i64) {
    let mut secs = epoch.trunc() as i64;
    let mut micro = ((epoch - epoch.trunc()) * 1e6).round_ties_even() as i64;
    if micro >= 1_000_000 {
        secs += 1;
        micro -= 1_000_000;
    } else if micro < 0 {
        secs -= 1;
        micro += 1_000_000;
    }
    (secs, micro)
}

/// Formats an epoch like Python's `util.epoch2ISO8601`, e.g. `2018-10-12T12:55:12.999Z`.
///
/// The milliseconds are rounded, so a fraction of 0.9995 s or more prints as `.1000`,
/// as the Python `%03.0f` format does.
#[must_use]
pub fn epoch2iso8601(epoch: f64) -> String {
    let (secs, micro) = split_epoch(epoch);
    let dt = DateTime::<Utc>::from_timestamp(secs, 0).unwrap_or(DateTime::UNIX_EPOCH);
    let ms = (micro as f64 / 1000.0).round_ties_even() as i64;
    format!("{}.{ms:03}Z", dt.format("%Y-%m-%dT%H:%M:%S"))
}

/// Parses an ISO 8601 timestamp to an epoch like Python's `util.ISO86012epoch`.
///
/// Timestamps without a zone are read as local time, as `dateutil` does. Returns
/// `None` if the text cannot be parsed.
#[must_use]
pub fn iso8601_to_epoch(ts: &str) -> Option<f64> {
    let ts = ts.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(ts) {
        return Some(dt.timestamp() as f64 + f64::from(dt.timestamp_subsec_micros()) / 1e6);
    }
    let naive = NaiveDateTime::parse_from_str(ts, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|_| NaiveDateTime::parse_from_str(ts, "%Y-%m-%d %H:%M:%S%.f"))
        .or_else(|_| {
            NaiveDate::parse_from_str(ts, "%Y-%m-%d").map(|d| d.and_hms_opt(0, 0, 0).unwrap_or_default())
        })
        .ok()?;
    let local = Local.from_local_datetime(&naive).single()?;
    Some(local.timestamp() as f64 + f64::from(local.timestamp_subsec_micros()) / 1e6)
}

/// Local offset from UTC in seconds, as Python's `util.getGMToffset` (0 if unknown).
#[must_use]
pub fn local_gmt_offset_secs() -> i64 {
    i64::from(Local::now().offset().fix().local_minus_utc())
}

// Numbers

/// Python `limitnum`: `None` if `n` is missing or outside the optional bounds.
#[must_use]
pub fn limitnum(minn: Option<f64>, maxn: Option<f64>, n: Option<f64>) -> Option<f64> {
    let n = n?;
    if maxn.is_some_and(|m| n > m) || minn.is_some_and(|m| n < m) {
        None
    } else {
        Some(n)
    }
}

/// Python `limittemp`: temperatures in C must lie in `[-50, 1000]`.
#[must_use]
pub fn limittemp(temp: Option<f64>) -> Option<f64> {
    temp.filter(|t| !t.is_nan() && *t <= 1000.0 && *t >= -50.0)
}

/// Python `limittime`: durations in seconds must lie in `[0, 3600]`.
#[must_use]
pub fn limittime(tx: Option<f64>) -> Option<f64> {
    tx.filter(|t| !t.is_nan() && *t <= 3600.0 && *t >= 0.0)
}

/// Python `limittext`: truncates to `maxlen` characters and appends `..`.
#[must_use]
pub fn limittext(maxlen: usize, s: Option<&str>) -> Option<String> {
    let s = s?;
    if s.chars().count() > maxlen {
        Some(format!("{}..", s.chars().take(maxlen).collect::<String>()))
    } else {
        Some(s.to_owned())
    }
}

/// Python `float2floatMin`: rounds to `n` decimals and returns an integer when the
/// result is whole. `None` stays `None`.
#[must_use]
pub fn float2float_min(f: Option<f64>, n: i64) -> Option<Json> {
    let f = f?;
    Some(number_json(artisan_units::float2float(f, n)))
}

/// Temperature in C from a value in `mode` (`None` means the application mode).
/// Fahrenheit values `-1` and NaN pass through unchanged.
#[must_use]
pub fn temp2c(temp: f64, mode: TempMode) -> f64 {
    if mode == TempMode::F { from_f_to_c(temp) } else { temp }
}

fn from_f_to_c(f: f64) -> f64 {
    if f == -1.0 || f.is_nan() { f } else { (f - 32.0) * (5.0 / 9.0) }
}

/// Rate of rise in C from one in `mode`. Sentinels pass through as in [`temp2c`].
#[must_use]
pub fn ror_temp2c(ror: f64, mode: TempMode) -> f64 {
    if mode == TempMode::F && ror != -1.0 && !ror.is_nan() { ror * (5.0 / 9.0) } else { ror }
}

// Dicts (profile source -> record target)

/// Python `addString2dict`: copies a string after decoding Artisan's escapes.
pub fn add_string2dict(src: &Value, key_src: &str, dst: &mut Map<String, Json>, key_dst: &str, maxlen: usize) {
    if let Some(v) = src.get(key_src).filter(|v| truthy(v)) {
        let txt = match v {
            Value::Str(s) => decode_local(s).and_then(|d| limittext(maxlen, Some(&d))),
            _ => None,
        };
        if let Some(txt) = txt {
            dst.insert(key_dst.to_owned(), Json::String(txt));
        }
    }
}

/// Python `addNum2dict`. `factor` multiplies the value before the range check.
/// Zero results are dropped.
#[allow(clippy::too_many_arguments)]
pub fn add_num2dict(
    src: &Value,
    key_src: &str,
    dst: &mut Map<String, Json>,
    key_dst: &str,
    minn: Option<f64>,
    maxn: Option<f64>,
    digits: i64,
    factor: f64,
) {
    let Some(v) = src.get(key_src).filter(|v| truthy(v)) else {
        return;
    };
    let Some(n) = num_of(v) else {
        return;
    };
    if let Some(j) = float2float_min(limitnum(minn, maxn, Some(n * factor)), digits) {
        if json_truthy(&j) {
            dst.insert(key_dst.to_owned(), j);
        }
    }
}

/// Python `addAllNum2dict` with a list of `(source, target)` keys.
#[allow(clippy::too_many_arguments)]
pub fn add_all_num2dict(
    src: &Value,
    dst: &mut Map<String, Json>,
    pairs: &[(&str, &str)],
    minn: Option<f64>,
    maxn: Option<f64>,
    digits: i64,
    factor: f64,
) {
    for (k_src, k_dst) in pairs {
        add_num2dict(src, k_src, dst, k_dst, minn, maxn, digits, factor);
    }
}

/// Python `addTime2dict`: a duration in seconds, one decimal.
pub fn add_time2dict(src: &Value, key_src: &str, dst: &mut Map<String, Json>, key_dst: &str) {
    let Some(v) = src.get(key_src).filter(|v| truthy(v)) else {
        return;
    };
    if let Some(tx) = num_of(v).and_then(|n| limittime(Some(n))) {
        if let Some(j) = float2float_min(Some(tx), 1) {
            dst.insert(key_dst.to_owned(), j);
        }
    }
}

/// Python `addAllTime2dict` with a list of `(source, target)` keys.
pub fn add_all_time2dict(src: &Value, dst: &mut Map<String, Json>, pairs: &[(&str, &str)]) {
    for (k_src, k_dst) in pairs {
        add_time2dict(src, k_src, dst, k_dst);
    }
}

/// Python `addTemp2dict`: a temperature, converted to C with `mode`
/// (`None` = the application mode `app_mode`).
pub fn add_temp2dict(
    src: &Value,
    key_src: &str,
    dst: &mut Map<String, Json>,
    key_dst: &str,
    mode: Option<TempMode>,
    app_mode: TempMode,
) {
    let Some(v) = src.get(key_src).filter(|v| truthy(v)) else {
        return;
    };
    let Some(n) = num_of(v) else {
        return;
    };
    let temp = limittemp(Some(temp2c(n, mode.unwrap_or(app_mode))));
    if let Some(t) = temp.filter(|t| *t != -1.0 && !t.is_nan()) {
        if let Some(j) = float2float_min(Some(t), 1) {
            dst.insert(key_dst.to_owned(), j);
        }
    }
}

/// Python `addAllTemp2dict` with a list of `(source, target)` keys, application mode.
pub fn add_all_temp2dict(src: &Value, dst: &mut Map<String, Json>, pairs: &[(&str, &str)], app_mode: TempMode) {
    for (k_src, k_dst) in pairs {
        add_temp2dict(src, k_src, dst, k_dst, None, app_mode);
    }
}

/// Python `addRoRTemp2dict`: a rate of rise, converted with `mode`.
pub fn add_ror_temp2dict(
    src: &Value,
    key_src: &str,
    dst: &mut Map<String, Json>,
    key_dst: &str,
    mode: Option<TempMode>,
    app_mode: TempMode,
) {
    let Some(v) = src.get(key_src).filter(|v| truthy(v)) else {
        return;
    };
    let Some(n) = num_of(v) else {
        return;
    };
    if let Some(t) = limittemp(Some(ror_temp2c(n, mode.unwrap_or(app_mode)))) {
        if let Some(j) = float2float_min(Some(t), 1) {
            dst.insert(key_dst.to_owned(), j);
        }
    }
}

/// Python `addTempDiff2dict`: a temperature difference (no offset), converted
/// from F to C when the application mode is F.
pub fn add_temp_diff2dict(src: &Value, key_src: &str, dst: &mut Map<String, Json>, key_dst: &str, app_mode: TempMode) {
    let Some(v) = src.get(key_src).filter(|v| truthy(v)) else {
        return;
    };
    let Some(n) = num_of(v) else {
        return;
    };
    let converted = if app_mode == TempMode::F && !n.is_nan() && n != -1.0 { n * 5.0 / 9.0 } else { n };
    if let Some(t) = limittemp(Some(converted)).filter(|t| *t != -1.0 && !t.is_nan()) {
        if let Some(j) = float2float_min(Some(t), 1) {
            dst.insert(key_dst.to_owned(), j);
        }
    }
}

/// Python `add2dict`: copies the value unchanged if it is set (truthy).
pub fn add2dict(src: &Value, key_src: &str, dst: &mut Map<String, Json>, key_dst: &str) {
    if let Some(v) = src.get(key_src).filter(|v| truthy(v)) {
        dst.insert(key_dst.to_owned(), v.to_json());
    }
}

// Escapes (Python's unicode_escape codec, as used by decodeLocal/encodeLocal)

/// Python `decodeLocal`: interprets backslash escapes as Python's `unicode_escape`
/// codec does, on the UTF-8 bytes of `s`. Returns `None` for invalid escapes.
///
/// Non-ASCII characters come out as their UTF-8 bytes read as Latin-1, which is
/// what the Python codec does with `str` input. Unknown escapes are kept as written.
#[must_use]
pub fn decode_local(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c != b'\\' {
            out.push(char::from(c));
            i += 1;
            continue;
        }
        i += 1;
        let &e = b.get(i)?;
        i += 1;
        match e {
            b'\\' => out.push('\\'),
            b'\'' => out.push('\''),
            b'"' => out.push('"'),
            b'a' => out.push('\u{7}'),
            b'b' => out.push('\u{8}'),
            b'f' => out.push('\u{c}'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'v' => out.push('\u{b}'),
            b'0'..=b'7' => {
                let mut v = u32::from(e - b'0');
                for _ in 0..2 {
                    match b.get(i) {
                        Some(d @ b'0'..=b'7') => {
                            v = v * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(char::from_u32(v)?);
            }
            b'x' => {
                let v = hex_digits(b, i, 2)?;
                i += 2;
                out.push(char::from_u32(v)?);
            }
            b'u' => {
                let v = hex_digits(b, i, 4)?;
                i += 4;
                out.push(char::from_u32(v)?);
            }
            b'U' => {
                let v = hex_digits(b, i, 8)?;
                i += 8;
                out.push(char::from_u32(v)?);
            }
            b'\n' => {}
            _ => {
                out.push('\\');
                out.push(char::from(e));
            }
        }
    }
    Some(out)
}

fn hex_digits(b: &[u8], start: usize, n: usize) -> Option<u32> {
    let digits = b.get(start..start + n)?;
    let text = std::str::from_utf8(digits).ok()?;
    if !text.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(text, 16).ok()
}

/// Python `encodeLocal`: escapes text as Python's `unicode_escape` codec does.
#[must_use]
pub fn encode_local(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        let code = u32::from(ch);
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ if (0x20..0x7f).contains(&code) => out.push(ch),
            _ if code < 0x100 => out.push_str(&format!("\\x{code:02x}")),
            _ if code < 0x1_0000 => out.push_str(&format!("\\u{code:04x}")),
            _ => out.push_str(&format!("\\U{code:08x}")),
        }
    }
    out
}

// Account state and web links

/// Account limits and notification counts from a server response.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountState {
    /// Roast limit of the account (`-1` if unknown).
    pub rlimit: f64,
    /// Roasts used (`-1` if unknown).
    pub rused: f64,
    /// Subscription or plan name (empty if unknown).
    pub pu: String,
    /// Count of unqualified notifications.
    pub notifications: i64,
    /// Machine names with matching notifications.
    pub machines: Vec<String>,
}

impl Default for AccountState {
    fn default() -> Self {
        Self { rlimit: -1.0, rused: -1.0, pu: String::new(), notifications: 0, machines: Vec::new() }
    }
}

/// Python `extractInfo`: returns the value of `attr` if it is a non-empty string or
/// a number, else `None`.
#[must_use]
pub fn extract_info(res: &Json, attr: &str) -> Option<Json> {
    let v = res.get(attr)?;
    match v {
        Json::String(s) if !s.is_empty() => Some(v.clone()),
        Json::Number(_) | Json::Bool(_) => Some(v.clone()),
        _ => None,
    }
}

/// Python `extractAccountState`: reads limits, plan and notifications from a
/// response. Missing or malformed fields keep their defaults.
#[must_use]
pub fn extract_account_state(response: &Json) -> AccountState {
    let mut st = AccountState::default();
    let Some(obj) = response.as_object() else {
        return st;
    };
    if let Some(ol) = obj.get("ol") {
        if let Some(r) = ol.get("rlimit").and_then(Json::as_f64) {
            st.rlimit = r;
        }
        if let Some(r) = ol.get("rused").and_then(Json::as_f64) {
            st.rused = r;
        }
    }
    if let Some(pu) = obj.get("pu") {
        st.pu = match pu {
            Json::String(s) => s.clone(),
            other => other.to_string(),
        };
    }
    if let Some(nd) = obj.get("notifications") {
        if let Some(n) = nd.get("unqualified").and_then(Json::as_i64) {
            st.notifications = n;
        }
        if let Some(arr) = nd.get("machines").and_then(Json::as_array) {
            st.machines = arr.iter().filter_map(|m| m.as_str().map(str::to_owned)).collect();
        }
    }
    st
}

/// Base URL of the web application's landing page.
#[must_use]
pub fn plus_link() -> String {
    format!("{}/", crate::config::WEB_BASE_URL)
}

/// Link to a store page.
#[must_use]
pub fn store_link(plus_store: &str) -> String {
    format!("{}/stores;id={plus_store}", crate::config::WEB_BASE_URL)
}

/// Link to a coffee page.
#[must_use]
pub fn coffee_link(plus_coffee: &str) -> String {
    format!("{}/coffees;id={plus_coffee}", crate::config::WEB_BASE_URL)
}

/// Link to a blend page.
#[must_use]
pub fn blend_link(plus_blend: &str) -> String {
    format!("{}/blends;id={plus_blend}", crate::config::WEB_BASE_URL)
}

/// Link to a roast page.
#[must_use]
pub fn roast_link(plus_roast: &str) -> String {
    format!("{}/roasts;id={plus_roast}", crate::config::WEB_BASE_URL)
}

/// Link to the reminders page.
#[must_use]
pub fn reminders_link() -> String {
    format!("{}/reminders", crate::config::WEB_BASE_URL)
}

/// Link to the scheduler page.
#[must_use]
pub fn scheduler_link() -> String {
    format!("{}/schedule", crate::config::WEB_BASE_URL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use indexmap::IndexMap;
    use serde_json::json;

    fn dict(pairs: &[(&str, Value)]) -> Value {
        let map: IndexMap<String, Value> = pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        Value::from_str_map(map)
    }

    // FileOperations / DateTimeConversions

    #[test]
    fn epoch_formats_as_artisan_iso() {
        assert_eq!(epoch2iso8601(1_697_380_245.123_456), "2023-10-15T14:30:45.123Z");
        assert!(epoch2iso8601(1_672_531_200.0).starts_with("2023-01-01T00:00:00"));
        assert!(epoch2iso8601(1_672_531_200.0).ends_with('Z'));
    }

    #[test]
    fn epoch_rounds_milliseconds_like_python() {
        // 0.9996 s rounds to 1000 ms, which the Python %03.0f format keeps as "1000".
        assert_eq!(epoch2iso8601(0.9996), "1970-01-01T00:00:00.1000Z");
    }

    #[test]
    fn iso_parses_and_round_trips() {
        let e = iso8601_to_epoch("2023-10-15T14:30:45.123Z").unwrap();
        assert!((e - 1_697_380_245.123).abs() < 1e-6);
        assert_eq!(iso8601_to_epoch("not a date"), None);
        let e2 = iso8601_to_epoch("2023-01-01T00:00:00.000Z").unwrap();
        assert!((e2 - 1_672_531_200.0).abs() < 1e-6);
    }

    #[test]
    fn gmt_offset_is_within_range() {
        let o = local_gmt_offset_secs();
        assert!((-43_200..=50_400).contains(&o), "{o}");
    }

    // TemperatureConversions

    #[test]
    fn f_to_c_conversions() {
        assert!((temp2c(212.0, TempMode::F) - 100.0).abs() < 1e-9);
        assert!((temp2c(32.0, TempMode::F)).abs() < 1e-9);
        assert_eq!(temp2c(-1.0, TempMode::F), -1.0);
        assert_eq!(temp2c(100.0, TempMode::C), 100.0);
        assert!(temp2c(f64::NAN, TempMode::F).is_nan());
        assert!((ror_temp2c(18.0, TempMode::F) - 10.0).abs() < 1e-9);
        assert_eq!(ror_temp2c(10.0, TempMode::C), 10.0);
    }

    #[test]
    fn temperature_diff_and_ror_follow_app_mode() {
        let src = dict(&[("d", Value::Float(18.0))]);
        let mut dst = Map::new();
        add_temp_diff2dict(&src, "d", &mut dst, "CM_ETD", TempMode::F);
        assert_eq!(dst["CM_ETD"], json!(10));
        let mut dst = Map::new();
        add_temp_diff2dict(&src, "d", &mut dst, "CM_ETD", TempMode::C);
        assert_eq!(dst["CM_ETD"], json!(18));
        let invalid = dict(&[("d", Value::Float(-1.0))]);
        let mut dst = Map::new();
        add_temp_diff2dict(&invalid, "d", &mut dst, "x", TempMode::F);
        assert!(dst.is_empty());
    }

    #[test]
    fn temp_uses_profile_mode_when_given() {
        let src = dict(&[("t", Value::Float(212.0))]);
        let mut dst = Map::new();
        add_temp2dict(&src, "t", &mut dst, "T", Some(TempMode::F), TempMode::C);
        assert_eq!(dst["T"], json!(100));
        let mut dst = Map::new();
        add_temp2dict(&src, "t", &mut dst, "T", None, TempMode::C);
        assert_eq!(dst["T"], json!(212));
    }

    #[test]
    fn temp_limits_drop_out_of_range() {
        assert_eq!(limittemp(Some(25.0)), Some(25.0));
        assert_eq!(limittemp(Some(1500.0)), None);
        assert_eq!(limittemp(Some(-100.0)), None);
        assert_eq!(limittemp(None), None);
        assert_eq!(limittemp(Some(f64::NAN)), None);
    }

    // NumberAndTextLimiting

    #[test]
    fn float2float_min_returns_int_when_whole() {
        assert_eq!(float2float_min(Some(5.0), 1), Some(json!(5)));
        assert_eq!(float2float_min(Some(5.5), 1), Some(json!(5.5)));
        assert_eq!(float2float_min(None, 1), None);
        assert_eq!(float2float_min(Some(f64::NAN), 2), Some(json!(0)));
    }

    #[test]
    fn limitnum_respects_bounds() {
        assert_eq!(limitnum(Some(0.0), Some(100.0), Some(50.0)), Some(50.0));
        assert_eq!(limitnum(Some(10.0), Some(100.0), Some(5.0)), None);
        assert_eq!(limitnum(Some(0.0), Some(100.0), Some(150.0)), None);
        assert_eq!(limitnum(Some(0.0), Some(100.0), None), None);
        assert_eq!(limitnum(None, None, Some(50.0)), Some(50.0));
    }

    #[test]
    fn limittime_bounds() {
        assert_eq!(limittime(Some(1800.0)), Some(1800.0));
        assert_eq!(limittime(Some(7200.0)), None);
        assert_eq!(limittime(Some(-100.0)), None);
        assert_eq!(limittime(None), None);
    }

    #[test]
    fn limittext_truncates_with_ellipsis() {
        assert_eq!(limittext(10, Some("Hello")).as_deref(), Some("Hello"));
        assert_eq!(limittext(5, Some("Hello World")).as_deref(), Some("Hello.."));
        assert_eq!(limittext(10, None), None);
        assert_eq!(limittext(10, Some("")).as_deref(), Some(""));
    }

    // DataExtraction / dict helpers

    #[test]
    fn add_num2dict_drops_zero_and_out_of_range() {
        let src = dict(&[("a", Value::Int(42)), ("z", Value::Int(0)), ("big", Value::Int(5000))]);
        let mut dst = Map::new();
        add_num2dict(&src, "a", &mut dst, "A", Some(0.0), Some(100.0), 0, 1.0);
        add_num2dict(&src, "z", &mut dst, "Z", None, None, 1, 1.0);
        add_num2dict(&src, "big", &mut dst, "B", Some(0.0), Some(999.0), 0, 1.0);
        assert_eq!(dst.get("A"), Some(&json!(42)));
        assert!(!dst.contains_key("Z"));
        assert!(!dst.contains_key("B"));
    }

    #[test]
    fn add_num2dict_applies_factor_before_limit() {
        let src = dict(&[("bu", Value::Float(2500.0))]);
        let mut dst = Map::new();
        add_num2dict(&src, "bu", &mut dst, "CO2", None, None, 3, 1.0 / 1000.0);
        assert_eq!(dst["CO2"], json!(2.5));
    }

    #[test]
    fn add_num2dict_ignores_non_numbers() {
        let src = dict(&[("a", Value::Str("Gas".into()))]);
        let mut dst = Map::new();
        add_num2dict(&src, "a", &mut dst, "A", None, None, 1, 1.0);
        assert!(dst.is_empty());
    }

    #[test]
    fn add_string2dict_decodes_and_limits() {
        let src = dict(&[("title", Value::Str("Test Roast".into())), ("e", Value::Str("a\\nb".into()))]);
        let mut dst = Map::new();
        add_string2dict(&src, "title", &mut dst, "label", 255);
        add_string2dict(&src, "e", &mut dst, "notes", 1023);
        add_string2dict(&src, "missing", &mut dst, "x", 10);
        assert_eq!(dst["label"], json!("Test Roast"));
        assert_eq!(dst["notes"], json!("a\nb"));
        assert!(!dst.contains_key("x"));
    }

    #[test]
    fn add_time2dict_limits_and_rounds() {
        let src = dict(&[("t", Value::Float(120.04)), ("long", Value::Float(4000.0))]);
        let mut dst = Map::new();
        add_time2dict(&src, "t", &mut dst, "TP");
        add_time2dict(&src, "long", &mut dst, "L");
        assert_eq!(dst["TP"], json!(120));
        assert!(!dst.contains_key("L"));
    }

    #[test]
    fn add2dict_copies_truthy_values_only() {
        let src = dict(&[("id", Value::Str("u1".into())), ("empty", Value::Str(String::new()))]);
        let mut dst = Map::new();
        add2dict(&src, "id", &mut dst, "id");
        add2dict(&src, "empty", &mut dst, "e");
        assert_eq!(dst["id"], json!("u1"));
        assert!(!dst.contains_key("e"));
    }

    // Escapes

    #[test]
    fn decode_local_handles_escapes_like_python() {
        assert_eq!(decode_local("a\\nb").as_deref(), Some("a\nb"));
        assert_eq!(decode_local("x\\x41\\u0041").as_deref(), Some("xAA"));
        assert_eq!(decode_local("\\q").as_deref(), Some("\\q"));
        assert_eq!(decode_local("\\101").as_deref(), Some("A"));
        assert_eq!(decode_local("\\\\").as_deref(), Some("\\"));
        assert_eq!(decode_local("trailing\\"), None);
        assert_eq!(decode_local("\\xZZ"), None);
    }

    #[test]
    fn decode_local_turns_non_ascii_into_latin1_mojibake_like_python() {
        // codecs.unicode_escape_decode('é') == 'Ã©' in CPython.
        assert_eq!(decode_local("é").as_deref(), Some("Ã©"));
    }

    #[test]
    fn encode_local_escapes_like_python() {
        assert_eq!(encode_local("a\\b\tc\u{7f}\u{e9}\u{20ac}\u{1F600}"), "a\\\\b\\tc\\x7f\\xe9\\u20ac\\U0001f600");
        assert_eq!(encode_local("plain"), "plain");
    }

    // AccountState / web links

    #[test]
    fn extract_account_state_complete_partial_and_empty() {
        let full = json!({
            "ol": {"rlimit": 100.0, "rused": 50.0},
            "pu": "premium",
            "notifications": {"unqualified": 5, "machines": ["machine1", "machine2"]},
        });
        let st = extract_account_state(&full);
        assert_eq!(st.rlimit, 100.0);
        assert_eq!(st.rused, 50.0);
        assert_eq!(st.pu, "premium");
        assert_eq!(st.notifications, 5);
        assert_eq!(st.machines, vec!["machine1", "machine2"]);

        let empty = extract_account_state(&json!({}));
        assert_eq!(empty, AccountState::default());

        let partial = extract_account_state(&json!({"ol": {"rlimit": 200.0}, "pu": "basic"}));
        assert_eq!(partial.rlimit, 200.0);
        assert_eq!(partial.rused, -1.0);
        assert_eq!(partial.pu, "basic");
        assert_eq!(partial.notifications, 0);
        assert!(partial.machines.is_empty());
    }

    #[test]
    fn extract_info_requires_non_empty_string_or_number() {
        assert_eq!(extract_info(&json!({"k": "v"}), "k"), Some(json!("v")));
        assert_eq!(extract_info(&json!({"k": ""}), "k"), None);
        assert_eq!(extract_info(&json!({"k": 42}), "k"), Some(json!(42)));
        assert_eq!(extract_info(&json!({"k": 2.5}), "k"), Some(json!(2.5)));
        assert_eq!(extract_info(&json!({"o": "v"}), "k"), None);
    }

    #[test]
    fn web_links() {
        assert_eq!(plus_link(), "https://artisan.plus/");
        assert_eq!(store_link("store123"), "https://artisan.plus/stores;id=store123");
        assert_eq!(coffee_link("coffee456"), "https://artisan.plus/coffees;id=coffee456");
        assert_eq!(blend_link("blend789"), "https://artisan.plus/blends;id=blend789");
        assert_eq!(roast_link("roast101"), "https://artisan.plus/roasts;id=roast101");
        assert_eq!(reminders_link(), "https://artisan.plus/reminders");
        assert_eq!(scheduler_link(), "https://artisan.plus/schedule");
    }
}

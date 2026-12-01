//! The profile dictionary the importers return, and helpers to fill it.
//!
//! `Profile` is an ordered map with the same keys and value shapes as the
//! `ProfileData` dict built by the Python importers. Insertion order follows the
//! order in which the Python code assigns keys.

use artisan_pyliteral::Value;
use chrono::{DateTime, Datelike, Local, Offset, TimeZone, Timelike};
use indexmap::IndexMap;

/// Ordered profile dictionary, ready for `Value::from_str_map(map).to_repr()`.
pub type Profile = IndexMap<String, Value>;

pub(crate) fn s(x: impl Into<String>) -> Value {
    Value::Str(x.into())
}

pub(crate) fn int(x: i64) -> Value {
    Value::Int(x)
}

pub(crate) fn flt(x: f64) -> Value {
    Value::Float(x)
}

pub(crate) fn ints(xs: &[i64]) -> Value {
    Value::List(xs.iter().map(|&x| Value::Int(x)).collect())
}

pub(crate) fn floats(xs: &[f64]) -> Value {
    Value::List(xs.iter().map(|&x| Value::Float(x)).collect())
}

pub(crate) fn strs<S: AsRef<str>>(xs: &[S]) -> Value {
    Value::List(xs.iter().map(|x| Value::Str(x.as_ref().to_owned())).collect())
}

pub(crate) fn bools(xs: &[bool]) -> Value {
    Value::List(xs.iter().map(|&x| Value::Bool(x)).collect())
}

pub(crate) fn list(items: Vec<Value>) -> Value {
    Value::List(items)
}

/// `time.timezone`: seconds west of UTC for standard (non-DST) time.
pub(crate) fn time_timezone() -> i64 {
    let year = Local::now().year();
    let offset_at = |month: u32| -> Option<i64> {
        Local
            .with_ymd_and_hms(year, month, 1, 12, 0, 0)
            .single()
            .map(|dt| i64::from(dt.offset().fix().local_minus_utc()))
    };
    // the standard offset is the smaller of the January and July offsets
    let std_east = match (offset_at(1), offset_at(7)) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => 0,
    };
    -std_east
}

/// Sets the roast date keys the way the Qt-based importers do.
pub(crate) fn set_roast_date(p: &mut Profile, dt: &DateTime<Local>) {
    // QDate.toString() uses Qt::TextDate, e.g. "Thu Jun 6 2019"
    p.insert("roastdate".into(), s(dt.format("%a %b %-d %Y").to_string()));
    p.insert("roastisodate".into(), s(dt.format("%Y-%m-%d").to_string()));
    p.insert("roasttime".into(), s(format!("{:02}:{:02}:{:02}", dt.hour(), dt.minute(), dt.second())));
    p.insert("roastepoch".into(), int(dt.timestamp()));
    p.insert("roasttzoffset".into(), int(time_timezone()));
}

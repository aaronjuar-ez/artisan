//! Python-compatible `min` and `max` for `f64`.
//!
//! Python's built-ins return their first argument unless a later one compares
//! strictly greater (`max`) or strictly smaller (`min`). Unlike `f64::max` and
//! `f64::min`, they therefore propagate a NaN first argument instead of ignoring
//! it. The original controller relies on this behaviour, so it is reproduced here.

/// Equivalent of Python's `max(first, second)`.
#[inline]
pub(crate) fn py_max(first: f64, second: f64) -> f64 {
    if second > first {
        second
    } else {
        first
    }
}

/// Equivalent of Python's `min(first, second)`.
#[inline]
pub(crate) fn py_min(first: f64, second: f64) -> f64 {
    if second < first {
        second
    } else {
        first
    }
}

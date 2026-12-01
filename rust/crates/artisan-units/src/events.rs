//! Conversion between internal and external special-event values, ported from `artisanlib/util.py`.
//!
//! Internal event values are floats: the integer part and the first decimal select an
//! external value in `-100..=100`. Values with `|v| <= 1` mean "no event" (`0`). Negative
//! values are step arguments of extra buttons, not event values.

/// Maps an internal event value to the external value shown to the user.
///
/// ```text
///   11.0 => 100     10.1 => 91      1.1 => 1
///   10.0 =>  90      1.0 =>  0      0.5 => 0
///    0.0 =>   0     -1.0 =>  0     -1.1 => -1
///  -10.1 => -91    -11.0 => -100
/// ```
///
/// `None` is treated as `0`. NaN is also treated as `0`, whereas Python raises
/// `ValueError` for it.
///
/// ```
/// use artisan_units::events_internal_to_external_value;
/// assert_eq!(events_internal_to_external_value(Some(10.1)), 91);
/// assert_eq!(events_internal_to_external_value(None), 0);
/// ```
pub fn events_internal_to_external_value(v: Option<f64>) -> i64 {
    let Some(v) = v else {
        return 0;
    };
    if v.is_nan() {
        return 0;
    }
    if (-1.0..=1.0).contains(&v) {
        return 0;
    }
    if v < -1.0 {
        return -((-v * 10.0).round_ties_even() as i64 - 10);
    }
    (v * 10.0).round_ties_even() as i64 - 10
}

/// Maps an external event value in `-100..=100` back to an internal event value.
///
/// This is the inverse of [`events_internal_to_external_value`]. `0` maps to `0.0`,
/// values `>= 1` map to `v / 10 + 1`, and negative values map to `v / 10 - 1`.
///
/// ```
/// use artisan_units::events_external_to_internal_value;
/// assert_eq!(events_external_to_internal_value(100), 11.0);
/// assert_eq!(events_external_to_internal_value(-100), -11.0);
/// ```
pub fn events_external_to_internal_value(v: i64) -> f64 {
    if v == 0 {
        0.0
    } else if v >= 1 {
        v as f64 / 10.0 + 1.0
    } else {
        v as f64 / 10.0 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_to_external_table() {
        let cases: &[(Option<f64>, i64)] = &[
            (Some(11.0), 100),
            (Some(10.1), 91),
            (Some(10.0), 90),
            (Some(1.1), 1),
            (Some(1.0), 0),
            (Some(0.5), 0),
            (Some(0.0), 0),
            (Some(-1.0), 0),
            (Some(-1.1), -1),
            (Some(-10.0), -90),
            (Some(-10.1), -91),
            (Some(-11.0), -100),
            (None, 0),
        ];
        for &(v, expected) in cases {
            assert_eq!(events_internal_to_external_value(v), expected, "v={v:?}");
        }
    }

    #[test]
    fn external_to_internal_table() {
        let cases: &[(i64, f64)] = &[
            (0, 0.0),
            (100, 11.0),
            (91, 10.1),
            (90, 10.0),
            (1, 1.1),
            (-1, -1.1),
            (-90, -10.0),
            (-91, -10.1),
            (-100, -11.0),
        ];
        for &(v, expected) in cases {
            let r = events_external_to_internal_value(v);
            assert!((r - expected).abs() < 1e-9, "v={v} got {r}");
        }
    }

    #[test]
    fn round_trip_on_external_values() {
        for v in [-100_i64, -91, -10, -1, 0, 1, 10, 91, 100] {
            let internal = events_external_to_internal_value(v);
            assert_eq!(events_internal_to_external_value(Some(internal)), v, "v={v}");
        }
    }
}

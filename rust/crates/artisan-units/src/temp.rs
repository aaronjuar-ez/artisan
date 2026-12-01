//! Temperature and rate-of-rise (RoR) conversions ported from `artisanlib/util.py`.
//!
//! Two families exist, mirroring the Python API:
//!
//! * `*_strict` functions convert a plain `f64`. They still pass the error value
//!   `-1` through unchanged.
//! * The non-strict functions take `Option<f64>`. `None` stays `None`, and NaN and
//!   `-1` pass through unchanged.

/// Temperature scale used by the conversion helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempUnit {
    /// Degrees Celsius.
    C,
    /// Degrees Fahrenheit.
    F,
}

/// Converts Fahrenheit to Celsius. The error value `-1` is returned unchanged.
pub fn from_f_to_c_strict(f: f64) -> f64 {
    if f == -1.0 {
        return f;
    }
    (f - 32.0) * (5.0 / 9.0)
}

/// Converts an optional Fahrenheit value to Celsius.
///
/// `None`, NaN and the error value `-1` are returned unchanged.
///
/// ```
/// use artisan_units::from_f_to_c;
/// assert_eq!(from_f_to_c(Some(212.0)), Some(100.0));
/// assert_eq!(from_f_to_c(None), None);
/// ```
pub fn from_f_to_c(f: Option<f64>) -> Option<f64> {
    f.map(|v| if v == -1.0 || v.is_nan() { v } else { from_f_to_c_strict(v) })
}

/// Converts Celsius to Fahrenheit. The error value `-1` is returned unchanged.
pub fn from_c_to_f_strict(c: f64) -> f64 {
    if c == -1.0 {
        return c;
    }
    (c * 9.0 / 5.0) + 32.0
}

/// Converts an optional Celsius value to Fahrenheit.
///
/// `None`, NaN and the error value `-1` are returned unchanged.
///
/// ```
/// use artisan_units::from_c_to_f;
/// assert_eq!(from_c_to_f(Some(0.0)), Some(32.0));
/// ```
pub fn from_c_to_f(c: Option<f64>) -> Option<f64> {
    c.map(|v| if v == -1.0 || v.is_nan() { v } else { from_c_to_f_strict(v) })
}

/// Converts a Celsius rate of rise to Fahrenheit. The error value `-1` is kept.
pub fn ror_from_c_to_f_strict(c_ror: f64) -> f64 {
    if c_ror == -1.0 {
        return c_ror;
    }
    c_ror * 9.0 / 5.0
}

/// Converts an optional Celsius rate of rise to Fahrenheit (see [`from_c_to_f`]).
pub fn ror_from_c_to_f(c_ror: Option<f64>) -> Option<f64> {
    c_ror.map(|v| if v == -1.0 || v.is_nan() { v } else { ror_from_c_to_f_strict(v) })
}

/// Converts a Fahrenheit rate of rise to Celsius. The error value `-1` is kept.
pub fn ror_from_f_to_c_strict(f_ror: f64) -> f64 {
    if f_ror == -1.0 {
        return f_ror;
    }
    f_ror * (5.0 / 9.0)
}

/// Converts an optional Fahrenheit rate of rise to Celsius (see [`from_f_to_c`]).
pub fn ror_from_f_to_c(f_ror: Option<f64>) -> Option<f64> {
    f_ror.map(|v| if v == -1.0 || v.is_nan() { v } else { ror_from_f_to_c_strict(v) })
}

/// Converts an optional rate of rise between units. Same-unit input is returned as is.
///
/// ```
/// use artisan_units::{convert_ror, TempUnit};
/// assert_eq!(convert_ror(Some(1.0), TempUnit::C, TempUnit::F), Some(1.8));
/// assert_eq!(convert_ror(None, TempUnit::C, TempUnit::F), None);
/// ```
pub fn convert_ror(r: Option<f64>, source: TempUnit, target: TempUnit) -> Option<f64> {
    if source == target {
        return r;
    }
    match source {
        TempUnit::C => ror_from_c_to_f(r),
        TempUnit::F => ror_from_f_to_c(r),
    }
}

/// Strict form of [`convert_ror`] for a plain `f64` rate of rise.
pub fn convert_ror_strict(r: f64, source: TempUnit, target: TempUnit) -> f64 {
    if source == target {
        return r;
    }
    match source {
        TempUnit::C => ror_from_c_to_f_strict(r),
        TempUnit::F => ror_from_f_to_c_strict(r),
    }
}

/// Converts a temperature between units.
///
/// A missing unit on either side (`None`, the Python empty string) means no
/// conversion. The same unit on both sides also means no conversion.
///
/// Unlike [`from_c_to_f`] and friends, this function does not treat `-1` or NaN
/// specially. The value is simply converted.
///
/// ```
/// use artisan_units::{convert_temp, TempUnit};
/// assert_eq!(convert_temp(100.0, Some(TempUnit::C), Some(TempUnit::F)), 212.0);
/// assert_eq!(convert_temp(100.0, None, Some(TempUnit::F)), 100.0);
/// ```
pub fn convert_temp(t: f64, source: Option<TempUnit>, target: Option<TempUnit>) -> f64 {
    match (source, target) {
        (None, _) | (_, None) => t,
        (Some(s), Some(tg)) if s == tg => t,
        (Some(TempUnit::C), Some(_)) => from_c_to_f_strict(t),
        (Some(TempUnit::F), Some(_)) => from_f_to_c_strict(t),
    }
}

/// Returns `true` if `x` is a usable temperature reading.
///
/// `None`, NaN, infinities, `0` and the error value `-1` are not proper temperatures.
///
/// ```
/// use artisan_units::is_proper_temp;
/// assert!(is_proper_temp(Some(25.5)));
/// assert!(!is_proper_temp(Some(-1.0)));
/// assert!(!is_proper_temp(None));
/// ```
pub fn is_proper_temp(x: Option<f64>) -> bool {
    match x {
        None => false,
        Some(v) => !v.is_nan() && v != 0.0 && v != -1.0 && v.is_finite(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn from_f_to_c_strict_table() {
        let cases: &[(f64, f64)] = &[
            (-1.0, -1.0),
            (32.0, 0.0),
            (212.0, 100.0),
            (-40.0, -40.0),
            (68.0, 20.0),
            (98.6, 37.0),
            (-459.67, -273.15),
        ];
        for &(f, expected) in cases {
            let r = from_f_to_c_strict(f);
            assert!(close(r, expected, 0.01), "f={f} got {r}");
        }
    }

    #[test]
    fn from_c_to_f_strict_table() {
        let cases: &[(f64, f64)] = &[
            (-1.0, -1.0),
            (0.0, 32.0),
            (100.0, 212.0),
            (-40.0, -40.0),
            (20.0, 68.0),
            (37.0, 98.6),
            (-273.15, -459.67),
        ];
        for &(c, expected) in cases {
            let r = from_c_to_f_strict(c);
            assert!(close(r, expected, 0.01), "c={c} got {r}");
        }
    }

    #[test]
    fn round_trip_samples() {
        // Port of the hypothesis-based round-trip tests, using fixed sample values.
        for t in [-100.0, -40.0, -0.5, 0.0, 25.0, 37.5, 99.9, 500.0, 1000.0] {
            let back = from_f_to_c(from_c_to_f(Some(t))).unwrap_or(f64::NAN);
            assert!(close(back, t, 0.1), "t={t}");
        }
        for t in [-100.0, 0.0, 32.0, 212.0, 1500.0] {
            let back = from_c_to_f(from_f_to_c(Some(t))).unwrap_or(f64::NAN);
            assert!(close(back, t, 0.1), "t={t}");
        }
    }

    #[test]
    fn from_f_to_c_and_from_c_to_f_none_and_error_value() {
        assert_eq!(from_c_to_f(Some(-1.0)), Some(-1.0));
        assert_eq!(from_c_to_f(None), None);
        assert_eq!(from_f_to_c(Some(-1.0)), Some(-1.0));
        assert_eq!(from_f_to_c(None), None);
        assert!(from_c_to_f(Some(f64::NAN)).is_some_and(f64::is_nan));
        assert!(from_f_to_c(Some(f64::NAN)).is_some_and(f64::is_nan));
    }

    #[test]
    fn ror_from_c_to_f_strict_table() {
        let cases: &[(f64, f64)] = &[
            (1.0, 1.8),
            (5.0, 9.0),
            (0.0, 0.0),
            (10.0, 18.0),
            (-1.0, -1.0),
            (2.5, 4.5),
        ];
        for &(c, expected) in cases {
            assert_eq!(ror_from_c_to_f_strict(c), expected, "c={c}");
        }
    }

    #[test]
    fn ror_from_f_to_c_strict_table() {
        let cases: &[(f64, f64)] = &[
            (1.8, 1.0),
            (9.0, 5.0),
            (0.0, 0.0),
            (18.0, 10.0),
            (-1.0, -1.0),
            (4.5, 2.5),
        ];
        for &(f, expected) in cases {
            let r = ror_from_f_to_c_strict(f);
            assert!(close(r, expected, 0.01), "f={f} got {r}");
        }
    }

    #[test]
    fn ror_from_c_to_f_option_cases() {
        assert_eq!(ror_from_c_to_f(Some(1.0)), Some(1.8));
        assert_eq!(ror_from_c_to_f(Some(5.0)), Some(9.0));
        assert_eq!(ror_from_c_to_f(None), None);
        assert_eq!(ror_from_c_to_f(Some(-1.0)), Some(-1.0));
    }

    #[test]
    fn ror_from_f_to_c_option_cases() {
        assert!(close(ror_from_f_to_c(Some(1.8)).unwrap_or(f64::NAN), 1.0, 0.01));
        assert!(close(ror_from_f_to_c(Some(9.0)).unwrap_or(f64::NAN), 5.0, 0.01));
        assert_eq!(ror_from_f_to_c(None), None);
        assert_eq!(ror_from_f_to_c(Some(-1.0)), Some(-1.0));
    }

    #[test]
    fn convert_ror_cases() {
        assert_eq!(convert_ror(Some(5.0), TempUnit::C, TempUnit::C), Some(5.0));
        assert_eq!(convert_ror(Some(5.0), TempUnit::F, TempUnit::F), Some(5.0));
        assert_eq!(convert_ror(Some(1.0), TempUnit::C, TempUnit::F), Some(1.8));
        assert!(close(
            convert_ror(Some(1.8), TempUnit::F, TempUnit::C).unwrap_or(f64::NAN),
            1.0,
            0.01
        ));
        assert_eq!(convert_ror(None, TempUnit::C, TempUnit::F), None);
    }

    #[test]
    fn convert_ror_strict_cases() {
        assert_eq!(convert_ror_strict(5.0, TempUnit::C, TempUnit::C), 5.0);
        assert_eq!(convert_ror_strict(1.0, TempUnit::C, TempUnit::F), 1.8);
        assert!(close(convert_ror_strict(1.8, TempUnit::F, TempUnit::C), 1.0, 0.01));
    }

    #[test]
    fn convert_temp_table() {
        let c = Some(TempUnit::C);
        let f = Some(TempUnit::F);
        let cases: &[(f64, Option<TempUnit>, Option<TempUnit>, f64)] = &[
            (100.0, c, c, 100.0),
            (100.0, c, None, 100.0),
            (100.0, None, f, 100.0),
            (0.0, c, f, 32.0),
            (100.0, c, f, 212.0),
            (32.0, f, c, 0.0),
            (212.0, f, c, 100.0),
            (100.0, None, c, 100.0),
            (100.0, None, f, 100.0),
            (100.0, c, None, 100.0),
            (100.0, f, None, 100.0),
            (100.0, None, None, 100.0),
            (f64::INFINITY, c, f, f64::INFINITY),
            (f64::NEG_INFINITY, f, c, f64::NEG_INFINITY),
        ];
        for &(t, s, tg, expected) in cases {
            assert_eq!(convert_temp(t, s, tg), expected, "t={t} s={s:?} tg={tg:?}");
        }
        assert!(convert_temp(f64::NAN, c, f).is_nan());
    }

    #[test]
    fn is_proper_temp_table() {
        let cases: &[(Option<f64>, bool)] = &[
            (Some(25.5), true),
            (Some(100.0), true),
            (Some(200.0), true),
            (Some(1000.0), true),
            (Some(1e100), true),
            (Some(-1e100), true),
            (None, false),
            (Some(-1.0), false),
            (Some(0.0), false),
            (Some(0.1), true),
            (Some(-0.1), true),
            (Some(f64::NAN), false),
            (Some(f64::INFINITY), false),
            (Some(f64::NEG_INFINITY), false),
        ];
        for &(v, expected) in cases {
            assert_eq!(is_proper_temp(v), expected, "value={v:?}");
        }
    }
}

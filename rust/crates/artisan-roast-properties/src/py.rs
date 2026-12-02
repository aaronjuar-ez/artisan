//! Python-compatible scalar helpers used by the dialog and profile code.
//!
//! These reproduce the exact behaviour of the Python expressions in the Artisan sources:
//! `float()` parsing, `'{:g}'` and `str(float)` formatting, `min`/`max` argument order and
//! `float2float` results that Python returns as `int` when the number of decimals is zero.

use artisan_pyliteral::float_repr;

/// Python `float(s)` for text that has already been through `comma2dot` where Python does so.
///
/// Surrounding whitespace is ignored, as in Python. Returns `None` where Python raises
/// `ValueError`.
pub fn py_float(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok()
}

/// Python `'{:g}'` format of a float (six significant digits, trailing zeros removed).
pub fn format_g(x: f64) -> String {
    const PRECISION: i32 = 6;
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let sci = format!("{:.*e}", (PRECISION - 1) as usize, x);
    let Some((mantissa, exp_str)) = sci.split_once('e') else {
        return sci;
    };
    let exp: i32 = exp_str.parse().unwrap_or(0);
    if (-4..PRECISION).contains(&exp) {
        let decimals = (PRECISION - 1 - exp) as usize;
        let fixed = format!("{:.*}", decimals, x);
        if fixed.contains('.') {
            fixed.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            fixed
        }
    } else {
        let m = if mantissa.contains('.') {
            mantissa.trim_end_matches('0').trim_end_matches('.')
        } else {
            mantissa
        };
        let exp_sign = if exp < 0 { '-' } else { '+' };
        format!("{m}e{exp_sign}{:02}", exp.abs())
    }
}

/// Python `str(f)` of a float (the same text as `repr`).
pub fn py_str_float(f: f64) -> String {
    float_repr(f)
}

/// Python `f'{float2float(x, n)}'`: `str` of the rounded number.
///
/// For `n <= 0` Python's `float2float` returns `int(round(x))`, so the text has no decimal
/// point. NaN becomes `0`.
pub fn fmt_rounded(x: f64, n: i64) -> String {
    if n <= 0 {
        if x.is_nan() {
            return "0".to_string();
        }
        return format!("{}", artisan_units::float2float(x, 0) as i64);
    }
    float_repr(artisan_units::float2float(x, n))
}

/// Python `'{:.2f}'` format.
pub fn py_fixed2(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    format!("{:.2}", x)
}

/// Python `min(a, b)`: returns `a` unless `b < a`.
pub fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// Python `max(a, b)`: returns `a` unless `b > a`.
pub fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_python_float() {
        assert_eq!(py_float(" 12.5 "), Some(12.5));
        assert_eq!(py_float("1e3"), Some(1000.0));
        assert_eq!(py_float(""), None);
        assert_eq!(py_float("abc"), None);
        assert_eq!(py_float("1,5"), None);
    }

    #[test]
    fn format_g_matches_python() {
        let cases: &[(f64, &str)] = &[(80.0, "80"), (12.346, "12.346"), (1_000_000.0, "1e+06"),
            (0.0001, "0.0001"), (1.234e-5, "1.234e-05"), (123456.7, "123457"), (0.0, "0")];
        for &(x, want) in cases {
            assert_eq!(format_g(x), want, "x={x}");
        }
    }

    #[test]
    fn fmt_rounded_matches_python_str() {
        assert_eq!(fmt_rounded(20.0, 0), "20");
        assert_eq!(fmt_rounded(20.0, 1), "20.0");
        assert_eq!(fmt_rounded(12.345, 2), "12.35");
        assert_eq!(fmt_rounded(f64::NAN, 1), "0.0");
        assert_eq!(fmt_rounded(f64::NAN, 0), "0");
    }
}

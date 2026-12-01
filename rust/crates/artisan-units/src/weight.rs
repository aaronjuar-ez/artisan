//! Weight, volume and rounding helpers ported from `artisanlib/util.py`.
//!
//! Unit arguments are indices into [`WEIGHT_UNITS`] and [`VOLUME_UNITS`]. Python's
//! `IndexError` for an out-of-range index becomes [`UnitIndexError`]. Negative
//! indices are rejected, not wrapped.

use std::error::Error;
use std::fmt;

/// Weight unit names with Artisan's capitalization: `g`, `Kg`, `lb`, `oz`.
pub const WEIGHT_UNITS: [&str; 4] = ["g", "Kg", "lb", "oz"];

/// Weight unit names in lowercase, used for display.
pub const WEIGHT_UNITS_LOWER: [&str; 4] = ["g", "kg", "lb", "oz"];

/// Volume unit names: `l`, `gal`, `qt`, `pt`, `cup`, `ml`.
pub const VOLUME_UNITS: [&str; 6] = ["l", "gal", "qt", "pt", "cup", "ml"];

/// Pounds per kilogram, the constant behind every weight conversion.
const LB_PER_KG: f64 = 2.20462262185;

/// Returned when a unit index is outside the unit table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitIndexError {
    /// The offending index.
    pub index: isize,
    /// Number of units in the table the index was checked against.
    pub unit_count: usize,
}

impl fmt::Display for UnitIndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unit index {} out of range 0..{}",
            self.index, self.unit_count
        )
    }
}

impl Error for UnitIndexError {}

fn check_index(index: isize, unit_count: usize) -> Result<usize, UnitIndexError> {
    usize::try_from(index)
        .ok()
        .filter(|&i| i < unit_count)
        .ok_or(UnitIndexError { index, unit_count })
}

/// Number of digits to show for a weight or volume of magnitude `v`: 1 for `>= 1000`,
/// 2 for `>= 100`, 3 for `>= 10`, otherwise 4.
///
/// ```
/// use artisan_units::weight_volume_digits;
/// assert_eq!(weight_volume_digits(1500.0), 1);
/// assert_eq!(weight_volume_digits(-100.0), 2);
/// ```
pub fn weight_volume_digits(v: f64) -> i64 {
    let a = v.abs();
    if a >= 1000.0 {
        1
    } else if a >= 100.0 {
        2
    } else if a >= 10.0 {
        3
    } else {
        4
    }
}

/// Rounds `x / base` half-even and multiplies back by `base`, giving a whole number.
///
/// ```
/// use artisan_units::round_base;
/// assert_eq!(round_base(12.0, 5), 10);
/// assert_eq!(round_base(13.0, 5), 15);
/// ```
pub fn round_base(x: f64, base: i64) -> i64 {
    base * (x / base as f64).round_ties_even() as i64
}

/// Rounds `f` to `n` decimal places, using Python's `'%.nf'` formatting.
///
/// `n` is clamped to at least 0. With `n == 0` the result is rounded half-even, so
/// `1.5` gives `2.0` and `2.5` gives `2.0`. NaN gives `0.0`, and infinities pass through.
///
/// The Python version returns an `int` when `n == 0`. Here the result is always `f64`.
///
/// ```
/// use artisan_units::float2float;
/// assert_eq!(float2float(1.23456, 2), 1.23);
/// assert_eq!(float2float(f64::NAN, 2), 0.0);
/// ```
pub fn float2float(f: f64, n: i64) -> f64 {
    let n = n.max(0);
    if n == 0 {
        if f.is_nan() {
            return 0.0;
        }
        return f.round_ties_even();
    }
    let formatted = format!("{:.*}", n as usize, f);
    match formatted.parse::<f64>() {
        Ok(v) if !v.is_nan() => v,
        _ => 0.0,
    }
}

/// Like [`float2float`] but takes an optional value, mapping `None` to `None`.
pub fn float2float_none(f: Option<f64>, n: i64) -> Option<f64> {
    f.map(|v| float2float(v, n))
}

/// Rounds `v` to the number of digits suited to its magnitude (see [`weight_volume_digits`]).
pub fn float2float_weight_volume(v: f64) -> f64 {
    float2float(v, weight_volume_digits(v))
}

/// Formats `n` like Python's `str(n)` but without trailing zeros, e.g. `42.0` gives `"42"`.
///
/// This is a faithful port of `f'{n}'.rstrip('0').rstrip('.')`, including the
/// quirk that `1e+20` becomes `1e+2`.
///
/// ```
/// use artisan_units::float2str;
/// assert_eq!(float2str(42.0), "42");
/// assert_eq!(float2str(0.5), "0.5");
/// ```
pub fn float2str(n: f64) -> String {
    let repr = python_repr(n);
    strip_trailing_zeros(&repr).to_string()
}

fn strip_trailing_zeros(s: &str) -> &str {
    s.trim_end_matches('0').trim_end_matches('.')
}

/// Python's shortest round-trip `repr` for an `f64`.
///
/// Uses fixed notation for decimal exponents in `[-4, 16)` and `e`-notation otherwise,
/// with at least two exponent digits.
fn python_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    // `{:e}` yields the shortest digits that round-trip, e.g. "-1.5e-5" or "4.2e1".
    let sci = format!("{x:e}");
    let (sign, body) = match sci.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", sci.as_str()),
    };
    let (mantissa, exp_str) = body.split_once('e').unwrap_or((body, "0"));
    let exp: i32 = exp_str.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    if (-4..16).contains(&exp) {
        if exp >= 0 {
            let split = exp as usize + 1;
            let (int_part, frac) = if digits.len() > split {
                (digits[..split].to_string(), digits[split..].to_string())
            } else {
                let padding = "0".repeat(split - digits.len());
                (format!("{digits}{padding}"), "0".to_string())
            };
            format!("{sign}{int_part}.{frac}")
        } else {
            let zeros = "0".repeat((-exp - 1) as usize);
            format!("{sign}0.{zeros}{digits}")
        }
    } else {
        let m = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits
        };
        let exp_sign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{m}e{exp_sign}{:02}", exp.abs())
    }
}

/// Formats `x` like Python's `'{:g}'` format spec (six significant digits, trailing zeros removed).
fn format_g(x: f64) -> String {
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
            strip_trailing_zeros(&fixed).to_string()
        } else {
            fixed
        }
    } else {
        let m = if mantissa.contains('.') {
            strip_trailing_zeros(mantissa)
        } else {
            mantissa
        };
        let exp_sign = if exp < 0 { '-' } else { '+' };
        format!("{m}e{exp_sign}{:02}", exp.abs())
    }
}

/// Weight conversion table, indexed `[from][to]` with the same order as [`WEIGHT_UNITS`].
fn weight_factor(v: f64, from: usize, to: usize) -> f64 {
    let table: [[f64; 4]; 4] = [
        [1.0, 0.001, LB_PER_KG / 1000.0, (LB_PER_KG * 16.0) / 1000.0],
        [1000.0, 1.0, LB_PER_KG, LB_PER_KG * 16.0],
        [1.0 / (LB_PER_KG / 1000.0), 1.0 / LB_PER_KG, 1.0, 16.0],
        [
            1000.0 / (LB_PER_KG * 16.0),
            1.0 / (LB_PER_KG * 16.0),
            1.0 / 16.0,
            1.0,
        ],
    ];
    v * table[from][to]
}

/// Converts a weight between units. `from` and `to` index [`WEIGHT_UNITS`].
///
/// # Errors
///
/// Returns [`UnitIndexError`] if either index is outside `0..4`.
///
/// ```
/// use artisan_units::convert_weight;
/// assert_eq!(convert_weight(1000.0, 0, 1), Ok(1.0));
/// assert!(convert_weight(1.0, 5, 0).is_err());
/// ```
pub fn convert_weight(v: f64, from: isize, to: isize) -> Result<f64, UnitIndexError> {
    let f = check_index(from, WEIGHT_UNITS.len())?;
    let t = check_index(to, WEIGHT_UNITS.len())?;
    Ok(weight_factor(v, f, t))
}

/// Converts a volume between units. `from` and `to` index [`VOLUME_UNITS`].
///
/// # Errors
///
/// Returns [`UnitIndexError`] if either index is outside `0..6`.
///
/// ```
/// use artisan_units::convert_volume;
/// assert_eq!(convert_volume(1.0, 0, 5), Ok(1000.0));
/// ```
pub fn convert_volume(v: f64, from: isize, to: isize) -> Result<f64, UnitIndexError> {
    let table: [[f64; 6]; 6] = [
        [1.0, 0.26417205, 1.05668821, 2.11337643, 4.22675284, 1000.0],
        [3.78541181, 1.0, 4.0, 8.0, 16.0, 3785.4117884],
        [0.94635294, 0.25, 1.0, 2.0, 4.0, 946.352946],
        [0.47317647, 0.125, 0.5, 1.0, 2.0, 473.176473],
        [0.23658823, 0.0625, 0.25, 0.5, 1.0, 236.5882365],
        [0.001, 2.6417205e-4, 1.05668821e-3, 2.11337641e-3, 4.2267528e-3, 1.0],
    ];
    let f = check_index(from, VOLUME_UNITS.len())?;
    let t = check_index(to, VOLUME_UNITS.len())?;
    Ok(v * table[f][t])
}

/// Returns `true` if `w` (already in some unit) rounds to a value with at most one
/// significant digit before a whole-number part of three digits. Used by the
/// "smart upgrade" in [`render_weight`] to decide that a number like `1600` reads better
/// as `1.6`.
fn is_round_thousands(w: f64) -> bool {
    let r = float2float(w, 1);
    let whole_digits = (r.trunc() as i64).to_string();
    r.fract() == 0.0 && whole_digits.trim_end_matches('0').len() < 3
}

/// Renders a weight with its unit, choosing a readable unit and precision.
///
/// `weight_unit_index` is the unit the amount is given in, and `target_unit_idx` the
/// preferred display unit (both index [`WEIGHT_UNITS`]). The function may switch unit
/// for readability, for example `1600 g` becomes `1.6kg`, and `1200 g` with a target of
/// `kg` becomes `1200g` because `1.2kg` would not be shorter.
///
/// * `brief` lowers the number of decimals by that many (and makes `kg` kick in from 1000).
/// * `smart_unit_upgrade` enables the "1600 g to 1.6 kg" style switch for values with
///   only a leading digit and no further precision.
/// * `right_to_left_lang` puts the unit before the number.
///
/// # Errors
///
/// Returns [`UnitIndexError`] if either unit index is outside `0..4`.
///
/// ```
/// use artisan_units::render_weight;
/// assert_eq!(render_weight(1600.0, 0, 0, false, 0, true).as_deref(), Ok("1.6kg"));
/// ```
pub fn render_weight(
    amount: f64,
    weight_unit_index: isize,
    target_unit_idx: isize,
    right_to_left_lang: bool,
    brief: i64,
    smart_unit_upgrade: bool,
) -> Result<String, UnitIndexError> {
    let from = check_index(weight_unit_index, WEIGHT_UNITS.len())?;
    let t = check_index(target_unit_idx, WEIGHT_UNITS.len())?;
    let conv = |to: usize| weight_factor(amount, from, to);
    let w0 = conv(t);

    let (mut w, target_unit): (f64, &str) = if w0 < 1.0 && t == 1 {
        // kg requested but below 1kg: downgrade to g for readability
        (conv(0), WEIGHT_UNITS[0])
    } else if w0 >= 1_000_000.0 && t == 0 {
        // g requested and at least 1000 kg: upgrade to tonnes
        (w0 / 1_000_000.0, "t")
    } else if (w0 >= 10_000.0 || (w0 >= 1000.0 && brief > 0)) && t == 0 {
        // g requested and large: upgrade to kg
        (conv(1), WEIGHT_UNITS[1])
    } else if smart_unit_upgrade && w0 >= 1000.0 && t == 0 {
        if is_round_thousands(w0) {
            (conv(1), WEIGHT_UNITS[1])
        } else {
            (w0, WEIGHT_UNITS[t])
        }
    } else if (w0 >= 10_000.0 || (w0 >= 1000.0 && brief > 0)) && t == 1 {
        // kg requested and large: upgrade to tonnes
        (w0 / 1000.0, "t")
    } else if smart_unit_upgrade && w0 >= 1000.0 && t == 1 {
        if is_round_thousands(w0) {
            (w0 / 1000.0, "t")
        } else {
            (w0, WEIGHT_UNITS[t])
        }
    } else if w0 >= 20_000.0 && t == 2 {
        // lb requested and large: upgrade to US tons (2000 lb)
        (w0 / 2000.0, "t")
    } else if smart_unit_upgrade && w0 >= 2000.0 && t == 2 {
        if is_round_thousands(w0) {
            (w0 / 2000.0, "t")
        } else {
            (w0, WEIGHT_UNITS[t])
        }
    } else if smart_unit_upgrade && w0 < 1.0 && t == 2 {
        // lb requested but below 1 lb: downgrade to oz
        (conv(3), WEIGHT_UNITS[3])
    } else if w0 >= 1600.0 && t == 3 {
        if w0 >= 32000.0 {
            (w0 / 32000.0, "t")
        } else {
            (w0 / 16.0, "lb")
        }
    } else {
        (w0, WEIGHT_UNITS[t])
    };

    let mut decimals: i64 = if w >= 100.0 { 0 } else { 1 };
    if target_unit != "g" && target_unit != "oz" {
        decimals += 2;
    }
    if brief > 0 {
        decimals = (decimals - brief).max(0);
    }
    w = float2float(w, decimals);
    let unit = target_unit.to_lowercase();
    let number = format_g(w);
    Ok(if right_to_left_lang {
        format!("{unit}{number}")
    } else {
        format!("{number}{unit}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn weight_volume_digits_table() {
        let cases: &[(f64, i64)] = &[
            (1500.0, 1),
            (500.0, 2),
            (50.0, 3),
            (0.0, 4),
            (999.9, 2),
            (1000.0, 1),
            (99.9, 3),
            (100.0, 2),
            (-100.0, 2),
        ];
        for &(v, expected) in cases {
            assert_eq!(weight_volume_digits(v), expected, "v={v}");
        }
    }

    #[test]
    fn float2float_table() {
        let cases: &[(f64, i64, f64)] = &[
            (1.23456, 0, 1.0),
            (1.23456, 1, 1.2),
            (1.23456, 2, 1.23),
            (1.23454, 3, 1.235),
            (1.23444, 3, 1.234),
            (1.23456, 3, 1.235),
            (1.23456, 4, 1.2346),
            (1.7, 0, 2.0),
            (1.4, 0, 1.0),
            (1.5, 0, 2.0),
            (-123.456, 2, -123.46),
            (-1.23456, 2, -1.23),
            (-1.7, 0, -2.0),
            (0.0, 0, 0.0),
            (0.0, 2, 0.0),
            (0.0, 3, 0.0),
            (1234.56789, 2, 1234.57),
            (0.00001, 4, 0.0),
            (0.00001, 5, 0.00001),
            (999.999, 0, 1000.0),
            (999999.999999, 2, 1000000.0),
            (0.000001, 6, 1e-6),
            (1.23456, -1, 1.0),
        ];
        for &(value, places, expected) in cases {
            let r = float2float(value, places);
            assert!(close(r, expected, 1e-10), "value={value} places={places} got {r}");
        }
        assert_eq!(float2float(f64::NAN, 0), 0.0);
        assert_eq!(float2float(f64::NAN, 1), 0.0);
        assert_eq!(float2float(f64::NAN, 2), 0.0);
        assert_eq!(float2float(f64::INFINITY, 2), f64::INFINITY);
    }

    #[test]
    fn float2float_none_cases() {
        assert_eq!(float2float_none(Some(1.23456), 2), Some(1.23));
        assert_eq!(float2float_none(None, 2), None);
    }

    #[test]
    fn float2float_weight_volume_cases() {
        assert_eq!(float2float_weight_volume(1500.0), 1500.0);
        assert_eq!(float2float_weight_volume(150.456), 150.46);
        assert_eq!(float2float_weight_volume(15.456), 15.456);
    }

    #[test]
    fn round_base_cases() {
        assert_eq!(round_base(12.0, 5), 10);
        assert_eq!(round_base(13.0, 5), 15);
        assert_eq!(round_base(-12.0, 5), -10);
        assert_eq!(round_base(2.5, 5), 0);
        assert_eq!(round_base(7.5, 5), 10);
    }

    #[test]
    fn float2str_cases() {
        let cases: &[(f64, &str)] = &[
            (42.0, "42"),
            (0.5, "0.5"),
            (1.5, "1.5"),
            (100.0, "100"),
            (0.0001, "0.0001"),
            (-2.25, "-2.25"),
            (0.0, "0"),
            (1e16, "1e+16"),
            (1.5e-5, "1.5e-05"),
            (1e20, "1e+2"),
        ];
        for &(n, expected) in cases {
            assert_eq!(float2str(n), expected, "n={n}");
        }
    }

    #[test]
    fn format_g_matches_python() {
        let cases: &[(f64, &str)] = &[
            (12.346, "12.346"),
            (12346.0, "12346"),
            (1_000_000.0, "1e+06"),
            (123456.7, "123457"),
            (0.0001, "0.0001"),
            (1.234e-5, "1.234e-05"),
            (1234.5, "1234.5"),
            (999999.5, "1e+06"),
            (1e-5, "1e-05"),
            (0.0, "0"),
        ];
        for &(x, expected) in cases {
            assert_eq!(format_g(x), expected, "x={x}");
        }
    }

    #[test]
    fn is_round_thousands_cases() {
        assert!(is_round_thousands(1600.0));
        assert!(is_round_thousands(1000.0));
        assert!(is_round_thousands(1600.04));
        assert!(!is_round_thousands(1601.0));
        assert!(!is_round_thousands(1610.0));
        assert!(!is_round_thousands(1600.5));
    }

    #[test]
    fn convert_weight_table() {
        let cases: &[(f64, isize, isize, f64, f64)] = &[
            (1000.0, 0, 0, 1000.0, 0.0),
            (1.0, 1, 1, 1.0, 0.0),
            (1.0, 2, 2, 1.0, 0.0),
            (1.0, 3, 3, 1.0, 0.0),
            (1000.0, 0, 1, 1.0, 0.0),
            (500.0, 0, 1, 0.5, 0.0),
            (2500.0, 0, 1, 2.5, 0.0),
            (1.0, 1, 0, 1000.0, 0.0),
            (2.5, 1, 0, 2500.0, 0.0),
            (0.5, 1, 0, 500.0, 0.0),
            (453.592, 0, 2, 1.0, 0.01),
            (907.184, 0, 2, 2.0, 0.01),
            (1.0, 2, 0, 453.6, 0.1),
            (2.0, 2, 0, 907.2, 0.2),
            (28.35, 0, 3, 1.0, 0.01),
            (56.7, 0, 3, 2.0, 0.01),
            (1.0, 3, 0, 28.35, 0.1),
            (2.0, 3, 0, 56.7, 0.1),
            (1.0, 2, 3, 16.0, 0.01),
            (16.0, 3, 2, 1.0, 0.01),
            (0.0, 0, 1, 0.0, 0.0),
            (-100.0, 0, 1, -0.1, 0.0),
        ];
        for &(amount, from, to, expected, tol) in cases {
            let r = convert_weight(amount, from, to).unwrap_or(f64::NAN);
            if tol == 0.0 {
                assert_eq!(r, expected, "amount={amount} {from}->{to}");
            } else {
                assert!(close(r, expected, tol), "amount={amount} {from}->{to} got {r}");
            }
        }
        for fu in 0..4 {
            for tu in 0..4 {
                if fu != tu {
                    let r = convert_weight(1.0, fu, tu).unwrap_or(f64::NAN);
                    assert!(r > 0.0);
                }
            }
        }
        assert!(convert_weight(100.0, 5, 0).is_err());
        assert!(convert_weight(100.0, -1, 0).is_err());
    }

    #[test]
    fn convert_volume_cases() {
        assert_eq!(convert_volume(1000.0, 0, 0), Ok(1000.0));
        assert_eq!(convert_volume(1.0, 1, 1), Ok(1.0));
        assert!(close(convert_volume(3.78541, 0, 1).unwrap_or(f64::NAN), 1.0, 0.01));
        assert!(close(convert_volume(1.0, 1, 0).unwrap_or(f64::NAN), 3.785, 0.01));
        assert!(close(convert_volume(0.946353, 0, 2).unwrap_or(f64::NAN), 1.0, 0.01));
        assert!(close(convert_volume(0.473176, 0, 3).unwrap_or(f64::NAN), 1.0, 0.01));
        assert!(close(convert_volume(0.236588, 0, 4).unwrap_or(f64::NAN), 1.0, 0.01));
        assert_eq!(convert_volume(1.0, 0, 5), Ok(1000.0));
        assert_eq!(convert_volume(0.5, 0, 5), Ok(500.0));
        for from in 0..6 {
            for to in 0..6 {
                if from != to {
                    let r = convert_volume(1.0, from, to).unwrap_or(f64::NAN);
                    assert!(r > 0.0);
                }
            }
        }
        assert!(convert_volume(100.0, 10, 0).is_err());
        assert!(convert_volume(100.0, -1, 0).is_err());
    }

    #[test]
    fn unit_index_error_display() {
        let err = convert_volume(1.0, 10, 0).err();
        assert_eq!(err.map(|e| e.to_string()).as_deref(), Some("unit index 10 out of range 0..6"));
    }

    #[test]
    fn render_weight_table() {
        // (amount, weight_unit_index, target_unit_idx, brief, smart_unit_upgrade, expected)
        let cases: &[(f64, isize, isize, i64, bool, &str)] = &[
            (12.34, 0, 0, 0, true, "12.3g"),
            (12.34, 0, 0, 1, true, "12g"),
            (123.4, 0, 0, 0, true, "123g"),
            (123.4, 0, 0, 1, true, "123g"),
            (1234.2, 0, 0, 0, true, "1234g"),
            (1234.2, 0, 0, 1, true, "1.23kg"),
            (12346.0, 0, 0, 0, true, "12.346kg"),
            (1600.0, 0, 0, 0, true, "1.6kg"),
            (1600.0, 0, 0, 0, false, "1600g"),
            (1601.0, 0, 0, 0, true, "1601g"),
            (1610.0, 0, 0, 0, true, "1610g"),
            (1_000_000.0, 0, 0, 0, true, "1t"),
            (0.9123, 1, 0, 0, true, "912g"),
            (0.9123, 1, 1, 0, true, "912g"),
            (1.9123, 1, 0, 0, true, "1912g"),
            (1.9123, 1, 1, 0, true, "1.912kg"),
            (1.9123, 1, 1, 1, true, "1.91kg"),
            (12345.6, 1, 0, 1, true, "12.35t"),
            (12345.6, 1, 1, 1, true, "12.35t"),
            (1600.0, 1, 1, 0, true, "1.6t"),
            (1600.0, 1, 1, 0, false, "1600kg"),
            (1601.0, 1, 1, 0, true, "1601kg"),
            (1610.0, 1, 1, 0, true, "1610kg"),
            (32000.0, 3, 3, 0, true, "1t"),
            (2000.0, 3, 3, 0, true, "125lb"),
            (0.9123, 2, 2, 0, true, "14.6oz"),
            (0.9123, 2, 2, 0, false, "0.912lb"),
            (2600.0, 2, 2, 0, true, "1.3t"),
            (2600.0, 2, 2, 0, false, "2600lb"),
            (2601.0, 2, 2, 0, true, "2601lb"),
            (2610.0, 2, 2, 0, true, "2610lb"),
            (20001.0, 2, 2, 0, true, "10.001t"),
            (2_000_000.0, 0, 0, 0, true, "2t"),
            (1000.0, 0, 0, 0, true, "1kg"),
        ];
        for &(amount, wi, ti, brief, smart, expected) in cases {
            let r = render_weight(amount, wi, ti, false, brief, smart);
            assert_eq!(r.as_deref(), Ok(expected), "amount={amount} wi={wi} ti={ti} brief={brief} smart={smart}");
        }
        // right-to-left languages put the unit before the number
        let rtl = render_weight(1500.0, 0, 0, true, 0, true);
        assert_eq!(rtl.as_deref(), Ok("kg1.5"));
        assert!(render_weight(1.0, 9, 0, false, 0, true).is_err());
        assert!(render_weight(1.0, 0, -1, false, 0, true).is_err());
    }
}

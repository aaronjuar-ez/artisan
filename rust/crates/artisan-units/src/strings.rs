//! String and number helpers ported from `artisanlib/util.py`.
//!
//! Covers the lenient Python-style conversions (`toInt`, `toFloat`, `toBool`),
//! display formatting (`scaleFloat2String`, `abbrevString`, `comma2dot`), natural
//! sort keys (`natsort`), `hex2int` and `right_to_left`.

use std::cmp::Ordering;

/// One component of a [`NatKey`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum NatPart {
    /// A run of ASCII digits, compared by numeric value.
    Num(Natural),
    /// Text between digit runs, lowercased.
    Text(String),
}

/// Unsigned integer of any size, stored as decimal digits without leading zeros.
///
/// Ordering is by numeric value, so digit strings of any length compare correctly
/// without overflow (Python's `int` is unbounded too).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Natural(String);

impl Natural {
    fn from_digits(digits: &str) -> Self {
        let trimmed = digits.trim_start_matches('0');
        if trimmed.is_empty() {
            Natural("0".to_string())
        } else {
            Natural(trimmed.to_string())
        }
    }
}

impl Ord for Natural {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for Natural {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Natural-sort key returned by [`natsort`].
///
/// Keys sort as a list of parts, so `file2` comes before `file10`. Digit runs compare
/// numerically and text compares case-insensitively.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NatKey(pub Vec<NatPart>);

/// Builds a natural-sort key for `s`, the port of Python's `natsort`.
///
/// The key alternates text and number parts, starting and ending with a (possibly
/// empty) text part, like `re.split(r'(\d+)', s)`.
///
/// ```
/// use artisan_units::natsort;
/// assert!(natsort("file2") < natsort("file10"));
/// ```
pub fn natsort(s: &str) -> NatKey {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut text_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            parts.push(NatPart::Text(s[text_start..i].to_lowercase()));
            let end = bytes[i..]
                .iter()
                .position(|b| !b.is_ascii_digit())
                .map_or(bytes.len(), |p| i + p);
            parts.push(NatPart::Num(Natural::from_digits(&s[i..end])));
            text_start = end;
            i = end;
        } else {
            i += 1;
        }
    }
    parts.push(NatPart::Text(s[text_start..].to_lowercase()));
    NatKey(parts)
}

/// Parses a float like Python's `float()`: surrounding whitespace is allowed and
/// `inf`/`nan` spellings are accepted.
fn parse_py_float(x: &str) -> Option<f64> {
    x.trim().parse::<f64>().ok()
}

/// Removes trailing zeros and then a trailing decimal point, like `rstrip('0').rstrip('.')`.
fn strip_trailing_zeros(s: &str) -> &str {
    s.trim_end_matches('0').trim_end_matches('.')
}

/// Converts a number to a short display string with a precision that depends on its size.
///
/// * `0` gives `"0"`.
/// * `|n| < 10` gives up to three decimals.
/// * `100 <= |n| < 1000` gives one decimal.
/// * `|n| >= 1000` gives no decimals.
///
/// Trailing zeros and a trailing decimal point are removed in the first three cases.
///
/// Python's version accepts strings too. Callers holding text should parse it with
/// [`to_float`] first.
///
/// ```
/// use artisan_units::scale_float2string;
/// assert_eq!(scale_float2string(1.5), "1.5");
/// assert_eq!(scale_float2string(1234.5), "1234");
/// ```
pub fn scale_float2string(n: f64) -> String {
    if n == 0.0 {
        return "0".to_string();
    }
    let a = n.abs();
    if a < 10.0 {
        strip_trailing_zeros(&format!("{n:.3}")).to_string()
    } else if a >= 1000.0 {
        format!("{n:.0}")
    } else if a >= 100.0 {
        strip_trailing_zeros(&format!("{n:.1}")).to_string()
    } else {
        strip_trailing_zeros(&format!("{n:.2}")).to_string()
    }
}

/// Normalizes a decimal separator so that the string parses as a float.
///
/// Accepts both `.` and `,` as separators, which is useful for locale-dependent input.
///
/// * If a dot is the last separator, every other dot and comma is removed.
/// * Otherwise the last comma becomes the decimal point and other commas and dots are removed.
/// * Trailing dots and commas, and trailing zeros after the decimal point, are dropped.
///
/// Surrounding whitespace is trimmed first.
///
/// ```
/// use artisan_units::comma2dot;
/// assert_eq!(comma2dot("1.234,56"), "1234.56");
/// assert_eq!(comma2dot("1,50"), "1.5");
/// ```
pub fn comma2dot(s: &str) -> String {
    let s = s.trim();
    let last_dot = s.rfind('.');
    let last_comma = s.rfind(',');
    if let Some(ld) = last_dot {
        let comma_before_dot = match last_comma {
            None => false,
            Some(lc) => ld < lc,
        };
        if !comma_before_dot {
            if ld + 1 == s.len() {
                return s.replace([',', '.'], "");
            }
            let head = s[..ld].replace([',', '.'], "");
            let tail = s[ld..].replace(',', "");
            return format!("{head}{}", strip_trailing_zeros(&tail));
        }
    }
    if let Some(lp) = last_comma {
        if lp + 1 == s.len() {
            return s.replace([',', '.'], "");
        }
        let head = s[..lp].replace([',', '.'], "");
        let tail = strip_trailing_zeros(&s[lp + 1..]);
        return format!("{head}.{tail}");
    }
    s.to_string()
}

/// Shortens `s` to at most `ll` characters, ending with an ellipsis (`…`) when cut.
///
/// A string no longer than `ll` is returned unchanged. Otherwise the result is the first
/// `ll - 1` characters (none if `ll <= 1`) followed by `…`.
///
/// ```
/// use artisan_units::abbrev_string;
/// assert_eq!(abbrev_string("Hello World", 8), "Hello W\u{2026}");
/// ```
pub fn abbrev_string(s: &str, ll: i64) -> String {
    let len = s.chars().count() as i64;
    if len > ll {
        let keep = (ll - 1).max(0) as usize;
        let prefix: String = s.chars().take(keep).collect();
        format!("{prefix}\u{2026}")
    } else {
        s.to_string()
    }
}

/// Parses a string as an integer, rounding half-even, like Python's `int(round(float(x)))`.
///
/// Returns `0` for unparseable input and for non-finite values (`inf`, `nan`). Values
/// outside the `i64` range saturate, whereas Python's `int` is unbounded.
///
/// ```
/// use artisan_units::to_int;
/// assert_eq!(to_int("42.7"), 43);
/// assert_eq!(to_int("-42.7"), -43);
/// assert_eq!(to_int("invalid"), 0);
/// ```
pub fn to_int(x: &str) -> i64 {
    match parse_py_float(x) {
        Some(v) if v.is_finite() => v.round_ties_even() as i64,
        _ => 0,
    }
}

/// Parses a string as a float, returning `0.0` if it cannot be parsed.
///
/// ```
/// use artisan_units::to_float;
/// assert_eq!(to_float("  42.5  "), 42.5);
/// assert_eq!(to_float("invalid"), 0.0);
/// ```
pub fn to_float(x: &str) -> f64 {
    parse_py_float(x).unwrap_or(0.0)
}

/// Interprets a string as a boolean.
///
/// Case-insensitively `yes`, `true`, `t` and `1` give `true`, and `no`, `false`, `f`
/// and `0` give `false`. Any other string is read as a numeric literal (so `"2.5"` is
/// `true` and `"0.0"` is `false`). Anything else gives `false`.
///
/// Python's version evaluates arbitrary expressions here. This port only evaluates
/// plain numbers and deliberately does not run code, so `"1/0"` and `"2>1"` are `false`.
///
/// ```
/// use artisan_units::to_bool;
/// assert!(to_bool("YES"));
/// assert!(!to_bool("no"));
/// assert!(!to_bool("1/0"));
/// ```
pub fn to_bool(x: &str) -> bool {
    match x.to_lowercase().as_str() {
        "yes" | "true" | "t" | "1" => true,
        "no" | "false" | "f" | "0" => false,
        _ => x
            .trim()
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && v != 0.0),
    }
}

/// Combines one or two bytes into an integer, as used for MODBUS-style register pairs.
///
/// With `h2` present the result is `h1 * 256 + h2`. Otherwise it is `h1`.
///
/// ```
/// use artisan_units::hex2int;
/// assert_eq!(hex2int(0x10, Some(0x20)), 4128);
/// assert_eq!(hex2int(0xFF, None), 255);
/// ```
pub fn hex2int(h1: i64, h2: Option<i64>) -> i64 {
    match h2 {
        Some(h2) => h1 * 256 + h2,
        None => h1,
    }
}

/// Returns `true` for locales written right-to-left (`ar`, `fa`, `he`), case-insensitively.
///
/// ```
/// use artisan_units::right_to_left;
/// assert!(right_to_left("AR"));
/// assert!(!right_to_left("en"));
/// ```
pub fn right_to_left(locale: &str) -> bool {
    matches!(locale.to_lowercase().as_str(), "ar" | "fa" | "he")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(digits: &str) -> NatPart {
        NatPart::Num(Natural::from_digits(digits))
    }

    fn text(s: &str) -> NatPart {
        NatPart::Text(s.to_string())
    }

    #[test]
    fn abbrev_string_table() {
        let long = "A".repeat(1000);
        let cases: Vec<(&str, i64, String)> = vec![
            ("Hello", 10, "Hello".into()),
            ("Test", 10, "Test".into()),
            ("Hello", 5, "Hello".into()),
            ("AB", 2, "AB".into()),
            ("Hello World", 8, "Hello W\u{2026}".into()),
            ("Very long string", 5, "Very\u{2026}".into()),
            ("Long text here", 10, "Long text\u{2026}".into()),
            ("A", 1, "A".into()),
            ("AB", 1, "\u{2026}".into()),
            ("ABC", 2, "A\u{2026}".into()),
            ("", 0, "".into()),
            ("", 5, "".into()),
            ("A", -1, "\u{2026}".into()),
            ("A", 0, "\u{2026}".into()),
            (long.as_str(), 10, format!("{}\u{2026}", "A".repeat(9))),
        ];
        for (input, limit, expected) in cases {
            assert_eq!(abbrev_string(input, limit), expected, "input={input:?} limit={limit}");
        }
    }

    #[test]
    fn hex2int_table() {
        let cases: &[(i64, Option<i64>, i64)] = &[
            (0xFF, None, 255),
            (0x10, None, 16),
            (0, None, 0),
            (0x7F, None, 127),
            (0x80, None, 128),
            (1, Some(0), 256),
            (0xFF, Some(0xFF), 65535),
            (0x10, Some(0x20), 4128),
            (1, Some(1), 257),
            (0x10, Some(0x10), 4112),
            (0, Some(0), 0),
            (1000, Some(1000), 257000),
        ];
        for &(h1, h2, expected) in cases {
            assert_eq!(hex2int(h1, h2), expected, "h1={h1} h2={h2:?}");
        }
    }

    #[test]
    fn to_int_table() {
        let cases: &[(&str, i64)] = &[
            ("42", 42),
            ("0", 0),
            ("999999999", 999999999),
            ("42.7", 43),
            ("42.1", 42),
            ("42.9", 43),
            ("-42", -42),
            ("-42.7", -43),
            ("-42.1", -42),
            ("", 0),
            ("invalid", 0),
            ("not_a_number", 0),
            ("  42  ", 42),
            ("  -42  ", -42),
            ("inf", 0),
            ("-inf", 0),
            ("nan", 0),
            ("2.5", 2),
        ];
        for &(input, expected) in cases {
            assert_eq!(to_int(input), expected, "input={input:?}");
        }
    }

    #[test]
    fn to_int_huge_values_saturate() {
        // Python returns the exact integer 10**100-ish value; i64 saturates instead.
        assert_eq!(to_int("1e100"), i64::MAX);
    }

    #[test]
    fn to_float_table() {
        let cases: &[(&str, f64)] = &[
            ("42.5", 42.5),
            ("42", 42.0),
            ("0", 0.0),
            ("0.0", 0.0),
            ("1e3", 1000.0),
            ("1.5e-2", 0.015),
            ("-42.5", -42.5),
            ("-1.0", -1.0),
            ("", 0.0),
            ("invalid", 0.0),
            ("not_a_number", 0.0),
            ("  42.5  ", 42.5),
            ("  -42.5  ", -42.5),
        ];
        for &(input, expected) in cases {
            assert_eq!(to_float(input), expected, "input={input:?}");
        }
        assert!(to_float("nan").is_nan());
        assert_eq!(to_float("inf"), f64::INFINITY);
    }

    #[test]
    fn to_bool_table() {
        let cases: &[(&str, bool)] = &[
            ("yes", true),
            ("YES", true),
            ("true", true),
            ("TRUE", true),
            ("True", true),
            ("t", true),
            ("T", true),
            ("1", true),
            ("Yes", true),
            ("no", false),
            ("NO", false),
            ("false", false),
            ("FALSE", false),
            ("False", false),
            ("f", false),
            ("F", false),
            ("0", false),
            ("", false),
            ("invalid", false),
            ("1/0", false),
            ("42", true),
            ("-1", true),
            ("1.5", true),
            ("0.0", false),
        ];
        for &(input, expected) in cases {
            assert_eq!(to_bool(input), expected, "input={input:?}");
        }
    }

    #[test]
    fn comma2dot_table() {
        let cases: &[(&str, &str)] = &[
            ("1,5", "1.5"),
            ("12,34", "12.34"),
            ("1.5", "1.5"),
            ("1,234.56", "1234.56"),
            ("1.234,56", "1234.56"),
            ("123", "123"),
            (",.,.", ""),
            ("", ""),
            ("  ", ""),
            ("  1,5  ", "1.5"),
            (",5", ".5"),
            ("5,", "5"),
            ("1,2,3", "12.3"),
            ("1,234,567.89", "1234567.89"),
            ("1.234.567,89", "1234567.89"),
            ("1.234.567", "1234.567"),
            ("1,50", "1.5"),
            ("1,234.56", "1234.56"),
        ];
        for &(input, expected) in cases {
            assert_eq!(comma2dot(input), expected, "input={input:?}");
        }
    }

    #[test]
    fn natsort_table() {
        let cases: Vec<(&str, Vec<NatPart>)> = vec![
            ("file10.txt", vec![text("file"), num("10"), text(".txt")]),
            ("abc123def456", vec![text("abc"), num("123"), text("def"), num("456"), text("")]),
            ("abcdef", vec![text("abcdef")]),
            ("123456", vec![text(""), num("123456"), text("")]),
            ("", vec![text("")]),
        ];
        for (input, expected) in cases {
            assert_eq!(natsort(input), NatKey(expected), "input={input:?}");
        }
    }

    #[test]
    fn natsort_orders_numbers_naturally() {
        let mut names = vec!["file10", "file2", "File1", "file20"];
        names.sort_by_key(|n| natsort(n));
        assert_eq!(names, vec!["File1", "file2", "file10", "file20"]);
    }

    #[test]
    fn natsort_compares_arbitrarily_long_numbers() {
        let big = format!("x{}", "9".repeat(40));
        let bigger = format!("x1{}", "0".repeat(40));
        assert!(natsort(&big) < natsort(&bigger));
        assert_eq!(natsort("x007"), natsort("x7"));
    }

    #[test]
    fn scale_float2string_table() {
        let cases: &[(f64, &str)] = &[
            (0.0, "0"),
            (0.1, "0.1"),
            (0.999, "0.999"),
            (0.01, "0.01"),
            (0.001, "0.001"),
            (0.0001, "0"),
            (1.0, "1"),
            (1.5, "1.5"),
            (9.99, "9.99"),
            (5.123, "5.123"),
            (9.999, "9.999"),
            (10.0, "10"),
            (10.5, "10.5"),
            (99.9, "99.9"),
            (999.9, "999.9"),
            (100.0, "100"),
            (50.25, "50.25"),
            (1000.0, "1000"),
            (9999.0, "9999"),
            (1234.5, "1234"),
            (10000.0, "10000"),
            (-1.5, "-1.5"),
            (-10.25, "-10.25"),
            (-1000.0, "-1000"),
            (1.5, "1.5"),
            (10.25, "10.25"),
            (1e-10, "0"),
        ];
        for &(input, expected) in cases {
            assert_eq!(scale_float2string(input), expected, "input={input}");
        }
    }

    #[test]
    fn right_to_left_table() {
        let cases: &[(&str, bool)] = &[
            ("ar", true),
            ("he", true),
            ("fa", true),
            ("en", false),
            ("es", false),
            ("fr", false),
            ("de", false),
            ("zh", false),
            ("xx", false),
            ("", false),
            ("AR", true),
        ];
        for &(locale, expected) in cases {
            assert_eq!(right_to_left(locale), expected, "locale={locale:?}");
        }
    }
}

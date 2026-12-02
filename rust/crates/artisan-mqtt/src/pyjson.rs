//! Python-compatible JSON output and float parsing.
//!
//! `json.dumps` in `mqttport.py` uses Python's default separators (`", "` and
//! `": "`) and `ensure_ascii=True`. `float()` accepts the string forms that
//! `update_data` may receive from a JSON string payload. Both are reproduced here.

use serde_json::Value;

/// Serialises `value` the way Python's `json.dumps` does.
///
/// `compact` selects `separators=(',', ':')`, as wsport.py uses; otherwise the
/// default `(', ', ': ')` is used. Output is always ASCII (`ensure_ascii=True`).
pub fn dumps(value: &Value, compact: bool) -> String {
    let mut out = String::new();
    write_value(value, compact, &mut out);
    out
}

fn write_value(value: &Value, compact: bool, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => {
            if n.is_f64() {
                out.push_str(&py_float_repr(n.as_f64().unwrap_or(f64::NAN)));
            } else {
                out.push_str(&n.to_string());
            }
        }
        Value::String(s) => write_str(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(if compact { "," } else { ", " });
                }
                write_value(item, compact, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(if compact { "," } else { ", " });
                }
                write_str(k, out);
                out.push_str(if compact { ":" } else { ": " });
                write_value(v, compact, out);
            }
            out.push('}');
        }
    }
}

fn write_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
        }
    }
    out.push('"');
}

/// Python's `repr(float)`: shortest round-trip digits, fixed notation for
/// exponents in [-4, 16), otherwise `d.ddde+XX` with a two-digit exponent.
pub fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.to_string();
    }
    let sci = format!("{:e}", x);
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if (-4..16).contains(&exp) {
        let fixed = format!("{}", x);
        if fixed.contains('.') {
            fixed
        } else {
            format!("{fixed}.0")
        }
    } else {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{mantissa}e{sign}{:02}", exp.abs())
    }
}

/// Parses a string the way Python's `float(str)` does: surrounding whitespace
/// is ignored, `_` is allowed between digits, and `inf`/`nan` are accepted.
pub fn py_float(s: &str) -> Option<f64> {
    let t = s.trim();
    let cleaned = if t.contains('_') {
        let bytes = t.as_bytes();
        let mut out = String::with_capacity(t.len());
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'_' {
                let prev_digit = i > 0 && bytes[i - 1].is_ascii_digit();
                let next_digit = i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit();
                if !(prev_digit && next_digit) {
                    return None;
                }
            } else {
                out.push(b as char);
            }
        }
        out
    } else {
        t.to_string()
    };
    cleaned.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dumps_default_separators() {
        assert_eq!(dumps(&json!({"a": 1, "b": [1.5, "x"]}), false), r#"{"a": 1, "b": [1.5, "x"]}"#);
        assert_eq!(dumps(&json!({}), false), "{}");
        assert_eq!(dumps(&json!([]), false), "[]");
    }

    #[test]
    fn dumps_compact_separators() {
        assert_eq!(dumps(&json!({"a": 1, "b": [1.5, "x"]}), true), r#"{"a":1,"b":[1.5,"x"]}"#);
    }

    #[test]
    fn dumps_literals() {
        assert_eq!(dumps(&json!([null, true, false]), true), "[null,true,false]");
    }

    #[test]
    fn dumps_escapes_like_ensure_ascii() {
        assert_eq!(dumps(&json!("\u{e9}"), true), r#""\u00e9""#);
        assert_eq!(dumps(&json!("\u{1f600}"), true), r#""\ud83d\ude00""#);
        assert_eq!(dumps(&json!("a\"b\\c\n\t\u{7f}"), true), r#""a\"b\\c\n\t\u007f""#);
        assert_eq!(dumps(&json!("\u{01}"), true), r#""\u0001""#);
    }

    #[test]
    fn float_repr_matches_python() {
        assert_eq!(py_float_repr(1.0), "1.0");
        assert_eq!(py_float_repr(100.0), "100.0");
        assert_eq!(py_float_repr(1.5), "1.5");
        assert_eq!(py_float_repr(-0.0), "-0.0");
        assert_eq!(py_float_repr(0.0001), "0.0001");
        assert_eq!(py_float_repr(0.00001), "1e-05");
        assert_eq!(py_float_repr(1e15), "1000000000000000.0");
        assert_eq!(py_float_repr(1e16), "1e+16");
        assert_eq!(py_float_repr(1.5e300), "1.5e+300");
        assert_eq!(py_float_repr(-2.5e-7), "-2.5e-07");
        assert_eq!(py_float_repr(0.1), "0.1");
    }

    #[test]
    fn py_float_accepts_python_forms() {
        assert_eq!(py_float(" 23.5 "), Some(23.5));
        assert_eq!(py_float("1_000"), Some(1000.0));
        assert_eq!(py_float("1__000"), None);
        assert_eq!(py_float("_1"), None);
        assert_eq!(py_float("-inf"), Some(f64::NEG_INFINITY));
        assert!(py_float("nan").is_some_and(f64::is_nan));
        assert_eq!(py_float("abc"), None);
        assert_eq!(py_float(""), None);
    }
}

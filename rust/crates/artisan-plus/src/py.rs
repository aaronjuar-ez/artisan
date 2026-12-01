//! Python value semantics used by the plus code.
//!
//! The Python code relies on truthiness (`if d[k]:`), `==` across int, float and
//! bool, and `str()` when hashing sync records. These helpers reproduce those
//! rules for [`artisan_pyliteral::Value`] (profiles) and [`serde_json::Value`]
//! (records sent to the server).

use artisan_pyliteral::{float_repr, Value};
use serde_json::Value as Json;

/// Python truthiness of a profile value.
pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::None => false,
        Value::Bool(b) => *b,
        Value::Int(i) => *i != 0,
        Value::BigInt(_) => true,
        Value::Float(f) => *f != 0.0 || f.is_nan(),
        Value::Str(s) => !s.is_empty(),
        Value::Bytes(b) => !b.is_empty(),
        Value::List(v) | Value::Tuple(v) | Value::Set(v) => !v.is_empty(),
        Value::Dict(d) => !d.is_empty(),
    }
}

/// Python truthiness of a JSON value.
pub(crate) fn json_truthy(v: &Json) -> bool {
    match v {
        Json::Null => false,
        Json::Bool(b) => *b,
        Json::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 || f.is_nan()),
        Json::String(s) => !s.is_empty(),
        Json::Array(a) => !a.is_empty(),
        Json::Object(o) => !o.is_empty(),
    }
}

/// Numeric value of a profile value, as Python `isinstance(x, (int, float))`
/// sees it. Booleans count as numbers, big integers do not.
pub(crate) fn num_of(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Numeric value of a JSON value, counting booleans as Python does.
pub(crate) fn json_num(v: &Json) -> Option<f64> {
    match v {
        Json::Number(n) => n.as_f64(),
        Json::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Python `==` between two JSON values. Numbers compare by value across int,
/// float and bool, as in Python (`0 == 0.0 == False`).
pub(crate) fn json_eq(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Null, Json::Null) => true,
        (Json::String(x), Json::String(y)) => x == y,
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_eq(p, q))
        }
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => match (json_num(a), json_num(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

/// Python `str()` of a JSON value, as used for hashing sync records.
pub(crate) fn json_str(v: &Json) -> String {
    match v {
        Json::Null => "None".into(),
        Json::Bool(true) => "True".into(),
        Json::Bool(false) => "False".into(),
        Json::Number(n) => {
            if n.is_i64() || n.is_u64() {
                n.to_string()
            } else {
                float_repr(n.as_f64().unwrap_or(f64::NAN))
            }
        }
        Json::String(s) => s.clone(),
        Json::Array(_) | Json::Object(_) => Value::from_json(v).to_repr(),
    }
}

/// A float as JSON, written as an integer when it has no fractional part
/// (Python `float2floatMin` returns `int` in that case).
pub(crate) fn number_json(f: f64) -> Json {
    if f.fract() == 0.0 && f.abs() < 9.0e15 {
        Json::from(f as i64)
    } else {
        serde_json::Number::from_f64(f).map(Json::Number).unwrap_or(Json::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truthiness_follows_python() {
        assert!(!truthy(&Value::None));
        assert!(!truthy(&Value::Int(0)));
        assert!(!truthy(&Value::Float(0.0)));
        assert!(truthy(&Value::Float(f64::NAN)));
        assert!(!truthy(&Value::Str(String::new())));
        assert!(truthy(&Value::Str("x".into())));
        assert!(!truthy(&Value::List(vec![])));
        assert!(truthy(&Value::List(vec![Value::Int(0)])));
        assert!(!json_truthy(&json!(0.0)));
        assert!(json_truthy(&json!([0])));
        assert!(!json_truthy(&json!({})));
    }

    #[test]
    fn equality_crosses_numeric_types() {
        assert!(json_eq(&json!(0), &json!(0.0)));
        assert!(json_eq(&json!(50), &json!(50.0)));
        assert!(json_eq(&json!(1), &json!(true)));
        assert!(!json_eq(&json!("1"), &json!(1)));
        assert!(!json_eq(&json!(null), &json!(0)));
        assert!(json_eq(&json!({"a": [1, "x"]}), &json!({"a": [1.0, "x"]})));
        assert!(!json_eq(&json!({"a": 1}), &json!({"b": 1})));
    }

    #[test]
    fn str_matches_python() {
        assert_eq!(json_str(&json!(null)), "None");
        assert_eq!(json_str(&json!(true)), "True");
        assert_eq!(json_str(&json!(3)), "3");
        assert_eq!(json_str(&json!(2.0)), "2.0");
        assert_eq!(json_str(&json!(0.1)), "0.1");
        assert_eq!(json_str(&json!("abc")), "abc");
        assert_eq!(json_str(&json!([1, "a", null])), "[1, 'a', None]");
        assert_eq!(json_str(&json!({"k": 1.5})), "{'k': 1.5}");
    }

    #[test]
    fn number_json_writes_integers_when_integral() {
        assert_eq!(number_json(5.0), json!(5));
        assert_eq!(number_json(-3.0), json!(-3));
        assert_eq!(number_json(2.5), json!(2.5));
        assert_eq!(number_json(0.0), json!(0));
    }
}

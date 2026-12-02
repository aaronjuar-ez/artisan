//! A subset of JMESPath, the expression language `mqttport.py` uses for
//! channel data selectors (`jmespath.compile(node)` / `search(data)`).
//!
//! Supported: unquoted and quoted identifiers, `.` sub-expressions and
//! (possibly negative) integer indexes such as `temps[0]` or `a.b[-1].c`.
//! Anything else (filters, projections, pipes, functions, slices) fails to
//! compile, and the channel is then treated as having no selector, as Python
//! does when `compile` raises.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Field(String),
    Index(i64),
}

/// A compiled selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expression {
    steps: Vec<Step>,
}

/// Error returned for expressions outside the supported subset.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid or unsupported JMESPath expression at byte {position}: {message}")]
pub struct CompileError {
    pub position: usize,
    pub message: String,
}

/// Compiles a selector expression.
pub fn compile(expr: &str) -> Result<Expression, CompileError> {
    let bytes = expr.as_bytes();
    let mut pos = 0usize;
    let mut steps = Vec::new();
    let err = |position: usize, message: &str| CompileError { position, message: message.to_string() };

    // Leading index applies to the top-level value, e.g. "[0]".
    let mut expect_term = true;
    while pos < bytes.len() {
        match bytes[pos] {
            b'.' => {
                if expect_term {
                    return Err(err(pos, "unexpected '.'"));
                }
                pos += 1;
                expect_term = true;
            }
            b'[' => {
                let end = bytes[pos..]
                    .iter()
                    .position(|&b| b == b']')
                    .map(|p| p + pos)
                    .ok_or_else(|| err(pos, "unterminated index"))?;
                let inner = expr[pos + 1..end].trim();
                let idx: i64 = inner.parse().map_err(|_| err(pos, "only integer indexes are supported"))?;
                steps.push(Step::Index(idx));
                pos = end + 1;
                expect_term = false;
            }
            b'"' => {
                if !expect_term {
                    return Err(err(pos, "expected '.' before identifier"));
                }
                let mut name = String::new();
                let mut i = pos + 1;
                loop {
                    match bytes.get(i) {
                        None => return Err(err(pos, "unterminated quoted identifier")),
                        Some(b'"') => break,
                        Some(b'\\') => {
                            match bytes.get(i + 1) {
                                Some(b'"') => name.push('"'),
                                Some(b'\\') => name.push('\\'),
                                _ => return Err(err(i, "unsupported escape")),
                            }
                            i += 2;
                        }
                        Some(&b) => {
                            // Copy the full UTF-8 character.
                            let ch = expr[i..].chars().next().unwrap_or(b as char);
                            name.push(ch);
                            i += ch.len_utf8();
                            continue;
                        }
                    }
                }
                if name.is_empty() {
                    return Err(err(pos, "empty identifier"));
                }
                steps.push(Step::Field(name));
                pos = i + 1;
                expect_term = false;
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                if !expect_term {
                    return Err(err(pos, "expected '.' before identifier"));
                }
                let start = pos;
                while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
                    pos += 1;
                }
                steps.push(Step::Field(expr[start..pos].to_string()));
                expect_term = false;
            }
            _ => return Err(err(pos, "unsupported syntax")),
        }
    }
    if expect_term && !steps.is_empty() || steps.is_empty() {
        return Err(err(pos, "empty or incomplete expression"));
    }
    Ok(Expression { steps })
}

impl Expression {
    /// Evaluates the selector against `data`. `None` means the result is
    /// JMESPath `null` (missing key, wrong type, out of range).
    pub fn search(&self, data: &Value) -> Option<Value> {
        let mut current = data;
        for step in &self.steps {
            current = match step {
                Step::Field(name) => current.get(name)?,
                Step::Index(i) => {
                    let items = current.as_array()?;
                    let len = items.len() as i64;
                    let idx = if *i < 0 { len + i } else { *i };
                    if idx < 0 || idx >= len {
                        return None;
                    }
                    &items[idx as usize]
                }
            };
        }
        if current.is_null() {
            None
        } else {
            Some(current.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn search(expr: &str, data: &Value) -> Option<Value> {
        compile(expr).expect("compiles").search(data)
    }

    #[test]
    fn simple_field() {
        assert_eq!(search("bt", &json!({"bt": 150.5})), Some(json!(150.5)));
    }

    #[test]
    fn nested_fields() {
        let data = json!({"data": {"sensor": {"temp": 99}}});
        assert_eq!(search("data.sensor.temp", &data), Some(json!(99)));
    }

    #[test]
    fn missing_key_is_none() {
        assert_eq!(search("a.b", &json!({"a": {}})), None);
        assert_eq!(search("a.b", &json!({"a": 3})), None);
    }

    #[test]
    fn null_value_is_none() {
        assert_eq!(search("a", &json!({"a": null})), None);
    }

    #[test]
    fn indexes_including_negative() {
        let data = json!({"t": [10, 20, 30]});
        assert_eq!(search("t[0]", &data), Some(json!(10)));
        assert_eq!(search("t[2]", &data), Some(json!(30)));
        assert_eq!(search("t[-1]", &data), Some(json!(30)));
        assert_eq!(search("t[-3]", &data), Some(json!(10)));
        assert_eq!(search("t[3]", &data), None);
        assert_eq!(search("t[-4]", &data), None);
    }

    #[test]
    fn index_on_non_array_is_none() {
        assert_eq!(search("t[0]", &json!({"t": "abc"})), None);
    }

    #[test]
    fn leading_index_applies_to_root_array() {
        assert_eq!(search("[1]", &json!([5, 6])), Some(json!(6)));
    }

    #[test]
    fn quoted_identifiers() {
        let data = json!({"bean-temp": 1.0, "a.b": 2.0});
        assert_eq!(search(r#""bean-temp""#, &data), Some(json!(1.0)));
        assert_eq!(search(r#""a.b""#, &data), Some(json!(2.0)));
    }

    #[test]
    fn unsupported_or_invalid_expressions_fail_to_compile() {
        for expr in ["", "   ", "a.", ".a", "a..b", "a b", "a[x]", "a[0", "*", "a | b", "a[?x==`1`]", "\"\""] {
            assert!(compile(expr).is_err(), "expected compile error for {expr:?}");
        }
    }

    #[test]
    fn non_object_root_is_none() {
        assert_eq!(search("a", &json!(23.5)), None);
    }
}

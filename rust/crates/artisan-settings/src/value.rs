//! The value model for one INI entry, with the parser and writer for each Qt encoding.
//!
//! Qt stores plain text for most values (QSettings INI type information is lost), and
//! Python reads those back as `str`. Only types that need an `@` marker keep their type.

use crate::qfmt::{double_to_text, escape_into, unescape_bytes, unescape_text, EscapeMode};
use crate::variant::{self, Variant};
use artisan_units::{to_bool, to_float, to_int};

/// One value as stored in an INI file.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Plain text (a `QString` in Qt). Quoting and `@@` are handled on read and write.
    Text(String),
    /// A plain comma-separated list (`QStringList` or `QVariantList`), always with two or more elements.
    List(Vec<Value>),
    /// A value with an explicit type marker: `@Invalid()`, `@ByteArray(...)` or `@Variant(...)`.
    Typed(Variant),
    /// `@Size(w h)`.
    Size(i64, i64),
    /// `@Point(x y)`.
    Point(i64, i64),
    /// `@Rect(x y w h)`.
    Rect(i64, i64, i64, i64),
    /// A `@...` value this crate does not recognise. Kept verbatim so it is written back unchanged.
    Raw(String),
}

impl Value {
    /// Builds a boolean value. Qt writes booleans as the text `true` or `false`.
    pub fn from_bool(b: bool) -> Value {
        Value::Text(if b { "true" } else { "false" }.to_string())
    }

    /// Builds an integer value.
    pub fn from_i64(i: i64) -> Value {
        Value::Text(i.to_string())
    }

    /// Builds a double value using Qt's formatting.
    pub fn from_f64(f: f64) -> Value {
        Value::Text(double_to_text(f))
    }

    /// Builds a plain text value.
    pub fn from_text(s: &str) -> Value {
        Value::Text(s.to_string())
    }

    /// Builds a list the way PyQt does for a Python list. Zero elements give `@Invalid()`. One
    /// element gives a typed `QVariantList`, because Qt writes a one-element list with `@Variant`
    /// so it does not read back as a bare string. Two or more plain elements give comma text.
    pub fn from_variants(items: Vec<Variant>) -> Value {
        match items.len() {
            0 => Value::Typed(Variant::Invalid),
            1 => Value::Typed(Variant::List(items)),
            _ => Value::List(items.into_iter().map(variant_element).collect()),
        }
    }

    /// Python `toInt(x)`: `int(round(float(x)))`, or `0` when that fails.
    pub fn py_int(&self) -> i64 {
        match self {
            Value::Text(s) | Value::Typed(Variant::String(s)) => to_int(s),
            Value::Typed(v) => match v {
                Variant::Bool(b) => i64::from(*b),
                Variant::Int(i) => i64::from(*i),
                Variant::UInt(i) => i64::from(*i),
                Variant::LongLong(i) => *i,
                Variant::ULongLong(i) => i64::try_from(*i).unwrap_or(i64::MAX),
                Variant::Double(d) if d.is_finite() => d.round_ties_even() as i64,
                _ => 0,
            },
            _ => 0,
        }
    }

    /// Python `toFloat(x)`, or `0.0` when that fails.
    pub fn py_float(&self) -> f64 {
        match self {
            Value::Text(s) | Value::Typed(Variant::String(s)) => to_float(s),
            Value::Typed(v) => match v {
                Variant::Bool(b) => f64::from(u8::from(*b)),
                Variant::Int(i) => f64::from(*i),
                Variant::UInt(i) => f64::from(*i),
                Variant::LongLong(i) => *i as f64,
                Variant::ULongLong(i) => *i as f64,
                Variant::Double(d) => *d,
                _ => 0.0,
            },
            _ => 0.0,
        }
    }

    /// Python `toBool(x)`. Text uses the `artisan-units` rules. Other values use Python truthiness.
    pub fn py_bool(&self) -> bool {
        match self {
            Value::Text(s) => to_bool(s),
            Value::List(items) => !items.is_empty(),
            Value::Typed(v) => match v {
                Variant::Invalid => false,
                Variant::Bool(b) => *b,
                Variant::Int(i) => *i != 0,
                Variant::UInt(i) => *i != 0,
                Variant::LongLong(i) => *i != 0,
                Variant::ULongLong(i) => *i != 0,
                Variant::Double(d) => *d != 0.0,
                Variant::String(s) => !s.is_empty(),
                Variant::StringList(items) => !items.is_empty(),
                Variant::ByteArray(b) => !b.is_empty(),
                Variant::List(items) => !items.is_empty(),
                Variant::Map(items) => !items.is_empty(),
            },
            Value::Size(..) | Value::Point(..) | Value::Rect(..) | Value::Raw(_) => true,
        }
    }

    /// Python `toString(x)` (`str(x)`). `None` (an `@Invalid()` value) gives `"None"`.
    pub fn py_str(&self) -> String {
        match self {
            Value::Text(s) | Value::Typed(Variant::String(s)) | Value::Raw(s) => s.clone(),
            Value::Typed(v) => match v {
                Variant::ByteArray(_) | Variant::List(_) | Variant::StringList(_) | Variant::Map(_) => {
                    py_repr(v)
                }
                other => py_scalar_str(other),
            },
            Value::List(items) => {
                let parts: Vec<String> = items.iter().map(py_repr_value).collect();
                format!("[{}]", parts.join(", "))
            }
            Value::Size(w, h) => format!("PyQt6.QtCore.QSize({w}, {h})"),
            Value::Point(x, y) => format!("PyQt6.QtCore.QPoint({x}, {y})"),
            Value::Rect(x, y, w, h) => format!("PyQt6.QtCore.QRect({x}, {y}, {w}, {h})"),
        }
    }

    /// The elements that Python `[... for x in toList(v)]` would iterate. Missing, `None` or
    /// empty values give no elements. A non-empty scalar gives one element. Python would split a
    /// string into characters here, which the port does not do.
    pub fn elements(&self) -> Vec<Value> {
        match self {
            Value::List(items) => items.clone(),
            Value::Typed(Variant::Invalid) => Vec::new(),
            Value::Typed(Variant::StringList(items)) => {
                items.iter().map(|s| Value::Text(s.clone())).collect()
            }
            Value::Typed(Variant::List(items)) => items
                .iter()
                .map(|v| match v {
                    Variant::String(s) => Value::Text(s.clone()),
                    other => Value::Typed(other.clone()),
                })
                .collect(),
            Value::Typed(Variant::Map(entries)) => {
                entries.iter().map(|(k, _)| Value::Text(k.clone())).collect()
            }
            Value::Text(s) if s.is_empty() => Vec::new(),
            other => vec![other.clone()],
        }
    }
}

/// Python `str()` of a scalar variant.
fn py_scalar_str(v: &Variant) -> String {
    match v {
        Variant::Invalid => "None".to_string(),
        Variant::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Variant::Int(i) => i.to_string(),
        Variant::UInt(i) => i.to_string(),
        Variant::LongLong(i) => i.to_string(),
        Variant::ULongLong(i) => i.to_string(),
        Variant::Double(d) => py_float_repr(*d),
        Variant::String(s) => s.clone(),
        other => py_repr(other),
    }
}

/// Python `repr()` of a variant, for use inside containers.
fn py_repr(v: &Variant) -> String {
    match v {
        Variant::String(s) => py_quote(s),
        Variant::StringList(items) => {
            let parts: Vec<String> = items.iter().map(|s| py_quote(s)).collect();
            format!("[{}]", parts.join(", "))
        }
        Variant::List(items) => {
            let parts: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Variant::Map(entries) => {
            let parts: Vec<String> = entries
                .iter()
                .map(|(k, x)| format!("{}: {}", py_quote(k), py_repr(x)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        Variant::ByteArray(b) => py_bytes_repr(b),
        other => py_scalar_str(other),
    }
}

/// Python `repr()` of one list element value.
fn py_repr_value(v: &Value) -> String {
    match v {
        Value::Text(s) => py_quote(s),
        other => other.py_str(),
    }
}

/// Python `repr()` of a str (single quotes unless the text has a quote and no double quote).
fn py_quote(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python `repr()` of bytes.
fn py_bytes_repr(b: &[u8]) -> String {
    let mut out = String::from("b'");
    for &c in b {
        match c {
            b'\\' => out.push_str("\\\\"),
            b'\'' => out.push_str("\\'"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(c as char),
            _ => out.push_str(&format!("\\x{c:02x}")),
        }
    }
    out.push('\'');
    out
}

/// Python `str()` of a float: Qt's shortest form, with `.0` added to whole numbers.
fn py_float_repr(f: f64) -> String {
    let s = double_to_text(f);
    if s.chars().all(|c| c.is_ascii_digit() || c == '-') {
        format!("{s}.0")
    } else {
        s
    }
}

/// Converts a variant to the element form it has in a plain list.
fn variant_element(v: Variant) -> Value {
    match v {
        Variant::String(s) => Value::Text(s),
        Variant::Bool(b) => Value::from_bool(b),
        Variant::Int(i) => Value::from_i64(i64::from(i)),
        Variant::UInt(i) => Value::from_i64(i64::from(i)),
        Variant::LongLong(i) => Value::from_i64(i),
        Variant::ULongLong(i) => Value::Text(i.to_string()),
        Variant::Double(d) => Value::from_f64(d),
        other => Value::Typed(other),
    }
}

/// Parses the value text after `key=`, which has already been trimmed.
pub(crate) fn parse_value(s: &str) -> Value {
    let elems = split_elements(s);
    if elems.len() == 1 {
        return classify(&elems[0].raw);
    }
    Value::List(elems.iter().map(|e| classify(&e.raw)).collect())
}

struct Elem {
    raw: String,
}

/// Splits a value into comma-separated elements. Quoted elements may contain commas. Commas
/// inside the parentheses of an `@...(...)` element do not split it.
fn split_elements(s: &str) -> Vec<Elem> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
        if i < b.len() && b[i] == b'"' {
            let start = i + 1;
            let mut j = start;
            while j < b.len() {
                if b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if b[j] == b'"' {
                    break;
                }
                j += 1;
            }
            let end = j.min(b.len());
            out.push(Elem {
                raw: s.get(start..end).unwrap_or("").to_string(),
            });
            i = j + 1;
            while i < b.len() && b[i] != b',' {
                i += 1;
            }
        } else {
            let start = i;
            let typed = b.get(i) == Some(&b'@');
            let mut depth = 0i32;
            while i < b.len() {
                let c = b[i];
                if typed && c == b'(' {
                    depth += 1;
                } else if typed && c == b')' && depth > 0 {
                    depth -= 1;
                } else if c == b',' && depth == 0 {
                    break;
                }
                i += 1;
            }
            out.push(Elem {
                raw: s.get(start..i).unwrap_or("").trim_matches(|c: char| c.is_ascii_whitespace()).to_string(),
            });
        }
        if i >= b.len() {
            break;
        }
        i += 1; // skip the comma
    }
    out
}

/// Classifies one unquoted element by its `@` marker.
fn classify(raw: &str) -> Value {
    if let Some(rest) = raw.strip_prefix("@@") {
        return Value::Text(unescape_text(&format!("@{rest}")));
    }
    if raw == "@Invalid()" {
        return Value::Typed(Variant::Invalid);
    }
    if let Some(inner) = strip_marker(raw, "@ByteArray(") {
        return Value::Typed(Variant::ByteArray(unescape_bytes(inner)));
    }
    if let Some(inner) = strip_marker(raw, "@Variant(") {
        return match variant::decode(&unescape_bytes(inner)) {
            Some(v) => Value::Typed(v),
            None => Value::Raw(raw.to_string()),
        };
    }
    if let Some(inner) = strip_marker(raw, "@String(") {
        return Value::Text(String::from_utf8_lossy(&unescape_bytes(inner)).into_owned());
    }
    if let Some(inner) = strip_marker(raw, "@Size(") {
        if let Some(n) = ints(inner, 2) {
            return Value::Size(n[0], n[1]);
        }
    } else if let Some(inner) = strip_marker(raw, "@Point(") {
        if let Some(n) = ints(inner, 2) {
            return Value::Point(n[0], n[1]);
        }
    } else if let Some(inner) = strip_marker(raw, "@Rect(") {
        if let Some(n) = ints(inner, 4) {
            return Value::Rect(n[0], n[1], n[2], n[3]);
        }
    }
    if raw.starts_with('@') {
        return Value::Raw(raw.to_string());
    }
    Value::Text(unescape_text(raw))
}

fn strip_marker<'a>(raw: &'a str, marker: &str) -> Option<&'a str> {
    raw.strip_prefix(marker)?.strip_suffix(')')
}

fn ints(inner: &str, n: usize) -> Option<Vec<i64>> {
    let parts: Vec<i64> = inner
        .split_whitespace()
        .map(|p| p.parse::<i64>().ok())
        .collect::<Option<Vec<_>>>()?;
    (parts.len() == n).then_some(parts)
}

/// Formats a value as it appears after `key=`, with no trailing newline.
pub(crate) fn format_value(v: &Value) -> String {
    match v {
        Value::Text(s) => format_text(s),
        Value::List(items) => items.iter().map(format_element).collect::<Vec<_>>().join(", "),
        Value::Typed(t) => format_typed(t),
        Value::Size(w, h) => format!("@Size({w} {h})"),
        Value::Point(x, y) => format!("@Point({x} {y})"),
        Value::Rect(x, y, w, h) => format!("@Rect({x} {y} {w} {h})"),
        Value::Raw(s) => s.clone(),
    }
}

/// One element inside a plain list. Element text uses the same rules as a standalone value.
fn format_element(v: &Value) -> String {
    match v {
        Value::Text(s) => format_text(s),
        other => format_value(other),
    }
}

fn format_typed(v: &Variant) -> String {
    match v {
        Variant::Invalid => "@Invalid()".to_string(),
        Variant::ByteArray(bytes) => {
            let mut out = b"@ByteArray(".to_vec();
            escape_into(&mut out, bytes, EscapeMode::Bytes);
            out.push(b')');
            String::from_utf8_lossy(&out).into_owned()
        }
        other => {
            let mut out = b"@Variant(".to_vec();
            escape_into(&mut out, &variant::to_bytes(other), EscapeMode::Payload);
            out.push(b')');
            String::from_utf8_lossy(&out).into_owned()
        }
    }
}

/// Formats a plain QString the way Qt does. Text with a NUL becomes `@String(...)`. A leading
/// `@` is doubled, and text with a leading or trailing space or any of `,` `;` `=` is quoted.
fn format_text(s: &str) -> String {
    let mut body = Vec::with_capacity(s.len() + 1);
    if s.contains('\0') {
        body.extend_from_slice(b"@String(");
        escape_into(&mut body, s.as_bytes(), EscapeMode::Text);
        body.push(b')');
    } else {
        if s.starts_with('@') {
            body.push(b'@');
        }
        escape_into(&mut body, s.as_bytes(), EscapeMode::Text);
    }
    let escaped = String::from_utf8_lossy(&body).into_owned();
    // Quoting depends on the text as written, so the `@String(...)` wrapper is included.
    let quote = escaped.starts_with(' ')
        || escaped.ends_with(' ')
        || escaped.contains([',', ';', '=']);
    if quote {
        format!("\"{escaped}\"")
    } else {
        escaped
    }
}

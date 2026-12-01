//! Reader and writer for Python literal syntax.
//!
//! Artisan `.alog` profiles are written with Python's `repr(dict)` and read back
//! with `ast.literal_eval`. This crate parses that subset of Python and writes
//! it back byte-for-byte the way CPython's `repr` would, so profiles round-trip.

use indexmap::IndexMap;
use std::fmt::Write as _;

/// A Python literal value. Dict key order is preserved.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    /// Integer too large for i64; kept as its decimal text.
    BigInt(String),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    Set(Vec<Value>),
    /// Keys are kept as `Value`s; `.alog` files only use string keys.
    Dict(Vec<(Value, Value)>),
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("python literal parse error at byte {pos}: {msg}")]
pub struct ParseError {
    pub pos: usize,
    pub msg: String,
}

impl Value {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Bool(b) => Some(*b as i64),
            Value::Float(f) if f.fract() == 0.0 && f.is_finite() => Some(*f as i64),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Int(i) => Some(*i != 0),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    /// Elements of a list, tuple or set.
    pub fn as_seq(&self) -> Option<&[Value]> {
        match self {
            Value::List(v) | Value::Tuple(v) | Value::Set(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_f64_vec(&self) -> Option<Vec<f64>> {
        self.as_seq()?.iter().map(Value::as_f64).collect()
    }
    pub fn as_i64_vec(&self) -> Option<Vec<i64>> {
        self.as_seq()?.iter().map(Value::as_i64).collect()
    }
    pub fn as_str_vec(&self) -> Option<Vec<String>> {
        self.as_seq()?
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect()
    }
    /// Look up a string key in a dict.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(items) => items
                .iter()
                .find(|(k, _)| k.as_str() == Some(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }
    /// Converts a dict with string keys into an ordered map.
    pub fn into_str_map(self) -> Option<IndexMap<String, Value>> {
        match self {
            Value::Dict(items) => items
                .into_iter()
                .map(|(k, v)| match k {
                    Value::Str(s) => Some((s, v)),
                    _ => None,
                })
                .collect(),
            _ => None,
        }
    }
    pub fn from_str_map(map: IndexMap<String, Value>) -> Value {
        Value::Dict(map.into_iter().map(|(k, v)| (Value::Str(k), v)).collect())
    }

    /// Python `repr()` of this value.
    pub fn to_repr(&self) -> String {
        let mut s = String::new();
        write_repr(self, &mut s);
        s
    }

    /// Converts to JSON. NaN/inf become `null`; tuples and sets become arrays.
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::Value as J;
        match self {
            Value::None => J::Null,
            Value::Bool(b) => J::Bool(*b),
            Value::Int(i) => J::from(*i),
            Value::BigInt(s) => s.parse::<f64>().map(J::from).unwrap_or(J::Null),
            Value::Float(f) => serde_json::Number::from_f64(*f).map(J::Number).unwrap_or(J::Null),
            Value::Str(s) => J::String(s.clone()),
            Value::Bytes(b) => J::String(String::from_utf8_lossy(b).into_owned()),
            Value::List(v) | Value::Tuple(v) | Value::Set(v) => {
                J::Array(v.iter().map(Value::to_json).collect())
            }
            Value::Dict(items) => J::Object(
                items
                    .iter()
                    .map(|(k, v)| {
                        let key = match k {
                            Value::Str(s) => s.clone(),
                            other => other.to_repr(),
                        };
                        (key, v.to_json())
                    })
                    .collect(),
            ),
        }
    }

    pub fn from_json(j: &serde_json::Value) -> Value {
        use serde_json::Value as J;
        match j {
            J::Null => Value::None,
            J::Bool(b) => Value::Bool(*b),
            J::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Value::Int(i)
                } else {
                    Value::Float(n.as_f64().unwrap_or(f64::NAN))
                }
            }
            J::String(s) => Value::Str(s.clone()),
            J::Array(a) => Value::List(a.iter().map(Value::from_json).collect()),
            J::Object(o) => Value::Dict(
                o.iter()
                    .map(|(k, v)| (Value::Str(k.clone()), Value::from_json(v)))
                    .collect(),
            ),
        }
    }
}

// ---------------------------------------------------------------- writer

/// Python `repr(float)`: shortest round-trip digits, exponent when exp < -4 or >= 16.
pub fn float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    // Rust's `{:e}` gives the shortest round-trip digits, e.g. "1.2345e3".
    let e = format!("{:e}", f);
    let (mant, exp) = e.split_once('e').expect("exponent form");
    let exp: i32 = exp.parse().expect("exponent");
    let (neg, mant) = match mant.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, mant),
    };
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if !(-4..16).contains(&exp) {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let _ = write!(out, "e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    } else if exp < 0 {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let int_len = exp as usize + 1;
        if digits.len() <= int_len {
            out.push_str(&digits);
            for _ in digits.len()..int_len {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            out.push_str(&digits[..int_len]);
            out.push('.');
            out.push_str(&digits[int_len..]);
        }
    }
    out
}

fn is_printable(c: char) -> bool {
    let u = c as u32;
    !(u < 0x20
        || (0x7f..=0xa0).contains(&u)
        || u == 0xad
        || (0x200b..=0x200f).contains(&u)
        || (0x2028..=0x202e).contains(&u)
        || (0x2060..=0x2064).contains(&u)
        || u == 0xfeff
        || (0xd800..=0xdfff).contains(&u)
        || (0xe000..=0xf8ff).contains(&u)
        || (0xfff9..=0xfffb).contains(&u)
        || u == 0xfffe
        || u == 0xffff)
}

/// Python `repr(str)`.
pub fn str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::with_capacity(s.len() + 2);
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
            c if is_printable(c) => out.push(c),
            c => {
                let u = c as u32;
                if u <= 0xff {
                    let _ = write!(out, "\\x{:02x}", u);
                } else if u <= 0xffff {
                    let _ = write!(out, "\\u{:04x}", u);
                } else {
                    let _ = write!(out, "\\U{:08x}", u);
                }
            }
        }
    }
    out.push(quote);
    out
}

fn bytes_repr(b: &[u8], out: &mut String) {
    let quote = if b.contains(&b'\'') && !b.contains(&b'"') { '"' } else { '\'' };
    out.push('b');
    out.push(quote);
    for &c in b {
        match c {
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            c if c as char == quote => {
                out.push('\\');
                out.push(c as char);
            }
            0x20..=0x7e => out.push(c as char),
            c => {
                let _ = write!(out, "\\x{:02x}", c);
            }
        }
    }
    out.push(quote);
}

fn write_seq(items: &[Value], open: &str, close: &str, out: &mut String) {
    out.push_str(open);
    for (i, v) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        write_repr(v, out);
    }
    out.push_str(close);
}

fn write_repr(v: &Value, out: &mut String) {
    match v {
        Value::None => out.push_str("None"),
        Value::Bool(true) => out.push_str("True"),
        Value::Bool(false) => out.push_str("False"),
        Value::Int(i) => {
            let _ = write!(out, "{}", i);
        }
        Value::BigInt(s) => out.push_str(s),
        Value::Float(f) => out.push_str(&float_repr(*f)),
        Value::Str(s) => out.push_str(&str_repr(s)),
        Value::Bytes(b) => bytes_repr(b, out),
        Value::List(items) => write_seq(items, "[", "]", out),
        Value::Tuple(items) => {
            if items.len() == 1 {
                out.push('(');
                write_repr(&items[0], out);
                out.push_str(",)");
            } else {
                write_seq(items, "(", ")", out);
            }
        }
        Value::Set(items) => {
            if items.is_empty() {
                out.push_str("set()");
            } else {
                write_seq(items, "{", "}", out);
            }
        }
        Value::Dict(items) => {
            out.push('{');
            for (i, (k, v)) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_repr(k, out);
                out.push_str(": ");
                write_repr(v, out);
            }
            out.push('}');
        }
    }
}

// ---------------------------------------------------------------- parser

/// Maximum nesting of containers and unary signs. Real profiles nest about 4
/// deep; the limit turns hostile input into an error instead of a stack overflow
/// (Python's `literal_eval` raises `RecursionError` in the same situation).
pub const MAX_DEPTH: usize = 200;

/// Parses a Python literal, as `ast.literal_eval` would.
pub fn parse(src: &str) -> Result<Value, ParseError> {
    let mut p = Parser { s: src.as_bytes(), src, i: 0, depth: 0 };
    p.skip_ws();
    let v = p.expr()?;
    p.skip_ws();
    if p.i != p.s.len() {
        return Err(p.err("trailing characters"));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn err(&self, msg: &str) -> ParseError {
        ParseError { pos: self.i, msg: msg.to_owned() }
    }
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            match c {
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => self.i += 1,
                b'\\' if matches!(self.s.get(self.i + 1), Some(b'\n')) => self.i += 2,
                b'#' => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.skip_ws();
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    /// A top-level expression: a bare tuple `1, 2` is allowed.
    fn expr(&mut self) -> Result<Value, ParseError> {
        let first = self.atom()?;
        self.skip_ws();
        if self.peek() == Some(b',') {
            let mut items = vec![first];
            while self.eat(b',') {
                self.skip_ws();
                if self.peek().is_none() || matches!(self.peek(), Some(b')' | b']' | b'}')) {
                    break;
                }
                items.push(self.atom()?);
            }
            return Ok(Value::Tuple(items));
        }
        Ok(first)
    }

    fn seq_until(&mut self, close: u8) -> Result<(Vec<Value>, bool), ParseError> {
        let mut items = Vec::new();
        let mut trailing_comma = false;
        loop {
            self.skip_ws();
            if self.peek() == Some(close) {
                self.i += 1;
                return Ok((items, trailing_comma));
            }
            items.push(self.atom()?);
            trailing_comma = false;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                    trailing_comma = true;
                }
                Some(c) if c == close => {}
                _ => return Err(self.err("expected ',' or closing bracket")),
            }
        }
    }

    fn atom(&mut self) -> Result<Value, ParseError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.err("nesting too deep"));
        }
        self.depth += 1;
        let result = self.atom_inner();
        self.depth -= 1;
        result
    }

    fn atom_inner(&mut self) -> Result<Value, ParseError> {
        self.skip_ws();
        let c = self.peek().ok_or_else(|| self.err("unexpected end of input"))?;
        match c {
            b'[' => {
                self.i += 1;
                Ok(Value::List(self.seq_until(b']')?.0))
            }
            b'(' => {
                self.i += 1;
                let (items, trailing) = self.seq_until(b')')?;
                if items.len() == 1 && !trailing {
                    Ok(items.into_iter().next().unwrap())
                } else {
                    Ok(Value::Tuple(items))
                }
            }
            b'{' => {
                self.i += 1;
                self.dict_or_set()
            }
            b'\'' | b'"' => self.strings(),
            b'+' | b'-' => {
                self.i += 1;
                let v = self.atom()?;
                let neg = c == b'-';
                match v {
                    Value::Int(i) => Ok(Value::Int(if neg { -i } else { i })),
                    Value::BigInt(s) => Ok(if neg {
                        match s.strip_prefix('-') {
                            Some(p) => Value::BigInt(p.to_owned()),
                            None => Value::BigInt(format!("-{s}")),
                        }
                    } else {
                        Value::BigInt(s)
                    }),
                    Value::Float(f) => Ok(Value::Float(if neg { -f } else { f })),
                    Value::Bool(b) => Ok(Value::Int(if neg { -(b as i64) } else { b as i64 })),
                    _ => Err(self.err("unary sign on non-number")),
                }
            }
            b'0'..=b'9' | b'.' => self.number(),
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = self.i;
                while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == b'_') {
                    self.i += 1;
                }
                let word = &self.src[start..self.i];
                if matches!(self.peek(), Some(b'\'' | b'"'))
                    && word.len() <= 2
                    && word.chars().all(|c| "rRbBuU".contains(c))
                {
                    self.i = start;
                    return self.strings();
                }
                match word {
                    "None" => Ok(Value::None),
                    "True" => Ok(Value::Bool(true)),
                    "False" => Ok(Value::Bool(false)),
                    "set" => {
                        if self.eat(b'(') && self.eat(b')') {
                            Ok(Value::Set(vec![]))
                        } else {
                            Err(self.err("only set() is supported"))
                        }
                    }
                    _ => Err(ParseError { pos: start, msg: format!("unexpected name '{word}'") }),
                }
            }
            _ => Err(self.err("unexpected character")),
        }
    }

    fn dict_or_set(&mut self) -> Result<Value, ParseError> {
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Value::Dict(vec![]));
        }
        let first = self.atom()?;
        if self.eat(b':') {
            let mut items = vec![(first, self.atom()?)];
            loop {
                self.skip_ws();
                match self.peek() {
                    Some(b',') => {
                        self.i += 1;
                        self.skip_ws();
                        if self.peek() == Some(b'}') {
                            self.i += 1;
                            return Ok(Value::Dict(items));
                        }
                        let k = self.atom()?;
                        if !self.eat(b':') {
                            return Err(self.err("expected ':' in dict"));
                        }
                        items.push((k, self.atom()?));
                    }
                    Some(b'}') => {
                        self.i += 1;
                        return Ok(Value::Dict(items));
                    }
                    _ => return Err(self.err("expected ',' or '}' in dict")),
                }
            }
        }
        let mut items = vec![first];
        self.skip_ws();
        if self.peek() == Some(b',') {
            self.i += 1;
            let (rest, _) = self.seq_until(b'}')?;
            items.extend(rest);
        } else if !self.eat(b'}') {
            return Err(self.err("expected ',' or '}' in set"));
        }
        Ok(Value::Set(items))
    }

    fn number(&mut self) -> Result<Value, ParseError> {
        let start = self.i;
        let rest = &self.s[self.i..];
        if rest.len() > 1 && rest[0] == b'0' && matches!(rest[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B') {
            let radix = match rest[1] {
                b'x' | b'X' => 16,
                b'o' | b'O' => 8,
                _ => 2,
            };
            self.i += 2;
            let ds = self.i;
            while matches!(self.peek(), Some(c) if c.is_ascii_hexdigit() || c == b'_') {
                self.i += 1;
            }
            let digits: String = self.src[ds..self.i].chars().filter(|c| *c != '_').collect();
            return i64::from_str_radix(&digits, radix)
                .map(Value::Int)
                .map_err(|_| ParseError { pos: start, msg: "invalid integer".into() });
        }
        let mut is_float = false;
        while let Some(c) = self.peek() {
            match c {
                b'0'..=b'9' | b'_' => self.i += 1,
                b'.' => {
                    is_float = true;
                    self.i += 1;
                }
                b'e' | b'E' => {
                    is_float = true;
                    self.i += 1;
                    if matches!(self.peek(), Some(b'+' | b'-')) {
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
        if matches!(self.peek(), Some(b'j' | b'J')) {
            return Err(self.err("complex numbers are not supported"));
        }
        let text: String = self.src[start..self.i].chars().filter(|c| *c != '_').collect();
        if is_float {
            text.parse::<f64>()
                .map(Value::Float)
                .map_err(|_| ParseError { pos: start, msg: format!("invalid float '{text}'") })
        } else {
            match text.parse::<i64>() {
                Ok(i) => Ok(Value::Int(i)),
                Err(_) if text.bytes().all(|b| b.is_ascii_digit()) => {
                    Ok(Value::BigInt(text.trim_start_matches('0').to_owned()))
                }
                Err(_) => Err(ParseError { pos: start, msg: format!("invalid integer '{text}'") }),
            }
        }
    }

    /// One or more adjacent string literals (implicit concatenation).
    fn strings(&mut self) -> Result<Value, ParseError> {
        let mut text = String::new();
        let mut bytes: Vec<u8> = Vec::new();
        let mut kind: Option<bool> = None; // Some(true) = bytes
        loop {
            self.skip_ws();
            let start = self.i;
            let mut raw = false;
            let mut is_bytes = false;
            while let Some(c) = self.peek() {
                match c {
                    b'r' | b'R' => raw = true,
                    b'b' | b'B' => is_bytes = true,
                    b'u' | b'U' => {}
                    _ => break,
                }
                self.i += 1;
            }
            let q = match self.peek() {
                Some(q @ (b'\'' | b'"')) => q,
                _ => {
                    self.i = start;
                    break;
                }
            };
            if let Some(k) = kind {
                if k != is_bytes {
                    return Err(self.err("cannot mix bytes and str literals"));
                }
            }
            kind = Some(is_bytes);
            let triple = self.s.get(self.i..self.i + 3) == Some(&[q, q, q][..]);
            self.i += if triple { 3 } else { 1 };
            let s = self.string_body(q, triple, raw)?;
            if is_bytes {
                bytes.extend(s.chars().map(|c| c as u32 as u8));
            } else {
                text.push_str(&s);
            }
        }
        match kind {
            Some(true) => Ok(Value::Bytes(bytes)),
            Some(false) => Ok(Value::Str(text)),
            None => Err(self.err("expected string")),
        }
    }

    fn string_body(&mut self, q: u8, triple: bool, raw: bool) -> Result<String, ParseError> {
        let mut out = String::new();
        loop {
            let rest = &self.src[self.i..];
            let c = rest.chars().next().ok_or_else(|| self.err("unterminated string"))?;
            if c as u32 == q as u32 {
                if !triple {
                    self.i += 1;
                    return Ok(out);
                }
                if rest.as_bytes().starts_with(&[q, q, q]) {
                    self.i += 3;
                    return Ok(out);
                }
            }
            if c == '\n' && !triple {
                return Err(self.err("newline in string"));
            }
            if c == '\\' {
                let next = rest[1..].chars().next().ok_or_else(|| self.err("unterminated escape"))?;
                if raw {
                    out.push('\\');
                    out.push(next);
                    self.i += 1 + next.len_utf8();
                    continue;
                }
                self.i += 1 + next.len_utf8();
                match next {
                    '\n' => {}
                    '\\' => out.push('\\'),
                    '\'' => out.push('\''),
                    '"' => out.push('"'),
                    'a' => out.push('\x07'),
                    'b' => out.push('\x08'),
                    'f' => out.push('\x0c'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'v' => out.push('\x0b'),
                    'x' => out.push(self.hex_escape(2)?),
                    'u' => out.push(self.hex_escape(4)?),
                    'U' => out.push(self.hex_escape(8)?),
                    '0'..='7' => {
                        let mut v = next.to_digit(8).unwrap();
                        for _ in 0..2 {
                            match self.peek() {
                                Some(d @ b'0'..=b'7') => {
                                    v = v * 8 + (d - b'0') as u32;
                                    self.i += 1;
                                }
                                _ => break,
                            }
                        }
                        out.push(char::from_u32(v).ok_or_else(|| self.err("bad octal escape"))?);
                    }
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
                continue;
            }
            out.push(c);
            self.i += c.len_utf8();
        }
    }

    fn hex_escape(&mut self, n: usize) -> Result<char, ParseError> {
        let h = self.src.get(self.i..self.i + n).ok_or_else(|| self.err("short hex escape"))?;
        let v = u32::from_str_radix(h, 16).map_err(|_| self.err("bad hex escape"))?;
        self.i += n;
        char::from_u32(v).ok_or_else(|| self.err("invalid code point"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_match_python_repr() {
        for (f, s) in [
            (2000.0, "2000.0"),
            (1718.9999999999998, "1718.9999999999998"),
            (0.1, "0.1"),
            (1e-5, "1e-05"),
            (0.0001, "0.0001"),
            (1e16, "1e+16"),
            (1234567890123456.0, "1234567890123456.0"),
            (-2.5, "-2.5"),
            (1.5e300, "1.5e+300"),
            (-0.0, "-0.0"),
        ] {
            assert_eq!(float_repr(f), s, "repr of {f}");
        }
    }

    #[test]
    fn strings_match_python_repr() {
        assert_eq!(str_repr("abc"), "'abc'");
        assert_eq!(str_repr("it's"), "\"it's\"");
        assert_eq!(str_repr("a'b\"c"), "'a\\'b\"c'");
        assert_eq!(str_repr("x\ny\\"), "'x\\ny\\\\'");
        assert_eq!(str_repr("Grün °C"), "'Grün °C'");
        assert_eq!(str_repr("\x01\u{a0}"), "'\\x01\\xa0'");
    }

    #[test]
    fn round_trip() {
        let src = "{'a': [1, 2.5, -3], 'b': ('x',), 'c': {'d': None, 'e': True}, 'f': (), 'g': [[0.0], []]}";
        let v = parse(src).unwrap();
        assert_eq!(v.to_repr(), src);
    }

    #[test]
    fn parses_varied_syntax() {
        let v = parse("{\n 'a' : 'x' 'y',  # comment\n \"b\": -1e3, 'c': {1, 2}, 'd': b'\\x00', }").unwrap();
        assert_eq!(v.get("a"), Some(&Value::Str("xy".into())));
        assert_eq!(v.get("b"), Some(&Value::Float(-1000.0)));
        assert_eq!(v.get("c"), Some(&Value::Set(vec![Value::Int(1), Value::Int(2)])));
        assert_eq!(v.get("d"), Some(&Value::Bytes(vec![0])));
        assert!(parse("[1, 2").is_err());
        assert!(parse("__import__('os')").is_err());
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        for open in ["[", "(", "{1:", "-"] {
            let src = open.repeat(100_000);
            let err = parse(&src).unwrap_err();
            assert!(err.msg.contains("too deep"), "{open}: {err}");
        }
        let ok = format!("{}1{}", "[".repeat(MAX_DEPTH - 1), "]".repeat(MAX_DEPTH - 1));
        assert!(parse(&ok).is_ok());
    }

    #[test]
    fn sample_profile_round_trips() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog");
        let src = std::fs::read_to_string(path).unwrap();
        let v = parse(&src).unwrap();
        assert_eq!(v.to_repr(), src.trim_end());
        assert_eq!(v.get("title").and_then(Value::as_str), Some("Guji Shakiso"));
    }
}

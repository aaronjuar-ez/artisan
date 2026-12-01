//! Byte-level escaping used by Qt's INI writer and reader, and Qt's number
//! formatting for `QVariant` doubles.
//!
//! All rules were checked against PyQt6 (Qt 6.12) output. See `tests/fixtures`.

use std::fmt::Write as _;

/// Appends `\xHH` with lowercase hex and no zero padding, which is how Qt writes control bytes.
fn push_hex_escape(out: &mut Vec<u8>, b: u8) {
    out.extend_from_slice(format!("\\x{b:x}").as_bytes());
}

/// Which of Qt's three escaping rules applies. The rules differ only in how
/// DEL (0x7f) and bytes from 0x80 up are written (checked against Qt 6.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeMode {
    /// `QString` text. Bytes from 0x80 up are UTF-8 and go out unchanged, and so does DEL.
    Text,
    /// `QByteArray`. DEL and every byte from 0x80 up are hex escaped.
    Bytes,
    /// `@Variant` payloads. Bytes from 0x80 up are hex escaped, and DEL is written raw.
    Payload,
}

/// Escapes the bytes of a string or byte array the way Qt's INI writer does.
///
/// A hex escape makes the next hex-digit character ambiguous, so Qt escapes
/// that character too. The flag stays set while escaped hex digits follow.
pub fn escape_into(out: &mut Vec<u8>, input: &[u8], mode: EscapeMode) {
    let mut after_hex = false;
    for &b in input {
        if after_hex && b.is_ascii_hexdigit() {
            push_hex_escape(out, b);
            continue;
        }
        after_hex = false;
        match b {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'"' => out.extend_from_slice(b"\\\""),
            0x07 => out.extend_from_slice(b"\\a"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x09 => out.extend_from_slice(b"\\t"),
            0x0a => out.extend_from_slice(b"\\n"),
            0x0b => out.extend_from_slice(b"\\v"),
            0x0c => out.extend_from_slice(b"\\f"),
            0x0d => out.extend_from_slice(b"\\r"),
            0x00 => {
                out.extend_from_slice(b"\\0");
                after_hex = true;
            }
            0x01..=0x1f => {
                push_hex_escape(out, b);
                after_hex = true;
            }
            0x7f if mode == EscapeMode::Text => out.push(b),
            0x7f | 0x80..=0xff if mode != EscapeMode::Text => {
                push_hex_escape(out, b);
                after_hex = true;
            }
            _ => out.push(b),
        }
    }
}

/// Escapes a key or section name. Anything outside `[A-Za-z0-9._-]` becomes
/// `%XX` for code points up to U+00FF and `%UXXXX` (one per UTF-16 unit) above that.
pub fn escape_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for ch in key.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_') {
            out.push(ch);
        } else if (ch as u32) <= 0xff {
            let _ = write!(out, "%{:02X}", ch as u32);
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                let _ = write!(out, "%U{unit:04X}");
            }
        }
    }
    out
}

/// Reverses [`escape_key`]. Malformed `%` sequences are kept literally.
pub fn unescape_key(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut units: Vec<u16> = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '%' {
            let hex = |s: &[char]| -> Option<u16> {
                if s.iter().all(|h| h.is_ascii_hexdigit()) {
                    let text: String = s.iter().collect();
                    u16::from_str_radix(&text, 16).ok()
                } else {
                    None
                }
            };
            if chars.get(i + 1) == Some(&'U') {
                if let Some(unit) = chars.get(i + 2..i + 6).and_then(hex) {
                    units.push(unit);
                    i += 6;
                    continue;
                }
            }
            if let Some(byte) = chars.get(i + 1..i + 3).and_then(hex) {
                units.push(byte);
                i += 3;
                continue;
            }
        }
        let mut buf = [0u16; 2];
        units.extend_from_slice(c.encode_utf16(&mut buf));
        i += 1;
    }
    String::from_utf16_lossy(&units)
}

/// Unescapes a plain QString value. Non-ASCII text passes through, and `\xHH`
/// takes all following hex digits as one code point, as Qt does.
pub fn unescape_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(n) = chars.next() else { break };
        match n {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'a' => out.push('\u{7}'),
            'v' => out.push('\u{b}'),
            '0' => out.push('\0'),
            'x' => {
                let mut v: u32 = 0;
                while let Some(d) = chars.peek().and_then(|h| h.to_digit(16)) {
                    v = v.saturating_mul(16).saturating_add(d);
                    chars.next();
                }
                out.push(char::from_u32(v).unwrap_or('\u{FFFD}'));
            }
            other => out.push(other),
        }
    }
    out
}

/// Unescapes a byte array or `@Variant` payload. Each `\xHH` gives one byte, and
/// other characters contribute their UTF-8 bytes.
pub fn unescape_bytes(raw: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut buf = [0u8; 4];
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        let Some(n) = chars.next() else { break };
        match n {
            'n' => out.push(b'\n'),
            't' => out.push(b'\t'),
            'r' => out.push(b'\r'),
            'b' => out.push(0x08),
            'f' => out.push(0x0c),
            'a' => out.push(0x07),
            'v' => out.push(0x0b),
            '0' => out.push(0),
            'x' => {
                let mut v: u32 = 0;
                while let Some(d) = chars.peek().and_then(|h| h.to_digit(16)) {
                    v = v.saturating_mul(16).saturating_add(d);
                    chars.next();
                }
                out.push(v as u8);
            }
            other => out.extend_from_slice(other.encode_utf8(&mut buf).as_bytes()),
        }
    }
    out
}

/// Formats a double the way `QVariant::toString()` does: shortest round-trip
/// digits, in fixed or exponent form, whichever is shorter (fixed on a tie).
///
/// Examples: `100.0` gives `100`, `1e5` gives `1e+05`, `0.5` gives `0.5`, `-0.0` gives `0`.
pub fn double_to_text(v: f64) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if v == 0.0 {
        return "0".to_string();
    }
    let sci = format!("{:e}", v.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let n = digits.len() as i32;
    let fixed = if exp >= 0 {
        if n <= exp + 1 {
            let zeros = "0".repeat((exp + 1 - n) as usize);
            format!("{digits}{zeros}")
        } else {
            let split = (exp + 1) as usize;
            format!("{}.{}", &digits[..split], &digits[split..])
        }
    } else {
        let zeros = "0".repeat((-exp - 1) as usize);
        format!("0.{zeros}{digits}")
    };
    let mut expo = String::new();
    expo.push_str(&digits[..1]);
    if n > 1 {
        expo.push('.');
        expo.push_str(&digits[1..]);
    }
    let sign = if exp < 0 { '-' } else { '+' };
    let _ = write!(expo, "e{sign}{:02}", exp.abs());
    let body = if expo.len() < fixed.len() { expo } else { fixed };
    if v < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

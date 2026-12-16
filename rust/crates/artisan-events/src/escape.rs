//! Python `unicode_escape` codec used for profile strings.
//!
//! Artisan stores event descriptions, type names, slider units and palette
//! labels as `codecs.unicode_escape_encode(s)` output (`encodeLocal` in
//! `util.py`). [`encode_local`] and [`decode_local`] reproduce that codec.

use std::fmt::Write as _;

/// Failure to decode a `unicode_escape` string.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EscapeError {
    /// A `\x`, `\u` or `\U` escape is followed by too few hex digits.
    #[error("truncated \\{0} escape at byte {1}")]
    Truncated(char, usize),
    /// A `\x`, `\u` or `\U` escape does not name a Unicode scalar value.
    #[error("invalid \\{0} escape at byte {1}")]
    Invalid(char, usize),
    /// The string ends with a lone backslash.
    #[error("escape at end of string")]
    TrailingBackslash,
    /// Named escapes (`\N{...}`) need the Unicode name database and are not supported.
    #[error("named escapes are not supported")]
    NamedEscape,
}

/// Encodes text the way Python's `unicode_escape` codec does.
///
/// Printable ASCII is kept except for backslash, tab, newline and carriage
/// return, which become escapes. Everything else is written as `\xhh`,
/// `\uhhhh` or `\Uhhhhhhhh` with lower-case hex digits.
///
/// ```
/// use artisan_events::escape::encode_local;
/// assert_eq!(encode_local("a\\b\tü"), "a\\\\b\\t\\xfc");
/// ```
pub fn encode_local(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            ' '..='~' => out.push(c),
            _ => {
                let cp = c as u32;
                if cp < 0x100 {
                    let _ = write!(out, "\\x{cp:02x}");
                } else if cp < 0x1_0000 {
                    let _ = write!(out, "\\u{cp:04x}");
                } else {
                    let _ = write!(out, "\\U{cp:08x}");
                }
            }
        }
    }
    out
}

/// Decodes a `unicode_escape` string as Python's `codecs.unicode_escape_decode` does.
///
/// Unknown escapes such as `\d` are kept verbatim (backslash included), as
/// Python does. Named escapes are rejected with [`EscapeError::NamedEscape`].
///
/// ```
/// use artisan_events::escape::decode_local;
/// assert_eq!(decode_local("\\u00e4x").unwrap(), "äx");
/// ```
pub fn decode_local(s: &str) -> Result<String, EscapeError> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' {
            out.push(c);
            i += 1;
            continue;
        }
        let Some(&esc) = chars.get(i + 1) else {
            return Err(EscapeError::TrailingBackslash);
        };
        let simple = match esc {
            '\\' => Some('\\'),
            '\'' => Some('\''),
            '"' => Some('"'),
            'a' => Some('\u{07}'),
            'b' => Some('\u{08}'),
            'f' => Some('\u{0c}'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            'v' => Some('\u{0b}'),
            _ => None,
        };
        if let Some(ch) = simple {
            out.push(ch);
            i += 2;
            continue;
        }
        match esc {
            '\n' => i += 2, // line continuation: both characters vanish
            '0'..='7' => {
                let mut value: u32 = 0;
                let mut j = i + 1;
                while j < chars.len() && j < i + 4 && ('0'..='7').contains(&chars[j]) {
                    value = value * 8 + chars[j].to_digit(8).unwrap_or(0);
                    j += 1;
                }
                // every value up to 0o777 is a valid code point
                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
                i = j;
            }
            'x' => {
                let (ch, next) = hex_escape(&chars, i, 2, 'x')?;
                out.push(ch);
                i = next;
            }
            'u' => {
                let (ch, next) = hex_escape(&chars, i, 4, 'u')?;
                out.push(ch);
                i = next;
            }
            'U' => {
                let (ch, next) = hex_escape(&chars, i, 8, 'U')?;
                out.push(ch);
                i = next;
            }
            'N' => return Err(EscapeError::NamedEscape),
            other => {
                // unknown escape: Python keeps both characters
                out.push('\\');
                out.push(other);
                i += 2;
            }
        }
    }
    Ok(out)
}

/// Decodes like [`decode_local`], substituting `default` when decoding fails.
///
/// Mirrors `decodeLocalStrict` in `util.py`.
pub fn decode_local_or(s: &str, default: &str) -> String {
    decode_local(s).unwrap_or_else(|_| default.to_owned())
}

/// Parses the hex digits of a `\x`, `\u` or `\U` escape starting at `start` (the backslash).
fn hex_escape(
    chars: &[char],
    start: usize,
    digits: usize,
    kind: char,
) -> Result<(char, usize), EscapeError> {
    let first = start + 2;
    let end = first + digits;
    if end > chars.len() {
        return Err(EscapeError::Truncated(kind, start));
    }
    let mut value: u32 = 0;
    for &c in &chars[first..end] {
        let Some(d) = c.to_digit(16) else {
            return Err(EscapeError::Truncated(kind, start));
        };
        value = value * 16 + d;
    }
    char::from_u32(value)
        .map(|ch| (ch, end))
        .ok_or(EscapeError::Invalid(kind, start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_python() {
        assert_eq!(encode_local("Air"), "Air");
        assert_eq!(encode_local("a\\b"), "a\\\\b");
        assert_eq!(encode_local("tab\there\nnl\rcr"), "tab\\there\\nnl\\rcr");
        assert_eq!(encode_local("Ärger"), "\\xc4rger");
        assert_eq!(encode_local("\u{7f}\u{01}"), "\\x7f\\x01");
        assert_eq!(encode_local("\u{2013}"), "\\u2013");
        assert_eq!(encode_local("\u{1F525}"), "\\U0001f525");
    }

    #[test]
    fn decodes_escapes() {
        assert_eq!(decode_local("\\u00e4x").unwrap(), "äx");
        assert_eq!(decode_local("\\xe4").unwrap(), "ä");
        assert_eq!(decode_local("\\101A").unwrap(), "AA");
        assert_eq!(decode_local("\\\\").unwrap(), "\\");
        assert_eq!(
            decode_local("\\a\\b\\f\\v").unwrap(),
            "\u{07}\u{08}\u{0c}\u{0b}"
        );
        assert_eq!(decode_local("\\d").unwrap(), "\\d");
        assert_eq!(decode_local("\\U0001F525").unwrap(), "\u{1F525}");
    }

    #[test]
    fn rejects_malformed_escapes() {
        assert_eq!(decode_local("\\x4"), Err(EscapeError::Truncated('x', 0)));
        assert_eq!(decode_local("\\xzz"), Err(EscapeError::Truncated('x', 0)));
        assert_eq!(decode_local("abc\\"), Err(EscapeError::TrailingBackslash));
        assert_eq!(decode_local("\\N{DASH}"), Err(EscapeError::NamedEscape));
        assert_eq!(
            decode_local("\\UFFFFFFFF"),
            Err(EscapeError::Invalid('U', 0))
        );
        assert_eq!(decode_local_or("\\x4", "fallback"), "fallback");
    }

    #[test]
    fn round_trips_text() {
        for s in [
            "Air",
            "Ärger",
            "a\\b",
            "tab\t",
            "emoji \u{1F525}",
            "\u{7f}",
            "",
            "\u{10000}",
        ] {
            assert_eq!(decode_local(&encode_local(s)).unwrap(), s);
        }
    }
}

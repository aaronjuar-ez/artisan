//! Helpers that reproduce the Python behaviour the autosave filename depends on:
//! `repr(float)`, `'%.nf'` rounding, `divmod`, `str.strip`, `re` replacement templates
//! and the case-insensitive literal substitution used by `parseAutosaveprefix`.

/// `repr(x)` for a Python float. Shortest round-trip digits, with exponent form outside
/// `1e-4 <= |x| < 1e16`.
pub fn repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let sci = format!("{x:e}");
    let (mantissa, exp) = sci.split_once('e').expect("exponent form");
    let exp: i32 = exp.parse().expect("exponent");
    let neg = mantissa.starts_with('-');
    let digits: String = mantissa.trim_start_matches('-').chars().filter(|c| *c != '.').collect();
    let decpt = exp + 1;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if decpt > -4 && decpt <= 16 {
        if decpt <= 0 {
            out.push_str("0.");
            out.extend(std::iter::repeat('0').take((-decpt) as usize));
            out.push_str(&digits);
        } else if decpt as usize >= digits.len() {
            out.push_str(&digits);
            out.extend(std::iter::repeat('0').take(decpt as usize - digits.len()));
            out.push_str(".0");
        } else {
            let split = decpt as usize;
            out.push_str(&digits[..split]);
            out.push('.');
            out.push_str(&digits[split..]);
        }
    } else {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exp.abs()));
    }
    out
}

/// `format(x, '.{n}f')` for a Python float.
pub fn fixed(x: f64, n: usize) -> String {
    if x.is_nan() {
        "nan".into()
    } else if x.is_infinite() {
        if x > 0.0 { "inf" } else { "-inf" }.into()
    } else {
        format!("{x:.n$}")
    }
}

/// `float2float(f, n)` from artisanlib/util.py: `float('%.nf' % f)`, with NaN as 0.0.
pub fn float2float(f: f64, n: usize) -> f64 {
    if f.is_nan() {
        return 0.0;
    }
    fixed(f, n).parse().expect("finite or inf text")
}

/// `float2str` from util.py: `f'{n}'.rstrip('0').rstrip('.')`.
pub fn float2str(n: f64) -> String {
    let r = repr(n);
    r.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `str.isspace()` for one character.
fn isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.strip()` with no argument.
pub fn strip(s: &str) -> &str {
    s.trim_matches(isspace)
}

/// `drop_trailing_zero` from `parseAutosaveprefix`: strips trailing zeros and dots, but keeps
/// the original text when that leaves nothing (for example `"0"`).
pub fn drop_trailing_zero(s: &str) -> String {
    let s = strip(s);
    let r = s.trim_end_matches('0').trim_end_matches('.');
    if r.is_empty() {
        s.to_string()
    } else {
        r.to_string()
    }
}

/// `divmod(x, y)` for floats, as CPython computes it.
pub fn divmod(x: f64, y: f64) -> (f64, f64) {
    let mut modulus = x % y;
    let mut div = (x - modulus) / y;
    if modulus != 0.0 && (y < 0.0) != (modulus < 0.0) {
        modulus += y;
        div -= 1.0;
    }
    let floordiv = if div != 0.0 {
        let mut f = div.floor();
        if div - f > 0.5 {
            f += 1.0;
        }
        f
    } else {
        0.0_f64.copysign(x / y)
    };
    (floordiv, modulus)
}

/// Expands a `re` replacement template (no capture groups) for one match, the way
/// `re.sub` does. `matched` is what `\g<0>` gives. `Err` marks a template that `re` rejects,
/// which makes `re.sub` raise.
pub fn expand_template(tpl: &str, matched: &str) -> Result<String, ()> {
    let chars: Vec<char> = tpl.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '\\' {
            out.push(c);
            continue;
        }
        let e = *chars.get(i).ok_or(())?;
        i += 1;
        match e {
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'f' => out.push('\x0c'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\x0b'),
            '\\' => out.push('\\'),
            'g' => {
                if chars.get(i) != Some(&'<') {
                    return Err(());
                }
                let close = chars[i + 1..].iter().position(|&c| c == '>').ok_or(())?;
                let name: String = chars[i + 1..i + 1 + close].iter().collect();
                i += close + 2;
                let is_zero = !name.is_empty() && name.chars().all(|c| c.is_ascii_digit()) && name.parse::<u64>() == Ok(0);
                if !is_zero {
                    return Err(());
                }
                out.push_str(matched);
            }
            '0' => {
                let mut v = 0u32;
                let mut taken = 0;
                while taken < 2 && i < chars.len() && ('0'..='7').contains(&chars[i]) {
                    v = v * 8 + chars[i].to_digit(8).expect("octal");
                    i += 1;
                    taken += 1;
                }
                out.push(char::from_u32(v & 0xff).expect("below 256"));
            }
            '1'..='9' => {
                let is_oct = |c: Option<&char>| matches!(c, Some('0'..='7'));
                if ('0'..='7').contains(&e) && is_oct(chars.get(i)) && is_oct(chars.get(i + 1)) {
                    let v = e.to_digit(8).expect("octal") * 64
                        + chars[i].to_digit(8).expect("octal") * 8
                        + chars[i + 1].to_digit(8).expect("octal");
                    if v > 0o377 {
                        return Err(());
                    }
                    i += 2;
                    out.push(char::from_u32(v).expect("below 256"));
                } else {
                    // A group reference, and the pattern has no groups.
                    return Err(());
                }
            }
            _ if e.is_ascii_alphabetic() => return Err(()),
            _ => {
                out.push('\\');
                out.push(e);
            }
        }
    }
    Ok(out)
}

/// `re.sub(r"<d>([^<d>]+)<d>", r"\1" or "", text)` for a one-character delimiter.
pub fn strip_quoted(text: &str, delim: char, keep: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == delim {
            if let Some(off) = chars[i + 1..].iter().position(|&c| c == delim) {
                let j = i + 1 + off;
                if j > i + 1 {
                    if keep {
                        out.extend(&chars[i + 1..j]);
                    }
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `re.sub` with the literal pattern `~name` (`re.IGNORECASE`, ASCII letters only).
/// `replace` gets the matched text and returns its replacement, or `Err` to stop.
pub fn replace_field(text: &str, name: &str, replace: impl Fn(&str) -> Result<String, ()>) -> Result<String, ()> {
    let src: Vec<char> = text.chars().collect();
    let pat: Vec<char> = std::iter::once('~').chain(name.chars()).collect();
    let mut out = String::new();
    let mut i = 0;
    while i < src.len() {
        let hit = i + pat.len() <= src.len()
            && src[i..i + pat.len()].iter().zip(&pat).all(|(a, b)| a.eq_ignore_ascii_case(b));
        if hit {
            let matched: String = src[i..i + pat.len()].iter().collect();
            out.push_str(&replace(&matched)?);
            i += pat.len();
        } else {
            out.push(src[i]);
            i += 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repr_matches_python_float_repr() {
        assert_eq!(repr(1e16), "1e+16");
        assert_eq!(repr(1.5e15), "1500000000000000.0");
        assert_eq!(repr(0.0001), "0.0001");
        assert_eq!(repr(1e-5), "1e-05");
        assert_eq!(repr(100.0), "100.0");
        assert_eq!(repr(-0.0), "-0.0");
        assert_eq!(repr(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(repr(1718.9999999999998), "1718.9999999999998");
    }

    #[test]
    fn drop_and_float2str_strip_zeros_like_python() {
        assert_eq!(drop_trailing_zero("100.0"), "100");
        assert_eq!(drop_trailing_zero("0"), "0");
        assert_eq!(drop_trailing_zero("-0.0"), "-0");
        assert_eq!(float2str(0.0), "0");
        assert_eq!(float2str(10.0), "10");
    }

    #[test]
    fn divmod_follows_cpython_for_negatives() {
        assert_eq!(divmod(-5.0, 60.0), (-1.0, 55.0));
        assert_eq!(divmod(518.0, 60.0), (8.0, 38.0));
    }

    #[test]
    fn templates_follow_re_rules() {
        assert_eq!(expand_template("a\\\\b", ""), Ok("a\\b".to_string()));
        assert_eq!(expand_template("\\012", ""), Ok("\n".to_string()));
        assert_eq!(expand_template("\\g<0>!", "M"), Ok("M!".to_string()));
        assert_eq!(expand_template("x\\.y", ""), Ok("x\\.y".to_string()));
        assert!(expand_template("a\\d", "").is_err());
        assert!(expand_template("a\\1", "").is_err());
        assert!(expand_template("trailing\\", "").is_err());
    }

    #[test]
    fn quoted_sections_need_one_or_more_characters() {
        assert_eq!(strip_quoted("'a'b", '\'', true), "ab");
        assert_eq!(strip_quoted("'a'b", '\'', false), "b");
        assert_eq!(strip_quoted("''x'", '\'', true), "'x");
        assert_eq!(strip_quoted("'open", '\'', true), "'open");
    }
}

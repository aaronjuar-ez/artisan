//! Input rules of the target fields, as the dialog's Qt validators enforce them.
//!
//! The Python validators are `QRegularExpression`s that must match the whole
//! text to be accepted. Each `is_valid_*` function is a hand-written equivalent
//! of the corresponding pattern under full-match semantics.

/// Time target field (`regextime`): empty, or an optional `-`, one to three
/// digits, a separator `:`, `,` or `h`, then minutes-and-seconds `[0-5][0-9]`.
///
/// ```
/// use artisan_transposer::is_valid_time_input;
/// assert!(is_valid_time_input("03:45"));
/// assert!(is_valid_time_input("-1h30"));
/// assert!(!is_valid_time_input("3:60"));
/// ```
pub fn is_valid_time_input(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    let b = text.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'-'));
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() && i - digits_start < 3 {
        i += 1;
    }
    if i == digits_start || i >= b.len() || !matches!(b[i], b':' | b',' | b'h') {
        return false;
    }
    let rest = &b[i + 1..];
    rest.len() == 2 && (b'0'..=b'5').contains(&rest[0]) && rest[1].is_ascii_digit()
}

/// Temperature target field (`regextemp`): empty, or up to three digits with an
/// optional `.` and one decimal digit.
pub fn is_valid_temp_input(text: &str) -> bool {
    is_decimal(text, 3)
}

/// Phase percentage target field (`regexpercent`): empty, or up to two digits
/// with an optional `.` and one decimal digit.
pub fn is_valid_percent_input(text: &str) -> bool {
    is_decimal(text, 2)
}

fn is_decimal(text: &str, max_int_digits: usize) -> bool {
    if text.is_empty() {
        return true;
    }
    let (int_part, frac) = match text.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (text, None),
    };
    let int_ok = int_part.len() <= max_int_digits && int_part.bytes().all(|c| c.is_ascii_digit());
    let frac_ok = match frac {
        None => true,
        Some(f) => f.len() == 1 && f.as_bytes()[0].is_ascii_digit(),
    };
    int_ok && frac_ok
}

/// `MyQRegularExpressionValidator.fixup` for time fields: completes partial
/// input so `12` becomes `12:00`, `12:` becomes `12:00` and `12:3` becomes `12:30`.
///
/// Only `:` counts as a separator here, as in the Python code.
///
/// ```
/// use artisan_transposer::fixup_time_input;
/// assert_eq!(fixup_time_input("12"), "12:00");
/// assert_eq!(fixup_time_input("12:3"), "12:30");
/// ```
pub fn fixup_time_input(text: &str) -> String {
    let Some(colon) = text.find(':') else {
        return format!("{text}:00");
    };
    if text.ends_with(':') {
        return format!("{text}00");
    }
    if text[colon + 1..].chars().count() == 1 {
        return format!("{text}0");
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_rule() {
        for ok in ["", "0:00", "12:59", "-1:05", "123:05", "1h30", "1,30"] {
            assert!(is_valid_time_input(ok), "{ok}");
        }
        for bad in ["1234:00", "12:60", "12:6", "12", ":30", "-:30", "1:30:00", "a:00", "12:5x", " 1:30"] {
            assert!(!is_valid_time_input(bad), "{bad}");
        }
    }

    #[test]
    fn decimal_rules() {
        assert!(is_valid_temp_input("") && is_valid_temp_input("999.9") && is_valid_temp_input(".5"));
        assert!(!is_valid_temp_input("1234") && !is_valid_temp_input("5.") && !is_valid_temp_input("."));
        assert!(is_valid_percent_input("99.9") && !is_valid_percent_input("100"));
    }

    #[test]
    fn fixup_rules() {
        assert_eq!(fixup_time_input("12:"), "12:00");
        assert_eq!(fixup_time_input("12:0"), "12:00");
        assert_eq!(fixup_time_input("12:34"), "12:34");
    }
}

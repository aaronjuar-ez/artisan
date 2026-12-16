//! Number and time formatting for readouts and axes. Pure functions, no egui.

/// Placeholder shown for a value that is missing or not finite.
pub const EMPTY: &str = "\u{2014}";

/// Degree unit for the profile's temperature mode (`'C'` or `'F'`).
pub fn temp_unit(mode: char) -> &'static str {
    if mode == 'F' {
        "\u{00b0}F"
    } else {
        "\u{00b0}C"
    }
}

/// Formats seconds as `mm:ss`, with a leading `-` for times before CHARGE.
/// Sub-second values round to the nearest second; a zero result never has a sign.
pub fn format_mmss(seconds: f64) -> String {
    if !seconds.is_finite() {
        return EMPTY.to_owned();
    }
    let total = seconds.abs().round() as u64;
    let (m, s) = (total / 60, total % 60);
    let sign = if seconds < 0.0 && total > 0 { "-" } else { "" };
    format!("{sign}{m:02}:{s:02}")
}

/// Formats an optional reading with a fixed number of decimals.
pub fn reading(value: Option<f64>, decimals: usize) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{v:.decimals$}"),
        _ => EMPTY.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmss_basic() {
        assert_eq!(format_mmss(0.0), "00:00");
        assert_eq!(format_mmss(65.4), "01:05");
        assert_eq!(format_mmss(65.6), "01:06");
        assert_eq!(format_mmss(3599.6), "60:00");
    }

    #[test]
    fn mmss_negative_and_zero_sign() {
        assert_eq!(format_mmss(-12.0), "-00:12");
        assert_eq!(format_mmss(-0.2), "00:00");
    }

    #[test]
    fn mmss_non_finite() {
        assert_eq!(format_mmss(f64::NAN), EMPTY);
    }

    #[test]
    fn reading_formats_and_handles_missing() {
        assert_eq!(reading(Some(213.456), 1), "213.5");
        assert_eq!(reading(Some(7.0), 0), "7");
        assert_eq!(reading(None, 1), EMPTY);
        assert_eq!(reading(Some(f64::NAN), 1), EMPTY);
    }

    #[test]
    fn units() {
        assert_eq!(temp_unit('C'), "\u{00b0}C");
        assert_eq!(temp_unit('F'), "\u{00b0}F");
    }
}

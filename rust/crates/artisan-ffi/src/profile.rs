//! Loading, exporting and summarizing profiles. A thin mapping from
//! `artisan-profile` types to the FFI records.
use crate::{ArtisanError, EventKind, FileFormat, ProfileSummary, TempUnit};
use artisan_profile::{Profile, RoastEvent};

pub(crate) fn to_core_event(kind: EventKind) -> RoastEvent {
    match kind {
        EventKind::Charge => RoastEvent::Charge,
        EventKind::DryEnd => RoastEvent::DryEnd,
        EventKind::FcStart => RoastEvent::FcStart,
        EventKind::FcEnd => RoastEvent::FcEnd,
        EventKind::ScStart => RoastEvent::ScStart,
        EventKind::ScEnd => RoastEvent::ScEnd,
        EventKind::Drop => RoastEvent::Drop,
        EventKind::Cool => RoastEvent::Cool,
    }
}

pub(crate) fn from_core_event(ev: RoastEvent) -> EventKind {
    match ev {
        RoastEvent::Charge => EventKind::Charge,
        RoastEvent::DryEnd => EventKind::DryEnd,
        RoastEvent::FcStart => EventKind::FcStart,
        RoastEvent::FcEnd => EventKind::FcEnd,
        RoastEvent::ScStart => EventKind::ScStart,
        RoastEvent::ScEnd => EventKind::ScEnd,
        RoastEvent::Drop => EventKind::Drop,
        RoastEvent::Cool => EventKind::Cool,
    }
}

/// Artisan writes -1 for "no reading". Such values and non-finite ones are missing (NaN).
pub(crate) fn clean_reading(v: f64) -> f64 {
    if v.is_finite() && v > -1.0 {
        v
    } else {
        f64::NAN
    }
}

/// Temperature unit of a profile's own readings.
pub(crate) fn unit_of(p: &Profile) -> TempUnit {
    if p.mode() == 'F' {
        TempUnit::Fahrenheit
    } else {
        TempUnit::Celsius
    }
}

const EXTENSIONS: [(&str, FileFormat); 3] = [
    ("alog", FileFormat::Alog),
    ("json", FileFormat::Json),
    ("csv", FileFormat::Csv),
];

pub(crate) fn detect_format(file_name: &str, data: &[u8]) -> Option<FileFormat> {
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if let Some(ext) = ext {
        if let Some((_, format)) = EXTENSIONS.iter().find(|(e, _)| *e == ext) {
            return Some(*format);
        }
    }
    sniff(data)
}

/// Content-based detection for files without a known extension.
fn sniff(data: &[u8]) -> Option<FileFormat> {
    let text = String::from_utf8_lossy(strip_bom(data));
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') {
        // Artisan's JSON export parses as JSON; the .alog format is a Python dict literal.
        return Some(if serde_json::from_str::<serde_json::Value>(&text).is_ok() {
            FileFormat::Json
        } else {
            FileFormat::Alog
        });
    }
    let is_csv_header = text.lines().take(3).any(|l| l.split('\t').any(|f| f.trim() == "Time1"));
    if trimmed.starts_with("Date:") || is_csv_header {
        return Some(FileFormat::Csv);
    }
    None
}

fn strip_bom(data: &[u8]) -> &[u8] {
    data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data)
}

fn parse_err(e: impl std::fmt::Display) -> ArtisanError {
    ArtisanError::Parse { message: e.to_string() }
}

pub(crate) fn from_bytes(data: &[u8], format: FileFormat) -> Result<Profile, ArtisanError> {
    let text = std::str::from_utf8(strip_bom(data))
        .map_err(|e| ArtisanError::Parse { message: format!("not UTF-8: {e}") })?;
    match format {
        FileFormat::Alog => Profile::from_alog_str(text).map_err(parse_err),
        FileFormat::Json => Profile::from_json_str(text).map_err(parse_err),
        FileFormat::Csv => crate::csv::parse(text),
    }
}

pub(crate) fn export(p: &Profile, format: FileFormat) -> Result<Vec<u8>, ArtisanError> {
    match format {
        FileFormat::Alog => Ok(p.to_alog_string().into_bytes()),
        FileFormat::Json => Ok(p.to_json_string().into_bytes()),
        FileFormat::Csv => crate::csv::export(p),
    }
}

pub(crate) fn summary(p: &Profile) -> ProfileSummary {
    let timex = p.timex();
    let charge = p.event_index(RoastEvent::Charge);
    let drop = p.event_index(RoastEvent::Drop);
    let duration_s = match (charge, drop, timex.first(), timex.last()) {
        (Some(c), Some(d), _, _) => timex[d] - timex[c],
        (_, _, Some(first), Some(last)) => last - first,
        _ => f64::NAN,
    };
    // `computed()` converts weights to grams and reports 0 for unset values.
    let computed = p.computed();
    let positive = |v: Option<f64>| v.filter(|x| *x > 0.0).unwrap_or(f64::NAN);
    ProfileSummary {
        title: p.title().to_string(),
        roast_date: roast_date(p),
        unit: unit_of(p),
        duration_s,
        sample_count: timex.len() as u32,
        beans: p.str_field("beans").unwrap_or("").to_string(),
        weight_in_g: positive(computed.weight_in),
        weight_out_g: positive(computed.weight_out),
        drop_bt: drop.map_or(f64::NAN, |d| clean_reading(p.temp2().get(d).copied().unwrap_or(f64::NAN))),
        roaster: p.str_field("roastertype").unwrap_or("").to_string(),
    }
}

/// Local date-time of the roast as ISO 8601 without an offset. Artisan's
/// `roasttzoffset` is the standard-time offset and does not follow daylight saving,
/// so it is not used. Returns "" when the date is unknown.
/// ISO 8601 roast date-time.
///
/// - `.alog`/JSON from Artisan (and our recorder) carry `roastisodate` plus a true
///   UTC `roastepoch`: the epoch gives the exact instant, returned with a `Z`.
/// - Without `roastisodate` (Artisan CSV), `roastepoch` holds the local wall time
///   encoded as if it were UTC, so it is returned without a zone.
/// - Otherwise `roastisodate[Thh:mm:ss]` without a zone, or "".
pub(crate) fn roast_date(p: &Profile) -> String {
    let nonempty = |k: &str| p.str_field(k).map(str::trim).filter(|s| !s.is_empty());
    let epoch = p.get("roastepoch").and_then(artisan_pyliteral::Value::as_i64).filter(|&e| e > 0);
    let iso = nonempty("roastisodate");
    match (iso, epoch) {
        (Some(_), Some(e)) => format!("{}Z", epoch_to_iso(e)),
        (Some(date), None) => match nonempty("roasttime") {
            Some(time) => format!("{date}T{time}"),
            None => date.to_string(),
        },
        (None, Some(e)) => epoch_to_iso(e),
        (None, None) => String::new(),
    }
}

/// "YYYY-MM-DDThh:mm:ss" of a Unix timestamp read as UTC.
fn epoch_to_iso(epoch: i64) -> String {
    let (y, m, d) = crate::recorder::civil_from_days(epoch.div_euclid(86_400));
    let secs = epoch.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roast_date_prefers_true_epoch_and_keeps_csv_wall_time() {
        let alog = Profile::from_alog_str(
            "{'roastisodate': '2025-05-30', 'roasttime': '17:32:08', 'roastepoch': 1748619128}",
        )
        .unwrap();
        assert_eq!(roast_date(&alog), "2025-05-30T15:32:08Z");
        let csv_like = Profile::from_alog_str("{'roastdate': 'Fri May 30 2025', 'roastepoch': 1748626320}").unwrap();
        assert_eq!(roast_date(&csv_like), "2025-05-30T17:32:00");
        let date_only = Profile::from_alog_str("{'roastisodate': '2025-05-30'}").unwrap();
        assert_eq!(roast_date(&date_only), "2025-05-30");
        assert_eq!(roast_date(&Profile::default()), "");
    }

    #[test]
    fn detects_by_extension_and_content() {
        assert_eq!(detect_format("Roast.ALOG", b""), Some(FileFormat::Alog));
        assert_eq!(detect_format("x.json", b""), Some(FileFormat::Json));
        assert_eq!(detect_format("x.csv", b""), Some(FileFormat::Csv));
        assert_eq!(detect_format("x", b"{\"a\": 1}"), Some(FileFormat::Json));
        assert_eq!(detect_format("x", b"{'a': 1}"), Some(FileFormat::Alog));
        assert_eq!(detect_format("x", b"Date:30.05.2025\tUnit:C\n"), Some(FileFormat::Csv));
        assert_eq!(detect_format("x", b"\xEF\xBB\xBFTime1\tTime2\tET\tBT\n"), Some(FileFormat::Csv));
        assert_eq!(detect_format("x", b"hello"), None);
    }

    #[test]
    fn strips_bom_before_decoding() {
        let mut data = vec![0xEF, 0xBB, 0xBF];
        data.extend_from_slice(b"{'title': 'T'}");
        let p = from_bytes(&data, FileFormat::Alog).unwrap();
        assert_eq!(p.title(), "T");
    }

    #[test]
    fn missing_readings_are_nan() {
        assert!(clean_reading(-1.0).is_nan());
        assert!(clean_reading(f64::NAN).is_nan());
        assert_eq!(clean_reading(200.0), 200.0);
    }
}

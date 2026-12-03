//! Data flow of the three tool screens, without any widgets: what the comparator starts with,
//! which header fields an edit in Roast Properties changed, and how the designer starts.

use artisan_comparator::CompareSettings;
use artisan_designer::{Designer, DesignerOptions};
use artisan_profile::Profile;
use artisan_pyliteral::Value;
use artisan_transposer::RoastStamp;
use chrono::{DateTime, Offset, TimeZone};

/// Artisan's rate-of-rise limits (`qmc` RoR limit on, -10 to 45 degrees per minute). Without
/// them the first samples of a roast produce spikes of several hundred degrees per minute that
/// flatten the RoR band of the comparison.
pub fn compare_settings() -> CompareSettings {
    CompareSettings {
        ror_limit_flag: true,
        ror_limit_m: -10.0,
        ror_limit: 45.0,
        ..CompareSettings::default()
    }
}

/// The keys whose value differs between the profile a dialog opened with and the one it
/// returned. Keys that exist only in `base` are not reported: the dialog never removes keys.
pub fn changed_fields(base: &Profile, updated: &Profile) -> Vec<(String, Value)> {
    updated
        .data
        .iter()
        .filter(|(key, value)| base.get(key) != Some(value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// The designer for a new profile with no source: Artisan's default curves in the given mode.
pub fn default_designer(fahrenheit: bool) -> Result<Designer, String> {
    let mode = if fahrenheit { 'F' } else { 'C' };
    Designer::new_default(mode, false, false, DesignerOptions::default()).map_err(|e| e.to_string())
}

/// The roast identity a transposition writes, stamped with `now` as Artisan stamps a roast:
/// the epoch, the local offset (positive west of UTC, as Python's `time.timezone`) and the date
/// and time texts.
pub fn transpose_stamp<Tz: TimeZone>(now: DateTime<Tz>) -> RoastStamp
where
    Tz::Offset: std::fmt::Display,
{
    RoastStamp {
        epoch: now.timestamp(),
        tz_offset: -i64::from(now.offset().fix().local_minus_utc()),
        roastdate: now.format("%a %b %d %Y").to_string(),
        roastisodate: now.format("%Y-%m-%d").to_string(),
        roasttime: now.format("%H:%M:%S").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile_with(title: &str, weight_in: f64) -> Profile {
        let mut p = Profile::default();
        p.set("title", Value::Str(title.into()));
        p.set("weight", Value::List(vec![Value::Float(weight_in), Value::Float(500.0), Value::Str("g".into())]));
        p.set("beans", Value::Str("Ethiopia".into()));
        p
    }

    #[test]
    fn compare_settings_turn_the_ror_limits_on() {
        let s = compare_settings();
        assert!(s.ror_limit_flag);
        assert_eq!((s.ror_limit_m, s.ror_limit), (-10.0, 45.0));
    }

    #[test]
    fn changed_fields_lists_only_edits() {
        let base = profile_with("Old", 400.0);
        let updated = profile_with("New", 400.0);
        assert_eq!(changed_fields(&base, &updated), vec![("title".to_owned(), Value::Str("New".into()))]);
        assert!(changed_fields(&base, &base).is_empty());
    }

    #[test]
    fn default_designer_follows_the_unit() {
        assert!(default_designer(false).is_ok());
        assert_eq!(default_designer(true).unwrap().mode, 'F');
    }

    #[test]
    fn transpose_stamp_writes_the_local_roast_identity() {
        let now = DateTime::parse_from_rfc3339("2025-05-30T17:32:08+02:00").unwrap();
        let stamp = transpose_stamp(now);
        assert_eq!(stamp.epoch, now.timestamp());
        assert_eq!(stamp.tz_offset, -7200);
        assert_eq!(stamp.roastdate, "Fri May 30 2025");
        assert_eq!(stamp.roastisodate, "2025-05-30");
        assert_eq!(stamp.roasttime, "17:32:08");
    }
}

//! Autosave wiring: maps the recorded roast onto the inputs of `artisan-autosave`.
//!
//! Python saves the roast when OFF is pressed after CHARGE and DROP are set
//! (`OffRecorder` -> `automaticsave`). `app.rs` calls [`settings`], [`has_charge_and_drop`],
//! [`state`] and [`now`], then writes the `.alog` for the events it gets back.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use artisan_autosave::{AutosaveSettings, RoastDate, RoastState};
use artisan_profile::{ComputedInfo, Profile};
use artisan_pyliteral::Value;

use crate::prefs::Prefs;

/// The autosave settings from the preferences. The image export and the extra folder are not
/// in the GUI yet, so they stay at Python's defaults.
pub fn settings(prefs: &Prefs) -> AutosaveSettings {
    AutosaveSettings {
        enabled: prefs.autosave,
        path: prefs.autosave_path.trim().to_owned(),
        also_path: String::new(),
        prefix: String::new(),
        add_to_recent: true,
        image: false,
        image_format: "PDF".into(),
    }
}

/// Python autosaves on OFF only when CHARGE and DROP are both set.
pub fn has_charge_and_drop(profile: &Profile) -> bool {
    let ti = profile.timeindex();
    ti[0] != -1 && ti[6] != 0
}

/// The current time as a calendar date. UTC: the conversion to local time is not done.
pub fn now() -> RoastDate {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    let tod = secs.rem_euclid(86_400);
    RoastDate {
        year: year as i32,
        month,
        day,
        hour: (tod / 3600) as u32,
        minute: (tod % 3600 / 60) as u32,
        second: (tod % 60) as u32,
    }
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The state the filename reads, from a recorded profile. Values the profile does not hold
/// stay at their defaults (see the notes in `rust/PORTING_NOTES.md`).
pub fn state(profile: &Profile, now: RoastDate) -> RoastState {
    let text = |key: &str| profile.str_field(key).unwrap_or("").to_owned();
    let number = |key: &str| profile.f64_field(key).unwrap_or(0.0);
    let defaults = RoastState::default();
    RoastState {
        title: profile.title().to_owned(),
        roast_date: roast_date(profile).unwrap_or(now),
        now,
        beans: text("beans"),
        roasting_notes: text("roastingnotes"),
        cupping_notes: text("cuppingnotes"),
        operator: text("operator"),
        organization: text("organization"),
        roaster_type: text("roastertype"),
        roaster_size: number("roastersize"),
        drum_speed: text("drumspeed"),
        mode: profile.mode().to_string(),
        weight: measure(profile, "weight").unwrap_or(defaults.weight),
        volume: measure(profile, "volume").unwrap_or(defaults.volume),
        density: density(profile, "density").unwrap_or(defaults.density),
        density_roasted: density(profile, "density_roasted").unwrap_or(defaults.density_roasted),
        moisture_greens: number("moisture_greens"),
        moisture_roasted: number("moisture_roasted"),
        roasted_defects_weight: number("defects_weight"),
        greens_temp: number("greens_temp"),
        beansize_min: int(profile, "beansize_min"),
        beansize_max: int(profile, "beansize_max"),
        whole_color: number("whole_color"),
        ground_color: number("ground_color"),
        color_system: text("color_system"),
        // Artisan's default; the GUI has no setting for it yet.
        lcd_decimal_places: true,
        roast_batch_prefix: text("roastbatchprefix"),
        roast_batch_nr: int(profile, "roastbatchnr"),
        roast_batch_pos: int(profile, "roastbatchpos").max(1),
        computed: computed(&profile.computed()),
        ..defaults
    }
}

/// `roastisodate` and `roasttime` from the profile, the roast's local date and time.
fn roast_date(profile: &Profile) -> Option<RoastDate> {
    let date = profile.str_field("roastisodate")?;
    let mut parts = date.split('-').map(|p| p.parse::<u32>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let (mut hour, mut minute, mut second) = (0, 0, 0);
    if let Some(time) = profile.str_field("roasttime") {
        let mut t = time.split(':').map(|p| p.parse::<u32>().ok());
        hour = t.next().flatten().unwrap_or(0);
        minute = t.next().flatten().unwrap_or(0);
        second = t.next().flatten().unwrap_or(0);
    }
    Some(RoastDate { year: year as i32, month, day, hour, minute, second })
}

/// A `(value, value, unit)` triple, such as `weight`.
fn measure(profile: &Profile, key: &str) -> Option<(f64, f64, String)> {
    let seq = profile.get(key)?.as_seq()?;
    Some((seq.first()?.as_f64()?, seq.get(1)?.as_f64()?, seq.get(2)?.as_str()?.to_owned()))
}

/// A `(value, unit, value, unit)` quadruple, such as `density`.
fn density(profile: &Profile, key: &str) -> Option<(f64, String, f64, String)> {
    let seq = profile.get(key)?.as_seq()?;
    Some((
        seq.first()?.as_f64()?,
        seq.get(1)?.as_str()?.to_owned(),
        seq.get(2)?.as_f64()?,
        seq.get(3)?.as_str()?.to_owned(),
    ))
}

/// An integer field, which Artisan sometimes stores as a string.
fn int(profile: &Profile, key: &str) -> i64 {
    profile
        .get(key)
        .and_then(|v: &Value| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok()))
        .unwrap_or(0)
}

/// The computed values the filename reads, under Python's names.
fn computed(info: &ComputedInfo) -> BTreeMap<String, f64> {
    let pairs = [
        ("CHARGE_ET", info.charge_et),
        ("CHARGE_BT", info.charge_bt),
        ("FCs_time", info.fcs_time),
        ("FCs_ET", info.fcs_et),
        ("FCs_BT", info.fcs_bt),
        ("DROP_time", info.drop_time),
        ("DROP_ET", info.drop_et),
        ("DROP_BT", info.drop_bt),
        ("dry_phase_delta_temp", info.dry_phase_delta_temp),
        ("mid_phase_delta_temp", info.mid_phase_delta_temp),
        ("finish_phase_delta_temp", info.finish_phase_delta_temp),
    ];
    let mut out: BTreeMap<String, f64> =
        pairs.into_iter().filter_map(|(k, v)| v.map(|v| (k.to_owned(), v))).collect();
    if let Some(auc) = info.auc {
        out.insert("AUC".into(), auc as f64);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_238), (2025, 5, 30));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }

    #[test]
    fn autosave_is_off_without_a_profile_or_charge_and_drop() {
        let prefs = Prefs { autosave: true, autosave_path: " /roasts ".into(), ..Prefs::default() };
        let s = settings(&prefs);
        assert!(s.enabled);
        assert_eq!(s.path, "/roasts");
        assert!(!has_charge_and_drop(&Profile::default()));
    }
}

//! Shared fixtures for the unit tests: the repository's sample profile and a copy
//! shifted along the time axis.

use artisan_comparator::{CompareSettings, Comparison};
use artisan_profile::Profile;
use artisan_pyliteral::Value;

pub fn sample_path() -> String {
    format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"))
}

pub fn sample_profile() -> Profile {
    Profile::load(sample_path()).expect("sample profile loads")
}

/// A copy whose sample times are all moved by `seconds`. Event indices are unchanged.
pub fn shifted(profile: &Profile, seconds: f64) -> Profile {
    let mut copy = profile.clone();
    let times = profile.timex().into_iter().map(|t| Value::Float(t + seconds)).collect();
    copy.set("timex", Value::List(times));
    copy
}

/// Two aligned profiles: the sample and a copy shifted by 90 s, both aligned to CHARGE.
pub fn pair() -> Comparison {
    let base = sample_profile();
    let mut c = Comparison::new(CompareSettings::default());
    c.add_profile(&base, &sample_path(), false).expect("adds sample");
    c.add_profile(&shifted(&base, 90.0), "shifted.alog", false).expect("adds copy");
    c.realign();
    c
}

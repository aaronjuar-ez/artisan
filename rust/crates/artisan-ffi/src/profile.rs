//! Loading, exporting and summarizing profiles. STUB: to be implemented.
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

pub(crate) fn detect_format(_file_name: &str, _data: &[u8]) -> Option<FileFormat> {
    None
}

pub(crate) fn from_bytes(_data: &[u8], _format: FileFormat) -> Result<Profile, ArtisanError> {
    Err(ArtisanError::UnsupportedFormat { message: "not implemented".into() })
}

pub(crate) fn export(_p: &Profile, _format: FileFormat) -> Result<Vec<u8>, ArtisanError> {
    Err(ArtisanError::UnsupportedFormat { message: "not implemented".into() })
}

pub(crate) fn summary(p: &Profile) -> ProfileSummary {
    ProfileSummary {
        title: p.title().to_string(),
        roast_date: String::new(),
        unit: if p.mode() == 'F' { TempUnit::Fahrenheit } else { TempUnit::Celsius },
        duration_s: f64::NAN,
        sample_count: p.timex().len() as u32,
        beans: String::new(),
        weight_in_g: f64::NAN,
        weight_out_g: f64::NAN,
        drop_bt: f64::NAN,
        roaster: String::new(),
    }
}

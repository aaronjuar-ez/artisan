//! Artisan CSV import/export. The format is handled by `artisan-profile`; this
//! wrapper adds the title the file does not hold and fills the keys its writer needs.
use crate::ArtisanError;
use artisan_profile::Profile;
use artisan_pyliteral::Value;

const IMPORTED_TITLE: &str = "Imported CSV";

pub(crate) fn parse(text: &str) -> Result<Profile, ArtisanError> {
    let mut p = Profile::from_artisan_csv(text).map_err(|e| ArtisanError::Parse { message: e.to_string() })?;
    p.set("title", Value::Str(IMPORTED_TITLE.to_string()));
    Ok(p)
}

pub(crate) fn export(p: &Profile) -> Result<Vec<u8>, ArtisanError> {
    let mut q = p.clone();
    // The writer requires these keys; a profile without them gets empty values.
    for key in ["roastdate", "roasttime"] {
        if q.get(key).is_none() {
            q.set(key, Value::Str(String::new()));
        }
    }
    if q.get("extratimex").is_none() {
        q.set("extratimex", Value::List(vec![]));
    }
    q.to_artisan_csv()
        .map(String::into_bytes)
        .map_err(|e| ArtisanError::InvalidState { message: e.to_string() })
}

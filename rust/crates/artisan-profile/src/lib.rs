//! Artisan roast profile model and file formats (.alog, JSON, CSV).
//!
//! A [`Profile`] keeps every key from the source file in its original order, so
//! unknown or newer fields survive a load/save round trip. Typed accessors cover
//! the fields the application works with.

mod analysis;
mod artisan_csv;
mod computed;
mod phases;
pub mod similarity;
pub mod stats;
mod util;

pub use computed::{AucBegin, ComputedInfo, ComputedOptions};
pub use phases::RoastPhases;

use artisan_pyliteral::Value;
use indexmap::IndexMap;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Parse(#[from] artisan_pyliteral::ParseError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("profile is not a dictionary")]
    NotADict,
    #[error("{0}")]
    Format(String),
}

/// Indices into `timex` for the roast events, as stored in `timeindex`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoastEvent {
    Charge = 0,
    DryEnd = 1,
    FcStart = 2,
    FcEnd = 3,
    ScStart = 4,
    ScEnd = 5,
    Drop = 6,
    Cool = 7,
}

impl RoastEvent {
    pub const ALL: [RoastEvent; 8] = [
        RoastEvent::Charge,
        RoastEvent::DryEnd,
        RoastEvent::FcStart,
        RoastEvent::FcEnd,
        RoastEvent::ScStart,
        RoastEvent::ScEnd,
        RoastEvent::Drop,
        RoastEvent::Cool,
    ];
    pub fn label(self) -> &'static str {
        match self {
            RoastEvent::Charge => "CHARGE",
            RoastEvent::DryEnd => "DRY END",
            RoastEvent::FcStart => "FC START",
            RoastEvent::FcEnd => "FC END",
            RoastEvent::ScStart => "SC START",
            RoastEvent::ScEnd => "SC END",
            RoastEvent::Drop => "DROP",
            RoastEvent::Cool => "COOL",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Profile {
    pub data: IndexMap<String, Value>,
}

impl Profile {
    pub fn from_value(v: Value) -> Result<Self, ProfileError> {
        Ok(Profile { data: v.into_str_map().ok_or(ProfileError::NotADict)? })
    }

    /// Parses `.alog` text (a Python dict literal).
    pub fn from_alog_str(src: &str) -> Result<Self, ProfileError> {
        Self::from_value(artisan_pyliteral::parse(src)?)
    }

    pub fn to_alog_string(&self) -> String {
        Value::from_str_map(self.data.clone()).to_repr()
    }

    pub fn from_json_str(src: &str) -> Result<Self, ProfileError> {
        let j: serde_json::Value = serde_json::from_str(src)?;
        Self::from_value(Value::from_json(&j))
    }

    pub fn to_json_string(&self) -> String {
        Value::from_str_map(self.data.clone()).to_json().to_string()
    }

    /// Loads a profile, choosing the format by extension (`.json`, `.csv`, otherwise `.alog`).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ProfileError> {
        let path = path.as_ref();
        let src = std::fs::read_to_string(path)?;
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("json") => Self::from_json_str(&src),
            Some("csv") => Self::from_artisan_csv(&src),
            _ => Self::from_alog_str(&src),
        }
    }

    pub fn save_alog(&self, path: impl AsRef<Path>) -> Result<(), ProfileError> {
        std::fs::write(path, self.to_alog_string())?;
        Ok(())
    }

    // ---- generic accessors

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }
    pub fn set(&mut self, key: &str, v: Value) {
        self.data.insert(key.to_owned(), v);
    }
    /// Removes a key, keeping the order of the others.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.data.shift_remove(key)
    }
    pub fn str_field(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }
    pub fn f64_field(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }
    pub fn f64_vec(&self, key: &str) -> Vec<f64> {
        self.get(key).and_then(Value::as_f64_vec).unwrap_or_default()
    }

    // ---- typed accessors

    pub fn title(&self) -> &str {
        self.str_field("title").unwrap_or("")
    }
    /// Temperature mode, `'C'` or `'F'`.
    pub fn mode(&self) -> char {
        self.str_field("mode").and_then(|s| s.chars().next()).unwrap_or('C')
    }
    /// Sample times in seconds since the start of recording.
    pub fn timex(&self) -> Vec<f64> {
        self.f64_vec("timex")
    }
    /// Environmental temperature (ET).
    pub fn temp1(&self) -> Vec<f64> {
        self.f64_vec("temp1")
    }
    /// Bean temperature (BT).
    pub fn temp2(&self) -> Vec<f64> {
        self.f64_vec("temp2")
    }
    /// Event indices into `timex`: CHARGE (-1 if unset), then DRY, FCs, FCe, SCs, SCe, DROP, COOL (0 if unset).
    pub fn timeindex(&self) -> [i64; 8] {
        let mut ti = [-1, 0, 0, 0, 0, 0, 0, 0];
        if let Some(v) = self.get("timeindex").and_then(Value::as_i64_vec) {
            for (i, x) in v.into_iter().take(8).enumerate() {
                ti[i] = x;
            }
        }
        ti
    }
    /// Epoch seconds of the roast start (`roastepoch`), if the file has one.
    pub fn roast_epoch(&self) -> Option<i64> {
        self.get("roastepoch").and_then(Value::as_i64)
    }
    /// Index into `timex` of the given event, or `None` if it is not set.
    pub fn event_index(&self, ev: RoastEvent) -> Option<usize> {
        let ti = self.timeindex();
        let i = ti[ev as usize];
        let n = self.timex().len() as i64;
        let set = match ev {
            RoastEvent::Charge => i >= 0,
            _ => i > 0,
        };
        (set && i < n).then_some(i as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> String {
        format!("{}/../../../src/test/data/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn loads_alog() {
        let p = Profile::load(sample("profile1.alog")).unwrap();
        assert_eq!(p.title(), "Guji Shakiso");
        assert_eq!(p.mode(), 'C');
        assert_eq!(p.timex().len(), p.temp2().len());
        assert_eq!(p.event_index(RoastEvent::Charge), Some(834));
        assert_eq!(p.event_index(RoastEvent::FcEnd), None);
    }

    #[test]
    fn loads_json() {
        let p = Profile::load(sample("profile1.json")).unwrap();
        assert_eq!(p.title(), "Guji Shakiso");
        assert_eq!(p.event_index(RoastEvent::Drop), Some(1451));
    }
}

#[cfg(test)]
mod json_float_tests {
    use super::*;

    #[test]
    fn json_floats_round_trip_bit_exact() {
        // 2 lb in grams as Artisan computes it; serde_json without
        // `float_roundtrip` parses this one ulp off.
        let w = 907.1847399994963_f64;
        let p = Profile::from_json_str(r#"{"weight": [907.1847399994963, 0.0, "g"]}"#).unwrap();
        let first = |p: &Profile| p.get("weight").unwrap().as_seq().unwrap()[0].as_f64().unwrap();
        let got = first(&p);
        assert_eq!(got.to_bits(), w.to_bits());
        let alog = p.to_alog_string();
        assert!(alog.contains("907.1847399994963"), "{alog}");
        let back = Profile::from_json_str(&p.to_json_string()).unwrap();
        assert_eq!(first(&back).to_bits(), w.to_bits());
    }
}

//! Reads and writes the special-event keys of an `.alog` profile dictionary.
//!
//! Keys handled: `specialevents`, `specialeventstype`, `specialeventsvalue`,
//! `specialeventsStrings`, `etypes` and `eventsliderunits`. Strings are
//! stored with the `unicode_escape` codec (see [`crate::escape`]).

use artisan_pyliteral::Value;
use indexmap::IndexMap;

use crate::escape::{decode_local_or, encode_local};
use crate::event::{
    EventList, SpecialEvent, DEFAULT_EVENT_TYPE_NAMES, EVENT_SLIDERS, NO_EVENT_TYPE,
};

/// Errors reading the special-event keys of a profile.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProfileError {
    /// The value is not a dictionary.
    #[error("profile is not a dictionary")]
    NotADict,
    /// A key holds a value of the wrong shape, e.g. a non-list.
    #[error("profile key '{0}' has the wrong type")]
    WrongType(&'static str),
}

/// The special-event part of a profile.
#[derive(Debug, Clone, PartialEq)]
pub struct EventProfile {
    /// The special events, with all four parallel lists consolidated.
    pub events: EventList,
    /// Names of the four custom event types and `--` (`etypes`).
    pub etype_names: [String; 5],
    /// Unit suffixes of the event sliders (`eventsliderunits`).
    pub slider_units: Vec<String>,
}

impl Default for EventProfile {
    fn default() -> Self {
        Self {
            events: EventList::new(),
            etype_names: DEFAULT_EVENT_TYPE_NAMES.map(str::to_owned),
            slider_units: vec![String::new(); EVENT_SLIDERS],
        }
    }
}

impl EventProfile {
    /// Reads the event keys from a profile dictionary.
    ///
    /// Missing keys take defaults. `specialeventstype` is padded with
    /// [`NO_EVENT_TYPE`], `specialeventsStrings` with `""` and
    /// `specialeventsvalue` with `0.0`, and extra entries are dropped, so the
    /// number of events always equals `specialevents`. Strings that fail to
    /// decode become empty.
    pub fn from_profile(profile: &Value) -> Result<Self, ProfileError> {
        if !matches!(profile, Value::Dict(_)) {
            return Err(ProfileError::NotADict);
        }
        let indices = int_list(profile, "specialevents")?.unwrap_or_default();
        let n = indices.len();
        let etypes = pad(
            int_list(profile, "specialeventstype")?.unwrap_or_default(),
            n,
            NO_EVENT_TYPE,
        );
        let values = pad(
            float_list(profile, "specialeventsvalue")?.unwrap_or_default(),
            n,
            0.0,
        );
        let descriptions = pad(
            str_list(profile, "specialeventsStrings")?
                .unwrap_or_default()
                .iter()
                .map(|s| decode_local_or(s, ""))
                .collect(),
            n,
            String::new(),
        );
        let events = indices
            .into_iter()
            .zip(etypes)
            .zip(values)
            .zip(descriptions)
            .map(|(((idx, etype), value), description)| {
                SpecialEvent::new(idx, etype, value, description)
            })
            .collect();

        let mut etype_names = DEFAULT_EVENT_TYPE_NAMES.map(str::to_owned);
        if let Some(names) = str_list(profile, "etypes")? {
            for (slot, name) in etype_names.iter_mut().zip(names.iter()) {
                *slot = decode_local_or(name, "");
            }
        }

        let slider_units = match str_list(profile, "eventsliderunits")? {
            Some(units) => units.iter().map(|u| decode_local_or(u, "")).collect(),
            None => vec![String::new(); EVENT_SLIDERS],
        };

        Ok(Self {
            events: EventList::from_events(events),
            etype_names,
            slider_units,
        })
    }

    /// The profile entries for the special-event keys, in Python's key order.
    pub fn to_profile_fields(&self) -> IndexMap<String, Value> {
        let events = self.events.as_slice();
        let mut fields = IndexMap::new();
        fields.insert(
            "specialevents".to_owned(),
            Value::List(
                events
                    .iter()
                    .map(|e| Value::Int(e.index_into_timex))
                    .collect(),
            ),
        );
        fields.insert(
            "specialeventstype".to_owned(),
            Value::List(events.iter().map(|e| Value::Int(e.etype)).collect()),
        );
        fields.insert(
            "specialeventsvalue".to_owned(),
            Value::List(events.iter().map(|e| Value::Float(e.value)).collect()),
        );
        fields.insert(
            "specialeventsStrings".to_owned(),
            Value::List(
                events
                    .iter()
                    .map(|e| Value::Str(encode_local(&e.description)))
                    .collect(),
            ),
        );
        fields.insert(
            "etypes".to_owned(),
            Value::List(
                self.etype_names
                    .iter()
                    .map(|n| Value::Str(encode_local(n)))
                    .collect(),
            ),
        );
        fields.insert(
            "eventsliderunits".to_owned(),
            Value::List(
                self.slider_units
                    .iter()
                    .map(|u| Value::Str(encode_local(u)))
                    .collect(),
            ),
        );
        fields
    }
}

/// Truncates or pads `v` to exactly `n` items.
fn pad<T: Clone>(mut v: Vec<T>, n: usize, default: T) -> Vec<T> {
    v.truncate(n);
    v.resize(n, default);
    v
}

/// Returns the list under `key`, `None` if the key is missing, or an error if it is not a list.
fn seq<'a>(profile: &'a Value, key: &'static str) -> Result<Option<&'a [Value]>, ProfileError> {
    match profile.get(key) {
        None => Ok(None),
        Some(v) => v.as_seq().map(Some).ok_or(ProfileError::WrongType(key)),
    }
}

fn int_list(profile: &Value, key: &'static str) -> Result<Option<Vec<i64>>, ProfileError> {
    let Some(items) = seq(profile, key)? else {
        return Ok(None);
    };
    items
        .iter()
        .map(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().map(|f| f.trunc() as i64))
                .ok_or(ProfileError::WrongType(key))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn float_list(profile: &Value, key: &'static str) -> Result<Option<Vec<f64>>, ProfileError> {
    let Some(items) = seq(profile, key)? else {
        return Ok(None);
    };
    items
        .iter()
        .map(|v| v.as_f64().ok_or(ProfileError::WrongType(key)))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn str_list(profile: &Value, key: &'static str) -> Result<Option<Vec<String>>, ProfileError> {
    let Some(items) = seq(profile, key)? else {
        return Ok(None);
    };
    items
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or(ProfileError::WrongType(key))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(pairs: Vec<(&str, Value)>) -> Value {
        Value::Dict(
            pairs
                .into_iter()
                .map(|(k, v)| (Value::Str(k.to_owned()), v))
                .collect(),
        )
    }

    #[test]
    fn reads_and_consolidates_parallel_lists() {
        let profile = dict(vec![
            (
                "specialevents",
                Value::List(vec![Value::Int(5), Value::Int(9), Value::Int(12)]),
            ),
            ("specialeventstype", Value::List(vec![Value::Int(1)])),
            ("specialeventsvalue", Value::List(vec![Value::Float(3.1)])),
            (
                "specialeventsStrings",
                Value::List(vec![Value::Str("Ärger".into())]),
            ),
            (
                "etypes",
                Value::List(vec![Value::Str("Air".into()), Value::Str("Fan".into())]),
            ),
        ]);
        let ep = EventProfile::from_profile(&profile).unwrap();
        assert_eq!(ep.events.len(), 3);
        assert_eq!(
            ep.events.get(0),
            Some(&SpecialEvent::new(5, 1, 3.1, "Ärger"))
        );
        assert_eq!(ep.events.get(1), Some(&SpecialEvent::new(9, 4, 0.0, "")));
        assert_eq!(
            ep.etype_names,
            ["Air", "Fan", "Damper", "Burner", "--"].map(str::to_owned)
        );
        assert_eq!(ep.slider_units, vec![String::new(); 4]);
    }

    #[test]
    fn extra_entries_are_dropped() {
        let profile = dict(vec![
            ("specialevents", Value::List(vec![Value::Int(1)])),
            (
                "specialeventstype",
                Value::List(vec![Value::Int(0), Value::Int(2)]),
            ),
        ]);
        let ep = EventProfile::from_profile(&profile).unwrap();
        assert_eq!(ep.events.len(), 1);
        assert_eq!(ep.events.get(0).unwrap().etype, 0);
    }

    #[test]
    fn round_trips_fields() {
        let mut ep = EventProfile {
            events: EventList::from_events(vec![SpecialEvent::new(
                7,
                3,
                10.5,
                "Burner \u{2013} up",
            )]),
            ..EventProfile::default()
        };
        ep.slider_units[1] = "%".to_owned();
        let fields = ep.to_profile_fields();
        assert_eq!(
            fields.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "specialevents",
                "specialeventstype",
                "specialeventsvalue",
                "specialeventsStrings",
                "etypes",
                "eventsliderunits"
            ]
        );
        let back = EventProfile::from_profile(&Value::from_str_map(fields)).unwrap();
        assert_eq!(back, ep);
    }

    #[test]
    fn wrong_types_are_reported() {
        let profile = dict(vec![("specialevents", Value::Int(3))]);
        assert_eq!(
            EventProfile::from_profile(&profile),
            Err(ProfileError::WrongType("specialevents"))
        );
        assert_eq!(
            EventProfile::from_profile(&Value::None),
            Err(ProfileError::NotADict)
        );
    }
}

//! A flat store for QSettings-style entries, with typed accessors that follow Artisan's `toX` rules.
//!
//! Keys are full paths. A key in a group is `Group/key`, and a key at the top level has no
//! slash. Groups nest with further slashes, as in `RoC/DeltaSpan`.

use std::collections::BTreeMap;
use std::path::Path;

use crate::ini;
use crate::qfmt::double_to_text;
use crate::value::Value;
use crate::variant::Variant;

/// Errors from reading or writing a settings file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file could not be read or written.
    #[error("settings file I/O failed: {0}")]
    Io(#[from] std::io::Error),
}

/// A set of settings entries. Iteration order is the key's path order, not the file order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    entries: BTreeMap<String, Value>,
}

impl Settings {
    /// Creates an empty set of settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses INI bytes as Qt writes them. Unknown and malformed lines are tolerated.
    pub fn from_ini_bytes(bytes: &[u8]) -> Self {
        ini::parse(bytes)
    }

    /// Serialises the settings to INI bytes in Qt's order and format.
    pub fn to_ini_bytes(&self) -> Vec<u8> {
        ini::write(self)
    }

    /// Reads a settings file. A missing or unreadable file is an error.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        Ok(Self::from_ini_bytes(&std::fs::read(path)?))
    }

    /// Writes the settings to a file, replacing any existing content.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        std::fs::write(path, self.to_ini_bytes())?;
        Ok(())
    }

    /// Returns true if the key is present. This matches QSettings `contains()`.
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Returns the raw stored value for a key.
    pub fn value(&self, key: &str) -> Option<&Value> {
        self.entries.get(key)
    }

    /// Sets a raw value.
    pub fn set_value(&mut self, key: &str, value: Value) {
        self.entries.insert(key.to_string(), value);
    }

    /// Removes a key. Returns true if the key was present.
    pub fn remove(&mut self, key: &str) -> bool {
        self.entries.remove(key).is_some()
    }

    /// Iterates over all `(path, value)` entries in path order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Returns the number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true if there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Python `toBool(settings.value(key, default))`.
    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        self.value(key).map_or(default, Value::py_bool)
    }

    /// Python `toInt(settings.value(key, default))`.
    pub fn get_i64(&self, key: &str, default: i64) -> i64 {
        self.value(key).map_or(default, Value::py_int)
    }

    /// Python `toFloat(settings.value(key, default))`.
    pub fn get_f64(&self, key: &str, default: f64) -> f64 {
        self.value(key).map_or(default, Value::py_float)
    }

    /// Python `toString(settings.value(key, default))`.
    pub fn get_str(&self, key: &str, default: &str) -> String {
        self.value(key).map_or_else(|| default.to_string(), Value::py_str)
    }

    /// Python `toStringList(settings.value(key, default))`.
    pub fn get_str_list(&self, key: &str, default: &[&str]) -> Vec<String> {
        match self.value(key) {
            None => default.iter().map(|s| s.to_string()).collect(),
            Some(v) => v.elements().iter().map(Value::py_str).collect(),
        }
    }

    /// Python `[toInt(x) for x in toList(settings.value(key, default))]`.
    pub fn get_i64_list(&self, key: &str, default: &[i64]) -> Vec<i64> {
        match self.value(key) {
            None => default.to_vec(),
            Some(v) => v.elements().iter().map(Value::py_int).collect(),
        }
    }

    /// Python `[toFloat(x) for x in toList(settings.value(key, default))]`.
    pub fn get_f64_list(&self, key: &str, default: &[f64]) -> Vec<f64> {
        match self.value(key) {
            None => default.to_vec(),
            Some(v) => v.elements().iter().map(Value::py_float).collect(),
        }
    }

    /// Python `[toBool(x) for x in toList(settings.value(key, default))]`.
    pub fn get_bool_list(&self, key: &str, default: &[bool]) -> Vec<bool> {
        match self.value(key) {
            None => default.to_vec(),
            Some(v) => v.elements().iter().map(Value::py_bool).collect(),
        }
    }

    /// Reads a `QVariantMap` as text values. Missing or non-map values give an empty map.
    pub fn get_str_map(&self, key: &str) -> BTreeMap<String, String> {
        match self.value(key) {
            Some(Value::Typed(Variant::Map(entries))) => entries
                .iter()
                .map(|(k, v)| (k.clone(), variant_text(v)))
                .collect(),
            _ => BTreeMap::new(),
        }
    }

    /// Reads a `QVariantMap` of numbers. Missing or non-map values give an empty map.
    pub fn get_f64_map(&self, key: &str) -> BTreeMap<String, f64> {
        match self.value(key) {
            Some(Value::Typed(Variant::Map(entries))) => entries
                .iter()
                .map(|(k, v)| (k.clone(), variant_number(v)))
                .collect(),
            _ => BTreeMap::new(),
        }
    }

    /// Stores a boolean as Qt's plain `true` or `false`.
    pub fn set_bool(&mut self, key: &str, value: bool) {
        self.set_value(key, Value::from_bool(value));
    }

    /// Stores an integer as plain text.
    pub fn set_i64(&mut self, key: &str, value: i64) {
        self.set_value(key, Value::from_i64(value));
    }

    /// Stores a double using Qt's formatting.
    pub fn set_f64(&mut self, key: &str, value: f64) {
        self.set_value(key, Value::Text(double_to_text(value)));
    }

    /// Stores a string as plain text.
    pub fn set_str(&mut self, key: &str, value: &str) {
        self.set_value(key, Value::from_text(value));
    }

    /// Stores a list of strings, in the way PyQt stores a Python list.
    pub fn set_str_list(&mut self, key: &str, values: &[String]) {
        let items = values.iter().map(|s| Variant::String(s.clone())).collect();
        self.set_value(key, Value::from_variants(items));
    }

    /// Stores a list of integers.
    pub fn set_i64_list(&mut self, key: &str, values: &[i64]) {
        let items = values
            .iter()
            .map(|&i| match i32::try_from(i) {
                Ok(v) => Variant::Int(v),
                Err(_) => Variant::LongLong(i),
            })
            .collect();
        self.set_value(key, Value::from_variants(items));
    }

    /// Stores a list of doubles.
    pub fn set_f64_list(&mut self, key: &str, values: &[f64]) {
        let items = values.iter().map(|&f| Variant::Double(f)).collect();
        self.set_value(key, Value::from_variants(items));
    }

    /// Stores a list of booleans.
    pub fn set_bool_list(&mut self, key: &str, values: &[bool]) {
        let items = values.iter().map(|&b| Variant::Bool(b)).collect();
        self.set_value(key, Value::from_variants(items));
    }

    /// Stores a `QVariantMap` of strings.
    pub fn set_str_map(&mut self, key: &str, values: &BTreeMap<String, String>) {
        let entries = values
            .iter()
            .map(|(k, v)| (k.clone(), Variant::String(v.clone())))
            .collect();
        self.set_value(key, Value::Typed(Variant::Map(entries)));
    }

    /// Stores a `QVariantMap` of doubles.
    pub fn set_f64_map(&mut self, key: &str, values: &BTreeMap<String, f64>) {
        let entries = values
            .iter()
            .map(|(k, v)| (k.clone(), Variant::Double(*v)))
            .collect();
        self.set_value(key, Value::Typed(Variant::Map(entries)));
    }
}

/// The text form of a variant, for values in a string map.
fn variant_text(v: &Variant) -> String {
    Value::Typed(v.clone()).py_str()
}

/// The numeric form of a variant, for values in a number map.
fn variant_number(v: &Variant) -> f64 {
    Value::Typed(v.clone()).py_float()
}

//! Artisan's settings layer: Qt `QSettings` INI files (`.aset`), theme files (`.athm`) and
//! typed access to the values that Artisan keeps in them.
//!
//! The format follows Qt 6.12's `QSettings::IniFormat` exactly. The reader and writer
//! round-trip Qt's output byte for byte. Typed reads use the same coercions as Artisan's
//! `util.py` (`toInt`, `toFloat`, `toBool`, `toString`, `toStringList`).

pub mod app;
mod ini;
mod qfmt;
mod settings;
mod theme;
mod value;
mod variant;

pub use app::{AppSettings, Mode, Persist};
pub use qfmt::{double_to_text, escape_key, unescape_key};
pub use settings::{Error, Settings};
pub use theme::Theme;
pub use value::Value;
pub use variant::Variant;

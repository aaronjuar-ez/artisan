//! Importers for roast logs written by other roasting software, ported from
//! Artisan's `artisanlib` importers (giesen, loring, petroncini, rubasse,
//! roastlog, roastpath).
//!
//! Every importer returns a [`Profile`]: an ordered map with the same keys and
//! value shapes as the `ProfileData` dict built by the Python code. Write it as an
//! `.alog` file with `Value::from_str_map(profile).to_repr()`.
//!
//! File-based importers offer `import_file(path, opts)` and a text-level `parse(...)`.
//! The web-based importers (roastlog, roastpath) never touch the network: the
//! caller downloads the page and any JSON, and passes the text in.

use std::path::{Path, PathBuf};

use artisan_pyliteral::Value;

pub mod giesen;
pub mod loring;
pub mod petroncini;
pub mod roastlog;
pub mod roastpath;
pub mod rubasse;

mod csvio;
mod datetime;
mod events;
mod html;
mod profile;
mod util;

pub use profile::Profile;

/// Options shared by all importers.
pub struct ImportOptions<'a> {
    /// Default event types, written as `etypes` when the file carries special events.
    pub etypes_default: &'a [String],
    /// Alternative default event types (used by Rubasse).
    pub alt_etypes_default: &'a [String],
    /// Maps an external control value (0..=100) to an internal event value.
    pub event_value: &'a dyn Fn(i64) -> f64,
}

/// Errors from reading or parsing a foreign roast log.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("cannot read {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("malformed CSV: {0}")]
    Csv(#[from] csv::Error),
    #[error("malformed JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// A value the Python importer would fail on with an exception.
    #[error("{0}")]
    Value(String),
    #[error("file has no header row")]
    NoHeader,
}

impl From<util::Raise> for ImportError {
    fn from(r: util::Raise) -> Self {
        ImportError::Value(r.0)
    }
}

pub(crate) fn read_text(path: &Path) -> Result<String, ImportError> {
    std::fs::read_to_string(path).map_err(|source| ImportError::Io { path: path.to_path_buf(), source })
}

/// The file name's stem, like Python's `Path(file).stem`.
pub(crate) fn file_stem(file_name: &str) -> String {
    Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The `.alog` text for a profile.
pub fn to_alog(profile: &Profile) -> String {
    Value::from_str_map(profile.clone()).to_repr()
}

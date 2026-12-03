//! Importers for roast logs written by other roasting software, ported from
//! Artisan's `artisanlib` importers (cropster, giesen, loring, petroncini, roest,
//! rubasse, roastlog, roastpath, stronghold).
//!
//! Every importer returns a [`Profile`]: an ordered map with the same keys and
//! value shapes as the `ProfileData` dict built by the Python code. Write it as an
//! `.alog` file with `Value::from_str_map(profile).to_repr()`.
//!
//! File-based importers offer `import_file(path, opts)` and a text-level `parse(...)`.
//! The web-based importers (roastlog, roastpath) never touch the network: the
//! caller downloads the page and any JSON, and passes the text in.
//!
//! # Differences from the Python importers
//!
//! - Numbers are written as floats where Python mixes ints and floats (for example
//!   the -1 sentinels, and Stronghold's integer cells, which the calamine reader
//!   returns as floats). Index lists, `timex` where Python uses ints, `roasterheating`,
//!   `roastepoch` and `roasttzoffset` keep their int type.
//! - Rows that raise inside the Python per-row `try` are skipped as a whole. In Loring,
//!   a row whose `Time` cannot be parsed is dropped; Python would continue with an
//!   invalid date and write meaningless values.
//! - A Petroncini file name with an invalid date leaves the date keys unset; Python
//!   writes empty strings.
//! - Blank CSV lines are skipped by the `csv` reader. Python yields an empty row, which
//!   makes Giesen and ROEST fail and makes Rubasse emit a sample of -1 values.
//! - Exceptions that Python logs and skips are skipped silently; there is no logger.
//! - Date parsing covers the formats the importers see (Qt patterns and a subset of
//!   `dateutil`); see `datetime.rs`.
//! - Kept as in Python on purpose, so that output matches Artisan's: the Loring
//!   `samplinginterval` formula (operator precedence in `... / i + 1`), and RoastPATH
//!   note events, which Python never produces (its note loop tests list items).

use std::path::{Path, PathBuf};

use artisan_pyliteral::Value;

pub mod cropster;
pub mod giesen;
pub mod loring;
pub mod petroncini;
pub mod roastlog;
pub mod roastpath;
pub mod roest;
pub mod rubasse;
pub mod stronghold;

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

//! JSON file persistence shared by the account register, the sync register and the
//! outbox queue. Writes go to a temporary file that is then renamed over the target,
//! so a crash never leaves a half-written file.

use crate::error::PlusError;
use serde::{de::DeserializeOwned, Serialize};
use std::fs;
use std::io::Write;
use std::path::Path;

/// Reads and parses a JSON file. A missing file yields `Ok(None)`.
pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, PlusError> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| PlusError::Storage(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(PlusError::Storage(format!("{}: {e}", path.display()))),
    }
}

/// Serializes `value` and atomically replaces the file at `path`.
pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), PlusError> {
    let storage = |e: &dyn std::fmt::Display| PlusError::Storage(format!("{}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| storage(&e))?;
    }
    let bytes = serde_json::to_vec(value).map_err(|e| storage(&e))?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp).map_err(|e| storage(&e))?;
        f.write_all(&bytes).map_err(|e| storage(&e))?;
        f.sync_all().map_err(|e| storage(&e))?;
    }
    fs::rename(&tmp, path).map_err(|e| storage(&e))
}

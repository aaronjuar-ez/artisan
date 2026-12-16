//! `.alrm` files: the Load and Save buttons of the Alarms dialog.
//!
//! The file is the JSON of `AlarmDlg.exportalarmsJSON`. Loading follows `importalarmsJSON`:
//! sources that name no entry of the Source list are set to BT, and the rest is shown as the
//! table would show it. `.alog` profiles are not read here (the app loads them with the profile).

use crate::table::{AlarmTable, SourceNames};
use artisan_alarms::AlarmSet;
use std::path::Path;

/// Reads an `.alrm` file for a table with the given sources.
///
/// Returns the alarm set as the table would save it, with the label empty (`.alrm` files carry
/// none). Python's loader is not checked for list lengths; this one rejects files whose lists do
/// not match.
pub fn load_alrm(path: &Path, sources: &SourceNames) -> Result<AlarmSet, String> {
    check_extension(path)?;
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut set = AlarmSet::from_alrm_json(&text).map_err(|e| e.to_string())?;
    set.clamp_sources(sources.devices());
    Ok(AlarmTable::new(&set, sources).to_set())
}

/// Writes `set` as an `.alrm` file (`exportalarmsJSON`): compact JSON and a trailing newline.
pub fn save_alrm(path: &Path, set: &AlarmSet) -> Result<(), String> {
    std::fs::write(path, set.to_alrm_json()).map_err(|e| e.to_string())
}

fn check_extension(path: &Path) -> Result<(), String> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("alrm") => Ok(()),
        _ => Err("only .alrm files can be read here".into()),
    }
}

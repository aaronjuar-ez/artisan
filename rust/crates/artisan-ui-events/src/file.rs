//! The `.apal` palette file of the Load and Save buttons (`backuppaletteeventbuttons` and
//! `loadPalettes` in Python). The file holds up to ten palettes; the editor reads and writes one
//! of them at a time.

use std::path::Path;

use crate::model::{apal_text, palette_from_apal_text, EventsEditorState};

/// Reads palette `index` of the `.apal` file at `path`.
pub fn load_palette(path: &Path, index: usize) -> Result<EventsEditorState, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Error loading palette file: {e}"))?;
    palette_from_apal_text(&text, index).map_err(|e| format!("Error loading palette file: {e}"))
}

/// Writes `state` as palette `index` of an `.apal` file. The other palettes of the file are
/// empty.
pub fn save_palette(path: &Path, index: usize, state: &EventsEditorState) -> Result<(), String> {
    let text = apal_text(state, index).map_err(|e| format!("Error saving palette file: {e}"))?;
    std::fs::write(path, text).map_err(|e| format!("Error saving palette file: {e}"))
}

//! Theme files (`.athm`). They use the same QSettings INI format as `.aset` files, and
//! a theme carries the colour and palette keys. Other keys are kept as they are.

use std::collections::BTreeMap;
use std::path::Path;

use crate::settings::{Error, Settings};

/// A theme file. Only the colour subset has typed accessors. Every other key is preserved on save.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    settings: Settings,
}

impl Theme {
    /// Parses a theme from INI bytes.
    pub fn from_ini_bytes(bytes: &[u8]) -> Self {
        Self { settings: Settings::from_ini_bytes(bytes) }
    }

    /// Serialises the theme to INI bytes, keeping all keys.
    pub fn to_ini_bytes(&self) -> Vec<u8> {
        self.settings.to_ini_bytes()
    }

    /// Reads a theme file.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        Ok(Self { settings: Settings::load(path)? })
    }

    /// Writes the theme to a file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        self.settings.save(path)
    }

    /// The underlying settings, including keys that have no typed accessor.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Mutable access to the underlying settings.
    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }

    /// The palette (`Colors`), as colour strings such as `#0a5c90`.
    pub fn palette(&self) -> BTreeMap<String, String> {
        self.settings.get_str_map("Colors")
    }

    /// Replaces the palette (`Colors`).
    pub fn set_palette(&mut self, palette: &BTreeMap<String, String>) {
        self.settings.set_str_map("Colors", palette);
    }

    /// Per-element alpha values (`Alphas`), if present.
    pub fn alphas(&self) -> BTreeMap<String, f64> {
        self.settings.get_f64_map("Alphas")
    }

    /// Replaces the alpha map (`Alphas`).
    pub fn set_alphas(&mut self, alphas: &BTreeMap<String, f64>) {
        self.settings.set_f64_map("Alphas", alphas);
    }

    /// The background alpha (`BackgroundAlpha`), if present.
    pub fn background_alpha(&self) -> Option<f64> {
        self.settings
            .contains("BackgroundAlpha")
            .then(|| self.settings.get_f64("BackgroundAlpha", 0.0))
    }

    /// A top-level colour string such as `BTBColor` or `ETBdeltaColor`, if present.
    pub fn color(&self, key: &str) -> Option<String> {
        self.settings.contains(key).then(|| self.settings.get_str(key, ""))
    }

    /// The Evalue marker colours (`EvalueColor`).
    pub fn evalue_colors(&self) -> Vec<String> {
        self.settings.get_str_list("EvalueColor", &[])
    }

    /// The Evalue label text colours (`EvalueTextColor`).
    pub fn evalue_text_colors(&self) -> Vec<String> {
        self.settings.get_str_list("EvalueTextColor", &[])
    }
}

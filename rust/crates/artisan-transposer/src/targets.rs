//! Target fields as the dialog holds them: text, where an empty string means "not set".

use crate::error::TransposeError;
use artisan_units::string_to_seconds;

/// Target fields exactly as typed.
///
/// A target for an event the profile does not have is ignored, as the dialog
/// has no field for it. See [`Transposer::new`](crate::Transposer::new).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TargetInputs {
    /// Phase time targets `[DRYING, MAILLARD, FINISHING]`, each `mm:ss` (or `hhhmm`).
    /// Index 0 is the dry end from CHARGE, index 1 is FC start from the dry end,
    /// index 2 is DROP from FC start.
    pub phase_time: [String; 3],
    /// Phase percentage targets, with the same indexing as `phase_time`.
    pub phase_percent: [String; 3],
    /// Time targets `[DRY END, FC START, SC START, DROP]`, absolute from CHARGE, `mm:ss`.
    pub time: [String; 4],
    /// Temperature targets `[CHARGE, DRY END, FC START, SC START, DROP]`.
    pub temp: [String; 5],
}

/// Parsed phase targets: `time` in seconds and `percent` of the drop time.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct PhaseTargets {
    pub(crate) time: [Option<f64>; 3],
    pub(crate) percent: [Option<f64>; 3],
}

impl PhaseTargets {
    pub(crate) fn is_clear(&self) -> bool {
        self.time.iter().chain(&self.percent).all(Option::is_none)
    }
}

impl TargetInputs {
    /// Parsed time targets (`getTargetTimes`). Text that does not parse counts as unset.
    pub fn time_targets(&self) -> [Option<f64>; 4] {
        self.time.each_ref().map(|t| parse_time(t))
    }

    /// Parsed temperature targets (`getTargetTemps`).
    ///
    /// # Errors
    ///
    /// [`TransposeError::InvalidNumber`] if a non-empty field is not a number.
    pub fn temp_targets(&self) -> Result<[Option<f64>; 5], TransposeError> {
        let mut out = [None; 5];
        for (o, text) in out.iter_mut().zip(&self.temp) {
            *o = parse_optional_number(text, "temperature")?;
        }
        Ok(out)
    }

    /// Parsed phase targets (`getTargetPhases`).
    pub(crate) fn phase_targets(&self) -> Result<PhaseTargets, TransposeError> {
        let mut out = PhaseTargets::default();
        for (o, text) in out.time.iter_mut().zip(&self.phase_time) {
            *o = parse_time(text);
        }
        for (o, text) in out.percent.iter_mut().zip(&self.phase_percent) {
            *o = parse_optional_number(text, "percentage")?;
        }
        Ok(out)
    }
}

/// A non-empty `mm:ss` text in seconds, or `None` if empty or malformed.
pub(crate) fn parse_time(text: &str) -> Option<f64> {
    if text.is_empty() {
        return None;
    }
    string_to_seconds(text).ok().map(|s| s as f64)
}

/// An optional number. Empty text is `None`, and text that is not a number is an error.
pub(crate) fn parse_optional_number(
    text: &str,
    field: &'static str,
) -> Result<Option<f64>, TransposeError> {
    if text.is_empty() {
        return Ok(None);
    }
    parse_number(text, field).map(Some)
}

/// A non-empty number, as Python's `float()` reads it.
pub(crate) fn parse_number(text: &str, field: &'static str) -> Result<f64, TransposeError> {
    text.trim().parse::<f64>().map_err(|_| TransposeError::InvalidNumber {
        field,
        text: text.to_string(),
    })
}

//! What the dialog shows before Apply: result times, phase durations and
//! percentages, result temperatures and the fit formula.

use crate::error::TransposeError;
use crate::fit::{discrete_fits, fit_to_string, temp_polyfit, time_polyfit};
use crate::polyfit::poly_eval;
use crate::transposer::{MappingMode, Transposer};
use artisan_pyliteral::float_repr;
use artisan_units::{float2float, string_from_seconds};

/// A phase duration and its share of the total, as the phase table shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseStat {
    /// Duration in seconds.
    pub seconds: f64,
    /// Share of the drop time, in percent. Not rounded.
    pub percent: f64,
    /// The table text, `mm:ss    NN.N%`.
    pub text: String,
}

/// Result times for the four events. Present only when a time target is set.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeResults {
    /// DRY END, FC START, SC START and DROP, in seconds from CHARGE.
    pub seconds: [f64; 4],
    /// The same four values as `mm:ss` text. `None` where the profile has no
    /// such event, since the dialog shows nothing in that cell.
    pub texts: [Option<String>; 4],
    /// Drying (CHARGE to DRY END), Maillard (DRY END to FC START) and
    /// Finishing (FC START to DROP), with shares of the total.
    pub phases: [PhaseStat; 3],
}

/// The time-axis preview (`updateTimeResults`).
#[derive(Debug, Clone, PartialEq)]
pub struct TimePreview {
    /// `None` when no time or phase target is set, which clears the table.
    pub results: Option<TimeResults>,
}

/// The temperature-axis preview (`updateTempResults`).
#[derive(Debug, Clone, PartialEq)]
pub struct TempPreview {
    /// Result temperature for CHARGE, DRY END, FC START, SC START and DROP.
    /// `None` where the profile event is unset or no fit applies.
    pub results: [Option<f64>; 5],
    /// The same temperatures as text with the unit suffix.
    pub texts: [Option<String>; 5],
    /// The fit as a formula in `x`, or empty when no target is set.
    pub formula: String,
}

/// Text of a phase row, `mm:ss    NN.N%` (`float2float` gives one decimal).
fn phase_text(seconds: f64, percent: f64) -> String {
    format!(
        "{}    {}%",
        string_from_seconds(seconds, false),
        float_repr(float2float(percent, 1))
    )
}

impl Transposer {
    /// The time-axis preview.
    ///
    /// Phase targets take precedence here. [`apply`](Transposer::apply) uses
    /// time targets first, as Python does. The dialog keeps the two apart, so
    /// both can be set at once in code.
    ///
    /// # Errors
    ///
    /// Propagates [`TransposeError`] from parsing a number or an event lookup.
    pub fn preview_time(&self) -> Result<TimePreview, TransposeError> {
        let time_targets = self.targets.time_targets();
        let phases = self.phase_targets()?;
        let phases_clear = phases.is_clear();
        let time_clear = time_targets.iter().all(Option::is_none);
        if time_clear && phases_clear {
            return Ok(TimePreview { results: None });
        }
        let targets = if phases_clear {
            time_targets
        } else {
            self.phases_target_times()?
        };
        let seconds = self.time_results(&targets);
        let texts = std::array::from_fn(|i| {
            self.profile_times[i].map(|_| string_from_seconds(seconds[i], false))
        });
        let phases = phase_stats(&seconds);
        Ok(TimePreview {
            results: Some(TimeResults {
                seconds,
                texts,
                phases,
            }),
        })
    }

    /// The temperature-axis preview.
    ///
    /// # Errors
    ///
    /// [`TransposeError::InvalidNumber`] if a temperature target does not parse.
    pub fn preview_temp(&self) -> Result<TempPreview, TransposeError> {
        let targets = self.targets.temp_targets()?;
        if targets.iter().all(Option::is_none) {
            return Ok(TempPreview {
                results: [None; 5],
                texts: Default::default(),
                formula: String::new(),
            });
        }
        let (results, formula) = self.temp_results(&targets);
        let unit = self.unit;
        let texts = results.map(|r| {
            r.map(|v| format!("{}{unit}", float_repr(float2float(v, 1))))
        });
        Ok(TempPreview {
            results,
            texts,
            formula: formula.unwrap_or_default(),
        })
    }

    /// Profile phases as the phase table shows them (`createPhasesTable`).
    /// Empty when the phases are disabled.
    pub fn profile_phases(&self) -> [Option<PhaseStat>; 3] {
        let drop = self.profile_times[3];
        self.profile_phase_durations().map(|dur| {
            let t = dur?;
            let d = drop?;
            let percent = (t / d) * 100.0;
            let rounded = t.round_ties_even();
            Some(PhaseStat {
                seconds: t,
                percent,
                text: format!(
                    "{}    {}%",
                    string_from_seconds(rounded, false),
                    float_repr(float2float(percent, 1))
                ),
            })
        })
    }

    /// Result times for the four events, in seconds from CHARGE (`calcTimeResults`).
    /// An event without a fit gives 0.
    pub(crate) fn time_results(&self, targets: &[Option<f64>; 4]) -> [f64; 4] {
        match self.mode {
            MappingMode::Discrete => {
                let mut sources = vec![Some(0.0)];
                sources.extend(self.profile_times);
                let mut tgts = vec![Some(0.0)];
                tgts.extend_from_slice(targets);
                let fits = discrete_fits(&sources, &tgts);
                std::array::from_fn(|i| match (fits[i + 1].as_deref(), self.profile_times[i]) {
                    (Some(f), Some(p)) => poly_eval(f, p),
                    _ => 0.0,
                })
            }
            _ => match time_polyfit(&self.profile_times, targets, self.mode) {
                Some(c) => {
                    std::array::from_fn(|i| self.profile_times[i].map_or(0.0, |p| poly_eval(&c, p)))
                }
                None => [0.0; 4],
            },
        }
    }

    /// Result temperatures and the fit formula (`calcTempResults`).
    pub(crate) fn temp_results(&self, targets: &[Option<f64>; 5]) -> ([Option<f64>; 5], Option<String>) {
        match self.mode {
            MappingMode::Discrete => {
                let fits = discrete_fits(&self.profile_temps, targets);
                let results = std::array::from_fn(|i| match (self.profile_temps[i], fits[i].as_deref()) {
                    (Some(p), Some(f)) => Some(poly_eval(f, p)),
                    _ => None,
                });
                let active: Vec<usize> = (0..5).filter(|&i| targets[i].is_some()).collect();
                let formula = if !active.is_empty() && active.len() < 3 {
                    fit_to_string(fits[0].as_deref())
                } else {
                    // Walk the active segments from the last-but-one back to the first.
                    let inner = &active[..active.len().saturating_sub(1)];
                    let mut formula = String::new();
                    let mut last_target: Option<f64> = None;
                    for &k in inner.iter().rev() {
                        let this = fit_to_string(fits[k].as_deref());
                        formula = match last_target {
                            None => this,
                            Some(lt) => {
                                format!("({this} if x<{} else {formula})", float_repr(lt))
                            }
                        };
                        last_target = targets[k];
                    }
                    formula
                };
                (results, Some(formula))
            }
            _ => match temp_polyfit(&self.profile_temps, targets, self.mode) {
                Some(p) => {
                    let results = self
                        .profile_temps
                        .map(|t| t.map(|t| poly_eval(&p, t)));
                    (results, Some(fit_to_string(Some(&p))))
                }
                None => ([None; 5], None),
            },
        }
    }
}

/// Drying, Maillard and Finishing durations from result times, each with its
/// share of the DROP time (`updateTimeResults`).
fn phase_stats(r: &[f64; 4]) -> [PhaseStat; 3] {
    let total = r[3];
    [r[0], r[1] - r[0], r[3] - r[1]].map(|seconds| {
        let percent = 100.0 * seconds / total;
        PhaseStat {
            seconds,
            percent,
            text: phase_text(seconds, percent),
        }
    })
}

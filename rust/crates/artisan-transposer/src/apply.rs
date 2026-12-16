//! Applying the mapping to a profile (`applyTimeTransformation`,
//! `applyTempTransformation` and the bookkeeping in `apply()`).

use crate::error::TransposeError;
use crate::fit::{discrete_fits, temp_polyfit, time_polyfit};
use crate::polyfit::poly_eval;
use crate::transposer::{get_at, MappingMode, Transposer};
use artisan_profile::Profile;
use artisan_pyliteral::Value;

/// Roast identity written to the profile on Apply. The caller formats the
/// local time, as Artisan does for the saved profile fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoastStamp {
    /// `roastepoch`: seconds since the Unix epoch.
    pub epoch: i64,
    /// `roasttzoffset`: local offset in seconds, positive west of UTC (Python's `time.timezone`).
    pub tz_offset: i64,
    /// `roastdate`, e.g. `Fri May 30 2025`.
    pub roastdate: String,
    /// `roastisodate`, e.g. `2025-05-30`.
    pub roastisodate: String,
    /// `roasttime`, e.g. `17:32:08`.
    pub roasttime: String,
}

/// The transformed profile and whether each axis was transformed.
///
/// `time_applied` and `temp_applied` follow Python's return value. The time
/// axis reports true even when its fit is rank-deficient and leaves the
/// samples as they were.
#[derive(Debug, Clone, PartialEq)]
pub struct Transposed {
    /// The profile with the mapped arrays and the reset roast identity.
    pub profile: Profile,
    /// Whether time targets (or phase targets) were applied.
    pub time_applied: bool,
    /// Whether temperature targets were applied.
    pub temp_applied: bool,
}

struct TimeOutcome {
    applied: bool,
    /// Mapped `timex` and `extratimex`, when a fit was found.
    mapped: Option<(Vec<f64>, Vec<Vec<f64>>)>,
}

struct TempOutcome {
    applied: bool,
    /// Mapped `temp2`, when a fit was found.
    temp2: Option<Vec<f64>>,
}

impl Transposer {
    /// Applies the targets to the profile. Nothing changes if no target is set.
    ///
    /// When anything changes, the roast identity is reset as the dialog does:
    /// `roastUUID` becomes `None`, the roast date fields are replaced by `stamp`,
    /// `roastbatchnr` becomes 0, and the event flag and annotation positions are
    /// cleared. `timeindex` and `specialevents` are left alone because the
    /// mapping does not move samples.
    ///
    /// # Errors
    ///
    /// Propagates [`TransposeError`] from parsing a number or an event lookup.
    pub fn apply(&self, stamp: &RoastStamp) -> Result<Transposed, TransposeError> {
        let time = self.apply_time()?;
        let temp = self.apply_temp()?;
        let mut profile = self.profile.clone();
        if !time.applied && !temp.applied {
            return Ok(Transposed {
                profile,
                time_applied: false,
                temp_applied: false,
            });
        }
        if let Some((timex, extra)) = time.mapped {
            profile.set("timex", float_list(&timex));
            profile.set(
                "extratimex",
                Value::List(extra.iter().map(|l| float_list(l)).collect()),
            );
        }
        if let Some(temp2) = temp.temp2 {
            profile.set("temp2", float_list(&temp2));
        }
        profile.set("roastUUID", Value::None);
        profile.set("roastdate", Value::Str(stamp.roastdate.clone()));
        profile.set("roastisodate", Value::Str(stamp.roastisodate.clone()));
        profile.set("roasttime", Value::Str(stamp.roasttime.clone()));
        profile.set("roastepoch", Value::Int(stamp.epoch));
        profile.set("roasttzoffset", Value::Int(stamp.tz_offset));
        profile.set("roastbatchnr", Value::Int(0));
        profile.set("flag_positions", Value::List(Vec::new()));
        profile.set("anno_positions", Value::List(Vec::new()));
        Ok(Transposed {
            profile,
            time_applied: time.applied,
            temp_applied: temp.applied,
        })
    }

    /// Time targets used by Apply. Time targets come first, and phase targets are
    /// used only when none is set. `None` means no time transformation.
    fn time_apply_targets(&self) -> Result<Option<[Option<f64>; 4]>, TransposeError> {
        let time = self.targets.time_targets();
        if time.iter().any(Option::is_some) {
            return Ok(Some(time));
        }
        if self.phase_targets()?.is_clear() {
            return Ok(None);
        }
        Ok(Some(self.phases_target_times()?))
    }

    fn apply_time(&self) -> Result<TimeOutcome, TransposeError> {
        let Some(targets) = self.time_apply_targets()? else {
            return Ok(TimeOutcome {
                applied: false,
                mapped: None,
            });
        };
        let mapped = match self.mode {
            MappingMode::Discrete => {
                let mut base = vec![Some(0.0)];
                base.extend_from_slice(&targets);
                let mut sources = vec![Some(0.0)];
                sources.extend(self.profile_times);
                let fits = discrete_fits(&sources, &base);
                let timex = self.discrete_time_map(&self.timex, &fits);
                let extra = self
                    .extratimex
                    .iter()
                    .map(|t| self.discrete_time_map(t, &fits))
                    .collect();
                Some((timex, extra))
            }
            _ => time_polyfit(&self.profile_times, &targets, self.mode)
                .map(|c| self.polyfit_time_map(&c)),
        };
        Ok(TimeOutcome {
            applied: true,
            mapped,
        })
    }

    /// Piecewise time mapping (`applyDiscreteTimeMapping`). Every array uses the
    /// main profile's offset and segment boundaries.
    fn discrete_time_map(&self, timex: &[f64], fits: &[Option<Vec<f64>>]) -> Vec<f64> {
        let offset = self.offset;
        let new_offset = match fits[0].as_deref() {
            Some(f) if offset != 0.0 => poly_eval(f, offset),
            _ => 0.0,
        };
        timex
            .iter()
            .enumerate()
            .map(|(i, &t)| match fits[self.segment(i)].as_deref() {
                None => t - offset + new_offset,
                Some(f) => poly_eval(f, t - offset) + new_offset,
            })
            .collect()
    }

    /// Polynomial time mapping of `timex` and `extratimex`. Each curve is then
    /// shifted so its first sample keeps the value the fit gives it.
    fn polyfit_time_map(&self, c: &[f64]) -> (Vec<f64>, Vec<Vec<f64>>) {
        let charge = self.timeindex[0];
        let has_charge = charge != -1;
        let mut timex: Vec<f64> = self
            .timex
            .iter()
            .map(|&t| poly_eval(c, t - self.offset))
            .collect();
        if has_charge {
            shift_by_first(&mut timex);
        }
        let extra = self
            .extratimex
            .iter()
            .map(|curve| {
                let off = if has_charge {
                    get_at(curve, charge).unwrap_or(0.0)
                } else {
                    0.0
                };
                let mut new: Vec<f64> = curve.iter().map(|&t| poly_eval(c, t - off)).collect();
                if has_charge {
                    shift_by_first(&mut new);
                }
                new
            })
            .collect();
        (timex, extra)
    }

    fn apply_temp(&self) -> Result<TempOutcome, TransposeError> {
        let targets = self.targets.temp_targets()?;
        if targets.iter().all(Option::is_none) {
            return Ok(TempOutcome {
                applied: false,
                temp2: None,
            });
        }
        let temp2 = match self.mode {
            MappingMode::Discrete => {
                let fits = discrete_fits(&self.profile_temps, &targets);
                Some(
                    self.temp2
                        .iter()
                        .enumerate()
                        .map(|(i, &tp)| {
                            if tp == -1.0 {
                                return tp;
                            }
                            match fits[self.segment(i)].as_deref() {
                                None => tp,
                                Some(f) => poly_eval(f, tp),
                            }
                        })
                        .collect(),
                )
            }
            _ => temp_polyfit(&self.profile_temps, &targets, self.mode).map(|p| {
                self.temp2
                    .iter()
                    .map(|&t| if t == -1.0 { -1.0 } else { poly_eval(&p, t) })
                    .collect()
            }),
        };
        Ok(TempOutcome {
            applied: true,
            temp2,
        })
    }
}

/// Adds the first element's value to every element, as the Python code does for
/// the time curves (`tx + foffset`, with `foffset = first element`).
fn shift_by_first(curve: &mut [f64]) {
    if let Some(&first) = curve.first() {
        for t in curve.iter_mut() {
            *t += first;
        }
    }
}

fn float_list(values: &[f64]) -> Value {
    Value::List(values.iter().map(|&v| Value::Float(v)).collect())
}

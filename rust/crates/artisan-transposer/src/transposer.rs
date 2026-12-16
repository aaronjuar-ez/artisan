//! The transposer state: the profile's events, the mapping mode and the targets.

use crate::error::TransposeError;
use crate::targets::{parse_number, parse_time, PhaseTargets, TargetInputs};

use artisan_profile::Profile;
use artisan_pyliteral::Value;

/// Mapping mode, as the dialog's combo box offers it (`transMappingMode` 0, 1, 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingMode {
    /// Piecewise-linear segments between events (`0`).
    Discrete,
    /// A straight-line fit (`1`).
    Linear,
    /// A quadratic fit (`2`).
    Quadratic,
}

impl MappingMode {
    /// The mode for a `transMappingMode` value, or `None` for an unknown index.
    pub fn from_index(index: i64) -> Option<Self> {
        match index {
            0 => Some(Self::Discrete),
            1 => Some(Self::Linear),
            2 => Some(Self::Quadratic),
            _ => None,
        }
    }

    /// The `transMappingMode` value.
    pub fn index(self) -> i64 {
        match self {
            Self::Discrete => 0,
            Self::Linear => 1,
            Self::Quadratic => 2,
        }
    }

    /// Polynomial degree of the fit. Discrete mode has no polynomial and reports 0.
    pub(crate) fn degree(self) -> usize {
        match self {
            Self::Discrete => 0,
            Self::Linear => 1,
            Self::Quadratic => 2,
        }
    }
}

/// Profile events and targets for one transposition.
///
/// Build it with [`Transposer::new`]. It computes the previews
/// ([`preview_time`](Transposer::preview_time), [`preview_temp`](Transposer::preview_temp))
/// and the transformed profile ([`apply`](Transposer::apply)).
#[derive(Debug, Clone)]
pub struct Transposer {
    pub(crate) profile: Profile,
    pub(crate) timex: Vec<f64>,
    pub(crate) temp2: Vec<f64>,
    pub(crate) extratimex: Vec<Vec<f64>>,
    pub(crate) timeindex: [i64; 8],
    pub(crate) mode: MappingMode,
    pub(crate) targets: TargetInputs,
    pub(crate) unit: char,
    pub(crate) offset: f64,
    pub(crate) profile_times: [Option<f64>; 4],
    pub(crate) profile_temps: [Option<f64>; 5],
    pub(crate) phases_enabled: bool,
}

/// Phase durations as the phase table computes them (`createPhasesTable`):
/// DRYING is the dry end, MAILLARD the FC start less the dry end, and
/// FINISHING the drop less the FC start.
fn phase_durations(enabled: bool, times: &[Option<f64>; 4]) -> [Option<f64>; 3] {
    if !enabled {
        return [None; 3];
    }
    let [dry, fcs, _, drop] = *times;
    [
        dry,
        fcs.zip(dry).map(|(f, d)| f - d),
        drop.zip(fcs).map(|(d, f)| d - f),
    ]
}

/// The dialog has no field for an event the profile does not have, so targets
/// for those events are dropped. Phase rows exist only with a drop time.
fn mask_targets(
    mut targets: TargetInputs,
    times: &[Option<f64>; 4],
    temps: &[Option<f64>; 5],
    durations: &[Option<f64>; 3],
) -> TargetInputs {
    for (text, t) in targets.time.iter_mut().zip(times) {
        if t.is_none() {
            text.clear();
        }
    }
    for (text, t) in targets.temp.iter_mut().zip(temps) {
        if t.is_none() {
            text.clear();
        }
    }
    let phase_rows = times[3].is_some();
    for (i, d) in durations.iter().enumerate() {
        if d.is_none() || !phase_rows {
            targets.phase_time[i].clear();
            targets.phase_percent[i].clear();
        }
    }
    targets
}

/// `timex[idx]` for a non-negative index, `None` if it is out of range.
pub(crate) fn get_at(values: &[f64], idx: i64) -> Option<f64> {
    usize::try_from(idx).ok().and_then(|i| values.get(i)).copied()
}

impl Transposer {
    /// Reads the profile's events and arrays (`timex`, `temp2`, `extratimex`,
    /// `timeindex`) and stores the targets.
    ///
    /// An event index that is out of range counts as unset. Python would raise
    /// `IndexError` in some of these cases.
    pub fn new(profile: &Profile, mode: MappingMode, targets: TargetInputs) -> Self {
        let timex = profile.timex();
        let temp2 = profile.temp2();
        let timeindex = profile.timeindex();
        let extratimex = profile
            .get("extratimex")
            .and_then(Value::as_seq)
            .map(|lists| {
                lists
                    .iter()
                    .map(|l| l.as_f64_vec().unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default();
        let offset = if timeindex[0] == -1 {
            0.0
        } else {
            get_at(&timex, timeindex[0]).unwrap_or(0.0)
        };
        // DRY, FCs, SCs, DROP. An index of 0 means unset.
        let profile_times = [1usize, 2, 4, 6].map(|ev| {
            let idx = timeindex[ev];
            if idx <= 0 {
                None
            } else {
                get_at(&timex, idx).map(|t| t - offset)
            }
        });
        // CHARGE, DRY, FCs, SCs, DROP. CHARGE is -1 when unset, the others 0.
        let profile_temps = [0usize, 1, 2, 4, 6].map(|ev| {
            let idx = timeindex[ev];
            let unset = if ev == 0 { idx < 0 } else { idx <= 0 };
            if unset || idx as usize > timex.len() {
                None
            } else {
                get_at(&temp2, idx)
            }
        });
        let phases_enabled = timeindex[1] != 0 && timeindex[2] != 0 && timeindex[6] != 0;
        let durations = phase_durations(phases_enabled, &profile_times);
        let targets = mask_targets(targets, &profile_times, &profile_temps, &durations);
        Self {
            profile: profile.clone(),
            timex,
            temp2,
            extratimex,
            timeindex,
            mode,
            targets,
            unit: profile.mode(),
            offset,
            profile_times,
            profile_temps,
            phases_enabled,
        }
    }

    /// Phase durations (DRYING, MAILLARD, FINISHING) in seconds, or all unset
    /// when phases are disabled. Matches the phase table's rows.
    pub fn profile_phase_durations(&self) -> [Option<f64>; 3] {
        phase_durations(self.phases_enabled, &self.profile_times)
    }

    /// The mapping mode.
    pub fn mode(&self) -> MappingMode {
        self.mode
    }

    /// Time offset of CHARGE, subtracted from event times (`forgroundOffset`).
    pub fn offset(&self) -> f64 {
        self.offset
    }

    /// DRY END, FC START, SC START and DROP in seconds from CHARGE. `None` where unset.
    pub fn profile_times(&self) -> [Option<f64>; 4] {
        self.profile_times
    }

    /// CHARGE, DRY END, FC START, SC START and DROP BT temperatures. `None` where unset.
    pub fn profile_temps(&self) -> [Option<f64>; 5] {
        self.profile_temps
    }

    /// Whether the phase targets are usable. They need DRY END, FC START and DROP.
    pub fn phases_enabled(&self) -> bool {
        self.phases_enabled
    }

    /// `mm:ss` text of each profile time, rounded half to even (`createTimeTable`).
    pub fn profile_time_texts(&self) -> [Option<String>; 4] {
        self.profile_times.map(|t| {
            t.map(|t| artisan_units::string_from_seconds(t.round_ties_even(), false))
        })
    }

    /// Text of each profile temperature, with the unit suffix (`createTempTable`).
    pub fn profile_temp_texts(&self) -> [Option<String>; 5] {
        let unit = self.unit;
        self.profile_temps.map(|t| {
            t.map(|t| {
                format!(
                    "{}{unit}",
                    artisan_pyliteral::float_repr(artisan_units::float2float(t, 1))
                )
            })
        })
    }

    /// Phase targets, or all unset when phases are disabled (`getTargetPhases`).
    pub(crate) fn phase_targets(&self) -> Result<PhaseTargets, TransposeError> {
        if self.phases_enabled {
            self.targets.phase_targets()
        } else {
            Ok(PhaseTargets::default())
        }
    }

    /// Profile time of a sample index, relative to the offset.
    pub(crate) fn event_rel_time(&self, idx: i64) -> Result<f64, TransposeError> {
        get_at(&self.timex, idx)
            .map(|t| t - self.offset)
            .ok_or(TransposeError::EventOutOfRange { index: idx })
    }

    /// Time targets derived from the phase targets (`getTargetPhasesTimes`):
    /// `[DRY END, FC START, None, DROP]`, with each unset target taken from the profile.
    ///
    /// The DROP percentage is applied as `FCs + pct * DROP / 100`, as the Python
    /// code does. The DRY and FCs percentages use the target drop time.
    pub(crate) fn phases_target_times(&self) -> Result<[Option<f64>; 4], TransposeError> {
        let ti = self.timeindex;
        let profile_dry = self.event_rel_time(ti[1])?;
        let profile_fcs = self.event_rel_time(ti[2])?;
        let profile_drop = self.event_rel_time(ti[6])?;
        let mut dry = profile_dry;
        let mut fcs = profile_fcs;
        let mut drop = profile_drop;
        let (mut dry_set, mut fcs_set, mut drop_set) = (false, false, false);
        let t = &self.targets;

        // DROP, relative to the profile FCs
        if !t.phase_time[2].is_empty() {
            if let Some(v) = parse_time(&t.phase_time[2]) {
                drop = fcs + v;
                drop_set = true;
            }
        } else if !t.phase_percent[2].is_empty() {
            let pct = parse_number(&t.phase_percent[2], "percentage")?;
            drop = fcs + (pct * drop) / 100.0;
            drop_set = true;
        }

        // DRY END, absolute, or a percentage of the target drop
        if !t.phase_time[0].is_empty() {
            if let Some(v) = parse_time(&t.phase_time[0]) {
                dry = v;
                dry_set = true;
            }
        } else if !t.phase_percent[0].is_empty() {
            let pct = parse_number(&t.phase_percent[0], "percentage")?;
            dry = (pct * drop) / 100.0;
            dry_set = true;
        }

        // FC START, relative to the target DRY END, or a percentage of the target drop
        if !t.phase_time[1].is_empty() {
            if let Some(v) = parse_time(&t.phase_time[1]) {
                fcs = dry + v;
                fcs_set = true;
            }
        } else if !t.phase_percent[1].is_empty() {
            let pct = parse_number(&t.phase_percent[1], "percentage")?;
            fcs = dry + (pct * drop) / 100.0;
            fcs_set = true;
        }

        Ok([
            Some(if dry_set { dry } else { profile_dry }),
            Some(if fcs_set { fcs } else { profile_fcs }),
            None,
            Some(if drop_set { drop } else { profile_drop }),
        ])
    }

    /// The segment that a sample index falls in. 0 is before DRY, then 1 after DRY,
    /// 2 after FCs, 3 after SCs and 4 after DROP.
    pub(crate) fn segment(&self, i: usize) -> usize {
        let ti = self.timeindex;
        let i = i64::try_from(i).unwrap_or(i64::MAX);
        if ti[6] > 0 && i >= ti[6] {
            4
        } else if ti[4] > 0 && i >= ti[4] {
            3
        } else if ti[2] > 0 && i >= ti[2] {
            2
        } else if ti[1] > 0 && i >= ti[1] {
            1
        } else {
            0
        }
    }
}

//! The comparison: the list of profiles, their colours and labels, alignment,
//! axis limits, the phase summary and the tooltip text.
//!
//! Python keeps the list in table order (`profiles` with `profileTable.visualRow`).
//! Here `profiles` is already in visual order, top profile first.

use crate::colors::{color_hex, tab10_colors};
use crate::format::{fmt_g, py_at};
use crate::profile::RoastProfile;
use crate::settings::CompareSettings;
use artisan_profile::Profile;
use artisan_units::float2float;
use std::path::Path;

/// Maximum number of profiles (`maxentries`).
pub const MAX_PROFILES: usize = 10;

/// Reasons a profile cannot be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CompareError {
    #[error("the comparison already holds {MAX_PROFILES} profiles")]
    Full,
    #[error("this profile is already in the comparison")]
    Duplicate,
    #[error("no colour is available")]
    NoColor,
}

/// One row of the phase summary (`getPhasesData`), bottom profile first.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseRow {
    pub label: String,
    /// CHARGE to DROP, seconds.
    pub total: f64,
    /// Drying, Maillard and development durations, seconds. Comparator-specific (see `getPhasesData`).
    pub phases: [f64; 3],
    pub active: bool,
    pub aligned: bool,
    /// `#rrggbb` of the profile colour.
    pub color: String,
    /// BT at DRY END, FC START and DROP. `-1` when unset.
    pub bt: [f64; 3],
    /// BT RoR at the same events. `-1` when unset.
    pub ror: [f64; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub settings: CompareSettings,
    /// Profiles in visual order, top first.
    pub profiles: Vec<RoastProfile>,
    /// Colours not in use, handed out front first; a deleted profile's colour goes to the back.
    pub available_colors: Vec<[f64; 4]>,
    /// Counter for default labels (`label_number`).
    pub label_number: u64,
    /// Position of the alignment line on the time axis; `None` when hidden.
    pub align_line: Option<f64>,
    /// Global curve visibility: ET, BT, DeltaET, DeltaBT, events.
    pub curve_visibility: [bool; 5],
}

impl Comparison {
    pub fn new(settings: CompareSettings) -> Self {
        Self {
            settings,
            profiles: Vec::new(),
            available_colors: tab10_colors(),
            label_number: 0,
            align_line: None,
            curve_visibility: [true; 5],
        }
    }

    /// Adds a profile at the bottom of the list (`addProfile`).
    ///
    /// `any_selected` says whether other profiles are selected in the table; the new
    /// profile starts inactive (gray) in that case. Unlike `addProfile`, this also checks
    /// the profile limit and rejects a second copy of the same file.
    pub fn add_profile(
        &mut self,
        profile: &Profile,
        filepath: &str,
        any_selected: bool,
    ) -> Result<usize, CompareError> {
        if self.profiles.len() >= MAX_PROFILES {
            return Err(CompareError::Full);
        }
        if self.profiles.iter().any(|p| p.filepath == filepath) {
            return Err(CompareError::Duplicate);
        }
        if self.available_colors.is_empty() {
            return Err(CompareError::NoColor);
        }
        let color = self.available_colors.remove(0);
        let mut rp = RoastProfile::new(profile, filepath, color, &self.settings);
        if rp.label.is_empty() {
            self.label_number += 1;
            rp.label = self.label_number.to_string();
        }
        rp.active = !any_selected;
        self.profiles.push(rp);
        Ok(self.profiles.len() - 1)
    }

    /// Removes the profiles at the given indices and returns their colours (`deleteProfiles`).
    pub fn delete_profiles(&mut self, indices: &[usize]) {
        let mut sorted: Vec<usize> = indices.to_vec();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        sorted.dedup();
        for i in sorted {
            if i < self.profiles.len() {
                let p = self.profiles.remove(i);
                self.available_colors.push(p.color);
            }
        }
    }

    /// Moves a profile to a new position in the visual order.
    pub fn move_profile(&mut self, from: usize, to: usize) {
        if from < self.profiles.len() && to < self.profiles.len() {
            let p = self.profiles.remove(from);
            self.profiles.insert(to, p);
        }
    }

    /// Recomputes every profile after a settings change (`recompute`).
    pub fn recompute(&mut self) {
        let s = &self.settings;
        for p in self.profiles.iter_mut() {
            p.recompute(s);
        }
    }

    /// Aligns every profile to the top one (`realign`).
    ///
    /// If the top profile has no reference point for the chosen event, the alignment
    /// line is hidden and the other profiles keep their previous alignment, as in Python.
    pub fn realign(&mut self) {
        if self.profiles.is_empty() {
            self.align_line = None;
            return;
        }
        let ev = self.settings.align_event;
        let (bbp, roast) = (self.settings.compare_bbp, self.settings.compare_roast);

        // The top profile is shifted so that its CHARGE (or first reading) is at 0.
        let delta = self.profiles[0].start_time();
        {
            let top = &mut self.profiles[0];
            top.timeoffset = delta;
            top.aligned = true;
            top.min_time = if bbp { top.first_time() - delta } else { 0.0 };
            top.max_time = if roast { top.end_time() - delta } else { 0.0 };
        }

        let top = &self.profiles[0];
        let top_tp = top.tp;
        let top_ti = top.timeindex;
        let ref_time = match ev {
            0 => Some(0.0),
            1 => Some(top_tp),
            k if (2..=7).contains(&k) && top_ti[k - 1] > 0 => {
                py_at(&top.timex, top_ti[k - 1]).map(|t| t - delta)
            }
            _ => None,
        };
        let Some(ref_time) = ref_time else {
            self.align_line = None;
            return;
        };
        self.align_line = self.profiles.iter().any(|p| p.visible).then_some(ref_time);

        let top_has_no_tp = top_tp == 0.0;
        for i in 1..self.profiles.len() {
            let p = &self.profiles[i];
            let event_time = if ev == 0 && p.timeindex[0] != -1 {
                py_at(&p.timex, p.timeindex[0])
            } else if ev == 1 && p.tp > 0.0 {
                let p_offset = if p.timeindex[0] > -1 {
                    py_at(&p.timex, p.timeindex[0]).unwrap_or(0.0)
                } else {
                    0.0
                };
                Some(p.tp + p_offset)
            } else if (2..=7).contains(&ev) && p.timeindex[ev - 1] > 0 {
                py_at(&p.timex, p.timeindex[ev - 1])
            } else if ev == 0
                || (ev == 1 && top_has_no_tp)
                || ((2..=7).contains(&ev) && top_ti[ev - 1] == 0)
            {
                // Align to CHARGE, or to the first reading when CHARGE is unset.
                if p.timeindex[0] != -1 {
                    py_at(&p.timex, p.timeindex[0])
                } else {
                    py_at(&p.timex, 0)
                }
            } else {
                None
            };
            let p = &mut self.profiles[i];
            let Some(et) = event_time else {
                p.aligned = false;
                continue;
            };
            p.timeoffset = et - ref_time;
            p.aligned = true;
            p.min_time = ref_time - et + if bbp { p.first_time() } else { p.start_time() };
            let right = if roast { p.end_time() } else { p.start_time() };
            p.max_time = right - et + ref_time;
        }
    }

    /// Time axis limits from the aligned profiles (`autoTimeLimits`), or `None` when
    /// auto-scaling is off or nothing is aligned. The range is padded by 1/16 before and 1/10 after.
    pub fn auto_time_limits(&self) -> Option<(f64, f64)> {
        if !self.settings.auto_timex {
            return None;
        }
        let shown: Vec<&RoastProfile> =
            self.profiles.iter().filter(|p| p.visible && p.aligned).collect();
        let mut min: Option<f64> = None;
        let mut max: Option<f64> = None;
        for p in &shown {
            min = Some(min.map_or(p.min_time, |m| m.min(p.min_time)));
            max = Some(max.map_or(p.max_time, |m| m.max(p.max_time)));
        }
        let (min, max) = (min?, max?);
        let period = max - min;
        Some((min - 1.0 / 16.0 * period, max + 1.0 / 10.0 * period))
    }

    /// Upper limit of the RoR axis (`updateDeltaLimits`): the largest visible RoR maximum
    /// of the shown curves, truncated and increased by one. `None` when auto-scaling is
    /// off or no maximum is positive.
    pub fn delta_axis_top(&self) -> Option<i64> {
        let s = &self.settings;
        if !(s.auto_delta_et || s.auto_delta_bt) {
            return None;
        }
        let det = self.curve_visibility[2];
        let dbt = self.curve_visibility[3];
        let mut dmax = 0.0_f64;
        for p in self.profiles.iter().filter(|p| p.visible && p.aligned) {
            let use_et = (det && s.auto_delta_et) || (det && !dbt && s.auto_delta_bt);
            let use_bt = (dbt && s.auto_delta_bt) || (dbt && !det && s.auto_delta_et);
            if use_et && p.max_delta_et > dmax {
                dmax = p.max_delta_et;
            }
            if use_bt && p.max_delta_bt > dmax {
                dmax = p.max_delta_bt;
            }
        }
        (dmax > 0.0).then(|| dmax as i64 + 1)
    }

    /// Phase summary of the visible profiles (`getPhasesData`), bottom profile first.
    pub fn phase_rows(&self) -> Vec<PhaseRow> {
        self.profiles
            .iter()
            .rev()
            .filter(|p| p.visible)
            .map(phase_row)
            .collect()
    }

    /// Tooltip text for one profile (`renderToolTip`).
    pub fn tooltip(&self, p: &RoastProfile) -> String {
        tooltip_text(p, &self.settings)
    }
}

fn phase_row(p: &RoastProfile) -> PhaseRow {
    let ti = p.timeindex;
    let len = p.timex.len() as i64;
    let start_idx = if ti[0] != -1 { ti[0] } else { 0 };
    let start = py_at(&p.timex, start_idx).unwrap_or(0.0);
    let total = if ti[6] != 0 {
        py_at(&p.timex, ti[6]).unwrap_or(0.0) - start
    } else {
        p.timex.last().map_or(0.0, |last| last - start)
    };
    let dry = if len > ti[1] && ti[1] > 0 { p.timex[ti[1] as usize] - start } else { 0.0 };
    let fcs = if len > ti[2] && ti[2] > 0 { p.timex[ti[2] as usize] - start } else { 0.0 };
    let p1 = dry;
    let p3 = if fcs != 0.0 { total - fcs } else { 0.0 };
    let p2 = if p1 != 0.0 && p3 != 0.0 { total - p1 - p3 } else { 0.0 };

    let bt_len = p.temp2.len() as i64;
    let t1 = if bt_len > ti[1] && ti[1] > 0 { p.temp2[ti[1] as usize] } else { -1.0 };
    let t2 = if bt_len > ti[2] && ti[2] > 0 { p.temp2[ti[2] as usize] } else { -1.0 };
    let t3 = if bt_len > ti[6] && ti[6] > 0 {
        p.temp2[ti[6] as usize]
    } else {
        p.temp2.last().copied().unwrap_or(-1.0)
    };

    let mut ror = [-1.0_f64; 3];
    let d_len = p.delta2.len() as i64;
    let at = |i: i64| -> f64 {
        if i != 0 && d_len > i {
            py_at(&p.delta2, i).flatten().unwrap_or(-1.0)
        } else {
            -1.0
        }
    };
    ror[0] = at(ti[1]);
    ror[1] = at(ti[2]);
    ror[2] = if ti[6] != 0 && d_len > ti[6] {
        py_at(&p.delta2, ti[6]).flatten().unwrap_or(-1.0)
    } else {
        p.delta2.last().copied().flatten().unwrap_or(-1.0)
    };

    PhaseRow {
        label: p.label.clone(),
        total,
        phases: [p1, p2, p3],
        active: p.active,
        aligned: p.aligned,
        color: color_hex(p.color),
        bt: [t1, t2, t3],
        ror,
    }
}

/// Port of `renderToolTip`. Each block is separated from the previous one by a line
/// break, or by ", " when the two share a line.
fn tooltip_text(p: &RoastProfile, s: &CompareSettings) -> String {
    let m = &p.metadata;
    let file = Path::new(&p.filepath)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut t = format!("{file}\n-\n");
    if let Some(d) = &m.roast_date {
        t.push_str(d);
    }
    if let Some(d) = &m.roast_of_the_day {
        t.push('\n');
        t.push_str(d);
    }
    if let Some(w) = &m.weight {
        t.push('\n');
        t.push_str(w);
    }
    if let Some(b) = &m.beans {
        if m.weight.is_some() {
            t.push(' ');
        } else {
            t.push('\n');
        }
        t.push_str(b.trim());
        if let Some(mg) = m.moisture_greens {
            t.push_str(&format!(" ({}%)", fmt_g(float2float(mg, s.percent_decimals))));
        }
    }
    t.push('\n');
    if let Some(a) = &m.ambient_temp {
        t.push('\n');
        t.push_str(a);
    }
    if let Some(h) = &m.ambient_humidity {
        t.push_str(if m.ambient_temp.is_some() { ", " } else { "\n" });
        t.push_str(h);
    }
    if let Some(pr) = &m.ambient_pressure {
        let shared = m.ambient_temp.is_some() || m.ambient_humidity.is_some();
        t.push_str(if shared { ", " } else { "\n" });
        t.push_str(pr);
    }
    if let Some(wl) = &m.weight_loss {
        t.push('\n');
        t.push_str(wl);
    }
    if let Some(gc) = &m.ground_color {
        t.push_str(if m.weight_loss.is_some() { ", " } else { "\n" });
        t.push_str(gc);
    }
    if let Some(auc) = &m.auc {
        let shared = m.weight_loss.is_some() || m.ground_color.is_some();
        t.push_str(if shared { ", " } else { "\n" });
        t.push_str(auc);
    }
    if let Some(n) = &m.roasting_notes {
        t.push('\n');
        t.push_str(n.trim());
    }
    if let Some(n) = &m.cupping_notes {
        t.push('\n');
        t.push_str(n.trim());
    }
    t.trim().to_string()
}

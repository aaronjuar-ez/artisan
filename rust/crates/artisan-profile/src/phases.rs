//! Roast phase durations and shares, as Artisan's statistics report them
//! (`canvas.py` `calcStatistics`; percentages as `int(round(phase*100/total))`).

use crate::util::round_even;
use crate::Profile;

/// Drying, Maillard and development phases of a roast. Artisan's phase dialog
/// calls the last one "Finishing"; it spans FC START to DROP.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoastPhases {
    /// Total roast time, CHARGE to DROP (seconds).
    pub total_s: f64,
    /// CHARGE to DRY END (seconds).
    pub drying_s: f64,
    /// DRY END to FC START (seconds).
    pub maillard_s: f64,
    /// FC START to DROP (seconds).
    pub development_s: f64,
    /// Drying share of the total roast time, rounded to a whole percent.
    pub drying_pct: i64,
    /// Maillard share of the total roast time, rounded to a whole percent.
    pub maillard_pct: i64,
    /// Development share of the total roast time, rounded to a whole percent.
    pub development_pct: i64,
}

fn pct(part: f64, total: f64) -> i64 {
    round_even(part * 100.0 / total) as i64
}

impl Profile {
    /// Phase durations and percentages, or `None` if the roast is incomplete
    /// (needs CHARGE, DRY END, FC START and DROP).
    pub fn phases(&self) -> Option<RoastPhases> {
        let c = self.computed();
        let total_s = c.totaltime.filter(|t| *t != 0.0)?;
        let drying_s = c.dryphasetime?;
        let maillard_s = c.midphasetime?;
        let development_s = c.finishphasetime?;
        Some(RoastPhases {
            total_s,
            drying_s,
            maillard_s,
            development_s,
            drying_pct: pct(drying_s, total_s),
            maillard_pct: pct(maillard_s, total_s),
            development_pct: pct(development_s, total_s),
        })
    }
}

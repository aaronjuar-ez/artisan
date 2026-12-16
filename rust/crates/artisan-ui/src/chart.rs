//! Chart geometry that does not depend on egui: how temperature and RoR share
//! one plot, where ticks go, and how series become plot points.
//!
//! Temperatures use the plot's y values directly. RoR is drawn in a band below
//! the temperature range and mapped linearly into it; the right-hand axis
//! labels that band with rate values.

/// Layout of the shared y axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartLayout {
    /// Bottom of the temperature zone (plot units, degrees).
    pub temp_lo: f64,
    /// Top of the temperature zone.
    pub temp_hi: f64,
    /// Vertical gap between the RoR band and the temperature zone.
    pub gap: f64,
    /// Height of the RoR band.
    pub band: f64,
    /// Lowest RoR shown (0 or below when the curve dips negative).
    pub ror_lo: f64,
    /// Highest RoR shown.
    pub ror_hi: f64,
}

const TEMP_STEPS: [f64; 6] = [5.0, 10.0, 20.0, 25.0, 50.0, 100.0];
const ROR_CANDIDATES: [f64; 11] = [5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0, 60.0, 80.0, 100.0];

impl ChartLayout {
    /// Builds the layout from the data ranges. Missing ranges fall back to a
    /// typical roast: 0..250 degrees and 0..20 degrees per minute.
    pub fn new(temp: Option<(f64, f64)>, ror: Option<(f64, f64)>) -> Self {
        let (tmin, tmax) = temp
            .filter(|(a, b)| a.is_finite() && b.is_finite())
            .unwrap_or((0.0, 250.0));
        let temp_lo = (((tmin - 5.0).max(0.0)) / 10.0).floor() * 10.0;
        let temp_hi = (((tmax + 5.0) / 10.0).ceil() * 10.0).max(temp_lo + 10.0);
        let span = temp_hi - temp_lo;

        let (rmin, rmax) = ror
            .filter(|(a, b)| a.is_finite() && b.is_finite())
            .unwrap_or((0.0, 20.0));
        let ror_lo = rmin.min(0.0).floor();
        let ror_hi = ror_ceiling(rmax.max(5.0));

        ChartLayout {
            temp_lo,
            temp_hi,
            gap: span * 0.04,
            band: span * 0.25,
            ror_lo,
            ror_hi,
        }
    }

    /// Bottom of the RoR band.
    pub fn ror_base(&self) -> f64 {
        self.temp_lo - self.gap - self.band
    }

    /// Plot y range `(bottom, top)` that covers both zones.
    pub fn y_bounds(&self) -> (f64, f64) {
        (self.ror_base(), self.temp_hi)
    }

    /// Maps a rate of rise to plot y.
    pub fn ror_to_y(&self, ror: f64) -> f64 {
        let frac = (ror - self.ror_lo) / (self.ror_hi - self.ror_lo);
        self.ror_base() + frac * self.band
    }

    /// Maps plot y in the RoR band back to a rate of rise.
    pub fn y_to_ror(&self, y: f64) -> f64 {
        let frac = (y - self.ror_base()) / self.band;
        self.ror_lo + frac * (self.ror_hi - self.ror_lo)
    }

    /// True if plot y belongs to the temperature zone (left axis).
    pub fn in_temp_zone(&self, y: f64) -> bool {
        y >= self.temp_lo - self.gap / 2.0
    }

    /// True if plot y belongs to the RoR band (right axis).
    pub fn in_ror_zone(&self, y: f64) -> bool {
        y < self.temp_lo - self.gap / 2.0 && y >= self.ror_base() - self.gap / 2.0
    }

    /// Temperature tick values inside the temperature zone.
    pub fn temp_ticks(&self) -> Vec<f64> {
        ticks(self.temp_lo, self.temp_hi, self.temp_step())
    }

    /// Rate tick values inside the RoR band, as rate values (not plot y).
    pub fn ror_ticks(&self) -> Vec<f64> {
        ticks(self.ror_lo, self.ror_hi, self.ror_step())
    }

    /// Step between temperature ticks.
    pub fn temp_step(&self) -> f64 {
        let span = self.temp_hi - self.temp_lo;
        TEMP_STEPS.into_iter().find(|s| span / s <= 8.0).unwrap_or(100.0)
    }

    /// Step between rate ticks.
    pub fn ror_step(&self) -> f64 {
        if self.ror_hi - self.ror_lo <= 30.0 { 5.0 } else { 10.0 }
    }

    /// Horizontal grid lines for the shared y axis as `(plot y, step size)`.
    /// Step sizes are in plot units so lines of one zone have equal thickness.
    pub fn y_marks(&self) -> Vec<(f64, f64)> {
        let temp_step = self.temp_step();
        let ror_step = self.ror_step() / (self.ror_hi - self.ror_lo) * self.band;
        let temps = self.temp_ticks().into_iter().map(|v| (v, temp_step));
        let rors = self.ror_ticks().into_iter().map(|r| (self.ror_to_y(r), ror_step));
        temps.chain(rors).collect()
    }
}

/// Smallest candidate rate at or above `x`, rounded up to 10 beyond the table.
fn ror_ceiling(x: f64) -> f64 {
    ROR_CANDIDATES
        .into_iter()
        .find(|&c| c >= x)
        .unwrap_or_else(|| (x / 10.0).ceil() * 10.0)
}

/// Multiples of `step` within `lo..=hi`.
fn ticks(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let first = (lo / step).ceil() as i64;
    let last = (hi / step).floor() as i64;
    (first..=last).map(|k| k as f64 * step).collect()
}

/// Turns parallel `t` and `v` slices into plot points mapped through `map`,
/// split into separate runs at non-finite values so a line is never drawn
/// across a gap (e.g. RoR blanked out after CHARGE).
pub fn series_segments(t: &[f64], v: &[f64], map: impl Fn(f64) -> f64) -> Vec<Vec<[f64; 2]>> {
    let mut out: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut run: Vec<[f64; 2]> = Vec::new();
    for (&x, &y) in t.iter().zip(v) {
        if x.is_finite() && y.is_finite() {
            run.push([x, map(y)]);
        } else if !run.is_empty() {
            out.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

/// Time-axis grid marks in seconds: whole-minute steps chosen so there are at
/// most about `max_marks` labels across `[xmin, xmax]`.
pub fn time_marks(xmin: f64, xmax: f64, max_marks: usize) -> Vec<(f64, f64)> {
    let span = (xmax - xmin).max(1.0);
    let step = [30.0, 60.0, 120.0, 180.0, 300.0, 600.0, 900.0, 1800.0, 3600.0]
        .into_iter()
        .find(|s| span / s <= max_marks as f64)
        .unwrap_or(3600.0);
    let first = (xmin / step).ceil() as i64;
    let last = (xmax / step).floor() as i64;
    (first..=last).map(|k| (k as f64 * step, step)).collect()
}

/// Vertical slot (0, 1, 2, ...) for each event label, so labels closer than
/// `min_gap` seconds are stacked instead of overlapping. `times` must be sorted.
pub fn label_rows(times: &[f64], min_gap: f64) -> Vec<usize> {
    let mut rows = Vec::with_capacity(times.len());
    let mut last_in_row: Vec<f64> = Vec::new();
    for &t in times {
        let row = last_in_row
            .iter()
            .position(|&prev| t - prev >= min_gap)
            .unwrap_or(last_in_row.len());
        if row == last_in_row.len() {
            last_in_row.push(t);
        } else {
            last_in_row[row] = t;
        }
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod layout_helper_tests {
    use super::*;

    #[test]
    fn segments_split_at_gaps() {
        let t = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
        let v = [1.0, 2.0, f64::NAN, f64::NAN, 5.0, 6.0];
        let s = series_segments(&t, &v, |y| y);
        assert_eq!(s, vec![vec![[0.0, 1.0], [1.0, 2.0]], vec![[4.0, 5.0], [5.0, 6.0]]]);
        assert!(series_segments(&t, &[f64::NAN; 6], |y| y).is_empty());
    }

    #[test]
    fn time_marks_are_whole_minutes() {
        let m = time_marks(-840.0, 900.0, 12);
        assert!(m.len() <= 12 && m.len() >= 5, "{m:?}");
        assert!(m.iter().all(|(v, s)| (v / s).fract() == 0.0 && s % 60.0 == 0.0));
        assert!(m.iter().any(|(v, _)| *v == 0.0), "00:00 is a mark");
    }

    #[test]
    fn close_labels_are_stacked() {
        // FC START at 518 s and DROP at 617 s are 99 s apart; with a 120 s gap they stack.
        assert_eq!(label_rows(&[0.0, 258.0, 518.0, 617.0], 120.0), vec![0, 0, 0, 1]);
        assert_eq!(label_rows(&[0.0, 300.0], 120.0), vec![0, 0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperature_zone_is_rounded_outward() {
        let l = ChartLayout::new(Some((23.0, 212.0)), Some((0.0, 18.0)));
        assert_eq!(l.temp_lo, 10.0);
        assert_eq!(l.temp_hi, 220.0);
    }

    #[test]
    fn ror_band_sits_below_temperatures() {
        let l = ChartLayout::new(Some((50.0, 200.0)), Some((0.0, 20.0)));
        assert!(l.ror_base() + l.band < l.temp_lo);
        assert!(l.in_temp_zone(l.temp_lo + 1.0));
        assert!(!l.in_temp_zone(l.temp_lo - l.gap));
        assert!(l.in_ror_zone(l.ror_base() + 0.1));
        assert!(!l.in_ror_zone(l.temp_lo + 1.0));
    }

    #[test]
    fn ror_mapping_round_trips() {
        let l = ChartLayout::new(Some((50.0, 200.0)), Some((-2.0, 18.0)));
        for r in [-2.0, 0.0, 7.5, 18.0] {
            let back = l.y_to_ror(l.ror_to_y(r));
            assert!((back - r).abs() < 1e-9, "{r} -> {back}");
        }
        assert!((l.ror_to_y(l.ror_lo) - l.ror_base()).abs() < 1e-9);
    }

    #[test]
    fn ror_ceiling_uses_candidates() {
        let l = ChartLayout::new(None, Some((0.0, 17.0)));
        assert_eq!(l.ror_hi, 20.0);
        let l = ChartLayout::new(None, Some((0.0, 140.0)));
        assert_eq!(l.ror_hi, 140.0);
        assert_eq!(l.ror_lo, 0.0);
    }

    #[test]
    fn negative_ror_extends_the_band_down() {
        let l = ChartLayout::new(None, Some((-6.0, 12.0)));
        assert_eq!(l.ror_lo, -6.0);
    }

    #[test]
    fn ticks_are_multiples_inside_range() {
        let l = ChartLayout::new(Some((23.0, 212.0)), Some((0.0, 18.0)));
        let t = l.temp_ticks();
        assert!(t.iter().all(|&v| v >= l.temp_lo && v <= l.temp_hi));
        assert!(t.contains(&50.0) || t.contains(&100.0));
        assert_eq!(l.ror_ticks(), vec![0.0, 5.0, 10.0, 15.0, 20.0]);
    }

    #[test]
    fn missing_ranges_fall_back_to_defaults() {
        let l = ChartLayout::new(None, None);
        assert_eq!((l.temp_lo, l.temp_hi), (0.0, 260.0));
        assert_eq!(l.ror_hi, 20.0);
    }

    #[test]
    fn series_skips_non_finite_and_maps() {
        let segs = series_segments(&[0.0, 1.0, 2.0], &[10.0, f64::NAN, 30.0], |y| y * 2.0);
        assert_eq!(segs, vec![vec![[0.0, 20.0]], vec![[2.0, 60.0]]]);
    }
}

//! Pure rules for the designer view: coordinate mapping, hit-testing, the limits that keep
//! control points in order, and small text and value helpers. Nothing here depends on egui.

use artisan_designer::Curves;
use artisan_units::{from_c_to_f_strict, from_f_to_c_strict};

/// Closest two control points may be, in seconds.
///
/// The model's `move_point` spreads out points that are less than 10 s apart, which would move
/// neighbours the user did not touch. The editor keeps points apart instead. The small excess
/// over 10 keeps floating-point rounding from tripping that check.
pub const MIN_POINT_GAP: f64 = 10.001;

/// Radius in screen pixels within which the pointer grabs a control point.
pub const HIT_RADIUS_PX: f32 = 8.0;

/// Maps plot coordinates to screen pixels and back. The screen y axis points down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewMap {
    x: (f64, f64),
    y: (f64, f64),
    /// Screen rectangle of the plot frame as `[left, top, right, bottom]`.
    frame: [f32; 4],
}

impl ViewMap {
    /// Creates a map from data ranges `(min, max)` and a screen frame `[left, top, right, bottom]`.
    pub fn new(x: (f64, f64), y: (f64, f64), frame: [f32; 4]) -> Self {
        ViewMap { x, y, frame }
    }

    /// Screen position of a plot coordinate.
    pub fn to_px(&self, x: f64, y: f64) -> [f32; 2] {
        let [left, top, right, bottom] = self.frame;
        let fx = (x - self.x.0) / span(self.x);
        let fy = (y - self.y.0) / span(self.y);
        [left + fx as f32 * (right - left), bottom - fy as f32 * (bottom - top)]
    }

    /// Plot coordinate of a screen position.
    pub fn to_data(&self, p: [f32; 2]) -> (f64, f64) {
        let [left, top, right, bottom] = self.frame;
        let fx = f64::from((p[0] - left) / nonzero(right - left));
        let fy = f64::from((bottom - p[1]) / nonzero(bottom - top));
        (self.x.0 + fx * span(self.x), self.y.0 + fy * span(self.y))
    }

    /// True if the screen position lies inside the frame (edges included).
    pub fn contains(&self, p: [f32; 2]) -> bool {
        let [left, top, right, bottom] = self.frame;
        p[0] >= left && p[0] <= right && p[1] >= top && p[1] <= bottom
    }
}

fn span(range: (f64, f64)) -> f64 {
    nonzero_f64(range.1 - range.0)
}

fn nonzero_f64(v: f64) -> f64 {
    if v.abs() < 1e-12 {
        1.0
    } else {
        v
    }
}

fn nonzero(v: f32) -> f32 {
    if v.abs() < 1e-6 {
        1.0
    } else {
        v
    }
}

/// The candidate closest to `pointer` within `radius` pixels, or `None`. Ties go to the first.
pub fn nearest_within<T: Copy>(candidates: &[([f32; 2], T)], pointer: [f32; 2], radius: f32) -> Option<T> {
    let r2 = radius * radius;
    candidates
        .iter()
        .map(|(p, t)| {
            let (dx, dy) = (p[0] - pointer[0], p[1] - pointer[1]);
            (dx * dx + dy * dy, *t)
        })
        .filter(|(d2, _)| *d2 <= r2)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t)
}

/// Allowed time range `(lo, hi)` for control point `index`, given its neighbours.
pub fn time_limits(timex: &[f64], index: usize) -> (f64, f64) {
    let lo = if index > 0 { timex[index - 1] + MIN_POINT_GAP } else { f64::NEG_INFINITY };
    let hi = if index + 1 < timex.len() { timex[index + 1] - MIN_POINT_GAP } else { f64::INFINITY };
    (lo, hi)
}

/// Moves a requested time for control point `index` into its allowed range. If the neighbours
/// are already closer than the gap, the point keeps its current time.
pub fn clamp_time(timex: &[f64], index: usize, x: f64) -> f64 {
    let current = timex[index];
    if !x.is_finite() {
        return current;
    }
    let (lo, hi) = time_limits(timex, index);
    if lo > hi {
        return current;
    }
    x.max(lo).min(hi)
}

/// Moves a requested temperature into the temperature zone `(lo, hi)`.
pub fn clamp_temp(y: f64, zone: (f64, f64)) -> f64 {
    if !y.is_finite() {
        return zone.0;
    }
    y.max(zone.0).min(zone.1)
}

/// True if a new point at time `x` keeps the required gap to every existing point.
pub fn can_insert_time(timex: &[f64], x: f64) -> bool {
    x.is_finite() && timex.iter().all(|t| (t - x).abs() >= MIN_POINT_GAP)
}

/// Parses `mm:ss`, `m:ss` or plain seconds, with an optional leading minus. Seconds in
/// `mm:ss` must be below 60.
pub fn parse_mmss(text: &str) -> Option<f64> {
    let t = text.trim();
    let (negative, body) = match t.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, t),
    };
    let secs = match body.split_once(':') {
        Some((m, s)) => {
            let minutes: u32 = m.trim().parse().ok()?;
            let seconds: f64 = s.trim().parse().ok()?;
            if !(0.0..60.0).contains(&seconds) {
                return None;
            }
            f64::from(minutes) * 60.0 + seconds
        }
        None => body.parse::<f64>().ok()?,
    };
    if !secs.is_finite() {
        return None;
    }
    Some(if negative { -secs } else { secs })
}

/// Converts a temperature between `'C'` and `'F'`. Other pairs return the value unchanged.
pub fn convert_temp(value: f64, from: char, to: char) -> f64 {
    match (from, to) {
        ('C', 'F') => from_c_to_f_strict(value),
        ('F', 'C') => from_f_to_c_strict(value),
        _ => value,
    }
}

/// Values of the curves at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Readout {
    /// Sample time in seconds.
    pub time: f64,
    /// ET at `time`.
    pub et: f64,
    /// BT at `time`.
    pub bt: f64,
    /// Designed BT rate of rise in degrees per minute at `time`.
    pub ror: f64,
}

/// The sample nearest to time `t`, or `None` if there are no samples.
pub fn readout_at(curves: &Curves, t: f64) -> Option<Readout> {
    let (i, _) = curves
        .times
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - t).abs().total_cmp(&(b.1 - t).abs()))?;
    Some(Readout {
        time: *curves.times.get(i)?,
        et: *curves.et.get(i)?,
        bt: *curves.bt.get(i)?,
        ror: *curves.bt_ror.get(i)?,
    })
}

/// Range `(min, max)` of the finite values, or `None` if there are none.
pub fn finite_range(values: impl IntoIterator<Item = f64>) -> Option<(f64, f64)> {
    values
        .into_iter()
        .filter(|v| v.is_finite())
        .fold(None, |acc, v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
        })
}

/// Horizontal range for the plot: the times with a margin on each side. The margin holds the
/// RoR band's tick labels clear of the CHARGE and DROP lines.
pub fn time_range(times: &[f64]) -> (f64, f64) {
    match finite_range(times.iter().copied()) {
        Some((lo, hi)) if hi > lo => {
            let pad = (hi - lo) * 0.06;
            (lo - pad, hi + pad)
        }
        _ => (-1.0, 1.0),
    }
}

/// Step between labelled rate ticks in the RoR band: the smallest of a few round steps that
/// leaves at most four labels across `span` degrees per minute.
pub fn band_label_step(span: f64) -> f64 {
    let mut magnitude = 1.0;
    loop {
        for m in [1.0, 2.0, 5.0] {
            let step = m * magnitude;
            if span / step <= 4.0 {
                return step;
            }
        }
        magnitude *= 10.0;
    }
}

/// Rate values that get a label in the RoR band, the multiples of [`band_label_step`] in `lo..=hi`.
pub fn band_label_ticks(lo: f64, hi: f64) -> Vec<f64> {
    if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) {
        return Vec::new();
    }
    let step = band_label_step(hi - lo);
    let first = (lo / step).ceil() as i64;
    let last = (hi / step).floor() as i64;
    (first..=last).map(|k| k as f64 * step).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_labels_are_sparse_round_values() {
        assert_eq!(band_label_step(15.0), 5.0);
        assert_eq!(band_label_step(0.5), 1.0);
        assert_eq!(band_label_step(210.0), 100.0, "50 would give 4.2 labels, over the cap");
        assert_eq!(band_label_ticks(-150.0, 60.0), vec![-100.0, 0.0]);
        assert!(band_label_ticks(3.0, 3.0).is_empty());
        let t = band_label_ticks(0.0, 2000.0);
        assert!(t.len() <= 5, "{t:?}");
        assert!(band_label_ticks(0.0, 1e6).len() <= 5);
    }

    fn map() -> ViewMap {
        // x: -200..1000 over 1200 px; y: 0..250 over 250 px, screen y down
        ViewMap::new((-200.0, 1000.0), (0.0, 250.0), [0.0, 0.0, 1200.0, 250.0])
    }

    #[test]
    fn view_map_maps_and_inverts() {
        let m = map();
        assert_eq!(m.to_px(-200.0, 250.0), [0.0, 0.0]);
        assert_eq!(m.to_px(1000.0, 0.0), [1200.0, 250.0]);
        assert_eq!(m.to_px(400.0, 125.0), [600.0, 125.0]);
        let (x, y) = m.to_data([600.0, 125.0]);
        assert!((x - 400.0).abs() < 1e-3 && (y - 125.0).abs() < 1e-3);
    }

    #[test]
    fn view_map_round_trips_and_contains() {
        let m = map();
        for (x, y) in [(0.0, 10.0), (123.5, 240.25), (999.0, 1.0)] {
            let (bx, by) = m.to_data(m.to_px(x, y));
            assert!((bx - x).abs() < 1e-3 && (by - y).abs() < 1e-3);
        }
        assert!(m.contains([0.0, 0.0]));
        assert!(!m.contains([-0.5, 10.0]));
        assert!(!m.contains([10.0, 251.0]));
    }

    #[test]
    fn nearest_within_picks_closest_inside_radius() {
        let c = [([10.0, 10.0], 'a'), ([12.0, 10.0], 'b'), ([50.0, 50.0], 'c')];
        assert_eq!(nearest_within(&c, [11.0, 10.0], 8.0), Some('a'));
        assert_eq!(nearest_within(&c, [13.0, 10.0], 8.0), Some('b'));
        assert_eq!(nearest_within(&c, [30.0, 30.0], 8.0), None);
        assert_eq!(nearest_within(&c, [49.0, 50.0], 8.0), Some('c'));
    }

    #[test]
    fn clamp_time_respects_neighbours_and_gap() {
        let t = [0.0, 100.0, 300.0];
        // middle point: between 0 and 300, each side kept MIN_POINT_GAP away
        assert!((clamp_time(&t, 1, 50.0) - 50.0).abs() < 1e-9);
        assert!((clamp_time(&t, 1, -40.0) - MIN_POINT_GAP).abs() < 1e-9);
        assert!((clamp_time(&t, 1, 999.0) - (300.0 - MIN_POINT_GAP)).abs() < 1e-9);
        // first and last points are only limited on the inside
        assert_eq!(clamp_time(&t, 0, -500.0), -500.0);
        assert_eq!(clamp_time(&t, 2, 5000.0), 5000.0);
        assert!(clamp_time(&t, 2, 5000.0) > 300.0);
        // non-finite requests keep the current time
        assert_eq!(clamp_time(&t, 1, f64::NAN), 100.0);
    }

    #[test]
    fn clamp_time_keeps_point_when_neighbours_too_close() {
        let t = [0.0, 5.0, 8.0];
        assert_eq!(clamp_time(&t, 1, 6.0), 5.0);
    }

    #[test]
    fn clamp_temp_limits_to_zone() {
        assert_eq!(clamp_temp(300.0, (100.0, 240.0)), 240.0);
        assert_eq!(clamp_temp(-3.0, (100.0, 240.0)), 100.0);
        assert_eq!(clamp_temp(150.0, (100.0, 240.0)), 150.0);
        assert_eq!(clamp_temp(f64::NAN, (100.0, 240.0)), 100.0);
    }

    #[test]
    fn insert_needs_gap_to_all_points() {
        let t = [0.0, 100.0];
        assert!(can_insert_time(&t, 50.0));
        assert!(!can_insert_time(&t, 105.0));
        assert!(!can_insert_time(&t, 95.0));
        assert!(!can_insert_time(&t, f64::INFINITY));
    }

    #[test]
    fn parse_mmss_accepts_clock_and_seconds() {
        assert_eq!(parse_mmss("04:00"), Some(240.0));
        assert_eq!(parse_mmss(" 4:05.5 "), Some(245.5));
        assert_eq!(parse_mmss("90"), Some(90.0));
        assert_eq!(parse_mmss("-00:12"), Some(-12.0));
        assert_eq!(parse_mmss("1:75"), None);
        assert_eq!(parse_mmss(""), None);
        assert_eq!(parse_mmss("nan"), None);
        assert_eq!(parse_mmss("a:b"), None);
    }

    #[test]
    fn convert_temp_round_trips() {
        assert!((convert_temp(230.0, 'C', 'F') - 446.0).abs() < 1e-9);
        assert!((convert_temp(446.0, 'F', 'C') - 230.0).abs() < 1e-9);
        assert_eq!(convert_temp(12.0, 'C', 'C'), 12.0);
    }

    #[test]
    fn readout_picks_nearest_sample() {
        let c = Curves {
            times: vec![0.0, 2.0, 4.0],
            et: vec![10.0, 20.0, 30.0],
            bt: vec![11.0, 21.0, 31.0],
            et_ror: vec![0.0; 3],
            bt_ror: vec![5.0, 6.0, 7.0],
        };
        let r = readout_at(&c, 2.9).unwrap();
        assert_eq!((r.time, r.et, r.bt, r.ror), (2.0, 20.0, 21.0, 6.0));
        let empty = Curves { times: vec![], et: vec![], bt: vec![], et_ror: vec![], bt_ror: vec![] };
        assert_eq!(readout_at(&empty, 1.0), None);
    }

    #[test]
    fn finite_range_skips_nan_and_time_range_pads() {
        assert_eq!(finite_range([f64::NAN, 3.0, -1.0, 7.0]), Some((-1.0, 7.0)));
        assert_eq!(finite_range([f64::NAN]), None);
        let (lo, hi) = time_range(&[0.0, 100.0]);
        assert!(lo < 0.0 && hi > 100.0);
        assert_eq!(time_range(&[5.0]), (-1.0, 1.0));
    }
}

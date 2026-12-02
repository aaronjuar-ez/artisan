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

/// Horizontal range for the plot: the times with a 2% margin on each side.
pub fn time_range(times: &[f64]) -> (f64, f64) {
    match finite_range(times.iter().copied()) {
        Some((lo, hi)) if hi > lo => {
            let pad = (hi - lo) * 0.02;
            (lo - pad, hi + pad)
        }
        _ => (-1.0, 1.0),
    }
}

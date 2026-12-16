//! Temperature projections of the live ET/BT curves, ported from
//! `updateProjection` in `canvas.py`.
//!
//! Two modes exist. Mode 0 (linear) draws a straight line from the last reading
//! with the current RoR. Mode 1 uses the linear RoR for the first five minutes
//! after CHARGE and then a quadratic projection from the RoR trend ("newton"
//! mode). The RoR-of-the-delta projections are not ported (see the crate docs).

use crate::numeric::{arange, py_clamp_symmetric};

/// Seconds after CHARGE at which projection mode 1 switches from linear to quadratic.
pub const QUADRATIC_AFTER_SECS: f64 = 60.0 * 5.0;
/// Clamp on the RoRoR (second derivative), in degrees per second squared.
pub const DELTA_DELTA_LIMIT: f64 = 0.002;

/// A projected curve. Empty `tx` means "nothing to draw".
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    pub tx: Vec<f64>,
    pub temp: Vec<f64>,
}

impl Curve {
    fn empty() -> Self {
        Curve { tx: Vec::new(), temp: Vec::new() }
    }
}

/// Inputs to [`projections`]. Missing readings are `NaN`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionInput<'a> {
    /// Foreground time axis (`timex`).
    pub timex: &'a [f64],
    /// Foreground event markers (`timeindex`).
    pub timeindex: [i64; 8],
    /// Current (unfiltered) ET and BT readings (`ctemp1`, `ctemp2`).
    pub ctemp1: &'a [f64],
    pub ctemp2: &'a [f64],
    /// Unfiltered ET and BT RoR, per minute (`unfiltereddelta1_pure`, `unfiltereddelta2_pure`).
    pub delta1: &'a [f64],
    pub delta2: &'a [f64],
    /// Right edge of the visible plot, in data time (`xlim_right`).
    pub xlim_right: f64,
    /// `projectionmode`: 0 linear, 1 linear then quadratic after five minutes.
    pub projection_mode: u8,
    /// `deltaBTsamples` / `deltaETsamples`.
    pub delta_bt_samples: usize,
    pub delta_et_samples: usize,
    /// Sampling interval in seconds (`delay / 1000`).
    pub sample_interval: f64,
    /// Whether the BT and ET curves are visible (`BTcurve`, `ETcurve`). Only the
    /// linear projection checks this, as in Python.
    pub bt_visible: bool,
    pub et_visible: bool,
}

/// The BT and ET projections. `None` means the projection was not updated; an
/// empty [`Curve`] means it should be cleared.
#[derive(Debug, Clone, PartialEq)]
pub struct Projections {
    pub bt: Option<Curve>,
    pub et: Option<Curve>,
}

/// Last reading if it is a usable temperature (not missing and not `-1`).
fn last_valid(v: &[f64]) -> Option<f64> {
    v.last().copied().filter(|x| !x.is_nan() && *x != -1.0)
}

/// Computes both projections as `updateProjection` does.
pub fn projections(inp: &ProjectionInput<'_>) -> Projections {
    // Python clears both projections when the top-level condition fails.
    let cleared = Projections { bt: Some(Curve::empty()), et: Some(Curve::empty()) };
    if inp.timeindex[0] == -1 || inp.timeindex[6] != 0 || inp.timex.is_empty() {
        return cleared;
    }
    let charge = inp.timex[inp.timeindex[0] as usize];
    let now = inp.timex[inp.timex.len() - 1];
    let since_charge = now - charge;
    if inp.projection_mode == 0 || (inp.projection_mode == 1 && since_charge <= QUADRATIC_AFTER_SECS) {
        let bt = linear(inp, inp.delta2, inp.ctemp2, inp.bt_visible, now, charge);
        let et = linear(inp, inp.delta1, inp.ctemp1, inp.et_visible, now, charge);
        Projections { bt: Some(bt), et: Some(et) }
    } else if inp.projection_mode == 1 && since_charge > QUADRATIC_AFTER_SECS {
        let bt = quadratic(inp, inp.delta2, inp.ctemp2, now, inp.delta_bt_samples, inp.delta_bt_samples, false);
        let et = quadratic(inp, inp.delta1, inp.ctemp1, now, inp.delta_bt_samples, inp.delta_et_samples, true);
        Projections { bt, et }
    } else {
        Projections { bt: None, et: None }
    }
}

/// Linear projection of one curve from its last reading and current RoR.
fn linear(inp: &ProjectionInput<'_>, delta: &[f64], temp: &[f64], visible: bool, now: f64, charge: f64) -> Curve {
    let d_last = match delta.last() {
        Some(&d) if d != 0.0 => d, // NaN passes, as in Python's `!= 0`
        _ => return Curve::empty(),
    };
    let Some(t_last) = last_valid(temp) else {
        return Curve::empty();
    };
    if !visible {
        return Curve::empty();
    }
    let left = now;
    let right = left.max(inp.xlim_right + charge);
    Curve { tx: vec![left, right], temp: vec![t_last, t_last + d_last * (right - left) / 60.0] }
}

/// Quadratic projection from the RoR trend.
///
/// `et` selects the ET branch. Python checks positivity at the BT sample span, but
/// differences the RoR at the ET span and divides by the ET span.
fn quadratic(
    inp: &ProjectionInput<'_>,
    delta: &[f64],
    temp: &[f64],
    now: f64,
    span_bt: usize,
    span_for_time: usize,
    et: bool,
) -> Option<Curve> {
    let interval_bt = span_bt.max(10);
    let interval_for_time = span_for_time.max(10);
    let n = delta.len();
    let Some(t_last) = last_valid(temp) else {
        return Some(Curve::empty());
    };
    if n <= interval_bt {
        return Some(Curve::empty());
    }
    let a = delta[n - 1];
    let b = delta[n - interval_bt];
    let positive = |x: f64| x != 0.0 && x > 0.0;
    if !(positive(a) && positive(b)) {
        return Some(Curve::empty());
    }
    let tn = inp.timex.len();
    let t_ref = if interval_for_time <= tn {
        inp.timex[tn - interval_for_time]
    } else {
        return None; // Python raises IndexError here
    };
    // BT: (d[-1] - d[-dBT]) / (now - timex[-dBT]); ET: (d[-1] - d[-dET]) / (timex[-1] - timex[-dET]).
    let (numerator_b, t_end) = if et {
        match n.checked_sub(interval_for_time).and_then(|k| delta.get(k)) {
            Some(&v) => (v, inp.timex[tn - 1]),
            None => return None, // Python raises IndexError here
        }
    } else {
        (b, now)
    };
    let mut dd = ((a - numerator_b) / 60.0) / (t_end - t_ref);
    dd = py_clamp_symmetric(dd, DELTA_DELTA_LIMIT);
    let delay = inp.sample_interval;
    let xpoints = arange(now, inp.xlim_right, delay);
    let mut ypoints = vec![t_last];
    let mut delta_sec = a / 60.0;
    for _ in 0..xpoints.len().saturating_sub(1) {
        let prev = *ypoints.last().unwrap_or(&t_last);
        ypoints.push(prev + delta_sec * delay);
        delta_sec += dd * delay;
    }
    Some(Curve { tx: xpoints, temp: ypoints })
}

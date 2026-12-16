//! Follow-background setpoint: the SV taken from the background curve at
//! `t + lookahead`, ported from `calcSV` in `pid_control.py` (follow mode 2) and
//! the simpler follow branch of the Fuji controller's `calcSV`.

use std::collections::VecDeque;

use crate::background::Background;

/// Which curve the setpoint follows (`followCurveNr`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowCurve {
    /// Follow the background BT (`followCurveNr == 1`).
    Bt,
    /// Follow the background ET (`followCurveNr == 2`).
    Et,
    /// Follow extra device curve `n` (`followCurveNr == n + 3`).
    Extra(usize),
}

/// Inputs to [`follow_setpoint`] that come from the PID dialog and foreground.
#[derive(Debug, Clone, PartialEq)]
pub struct FollowParams {
    pub curve: FollowCurve,
    /// `svLookahead` in seconds.
    pub lookahead: f64,
    /// `svSliderMin` / `svSliderMax` / `svValue`: the manual SV, used when the
    /// background does not drive the setpoint.
    pub sv_min: f64,
    pub sv_max: f64,
    pub sv_value: f64,
    /// Foreground `timeindex` (CHARGE at 0, DROP at 6).
    pub fg_timeindex: [i64; 8],
}

/// The smoothing applied to follow-mode setpoints (`smooth_sv`).
///
/// With `factor` decay weights `1..=factor`, the output is the weighted mean of
/// the last `factor` setpoints once that many have been seen. Before that the raw
/// value is returned.
#[derive(Debug, Clone, PartialEq)]
pub struct SvSmoother {
    factor: usize,
    previous: VecDeque<f64>,
}

impl SvSmoother {
    pub fn new(factor: usize) -> Self {
        Self { factor, previous: VecDeque::new() }
    }

    /// Adds `sv` and returns the smoothed setpoint.
    pub fn apply(&mut self, sv: f64) -> f64 {
        if self.factor == 0 {
            return sv;
        }
        self.previous.push_back(sv);
        while self.previous.len() > self.factor {
            self.previous.pop_front();
        }
        if self.previous.len() >= self.factor {
            let mut num = 0.0;
            let mut den = 0.0;
            for (i, x) in self.previous.iter().enumerate() {
                let w = (i + 1) as f64;
                num += w * x;
                den += w;
            }
            return num / den;
        }
        sv
    }
}

/// Setpoint in follow-background mode (`calcSV`, `svMode == 2`).
///
/// Returns `None` where Python returns `None` (no background value at that time).
/// As in Python, the CHARGE and in-roast values go through `smoother`, while the
/// manual clamp (after DROP or with no background CHARGE) does not.
///
/// `tx` is the recording time, as in Python.
pub fn follow_setpoint(bg: &Background, tx: f64, p: &FollowParams, smoother: &mut SvSmoother) -> Option<f64> {
    let clamp = || p.sv_min.max(p.sv_max.min(p.sv_value));
    let ti = p.fg_timeindex;
    if ti[6] > 0 {
        return Some(clamp());
    }
    if ti[0] < 0 {
        // before CHARGE: the background CHARGE value is the setpoint
        if bg.timeindex[0] < 0 {
            return Some(clamp());
        }
        let charge_t = bg.time.get(bg.timeindex[0] as usize).copied()?;
        let res = match p.curve {
            FollowCurve::Bt => bg.bt_at(charge_t, false),
            FollowCurve::Et => bg.et_at(charge_t, false),
            FollowCurve::Extra(n) => bg.xt_at(n, charge_t, false, false),
        }?;
        return Some(smoother.apply(res));
    }
    let look = tx + p.lookahead;
    let beyond_end = bg.time.is_empty()
        || look > *bg.time.last()?
        || (bg.timeindex[6] > 0 && bg.time.get(bg.timeindex[6] as usize).is_some_and(|&d| look > d));
    if beyond_end {
        return None;
    }
    let res = match p.curve {
        FollowCurve::Bt => bg.smoothed_bt_at(look, false),
        FollowCurve::Et => bg.smoothed_et_at(look, false),
        FollowCurve::Extra(n) => bg.xt_at(n, look, false, true),
    }?;
    Some(smoother.apply(res))
}

/// Simpler follow mode without smoothing, as used by the Fuji controller
/// (`calcSV` in `pid_control.py`). `swap_etbt` selects BT, otherwise ET.
pub fn follow_setpoint_simple(bg: &Background, tx: f64, lookahead: f64, swap_etbt: bool) -> Option<f64> {
    let look = tx + lookahead;
    if swap_etbt {
        bg.smoothed_bt_at(look, false)
    } else {
        bg.smoothed_et_at(look, false)
    }
}

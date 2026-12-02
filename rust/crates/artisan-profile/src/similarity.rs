//! Curve similarity of a roast to its background, ported from `ApplicationWindow.curveSimilarity`
//! (main.py). It is the RMSE of ET and of BT between the roast and the background, from the
//! phases DRY point to DROP, with the background shifted in time so both DROPs line up.
//!
//! Python's steps, mirrored here:
//! - Going back from the sample before DROP, find the lowest BT (the latest one on ties). Then,
//!   between DROP and that minimum, the first sample (going back) whose BT is lowest relative to
//!   the phases DRY temperature by `sign(bt - limit)`; the analysis starts one sample after it.
//!   Python's `argmin` of the signs picks the first `-1`, else the first `0`, else the first
//!   sample before DROP; a NaN sign wins over all of them.
//! - The background's ET and BT, with `-1` readings left out, are interpolated at the roast's
//!   sample times by `numpy.interp`, with `-1` outside the background's range.
//! - Pairs where either value is `-1`, NaN or infinite are ignored; the RMSE is over the rest.
//!
//! Differences: when no pair is left, Python's masked arithmetic returns numpy's `masked`
//! constant (not `None`); here the result is `None`.

/// One profile's curves and its DROP index.
#[derive(Debug, Clone, Copy)]
pub struct SimilarityCurves<'a> {
    pub timex: &'a [f64],
    pub temp1: &'a [f64],
    pub temp2: &'a [f64],
    /// `timeindex[6]`. `None` or `Some(0)` means DROP is not set.
    pub drop: Option<usize>,
}

/// `(ET RMSE, BT RMSE)` of `roast` against `background`. `dry_limit` is `phases[1]`.
/// `None` where Python returns `None`.
pub fn curve_similarity(roast: &SimilarityCurves, background: &SimilarityCurves, dry_limit: f64) -> (Option<f64>, Option<f64>) {
    let (Some(drop), Some(drop_b)) = (roast.drop.filter(|&d| d > 0), background.drop.filter(|&d| d > 0)) else {
        return (None, None);
    };
    let bt = roast.temp2;
    let len_bt = bt.len();
    // rev_np_bt[rev_drop_idx:] is bt[drop-1], bt[drop-2], ..., bt[0]
    if drop > len_bt || drop == 0 {
        return (None, None);
    }
    let before_drop = |r: usize| bt[drop - 1 - r];
    // argmin over the reversed slice: the first minimum in reversed order (NaN wins)
    let rev_min = argmin((0..drop).map(before_drop));
    if rev_min == 0 {
        return (None, None);
    }
    let rev_dry = argmin((0..rev_min).map(|r| sign(before_drop(r) - dry_limit)));
    let start = drop - rev_dry;
    let end = drop + 1;
    // Python indexes timex[drop] and timeB[dropB]; out of range raises and gives None, None.
    let (Some(&t_drop), Some(&t_drop_b)) = (roast.timex.get(drop), background.timex.get(drop_b)) else {
        return (None, None);
    };
    let shift = t_drop - t_drop_b;
    let slice = |v: &[f64]| -> Vec<f64> { v.get(start.min(v.len())..end.min(v.len())).unwrap_or(&[]).to_vec() };
    let timex = slice(roast.timex);
    let et = slice(roast.temp1);
    let bt_part = slice(bt);
    let time_b: Vec<f64> = background.timex.iter().map(|t| t + shift).collect();
    (
        rmse(&timex, &et, &time_b, background.temp1),
        rmse(&timex, &bt_part, &time_b, background.temp2),
    )
}

fn sign(x: f64) -> f64 {
    if x.is_nan() {
        f64::NAN
    } else if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// `numpy.argmin`: index of the first minimum, or of the first NaN if there is one.
/// Returns 0 for an empty sequence (callers check emptiness first).
fn argmin(values: impl Iterator<Item = f64>) -> usize {
    let mut best = 0;
    let mut best_v = f64::INFINITY;
    let mut first = true;
    for (i, v) in values.enumerate() {
        if v.is_nan() {
            return i;
        }
        if first || v < best_v {
            best = i;
            best_v = v;
            first = false;
        }
    }
    best
}

/// `numpy.interp(x, xp, fp, left, right)` for one point, as numpy's C code computes it.
fn interp(x: f64, xp: &[f64], fp: &[f64], left: f64, right: f64) -> f64 {
    let n = xp.len();
    if x.is_nan() {
        return x;
    }
    if n == 1 {
        return if x < xp[0] {
            left
        } else if x > xp[0] {
            right
        } else {
            fp[0]
        };
    }
    if x < xp[0] {
        return left;
    }
    if x > xp[n - 1] {
        return right;
    }
    if x == xp[n - 1] {
        return fp[n - 1];
    }
    // dx[j] <= x < dx[j+1]
    let j = xp.partition_point(|&v| v <= x).saturating_sub(1).min(n - 2);
    if xp[j] == x {
        return fp[j];
    }
    let slope = (fp[j + 1] - fp[j]) / (xp[j + 1] - xp[j]);
    let mut r = slope * (x - xp[j]) + fp[j];
    if r.is_nan() {
        r = slope * (x - xp[j + 1]) + fp[j + 1];
        if r.is_nan() && fp[j] == fp[j + 1] {
            r = fp[j];
        }
    }
    r
}

fn rmse(timex: &[f64], fg: &[f64], time_b: &[f64], bg: &[f64]) -> Option<f64> {
    // background with -1 readings left out
    let (xp, fp): (Vec<f64>, Vec<f64>) = time_b.iter().zip(bg).filter(|(_, &v)| v != -1.0).map(|(&t, &v)| (t, v)).unzip();
    if xp.is_empty() {
        // numpy.interp raises on empty sample points
        return None;
    }
    let ok = |v: f64| v.is_finite() && v != -1.0;
    let mut sum = 0.0;
    let mut count = 0usize;
    for (&t, &v) in timex.iter().zip(fg) {
        let b = interp(t, &xp, &fp, -1.0, -1.0);
        if ok(v) && ok(b) {
            let d = v - b;
            sum += d * d;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let r = (sum / count as f64).sqrt();
    (!r.is_nan()).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interp_matches_numpy_rules() {
        let xp = [0.0, 1.0, 2.0];
        let fp = [10.0, 20.0, 40.0];
        assert_eq!(interp(-0.5, &xp, &fp, -1.0, -1.0), -1.0);
        assert_eq!(interp(2.5, &xp, &fp, -1.0, -1.0), -1.0);
        assert_eq!(interp(2.0, &xp, &fp, -1.0, -1.0), 40.0);
        assert_eq!(interp(1.0, &xp, &fp, -1.0, -1.0), 20.0);
        assert_eq!(interp(1.5, &xp, &fp, -1.0, -1.0), 30.0);
        assert!(interp(f64::NAN, &xp, &fp, -1.0, -1.0).is_nan());
        assert_eq!(interp(3.0, &[3.0], &[7.0], -1.0, -1.0), 7.0);
    }

    #[test]
    fn argmin_is_first_minimum_and_nan_wins() {
        assert_eq!(argmin([3.0, 1.0, 1.0].into_iter()), 1);
        assert_eq!(argmin([3.0, f64::NAN, 0.0].into_iter()), 1);
        assert_eq!(argmin([1.0, 1.0].into_iter()), 0);
    }

    #[test]
    fn identical_curves_have_zero_rmse() {
        let t: Vec<f64> = (0..50).map(f64::from).collect();
        let et: Vec<f64> = t.iter().map(|x| 200.0 + x).collect();
        let bt: Vec<f64> = t.iter().map(|x| 180.0 - 2.0 * (x - 10.0).abs() + 1.5 * x).collect();
        let c = SimilarityCurves { timex: &t, temp1: &et, temp2: &bt, drop: Some(45) };
        assert_eq!(curve_similarity(&c, &c, 150.0), (Some(0.0), Some(0.0)));
    }

    #[test]
    fn unset_drop_gives_none() {
        let t = [0.0, 1.0, 2.0];
        let c = SimilarityCurves { timex: &t, temp1: &t, temp2: &t, drop: Some(2) };
        let unset = SimilarityCurves { drop: Some(0), ..c };
        assert_eq!(curve_similarity(&unset, &c, 150.0), (None, None));
        assert_eq!(curve_similarity(&c, &SimilarityCurves { drop: None, ..c }, 150.0), (None, None));
    }
}

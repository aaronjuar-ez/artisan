//! Rate-of-rise (RoR, "delta") computation, ported from `polyRoR`, `arrayRoR` and
//! `computeDeltas` in `artisanlib/util.py`.
//!
//! RoR values are in units per minute: the temperature change per second
//! of time, multiplied by 60.

use std::ops::RangeInclusive;

use crate::numeric::{interp, linspace, ls_slope, savgol_slope};
use crate::smooth::{smooth_list, SmoothParams, Window};

/// RoR at index `i` from a least-squares line over the last `wsize` samples (`polyRoR`).
///
/// Index `0` is treated as index `1`, so the first value repeats the second. Returns
/// `0.0` when `i` is out of range. `wsize` should be at least 1.
pub fn poly_ror(tx: &[f64], temp: &[f64], wsize: usize, i: usize) -> f64 {
    let i = if i == 0 { 1 } else { i };
    let len = tx.len().min(temp.len());
    if 0 < i && i < len {
        let left = i.saturating_sub(wsize);
        ls_slope(&tx[left..=i], &temp[left..=i]) * 60.0
    } else {
        0.0
    }
}

/// RoR over each pair of samples `wsize` apart (`arrayRoR`).
///
/// The result has `len - wsize` values (empty when `wsize` is at least `len`). Entry
/// `k` is the RoR between samples `k` and `k + wsize`. Division by zero yields
/// infinity or NaN, as in numpy.
///
/// # Panics
///
/// Panics if `wsize` is zero.
pub fn array_ror(tx: &[f64], temp: &[f64], wsize: usize) -> Vec<f64> {
    assert!(wsize >= 1, "array_ror: wsize must be at least 1");
    let len = tx.len().min(temp.len());
    (0..len.saturating_sub(wsize))
        .map(|i| (temp[i + wsize] - temp[i]) / ((tx[i + wsize] - tx[i]) / 60.0))
        .collect()
}

/// Parameters for [`compute_deltas`], grouped as in the Python argument list.
#[derive(Debug, Clone, PartialEq)]
pub struct DeltaParams<'a> {
    /// Number of samples in the RoR window (`ds`). Must be at least 1.
    pub ds: usize,
    /// Use the optimal (Savitzky-Golay-style) smoothing algorithm.
    pub optimal_smoothing: bool,
    /// Pre-computed evenly spaced time axis. Used only when its length matches the temperatures.
    pub timex_lin: Option<&'a [f64]>,
    /// Smoothing window length (`delta_filter`).
    pub delta_filter: usize,
    /// Indices (inclusive) of the roast part to keep. Other values become `None`.
    pub roast: RangeInclusive<usize>,
    /// Compute RoR by polynomial (least-squares) fits rather than endpoint differences.
    pub polyfit_ror: bool,
    /// Median filter length used when `filter_dropouts` is set.
    pub medfilt_factor: usize,
    /// Median-filter dropouts before smoothing.
    pub filter_dropouts: bool,
    /// Exclusive `(min, max)` bounds. Values outside them become `None`.
    pub ror_limits: Option<(f64, f64)>,
    /// Map `-1` dropouts to NaN in the output (otherwise NaN becomes `-1`).
    pub replace_error_values: bool,
}

impl Default for DeltaParams<'_> {
    /// Defaults match `computeDeltas` keyword defaults where Python has them, and
    /// use `ds = 5` and `delta_filter = 5` as typical values.
    fn default() -> Self {
        Self {
            ds: 5,
            optimal_smoothing: true,
            timex_lin: None,
            delta_filter: 5,
            roast: 0..=usize::MAX,
            polyfit_ror: true,
            medfilt_factor: 3,
            filter_dropouts: false,
            ror_limits: None,
            replace_error_values: true,
        }
    }
}

/// Savitzky-Golay RoR on the linearised time axis. `None` when the Python code would raise.
///
/// The Python code raises, and falls back to [`array_ror`], when the window is shorter
/// than 3 samples or when a NaN or infinity lies in the first or last `dss` re-sampled
/// values. SciPy fits its edge polynomials there and rejects non-finite input. A non-finite
/// value in the interior does not raise. It spreads NaN through the convolution instead.
fn savgol_ror(
    timex: &[f64],
    ntemp: &[f64],
    dss: usize,
    timex_lin: Option<&[f64]>,
) -> Option<Vec<f64>> {
    if dss < 3 {
        return None;
    }
    let lt = timex.len();
    let lin: Vec<f64> = match timex_lin {
        Some(l) if l.len() == ntemp.len() => l.to_vec(),
        _ => linspace(timex[0], timex[lt - 1], lt),
    };
    let ntemp_lin = interp(&lin, timex, ntemp);
    if ntemp_lin.len() < dss {
        return None;
    }
    let n = ntemp_lin.len();
    let edges_finite = ntemp_lin[..dss]
        .iter()
        .chain(&ntemp_lin[n - dss..])
        .all(|v| v.is_finite());
    if !edges_finite {
        return None;
    }
    let dist = (lin[lin.len() - 1] - lin[0]) / (lin.len() - 1) as f64;
    let slope = savgol_slope(&ntemp_lin, dss, dss as f64);
    Some(
        slope
            .into_iter()
            .map(|z| z * (60.0 / dist) * dss as f64)
            .collect(),
    )
}

/// Computes smoothed RoR values for a temperature series, as Python's `computeDeltas`.
///
/// `timex` holds the time stamps in seconds and `temp` the temperatures, where `None`
/// counts as `0.0`, as in Python. The Python function returns `None` when `temp` is
/// `None`. Callers should handle that case before calling this function.
///
/// The `eval_math_expression` closure, if given, maps `(time, delta)` to a new delta
/// before smoothing. The Python version skips this step entirely when the expression
/// string is empty, so pass `None` in that case. Python silently ignores an exception
/// raised by the expression, but a Rust closure cannot raise one.
///
/// Returns one entry per sample. Entries are `None` outside `params.roast` or outside
/// `params.ror_limits`. Dropouts follow `params.replace_error_values`.
///
/// # Panics
///
/// Panics if `params.ds` is zero.
pub fn compute_deltas(
    timex: &[f64],
    temp: &[Option<f64>],
    params: &DeltaParams<'_>,
    eval_math_expression: Option<&dyn Fn(f64, f64) -> f64>,
) -> Vec<Option<f64>> {
    let ds = params.ds;
    assert!(ds >= 1, "compute_deltas: ds must be at least 1");
    let lt = timex.len();
    let ntemp: Vec<f64> = temp.iter().map(|x| x.unwrap_or(0.0)).collect();

    let poly_series = || -> Vec<f64> {
        (0..ntemp.len())
            .map(|i| poly_ror(timex, &ntemp, ds, i))
            .collect()
    };

    // 1. raw RoR
    let mut z1: Vec<f64> = if params.optimal_smoothing && params.polyfit_ror {
        let dss = if ds % 2 == 0 { ds + 1 } else { ds };
        if ntemp.len() > dss {
            savgol_ror(timex, &ntemp, dss, params.timex_lin)
                .unwrap_or_else(|| array_ror(timex, &ntemp, ds))
        } else {
            poly_series()
        }
    } else if params.polyfit_ror {
        poly_series()
    } else {
        array_ror(timex, &ntemp, ds)
    };

    // 2. pad the front so that the length matches the time axis
    let ld1 = z1.len();
    if lt > ld1 {
        let fill = z1.first().copied().unwrap_or(0.0);
        let mut padded = vec![fill; lt - ld1];
        padded.append(&mut z1);
        z1 = padded;
    }

    // 3. optional user expression
    if let Some(f) = eval_math_expression {
        if z1.len() == timex.len() {
            z1 = z1
                .iter()
                .enumerate()
                .map(|(i, &d)| f(timex[i], d))
                .collect();
        }
    }

    // 4. smoothing (the non-optimal variant uses half the filter length with decay weights)
    let user_filter = if params.optimal_smoothing {
        params.delta_filter
    } else {
        (params.delta_filter as f64 / 2.0).round_ties_even() as usize
    };
    let smooth_params = SmoothParams {
        window_len: user_filter,
        window: Window::Hanning,
        decay_weights: None,
        decay_smoothing: !params.optimal_smoothing,
        re_sample: true,
        back_sample: true,
        a_lin: params.timex_lin,
        medfilt_factor: params.medfilt_factor,
        filter_dropouts: params.filter_dropouts,
    };
    let delta1 = smooth_list(timex, &z1, &smooth_params, params.replace_error_values);

    // 5. keep only the roast range and values inside the limits
    delta1
        .iter()
        .enumerate()
        .map(|(i, &d)| {
            let in_roast = params.roast.contains(&i);
            let within_limits = match params.ror_limits {
                None => true,
                Some((lo, hi)) => lo < d && d < hi,
            };
            if in_roast && within_limits {
                Some(d)
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poly_ror_of_linear_ramp_is_slope_per_minute() {
        // temperature rises 1 degree per second, i.e. 60 degrees per minute
        let tx: Vec<f64> = (0..10).map(f64::from).collect();
        let temp: Vec<f64> = tx.iter().map(|t| 100.0 + t).collect();
        assert!((poly_ror(&tx, &temp, 3, 5) - 60.0).abs() < 1e-9);
        // index 0 repeats index 1
        assert_eq!(poly_ror(&tx, &temp, 3, 0), poly_ror(&tx, &temp, 3, 1));
    }

    #[test]
    fn poly_ror_out_of_range_is_zero() {
        assert_eq!(poly_ror(&[0.0], &[1.0], 2, 0), 0.0);
    }

    #[test]
    fn array_ror_has_len_minus_wsize_values() {
        let tx = [0.0, 60.0, 120.0, 180.0];
        let temp = [100.0, 110.0, 130.0, 160.0];
        let out = array_ror(&tx, &temp, 1);
        assert_eq!(out, vec![10.0, 20.0, 30.0]);
        assert!(array_ror(&tx, &temp, 4).is_empty());
    }

    #[test]
    #[should_panic(expected = "wsize must be at least 1")]
    fn array_ror_rejects_zero_wsize() {
        let _ = array_ror(&[0.0, 1.0], &[0.0, 1.0], 0);
    }

    #[test]
    fn compute_deltas_pads_front_and_masks_outside_roast() {
        let timex: Vec<f64> = (0..20).map(|i| f64::from(i) * 2.0).collect();
        let temp: Vec<Option<f64>> = timex.iter().map(|t| Some(100.0 + t / 4.0)).collect();
        let params = DeltaParams {
            roast: 5..=15,
            ..DeltaParams::default()
        };
        let out = compute_deltas(&timex, &temp, &params, None);
        assert_eq!(out.len(), 20);
        assert!(out[..5].iter().all(Option::is_none));
        assert!(out[16..].iter().all(Option::is_none));
        // temperature rises 0.5 degrees per 2 s, i.e. 15 degrees per minute
        for v in out[5..=15].iter().flatten() {
            assert!((v - 15.0).abs() < 1e-6, "{v}");
        }
    }

    #[test]
    fn compute_deltas_limits_are_applied() {
        let timex: Vec<f64> = (0..20).map(|i| f64::from(i) * 2.0).collect();
        let temp: Vec<Option<f64>> = timex.iter().map(|t| Some(100.0 + t / 4.0)).collect();
        // the true RoR is 15 per minute: wide limits keep every value, narrow ones drop all
        let wide = DeltaParams {
            ror_limits: Some((0.0, 100.0)),
            ..DeltaParams::default()
        };
        assert!(compute_deltas(&timex, &temp, &wide, None)
            .iter()
            .all(Option::is_some));
        let narrow = DeltaParams {
            ror_limits: Some((20.0, 60.0)),
            ..DeltaParams::default()
        };
        assert!(compute_deltas(&timex, &temp, &narrow, None)
            .iter()
            .all(Option::is_none));
    }

    #[test]
    fn compute_deltas_applies_symbolic_function() {
        let timex: Vec<f64> = (0..12).map(|i| f64::from(i) * 2.0).collect();
        let temp: Vec<Option<f64>> = timex.iter().map(|t| Some(100.0 + t / 4.0)).collect();
        let double = |_t: f64, d: f64| d * 2.0;
        let plain = compute_deltas(&timex, &temp, &DeltaParams::default(), None);
        let doubled = compute_deltas(&timex, &temp, &DeltaParams::default(), Some(&double));
        for (p, d) in plain.iter().zip(&doubled) {
            assert!((d.unwrap() - 2.0 * p.unwrap()).abs() < 1e-9);
        }
    }

    #[test]
    fn compute_deltas_none_temperature_counts_as_zero() {
        let timex = [0.0, 60.0, 120.0];
        let temp = [Some(10.0), None, Some(10.0)];
        let params = DeltaParams {
            optimal_smoothing: false,
            polyfit_ror: false,
            ds: 1,
            delta_filter: 0,
            ..DeltaParams::default()
        };
        let out = compute_deltas(&timex, &temp, &params, None);
        assert_eq!(out.len(), 3);
    }
}

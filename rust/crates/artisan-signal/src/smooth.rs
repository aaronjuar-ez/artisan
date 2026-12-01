//! Window smoothing, median filtering and dropout-aware smoothing of time series,
//! ported from `smooth`, `medfilt`, `smooth_slice` and `smooth_list` in `artisanlib/util.py`.
//!
//! Dropout readings are encoded as `-1.0`, as in the Python code. [`smooth_list`]
//! smooths each run of valid readings separately, and it maps dropouts to NaN
//! (or back to `-1.0`) on output.

use std::ops::Range;

use crate::numeric::{interp, linspace, median, py_range_from_end, py_slice, runs_by_mask};

/// Window shape used by [`smooth`] and [`smooth_slice`].
///
/// Each variant matches the numpy function of the same name (`flat` is a moving average).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Window {
    /// Moving average (`numpy.ones`).
    Flat,
    /// `numpy.hanning`, the default.
    #[default]
    Hanning,
    /// `numpy.hamming`.
    Hamming,
    /// `numpy.bartlett`.
    Bartlett,
    /// `numpy.blackman`.
    Blackman,
}

/// Weights of a symmetric window of length `m`, as numpy computes them.
fn window_weights(kind: Window, m: usize) -> Vec<f64> {
    if kind == Window::Flat {
        return vec![1.0; m];
    }
    if m == 0 {
        return Vec::new();
    }
    if m == 1 {
        return vec![1.0];
    }
    let denom = (m - 1) as f64;
    let tau = 2.0 * std::f64::consts::PI;
    (0..m)
        .map(|k| {
            let n = k as f64;
            let phase = tau * n / denom;
            match kind {
                Window::Hanning => 0.5 - 0.5 * phase.cos(),
                Window::Hamming => 0.54 - 0.46 * phase.cos(),
                Window::Bartlett => {
                    if n <= denom / 2.0 {
                        2.0 * n / denom
                    } else {
                        2.0 - 2.0 * n / denom
                    }
                }
                Window::Blackman => 0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos(),
                Window::Flat => 1.0,
            }
        })
        .collect()
}

/// `numpy.convolve(a, v, mode='valid')`, including numpy's swap when `v` is longer.
fn convolve_valid(a: &[f64], v: &[f64]) -> Vec<f64> {
    let (long, short) = if a.len() >= v.len() { (a, v) } else { (v, a) };
    let m = short.len();
    if m == 0 || long.len() < m {
        return Vec::new();
    }
    (0..=long.len() - m)
        .map(|i| (0..m).map(|j| short[j] * long[i + m - 1 - j]).sum())
        .collect()
}

/// Smooths `y` with a window of `window_len` samples, as Python's `smooth(x, y, window_len, window)`.
///
/// The signal is reflected at both ends so that the output has the same length as
/// `y`. The input is returned unchanged when `x` and `y` differ in length or hold
/// at most one sample, or when `window_len <= 2`.
pub fn smooth(x: &[f64], y: &[f64], window_len: usize, window: Window) -> Vec<f64> {
    if x.len() != y.len() || x.len() <= 1 || window_len <= 2 {
        return y.to_vec();
    }
    let n = y.len();
    let wl = window_len as isize;
    // s = r_[y[wl-1:0:-1], y, y[-1:-wl:-1]]
    let head = py_slice(n, wl - 1, 0, -1);
    let tail = py_slice(n, -1, -wl, -1);
    let mut s: Vec<f64> = Vec::with_capacity(n + head.len() + tail.len());
    s.extend(head.iter().map(|&i| y[i]));
    s.extend_from_slice(y);
    s.extend(tail.iter().map(|&i| y[i]));

    let weights = window_weights(window, window_len);
    let total: f64 = weights.iter().sum();
    let normalised: Vec<f64> = weights.iter().map(|w| w / total).collect();
    let ys = convolve_valid(&normalised, &s);

    let hwl = window_len / 2;
    let res = py_range_from_end(&ys, hwl, hwl);
    if res.len() + 1 == n && !res.is_empty() {
        return py_range_from_end(&ys, hwl - 1, hwl);
    }
    if res.len() != n {
        return y.to_vec();
    }
    res
}

/// Median filter of odd length `k` with edge values repeated, as Python's `medfilt(x, k)`.
///
/// Any NaN in a window makes that output NaN, as `numpy.median` does.
///
/// # Panics
///
/// Panics if `k` is even.
pub fn medfilt(x: &[f64], k: usize) -> Vec<f64> {
    assert!(k % 2 == 1, "Median filter length must be odd.");
    let n = x.len();
    if n == 0 {
        return Vec::new();
    }
    let half = (k as isize - 1) / 2;
    let last = n as isize - 1;
    (0..n)
        .map(|r| {
            let mut window: Vec<f64> = (0..k)
                .map(|c| {
                    let idx = (r as isize + c as isize - half).clamp(0, last);
                    x[idx as usize]
                })
                .collect();
            median(&mut window)
        })
        .collect()
}

/// Options shared by [`smooth_slice`] and [`smooth_list`].
///
/// Defaults match the Python keyword defaults: `window_len = 7`, Hanning window,
/// re-sampling and back-sampling on, and median factor 3.
#[derive(Debug, Clone, PartialEq)]
pub struct SmoothParams<'a> {
    /// Window length in samples. Smoothing is applied only when it exceeds 2.
    pub window_len: usize,
    /// Window shape for the optimal (non-decay) smoother.
    pub window: Window,
    /// Decay weights, oldest first. When `None` and decay smoothing is on,
    /// weights `1..=window_len` are used. When given, they replace `window_len`.
    pub decay_weights: Option<&'a [f64]>,
    /// Use exponentially-weighted decay smoothing instead of the window smoother.
    pub decay_smoothing: bool,
    /// Re-sample onto an evenly spaced time axis before filtering.
    pub re_sample: bool,
    /// Map results back onto the original time axis (needs `re_sample`).
    pub back_sample: bool,
    /// Pre-computed evenly spaced time axis. Used only when its length matches.
    pub a_lin: Option<&'a [f64]>,
    /// Median filter length for dropout filtering. Must be odd; otherwise it is ignored.
    pub medfilt_factor: usize,
    /// Apply a median filter to remove spikes before smoothing.
    pub filter_dropouts: bool,
}

impl Default for SmoothParams<'_> {
    fn default() -> Self {
        Self {
            window_len: 7,
            window: Window::Hanning,
            decay_weights: None,
            decay_smoothing: false,
            re_sample: true,
            back_sample: true,
            a_lin: None,
            medfilt_factor: 3,
            filter_dropouts: false,
        }
    }
}

/// Re-samples, filters and smooths one segment, as Python's `smooth_slice`.
///
/// `a` holds the time stamps and `b` the readings (same length, no dropouts).
///
/// # Panics
///
/// Panics if `a` and `b` differ in length.
pub fn smooth_slice(a: &[f64], b: &[f64], params: &SmoothParams<'_>) -> Vec<f64> {
    assert_eq!(
        a.len(),
        b.len(),
        "smooth_slice: time and value lengths differ"
    );
    if a.is_empty() {
        return Vec::new();
    }

    // 1. re-sample onto a linear time axis
    let a_mod: Vec<f64> = if params.re_sample {
        match params.a_lin {
            Some(lin) if lin.len() == a.len() => lin.to_vec(),
            _ => linspace(a[0], a[a.len() - 1], a.len()),
        }
    } else {
        a.to_vec()
    };
    let b_mod: Vec<f64> = if params.re_sample {
        interp(&a_mod, a, b)
    } else {
        b.to_vec()
    };

    // 2. spike removal (a non-odd factor is an error in Python, which keeps the input)
    let mut res = b_mod.clone();
    if params.filter_dropouts {
        res = if params.medfilt_factor % 2 == 1 {
            medfilt(&b_mod, params.medfilt_factor)
        } else {
            b_mod.clone()
        };
    }

    // 3. smoothing
    if params.window_len > 2 {
        if params.decay_smoothing {
            let (wl, weights): (usize, Vec<f64>) = match params.decay_weights {
                None => (
                    params.window_len,
                    (1..=params.window_len).map(|v| v as f64).collect(),
                ),
                Some(w) => (w.len(), w.to_vec()),
            };
            if weights.iter().sum::<f64>() == 0.0 {
                res = b_mod.clone();
            } else {
                res = (0..b_mod.len())
                    .map(|i| {
                        let start = (i + 1).saturating_sub(wl);
                        let seq = &b_mod[start..=i];
                        let w = &weights[wl.saturating_sub(seq.len())..];
                        let sum_w: f64 = w.iter().sum();
                        // numpy.average raises on zero total weight; NaN is returned instead
                        let weighted: f64 = seq.iter().zip(w).map(|(v, wi)| v * wi).sum();
                        weighted / sum_w
                    })
                    .collect();
            }
        } else {
            res = smooth(&a_mod, &b_mod, params.window_len, params.window);
        }
    }

    // 4. back to the original time axis
    if params.re_sample && params.back_sample {
        res = interp(a, &a_mod, &res);
    }
    res
}

/// Smooths a series that contains dropouts, as Python's `smooth_list`.
///
/// `aa` holds the time stamps and `b` the readings, where `-1.0` marks a dropout.
/// Each run of valid readings is smoothed with [`smooth_slice`], and dropout runs
/// become NaN. Smoothing is skipped when `aa` has at most one sample, the lengths
/// differ, or neither `filter_dropouts` nor `window_len > 2` holds.
///
/// Output dropouts become NaN when `replace_error_values` is true. Otherwise NaN
/// becomes `-1.0`.
pub fn smooth_list(
    aa: &[f64],
    b: &[f64],
    params: &SmoothParams<'_>,
    replace_error_values: bool,
) -> Vec<f64> {
    let n = aa.len();
    let mut bb: Vec<f64> =
        if n > 1 && n == b.len() && (params.filter_dropouts || params.window_len > 2) {
            let mut out = Vec::with_capacity(n);
            let runs: Vec<(Range<usize>, bool)> = runs_by_mask(b, |v| v == -1.0);
            for (range, masked) in runs {
                if masked {
                    out.extend(std::iter::repeat(f64::NAN).take(range.len()));
                } else {
                    out.extend(smooth_slice(&aa[range.clone()], &b[range], params));
                }
            }
            out
        } else {
            b.to_vec()
        };
    for v in &mut bb {
        if replace_error_values {
            if *v == -1.0 {
                *v = f64::NAN;
            }
        } else if v.is_nan() {
            *v = -1.0;
        }
    }
    bb
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() <= 1e-12, "{a} != {e}");
        }
    }

    #[test]
    fn windows_match_numpy_definitions() {
        // numpy.hanning(5) = [0, .5, 1, .5, 0]
        close(
            &window_weights(Window::Hanning, 5),
            &[0.0, 0.5, 1.0, 0.5, 0.0],
        );
        // numpy.bartlett(5) = [0, .5, 1, .5, 0]
        close(
            &window_weights(Window::Bartlett, 5),
            &[0.0, 0.5, 1.0, 0.5, 0.0],
        );
        // numpy.hamming(3) = [0.08, 1, 0.08]
        close(&window_weights(Window::Hamming, 3), &[0.08, 1.0, 0.08]);
        // numpy.blackman(3) = [-1.4e-17, 1, -1.4e-17]
        let b3 = window_weights(Window::Blackman, 3);
        assert!((b3[1] - 1.0).abs() < 1e-12 && b3[0].abs() < 1e-12);
        assert_eq!(window_weights(Window::Flat, 4), vec![1.0; 4]);
        assert_eq!(window_weights(Window::Hanning, 1), vec![1.0]);
        assert!(window_weights(Window::Hanning, 0).is_empty());
    }

    #[test]
    fn convolve_valid_matches_definition() {
        close(&convolve_valid(&[1.0, 1.0], &[1.0, 2.0, 3.0]), &[3.0, 5.0]);
    }

    #[test]
    fn smooth_returns_input_for_short_or_mismatched_inputs() {
        let y = [1.0, 2.0, 3.0];
        assert_eq!(smooth(&[0.0, 1.0], &y, 7, Window::Hanning), y.to_vec());
        assert_eq!(smooth(&[0.0], &[5.0], 7, Window::Hanning), vec![5.0]);
        assert_eq!(smooth(&[0.0, 1.0, 2.0], &y, 2, Window::Hanning), y.to_vec());
    }

    #[test]
    fn smooth_flat_window_three_is_moving_average() {
        let x = [0.0, 1.0, 2.0, 3.0, 4.0];
        let y = [1.0, 2.0, 6.0, 2.0, 1.0];
        let out = smooth(&x, &y, 3, Window::Flat);
        // reflected signal [6,2,1,2,6,2,1,1,2] -> valid means, edges trimmed
        close(&out, &[5.0 / 3.0, 3.0, 10.0 / 3.0, 3.0, 4.0 / 3.0]);
    }

    #[test]
    fn medfilt_repeats_edges_and_removes_spike() {
        close(&medfilt(&[1.0, 9.0, 1.0, 1.0], 3), &[1.0, 1.0, 1.0, 1.0]);
        assert!(medfilt(&[], 3).is_empty());
    }

    #[test]
    fn medfilt_propagates_nan() {
        let out = medfilt(&[1.0, f64::NAN, 3.0, 4.0], 3);
        assert!(out[0].is_nan() && out[1].is_nan() && out[2].is_nan());
        assert_eq!(out[3], 4.0);
    }

    #[test]
    #[should_panic(expected = "Median filter length must be odd.")]
    fn medfilt_rejects_even_length() {
        let _ = medfilt(&[1.0, 2.0], 4);
    }

    #[test]
    fn smooth_list_marks_dropouts_as_nan_by_default() {
        let aa = [0.0, 1.0, 2.0, 3.0];
        let b = [1.0, -1.0, 1.0, 1.0];
        let params = SmoothParams {
            window_len: 3,
            ..SmoothParams::default()
        };
        let out = smooth_list(&aa, &b, &params, true);
        assert!(out[1].is_nan());
        assert!(!out[0].is_nan() && !out[2].is_nan());
    }

    #[test]
    fn smooth_list_without_replacement_maps_nan_to_minus_one() {
        let aa = [0.0, 1.0, 2.0];
        let b = [1.0, -1.0, f64::NAN];
        let params = SmoothParams {
            window_len: 2,
            ..SmoothParams::default()
        };
        let out = smooth_list(&aa, &b, &params, false);
        assert_eq!(out[1], -1.0);
        assert_eq!(out[2], -1.0);
    }

    #[test]
    fn smooth_list_single_sample_only_replaces_errors() {
        let out = smooth_list(&[0.0], &[5.0], &SmoothParams::default(), true);
        assert_eq!(out, vec![5.0]);
    }
}

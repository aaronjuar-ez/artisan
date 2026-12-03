//! Crate-private helpers that mirror the numpy and scipy routines used by the Python code.

use std::ops::Range;

/// `numpy.linspace(start, stop, num)` with `endpoint=True`.
pub(crate) fn linspace(start: f64, stop: f64, num: usize) -> Vec<f64> {
    match num {
        0 => Vec::new(),
        1 => vec![start],
        _ => {
            let step = (stop - start) / (num - 1) as f64;
            let mut out: Vec<f64> = (0..num).map(|i| i as f64 * step + start).collect();
            out[num - 1] = stop;
            out
        }
    }
}

/// `numpy.interp(x, xp, fp)` for increasing `xp`.
///
/// Values outside `xp` take the nearest end value. NaN in `x` or `fp` propagates.
pub(crate) fn interp(x: &[f64], xp: &[f64], fp: &[f64]) -> Vec<f64> {
    assert!(
        !xp.is_empty() && xp.len() == fp.len(),
        "interp: invalid sample points"
    );
    let last = xp.len() - 1;
    x.iter()
        .map(|&xv| {
            if xv.is_nan() {
                f64::NAN
            } else if xv < xp[0] {
                fp[0]
            } else if xv >= xp[last] {
                fp[last]
            } else {
                // Index of the interval [xp[j], xp[j+1]) containing xv; always 0 <= j < last here.
                let j = xp.partition_point(|&v| v <= xv) - 1;
                let slope = (fp[j + 1] - fp[j]) / (xp[j + 1] - xp[j]);
                let mut r = slope * (xv - xp[j]) + fp[j];
                if r.is_nan() {
                    r = slope * (xv - xp[j + 1]) + fp[j + 1];
                    if r.is_nan() && fp[j] == fp[j + 1] {
                        r = fp[j];
                    }
                }
                r
            }
        })
        .collect()
}

/// Median of `values` as `numpy.median` computes it: NaN if any value is NaN.
pub(crate) fn median(values: &mut [f64]) -> f64 {
    if values.iter().any(|v| v.is_nan()) || values.is_empty() {
        return f64::NAN;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

/// Indices visited by Python's `seq[start:stop:step]` for a sequence of length `len`.
///
/// `step` must be `1` or `-1`. Negative `start`/`stop` count from the end and
/// out-of-range bounds are clamped, as in Python.
pub(crate) fn py_slice(len: usize, start: isize, stop: isize, step: isize) -> Vec<usize> {
    debug_assert!(step == 1 || step == -1);
    let len = len as isize;
    let (lo, hi) = if step > 0 { (0, len) } else { (-1, len - 1) };
    let norm = |i: isize| -> isize {
        if i < 0 {
            (i + len).max(lo)
        } else {
            i.min(hi)
        }
    };
    let (s, e) = (norm(start), norm(stop));
    let mut out = Vec::new();
    let mut i = s;
    while (step > 0 && i < e) || (step < 0 && i > e) {
        out.push(i as usize);
        i += step;
    }
    out
}

/// Copies `v[start..len - tail]` as `v[start:-tail]` does in Python (empty when out of range).
pub(crate) fn py_range_from_end(v: &[f64], start: usize, tail: usize) -> Vec<f64> {
    let end = v.len().saturating_sub(tail);
    let start = start.min(v.len());
    if start < end {
        v[start..end].to_vec()
    } else {
        Vec::new()
    }
}

/// Least-squares slope of `ys` against `xs` (numpy `polyfit(xs, ys, 1)[0]`).
pub(crate) fn ls_slope(xs: &[f64], ys: &[f64]) -> f64 {
    let m = xs.len() as f64;
    let mx = xs.iter().sum::<f64>() / m;
    let my = ys.iter().sum::<f64>() / m;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (&x, &y) in xs.iter().zip(ys) {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx) * (x - mx);
    }
    sxy / sxx
}

/// Least-squares slope of `ys` against the positions `0..ys.len()`.
fn ls_slope_index(ys: &[f64]) -> f64 {
    let m = ys.len() as f64;
    let mx = (m - 1.0) / 2.0;
    let my = ys.iter().sum::<f64>() / m;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (k, &y) in ys.iter().enumerate() {
        let dx = k as f64 - mx;
        sxy += dx * (y - my);
        sxx += dx * dx;
    }
    sxy / sxx
}

/// Derivative estimate equal to `scipy.signal.savgol_filter(x, window, polyorder=1, deriv=1,
/// delta=delta)` with the default `mode='interp'`.
///
/// Interior points use the centred linear least-squares slope. The first and last
/// `window // 2` points take the slope of the line fitted to the first and last
/// `window` samples, which is constant for a linear fit. Requires an odd `window`
/// with `3 <= window <= x.len()` and finite `x`.
pub(crate) fn savgol_slope(x: &[f64], window: usize, delta: f64) -> Vec<f64> {
    assert!(
        window % 2 == 1 && window >= 3 && window <= x.len(),
        "savgol_slope: bad window"
    );
    let n = x.len();
    let h = window / 2;
    let hf = h as f64;
    // sum of k^2 for k = -h..=h
    let denom = hf * (hf + 1.0) * (2.0 * hf + 1.0) / 3.0;
    let mut y = vec![0.0; n];
    for (i, out) in y.iter_mut().enumerate().take(n - h).skip(h) {
        let s: f64 = (0..window).map(|k| (k as f64 - hf) * x[i + k - h]).sum();
        *out = s / denom / delta;
    }
    let first = ls_slope_index(&x[..window]) / delta;
    let last = ls_slope_index(&x[n - window..]) / delta;
    for v in &mut y[..h] {
        *v = first;
    }
    for v in &mut y[n - h..] {
        *v = last;
    }
    y
}

/// Indices of maximal runs of equal "masked" status, as `(range, masked)` pairs in order.
pub(crate) fn runs_by_mask(b: &[f64], masked: impl Fn(f64) -> bool) -> Vec<(Range<usize>, bool)> {
    let mut out = Vec::new();
    if b.is_empty() {
        return out;
    }
    let mut start = 0;
    for i in 1..=b.len() {
        if i == b.len() || masked(b[i]) != masked(b[start]) {
            out.push((start..i, masked(b[start])));
            start = i;
        }
    }
    out
}

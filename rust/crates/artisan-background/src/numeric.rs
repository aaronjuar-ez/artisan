//! Small numeric helpers that reproduce the numpy and Python behaviour the
//! Python sources rely on.

/// `numpy.linspace(start, stop, n)`.
pub(crate) fn linspace(start: f64, stop: f64, n: usize) -> Vec<f64> {
    match n {
        0 => Vec::new(),
        1 => vec![start],
        _ => {
            let step = (stop - start) / (n - 1) as f64;
            let mut v: Vec<f64> = (0..n).map(|i| i as f64 * step + start).collect();
            v[n - 1] = stop;
            v
        }
    }
}

/// `numpy.arange(start, stop, step)` as a vector (`step` must be positive).
pub(crate) fn arange(start: f64, stop: f64, step: f64) -> Vec<f64> {
    let n = ((stop - start) / step).ceil();
    if n.is_nan() || n <= 0.0 {
        return Vec::new();
    }
    (0..n as usize).map(|i| start + i as f64 * step).collect()
}

/// Evaluates the degree-1 `numpy.polyfit` through `(x0, y0)` and `(x1, y1)` at `x`.
///
/// For distinct abscissae this is the exact line. For coincident abscissae numpy
/// returns the minimum-norm least-squares solution, which is reproduced here.
pub(crate) fn line_through(x0: f64, y0: f64, x1: f64, y1: f64, x: f64) -> f64 {
    let (slope, intercept) = if x0 == x1 {
        let k = (y0 + y1) / (2.0 * (x0 * x0 + 1.0));
        (x0 * k, k)
    } else {
        let slope = (y1 - y0) / (x1 - x0);
        (slope, y0 - slope * x0)
    };
    slope * x + intercept
}

/// `max(-lim, min(lim, x))` evaluated the way Python's `min` and `max` treat NaN:
/// a NaN input yields `lim`, not NaN as `f64::clamp` would.
pub(crate) fn py_clamp_symmetric(x: f64, lim: f64) -> f64 {
    let m = if x < lim { x } else { lim };
    if m > -lim {
        m
    } else {
        -lim
    }
}

/// Python's `round()` for floats (round half to even), as used with `int(round(x))`.
pub(crate) fn py_round(x: f64) -> f64 {
    x.round_ties_even()
}

/// `int(round(x))` as Python computes it.
pub(crate) fn py_round_int(x: f64) -> i64 {
    py_round(x) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linspace_endpoints_exact() {
        let v = linspace(0.0, 1.0, 5);
        assert_eq!(v, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(linspace(2.0, 9.0, 1), vec![2.0]);
        assert!(linspace(0.0, 1.0, 0).is_empty());
    }

    #[test]
    fn arange_matches_numpy_length() {
        assert_eq!(arange(0.0, 3.0, 1.0), vec![0.0, 1.0, 2.0]);
        assert_eq!(arange(0.0, 2.5, 1.0).len(), 3);
        assert!(arange(5.0, 5.0, 1.0).is_empty());
        assert!(arange(5.0, 1.0, 1.0).is_empty());
    }

    #[test]
    fn py_round_is_half_even() {
        assert_eq!(py_round_int(2.5), 2);
        assert_eq!(py_round_int(3.5), 4);
        assert_eq!(py_round_int(-2.5), -2);
    }

    #[test]
    fn py_clamp_matches_python_min_max() {
        assert_eq!(py_clamp_symmetric(0.5, 0.002), 0.002);
        assert_eq!(py_clamp_symmetric(-0.5, 0.002), -0.002);
        assert_eq!(py_clamp_symmetric(0.001, 0.002), 0.001);
        assert_eq!(py_clamp_symmetric(f64::NAN, 0.002), 0.002);
    }

    #[test]
    fn line_through_distinct_points() {
        assert!((line_through(0.0, 1.0, 2.0, 5.0, 1.0) - 3.0).abs() < 1e-12);
    }
}

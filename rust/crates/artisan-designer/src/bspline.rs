//! B-spline representation, evaluation and differentiation, following FITPACK's
//! conventions (`splev` with extrapolation, `splder`).
//!
//! Indices are zero based. A spline of degree `k` with `n` knots `t` has `n - k - 1`
//! coefficients `c`. The basis functions that are non-zero on the interval
//! `t[l] <= x < t[l + 1]` are `l - k ..= l`.

/// A B-spline in FITPACK form.
#[derive(Debug, Clone, PartialEq)]
pub struct Spline {
    /// Knot vector, non-decreasing, length `n`.
    pub t: Vec<f64>,
    /// Coefficients. Only the first `n - k - 1` entries are used.
    pub c: Vec<f64>,
    /// Degree.
    pub k: usize,
}

impl Spline {
    /// Number of B-spline basis functions (`n - k - 1`).
    pub fn num_coeffs(&self) -> usize {
        self.t.len().saturating_sub(self.k + 1)
    }

    /// Evaluates the spline at `x`, extrapolating with the end polynomials
    /// (the same as FITPACK `splev` with `ext = 0`).
    pub fn eval(&self, x: f64) -> f64 {
        let k = self.k;
        let n = self.t.len();
        if n < 2 * (k + 1) || self.c.len() < self.num_coeffs() {
            return f64::NAN;
        }
        let l = find_interval(&self.t, k, x);
        let h = basis_values(&self.t, k, x, l);
        let mut s = 0.0;
        for (j, hj) in h.iter().enumerate() {
            s += self.c[l - k + j] * hj;
        }
        s
    }

    /// Evaluates the spline at each point of `xs`.
    pub fn eval_many(&self, xs: &[f64]) -> Vec<f64> {
        xs.iter().map(|&x| self.eval(x)).collect()
    }

    /// The derivative spline (`splder` with order 1). Its degree is `k - 1`.
    pub fn derivative(&self) -> Spline {
        let k = self.k;
        let n = self.t.len();
        let nc = self.num_coeffs();
        if k == 0 || n < 2 * (k + 1) {
            return Spline { t: self.t.clone(), c: vec![0.0; self.c.len()], k: 0 };
        }
        let kf = k as f64;
        let mut dc = vec![0.0; nc.saturating_sub(1)];
        for (i, d) in dc.iter_mut().enumerate() {
            let denom = self.t[i + k + 1] - self.t[i + 1];
            *d = if denom != 0.0 { kf * (self.c[i + 1] - self.c[i]) / denom } else { 0.0 };
        }
        Spline {
            t: self.t[1..n - 1].to_vec(),
            c: dc,
            k: k - 1,
        }
    }
}

/// Index `l` of the knot interval `t[l] <= x < t[l + 1]` with `k <= l <= n - k - 2`.
/// Points outside the base interval use the first or last interval.
pub fn find_interval(t: &[f64], k: usize, x: f64) -> usize {
    let n = t.len();
    let lo = k;
    let hi = n - k - 2;
    // number of knots <= x, minus one, clamped to the valid interval range
    let p = t.partition_point(|&v| v <= x);
    let l = if p == 0 { 0 } else { p - 1 };
    l.clamp(lo, hi)
}

/// The `k + 1` non-zero basis values at `x` on interval `l` (de Boor recursion,
/// the same as FITPACK `fpbspl`).
pub fn basis_values(t: &[f64], k: usize, x: f64, l: usize) -> Vec<f64> {
    let mut h = vec![0.0; k + 1];
    let mut hh = vec![0.0; k + 1];
    h[0] = 1.0;
    for j in 1..=k {
        hh[..j].copy_from_slice(&h[..j]);
        h[0] = 0.0;
        for i in 1..=j {
            let li = l + i;
            let lj = li - j;
            if t[li] != t[lj] {
                let f = hh[i - 1] / (t[li] - t[lj]);
                h[i - 1] += f * (t[li] - x);
                h[i] = f * (x - t[lj]);
            } else {
                h[i] = 0.0;
            }
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_spline_interpolates_and_extrapolates() {
        // degree 1, knots 0,0,1,2,2 -> coefficients are the values at the knots 0,1,2
        let s = Spline { t: vec![0.0, 0.0, 1.0, 2.0, 2.0], c: vec![0.0, 10.0, 20.0], k: 1 };
        assert!((s.eval(0.5) - 5.0).abs() < 1e-12);
        assert!((s.eval(1.5) - 15.0).abs() < 1e-12);
        // extrapolate with the last linear piece
        assert!((s.eval(3.0) - 30.0).abs() < 1e-12);
    }

    #[test]
    fn derivative_of_linear_is_slope() {
        let s = Spline { t: vec![0.0, 0.0, 1.0, 2.0, 2.0], c: vec![0.0, 10.0, 20.0], k: 1 };
        let d = s.derivative();
        assert_eq!(d.k, 0);
        assert!((d.eval(0.3) - 10.0).abs() < 1e-12);
        assert!((d.eval(1.7) - 10.0).abs() < 1e-12);
    }

    #[test]
    fn cubic_derivative_matches_finite_difference() {
        // cubic with four interior-free knots: a cubic polynomial x^3
        let t = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        // x^3 is the Bernstein polynomial with coefficients 0, 0, 0, 1 on this knot vector
        let c = vec![0.0, 0.0, 0.0, 1.0];
        let s = Spline { t, c, k: 3 };
        let x = 0.4;
        assert!((s.eval(x) - x * x * x).abs() < 1e-12);
        let d = s.derivative();
        assert!((d.eval(x) - 3.0 * x * x).abs() < 1e-12);
    }
}

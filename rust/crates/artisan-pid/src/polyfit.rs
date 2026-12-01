//! Least-squares polynomial fit for the gain-scheduling interpolation.
//!
//! This reproduces `numpy.polyfit(x, y, deg)` for the degree 1 and 2 cases the
//! controller uses. Like numpy it scales the Vandermonde columns, computes a
//! truncated-SVD solution, and so returns the minimum-norm least-squares answer
//! when the schedule points are degenerate (for example two equal x values).

use std::f64::EPSILON;

/// Fits a polynomial of degree `deg` through `(xs, ys)`.
///
/// Returns the coefficients highest power first, matching numpy. Returns `None`
/// for non-finite input or if a column is identically zero, which corresponds to
/// the cases where numpy raises and the original falls back to the first gain.
pub(crate) fn polyfit(xs: &[f64], ys: &[f64], deg: usize) -> Option<Vec<f64>> {
    let m = xs.len();
    let n = deg + 1;
    if m == 0 || m != ys.len() || xs.iter().chain(ys.iter()).any(|v| !v.is_finite()) {
        return None;
    }

    // Vandermonde matrix with columns x^deg, ..., x^0.
    let mut a: Vec<Vec<f64>> = xs
        .iter()
        .map(|&x| {
            let mut powers = vec![1.0; n];
            for c in (0..n.saturating_sub(1)).rev() {
                powers[c] = powers[c + 1] * x;
            }
            powers
        })
        .collect();

    // Scale every column to unit norm before the decomposition.
    let mut scale = vec![0.0; n];
    for (c, s) in scale.iter_mut().enumerate() {
        let sq: f64 = a.iter().map(|row| row[c] * row[c]).sum();
        *s = sq.sqrt();
        if *s == 0.0 {
            return None;
        }
    }
    for row in a.iter_mut() {
        for (c, value) in row.iter_mut().enumerate() {
            *value /= scale[c];
        }
    }

    // One-sided Jacobi SVD: rotate column pairs until mutually orthogonal.
    // `v` accumulates the right singular vectors (columns).
    let mut v: Vec<Vec<f64>> = (0..n)
        .map(|r| (0..n).map(|c| if r == c { 1.0 } else { 0.0 }).collect())
        .collect();
    for _sweep in 0..60 {
        let mut rotated = false;
        for p in 0..n {
            for q in (p + 1)..n {
                let mut alpha = 0.0;
                let mut beta = 0.0;
                let mut gamma = 0.0;
                for row in &a {
                    alpha += row[p] * row[p];
                    beta += row[q] * row[q];
                    gamma += row[p] * row[q];
                }
                if gamma == 0.0 || gamma.abs() <= EPSILON * (alpha * beta).sqrt() {
                    continue;
                }
                rotated = true;
                let zeta = (beta - alpha) / (2.0 * gamma);
                let t = zeta.signum() / (zeta.abs() + (1.0 + zeta * zeta).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;
                for row in a.iter_mut() {
                    let (ap, aq) = (row[p], row[q]);
                    row[p] = c * ap - s * aq;
                    row[q] = s * ap + c * aq;
                }
                for row in v.iter_mut() {
                    let (vp, vq) = (row[p], row[q]);
                    row[p] = c * vp - s * vq;
                    row[q] = s * vp + c * vq;
                }
            }
        }
        if !rotated {
            break;
        }
    }

    // After the sweeps the columns of `a` are U_j * s_j.
    let singular: Vec<f64> = (0..n)
        .map(|c| a.iter().map(|row| row[c] * row[c]).sum::<f64>().sqrt())
        .collect();
    let largest = singular.iter().copied().fold(0.0, f64::max);
    // Same truncation as numpy: rcond = len(x) * eps relative to the largest value.
    let cutoff = (m as f64) * EPSILON * largest;

    // Minimum-norm solution: sum_j V_j (U_j . y) / s_j, with U_j = column_j / s_j.
    let mut coef = vec![0.0; n];
    for (j, &s) in singular.iter().enumerate() {
        if s <= cutoff || s <= 0.0 {
            continue;
        }
        let dot: f64 = a.iter().zip(ys.iter()).map(|(row, y)| row[j] * y).sum();
        let factor = dot / (s * s);
        for (r, c_r) in coef.iter_mut().enumerate() {
            *c_r += v[r][j] * factor;
        }
    }
    for (c_r, s) in coef.iter_mut().zip(scale.iter()) {
        *c_r /= s;
    }
    Some(coef)
}

#[cfg(test)]
mod tests {
    use super::polyfit;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * b.abs().max(1.0)
    }

    #[test]
    fn linear_through_two_points_is_exact() {
        // numpy.polyfit([40, 100], [2, 5], 1) -> slope 3/60, intercept 2 - 40 * 3/60
        let c = polyfit(&[40.0, 100.0], &[2.0, 5.0], 1).expect("fit");
        assert!(close(c[0], 0.05), "slope {}", c[0]);
        assert!(close(c[1], 0.0), "intercept {}", c[1]);
    }

    #[test]
    fn quadratic_through_three_points_is_exact() {
        // y = x^2 - 2x + 3 sampled at 0, 1, 2
        let c = polyfit(&[0.0, 1.0, 2.0], &[3.0, 2.0, 3.0], 2).expect("fit");
        assert!(close(c[0], 1.0), "{:?}", c);
        assert!(close(c[1], -2.0), "{:?}", c);
        assert!(close(c[2], 3.0), "{:?}", c);
    }

    #[test]
    fn duplicate_x_gives_minimum_norm_solution() {
        // numpy.polyfit([50, 50], [2, 5], 1) == [0.035, 1.75]
        let c = polyfit(&[50.0, 50.0], &[2.0, 5.0], 1).expect("fit");
        assert!(close(c[0], 0.035), "{:?}", c);
        assert!(close(c[1], 1.75), "{:?}", c);
    }

    #[test]
    fn non_finite_input_is_rejected() {
        assert!(polyfit(&[f64::NAN, 1.0], &[1.0, 2.0], 1).is_none());
        assert!(polyfit(&[1.0, 2.0], &[f64::INFINITY, 2.0], 1).is_none());
    }

    #[test]
    fn all_zero_abscissae_are_rejected() {
        assert!(polyfit(&[0.0, 0.0], &[1.0, 2.0], 1).is_none());
    }
}

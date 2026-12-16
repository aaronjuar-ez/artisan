//! Least-squares polynomial fitting that reproduces `numpy.polyfit`.
//!
//! numpy scales every Vandermonde column to unit norm, solves the scaled system
//! with `lstsq` (SVD, cutoff `len(x) * eps`) and then undoes the scaling. This
//! module does the same. The SVD is a one-sided Jacobi iteration, which is
//! accurate for the small systems the transposer builds (at most five points
//! and degree two).

/// Result of [`polyfit`].
#[derive(Debug, Clone, PartialEq)]
pub struct PolyFit {
    /// Coefficients, highest power first, as `numpy.polyfit` returns them.
    pub coeffs: Vec<f64>,
    /// `false` where numpy emits `RankWarning` (the rank is below `deg + 1`).
    pub full_rank: bool,
}

/// `numpy.polyfit(x, y, deg)`. Requires `x.len() == y.len()`.
///
/// For a rank-deficient system the result is the minimum-norm least-squares
/// solution, as numpy gives, and `full_rank` is `false`.
pub fn polyfit(x: &[f64], y: &[f64], deg: usize) -> PolyFit {
    let n = x.len();
    let order = deg + 1;
    // Vandermonde columns with decreasing powers, as numpy.vander builds them.
    let mut cols: Vec<Vec<f64>> = (0..order)
        .map(|j| {
            let power = i32::try_from(order - 1 - j).unwrap_or(i32::MAX);
            x.iter().map(|&xi| xi.powi(power)).collect()
        })
        .collect();
    let scale: Vec<f64> = cols
        .iter()
        .map(|c| c.iter().map(|v| v * v).sum::<f64>().sqrt())
        .collect();
    for (c, &s) in cols.iter_mut().zip(&scale) {
        if s > 0.0 {
            for v in c.iter_mut() {
                *v /= s;
            }
        }
    }
    let (u, sv, v) = jacobi_svd(&cols);
    let smax = sv.iter().copied().fold(0.0, f64::max);
    let cutoff = n as f64 * f64::EPSILON * smax;
    let mut rank = 0usize;
    let mut scaled = vec![0.0; order];
    for ((&s, uj), vj) in sv.iter().zip(&u).zip(&v) {
        if s > cutoff && s > 0.0 {
            rank += 1;
            let proj: f64 = uj.iter().zip(y).map(|(a, b)| a * b).sum();
            let f = proj / s;
            for (acc, &vk) in scaled.iter_mut().zip(vj) {
                *acc += f * vk;
            }
        }
    }
    let coeffs = scaled
        .iter()
        .zip(&scale)
        .map(|(&c, &s)| if s > 0.0 { c / s } else { c })
        .collect();
    PolyFit { coeffs, full_rank: rank == order }
}

/// Horner evaluation of a polynomial given highest power first (`numpy.poly1d`).
pub fn poly_eval(coeffs: &[f64], x: f64) -> f64 {
    coeffs.iter().fold(0.0, |y, &c| y * x + c)
}

/// One-sided Jacobi SVD of the matrix whose columns are `cols`.
///
/// Returns `(u, s, v)` where `u[j]` are the left singular vectors (normalised
/// unless the singular value is zero), `s[j]` the singular values and `v[j]`
/// the right singular vectors, all as columns.
fn jacobi_svd(cols: &[Vec<f64>]) -> (Vec<Vec<f64>>, Vec<f64>, Vec<Vec<f64>>) {
    let m = cols.len();
    let mut u: Vec<Vec<f64>> = cols.to_vec();
    let mut v: Vec<Vec<f64>> = (0..m)
        .map(|j| (0..m).map(|k| if k == j { 1.0 } else { 0.0 }).collect())
        .collect();
    for _ in 0..60 {
        let mut rotated = false;
        for p in 0..m {
            for q in (p + 1)..m {
                let alpha: f64 = u[p].iter().map(|x| x * x).sum();
                let beta: f64 = u[q].iter().map(|x| x * x).sum();
                let gamma: f64 = u[p].iter().zip(&u[q]).map(|(a, b)| a * b).sum();
                if gamma == 0.0 || gamma.abs() <= f64::EPSILON * (alpha * beta).sqrt() {
                    continue;
                }
                rotated = true;
                let zeta = (beta - alpha) / (2.0 * gamma);
                let t = zeta.signum() / (zeta.abs() + (1.0 + zeta * zeta).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;
                rotate_columns(&mut u, p, q, c, s);
                rotate_columns(&mut v, p, q, c, s);
            }
        }
        if !rotated {
            break;
        }
    }
    let sv: Vec<f64> = u
        .iter()
        .map(|col| col.iter().map(|x| x * x).sum::<f64>().sqrt())
        .collect();
    for (col, &s) in u.iter_mut().zip(&sv) {
        if s > 0.0 {
            for x in col.iter_mut() {
                *x /= s;
            }
        }
    }
    (u, sv, v)
}

fn rotate_columns(cols: &mut [Vec<f64>], p: usize, q: usize, c: f64, s: f64) {
    let (left, right) = cols.split_at_mut(q);
    for (a, b) in left[p].iter_mut().zip(right[0].iter_mut()) {
        let (x, y) = (*a, *b);
        *a = c * x - s * y;
        *b = s * x + c * y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[f64], b: &[f64]) {
        assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 1e-9, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn exact_line_and_parabola() {
        close(&polyfit(&[0.0, 2.0], &[1.0, 5.0], 1).coeffs, &[2.0, 1.0]);
        let f = polyfit(&[0.0, 1.0, 2.0, 3.0], &[1.0, 2.0, 5.0, 10.0], 2);
        close(&f.coeffs, &[1.0, 0.0, 1.0]);
        assert!(f.full_rank);
    }

    #[test]
    fn least_squares_of_noisy_points_matches_normal_equations() {
        // Over-determined: compare with the closed-form line fit.
        let x = [0.0, 1.0, 2.0, 3.0];
        let y = [0.1, 0.9, 2.2, 2.8];
        let f = polyfit(&x, &y, 1);
        let n = 4.0;
        let sx: f64 = x.iter().sum();
        let sy: f64 = y.iter().sum();
        let sxx: f64 = x.iter().map(|v| v * v).sum();
        let sxy: f64 = x.iter().zip(&y).map(|(a, b)| a * b).sum();
        let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
        let icpt = (sy - slope * sx) / n;
        close(&f.coeffs, &[slope, icpt]);
    }

    #[test]
    fn duplicate_abscissae_are_rank_deficient() {
        let f = polyfit(&[2.0, 2.0], &[1.0, 3.0], 1);
        assert!(!f.full_rank);
        // Minimum-norm solution: the fitted value at x = 2 is the mean of y.
        assert!((poly_eval(&f.coeffs, 2.0) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn horner_matches_direct_evaluation() {
        assert_eq!(poly_eval(&[2.0, -1.0, 3.0], 4.0), 2.0 * 16.0 - 4.0 + 3.0);
        assert_eq!(poly_eval(&[], 4.0), 0.0);
    }
}

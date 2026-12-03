//! Fits between profile and target values: piecewise-linear segments, the
//! polynomial fits, and the text form of a fit.

use crate::polyfit::{polyfit, PolyFit};
use crate::MappingMode;

/// Segment-wise linear fits between `sources` and `targets` (`calcDiscretefits`).
///
/// Each returned fit is a `[slope, intercept]` pair, or `None`. A source of
/// `None` gives `None`. A target of `None` reuses the previous fit, and the
/// first fit is copied back to the earlier entries. Where there is no later
/// pair, the last fit is reused, or else a pure offset is used.
pub fn discrete_fits(sources: &[Option<f64>], targets: &[Option<f64>]) -> Vec<Option<Vec<f64>>> {
    if sources.len() != targets.len() {
        return vec![None; sources.len()];
    }
    let n = sources.len();
    let mut fits: Vec<Option<Vec<f64>>> = vec![None; n];
    let mut last_fit: Option<Vec<f64>> = None;
    for i in 0..n {
        let Some(si) = sources[i] else { continue };
        let Some(ti) = targets[i] else {
            fits[i] = last_fit.clone();
            continue;
        };
        let next = (i + 1..n).find(|&j| sources[j].is_some() && targets[j].is_some());
        fits[i] = match next {
            None => Some(last_fit.clone().unwrap_or_else(|| vec![1.0, ti - si])),
            Some(j) => {
                let (sn, tn) = (sources[j].unwrap_or(0.0), targets[j].unwrap_or(0.0));
                Some(line_through(si, ti, sn, tn))
            }
        };
        if last_fit.is_none() {
            for k in 0..i {
                if sources[k].is_some() {
                    fits[k] = fits[i].clone();
                }
            }
        }
        last_fit = fits[i].clone();
    }
    fits
}

/// `numpy.polyfit([x0, x1], [y0, y1], 1)`. Two equal abscissae give the minimum-norm fit.
fn line_through(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<f64> {
    polyfit(&[x0, x1], &[y0, y1], 1).coeffs
}

/// The time polyfit through `(0, 0)` and each pair of profile and target times
/// (`calcTimePolyfit`). `None` if fewer than one point is set, or the system is rank-deficient.
pub(crate) fn time_polyfit(
    profile_times: &[Option<f64>; 4],
    targets: &[Option<f64>; 4],
    mode: MappingMode,
) -> Option<Vec<f64>> {
    let (mut xa, mut ya) = (vec![0.0], vec![0.0]);
    for (p, t) in profile_times.iter().zip(targets) {
        if let (Some(p), Some(t)) = (p, t) {
            xa.push(*p);
            ya.push(*t);
        }
    }
    if xa.len() <= 1 {
        return None;
    }
    checked(&xa, &ya, (xa.len() - 1).min(mode.degree()))
}

/// The temperature polyfit (`calcTempPolyfit`). With a single point it is an
/// offset `[1, t - p]`. `None` if no point is set or the system is rank-deficient.
pub(crate) fn temp_polyfit(
    profile_temps: &[Option<f64>; 5],
    targets: &[Option<f64>; 5],
    mode: MappingMode,
) -> Option<Vec<f64>> {
    let (mut xa, mut ya) = (Vec::new(), Vec::new());
    for (p, t) in profile_temps.iter().zip(targets) {
        if let (Some(p), Some(t)) = (p, t) {
            xa.push(*p);
            ya.push(*t);
        }
    }
    if xa.is_empty() {
        return None;
    }
    let deg = (xa.len() - 1).min(mode.degree());
    if deg == 0 {
        return Some(vec![1.0, ya[0] - xa[0]]);
    }
    checked(&xa, &ya, deg)
}

/// `polyfit` under Artisan's `warnings.filterwarnings('error')`: a rank
/// deficiency becomes "no fit".
fn checked(x: &[f64], y: &[f64], deg: usize) -> Option<Vec<f64>> {
    let PolyFit { coeffs, full_rank } = polyfit(x, y, deg);
    full_rank.then_some(coeffs)
}

/// Text form of a fit, highest power first (`fit2str` in `main.py`). `None` gives `""`.
///
/// ```
/// use artisan_transposer::fit_to_string;
/// assert_eq!(fit_to_string(Some(&[2.0, -1.0, 0.0])), "2.0000*x^2 - x");
/// ```
pub fn fit_to_string(fit: Option<&[f64]>) -> String {
    let Some(fit) = fit else {
        return String::new();
    };
    let mut s = String::new();
    let mut sign = "+";
    for (i, &fiti) in fit.iter().rev().enumerate() {
        let v = fiti.abs();
        // Python: round(v, 3) != 0.0. NaN passes this test, as in Python.
        let rounded: f64 = format!("{v:.3}").parse().unwrap_or(v);
        if rounded != 0.0 {
            if i == 0 {
                s = format!("{v:.4}");
            } else {
                if !s.is_empty() {
                    s = format!(" {sign} {s}");
                }
                let term = if i == 1 { "x".to_string() } else { format!("x^{i}") };
                s = if v == 1.0 {
                    format!("{term}{s}")
                } else {
                    format!("{v:.4}*{term}{s}")
                };
            }
            s = s.trim_end_matches('0').trim_end_matches('.').to_string();
            sign = if fiti < 0.0 { "-" } else { "+" };
        }
    }
    if sign == "-" {
        s = format!("-{s}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_strings() {
        assert_eq!(fit_to_string(None), "");
        assert_eq!(fit_to_string(Some(&[1.0, 0.0])), "x");
        assert_eq!(fit_to_string(Some(&[0.5, -3.0])), "0.5000*x - 3");
        // Python strips trailing zeros from the whole string after every term, so the
        // constant 10 becomes 1 (mirrored; see the fixtures).
        assert_eq!(fit_to_string(Some(&[-0.25, 0.0, 10.0])), "-0.2500*x^2 + 1");
        assert_eq!(fit_to_string(Some(&[0.0, 0.0, 0.0])), "");
    }

    #[test]
    fn discrete_back_copy_of_first_offset() {
        // CHARGE has no target: the first fit (an offset, as no earlier fit exists) is copied back to it.
        let fits = discrete_fits(&[Some(0.0), Some(10.0)], &[None, Some(12.0)]);
        assert_eq!(fits[0], Some(vec![1.0, 2.0]));
        assert_eq!(fits[1], Some(vec![1.0, 2.0]));
    }

    #[test]
    fn discrete_pair_interpolates_and_trailing_reuses() {
        let fits = discrete_fits(&[Some(0.0), Some(10.0)], &[Some(0.0), Some(14.0)]);
        for f in fits.iter().flatten() {
            assert!((f[0] - 1.4).abs() < 1e-12 && f[1].abs() < 1e-12, "{f:?}");
        }
        let last = discrete_fits(&[Some(5.0)], &[Some(8.0)]);
        assert_eq!(last[0], Some(vec![1.0, 3.0]));
    }
}

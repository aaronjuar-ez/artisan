//! Smoothing spline fitting, ported from FITPACK as shipped in SciPy (`curfit` and its
//! helpers in `dfitpack.c`, SciPy 1.18.1, BSD-3-Clause, after P. Dierckx).
//!
//! Only the `iopt = 0` path is ported, which is the path `UnivariateSpline(x, y)` and
//! `splrep(x, y, s=...)` take. The interpolating case (`s = 0`) is not ported.
//!
//! The port keeps the C loop structure and 1-based index arithmetic of FITPACK so that
//! it can be compared line by line. Integer control values are `i64`. Arrays are
//! 0-based, and `at!` turns a 1-based FITPACK index expression into a `Vec` index.

use crate::bspline::Spline;

/// Errors from the spline fit.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FitError {
    /// Inputs are inconsistent, unsorted, or the degree is out of range (FITPACK `ier = 10`).
    #[error("invalid input to curfit (ier 10): {0}")]
    InvalidInput(&'static str),
    /// `s = 0` (interpolation) is not supported by this port.
    #[error("s = 0 (interpolation) is not supported")]
    InterpolationUnsupported,
}

/// Result of [`curfit`].
#[derive(Debug, Clone, PartialEq)]
pub struct CurfitOutput {
    /// Number of knots `n` (the knot vector is `t[..n]`).
    pub n: usize,
    /// Knot vector, length `nest`. Only `t[..n]` is meaningful.
    pub t: Vec<f64>,
    /// B-spline coefficients, length `nest`. Only the first `n - k - 1` are meaningful.
    pub c: Vec<f64>,
    /// Weighted sum of squared residuals.
    pub fp: f64,
    /// FITPACK status: 0 ok, -2 polynomial accepted, 1 nest too small,
    /// 2 and 3 approximate only (see FITPACK), 10 invalid input.
    pub ier: i32,
}

macro_rules! at {
    ($v:expr, $i:expr) => {
        $v[($i) as usize]
    };
}

const TOL: f64 = 1e-3;
const MAXIT: i64 = 20;

/// Parameters of [`curfit`] other than the data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurfitParams {
    /// Lower boundary of the knot domain (`xb <= x[0]`).
    pub xb: f64,
    /// Upper boundary of the knot domain (`xe >= x[m - 1]`).
    pub xe: f64,
    /// Spline degree, 1 to 5.
    pub k: usize,
    /// Smoothing factor, positive.
    pub s: f64,
    /// Maximum number of knots (`nest >= 2 * (k + 1)`).
    pub nest: usize,
}

/// Smoothing spline with the knots chosen by FITPACK (`curfit` with `iopt = 0`).
///
/// `x` must be non-decreasing. `w` holds the weights, one per point.
pub fn curfit(x: &[f64], y: &[f64], w: &[f64], p: CurfitParams) -> Result<CurfitOutput, FitError> {
    let CurfitParams { xb, xe, k, s, nest } = p;
    let m = x.len();
    if m == 0 {
        return Err(FitError::InvalidInput("no data"));
    }
    if !(1..=5).contains(&k) {
        return Err(FitError::InvalidInput("degree must be 1..=5"));
    }
    let k1 = k + 1;
    if m < k1 || nest < 2 * k1 {
        return Err(FitError::InvalidInput("too few points or nest too small"));
    }
    if y.len() != m || w.len() != m {
        return Err(FitError::InvalidInput("x, y and w lengths differ"));
    }
    if xb > x[0] || xe < x[m - 1] {
        return Err(FitError::InvalidInput("boundaries outside the data"));
    }
    if x.windows(2).any(|p| p[0] > p[1]) {
        return Err(FitError::InvalidInput("x is not non-decreasing"));
    }
    if s < 0.0 {
        return Err(FitError::InvalidInput("s is negative"));
    }
    if s == 0.0 {
        return Err(FitError::InterpolationUnsupported);
    }
    let (n, t, c, fp, ier) = fpcurf(&Problem { x, y, w, xb, xe, k, s }, nest);
    Ok(CurfitOutput { n, t, c, fp, ier })
}

/// `UnivariateSpline(x, y, k=k)` with the default `s = None`, which is `s = m`.
///
/// The initial `nest` is `max(m // 2, 2k + 2)`. If that is too small (FITPACK
/// `ier = 1`), SciPy refits with `nest = m + k + 1`, which is what this does.
pub fn univariate_spline(x: &[f64], y: &[f64], k: usize) -> Result<Spline, FitError> {
    let m = x.len();
    let w = vec![1.0; m];
    let (xb, xe) = (x[0], x[m - 1]);
    let s = m as f64;
    let params = CurfitParams { xb, xe, k, s, nest: (m / 2).max(2 * (k + 1)) };
    let mut out = curfit(x, y, &w, params)?;
    if out.ier == 1 {
        out = curfit(x, y, &w, CurfitParams { nest: m + k + 1, ..params })?;
    }
    spline_from(out, k)
}

/// `splrep(x, y, k=k, s=s)` with unit weights and the given `s` (`s > 0`).
///
/// FITPACK statuses 1 to 3 are only warnings in SciPy, so their results are returned.
pub fn splrep(x: &[f64], y: &[f64], k: usize, s: f64) -> Result<Spline, FitError> {
    let m = x.len();
    let w = vec![1.0; m];
    let nest = (m + k + 1).max(2 * k + 3);
    let out = curfit(x, y, &w, CurfitParams { xb: x[0], xe: x[m - 1], k, s, nest })?;
    spline_from(out, k)
}

fn spline_from(out: CurfitOutput, k: usize) -> Result<Spline, FitError> {
    if out.ier == 10 {
        return Err(FitError::InvalidInput("curfit reported ier 10"));
    }
    let mut t = out.t;
    t.truncate(out.n);
    Ok(Spline { t, c: out.c, k })
}

/// Evaluates `t` (1-based `l`) basis functions (`fpbspl`).
fn fpbspl(t: &[f64], k: usize, x: f64, l: i64, h: &mut [f64]) {
    let mut hh = [0.0f64; 8];
    h[0] = 1.0;
    for j in 1..=k as i64 {
        for i in 1..=j {
            hh[(i - 1) as usize] = h[(i - 1) as usize];
        }
        h[0] = 0.0;
        for i in 1..=j {
            let li = l + i;
            let lj = li - j;
            if at!(t, li - 1) != at!(t, lj - 1) {
                let f = hh[(i - 1) as usize] / (at!(t, li - 1) - at!(t, lj - 1));
                h[(i - 1) as usize] += f * (at!(t, li - 1) - x);
                h[i as usize] = f * (x - at!(t, lj - 1));
            } else {
                h[i as usize] = 0.0;
            }
        }
    }
}

/// Discontinuity jumps of the k-th derivative of the B-splines at the interior knots
/// (`fpdisc`). `b` is `nest` by `k2`, column major.
fn fpdisc(t: &[f64], n: i64, k2: i64, b: &mut [f64], nest: i64) {
    let k1 = k2 - 1;
    let k = k1 - 1;
    let nk1 = n - k1;
    let nrint = nk1 - k;
    let an = nrint as f64;
    let fac = an / (at!(t, nk1) - at!(t, k1 - 1));
    let mut h = [0.0f64; 12];
    for l in k2..=nk1 {
        let lmk = l - k1;
        for j in 1..=k1 {
            let ik = j + k1;
            let lj = l + j;
            let lk = lj - k2;
            h[(j - 1) as usize] = at!(t, l - 1) - at!(t, lk - 1);
            h[(ik - 1) as usize] = at!(t, l - 1) - at!(t, lj - 1);
        }
        for (lp, j) in (lmk..).zip(1..=k2) {
            let mut jk = j;
            let mut prod = h[(j - 1) as usize];
            for _i in 1..=k {
                jk += 1;
                prod = prod * h[(jk - 1) as usize] * fac;
            }
            let lk = lp + k1;
            at!(b, (lmk - 1) + (j - 1) * nest) = (at!(t, lk - 1) - at!(t, lp - 1)) / prod;
        }
    }
}

/// Parameters of a Givens rotation that zeroes `b` in `(piv, b)`; updates `ww` to the norm.
fn fpgivs(piv: f64, ww: &mut f64) -> (f64, f64) {
    let store = piv.abs();
    let dd = if store >= *ww {
        store * (1.0 + (*ww / piv) * (*ww / piv)).sqrt()
    } else {
        *ww * (1.0 + (piv / *ww) * (piv / *ww)).sqrt()
    };
    let cos = *ww / dd;
    let sin = piv / dd;
    *ww = dd;
    (cos, sin)
}

/// Applies the Givens rotation `(c, s)` to the pair `(a, b)`.
fn fprota(c: f64, s: f64, a: &mut f64, b: &mut f64) {
    let temp = c * *a - s * *b;
    *b = c * *b + s * *a;
    *a = temp;
}

/// Back substitution for the upper triangular system `a` (`n` by `k`, column major, leading
/// dimension `nest`), with right-hand side `z`. The solution is written to `c`.
fn fpback(a: &[f64], z: &[f64], n: i64, k: i64, c: &mut [f64], nest: i64) {
    at!(c, n - 1) = at!(z, n - 1) / at!(a, n - 1);
    if n == 1 {
        return;
    }
    let k1 = k - 1;
    let mut i = n - 1;
    for j in 2..=n {
        let mut store = at!(z, i - 1);
        let i1 = if j <= k1 { j - 1 } else { k1 };
        let mut m = i;
        for l in 1..=i1 {
            m += 1;
            store -= at!(c, m - 1) * at!(a, (i - 1) + l * nest);
        }
        at!(c, i - 1) = store / at!(a, i - 1);
        i -= 1;
    }
}

/// `fprati`: the root of the rational function through three points, with the bracket
/// update of FITPACK. Returns the new `p`. A `p3` that is not positive means infinity.
fn fprati(p1: &mut f64, f1: &mut f64, p2: f64, f2: &mut f64, p3: &mut f64, f3: &mut f64) -> f64 {
    let p = if *p3 > 0.0 {
        let h1 = *f1 * (*f2 - *f3);
        let h2 = *f2 * (*f3 - *f1);
        let h3 = *f3 * (*f1 - *f2);
        -(*p1 * p2 * h3 + p2 * *p3 * h1 + *p3 * *p1 * h2) / (*p1 * h1 + p2 * h2 + *p3 * h3)
    } else {
        (*p1 * (*f1 - *f3) * *f2 - p2 * (*f2 - *f3) * *f1) / ((*f1 - *f2) * *f3)
    };
    if *f2 < 0.0 {
        *p3 = p2;
        *f3 = *f2;
    } else {
        *p1 = p2;
        *f1 = *f2;
    }
    p
}

/// Inserts one knot in the interval with the largest residual sum (`fpknot`).
fn fpknot(x: &[f64], t: &mut [f64], n: &mut i64, fpint: &mut [f64], nrdata: &mut [i64], nrint: &mut i64, istart: i64) {
    let k = (*n - *nrint - 1) / 2;
    let mut fpmax = 0.0f64;
    let mut jbegin = istart;
    let mut iserr = true;
    let mut maxbeg = 0i64;
    let mut maxpt = 0i64;
    let mut number = 0i64;
    for j in 1..=*nrint {
        let jpoint = at!(nrdata, j - 1);
        if fpmax >= at!(fpint, j - 1) || jpoint == 0 {
        } else {
            iserr = false;
            fpmax = at!(fpint, j - 1);
            number = j;
            maxpt = jpoint;
            maxbeg = jbegin;
        }
        jbegin += jpoint + 1;
    }
    if iserr {
        *n += 1;
        *nrint += 1;
        return;
    }
    let ihalf = maxpt / 2 + 1;
    let nrx = maxbeg + ihalf;
    let next = number + 1;
    if next <= *nrint {
        for j in next..=*nrint {
            let jj = next + *nrint - j;
            at!(fpint, jj) = at!(fpint, jj - 1);
            at!(nrdata, jj) = at!(nrdata, jj - 1);
            let jk = jj + k;
            at!(t, jk) = at!(t, jk - 1);
        }
    }
    at!(nrdata, number - 1) = ihalf - 1;
    at!(nrdata, next - 1) = maxpt - ihalf;
    let am = maxpt as f64;
    let an = at!(nrdata, number - 1) as f64;
    at!(fpint, number - 1) = fpmax * an / am;
    let an = at!(nrdata, next - 1) as f64;
    at!(fpint, next - 1) = fpmax * an / am;
    let jk = next + k;
    at!(t, jk - 1) = at!(x, nrx - 1);
    *n += 1;
    *nrint += 1;
}

/// The data and parameters of one fit.
struct Problem<'a> {
    x: &'a [f64],
    y: &'a [f64],
    w: &'a [f64],
    xb: f64,
    xe: f64,
    k: usize,
    s: f64,
}

/// Least-squares or smoothing spline fit with knot selection (`fpcurf`, `iopt = 0`, `s > 0`).
/// Returns `(n, t, c, fp, ier)`.
#[allow(clippy::type_complexity)]
fn fpcurf(pb: &Problem, nest: usize) -> (usize, Vec<f64>, Vec<f64>, f64, i32) {
    let Problem { x, y, w, xb, xe, k, s } = *pb;
    let m = x.len();
    let m = m as i64;
    let k = k as i64;
    let nest = nest as i64;
    let k1 = k + 1;
    let k2 = k + 2;
    let nmin = 2 * k1;
    let nest_u = nest as usize;
    let mut t = vec![0.0f64; nest_u];
    let mut c = vec![0.0f64; nest_u];
    let mut fpint = vec![0.0f64; nest_u];
    let mut nrdata = vec![0i64; nest_u];
    let mut z = vec![0.0f64; nest_u];
    let mut a = vec![0.0f64; nest_u * k1 as usize];
    let mut b = vec![0.0f64; nest_u * k2 as usize];
    let mut g = vec![0.0f64; nest_u * k2 as usize];
    let mut q = vec![0.0f64; (m * k1) as usize];
    let mut h = [0.0f64; 8];

    let con1 = 0.1;
    let con9 = 0.9;
    let con4 = 0.04;
    let half = 0.5;
    let acc = TOL * s;
    let nmax = m + k1;
    let mut n: i64 = nmin;
    let mut fpold = 0.0f64;
    let mut nplus: i64 = 0;
    nrdata[0] = m - 2;
    let mut ier: i64 = 0;
    let mut fp = 0.0f64;
    let mut fp0 = 0.0f64;
    let mut fpms = 0.0f64;
    let mut nrint: i64;
    let mut nk1: i64 = 0;

    // part 1: knots and least-squares fit with those knots
    'restart: loop {
        for _iter in 1..=m {
            if n == nmin {
                ier = -2;
            }
            nrint = n - nmin + 1;
            nk1 = n - k1;
            let mut i = n;
            for j in 1..=k1 {
                at!(t, j - 1) = xb;
                at!(t, i - 1) = xe;
                i -= 1;
            }
            fp = 0.0;
            for i in 1..=nk1 {
                at!(z, i - 1) = 0.0;
                for j in 1..=k1 {
                    at!(a, (i - 1) + (j - 1) * nest) = 0.0;
                }
            }
            let mut l = k1;
            for it in 1..=m {
                let xi = at!(x, it - 1);
                let wi = at!(w, it - 1);
                let mut yi = at!(y, it - 1) * wi;
                while !((xi < at!(t, l)) || (l == nk1)) {
                    l += 1;
                }
                fpbspl(&t, k as usize, xi, l, &mut h);
                for i in 1..=k1 {
                    at!(q, (it - 1) + (i - 1) * m) = h[(i - 1) as usize];
                    h[(i - 1) as usize] *= wi;
                }
                let mut j = l - k1;
                for i in 1..=k1 {
                    j += 1;
                    let piv = h[(i - 1) as usize];
                    if piv == 0.0 {
                        continue;
                    }
                    let (cc, ss) = fpgivs(piv, &mut at!(a, j - 1));
                    fprota(cc, ss, &mut yi, &mut at!(z, j - 1));
                    if i == k1 {
                        break;
                    }
                    let mut i2 = 1;
                    let i3 = i + 1;
                    for i1 in i3..=k1 {
                        i2 += 1;
                        let (lhs, rhs) = (&mut h[(i1 - 1) as usize], &mut at!(a, (j - 1) + (i2 - 1) * nest));
                        fprota(cc, ss, lhs, rhs);
                    }
                }
                fp += yi * yi;
            }
            if ier == -2 {
                fp0 = fp;
            }
            at!(fpint, n - 1) = fp0;
            at!(fpint, n - 2) = fpold;
            at!(nrdata, n - 1) = nplus;
            fpback(&a, &z, nk1, k1, &mut c, nest);

            fpms = fp - s;
            if fpms.abs() < acc {
                return finish(n, t, c, fp, ier as i32);
            }
            if fpms < 0.0 {
                break;
            }
            if n == nmax {
                return finish(n, t, c, fp, -1);
            }
            if n == nest {
                return finish(n, t, c, fp, 1);
            }
            if ier == 0 {
                let mut npl1 = nplus * 2;
                let rn = nplus as f64;
                if fpold - fp > acc {
                    let val = rn * fpms / (fpold - fp);
                    npl1 = val as i64;
                }
                let mut temp1 = npl1;
                let temp2 = nplus / 2;
                if temp2 > temp1 {
                    temp1 = temp2;
                }
                if 1 > temp1 {
                    temp1 = 1;
                }
                let mut temp3 = nplus * 2;
                if temp1 < temp3 {
                    temp3 = temp1;
                }
                nplus = temp3;
            } else {
                nplus = 1;
                ier = 0;
            }
            fpold = fp;

            // sum of squared residuals per knot interval, stored in fpint
            let mut fpart = 0.0f64;
            let mut i: i64 = 1;
            let mut l: i64 = k2;
            let mut new = false;
            for it in 1..=m {
                if !((at!(x, it - 1) < at!(t, l - 1)) || (l > nk1)) {
                    new = true;
                    l += 1;
                }
                let mut term = 0.0f64;
                let mut l0 = l - k2;
                for j in 1..=k1 {
                    l0 += 1;
                    term += at!(c, l0 - 1) * at!(q, (it - 1) + (j - 1) * m);
                }
                let d = at!(w, it - 1) * (term - at!(y, it - 1));
                term = d * d;
                fpart += term;
                if !new {
                    continue;
                }
                let store = term * half;
                at!(fpint, i - 1) = fpart - store;
                i += 1;
                fpart = store;
                new = false;
            }
            at!(fpint, nrint - 1) = fpart;

            let mut restart = false;
            for _ll in 1..=nplus {
                fpknot(x, &mut t, &mut n, &mut fpint, &mut nrdata, &mut nrint, 1);
                if n == nmax {
                    let mk1 = m - k1;
                    if mk1 == 0 {
                        restart = true;
                        break;
                    }
                    let k3 = k / 2;
                    let mut i = k2;
                    let mut j = k3 + 2;
                    if k3 * 2 == k {
                        for _l in 1..=mk1 {
                            at!(t, i - 1) = (at!(x, j - 1) + at!(x, j - 2)) * half;
                            i += 1;
                            j += 1;
                        }
                    } else {
                        for _l in 1..=mk1 {
                            at!(t, i - 1) = at!(x, j - 1);
                            i += 1;
                            j += 1;
                        }
                    }
                    restart = true;
                    break;
                }
                if n == nest {
                    break;
                }
            }
            if restart {
                continue 'restart;
            }
        }
        break 'restart;
    }
    if ier == -2 {
        return finish(n, t, c, fp, ier as i32);
    }

    // part 2: smoothing spline; find p such that fp(p) = s by rational interpolation
    fpdisc(&t, n, k2, &mut b, nest);
    let mut p1 = 0.0f64;
    let mut f1 = fp0 - s;
    let mut p3 = -1.0f64;
    let mut f3 = fpms;
    let mut p: f64 = 0.0;
    for i in 1..=nk1 {
        p += at!(a, i - 1);
    }
    p = nk1 as f64 / p;
    let mut ich1 = 0;
    let mut ich3 = 0;
    let n8 = n - nmin;
    for iter in 1..=MAXIT {
        let pinv = 1.0 / p;
        for i in 1..=nk1 {
            at!(c, i - 1) = at!(z, i - 1);
            at!(g, (i - 1) + (k2 - 1) * nest) = 0.0;
            for j in 1..=k1 {
                at!(g, (i - 1) + (j - 1) * nest) = at!(a, (i - 1) + (j - 1) * nest);
            }
        }
        for it in 1..=n8 {
            for i in 1..=k2 {
                h[(i - 1) as usize] = at!(b, (it - 1) + (i - 1) * nest) * pinv;
            }
            let mut yi = 0.0f64;
            for j in it..=nk1 {
                let piv = h[0];
                let (cc, ss) = fpgivs(piv, &mut at!(g, j - 1));
                fprota(cc, ss, &mut yi, &mut at!(c, j - 1));
                if j == nk1 {
                    break;
                }
                let mut i2 = k1;
                if j > n8 {
                    i2 = nk1 - j;
                }
                for i in 1..=i2 {
                    let (lhs, rhs) = (&mut h[i as usize], &mut at!(g, (j - 1) + i * nest));
                    fprota(cc, ss, lhs, rhs);
                    h[(i - 1) as usize] = h[i as usize];
                }
                h[i2 as usize] = 0.0;
            }
        }
        let zc = c.clone();
        fpback(&g, &zc, nk1, k2, &mut c, nest);

        fp = 0.0;
        let mut l = k2;
        for it in 1..=m {
            if !((at!(x, it - 1) < at!(t, l - 1)) || (l > nk1)) {
                l += 1;
            }
            let mut l0 = l - k2;
            let mut term = 0.0f64;
            for j in 1..=k1 {
                l0 += 1;
                term += at!(c, l0 - 1) * at!(q, (it - 1) + (j - 1) * m);
            }
            let d = at!(w, it - 1) * (term - at!(y, it - 1));
            fp += d * d;
        }
        fpms = fp - s;
        if fpms.abs() < acc {
            return finish(n, t, c, fp, ier as i32);
        }
        if iter == MAXIT {
            return finish(n, t, c, fp, 3);
        }
        let p2 = p;
        let mut f2 = fpms;
        if ich3 == 0 {
            if (f2 - f3) > acc {
                if f2 < 0.0 {
                    ich3 = 1;
                }
            } else {
                p3 = p2;
                f3 = f2;
                p *= con4;
                if p <= p1 {
                    p = p1 * con9 + p2 * con1;
                }
                continue;
            }
        }
        if ich1 == 0 {
            if (f1 - f2) > acc {
                if f2 > 0.0 {
                    ich1 = 1;
                }
            } else {
                p1 = p2;
                f1 = f2;
                p /= con4;
                if p3 < 0.0 {
                    continue;
                }
                if p >= p3 {
                    p = p2 * con1 + p3 * con9;
                }
                continue;
            }
        }
        if f2 >= f1 || f2 <= f3 {
            return finish(n, t, c, fp, 2);
        }
        p = fprati(&mut p1, &mut f1, p2, &mut f2, &mut p3, &mut f3);
    }
    finish(n, t, c, fp, 3)
}

fn finish(n: i64, t: Vec<f64>, c: Vec<f64>, fp: f64, ier: i32) -> (usize, Vec<f64>, Vec<f64>, f64, i32) {
    (n as usize, t, c, fp, ier)
}

//! Python-like runtime values (int, float, complex, None, builtin function)
//! and the arithmetic, comparison and builtin-call semantics used by the
//! symbolic math expression evaluator.

use std::cmp::Ordering;

/// Marker for any Python exception. The caller maps every failure to -1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fail;

pub(crate) type R<T> = Result<T, Fail>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Func {
    Min,
    Max,
    Sin,
    Cos,
    Tan,
    Pow,
    Exp,
    Abs,
    Acos,
    Asin,
    Atan,
    Log,
    Radians,
    Sqrt,
    Degrees,
    Bit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum V {
    Int(i64),
    Float(f64),
    Complex(f64, f64),
    None,
    Func(Func),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

/// Python's round() for floats: round half to even.
pub(crate) fn round_half_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        2.0 * (x / 2.0).round()
    } else {
        r
    }
}

impl V {
    pub(crate) fn is_minus_one(self) -> bool {
        match self {
            V::Int(i) => i == -1,
            V::Float(f) => f == -1.0,
            _ => false,
        }
    }

    /// Python float(x).
    pub(crate) fn to_f64(self) -> R<f64> {
        match self {
            V::Int(i) => Ok(i as f64),
            V::Float(f) => Ok(f),
            _ => Err(Fail),
        }
    }

    /// Python bool(x).
    pub(crate) fn truthy(self) -> R<bool> {
        Ok(match self {
            V::Int(i) => i != 0,
            V::Float(f) => f != 0.0,
            V::Complex(re, im) => re != 0.0 || im != 0.0,
            V::None => false,
            V::Func(_) => true,
        })
    }

    /// Python list index: the value must be an int (bool included) and is
    /// interpreted with negative indices counted from the end.
    pub(crate) fn as_index(self, len: usize) -> R<usize> {
        match self {
            V::Int(i) => {
                let n = len as i64;
                let j = if i < 0 { i + n } else { i };
                if j < 0 || j >= n {
                    Err(Fail)
                } else {
                    Ok(j as usize)
                }
            }
            _ => Err(Fail),
        }
    }
}

fn is_numeric(v: V) -> bool {
    matches!(v, V::Int(_) | V::Float(_))
}

/// Python `==` between values.
fn py_eq(a: V, b: V) -> bool {
    match (a, b) {
        (V::None, V::None) => true,
        (V::Func(x), V::Func(y)) => x == y,
        (V::Int(x), V::Int(y)) => x == y,
        (V::Complex(ar, ai), V::Complex(br, bi)) => ar == br && ai == bi,
        (V::Complex(ar, ai), other) | (other, V::Complex(ar, ai)) => {
            ai == 0.0 && is_numeric(other) && other.to_f64().map(|x| x == ar).unwrap_or(false)
        }
        _ => {
            if is_numeric(a) && is_numeric(b) {
                a.to_f64().unwrap_or(f64::NAN) == b.to_f64().unwrap_or(f64::NAN)
            } else {
                false
            }
        }
    }
}

/// Python comparison operator on values.
pub(crate) fn compare(op: Cmp, a: V, b: V) -> R<bool> {
    match op {
        Cmp::Eq => Ok(py_eq(a, b)),
        Cmp::Ne => Ok(!py_eq(a, b)),
        _ => {
            if !is_numeric(a) || !is_numeric(b) {
                return Err(Fail);
            }
            let ord = real_cmp(a, b);
            Ok(match (op, ord) {
                (_, None) => false,
                (Cmp::Lt, Some(o)) => o == Ordering::Less,
                (Cmp::Le, Some(o)) => o != Ordering::Greater,
                (Cmp::Gt, Some(o)) => o == Ordering::Greater,
                (Cmp::Ge, Some(o)) => o != Ordering::Less,
                _ => false,
            })
        }
    }
}

fn real_cmp(a: V, b: V) -> Option<Ordering> {
    match (a, b) {
        (V::Int(x), V::Int(y)) => Some(x.cmp(&y)),
        _ => a.to_f64().ok()?.partial_cmp(&b.to_f64().ok()?),
    }
}

/// Python arithmetic operator on values.
pub(crate) fn arith(op: Bin, a: V, b: V) -> R<V> {
    if matches!(a, V::None | V::Func(_)) || matches!(b, V::None | V::Func(_)) {
        return Err(Fail);
    }
    if matches!(a, V::Complex(..)) || matches!(b, V::Complex(..)) {
        return complex_arith(op, a, b);
    }
    match (a, b) {
        (V::Int(x), V::Int(y)) => int_arith(op, x, y),
        _ => float_arith(op, a.to_f64()?, b.to_f64()?),
    }
}

fn int_arith(op: Bin, x: i64, y: i64) -> R<V> {
    Ok(match op {
        Bin::Add => match x.checked_add(y) {
            Some(v) => V::Int(v),
            None => big_float(x as f64 + y as f64)?,
        },
        Bin::Sub => match x.checked_sub(y) {
            Some(v) => V::Int(v),
            None => big_float(x as f64 - y as f64)?,
        },
        Bin::Mul => match x.checked_mul(y) {
            Some(v) => V::Int(v),
            None => big_float(x as f64 * y as f64)?,
        },
        Bin::Div => {
            if y == 0 {
                return Err(Fail);
            }
            V::Float(x as f64 / y as f64)
        }
        Bin::FloorDiv => {
            if y == 0 {
                return Err(Fail);
            }
            match (x.checked_div(y), x.checked_rem(y)) {
                (Some(q), Some(r)) => {
                    if r != 0 && ((r < 0) != (y < 0)) {
                        V::Int(q - 1)
                    } else {
                        V::Int(q)
                    }
                }
                _ => V::Float((x as f64 / y as f64).floor()),
            }
        }
        Bin::Mod => {
            if y == 0 {
                return Err(Fail);
            }
            let mut r = x.wrapping_rem(y);
            if r != 0 && ((r < 0) != (y < 0)) {
                r += y;
            }
            V::Int(r)
        }
        Bin::Pow => {
            if y >= 0 {
                match u32::try_from(y).ok().and_then(|e| x.checked_pow(e)) {
                    Some(v) => V::Int(v),
                    None => big_float((x as f64).powf(y as f64))?,
                }
            } else {
                if x == 0 {
                    return Err(Fail);
                }
                V::Float((x as f64).powf(y as f64))
            }
        }
    })
}

/// Python keeps big ints exact and fails when they are converted to float and overflow.
fn big_float(f: f64) -> R<V> {
    if f.is_infinite() {
        Err(Fail)
    } else {
        Ok(V::Float(f))
    }
}

fn float_arith(op: Bin, x: f64, y: f64) -> R<V> {
    Ok(V::Float(match op {
        Bin::Add => x + y,
        Bin::Sub => x - y,
        Bin::Mul => x * y,
        Bin::Div => {
            if y == 0.0 {
                return Err(Fail);
            }
            x / y
        }
        Bin::FloorDiv => {
            if y == 0.0 {
                return Err(Fail);
            }
            py_float_floordiv(x, y)
        }
        Bin::Mod => {
            if y == 0.0 {
                return Err(Fail);
            }
            py_float_mod(x, y)
        }
        Bin::Pow => return float_pow(x, y),
    }))
}

/// CPython float_divmod (floor division part).
fn py_float_floordiv(vx: f64, wx: f64) -> f64 {
    let modulo = vx % wx;
    let mut div = (vx - modulo) / wx;
    if modulo != 0.0 && (wx < 0.0) != (modulo < 0.0) {
        div -= 1.0;
    }
    if div != 0.0 {
        let mut f = div.floor();
        if div - f > 0.5 {
            f += 1.0;
        }
        f
    } else {
        0.0f64.copysign(vx / wx)
    }
}

/// CPython float_divmod (modulo part).
fn py_float_mod(vx: f64, wx: f64) -> f64 {
    let mut m = vx % wx;
    if m != 0.0 {
        if (wx < 0.0) != (m < 0.0) {
            m += wx;
        }
    } else {
        m = 0.0f64.copysign(wx);
    }
    m
}

/// CPython float_pow, including the complex result for a negative base with
/// a non-integral exponent (which Python 3 returns as a complex number).
fn float_pow(x: f64, y: f64) -> R<V> {
    if y == 0.0 {
        return Ok(V::Float(1.0));
    }
    if x == 0.0 && y < 0.0 {
        return Err(Fail);
    }
    if x < 0.0 && x.is_finite() && y.is_finite() && y != y.floor() {
        let mag = (-x).powf(y);
        let ang = std::f64::consts::PI * y;
        return Ok(V::Complex(mag * ang.cos(), mag * ang.sin()));
    }
    let r = x.powf(y);
    if r.is_infinite() && x.is_finite() && y.is_finite() {
        return Err(Fail); // OverflowError
    }
    Ok(V::Float(r))
}

fn to_complex(v: V) -> R<(f64, f64)> {
    match v {
        V::Complex(r, i) => Ok((r, i)),
        other => Ok((other.to_f64()?, 0.0)),
    }
}

fn complex_arith(op: Bin, a: V, b: V) -> R<V> {
    let (ar, ai) = to_complex(a)?;
    let (br, bi) = to_complex(b)?;
    let (re, im) = match op {
        Bin::Add => (ar + br, ai + bi),
        Bin::Sub => (ar - br, ai - bi),
        Bin::Mul => (ar * br - ai * bi, ar * bi + ai * br),
        Bin::Div => {
            let d = br * br + bi * bi;
            if d == 0.0 {
                return Err(Fail);
            }
            ((ar * br + ai * bi) / d, (ai * br - ar * bi) / d)
        }
        Bin::Pow => {
            if ar == 0.0 && ai == 0.0 {
                if br > 0.0 {
                    return Ok(V::Complex(0.0, 0.0));
                }
                return Err(Fail);
            }
            let logr = (ar * ar + ai * ai).sqrt().ln();
            let logi = ai.atan2(ar);
            let er = br * logr - bi * logi;
            let ei = br * logi + bi * logr;
            (er.exp() * ei.cos(), er.exp() * ei.sin())
        }
        Bin::FloorDiv | Bin::Mod => return Err(Fail),
    };
    Ok(V::Complex(re, im))
}

/// Unary minus.
pub(crate) fn negate(v: V) -> R<V> {
    Ok(match v {
        V::Int(i) => i.checked_neg().map(V::Int).unwrap_or(V::Float(-(i as f64))),
        V::Float(f) => V::Float(-f),
        V::Complex(r, i) => V::Complex(-r, -i),
        _ => return Err(Fail),
    })
}

/// Unary plus.
pub(crate) fn positive(v: V) -> R<V> {
    match v {
        V::Int(_) | V::Float(_) | V::Complex(..) => Ok(v),
        _ => Err(Fail),
    }
}

fn math1(v: V, f: impl Fn(f64) -> f64) -> R<V> {
    Ok(V::Float(f(v.to_f64()?)))
}

fn finite_check(x: f64, r: f64) -> R<V> {
    // math-module overflow raises OverflowError when a finite input gives inf
    if r.is_infinite() && x.is_finite() {
        Err(Fail)
    } else {
        Ok(V::Float(r))
    }
}

/// Call one of the builtin functions of the Python namespace.
pub(crate) fn call(f: Func, args: &[V]) -> R<V> {
    match f {
        Func::Min | Func::Max => {
            if args.is_empty() {
                return Err(Fail);
            }
            let mut best = args[0];
            for &item in &args[1..] {
                let replace = if f == Func::Max {
                    compare(Cmp::Gt, item, best)?
                } else {
                    compare(Cmp::Lt, item, best)?
                };
                if replace {
                    best = item;
                }
            }
            Ok(best)
        }
        Func::Abs => {
            let [a] = args else { return Err(Fail) };
            match *a {
                V::Int(i) => Ok(i.checked_abs().map(V::Int).unwrap_or(V::Float((i as f64).abs()))),
                V::Float(f) => Ok(V::Float(f.abs())),
                V::Complex(r, i) => Ok(V::Float(r.hypot(i))),
                _ => Err(Fail),
            }
        }
        Func::Sin | Func::Cos | Func::Tan => {
            let [a] = args else { return Err(Fail) };
            let x = a.to_f64()?;
            if x.is_infinite() {
                return Err(Fail); // ValueError: math domain error
            }
            math1(*a, match f {
                Func::Sin => f64::sin,
                Func::Cos => f64::cos,
                _ => f64::tan,
            })
        }
        Func::Acos | Func::Asin => {
            let [a] = args else { return Err(Fail) };
            let x = a.to_f64()?;
            if x.is_nan() {
                return Ok(V::Float(f64::NAN));
            }
            if !(-1.0..=1.0).contains(&x) {
                return Err(Fail);
            }
            math1(*a, if f == Func::Acos { f64::acos } else { f64::asin })
        }
        Func::Atan => {
            let [a] = args else { return Err(Fail) };
            math1(*a, f64::atan)
        }
        Func::Exp => {
            let [a] = args else { return Err(Fail) };
            let x = a.to_f64()?;
            finite_check(x, x.exp())
        }
        Func::Sqrt => {
            let [a] = args else { return Err(Fail) };
            let x = a.to_f64()?;
            if x < 0.0 || x == f64::NEG_INFINITY {
                return Err(Fail);
            }
            Ok(V::Float(x.sqrt()))
        }
        Func::Radians => {
            let [a] = args else { return Err(Fail) };
            math1(*a, |x| x * (std::f64::consts::PI / 180.0))
        }
        Func::Degrees => {
            let [a] = args else { return Err(Fail) };
            math1(*a, |x| x * (180.0 / std::f64::consts::PI))
        }
        Func::Pow => {
            let [a, b] = args else { return Err(Fail) };
            let (x, y) = (a.to_f64()?, b.to_f64()?);
            if x == 0.0 && y < 0.0 {
                return Err(Fail);
            }
            if x < 0.0 && x.is_finite() && y.is_finite() && y != y.floor() {
                return Err(Fail); // ValueError in math.pow
            }
            let r = x.powf(y);
            if r.is_infinite() && x.is_finite() && y.is_finite() {
                return Err(Fail);
            }
            Ok(V::Float(r))
        }
        Func::Log => {
            let (x, base) = match args {
                [a] => (a.to_f64()?, None),
                [a, b] => (a.to_f64()?, Some(b.to_f64()?)),
                _ => return Err(Fail),
            };
            if x.is_nan() {
                return Ok(V::Float(f64::NAN));
            }
            if x <= 0.0 {
                return Err(Fail);
            }
            let num = if x.is_infinite() { f64::INFINITY } else { x.ln() };
            match base {
                None => Ok(V::Float(num)),
                Some(bv) => {
                    if bv.is_nan() {
                        return Ok(V::Float(f64::NAN));
                    }
                    if bv <= 0.0 || bv == 1.0 {
                        return Err(Fail);
                    }
                    let den = bv.ln();
                    Ok(V::Float(num / den))
                }
            }
        }
        Func::Bit => {
            let [n, x] = args else { return Err(Fail) };
            let n = match n {
                V::Int(i) => *i,
                V::Float(f) if f.is_finite() => f.trunc() as i64,
                _ => return Err(Fail),
            };
            let x = match x {
                V::Int(i) => *i,
                V::Float(f) if f.is_finite() => f.trunc() as i64,
                _ => return Err(Fail),
            };
            if n < 0 {
                return Err(Fail); // negative shift count
            }
            let bitval: i64 = if n >= 63 {
                if x >= 0 { 0 } else { 1 }
            } else {
                x & (1i64 << n)
            };
            Ok(V::Int(if bitval >= 1 { 1 } else { bitval }))
        }
    }
}

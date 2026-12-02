//! Python-compatible helpers: negative indexing and `%g` formatting.

/// Python `seq[i]` lookup: negative indices count from the end, `None` when out of range.
pub fn py_at<T: Copy>(v: &[T], i: i64) -> Option<T> {
    let n = v.len() as i64;
    let j = if i < 0 { i + n } else { i };
    (0..n).contains(&j).then(|| v[j as usize])
}

/// Python `format(x, "g")` with the default precision of 6.
pub fn fmt_g(x: f64) -> String {
    const P: i32 = 6;
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let sci = format!("{:.*e}", (P - 1) as usize, x);
    let (mant, exp) = sci.split_once('e').expect("LowerExp output has an exponent");
    let exp: i32 = exp.parse().expect("exponent is an integer");
    if !(-4..P).contains(&exp) {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", strip_zeros(mant), sign, exp.abs())
    } else {
        let decimals = (P - 1 - exp) as usize;
        strip_zeros(&format!("{:.*}", decimals, x))
    }
}

fn strip_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g_format_matches_python() {
        assert_eq!(fmt_g(20.0), "20");
        assert_eq!(fmt_g(12.345678), "12.3457");
        assert_eq!(fmt_g(0.0001), "0.0001");
        assert_eq!(fmt_g(0.00001), "1e-05");
        assert_eq!(fmt_g(1234567.0), "1.23457e+06");
        assert_eq!(fmt_g(-2.5), "-2.5");
    }

    #[test]
    fn py_at_handles_negative_indices() {
        let v = [1.0, 2.0, 3.0];
        assert_eq!(py_at(&v, -1), Some(3.0));
        assert_eq!(py_at(&v, 3), None);
        assert_eq!(py_at::<f64>(&[], -1), None);
    }
}

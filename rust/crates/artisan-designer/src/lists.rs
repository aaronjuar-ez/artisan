//! Small helpers that reproduce numpy and Python list behaviour used by the designer.

/// numpy `arange(start, stop, step)` for a positive `step`: values `start + i * step`
/// while the value is below `stop`.
pub fn arange(start: f64, stop: f64, step: f64) -> Vec<f64> {
    if step <= 0.0 || stop.is_nan() || stop <= start {
        return Vec::new();
    }
    let len = ((stop - start) / step).ceil();
    if !len.is_finite() || len <= 0.0 {
        return Vec::new();
    }
    (0..len as usize).map(|i| start + i as f64 * step).collect()
}

/// Python `values[index]`: negative indices count from the end, out of range gives `None`.
pub fn py_get<T: Copy>(values: &[T], index: i64) -> Option<T> {
    let len = values.len() as i64;
    let real = if index < 0 { index + len } else { index };
    if (0..len).contains(&real) {
        Some(values[real as usize])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arange_matches_numpy_length() {
        assert_eq!(arange(0.0, 5.0, 2.0), vec![0.0, 2.0, 4.0]);
        assert_eq!(arange(0.0, 4.0, 2.0), vec![0.0, 2.0]);
        assert!(arange(3.0, 3.0, 1.0).is_empty());
    }

    #[test]
    fn py_get_wraps_negative() {
        let v = [1.0, 2.0, 3.0];
        assert_eq!(py_get(&v, -1), Some(3.0));
        assert_eq!(py_get(&v, 3), None);
        assert_eq!(py_get(&v, -4), None);
    }
}

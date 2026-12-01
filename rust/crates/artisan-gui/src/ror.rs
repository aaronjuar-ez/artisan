//! Rate of rise (RoR) of bean temperature, in degrees per minute.

/// Width of the centred difference window, in seconds.
pub const WINDOW_S: f64 = 30.0;

// TODO: replace with the artisan-signal crate once it provides RoR smoothing.

/// Rate of rise for each sample: the temperature change between the samples
/// nearest to `t - WINDOW_S/2` and `t + WINDOW_S/2`, scaled to per minute.
/// Samples at the edges use a clipped window. Entries are NaN where no slope
/// can be computed. `time` must be sorted ascending.
pub fn ror_per_min(time: &[f64], temp: &[f64]) -> Vec<f64> {
    let n = time.len().min(temp.len());
    let half = WINDOW_S / 2.0;
    let (time, temp) = (&time[..n], &temp[..n]);
    (0..n)
        .map(|i| {
            let t0 = time[i];
            let lo = time.partition_point(|&t| t < t0 - half);
            let hi = time.partition_point(|&t| t <= t0 + half);
            if hi == 0 || lo >= hi {
                return f64::NAN;
            }
            let hi = hi - 1;
            let dt = time[hi] - time[lo];
            if dt <= 0.0 {
                return f64::NAN;
            }
            (temp[hi] - temp[lo]) / dt * 60.0
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_ramp_gives_constant_rate() {
        // 10 degrees per minute, sampled every 5 seconds.
        let time: Vec<f64> = (0..=120).map(|i| i as f64 * 5.0).collect();
        let temp: Vec<f64> = time.iter().map(|t| 100.0 + t / 60.0 * 10.0).collect();
        let ror = ror_per_min(&time, &temp);
        assert_eq!(ror.len(), time.len());
        for r in &ror[3..ror.len() - 3] {
            assert!((r - 10.0).abs() < 1e-9, "got {r}");
        }
    }

    #[test]
    fn flat_line_is_zero() {
        let time = [0.0, 10.0, 20.0, 30.0];
        let temp = [50.0; 4];
        assert!(ror_per_min(&time, &temp).iter().all(|&r| r == 0.0));
    }

    #[test]
    fn single_sample_is_nan() {
        let r = ror_per_min(&[0.0], &[20.0]);
        assert!(r[0].is_nan());
    }

    #[test]
    fn mismatched_lengths_truncate() {
        let r = ror_per_min(&[0.0, 10.0, 20.0], &[0.0, 10.0]);
        assert_eq!(r.len(), 2);
    }
}

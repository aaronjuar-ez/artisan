//! Rate of rise (RoR) of bean temperature, in degrees per minute.
//!
//! Uses Artisan's own delta pipeline from `artisan-signal` with the
//! application's default settings (see `canvas.py`).

use artisan_signal::{compute_deltas, DeltaParams};

/// Time span of one RoR value, in seconds (`deltaBTspan`).
pub const SPAN_S: f64 = 20.0;
/// Delta smoothing filter (`deltaBTfilter`, shown as 3 in the UI).
pub const DELTA_FILTER: usize = 7;
/// Median filter factor used to remove spikes (`median_filter_factor`).
pub const MEDFILT: usize = 5;
/// RoR limits in °C/min (`RoRlimitm`, `RoRlimit`).
pub const LIMITS_C: (f64, f64) = (-10.0, 45.0);

/// Number of samples spanning `SPAN_S`, from the mean sampling interval.
pub fn delta_samples(time: &[f64]) -> usize {
    if time.len() < 2 {
        return 1;
    }
    let interval = (time[time.len() - 1] - time[0]) / (time.len() - 1) as f64;
    if interval <= 0.0 || !interval.is_finite() {
        return 1;
    }
    ((SPAN_S / interval).round() as usize).max(1)
}

/// RoR for each sample; NaN outside `roast` (inclusive index range), at
/// dropouts, and where the value exceeds Artisan's RoR limits.
/// `fahrenheit` selects the unit the limits are applied in.
pub fn ror_per_min(time: &[f64], temp: &[f64], roast: std::ops::RangeInclusive<usize>, fahrenheit: bool) -> Vec<f64> {
    ror_per_min_with(time, temp, roast, fahrenheit, None)
}

/// [`ror_per_min`] with a delta formula (`DeltaBTfunction`), applied to each raw delta before
/// smoothing as `computeDeltas` does. It gets the sample time and the raw delta.
pub fn ror_per_min_with(
    time: &[f64],
    temp: &[f64],
    roast: std::ops::RangeInclusive<usize>,
    fahrenheit: bool,
    formula: Option<&dyn Fn(f64, f64) -> f64>,
) -> Vec<f64> {
    let n = time.len().min(temp.len());
    if n < 2 {
        return vec![f64::NAN; n];
    }
    let (lo, hi) = if fahrenheit {
        (LIMITS_C.0 * 9.0 / 5.0, LIMITS_C.1 * 9.0 / 5.0)
    } else {
        LIMITS_C
    };
    let temps: Vec<Option<f64>> = temp[..n].iter().map(|&v| v.is_finite().then_some(v)).collect();
    let params = DeltaParams {
        ds: delta_samples(&time[..n]),
        optimal_smoothing: false,
        timex_lin: None,
        delta_filter: DELTA_FILTER,
        roast,
        polyfit_ror: false,
        medfilt_factor: MEDFILT,
        filter_dropouts: true,
        ror_limits: Some((lo, hi)),
        replace_error_values: true,
    };
    compute_deltas(&time[..n], &temps, &params, formula)
        .into_iter()
        .map(|v| v.filter(|x| x.is_finite()).unwrap_or(f64::NAN))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_ramp_gives_constant_rate() {
        // 10 degrees per minute, sampled every 2 seconds.
        let time: Vec<f64> = (0..=300).map(|i| i as f64 * 2.0).collect();
        let temp: Vec<f64> = time.iter().map(|t| 100.0 + t / 60.0 * 10.0).collect();
        let ror = ror_per_min(&time, &temp, 0..=time.len() - 1, false);
        assert_eq!(ror.len(), time.len());
        for r in &ror[30..ror.len() - 30] {
            assert!((r - 10.0).abs() < 1e-6, "got {r}");
        }
    }

    #[test]
    fn outside_roast_is_nan() {
        let time: Vec<f64> = (0..100).map(|i| i as f64).collect();
        let temp: Vec<f64> = time.iter().map(|t| 100.0 + t / 6.0).collect();
        let ror = ror_per_min(&time, &temp, 20..=80, false);
        assert!(ror[10].is_nan());
        assert!(ror[50].is_finite());
        assert!(ror[90].is_nan());
    }

    #[test]
    fn single_sample_is_nan() {
        let r = ror_per_min(&[0.0], &[20.0], 0..=0, false);
        assert!(r[0].is_nan());
    }

    #[test]
    fn delta_samples_from_interval() {
        let t: Vec<f64> = (0..50).map(|i| i as f64 * 2.0).collect();
        assert_eq!(delta_samples(&t), 10);
        assert_eq!(delta_samples(&[0.0]), 1);
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    use artisan_profile::{Profile, RoastEvent};

    #[test]
    fn sample_profile_ror_is_plausible() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog");
        let Ok(p) = Profile::load(path) else { return };
        let (t, bt) = (p.timex(), p.temp2());
        let charge = p.event_index(RoastEvent::Charge).unwrap();
        let drop = p.event_index(RoastEvent::Drop).unwrap();
        let fcs = p.event_index(RoastEvent::FcStart).unwrap();
        let ror = ror_per_min(&t, &bt, charge..=drop, false);
        assert!(ror[charge - 10].is_nan());
        assert!(ror[drop + 10].is_nan());
        let at_fc = ror[fcs];
        assert!((3.0..20.0).contains(&at_fc), "RoR at FCs = {at_fc}");
        let mid = ror[(charge + fcs) / 2];
        assert!(mid > at_fc, "RoR should decline towards FCs: mid {mid}, fc {at_fc}");
    }
}


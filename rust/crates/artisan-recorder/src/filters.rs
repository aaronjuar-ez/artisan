//! Input filters, smoothing and rate-of-rise helpers from `canvas.py`.
//!
//! Python stores dropouts as the sentinel `-1`, and the rendered curves as lists that
//! can hold `None`. The Rust functions keep those conventions so each step can be
//! compared line by line with the Python source.

use crate::settings::RecorderSettings;

/// The Python dropout sentinel.
pub(crate) const DROPOUT: f64 = -1.0;

/// Number of samples the spike detector looks back over (`filterDropOut_spikeRoR_period`).
pub(crate) const SPIKE_PERIOD: usize = 3;
/// Number of consecutive dropouts after which a gap is shown (`interpolatemax + 1`).
pub(crate) const INTERPOLATE_MAX: usize = 3;

/// The settings the input filter reads, extracted once per sample.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FilterCfg {
    pub min_max: bool,
    pub drop_spikes: bool,
    pub drop_duplicates: bool,
    pub dup_limit: f64,
    pub tmin: f64,
    pub tmax: f64,
    pub spike_limit: f64,
    pub auto_charge: bool,
    pub skip: bool,
}

impl FilterCfg {
    pub(crate) fn from_settings(s: &RecorderSettings) -> Self {
        Self {
            min_max: s.min_max_limits,
            drop_spikes: s.drop_spikes,
            drop_duplicates: s.drop_duplicates,
            dup_limit: s.drop_duplicates_limit,
            tmin: s.min_temp,
            tmax: s.max_temp,
            spike_limit: s.spike_ror_limit,
            auto_charge: s.auto_charge,
            skip: s.skip_input_filter,
        }
    }

    /// True when any of the input filters can modify readings (Python's
    /// `minmaxLimits or dropSpikes or dropDuplicates`).
    pub(crate) fn any(&self) -> bool {
        self.min_max || self.drop_spikes || self.drop_duplicates
    }
}

/// Python's `round()` (ties to even) for a float.
pub(crate) fn round_half_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        2.0 * (x / 2.0).round()
    } else {
        r
    }
}

/// `numpy.interp`: linear interpolation over ascending `xs`, clamped at both ends.
pub(crate) fn np_interp(x: f64, xs: &[f64], ys: &[f64]) -> f64 {
    let n = xs.len();
    if n == 0 {
        return f64::NAN;
    }
    if x <= xs[0] {
        return ys[0];
    }
    if x >= xs[n - 1] {
        return ys[n - 1];
    }
    let i = xs.partition_point(|&v| v <= x); // xs[i-1] <= x < xs[i]
    let (x0, x1, y0, y1) = (xs[i - 1], xs[i], ys[i - 1], ys[i]);
    if x1 == x0 {
        return y0;
    }
    y0 + (y1 - y0) * (x - x0) / (x1 - x0)
}

/// Port of `inputFilter`. Returns the reading to store. `tempx` is the raw series
/// (before this reading is appended); the function may overwrite its last two entries,
/// as the Python code does when it repairs a previous reading.
///
/// `charge_idx` is `timeindex[0]`; `bt` marks the BT channel, as in the Python call.
pub(crate) fn input_filter(
    cfg: &FilterCfg,
    timex: &[f64],
    tempx: &mut [f64],
    time: f64,
    temp: f64,
    bt: bool,
    charge_idx: i64,
) -> f64 {
    let n_t = tempx.len();
    let n_x = timex.len();
    let mut wrong: u8 = 0;

    // a) duplicates: equal to the previous reading (or to the one before a dropout)
    if cfg.drop_duplicates
        && ((n_t > 1
            && tempx[n_t - 1] == DROPOUT
            && (temp - tempx[n_t - 2]).abs() <= cfg.dup_limit)
            || (n_t > 0 && (temp - tempx[n_t - 1]).abs() <= cfg.dup_limit))
    {
        wrong = 2; // replaced by the previous reading, not by -1
    }

    // b) overflows
    if cfg.min_max && (temp < cfg.tmin || temp > cfg.tmax) {
        wrong = 1;
    }

    // c) spikes: the RoR of the new reading against the last SPIKE_PERIOD readings
    let n = SPIKE_PERIOD;
    if cfg.drop_spikes
        && ((!cfg.auto_charge)
            || (!bt)
            || (charge_idx != -1 && (charge_idx + n as i64) < n_x as i64))
        && wrong == 0
        && n_t >= n
    {
        let pdtemp = tempx[n_t - 1] - tempx[n_t - n];
        let pdtime = timex[n_x - 1] - timex[n_x - n];
        if pdtime > 0.0 {
            let p_ror = pdtemp / pdtime;
            let dtemp = temp - tempx[n_t - n + 1];
            let dtime = time - timex[n_x - n + 1];
            if dtime > 0.0 {
                let ror = dtemp / dtime;
                // Python: `(pRoR + limit) < RoR < (pRoR - limit)`. For a positive limit this
                // can never hold, so the spike branch never sets `wrong`. Kept as in Python.
                if (p_ror + cfg.spike_limit) < ror && ror < (p_ror - cfg.spike_limit) {
                    wrong = 2;
                }
            }
        }
    }

    // c) handle outliers
    if wrong != 0 {
        if n_t > 0 && tempx[n_t - 1] != DROPOUT {
            // repeat the last good reading unless that was already repeated
            if n_t == 1
                || (n_t > 3
                    && (tempx[n_t - 1] != tempx[n_t - 2] || tempx[n_t - 2] != tempx[n_t - 3]))
            {
                return tempx[n_t - 1];
            }
            if wrong == 1 {
                return DROPOUT;
            }
            return temp;
        }
        if wrong == 1 {
            return DROPOUT;
        }
        return temp;
    }

    // improve a previously corrected reading using the current one
    if cfg.any() {
        if n_t > 2
            && tempx[n_t - 1] == tempx[n_t - 2]
            && tempx[n_t - 2] == tempx[n_t - 3]
            && tempx[n_t - 1] != DROPOUT
            && tempx[n_t - 1] != temp
            && temp != DROPOUT
        {
            let delta = (tempx[n_t - 3] - temp) / 3.0;
            tempx[n_t - 1] = tempx[n_t - 3] - 2.0 * delta;
            tempx[n_t - 2] = tempx[n_t - 3] - delta;
        } else if n_t > 1
            && tempx[n_t - 1] == tempx[n_t - 2]
            && tempx[n_t - 1] != DROPOUT
            && tempx[n_t - 1] != temp
            && temp != DROPOUT
        {
            tempx[n_t - 1] = (tempx[n_t - 2] + temp) / 2.0;
        }
    }
    temp
}

/// Port of `decay_average`. `weights` empty means Python's `None`. Dropouts (`None` or
/// `-1`) are skipped, and the trail is resampled to a linear time base of `interval`
/// seconds before the weighted average. Returns `-1` when there is no valid value.
pub(crate) fn decay_average(
    tx_in: &[f64],
    temp_in: &[Option<f64>],
    weights: &[f64],
    interval: f64,
) -> f64 {
    if weights.len() < 2 || tx_in.len() != temp_in.len() {
        return match temp_in.last() {
            Some(Some(v)) => *v,
            _ => DROPOUT,
        };
    }
    let l = weights.len().min(temp_in.len());
    let start = temp_in.len() - l;
    let mut tx_org: Vec<f64> = Vec::with_capacity(l);
    let mut trail: Vec<f64> = Vec::with_capacity(l);
    for k in start..temp_in.len() {
        if let Some(v) = temp_in[k] {
            if v != DROPOUT {
                tx_org.push(tx_in[k]);
                trail.push(v);
            }
        }
    }
    if trail.is_empty() {
        return DROPOUT;
    }
    let l = trail.len();
    let last = tx_org[l - 1];
    // numpy.flip(numpy.arange(last, last - l*d, -d)): l points ending at `last`
    let tx_lin: Vec<f64> = (0..l)
        .map(|k| last - (l - 1 - k) as f64 * interval)
        .collect();
    let resampled: Vec<f64> = tx_lin
        .iter()
        .map(|&x| np_interp(x, &tx_org, &trail))
        .collect();
    let w_start = weights.len().saturating_sub(l);
    let w = &weights[w_start..];
    let r_start = resampled.len().saturating_sub(weights.len());
    let r = &resampled[r_start..];
    let sum_w: f64 = w.iter().sum();
    if sum_w == 0.0 || r.len() != w.len() {
        return trail.iter().sum::<f64>() / trail.len() as f64;
    }
    r.iter().zip(w).map(|(x, w)| x * w).sum::<f64>() / sum_w
}

/// Port of `compute_ror_simple`, with `compute_ror`'s guards. `temp` is the smoothed series
/// (with `-1` meaning no value), `unfiltered` the previous RoR values.
pub(crate) fn compute_ror(
    t_final: f64,
    timex: &[f64],
    temp: &[f64],
    unfiltered: &[f64],
    ds: usize,
) -> f64 {
    if t_final == DROPOUT || timex.len() < 2 {
        return unfiltered.last().copied().unwrap_or(0.0);
    }
    let left = timex.len().min(temp.len()).min(2.max(ds + 1));
    let n_t = temp.len();
    let n_x = timex.len();
    // Python negative index helpers: at(k) is temp[-k], x_at(k) is timex[-k]
    let at = |k: usize| temp[n_t - k];
    let timed = timex[n_x - 1] - timex[n_x - left];
    if at(1) != DROPOUT && at(left) != DROPOUT {
        // Python raises ZeroDivisionError here, which compute_ror turns into 0.0
        if timed == 0.0 {
            return 0.0;
        }
        if n_t >= left + 2
            && left > 2
            && at(left + 1) != DROPOUT
            && at(left - 1) != DROPOUT
            && at(left + 2) != DROPOUT
            && at(left - 2) != DROPOUT
        {
            let s = at(left + 2) + at(left + 1) + at(left) + at(left - 1) + at(left - 2);
            return ((at(1) - s / 5.0) / timed) * 60.0;
        }
        if n_t > left && left > 1 && at(left + 1) != DROPOUT && at(left - 1) != DROPOUT {
            let s = at(left + 1) + at(left) + at(left - 1);
            return ((at(1) - s / 3.0) / timed) * 60.0;
        }
        return ((at(1) - at(left)) / timed) * 60.0;
    }
    // a dropout in the window repeats the last RoR
    unfiltered.last().copied().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> FilterCfg {
        FilterCfg::from_settings(&RecorderSettings::new(crate::TempMode::C, 1.0))
    }

    #[test]
    fn round_half_even_matches_python() {
        assert_eq!(round_half_even(3.5), 4.0);
        assert_eq!(round_half_even(2.5), 2.0);
        assert_eq!(round_half_even(-2.5), -2.0);
        assert_eq!(round_half_even(1.4), 1.0);
        assert_eq!(round_half_even(1.6), 2.0);
    }

    #[test]
    fn np_interp_clamps_and_interpolates() {
        let xs = [0.0, 10.0, 20.0];
        let ys = [0.0, 100.0, 300.0];
        assert_eq!(np_interp(-5.0, &xs, &ys), 0.0);
        assert_eq!(np_interp(25.0, &xs, &ys), 300.0);
        assert!((np_interp(15.0, &xs, &ys) - 200.0).abs() < 1e-12);
    }

    #[test]
    fn filter_passes_through_when_disabled() {
        let c = FilterCfg {
            skip: false,
            ..cfg()
        };
        let mut t = vec![100.0, 101.0];
        let out = input_filter(&c, &[0.0, 1.0], &mut t, 2.0, 500.0, false, -1);
        assert_eq!(out, 500.0);
    }

    #[test]
    fn min_max_rejects_overflow_and_repeats_last_good() {
        let c = FilterCfg {
            min_max: true,
            tmax: 700.0,
            ..cfg()
        };
        let mut t = vec![100.0, 101.0, 102.0, 103.0];
        let out = input_filter(&c, &[0.0, 1.0, 2.0, 3.0], &mut t, 4.0, 900.0, false, -1);
        assert_eq!(out, 103.0, "wrong reading replaced by last good one");
    }

    #[test]
    fn min_max_rejects_short_history_with_dropout() {
        let c = FilterCfg {
            min_max: true,
            tmax: 700.0,
            ..cfg()
        };
        let mut t = vec![100.0, 101.0];
        // len 2: neither the repeat branch nor the >3 branch applies, so -1 for overflow
        let out = input_filter(&c, &[0.0, 1.0], &mut t, 2.0, 900.0, false, -1);
        assert_eq!(out, DROPOUT);
    }

    #[test]
    fn duplicate_is_replaced_by_previous_reading() {
        let c = FilterCfg {
            drop_duplicates: true,
            dup_limit: 0.54,
            ..cfg()
        };
        let mut t = vec![100.0, 110.0, 120.0, 130.0];
        let out = input_filter(&c, &[0.0, 1.0, 2.0, 3.0], &mut t, 4.0, 130.2, false, -1);
        assert_eq!(
            out, 130.0,
            "repeat of last reading is treated as wrong_reading 2"
        );
    }

    #[test]
    fn duplicate_with_one_reading_of_history_keeps_value() {
        let c = FilterCfg {
            drop_duplicates: true,
            dup_limit: 0.54,
            ..cfg()
        };
        let mut t = vec![100.0];
        let out = input_filter(&c, &[0.0], &mut t, 1.0, 100.3, false, -1);
        assert_eq!(out, 100.0);
    }

    #[test]
    fn spike_detector_never_fires_for_positive_limit() {
        // Documents the Python behaviour: (pRoR + limit) < RoR < (pRoR - limit) is impossible.
        let c = FilterCfg {
            drop_spikes: true,
            spike_limit: 4.2,
            ..cfg()
        };
        let mut t = vec![100.0, 101.0, 102.0];
        let ts = [0.0, 1.0, 2.0];
        let out = input_filter(&c, &ts, &mut t, 3.0, 150.0, false, -1);
        assert_eq!(out, 150.0);
    }

    #[test]
    fn repaired_reading_is_refined_by_next_reading() {
        let c = FilterCfg {
            drop_duplicates: true,
            dup_limit: 0.54,
            ..cfg()
        };
        // last two stored readings are equal, so the next call adjusts them
        let mut t = vec![100.0, 100.0, 100.0, 100.0];
        let ts = [0.0, 1.0, 2.0, 3.0];
        let out = input_filter(&c, &ts, &mut t, 4.0, 103.0, false, -1);
        assert_eq!(out, 103.0);
        // delta = (t[1] - 103) / 3 = -1, so t[2] = 101 and t[3] = 102 (Python: tempx[-2], tempx[-1])
        assert_eq!(t[2], 101.0);
        assert_eq!(t[3], 102.0);
    }

    #[test]
    fn decay_average_of_single_weight_returns_last() {
        let v = decay_average(&[0.0, 1.0], &[Some(10.0), Some(20.0)], &[1.0], 1.0);
        assert_eq!(v, 20.0);
        let v = decay_average(&[0.0], &[None], &[1.0], 1.0);
        assert_eq!(v, DROPOUT);
    }

    #[test]
    fn decay_average_weights_recent_values_more() {
        // Linear ramp on a 1 s base: resampling is the identity, weights 1,2,3 on 10,20,30.
        let tx = [0.0, 1.0, 2.0];
        let temp = [Some(10.0), Some(20.0), Some(30.0)];
        let v = decay_average(&tx, &temp, &[1.0, 2.0, 3.0], 1.0);
        let expected = (10.0 * 1.0 + 20.0 * 2.0 + 30.0 * 3.0) / 6.0;
        assert!((v - expected).abs() < 1e-12, "{v}");
    }

    #[test]
    fn decay_average_skips_dropouts() {
        let tx = [0.0, 1.0, 2.0];
        let temp = [Some(10.0), Some(DROPOUT), Some(30.0)];
        let v = decay_average(&tx, &temp, &[1.0, 2.0, 3.0], 1.0);
        // trail is [10 @0, 30 @2]; resampled on 2 points (1 s base) -> [10, 30] clamped...
        assert!(v.is_finite() && v > 10.0 && v < 30.0, "{v}");
    }

    #[test]
    fn compute_ror_of_linear_ramp_is_slope_per_minute() {
        // BT rises 1 C per second -> 60 C/min
        let timex: Vec<f64> = (0..6).map(|i| i as f64).collect();
        let temp: Vec<f64> = (0..6).map(|i| 100.0 + i as f64).collect();
        let r = compute_ror(temp[5], &timex, &temp, &[], 5);
        assert!((r - 60.0).abs() < 1e-9, "{r}");
    }

    #[test]
    fn compute_ror_repeats_last_on_dropout() {
        let timex = [0.0, 1.0, 2.0];
        let temp = [100.0, 101.0, 102.0];
        assert_eq!(compute_ror(DROPOUT, &timex, &temp, &[5.0], 3), 5.0);
        assert_eq!(compute_ror(DROPOUT, &timex, &temp, &[], 3), 0.0);
    }

    #[test]
    fn compute_ror_zero_time_span_is_zero() {
        let timex = [1.0, 1.0];
        let temp = [100.0, 101.0];
        assert_eq!(compute_ror(101.0, &timex, &temp, &[], 1), 0.0);
    }
}

#[cfg(test)]
mod python_reference_tests {
    use super::*;

    /// `decay_average` against the numpy reference in `tests/fixtures/python_reference.json`.
    #[test]
    fn decay_average_matches_python_reference() {
        let doc: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/python_reference.json")).unwrap();
        let mut checked = 0;
        for case in doc["cases"].as_array().unwrap() {
            if case["kind"] != "decay" {
                continue;
            }
            let tx: Vec<f64> = case["tx"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let temp: Vec<Option<f64>> = case["temp"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64())
                .collect();
            let weights: Vec<f64> = case["weights"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let interval = case["delay_ms"].as_f64().unwrap() / 1000.0;
            let want = case["expected"].as_f64().unwrap();
            let got = decay_average(&tx, &temp, &weights, interval);
            assert!(
                (got - want).abs() < 1e-9 * want.abs().max(1.0),
                "got {got}, python {want}, case {case}"
            );
            checked += 1;
        }
        assert_eq!(checked, 8);
    }
}

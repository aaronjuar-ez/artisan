//! Analysis of a profile: smoothed series, RoR, events, phases and statistics.
//! Smoothing and RoR come from `artisan-signal`, statistics from
//! `artisan-profile`'s computed information; this module builds the FFI records.
use crate::profile::{clean_reading, from_core_event, unit_of};
use crate::{AnalysisSettings, Phase, RoastAnalysis, RoastEventMark, RoastSeries, RoastStatistics, TempUnit};
use artisan_profile::{AucBegin, ComputedOptions, Profile, RoastEvent};
use artisan_signal::{compute_deltas, smooth_list, DeltaParams, SmoothParams, Window};
use artisan_units::{convert_temp, TempUnit as CoreUnit};
use std::ops::RangeInclusive;

/// Artisan's AUC base: 100 °C or 212 °F, in the given unit.
pub(crate) fn auc_base(unit: TempUnit) -> f64 {
    match unit {
        TempUnit::Celsius => 100.0,
        TempUnit::Fahrenheit => 212.0,
    }
}

fn core_unit(u: TempUnit) -> CoreUnit {
    match u {
        TempUnit::Celsius => CoreUnit::C,
        TempUnit::Fahrenheit => CoreUnit::F,
    }
}

/// Converts raw readings from `src` to `dst`. Missing readings (NaN or Artisan's -1) stay NaN.
pub(crate) fn unit_values(raw: &[f64], src: TempUnit, dst: TempUnit) -> Vec<f64> {
    raw.iter()
        .map(|&v| {
            let v = clean_reading(v);
            if v.is_nan() {
                v
            } else {
                convert_temp(v, Some(core_unit(src)), Some(core_unit(dst)))
            }
        })
        .collect()
}

/// Converts a rate or a temperature difference. Scale only: 1 °C = 1.8 °F as a difference.
pub(crate) fn delta_convert(v: f64, src: TempUnit, dst: TempUnit) -> f64 {
    match (src, dst) {
        (TempUnit::Celsius, TempUnit::Fahrenheit) => v * 1.8,
        (TempUnit::Fahrenheit, TempUnit::Celsius) => v / 1.8,
        _ => v,
    }
}

/// Number of samples spanning `window_s` seconds, at the profile's mean sampling interval.
pub(crate) fn window_samples(time_s: &[f64], window_s: f64) -> usize {
    let (Some(first), Some(last)) = (time_s.first(), time_s.last()) else {
        return 1;
    };
    let span = last - first;
    if time_s.len() < 2 || span.is_nan() || span <= 0.0 || window_s.is_nan() || window_s <= 0.0 {
        return 1;
    }
    let dt = span / (time_s.len() - 1) as f64;
    ((window_s / dt).round() as usize).max(1)
}

/// Moving average over `window` samples, skipping gaps. Gaps stay NaN.
fn smoothed(time_s: &[f64], values: &[f64], window: u32) -> Vec<f64> {
    let input: Vec<f64> = values.iter().map(|v| if v.is_nan() { -1.0 } else { *v }).collect();
    let params = SmoothParams {
        window_len: window as usize,
        window: Window::Flat,
        ..Default::default()
    };
    smooth_list(time_s, &input, &params, true)
}

/// Artisan's RoR display limits, -10..45 °C/min (×9/5 for °F).
fn ror_limits(unit: TempUnit) -> (f64, f64) {
    match unit {
        TempUnit::Celsius => (-10.0, 45.0),
        TempUnit::Fahrenheit => (-18.0, 81.0),
    }
}

/// RoR (°/min) of `values` inside `roast`, smoothed by `ror_smoothing`.
///
/// `compute_deltas` treats a missing reading as 0 (as Python's `computeDeltas` does), so
/// the curve is cleaned first: gaps of up to 3 samples are interpolated (`fill_gaps`),
/// and RoR is then computed separately for each contiguous run of valid readings, so a
/// longer gap stays a gap instead of producing a false rise. Within a run, dropouts are
/// median-filtered and values outside Artisan's RoR limits are dropped. A channel with no
/// readings (e.g. ET of a bean-only probe) yields NaN throughout.
fn ror(time_s: &[f64], values: &[f64], ds: usize, ror_smoothing: u32, roast: RangeInclusive<usize>, unit: TempUnit) -> Vec<f64> {
    let n = time_s.len().min(values.len());
    let mut out = vec![f64::NAN; n];
    let with_dropouts: Vec<f64> = values[..n].iter().map(|v| if v.is_finite() { *v } else { -1.0 }).collect();
    let filled = artisan_units::fill_gaps(&with_dropouts, 3);
    let valid = |i: usize| filled[i].is_finite() && filled[i] != -1.0;
    let (lo, hi) = (*roast.start(), (*roast.end()).min(n.saturating_sub(1)));
    let mut i = 0;
    while i < n {
        if !valid(i) {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && valid(i) {
            i += 1;
        }
        let end = i; // exclusive
        // Only the part of the run inside the roast is reported.
        let (a, b) = (start.max(lo), (end - 1).min(hi));
        if a > b || end - start < 2 {
            continue;
        }
        let input: Vec<Option<f64>> = filled[start..end].iter().map(|&v| Some(v)).collect();
        let params = DeltaParams {
            ds: ds.min(end - start - 1).max(1),
            optimal_smoothing: true,
            delta_filter: ror_smoothing as usize,
            roast: (a - start)..=(b - start),
            replace_error_values: true,
            filter_dropouts: true,
            medfilt_factor: 5,
            ror_limits: Some(ror_limits(unit)),
            ..Default::default()
        };
        for (k, v) in compute_deltas(&time_s[start..end], &input, &params, None).into_iter().enumerate() {
            out[start + k] = v.unwrap_or(f64::NAN);
        }
    }
    out
}

fn empty_statistics() -> RoastStatistics {
    let n = f64::NAN;
    RoastStatistics {
        total_time_s: n,
        charge_bt: n,
        charge_et: n,
        turning_point_time_s: n,
        turning_point_bt: n,
        dry_end_time_s: n,
        fc_start_time_s: n,
        drop_time_s: n,
        drop_bt: n,
        drop_et: n,
        dtr_percent: n,
        mean_ror_bt: n,
        auc: n,
        weight_loss_percent: n,
    }
}

/// A phase between two event indices. `temp_rise` and `mean_ror` come from the core's
/// per-phase values, which Artisan measures from the turning point (drying) or from the
/// previous boundary; the durations and shares are from this profile's event times.
fn phase(name: &str, a: usize, b: usize, time_s: &[f64], total_s: f64, temp_rise: f64, mean_ror: f64) -> Option<Phase> {
    if b <= a {
        return None;
    }
    let duration_s = time_s[b] - time_s[a];
    Some(Phase {
        name: name.to_string(),
        start_s: time_s[a],
        end_s: time_s[b],
        duration_s,
        percent: duration_s / total_s * 100.0,
        temp_rise,
        mean_ror,
    })
}

pub(crate) fn analyze(p: &Profile, settings: &AnalysisSettings) -> RoastAnalysis {
    let dst = settings.unit;
    let src = unit_of(p);
    let timex = p.timex();
    let n = timex.len();
    let Some(&first) = timex.first() else {
        return RoastAnalysis {
            series: RoastSeries { time_s: vec![], et: vec![], bt: vec![], ror_et: vec![], ror_bt: vec![] },
            events: vec![],
            phases: vec![],
            statistics: empty_statistics(),
            unit: dst,
        };
    };

    let charge = p.event_index(RoastEvent::Charge);
    let dry = p.event_index(RoastEvent::DryEnd);
    let fcs = p.event_index(RoastEvent::FcStart);
    let drop = p.event_index(RoastEvent::Drop);
    let origin = charge.map_or(first, |c| timex[c]);
    let time_s: Vec<f64> = timex.iter().map(|t| t - origin).collect();

    // Series arrays are always `n` long; missing samples are padded with NaN.
    let pad = |mut v: Vec<f64>| {
        v.resize(n, f64::NAN);
        v
    };
    let et_u = unit_values(&pad(p.temp1()), src, dst);
    let bt_u = unit_values(&pad(p.temp2()), src, dst);
    let et_s = smoothed(&time_s, &et_u, settings.smoothing_window);
    let bt_s = smoothed(&time_s, &bt_u, settings.smoothing_window);

    // RoR is defined from CHARGE to DROP (or the ends of the profile when unset).
    let roast = charge.unwrap_or(0)..=drop.unwrap_or(n - 1);
    let ds = window_samples(&time_s, settings.ror_window_s);
    let ror_et = ror(&time_s, &et_u, ds, settings.ror_smoothing_window, roast.clone(), settings.unit);
    let ror_bt = ror(&time_s, &bt_u, ds, settings.ror_smoothing_window, roast, settings.unit);

    let events = RoastEvent::ALL
        .iter()
        .filter_map(|&ev| {
            let i = p.event_index(ev)?;
            Some(RoastEventMark {
                kind: from_core_event(ev),
                label: ev.label().to_string(),
                time_s: time_s[i],
                et: et_s[i],
                bt: bt_s[i],
                index: i as u32,
            })
        })
        .collect();

    // Statistics that need the whole roast come from the core; the times are ours.
    let opts = ComputedOptions {
        auc_begin: AucBegin::Tp,
        auc_base: Some(auc_base(src)),
        ..Default::default()
    };
    let computed = p.computed_with(&opts);
    let charge_s = charge.is_some();
    let tp = computed
        .tp_idx
        .and_then(|i| usize::try_from(i).ok())
        .filter(|&i| i < n && charge_s);
    let at = |series: &[f64], i: Option<usize>| i.map_or(f64::NAN, |i| series[i]);
    let cd = match (charge, drop) {
        (Some(c), Some(d)) if d > c => Some((c, d)),
        _ => None,
    };
    let total_s = cd.map_or(f64::NAN, |(c, d)| time_s[d] - time_s[c]);
    let time_at = |i: Option<usize>| i.map_or(f64::NAN, |i| time_s[i]);

    let dtr_percent = match (cd, fcs) {
        (Some((_, d)), Some(f)) if f <= d => (time_s[d] - time_s[f]) / total_s * 100.0,
        _ => f64::NAN,
    };
    let statistics = RoastStatistics {
        total_time_s: total_s,
        charge_bt: at(&bt_s, charge),
        charge_et: at(&et_s, charge),
        turning_point_time_s: time_at(tp),
        turning_point_bt: at(&bt_s, tp),
        dry_end_time_s: time_at(dry),
        fc_start_time_s: time_at(fcs),
        drop_time_s: time_at(drop),
        drop_bt: at(&bt_s, drop),
        drop_et: at(&et_s, drop),
        dtr_percent,
        mean_ror_bt: mean_ror(&time_s, &bt_s, tp.or(charge), drop),
        // The core integrates the area in Celsius whatever the profile unit.
        auc: computed.auc.map_or(f64::NAN, |a| delta_convert(a as f64, TempUnit::Celsius, dst)),
        weight_loss_percent: computed.weight_loss.unwrap_or(f64::NAN),
    };

    // Phases need CHARGE and DROP; each one also needs its own boundary events.
    let mut phases = Vec::new();
    if let Some((c, d)) = cd {
        let total = time_s[d] - time_s[c];
        let dl = |v: Option<f64>| v.map_or(f64::NAN, |v| delta_convert(v, src, dst));
        let rr = |v: Option<f64>| v.map_or(f64::NAN, |v| delta_convert(v, src, dst));
        let drying = dry
            .filter(|&x| x > c)
            .and_then(|x| phase("Drying", c, x, &time_s, total, dl(computed.dry_phase_delta_temp), rr(computed.dry_phase_ror)));
        let maillard = dry
            .zip(fcs)
            .and_then(|(x, f)| phase("Maillard", x, f, &time_s, total, dl(computed.mid_phase_delta_temp), rr(computed.mid_phase_ror)));
        let development = fcs
            .filter(|&f| f < d)
            .and_then(|f| phase("Development", f, d, &time_s, total, dl(computed.finish_phase_delta_temp), rr(computed.finish_phase_ror)));
        phases.extend([drying, maillard, development].into_iter().flatten());
    }

    RoastAnalysis {
        series: RoastSeries { time_s, et: et_s, bt: bt_s, ror_et, ror_bt },
        events,
        phases,
        statistics,
        unit: dst,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_samples_from_seconds() {
        let t: Vec<f64> = (0..100).map(f64::from).collect();
        assert_eq!(window_samples(&t, 15.0), 15);
        assert_eq!(window_samples(&[0.0], 15.0), 1);
        assert_eq!(window_samples(&t, 0.0), 1);
    }

    #[test]
    fn units_convert_and_missing_stays_nan() {
        let v = unit_values(&[100.0, -1.0, f64::NAN], TempUnit::Celsius, TempUnit::Fahrenheit);
        assert!((v[0] - 212.0).abs() < 1e-9);
        assert!(v[1].is_nan() && v[2].is_nan());
    }

    #[test]
    fn empty_profile_gives_empty_analysis() {
        let a = analyze(&Profile::default(), &crate::default_analysis_settings());
        assert!(a.series.time_s.is_empty());
        assert!(a.statistics.total_time_s.is_nan());
    }
}

/// Mean BT rate of rise (degrees/min) from `from` (TP, or CHARGE) to DROP, independent
/// of DRY END. NaN without both endpoints, a positive time span and finite temperatures.
fn mean_ror(time_s: &[f64], bt: &[f64], from: Option<usize>, drop: Option<usize>) -> f64 {
    match (from, drop) {
        (Some(a), Some(b)) if b > a && b < time_s.len() && b < bt.len() => {
            let dt = time_s[b] - time_s[a];
            let (t0, t1) = (bt[a], bt[b]);
            if dt > 0.0 && t0.is_finite() && t1.is_finite() {
                (t1 - t0) / dt * 60.0
            } else {
                f64::NAN
            }
        }
        _ => f64::NAN,
    }
}

#[cfg(test)]
mod mean_ror_tests {
    use super::{mean_ror, ror};
    use crate::TempUnit;

    #[test]
    fn long_gaps_stay_gaps_and_empty_channels_have_no_ror() {
        // Flat 90 °C at 1 s with six missing readings in the middle (longer than fill_gaps fills).
        let t: Vec<f64> = (0..200).map(|i| i as f64).collect();
        let mut bt = vec![90.0; 200];
        for v in &mut bt[100..106] {
            *v = f64::NAN;
        }
        let r = ror(&t, &bt, 30, 3, 0..=199, TempUnit::Celsius);
        assert!(r[100..106].iter().all(|v| v.is_nan()), "gap must stay a gap");
        let worst = r.iter().filter(|v| v.is_finite()).fold(0.0_f64, |m, v| m.max(v.abs()));
        assert!(worst < 1.0, "false rise of {worst} °C/min around a long gap");
        let et = vec![f64::NAN; 200];
        assert!(ror(&t, &et, 30, 3, 0..=199, TempUnit::Celsius).iter().all(|v| v.is_nan()));
    }

    #[test]
    fn dropouts_do_not_spike_ror() {
        // BT rising 10 °C/min, sampled every 2 s, with a single and a double dropout.
        let t: Vec<f64> = (0..300).map(|i| i as f64 * 2.0).collect();
        let mut bt: Vec<f64> = t.iter().map(|s| 100.0 + s / 6.0).collect();
        bt[100] = f64::NAN;
        bt[200] = f64::NAN;
        bt[201] = f64::NAN;
        let r = ror(&t, &bt, 8, 3, 0..=299, TempUnit::Celsius);
        // Short gaps are interpolated, so RoR is continuous (the RoR limits alone
        // would only hide a spike as a gap) and stays at 10 °C/min.
        assert!(r[20..280].iter().all(|v| v.is_finite()), "RoR has gaps near short dropouts");
        let worst = r[20..280].iter().fold(0.0_f64, |m, v| m.max((v - 10.0).abs()));
        assert!(worst < 1.0, "RoR deviates by {worst} °C/min near dropouts");
    }

    #[test]
    fn mean_ror_needs_only_endpoints() {
        let t = [0.0, 60.0, 600.0];
        let bt = [100.0, 110.0, 200.0];
        assert!((mean_ror(&t, &bt, Some(0), Some(2)) - 10.0).abs() < 1e-9);
        assert!(mean_ror(&t, &bt, Some(2), Some(2)).is_nan());
        assert!(mean_ror(&t, &bt, None, Some(2)).is_nan());
        assert!(mean_ror(&t, &[100.0, 110.0, f64::NAN], Some(0), Some(2)).is_nan());
    }
}

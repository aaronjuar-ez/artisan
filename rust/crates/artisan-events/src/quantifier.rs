//! Event quantifiers: turn a sampled temperature curve into slider events.
//!
//! A quantifier watches one curve (ET, BT or an extra device channel). Each
//! sampling interval it bins the latest value into the slider's steps and,
//! when the bin changes and the value moved far enough, records an event of
//! that quantifier's type. Ported from `process_active_quantifiers`,
//! `computeLinespace` and `digitize` in `main.py`.
//!
//! The Python uses numpy's `linspace` and `digitize`; [`linspace`] and
//! [`digitize_index`] reproduce those, including the bin direction for
//! descending ranges.

use artisan_units::float2float;

use crate::event::EventList;
use crate::slider::SliderRange;

/// Errors from quantifier computations.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum QuantifierError {
    /// The step count came out negative, which numpy rejects.
    #[error("number of quantifier steps must be non-negative, got {0}")]
    NegativeSampleCount(i64),
    /// The bin grid has fewer than two points, so no threshold can be derived.
    #[error("quantifier grid has {0} point(s), at least 2 are needed")]
    GridTooShort(usize),
}

/// Quantifier settings of one event slider (`eventquantifier*` in `main.py`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuantifierConfig {
    /// `eventquantifieractive`: whether the quantifier runs.
    pub active: bool,
    /// `eventquantifiersource`: see [`quantifier_source`].
    pub source: i64,
    /// `eventquantifierSV`: true if the source delivers the set value, so no
    /// blocking after a move is applied.
    pub sv_mode: bool,
    /// `eventquantifiermin`: lower end of the quantifier grid.
    pub min: i64,
    /// `eventquantifiermax`: upper end of the quantifier grid.
    pub max: i64,
    /// `eventquantifiercoarse`: 1 = steps of 10, 2 = steps of 5, otherwise steps of 1.
    pub coarse: i64,
    /// `eventquantifieraction`: whether a quantified event also fires the slider action.
    pub action: bool,
}

impl Default for QuantifierConfig {
    fn default() -> Self {
        Self {
            active: false,
            source: 0,
            sv_mode: false,
            min: 0,
            max: 100,
            coarse: 0,
            action: false,
        }
    }
}

/// Threshold fractions of the step size, `eventquantifierthreshold*`.
///
/// A new bin is only accepted if the curve moved more than this fraction of a
/// step since the last accepted value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuantifierThresholds {
    /// Used when the step size is 1 (`eventquantifierthresholdfine`).
    pub fine: f64,
    /// Used when the step size is 5 (`eventquantifierthresholdmed`).
    pub medium: f64,
    /// Used when the step size is 10 (`eventquantifierthresholdcoarse`).
    pub coarse: f64,
}

impl Default for QuantifierThresholds {
    fn default() -> Self {
        Self {
            fine: 0.5,
            medium: 0.5,
            coarse: 0.5,
        }
    }
}

/// A quantifier's settings together with its bin grid and thresholds, ready for sampling.
///
/// The grid is computed once from `config` and `range` by [`QuantifierSetup::new`],
/// and is rebuilt whenever the settings change.
#[derive(Debug, Clone, PartialEq)]
pub struct QuantifierSetup {
    /// The quantifier settings.
    pub config: QuantifierConfig,
    /// The slider range the bins are clamped to.
    pub range: SliderRange,
    /// The threshold fractions.
    pub thresholds: QuantifierThresholds,
    grid: Vec<f64>,
}

impl QuantifierSetup {
    /// Validates the settings and computes the bin grid ([`quantifier_grid`]).
    pub fn new(
        config: QuantifierConfig,
        range: SliderRange,
        thresholds: QuantifierThresholds,
    ) -> Result<Self, QuantifierError> {
        let grid = quantifier_grid(&range, &config)?;
        Ok(Self {
            config,
            range,
            thresholds,
            grid,
        })
    }

    /// The bin grid, from the quantifier `min` to `max`.
    pub fn grid(&self) -> &[f64] {
        &self.grid
    }
}

/// The curve a quantifier reads (`quantifier2tempandtime`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantifierSource {
    /// Source 0: the ET curve (`temp1`).
    Et,
    /// Source 1: the BT curve (`temp2`).
    Bt,
    /// Source `2 + 2*device` or `3 + 2*device`: an extra device curve. `odd` selects `extratemp2`.
    Extra {
        /// Extra device index, `(source - 2) / 2`.
        device: usize,
        /// True for `extratemp2`, false for `extratemp1`.
        odd: bool,
    },
    /// Any other (negative) source. The Python never reads a curve for it.
    Unknown,
}

/// Maps a quantifier source number to the curve it reads.
///
/// ```
/// use artisan_events::quantifier::{quantifier_source, QuantifierSource};
/// assert_eq!(quantifier_source(0), QuantifierSource::Et);
/// assert_eq!(quantifier_source(5), QuantifierSource::Extra { device: 1, odd: true });
/// ```
pub fn quantifier_source(source: i64) -> QuantifierSource {
    match source {
        0 => QuantifierSource::Et,
        1 => QuantifierSource::Bt,
        s if s >= 2 => {
            let x = s - 2;
            QuantifierSource::Extra {
                device: (x / 2) as usize,
                odd: x % 2 == 1,
            }
        }
        _ => QuantifierSource::Unknown,
    }
}

/// numpy's `linspace(start, stop, num)` with `endpoint=True`.
///
/// Values are `i * step + start` with `step = (stop - start) / (num - 1)`, and
/// the last value is exactly `stop`. This matches numpy's float operations, so
/// the bin edges agree bit for bit.
///
/// ```
/// use artisan_events::quantifier::linspace;
/// assert_eq!(linspace(0.0, 10.0, 3), vec![0.0, 5.0, 10.0]);
/// assert!(linspace(0.0, 1.0, 0).is_empty());
/// ```
pub fn linspace(start: f64, stop: f64, num: usize) -> Vec<f64> {
    match num {
        0 => Vec::new(),
        1 => vec![start],
        _ => {
            let div = (num - 1) as f64;
            let delta = stop - start;
            let step = delta / div;
            let mut y: Vec<f64> = (0..num).map(|i| i as f64).collect();
            if step == 0.0 {
                for v in &mut y {
                    *v = (*v / div) * delta;
                }
            } else {
                for v in &mut y {
                    *v *= step;
                }
            }
            for v in &mut y {
                *v += start;
            }
            y[num - 1] = stop;
            y
        }
    }
}

/// The bin of `x` in `bins`, as numpy's `digitize(x, bins)` (`right=False`).
///
/// For increasing bins this returns the count of bins `<= x`. For decreasing
/// bins it returns the count of bins `> x`. NaN gives `bins.len()`, as numpy
/// sorts NaN last.
///
/// ```
/// use artisan_events::quantifier::digitize_index;
/// let bins = [0.0, 5.0, 10.0];
/// assert_eq!(digitize_index(-1.0, &bins), 0);
/// assert_eq!(digitize_index(5.0, &bins), 2);
/// assert_eq!(digitize_index(12.0, &bins), 3);
/// ```
pub fn digitize_index(x: f64, bins: &[f64]) -> usize {
    if x.is_nan() {
        return bins.len();
    }
    let increasing = bins.len() < 2 || bins[0] <= bins[bins.len() - 1];
    if increasing {
        bins.iter().filter(|&&b| b <= x).count()
    } else {
        bins.iter().filter(|&&b| b > x).count()
    }
}

/// Bin grid of a quantifier (`computeLinespace`).
///
/// The number of points comes from the slider range and the quantifier's
/// coarse setting: `round((max - min) / 10) + 1` for steps of 10 (ties to
/// even), `round((max - min) / 5) + 1` for steps of 5, and `max - min + 1`
/// otherwise. The points run from the quantifier `min` to `max`.
pub fn quantifier_grid(
    range: &SliderRange,
    cfg: &QuantifierConfig,
) -> Result<Vec<f64>, QuantifierError> {
    let span = range.max - range.min;
    let num = match cfg.coarse {
        1 => (((span as f64) / 10.0).round_ties_even() as i64) + 1,
        2 => (((span as f64) / 5.0).round_ties_even() as i64) + 1,
        _ => span + 1,
    };
    if num < 0 {
        return Err(QuantifierError::NegativeSampleCount(num));
    }
    Ok(linspace(cfg.min as f64, cfg.max as f64, num as usize))
}

/// Quantizes a curve value to a slider position in `[min/10, max/10]` (`digitize`).
///
/// The result is `((bin - 1) * step + slider_min) / 10`, clamped to
/// `[slider_min / 10, slider_max / 10]`, where `step` is 10, 5 or 1 from
/// `coarse`. That is the slider position divided by ten, without the internal
/// `+1` offset of event values.
pub fn quantize(value: f64, bins: &[f64], range: &SliderRange, coarse: i64) -> f64 {
    let factor: i64 = match coarse {
        1 => 10,
        2 => 5,
        _ => 1,
    };
    let bin = digitize_index(value, bins) as i64;
    let r = ((bin - 1) * factor + range.min) as f64 / 10.0;
    let lo = range.min as f64 / 10.0;
    let hi = range.max as f64 / 10.0;
    r.min(hi).max(lo)
}

/// The value recorded for a quantified event (`float2float((v + 10) / 10)`).
///
/// `v` is the quantized value times ten, as returned in [`Quantified::value`].
pub fn recorded_event_value(v: f64) -> f64 {
    float2float((v + 10.0) / 10.0, 1)
}

/// Seconds a PV quantifier stays blocked after a slider or button move (`sampling_seconds_to_block_quantifiction`).
pub const BLOCK_SECONDS: f64 = 45.0;

/// Sampling ticks a PV quantifier stays blocked after a move (`blockTicks`).
///
/// `max(1, round(45 / (delay_ms / 1000)) + 1)`, with ties rounded to even.
///
/// ```
/// use artisan_events::quantifier::block_ticks;
/// assert_eq!(block_ticks(1000), 46);
/// assert_eq!(block_ticks(2000), 23);
/// ```
pub fn block_ticks(delay_ms: i64) -> i64 {
    let seconds_per_tick = delay_ms as f64 / 1000.0;
    let ticks = (BLOCK_SECONDS / seconds_per_tick).round_ties_even() as i64;
    1.max(ticks + 1)
}

/// Mutable per-channel quantifier state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuantifierState {
    /// Sampling ticks left before a PV quantifier may fire again
    /// (`block_quantification_sampling_ticks`).
    pub block_ticks: i64,
    /// Last accepted bin, in the units of [`quantize`] (`lastdigitizedvalue`).
    pub last_digitized_value: Option<f64>,
    /// Curve value at the last accepted bin (`lastdigitizedtemp`).
    pub last_digitized_temp: Option<f64>,
    /// Base for relative +/- actions (`extraeventsactionslastvalue`). Shared with the slider and button code.
    pub last_action_value: Option<i64>,
}

/// A quantified event to record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quantified {
    /// The event type, which is the channel index `0..=3`.
    pub event_type: usize,
    /// Quantized value times ten, as passed to `establishQuantifiedEventSignal`.
    pub value: f64,
    /// The new base for relative +/- actions, `int(round(value))`.
    pub action_value: i64,
}

impl QuantifierState {
    /// Blocks PV quantification for `ticks` sampling intervals (after a slider or button move).
    pub fn block(&mut self, ticks: i64) {
        self.block_ticks = ticks;
    }

    /// Processes one sampling interval for `channel`, as `process_active_quantifiers` does for one channel.
    ///
    /// * `curve_last` is the newest value of the source curve, or `None` if the
    ///   curve is missing or empty.
    /// * `events` supplies the last recorded value of the channel's type, so a
    ///   repeat of that value is not recorded again.
    ///
    /// An inactive quantifier changes nothing. An active one counts down its
    /// block and, unless blocked (PV mode only), returns an event when the bin
    /// changed and moved more than the threshold.
    pub fn sample(
        &mut self,
        channel: usize,
        setup: &QuantifierSetup,
        curve_last: Option<f64>,
        events: &EventList,
    ) -> Result<Option<Quantified>, QuantifierError> {
        let cfg = &setup.config;
        let range = &setup.range;
        let linspace = setup.grid();
        let thresholds = &setup.thresholds;
        if !cfg.active {
            return Ok(None);
        }
        self.block_ticks = (self.block_ticks - 1).max(0);
        if !(cfg.sv_mode || self.block_ticks == 0) {
            return Ok(None);
        }
        let Some(t) = curve_last else {
            return Ok(None);
        };
        if linspace.len() < 2 {
            return Err(QuantifierError::GridTooShort(linspace.len()));
        }
        let threshold = match cfg.coarse {
            1 => thresholds.coarse,
            2 => thresholds.medium,
            _ => thresholds.fine,
        };
        let linespace_threshold = (linspace[1] - linspace[0]).abs() * threshold;
        if t == -1.0 {
            // -1 is the error value of the curve
            return Ok(None);
        }
        let d = quantize(t, linspace, range, cfg.coarse);
        let changed = match self.last_digitized_value {
            None => true,
            Some(ld) => {
                ld != d
                    && match self.last_digitized_temp {
                        None => true,
                        Some(lt) => linespace_threshold < (t - lt).abs(),
                    }
            }
        };
        if !changed {
            return Ok(None);
        }
        let v = d * 10.0;
        self.last_digitized_value = Some(d);
        self.last_digitized_temp = Some(t);
        let last = events.last_value_of_type(channel as i64);
        if last.is_some_and(|lv| recorded_event_value(v) == lv) {
            return Ok(None);
        }
        let action_value = v.round_ties_even() as i64;
        self.last_action_value = Some(action_value);
        Ok(Some(Quantified {
            event_type: channel,
            value: v,
            action_value,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linspace_matches_numpy_endpoints() {
        assert_eq!(linspace(0.0, 100.0, 1), vec![0.0]);
        let v = linspace(20.0, 80.0, 13);
        assert_eq!(v[0], 20.0);
        assert_eq!(*v.last().unwrap(), 80.0);
        assert_eq!(v[1], 25.0);
        assert_eq!(linspace(5.0, 5.0, 3), vec![5.0, 5.0, 5.0]);
    }

    #[test]
    fn grid_size_depends_on_coarse() {
        let range = SliderRange {
            min: 0,
            max: 100,
            coarse: 0,
        };
        let mut cfg = QuantifierConfig::default();
        assert_eq!(quantifier_grid(&range, &cfg).unwrap().len(), 101);
        cfg.coarse = 1;
        assert_eq!(quantifier_grid(&range, &cfg).unwrap().len(), 11);
        cfg.coarse = 2;
        assert_eq!(quantifier_grid(&range, &cfg).unwrap().len(), 21);
        let odd = SliderRange {
            min: 3,
            max: 47,
            coarse: 0,
        };
        cfg.coarse = 1;
        // (44 / 10) = 4.4 rounds to 4, plus 1
        assert_eq!(quantifier_grid(&odd, &cfg).unwrap().len(), 5);
    }

    #[test]
    fn grid_rejects_negative_counts() {
        let range = SliderRange {
            min: 10,
            max: 0,
            coarse: 0,
        };
        let cfg = QuantifierConfig::default();
        assert_eq!(
            quantifier_grid(&range, &cfg),
            Err(QuantifierError::NegativeSampleCount(-9))
        );
    }

    #[test]
    fn digitize_respects_bin_direction() {
        let inc = [0.0, 5.0, 10.0];
        assert_eq!(digitize_index(5.0, &inc), 2);
        let dec = [10.0, 5.0, 0.0];
        assert_eq!(digitize_index(5.0, &dec), 1);
        assert_eq!(digitize_index(-1.0, &dec), 3);
        assert_eq!(digitize_index(11.0, &dec), 0);
    }

    #[test]
    fn quantize_clamps_to_slider_range() {
        let range = SliderRange {
            min: 0,
            max: 100,
            coarse: 0,
        };
        let grid = linspace(0.0, 100.0, 101);
        // results are in tenths: bin 38 of a step-1 grid is 37 / 10
        assert_eq!(quantize(37.4, &grid, &range, 0), 3.7);
        assert_eq!(quantize(-5.0, &grid, &range, 0), 0.0);
        assert_eq!(quantize(250.0, &grid, &range, 0), 10.0);
        let coarse_grid = linspace(0.0, 100.0, 11);
        assert_eq!(quantize(37.4, &coarse_grid, &range, 1), 3.0);
    }

    #[test]
    fn block_ticks_follow_the_sampling_rate() {
        assert_eq!(block_ticks(1000), 46);
        assert_eq!(block_ticks(2000), 23);
        assert_eq!(block_ticks(250), 181);
        assert_eq!(block_ticks(60_000), 2); // round(0.75) = 1, plus 1
    }

    #[test]
    fn source_mapping() {
        assert_eq!(
            quantifier_source(2),
            QuantifierSource::Extra {
                device: 0,
                odd: false
            }
        );
        assert_eq!(
            quantifier_source(3),
            QuantifierSource::Extra {
                device: 0,
                odd: true
            }
        );
        assert_eq!(
            quantifier_source(4),
            QuantifierSource::Extra {
                device: 1,
                odd: false
            }
        );
        assert_eq!(quantifier_source(-1), QuantifierSource::Unknown);
    }

    #[test]
    fn sample_fires_once_per_bin_change() {
        let range = SliderRange {
            min: 0,
            max: 100,
            coarse: 0,
        };
        let cfg = QuantifierConfig {
            active: true,
            ..QuantifierConfig::default()
        };
        let setup = QuantifierSetup::new(cfg, range, QuantifierThresholds::default()).unwrap();
        let mut st = QuantifierState::default();
        let mut events = EventList::new();
        let first = st.sample(0, &setup, Some(37.2), &events).unwrap().unwrap();
        assert_eq!(first.event_type, 0);
        assert_eq!(first.value, 37.0);
        assert_eq!(first.action_value, 37);
        events.add_event(0, 0, "Q", recorded_event_value(first.value));
        // same bin again: nothing
        assert!(st.sample(0, &setup, Some(37.3), &events).unwrap().is_none());
        // -1 is an error value
        assert!(st.sample(0, &setup, Some(-1.0), &events).unwrap().is_none());
    }

    #[test]
    fn inactive_or_blocked_channels_do_not_fire() {
        let range = SliderRange {
            min: 0,
            max: 100,
            coarse: 0,
        };
        let mut cfg = QuantifierConfig {
            active: false,
            ..QuantifierConfig::default()
        };
        let events = EventList::new();
        let mut st = QuantifierState {
            block_ticks: 2,
            ..QuantifierState::default()
        };
        let setup =
            QuantifierSetup::new(cfg.clone(), range, QuantifierThresholds::default()).unwrap();
        assert!(st.sample(0, &setup, Some(50.0), &events).unwrap().is_none());
        assert_eq!(st.block_ticks, 2);
        cfg.active = true;
        let setup =
            QuantifierSetup::new(cfg.clone(), range, QuantifierThresholds::default()).unwrap();
        // block 2 -> 1: still blocked in PV mode
        assert!(st.sample(0, &setup, Some(50.0), &events).unwrap().is_none());
        assert_eq!(st.block_ticks, 1);
        // block 1 -> 0: allowed, fires
        assert!(st.sample(0, &setup, Some(50.0), &events).unwrap().is_some());
        assert_eq!(st.block_ticks, 0);
        // SV mode is never blocked
        let sv = QuantifierSetup::new(
            QuantifierConfig {
                sv_mode: true,
                ..cfg
            },
            range,
            QuantifierThresholds::default(),
        )
        .unwrap();
        let mut st2 = QuantifierState {
            block_ticks: 9,
            ..QuantifierState::default()
        };
        assert!(st2.sample(0, &sv, Some(50.0), &events).unwrap().is_some());
    }
}

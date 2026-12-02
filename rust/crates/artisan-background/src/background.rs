//! The background (reference) profile model, ported from `canvas.py`
//! (`backgroundBTat` and friends, `movebackground`, `timealign`) and from the
//! loading code in `main.py` (`loadbackground`).

use artisan_profile::Profile;
use artisan_signal::ror::{compute_deltas, DeltaParams};
use artisan_signal::smooth::{smooth_list, SmoothParams};
use artisan_units::{arrays::fill_gaps, events::events_internal_to_external_value, timearray2index};

use crate::numeric::{linspace, py_round_int};
use crate::settings::BackgroundSettings;

/// Number of entries in `timeindex` (CHARGE, DRY, FCs, FCe, SCs, SCe, DROP, COOL).
pub const TIMEINDEX_LEN: usize = 8;

/// One special event of the background profile.
#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundEvent {
    /// Index into the background time axis (`backgroundEvents`).
    pub index: usize,
    /// Event type, 0..=3 for the custom event types (`backgroundEtypes`).
    pub etype: i64,
    /// Internal event value (`backgroundEvalues`).
    pub value: f64,
    /// Event description (`backgroundEStrings`).
    pub text: String,
}

/// Direction of a manual background move (`movebackground`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Raise the temperature curves by `step` degrees.
    Up,
    /// Lower the temperature curves by `step` degrees.
    Down,
    /// Shift the background time axis `step` seconds earlier.
    Left,
    /// Shift the background time axis `step` seconds later.
    Right,
}

impl Direction {
    /// Whether the move changes the time axis (and so the replay bookkeeping).
    pub fn shifts_time(self) -> bool {
        matches!(self, Direction::Left | Direction::Right)
    }
}

/// Errors from [`Background::movebackground`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BackgroundError {
    /// The background curves do not have matching lengths, so nothing is moved
    /// (Python: "Unable to move background").
    #[error("unable to move background: curve lengths do not match")]
    UnableToMove,
    /// The background profile could not be loaded.
    #[error("profile has no time axis")]
    NoTimeAxis,
}

/// The two foreground/background timestamps chosen for alignment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlignPoints {
    /// Foreground time (seconds, in `timex` units).
    pub foreground: f64,
    /// Background time (seconds, in `timeB` units) matched to it.
    pub background: f64,
}

/// A reference roast shown behind the live roast.
///
/// `temp1` is ET and `temp2` is BT. Missing readings are `NaN`. Smoothed copies
/// (`stemp*`) and RoR curves (`delta*`) are computed on load.
#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    pub title: String,
    /// Temperature mode of the profile, `'C'` or `'F'`.
    pub mode: char,
    /// Time axis (`timeB`), in seconds, shifted by alignment moves.
    pub time: Vec<f64>,
    pub temp1: Vec<f64>,
    pub temp2: Vec<f64>,
    pub stemp1: Vec<f64>,
    pub stemp2: Vec<f64>,
    /// Extra device time axes (`extratimexB`), one per extra device.
    pub extra_time: Vec<Vec<f64>>,
    pub extra_temp1: Vec<Vec<f64>>,
    pub extra_temp2: Vec<Vec<f64>>,
    pub extra_stemp1: Vec<Vec<f64>>,
    pub extra_stemp2: Vec<Vec<f64>>,
    /// RoR curves (`delta1B` for ET, `delta2B` for BT), `None` outside the roast.
    pub delta1: Vec<Option<f64>>,
    pub delta2: Vec<Option<f64>>,
    /// Event markers into `time` (`timeindexB`).
    pub timeindex: [i64; TIMEINDEX_LEN],
    /// Special events, sorted by index.
    pub events: Vec<BackgroundEvent>,
    /// Sampling interval of the source profile in seconds, if recorded.
    pub sampling_interval: Option<f64>,
    /// Accumulated manual moves (`backgroundprofile_moved_x` / `_y`).
    pub moved_x: i64,
    pub moved_y: i64,
}

/// Reads a numeric list, mapping Python `None` to `NaN`.
fn read_curve(profile: &Profile, key: &str) -> Vec<f64> {
    profile
        .get(key)
        .and_then(|v| v.as_seq())
        .map(|s| s.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect())
        .unwrap_or_default()
}

/// Reads a list of numeric lists (the extra device curves).
fn read_curves(profile: &Profile, key: &str) -> Vec<Vec<f64>> {
    profile
        .get(key)
        .and_then(|v| v.as_seq())
        .map(|outer| {
            outer
                .iter()
                .map(|inner| {
                    inner
                        .as_seq()
                        .map(|s| s.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Replaces `NaN` (missing) with the `-1` dropout marker expected by the smoother.
fn dropouts_as_minus_one(v: &[f64]) -> Vec<f64> {
    v.iter().map(|&x| if x.is_nan() { -1.0 } else { x }).collect()
}

/// Smoothing parameters for the background curves (`smooth_list` call in `loadbackground`).
fn smooth_params<'a>(settings: &BackgroundSettings, a_lin: &'a [f64]) -> SmoothParams<'a> {
    SmoothParams {
        window_len: settings.curvefilter,
        decay_smoothing: !settings.optimal_smoothing,
        a_lin: Some(a_lin),
        medfilt_factor: settings.median_filter_factor,
        filter_dropouts: settings.filter_dropouts,
        ..SmoothParams::default()
    }
}

/// `timetemparray2temp`: linear interpolation at `seconds`, or `None` where
/// Python returns the `-1` sentinel.
///
/// Mirrors the Python exactly, including the negative-index wrap when `seconds`
/// equals the first time stamp.
pub fn timetemparray2temp(time: &[f64], temp: &[f64], seconds: f64) -> Option<f64> {
    let n = time.len();
    if n == 0 || temp.is_empty() || n != temp.len() {
        return None;
    }
    if seconds > time[n - 1] || seconds < time[0] {
        return None;
    }
    let i = time.partition_point(|&x| x < seconds);
    let (ti, tempi) = (time[i], temp[i]);
    if tempi.is_nan() {
        return None;
    }
    if i < n - 1 {
        let j = if i == 0 { n - 1 } else { i - 1 };
        let (tj, tempj) = (time[j], temp[j]);
        if tempj.is_nan() {
            return None;
        }
        let s = (tempi - tempj) / (ti - tj);
        return Some(tempj + s * (seconds - tj));
    }
    Some(tempi)
}

impl Background {
    /// Builds a background from an artisan-profile profile (`loadbackground`).
    ///
    /// Curves are truncated to a common length, short gaps are filled when
    /// `interpolate_drops` is set, and the smoothed curves and RoR curves are
    /// computed with `artisan-signal`. Events are sorted by time.
    pub fn from_profile(profile: &Profile, settings: &BackgroundSettings) -> Result<Self, BackgroundError> {
        let tb_all = read_curve(profile, "timex");
        let t1_all = read_curve(profile, "temp1");
        let t2_all = read_curve(profile, "temp2");
        let data_len = tb_all.len().min(t1_all.len()).min(t2_all.len());
        if data_len == 0 {
            return Err(BackgroundError::NoTimeAxis);
        }
        let tb = tb_all[..data_len].to_vec();
        let t1 = t1_all[..data_len].to_vec();
        let t2 = t2_all[..data_len].to_vec();

        // extra device curves
        let timex_x = read_curves(profile, "extratimex");
        let t1x_raw = read_curves(profile, "extratemp1");
        let t2x_raw = read_curves(profile, "extratemp2");
        let n_extra = timex_x.len().min(t1x_raw.len()).min(t2x_raw.len());
        let mut extra_time = Vec::with_capacity(n_extra);
        let mut extra_temp1 = Vec::with_capacity(n_extra);
        let mut extra_temp2 = Vec::with_capacity(n_extra);
        for c in 0..n_extra {
            let mut tx: Vec<f64> = timex_x[c].iter().take(data_len).copied().collect();
            let mut a: Vec<f64> = t1x_raw[c].iter().take(data_len).copied().collect();
            let mut b: Vec<f64> = t2x_raw[c].iter().take(data_len).copied().collect();
            if tx.len() != data_len {
                tx = tb.clone();
            }
            a.resize(data_len, -1.0);
            b.resize(data_len, -1.0);
            extra_time.push(tx);
            extra_temp1.push(a);
            extra_temp2.push(b);
        }

        // event markers, clamped as in loadbackground
        let mut timeindex = [-1_i64, 0, 0, 0, 0, 0, 0, 0];
        if let Some(v) = profile.get("timeindex").and_then(|v| v.as_i64_vec()) {
            let max_idx = data_len as i64 - 1;
            for (i, x) in v.into_iter().take(TIMEINDEX_LEN).enumerate() {
                timeindex[i] = if i > 0 { x.min(max_idx).max(0) } else { x.min(max_idx).max(-1) };
            }
        }

        // special events, sorted by time (orderBackgroundEvents)
        let ev_index = profile.get("specialevents").and_then(|v| v.as_i64_vec()).unwrap_or_default();
        let ev_type = profile.get("specialeventstype").and_then(|v| v.as_i64_vec()).unwrap_or_default();
        let ev_value = read_curve(profile, "specialeventsvalue");
        let ev_text: Vec<String> = profile
            .get("specialeventsStrings")
            .and_then(|v| v.as_str_vec())
            .unwrap_or_default();
        let n_ev = ev_index.len().min(ev_type.len()).min(ev_value.len()).min(ev_text.len());
        let mut events: Vec<BackgroundEvent> = (0..n_ev)
            .map(|i| BackgroundEvent {
                index: ev_index[i].max(0) as usize,
                etype: ev_type[i],
                value: ev_value[i],
                text: ev_text[i].clone(),
            })
            .collect();
        events.sort_by_key(|e| e.index);

        let sampling_interval = profile.f64_field("samplinginterval");

        let mut bg = Background {
            title: profile.title().to_owned(),
            mode: profile.mode(),
            time: tb,
            temp1: t1,
            temp2: t2,
            stemp1: Vec::new(),
            stemp2: Vec::new(),
            extra_time,
            extra_temp1,
            extra_temp2,
            extra_stemp1: Vec::new(),
            extra_stemp2: Vec::new(),
            delta1: Vec::new(),
            delta2: Vec::new(),
            timeindex,
            events,
            sampling_interval,
            moved_x: 0,
            moved_y: 0,
        };
        bg.smooth_and_delta(settings);
        Ok(bg)
    }

    /// Recomputes the smoothed curves and the RoR curves from the raw curves.
    ///
    /// The smoothing and delta parameters come from `settings`. The raw curves
    /// are filled for short gaps first when `interpolate_drops` is set.
    pub fn smooth_and_delta(&mut self, settings: &BackgroundSettings) {
        let tb = self.time.clone();
        let fill = |v: &[f64]| -> Vec<f64> {
            if settings.interpolate_drops {
                fill_gaps(&dropouts_as_minus_one(v), 3)
            } else {
                dropouts_as_minus_one(v)
            }
        };
        let tb_lin = linspace(
            tb.first().copied().unwrap_or(0.0),
            tb.last().copied().unwrap_or(0.0),
            tb.len(),
        );
        let t1f = fill(&self.temp1);
        let t2f = fill(&self.temp2);
        self.stemp1 = smooth_list(&tb, &t1f, &smooth_params(settings, &tb_lin), true);
        self.stemp2 = smooth_list(&tb, &t2f, &smooth_params(settings, &tb_lin), true);

        self.extra_stemp1.clear();
        self.extra_stemp2.clear();
        for c in 0..self.extra_time.len() {
            let tx = self.extra_time[c].clone();
            let tx_lin = linspace(
                tx.first().copied().unwrap_or(0.0),
                tx.last().copied().unwrap_or(0.0),
                tx.len(),
            );
            let a = fill(&self.extra_temp1[c]);
            let b = fill(&self.extra_temp2[c]);
            self.extra_stemp1.push(smooth_list(&tx, &a, &smooth_params(settings, &tx_lin), true));
            self.extra_stemp2.push(smooth_list(&tx, &b, &smooth_params(settings, &tx_lin), true));
        }

        self.recompute_deltas(settings);
    }

    /// Recomputes `delta1` (ET) and `delta2` (BT) from the smoothed curves
    /// (`recomputeDeltas` in `canvas.py`).
    pub fn recompute_deltas(&mut self, settings: &BackgroundSettings) {
        let lt = self.time.len();
        if lt == 0 {
            return;
        }
        let tb_lin = linspace(self.time[0], self.time[lt - 1], lt);
        let rstart: i64 = if self.timeindex[0] > -1 {
            (self.timeindex[0] + 10).min(lt as i64 - 1)
        } else {
            -1
        };
        let roast_start = if rstart > -1 { rstart as usize } else { 0 };
        let roast_end = if self.timeindex[6] > 0 { self.timeindex[6] as usize } else { lt };
        let ds_et = self.sample_count(settings.delta_et_span, settings.fallback_delta_et_samples);
        let ds_bt = self.sample_count(settings.delta_bt_span, settings.fallback_delta_bt_samples);
        let limits = settings.ror_limit_flag.then_some((settings.ror_limit_min, settings.ror_limit_max));

        let mk = |ds: usize, filter: usize| DeltaParams {
            ds,
            optimal_smoothing: settings.optimal_smoothing,
            timex_lin: Some(&tb_lin),
            delta_filter: filter,
            roast: roast_start..=roast_end,
            polyfit_ror: settings.polyfit_ror,
            medfilt_factor: settings.median_filter_factor_ror,
            filter_dropouts: settings.filter_dropouts,
            ror_limits: limits,
            replace_error_values: true,
        };
        let to_opt = |v: &[f64]| -> Vec<Option<f64>> {
            v.iter().map(|&x| if x.is_nan() { None } else { Some(x) }).collect()
        };
        let t1 = to_opt(&self.stemp1);
        let t2 = to_opt(&self.stemp2);
        self.delta1 = compute_deltas(&self.time, &t1, &mk(ds_et, settings.delta_et_filter), None);
        self.delta2 = compute_deltas(&self.time, &t2, &mk(ds_bt, settings.delta_bt_filter), None);
    }

    /// Sample count for a RoR span: from the sampling interval when known,
    /// otherwise the foreground fallback (`max(1, round(span / interval))`).
    fn sample_count(&self, span: f64, fallback: usize) -> usize {
        match self.sampling_interval {
            Some(interval) => (py_round_int(span / interval)).max(1) as usize,
            None => fallback.max(1),
        }
    }

    // ---- lookups

    fn offset(&self, relative: bool) -> f64 {
        if self.timeindex[0] > -1 && relative {
            self.time.get(self.timeindex[0] as usize).copied().unwrap_or(0.0)
        } else {
            0.0
        }
    }

    /// Background BT at `seconds` (`backgroundBTat`). `None` where Python returns `-1`.
    pub fn bt_at(&self, seconds: f64, relative: bool) -> Option<f64> {
        timetemparray2temp(&self.time, &self.temp2, seconds + self.offset(relative))
    }

    /// Smoothed background BT at `seconds` (`backgroundSmoothedBTat`).
    pub fn smoothed_bt_at(&self, seconds: f64, relative: bool) -> Option<f64> {
        timetemparray2temp(&self.time, &self.stemp2, seconds + self.offset(relative))
    }

    /// Background ET at `seconds` (`backgroundETat`).
    pub fn et_at(&self, seconds: f64, relative: bool) -> Option<f64> {
        timetemparray2temp(&self.time, &self.temp1, seconds + self.offset(relative))
    }

    /// Smoothed background ET at `seconds` (`backgroundSmoothedETat`).
    pub fn smoothed_et_at(&self, seconds: f64, relative: bool) -> Option<f64> {
        timetemparray2temp(&self.time, &self.stemp1, seconds + self.offset(relative))
    }

    /// Extra device curve `n` at `seconds` (`backgroundXTat`). Even `n` is device
    /// `n/2` curve 1 (ET), odd `n` is curve 2 (BT). `None` if the curve is absent.
    pub fn xt_at(&self, n: usize, seconds: f64, relative: bool, smoothed: bool) -> Option<f64> {
        let curves = match (n % 2 == 0, smoothed) {
            (true, false) => &self.extra_temp1,
            (true, true) => &self.extra_stemp1,
            (false, false) => &self.extra_temp2,
            (false, true) => &self.extra_stemp2,
        };
        let temp = curves.get(n / 2)?;
        timetemparray2temp(&self.time, temp, seconds + self.offset(relative))
    }

    /// Index into the background time axis nearest to (or at or before) `seconds`
    /// (`backgroundtime2index`).
    pub fn time_to_index(&self, seconds: f64, nearest: bool) -> Option<usize> {
        timearray2index(&self.time, seconds, nearest)
    }

    // ---- moves

    /// Moves the background (`movebackground`).
    ///
    /// `step` is in seconds for `Left`/`Right` and in degrees for `Up`/`Down`.
    /// Extra device curves move with their parent axis, as in Python. Callers that
    /// move the time axis should also refresh replay state (see
    /// [`Direction::shifts_time`]).
    pub fn movebackground(&mut self, direction: Direction, step: i64) -> Result<(), BackgroundError> {
        let lt = self.time.len();
        let le = self.temp1.len();
        let lb = self.temp2.len();
        if !(lt > 1 && lt == le && lb == le) {
            return Err(BackgroundError::UnableToMove);
        }
        let s = step as f64;
        match direction {
            Direction::Up | Direction::Down => {
                let sign = if direction == Direction::Up { 1.0 } else { -1.0 };
                let d = sign * s;
                for v in self.temp1.iter_mut().chain(self.temp2.iter_mut())
                    .chain(self.stemp1.iter_mut()).chain(self.stemp2.iter_mut())
                {
                    *v += d;
                }
                for c in 0..self.extra_time.len() {
                    for arr in [&mut self.extra_temp1[c], &mut self.extra_temp2[c], &mut self.extra_stemp1[c], &mut self.extra_stemp2[c]] {
                        for v in arr.iter_mut() {
                            *v += d;
                        }
                    }
                }
                self.moved_y += if direction == Direction::Up { step } else { -step };
            }
            Direction::Left | Direction::Right => {
                let d = if direction == Direction::Right { s } else { -s };
                for v in self.time.iter_mut() {
                    *v += d;
                }
                for xt in self.extra_time.iter_mut() {
                    for v in xt.iter_mut() {
                        *v += d;
                    }
                }
                self.moved_x += if direction == Direction::Right { step } else { -step };
            }
        }
        Ok(())
    }

    /// Chooses the foreground/background timestamps to align on (the first half of
    /// `timealign`). `align_event` is 0 for CHARGE, 1..=6 for DRY, FCs, FCe, SCs,
    /// SCe, DROP, and 7 for "the last event that exists".
    ///
    /// `flagstart` and `background_show_full` select the reference used when the
    /// foreground has no CHARGE yet. Returns `None` when nothing can be aligned.
    pub fn align_points(
        &self,
        fg_timex: &[f64],
        fg_timeindex: [i64; TIMEINDEX_LEN],
        align_event: u8,
        flagstart: bool,
        background_show_full: bool,
    ) -> Option<AlignPoints> {
        // DROP, SCe, SCs, FCe, FCs, DRY in Python's elif order
        for k in [6usize, 5, 4, 3, 2, 1] {
            let wanted = align_event as usize == k || align_event == 7;
            if wanted && self.timeindex[k] != 0 && fg_timeindex[k] != 0 {
                let f = *fg_timex.get(fg_timeindex[k] as usize)?;
                let b = *self.time.get(self.timeindex[k] as usize)?;
                return Some(AlignPoints { foreground: f, background: b });
            }
        }
        if self.timeindex[0] != -1 && fg_timeindex[0] != -1 {
            let f = *fg_timex.get(fg_timeindex[0] as usize)?;
            let b = *self.time.get(self.timeindex[0] as usize)?;
            return Some(AlignPoints { foreground: f, background: b });
        }
        if self.timeindex[0] != -1 {
            // no foreground CHARGE yet: align 0:00 to the background CHARGE
            let b = if flagstart && background_show_full {
                self.time.first().copied().unwrap_or(0.0)
            } else if self.time.len() as i64 > self.timeindex[0] {
                self.time[self.timeindex[0] as usize]
            } else {
                0.0
            };
            return Some(AlignPoints { foreground: 0.0, background: b });
        }
        None
    }

    /// Aligns the background to the foreground (`timealign`). Returns the signed
    /// shift in seconds that was applied (0 when already aligned or nothing matched).
    pub fn align(
        &mut self,
        fg_timex: &[f64],
        fg_timeindex: [i64; TIMEINDEX_LEN],
        align_event: u8,
        flagstart: bool,
        background_show_full: bool,
    ) -> Result<i64, BackgroundError> {
        let Some(p) = self.align_points(fg_timex, fg_timeindex, align_event, flagstart, background_show_full) else {
            return Ok(0);
        };
        let difference = p.foreground - p.background;
        if difference > 0.0 {
            let step = py_round_int(difference.abs());
            self.movebackground(Direction::Right, step)?;
            Ok(step)
        } else if difference < 0.0 {
            let step = py_round_int(difference.abs());
            self.movebackground(Direction::Left, step)?;
            Ok(-step)
        } else {
            Ok(0)
        }
    }

    /// Converts the event values to the external slider scale (for display only).
    pub fn event_external_value(&self, i: usize) -> Option<i64> {
        self.events.get(i).map(|e| events_internal_to_external_value(Some(e.value)))
    }
}

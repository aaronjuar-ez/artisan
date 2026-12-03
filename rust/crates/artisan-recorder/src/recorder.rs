//! The live recording engine. Port of the sampling and roast-state logic of
//! `canvas.py` (`sample`, `sample_processing`, `markCharge`..`markCoolEnd`,
//! `OnMonitor`, `OnRecorder`, `OffRecorder`) without plotting or Qt.
//!
//! Two entry points feed the engine:
//!
//! * [`Recorder::tick`] reads the injected [`Device`] once and forwards the reading.
//! * [`Recorder::push_sample`] takes readings from the caller, for example BLE data that
//!   arrives outside Rust. It uses the same pipeline and never blocks or spawns threads.

use std::time::Duration;

use artisan_devices::{ChannelPair, Clock, Device, DeviceError};
use artisan_mathexpr::{Context, RealTime, Samples};
use artisan_profile::{Profile, RoastEvent};
use artisan_pyliteral::Value;
use artisan_units::{find_tp_index, is_proper_temp};

use crate::breaks::{bt_break, check_tp_alarm_time, BreakEvent};
use crate::filters::{
    compute_ror, decay_average, input_filter, round_half_even, FilterCfg, DROPOUT, INTERPOLATE_MAX,
};
use crate::phases::{phases_lcd, LcdInput, PhasesLcd};
use crate::settings::{MathFormula, RecorderSettings, TempMode};

/// Roast phase, derived from the recorded event indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// No CHARGE yet.
    Idle,
    /// CHARGE to DRY END.
    Drying,
    /// DRY END to FC START.
    Maillard,
    /// FC START to DROP.
    Development,
    /// After DROP.
    Cooling,
}

/// Something that happened during a sample or a manual action.
#[derive(Debug, Clone, PartialEq)]
pub enum RecorderEvent {
    /// A roast event was set, by the user or automatically (`auto`).
    Set {
        event: RoastEvent,
        index: usize,
        auto: bool,
    },
    /// A roast event was undone.
    Undone { event: RoastEvent },
    /// The turning point was recognized at `index`.
    TurningPoint { index: usize },
}

/// Result of one sample.
#[derive(Debug, Clone, PartialEq)]
pub struct TickOutput {
    /// Index of the new reading in the series it was stored in.
    pub index: usize,
    /// Time of the reading in seconds.
    pub time: f64,
    /// ET after the input filters, `None` for a dropout.
    pub et: Option<f64>,
    /// BT after the input filters, `None` for a dropout.
    pub bt: Option<f64>,
    /// Plotted ΔET (after smoothing and display limits), `None` when outside the limits.
    pub delta_et: Option<f64>,
    /// Plotted ΔBT (after smoothing and display limits), `None` when outside the limits.
    pub delta_bt: Option<f64>,
    /// Extra channels as `(first, second)`, after the input filters.
    pub extra: Vec<(Option<f64>, Option<f64>)>,
    /// Events fired by this sample.
    pub events: Vec<RecorderEvent>,
    /// Phase LCD values.
    pub lcd: PhasesLcd,
}

/// Latest values for a live display.
#[derive(Debug, Clone, PartialEq)]
pub struct Readout {
    /// Time of the latest reading, if any.
    pub time: Option<f64>,
    pub et: Option<f64>,
    pub bt: Option<f64>,
    pub delta_et: Option<f64>,
    pub delta_bt: Option<f64>,
    /// Seconds since CHARGE, when CHARGE is set.
    pub elapsed_since_charge: Option<f64>,
    pub phase: Phase,
    /// True while recording (as opposed to monitoring only).
    pub recording: bool,
}

/// One temperature channel: the raw readings and the rendered curve and RoR series.
/// Python names are given in the comments.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Channel {
    /// `temp1`/`temp2`: filtered readings, `-1` for dropouts.
    pub raw: Vec<f64>,
    /// `ctimex1`/`ctimex2`: times of the curve points.
    pub curve_t: Vec<f64>,
    /// `ctemp1`/`ctemp2`: curve points, `None` for gaps.
    pub curve: Vec<Option<f64>>,
    /// `tstemp1`/`tstemp2`: smoothed values, `-1` when none.
    pub smooth: Vec<f64>,
    /// `unfiltereddelta1`/`unfiltereddelta2`: RoR before the delta smoothing.
    pub unfiltered: Vec<f64>,
    /// `delta1`/`delta2`: plotted RoR.
    pub delta: Vec<Option<f64>>,
}

impl Channel {
    /// Whether the channel has ever produced a real reading. A channel the
    /// device never fills (e.g. ET on a BT-only meter) reports no delta
    /// instead of the seeded 0.0.
    pub(crate) fn has_reading(&self) -> bool {
        self.raw.iter().any(|&v| v != DROPOUT)
    }
}

impl Channel {
    fn trim(&mut self, m: usize) {
        keep_last(&mut self.raw, m);
        keep_last(&mut self.curve_t, m);
        keep_last(&mut self.curve, m);
        keep_last(&mut self.smooth, m);
        keep_last(&mut self.unfiltered, m);
        keep_last(&mut self.delta, m);
    }
}

fn keep_last<T>(v: &mut Vec<T>, m: usize) {
    if v.len() > m {
        let cut = v.len() - m;
        v.drain(..cut);
    }
}

/// An extra device: its own time base and two channels.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Extra {
    pub timex: Vec<f64>,
    pub ch1: Channel,
    pub ch2: Channel,
}

/// A full series: the recording, or the monitoring buffer.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Series {
    pub timex: Vec<f64>,
    pub et: Channel,
    pub bt: Channel,
    pub extra: Vec<Extra>,
}

impl Series {
    fn trim(&mut self, m: usize) {
        keep_last(&mut self.timex, m);
        self.et.trim(m);
        self.bt.trim(m);
        for e in &mut self.extra {
            keep_last(&mut e.timex, m);
            e.ch1.trim(m);
            e.ch2.trim(m);
        }
    }
}

/// Which automatic event is queued. Python emits these as signals that run after the
/// current sample has been processed, so the queue keeps the same order.
#[derive(Debug, Clone, Copy)]
enum Queued {
    Charge,
    Drop,
    Dry,
    Fcs,
}

const NOT_SET: [i64; 8] = [-1, 0, 0, 0, 0, 0, 0, 0];

/// Length of `aw.channel_tare_values`: ET, BT and 2 channels for each of the 10 extra devices
/// (`nLCDS`). Channels past it are ignored, as Python's list index fails there.
pub const TARE_CHANNELS: usize = 2 + 2 * 10;

fn opt(v: f64) -> Option<f64> {
    if v == DROPOUT {
        None
    } else {
        Some(v)
    }
}

/// Port of the curve and raw-series part of `sample_processing` for one channel.
/// `timex` is the series time base before `tx` is appended. Returns the filtered reading.
fn ingest(
    ch: &mut Channel,
    timex: &[f64],
    tx: f64,
    reading: f64,
    cfg: &FilterCfg,
    bt: bool,
    charge: i64,
) -> f64 {
    let n = ch.raw.len();
    let filters = cfg.any();
    let prev = (filters && n > 0).then(|| ch.raw[n - 1]);
    let prevprev = (filters && n > 1).then(|| ch.raw[n - 2]);

    let v = if cfg.skip {
        reading
    } else {
        input_filter(cfg, timex, &mut ch.raw, tx, reading, bt, charge)
    };

    // copy repaired readings back into the curve, which keeps the pre-repair value
    if filters {
        if let Some(p) = prev {
            if !ch.curve_t.is_empty() && ch.curve_t.last() == timex.last() && p != ch.raw[n - 1] {
                if let Some(last) = ch.curve.last_mut() {
                    *last = Some(ch.raw[n - 1]);
                }
            }
        }
        if let Some(pp) = prevprev {
            let m = ch.curve_t.len();
            if m > 1 && ch.curve_t[m - 2] == timex[n - 2] && pp != ch.raw[n - 2] {
                ch.curve[m - 2] = Some(ch.raw[n - 2]);
            }
        }
    }

    ch.raw.push(v);
    if v != DROPOUT {
        ch.curve_t.push(tx);
        ch.curve.push(Some(v));
    } else {
        let len = ch.raw.len();
        if len > INTERPOLATE_MAX + 1
            && ch.raw[len - (INTERPOLATE_MAX + 1)..]
                .iter()
                .all(|&x| x == DROPOUT)
        {
            ch.curve_t.push(tx);
            ch.curve.push(None);
        }
    }
    v
}

/// The median of a short slice, as `numpy.median`: the middle value, or the mean of the two middle
/// values.
fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// The arrays and realtime values one formula sees: Python's `eval_math_expression` with an
/// `RTsname`. `s` holds the arrays as they are when the formula runs in `sample_processing`.
fn math_context(
    s: &Series,
    t: f64,
    timeindex: [i64; 8],
    phases: [i64; 4],
    settings: &RecorderSettings,
    rt: &RealTime,
    channel_tare: &[f64],
) -> Context {
    let readings = |v: &[f64]| -> Vec<Option<f64>> { v.iter().map(|&x| Some(x)).collect() };
    Context {
        t,
        timex: s.timex.clone(),
        sample: Samples {
            timex: s.timex.clone(),
            temp1: readings(&s.et.raw),
            temp2: readings(&s.bt.raw),
            delta1: s.et.delta.clone(),
            delta2: s.bt.delta.clone(),
            extratimex: s.extra.iter().map(|e| e.timex.clone()).collect(),
            extratemp1: s.extra.iter().map(|e| readings(&e.ch1.raw)).collect(),
            extratemp2: s.extra.iter().map(|e| readings(&e.ch2.raw)).collect(),
        },
        realtime: Some(rt.clone()),
        timeindex,
        phases,
        auto_dry: settings.auto_dry,
        mode_celsius: settings.mode == TempMode::C,
        extradevices: s.extra.len(),
        channel_tare: channel_tare.to_vec(),
        ..Context::default()
    }
}

/// Curve smoothing of one channel (Python `decay_average` over the curve). Pushes the value for
/// the newest curve point to `smooth`.
fn smooth_curve(ch: &mut Channel, curve_filter: usize, interval: f64) {
    // curve smoothing; a dropout in the last window disables the weights
    let n = ch.raw.len();
    let window_start = n.saturating_sub(curve_filter + 1);
    let dropout_in_window = ch.raw[window_start..].contains(&DROPOUT);
    let dw: Vec<f64> = if dropout_in_window {
        vec![1.0]
    } else {
        (1..=curve_filter).map(|x| x as f64).collect()
    };
    let st = if ch.curve.is_empty() {
        DROPOUT
    } else {
        decay_average(&ch.curve_t, &ch.curve, &dw, interval)
    };
    ch.smooth.push(st);
}

/// RoR of one channel before its math formula (Python `compute_ror`). Zero until there are two
/// readings, as Python skips the RoR then.
fn raw_ror(ch: &Channel, timex: &[f64], t_final: f64, ds: usize) -> f64 {
    if timex.len() > 1 {
        compute_ror(t_final, timex, &ch.smooth, &ch.unfiltered, ds)
    } else {
        0.0
    }
}

/// Stores the RoR of one channel after its math formula, and smooths it into the plotted delta.
/// Returns `(RoR before the display limits, plotted value)`. The first value becomes Python's
/// `rateofchange` for the next sample.
fn finish_delta(
    ch: &mut Channel,
    timex: &[f64],
    rate: f64,
    delta_filter: usize,
    interval: f64,
    limits: Option<(f64, f64)>,
) -> (f64, Option<f64>) {
    ch.unfiltered.push(rate);
    let before_limits = if timex.len() > 1 {
        let uf = round_half_even(delta_filter as f64 / 2.0) as usize;
        if delta_filter != 0 && uf != 0 && timex.len() > uf && ch.unfiltered.len() > uf {
            let temp: Vec<Option<f64>> = ch.unfiltered.iter().map(|&x| Some(x)).collect();
            let w: Vec<f64> = (1..=uf).map(|x| x as f64).collect();
            decay_average(timex, &temp, &w, interval)
        } else {
            rate
        }
    } else {
        0.0
    };
    let plot = match limits {
        Some((lo, hi)) if !(lo < before_limits && before_limits < hi) => None,
        _ => Some(before_limits),
    };
    ch.delta.push(plot);
    (before_limits, plot)
}

/// Number of delta samples for a span, as Python's `updateDeltaSamples` computes it.
fn delta_samples(span: f64, interval: f64) -> usize {
    (round_half_even(span / interval).max(1.0)) as usize
}

/// Live recording engine. Owns the device and the clock.
pub struct Recorder {
    device: Box<dyn Device>,
    clock: Box<dyn Clock>,
    settings: RecorderSettings,
    origin: Duration,
    flagon: bool,
    flagstart: bool,
    /// Recording buffers (`self.timex`, ...).
    rec: Series,
    /// Monitoring buffers (`self.on_timex`, ...), trimmed to the curve filter length.
    mon: Series,
    /// `timeindex`: CHARGE, DRY END, FC START, FC END, SC START, SC END, DROP, COOL.
    timeindex: [i64; 8],
    /// `autoChargeIdx`, `autoDropIdx`: a pending index for a manual mark (0 = unset).
    auto_charge_idx: i64,
    auto_drop_idx: i64,
    auto_charge_enabled: bool,
    auto_dry_enabled: bool,
    auto_fcs_enabled: bool,
    auto_drop_enabled: bool,
    /// `TPalarmtimeindex`.
    tp_alarm: Option<usize>,
    /// `afterTP`, latched by `checkTPalarmtime`.
    after_tp: bool,
    /// `phases`: DRY and FC targets, may be changed by the manual buttons.
    phases: [i64; 4],
    /// `rateofchange1` and `rateofchange2`: the ET and BT RoR the next sample's formulas see as
    /// R1 and R2 (the plotted value before the display limits).
    ror: [f64; 2],
    /// `aw.channel_tare_values`: index 0 ET, 1 BT, then the extra channels (`T1..` in formulas).
    channel_tare: Vec<f64>,
    /// Clock times at which a CHARGE timer fires, one per START with the timer on (Python's
    /// `QTimer.singleShot` in `OnRecorder`). Not cancelled by STOP, OFF or a manual CHARGE.
    charge_timer_due: Vec<Duration>,
    /// Events of timers that fired while stopping, handed out by the next sample or
    /// [`poll_charge_timer`](Recorder::poll_charge_timer).
    deferred_events: Vec<RecorderEvent>,
}

impl Recorder {
    /// Creates a recorder that is neither monitoring nor recording. `device` is connected by
    /// [`start_monitoring`](Self::start_monitoring).
    pub fn new(device: Box<dyn Device>, clock: Box<dyn Clock>, settings: RecorderSettings) -> Self {
        let phases = settings.phases;
        let origin = clock.now();
        Self {
            device,
            clock,
            settings,
            origin,
            flagon: false,
            flagstart: false,
            rec: Series::default(),
            mon: Series::default(),
            timeindex: NOT_SET,
            auto_charge_idx: 0,
            auto_drop_idx: 0,
            auto_charge_enabled: true,
            auto_dry_enabled: true,
            auto_fcs_enabled: true,
            auto_drop_enabled: true,
            tp_alarm: None,
            after_tp: false,
            phases,
            ror: [0.0; 2],
            channel_tare: vec![0.0; TARE_CHANNELS],
            charge_timer_due: Vec::new(),
            deferred_events: Vec::new(),
        }
    }

    /// Current settings.
    pub fn settings(&self) -> &RecorderSettings {
        &self.settings
    }

    /// Replaces the settings. Takes effect from the next sample.
    pub fn set_settings(&mut self, settings: RecorderSettings) {
        self.settings = settings;
    }

    /// Tare values by channel (`aw.channel_tare_values`): 0 ET, 1 BT, then the two channels of
    /// each extra device. `T1..` in formulas read them.
    pub fn channel_tare(&self) -> &[f64] {
        &self.channel_tare
    }

    /// Restores the tare values, e.g. from the settings (`ChannelTares`). Missing channels are 0;
    /// values past [`TARE_CHANNELS`] are ignored.
    pub fn restore_channel_tare(&mut self, values: &[f64]) {
        for (i, slot) in self.channel_tare.iter_mut().enumerate() {
            *slot = values.get(i).copied().unwrap_or(0.0);
        }
    }

    /// `setTare` in main.py, for channel `channel` (0 ET, 1 BT, 2 and up the extra channels; the
    /// Artisan command `tare(n)` passes `n - 1`). While monitoring, the tare is the median of the
    /// last three readings of the channel. Its formula is blank, so the value replaces the tare.
    /// With a formula the reading is added to the tare, as Python does. Without monitoring the
    /// tare is reset to 0. A channel without an extra device, or past [`TARE_CHANNELS`], changes
    /// nothing while monitoring.
    pub fn set_tare(&mut self, channel: usize) {
        if channel >= TARE_CHANNELS {
            return;
        }
        if !self.flagon {
            self.channel_tare[channel] = 0.0;
            return;
        }
        let s = if self.flagstart { &self.rec } else { &self.mon };
        let (readings, blank) = match channel {
            0 => (&s.et.raw, self.settings.et_function.is_blank()),
            1 => (&s.bt.raw, self.settings.bt_function.is_blank()),
            _ => {
                let Some(extra) = s.extra.get((channel - 2) / 2) else { return };
                let first = channel % 2 == 0;
                let blank = match self.settings.extra_math.get((channel - 2) / 2) {
                    None => true,
                    Some(m) if first => m.expression1.is_blank(),
                    Some(m) => m.expression2.is_blank(),
                };
                (if first { &extra.ch1.raw } else { &extra.ch2.raw }, blank)
            }
        };
        let last = &readings[readings.len().saturating_sub(3)..];
        if last.is_empty() {
            return;
        }
        let stable = median(last);
        self.channel_tare[channel] = if blank { stable } else { self.channel_tare[channel] + stable };
    }

    /// True between [`start_monitoring`](Self::start_monitoring) and
    /// [`stop_monitoring`](Self::stop_monitoring).
    pub fn is_monitoring(&self) -> bool {
        self.flagon
    }

    /// True between [`start_recording`](Self::start_recording) and
    /// [`stop_recording`](Self::stop_recording).
    pub fn is_recording(&self) -> bool {
        self.flagstart
    }

    /// Starts monitoring: connects the device and clears all data, as Python's `OnMonitor`
    /// does through `reset`. A no-op while already monitoring.
    pub fn start_monitoring(&mut self) -> Result<(), DeviceError> {
        if self.flagon {
            return Ok(());
        }
        self.clear_all();
        self.device.connect()?;
        self.flagon = true;
        self.origin = self.clock.now();
        Ok(())
    }

    /// Stops monitoring. If a recording is running it is stopped first, and the returned
    /// event is the automatic DROP that Python's `OffRecorder` sets after 5 minutes.
    pub fn stop_monitoring(&mut self) -> Result<Option<RecorderEvent>, DeviceError> {
        let ev = self.stop_recording();
        self.flagon = false;
        self.device.disconnect()?;
        Ok(ev)
    }

    /// Starts a new recording (Python `OnRecorder`). Starts monitoring first if needed, and
    /// discards the previous recording. A no-op while already recording.
    pub fn start_recording(&mut self) -> Result<(), DeviceError> {
        if self.flagstart {
            return Ok(());
        }
        if !self.flagon {
            self.start_monitoring()?;
        }
        self.rec = Series::default();
        self.timeindex = NOT_SET;
        self.auto_charge_idx = 0;
        self.auto_drop_idx = 0;
        self.auto_charge_enabled = true;
        self.auto_dry_enabled = true;
        self.auto_fcs_enabled = true;
        self.auto_drop_enabled = true;
        self.tp_alarm = None;
        self.after_tp = false;
        self.phases = self.settings.phases;
        // timers that are due now fire while not recording, which does nothing
        self.run_due_charge_timers(&mut Vec::new());
        self.origin = self.clock.now();
        if self.settings.charge_timer {
            // OnRecorder: QTimer.singleShot(chargeTimerPeriod * 1000, fireChargeTimer). A period
            // below zero fires at once, as Qt does.
            let delay = Duration::from_secs_f64(self.settings.charge_timer_period.max(0) as f64);
            self.charge_timer_due.push(self.origin + delay);
        }
        self.flagstart = true;
        Ok(())
    }

    /// Stops the recording (Python `OffRecorder`). Sets DROP automatically if it is not yet
    /// set, the CHARGE is set, auto DROP is on and the roast is more than 5 minutes long.
    pub fn stop_recording(&mut self) -> Option<RecorderEvent> {
        if !self.flagstart {
            return None;
        }
        let mut fired = Vec::new();
        self.run_due_charge_timers(&mut fired);
        self.deferred_events.extend(fired);
        let mut ev = None;
        let n = self.rec.timex.len();
        if self.timeindex[6] == 0
            && self.timeindex[0] != -1
            && self.auto_drop_enabled
            && self.settings.auto_drop
            && n > 0
            && self.rec.timex[n - 1] - self.rec.timex[self.timeindex[0] as usize] > 5.0 * 60.0
        {
            ev = self.set_event(RoastEvent::Drop, false);
        }
        self.flagstart = false;
        ev
    }

    /// Reads the device once and processes the reading. Errors when not monitoring.
    pub fn tick(&mut self) -> Result<TickOutput, DeviceError> {
        if !self.flagon {
            return Err(DeviceError::NotConnected);
        }
        let sample = self.device.read()?;
        let t = sample.time.unwrap_or_else(|| self.seconds_since_origin());
        Ok(self.push_sample(t, sample.et, sample.bt, &sample.extra))
    }

    /// Processes one reading supplied by the caller. `t` is the time in seconds on any
    /// monotonic timeline, and `et`/`bt` are in the unit of [`RecorderSettings::mode`]
    /// (`None` is a dropout). `extra` holds one [`ChannelPair`] per extra device. The
    /// readings are in device order, and `swap_et_bt` is applied here.
    ///
    /// The order follows Python's `sample_processing`. Each extra device's formulas run first,
    /// then the ET and BT formulas, then the input filters. Both RoR formulas run before the
    /// delta smoothing. A formula sees the arrays as they are at its own step.
    pub fn push_sample(
        &mut self,
        t: f64,
        et: Option<f64>,
        bt: Option<f64>,
        extra: &[ChannelPair],
    ) -> TickOutput {
        // a timer that became due since the last reading fires before this one is stored
        let mut events = std::mem::take(&mut self.deferred_events);
        self.run_due_charge_timers(&mut events);
        let mut et_r = et.unwrap_or(DROPOUT);
        let mut bt_r = bt.unwrap_or(DROPOUT);
        if self.settings.swap_et_bt {
            std::mem::swap(&mut et_r, &mut bt_r);
        }
        let recording = self.flagstart;
        let cfg = FilterCfg::from_settings(&self.settings);
        let charge = self.timeindex[0];
        let curve_filter = self.settings.curve_filter.max(1);
        let interval = self.settings.interval;
        let ds_et = delta_samples(self.settings.delta_et_span, interval);
        let ds_bt = delta_samples(self.settings.delta_bt_span, interval);
        let limits = self.settings.ror_display_limits;
        let delta_filter_et = self.settings.delta_et_filter;
        let delta_filter_bt = self.settings.delta_bt_filter;
        let timeindex = self.timeindex;
        let phases = self.phases;
        let settings = &self.settings;
        let ror_before = self.ror;

        if !recording {
            self.mon.trim(curve_filter);
        }
        let s = if recording {
            &mut self.rec
        } else {
            &mut self.mon
        };
        if s.timex.is_empty() {
            // a fresh series fixes the number of extra devices: the configured ones (a virtual
            // device reads nothing and gets its values from its formulas), or as many as the
            // device delivers when that is more
            let n = extra.len().max(settings.extra_math.len());
            s.extra = (0..n).map(|_| Extra::default()).collect();
        }

        // realtime values the formulas see (Python RTtemp1/2, RTextratemp1/2, rateofchange1/2)
        let n_extra = s.extra.len();
        let raw1: Vec<f64> = (0..n_extra)
            .map(|j| extra.get(j).and_then(|p| p.first).unwrap_or(DROPOUT))
            .collect();
        let raw2: Vec<f64> = (0..n_extra)
            .map(|j| extra.get(j).and_then(|p| p.second).unwrap_or(DROPOUT))
            .collect();
        let mut rt = RealTime {
            name: String::new(),
            value: None,
            temp1: et_r,
            temp2: bt_r,
            ror1: ror_before[0],
            ror2: ror_before[1],
            extra_temp1: raw1.clone(),
            extra_temp2: raw2.clone(),
        };

        // 1. extra devices: formulas, input filters, then the sample is appended
        let mut extra_out = Vec::with_capacity(n_extra);
        for j in 0..n_extra {
            let spec = settings.extra_math.get(j);
            let mut e1 = raw1[j];
            let mut e2 = raw2[j];
            if let Some(m) = spec {
                if !m.expression1.is_blank() {
                    rt.name = format!("Y{}", 2 * j + 3);
                    rt.value = Some(raw1[j]);
                    let ctx = math_context(s, t, timeindex, phases, settings, &rt, &self.channel_tare);
                    e1 = m.expression1.eval(&ctx);
                    rt.extra_temp1[j] = e1;
                }
                if !m.expression2.is_blank() {
                    rt.name = format!("Y{}", 2 * j + 4);
                    rt.value = Some(raw2[j]);
                    let ctx = math_context(s, t, timeindex, phases, settings, &rt, &self.channel_tare);
                    e2 = m.expression2.eval(&ctx);
                    rt.extra_temp2[j] = e2;
                }
            }
            // virtual devices get no input filter (Python `extradevices[i] != 25`)
            let cfg_j = if spec.is_some_and(|m| m.virtual_device) {
                FilterCfg { skip: true, ..cfg }
            } else {
                cfg
            };
            let e = &mut s.extra[j];
            let a = ingest(&mut e.ch1, &e.timex, t, e1, &cfg_j, false, charge);
            let b = ingest(&mut e.ch2, &e.timex, t, e2, &cfg_j, false, charge);
            e.timex.push(t);
            extra_out.push((opt(a), opt(b)));
        }

        // 2. ET and BT formulas, both before any main input filter or append
        let mut et_rt = et_r;
        if !settings.et_function.is_blank() {
            rt.name = "Y1".into();
            rt.value = Some(et_r);
            let ctx = math_context(s, t, timeindex, phases, settings, &rt, &self.channel_tare);
            et_rt = settings.et_function.eval(&ctx);
            rt.temp1 = et_rt;
        }
        let mut bt_rt = bt_r;
        if !settings.bt_function.is_blank() {
            rt.name = "Y2".into();
            rt.value = Some(bt_r);
            let ctx = math_context(s, t, timeindex, phases, settings, &rt, &self.channel_tare);
            bt_rt = settings.bt_function.eval(&ctx);
            rt.temp2 = bt_rt;
        }

        // 3. input filters, then the time is appended
        let v_et = ingest(&mut s.et, &s.timex, t, et_rt, &cfg, false, charge);
        let v_bt = ingest(&mut s.bt, &s.timex, t, bt_rt, &cfg, true, charge);
        s.timex.push(t);

        // 4. curve smoothing, RoR, RoR formulas, delta smoothing
        smooth_curve(&mut s.et, curve_filter, interval);
        smooth_curve(&mut s.bt, curve_filter, interval);
        let len_gt1 = s.timex.len() > 1;
        let raw_et = raw_ror(&s.et, &s.timex, v_et, ds_et);
        let raw_bt = raw_ror(&s.bt, &s.timex, v_bt, ds_bt);
        let mut et_rate = raw_et;
        let mut bt_rate = raw_bt;
        if len_gt1 {
            rt.ror1 = raw_et;
            rt.ror2 = raw_bt;
            if !settings.delta_et_function.is_blank() {
                rt.name = "R1".into();
                rt.value = Some(raw_et);
                let ctx = math_context(s, t, timeindex, phases, settings, &rt, &self.channel_tare);
                et_rate = settings.delta_et_function.eval(&ctx);
            }
            rt.ror1 = et_rate;
            if !settings.delta_bt_function.is_blank() {
                rt.name = "R2".into();
                rt.value = Some(raw_bt);
                let ctx = math_context(s, t, timeindex, phases, settings, &rt, &self.channel_tare);
                bt_rate = settings.delta_bt_function.eval(&ctx);
            }
        }
        let (before_et, plot_et) =
            finish_delta(&mut s.et, &s.timex, et_rate, delta_filter_et, interval, limits);
        let (before_bt, plot_bt) =
            finish_delta(&mut s.bt, &s.timex, bt_rate, delta_filter_bt, interval, limits);
        self.ror = [before_et, before_bt];

        let index = s.timex.len() - 1;
        let (et_seen, bt_seen) = (s.et.has_reading(), s.bt.has_reading());

        if recording {
            self.auto_detect(&mut events);
        }
        let lcd = self.phases_lcd();
        TickOutput {
            index,
            time: t,
            et: opt(v_et),
            bt: opt(v_bt),
            delta_et: plot_et.filter(|_| et_seen),
            delta_bt: plot_bt.filter(|_| bt_seen),
            extra: extra_out,
            events,
            lcd,
        }
    }

    /// Sets the event if it is not set, otherwise undoes it, as the Python `markX` functions
    /// do. Returns `None` when nothing happens: not recording, fewer than two readings, or
    /// a target that is out of range.
    pub fn mark_event(&mut self, event: RoastEvent) -> Option<RecorderEvent> {
        self.set_event(event, false)
    }

    /// Marks CHARGE (or undoes it). See [`mark_event`](Self::mark_event).
    pub fn mark_charge(&mut self) -> Option<RecorderEvent> {
        self.mark_event(RoastEvent::Charge)
    }
    /// Marks DRY END (or undoes it).
    pub fn mark_dry_end(&mut self) -> Option<RecorderEvent> {
        self.mark_event(RoastEvent::DryEnd)
    }
    /// Marks FC START (or undoes it).
    pub fn mark_fc_start(&mut self) -> Option<RecorderEvent> {
        self.mark_event(RoastEvent::FcStart)
    }
    /// Marks FC END (or undoes it).
    pub fn mark_fc_end(&mut self) -> Option<RecorderEvent> {
        self.mark_event(RoastEvent::FcEnd)
    }
    /// Marks SC START (or undoes it).
    pub fn mark_sc_start(&mut self) -> Option<RecorderEvent> {
        self.mark_event(RoastEvent::ScStart)
    }
    /// Marks SC END (or undoes it).
    pub fn mark_sc_end(&mut self) -> Option<RecorderEvent> {
        self.mark_event(RoastEvent::ScEnd)
    }
    /// Marks DROP (or undoes it).
    pub fn mark_drop(&mut self) -> Option<RecorderEvent> {
        self.mark_event(RoastEvent::Drop)
    }
    /// Marks COOL END (or undoes it).
    pub fn mark_cool_end(&mut self) -> Option<RecorderEvent> {
        self.mark_event(RoastEvent::Cool)
    }

    /// Runs the CHARGE timers that are due and returns the events they fired. The sampler
    /// calls it once a second or so while recording, because Python fires the timer from the Qt
    /// event loop between readings. Events from a timer that fired during STOP come out here too.
    pub fn poll_charge_timer(&mut self) -> Vec<RecorderEvent> {
        let mut events = std::mem::take(&mut self.deferred_events);
        self.run_due_charge_timers(&mut events);
        events
    }

    /// Seconds on the CHARGE timer countdown, as `updateLCDtime` shows it (canvas.py:5656).
    ///
    /// `Some(v)` is the countdown: the period minus the time since START, shown with
    /// `stringfromseconds` (rounded to whole seconds). `Some(0.0)` is the one-second window at
    /// the period, shown as `00:00`. `None` means the LCD shows the plain time since START (the
    /// timer is off, not recording, CHARGE is set, or the window is over).
    pub fn charge_timer_remaining(&self) -> Option<f64> {
        let s = &self.settings;
        if !self.flagstart || !s.charge_timer || s.charge_timer_period == 0 || self.timeindex[0] != -1 {
            return None;
        }
        let period = s.charge_timer_period as f64;
        let tx = self.seconds_since_origin();
        // `timeindex[6] != 0 and len(timex) > timeindex[6]` in Python, with DROP never negative here
        let ti6 = self.timeindex[6];
        let ts = if ti6 > 0 && ti6 < self.rec.timex.len() as i64 {
            tx - self.rec.timex[ti6 as usize]
        } else {
            tx
        };
        if period > ts {
            Some(period - ts)
        } else if period <= ts && ts < period + 1.0 {
            Some(0.0)
        } else {
            None
        }
    }

    /// The external TP trigger (Python `markTPTrigger`, canvas.py:14307), for example a device
    /// event. With `mark_tp` off it does nothing. Otherwise an unset TP index becomes the newest
    /// reading, and the TP is marked (the returned event) when Python's `markTP` draws it: recording
    /// after CHARGE, the index inside the readings, and BT a proper temperature there. The index is
    /// set even when nothing is drawn (not recording, no CHARGE, a dropout).
    pub fn trigger_tp(&mut self) -> Option<RecorderEvent> {
        if !self.settings.mark_tp {
            return None;
        }
        let n = self.rec.timex.len();
        if self.tp_alarm.is_none() {
            if n == 0 {
                // Python would store len-1 = -1 here; that index is never used, so nothing is set
                return None;
            }
            self.tp_alarm = Some(n - 1);
        }
        let idx = self.tp_alarm?;
        let drawn = self.flagstart
            && self.timeindex[0] != -1
            && idx < n
            && is_proper_temp(Some(self.rec.bt.raw[idx]));
        drawn.then_some(RecorderEvent::TurningPoint { index: idx })
    }

    /// Latest values for a live display.
    pub fn readout(&self) -> Readout {
        let s = if self.flagstart { &self.rec } else { &self.mon };
        let rec_n = self.rec.timex.len();
        let elapsed = (self.timeindex[0] > -1 && rec_n > 0)
            .then(|| self.rec.timex[rec_n - 1] - self.rec.timex[self.timeindex[0] as usize]);
        Readout {
            time: s.timex.last().copied(),
            et: s.et.raw.last().copied().and_then(opt),
            bt: s.bt.raw.last().copied().and_then(opt),
            delta_et: s.et.delta.last().copied().flatten().filter(|_| s.et.has_reading()),
            delta_bt: s.bt.delta.last().copied().flatten().filter(|_| s.bt.has_reading()),
            elapsed_since_charge: elapsed,
            phase: self.phase(),
            recording: self.flagstart,
        }
    }

    /// The current phase.
    pub fn phase(&self) -> Phase {
        let ti = self.timeindex;
        if ti[0] == -1 {
            Phase::Idle
        } else if ti[6] > 0 {
            Phase::Cooling
        } else if ti[2] > 0 {
            Phase::Development
        } else if ti[1] > 0 {
            Phase::Maillard
        } else {
            Phase::Drying
        }
    }

    /// Current `timeindex` (CHARGE, DRY, FCs, FCe, SCs, SCe, DROP, COOL).
    pub fn timeindex(&self) -> [i64; 8] {
        self.timeindex
    }

    /// Current `phases` (index 1: DRY target, index 2: FC target).
    pub fn phases(&self) -> [i64; 4] {
        self.phases
    }

    /// Index of the recognized turning point.
    pub fn tp_index(&self) -> Option<usize> {
        self.tp_alarm
    }

    /// Times of the recorded samples.
    pub fn timex(&self) -> &[f64] {
        &self.rec.timex
    }

    /// Recorded ET after the input filters (`-1` for dropouts).
    pub fn et_readings(&self) -> &[f64] {
        &self.rec.et.raw
    }

    /// Recorded BT after the input filters (`-1` for dropouts).
    pub fn bt_readings(&self) -> &[f64] {
        &self.rec.bt.raw
    }

    /// Recorded readings of extra device `device`, the first and the second channel after the
    /// input filters (`-1` for dropouts). `None` when there is no such device.
    pub fn extra_readings(&self, device: usize) -> Option<(&[f64], &[f64])> {
        self.rec
            .extra
            .get(device)
            .map(|e| (e.ch1.raw.as_slice(), e.ch2.raw.as_slice()))
    }

    /// Phase LCD values for the recording (or placeholders when nothing is recorded).
    pub fn phases_lcd(&self) -> PhasesLcd {
        let n = self.rec.timex.len();
        let tp = if self.flagon {
            self.tp_alarm
        } else if n > 0 {
            Some(find_tp_index(
                &self.timeindex,
                &self.rec.timex,
                &self.rec.bt.raw,
            ))
        } else {
            None
        };
        phases_lcd(&LcdInput {
            timex: &self.rec.timex,
            bt: &self.rec.bt.raw,
            timeindex: self.timeindex,
            tp,
            tp_alarm: self.tp_alarm,
            delta_bt: self.rec.bt.delta.last().copied().flatten(),
            dry_target: self.phases[1] as f64,
            mode: self.settings.mode,
            decimals: self.settings.lcd_decimals,
            lcd_mode: self.settings.phases_lcd_mode,
            finish_all: self.settings.finish_all_lcd,
        })
    }

    /// Builds a profile with the keys an `.alog` holds for the recorded curves:
    /// `mode`, `timex`, `temp1`, `temp2`, `timeindex`, `phases`, `samplinginterval`, and
    /// `extratimex`, `extratemp1`, `extratemp2` for the extra devices.
    pub fn to_profile(&self) -> Profile {
        fn floats(v: &[f64]) -> Value {
            Value::List(v.iter().map(|&x| Value::Float(x)).collect())
        }
        let mut p = Profile::default();
        p.set("mode", Value::Str(self.settings.mode.as_char().to_string()));
        p.set("timex", floats(&self.rec.timex));
        p.set("temp1", floats(&self.rec.et.raw));
        p.set("temp2", floats(&self.rec.bt.raw));
        p.set(
            "timeindex",
            Value::List(self.timeindex.iter().map(|&x| Value::Int(x)).collect()),
        );
        p.set(
            "phases",
            Value::List(self.phases.iter().map(|&x| Value::Int(x)).collect()),
        );
        p.set("samplinginterval", Value::Float(self.settings.interval));
        // symbolic formulas, under the keys Python saves them with
        let text = |f: &MathFormula| Value::Str(f.source().to_string());
        p.set("ETfunction", text(&self.settings.et_function));
        p.set("BTfunction", text(&self.settings.bt_function));
        p.set("DeltaETfunction", text(&self.settings.delta_et_function));
        p.set("DeltaBTfunction", text(&self.settings.delta_bt_function));
        // one entry per extra device, blank where no formula is set
        let n_devices = self.settings.extra_math.len().max(self.rec.extra.len());
        let formula_at = |j: usize, second: bool| -> Value {
            match self.settings.extra_math.get(j) {
                Some(m) if second => text(&m.expression2),
                Some(m) => text(&m.expression1),
                None => Value::Str(String::new()),
            }
        };
        p.set(
            "extramathexpression1",
            Value::List((0..n_devices).map(|j| formula_at(j, false)).collect()),
        );
        p.set(
            "extramathexpression2",
            Value::List((0..n_devices).map(|j| formula_at(j, true)).collect()),
        );
        if !self.rec.extra.is_empty() {
            p.set(
                "extratimex",
                Value::List(self.rec.extra.iter().map(|e| floats(&e.timex)).collect()),
            );
            p.set(
                "extratemp1",
                Value::List(self.rec.extra.iter().map(|e| floats(&e.ch1.raw)).collect()),
            );
            p.set(
                "extratemp2",
                Value::List(self.rec.extra.iter().map(|e| floats(&e.ch2.raw)).collect()),
            );
        }
        p
    }

    fn seconds_since_origin(&self) -> f64 {
        self.clock.now().saturating_sub(self.origin).as_secs_f64()
    }

    fn clear_all(&mut self) {
        self.rec = Series::default();
        self.mon = Series::default();
        self.timeindex = NOT_SET;
        self.auto_charge_idx = 0;
        self.auto_drop_idx = 0;
        self.auto_charge_enabled = true;
        self.auto_dry_enabled = true;
        self.auto_fcs_enabled = true;
        self.auto_drop_enabled = true;
        self.tp_alarm = None;
        self.after_tp = false;
        self.phases = self.settings.phases;
        self.ror = [0.0; 2];
        self.flagstart = false;
    }

    /// Port of the automatic detection in `sample_processing` (recording only). The
    /// CHARGE/TP `if` chain runs first. DROP, DRY END and FC START are then checked, and
    /// the CHARGE/DROP/DRY/FCs marks are queued and applied in that order, as the Python
    /// signals are.
    fn auto_detect(&mut self, events: &mut Vec<RecorderEvent>) {
        let l = self.rec.timex.len();
        if l == 0 {
            return;
        }
        let mode = self.settings.mode;
        let ti = self.timeindex;
        let bt_last = self.rec.bt.raw[l - 1];
        let interval = self.settings.interval;
        let (charge_threshold, drop_threshold, tp_lo, tp_hi) = match mode {
            TempMode::C => (77.0, 160.0, 50.0, 150.0),
            TempMode::F => (170.0, 320.0, 100.0, 300.0),
        };
        let mut queued: Vec<Queued> = Vec::new();

        if self.auto_charge_idx == 0
            && self.settings.auto_charge
            && self.auto_charge_enabled
            && ti[0] < 0
            && l >= 5
            && bt_last > charge_threshold
        {
            let b = bt_break(
                &self.rec.bt.raw,
                l - 1,
                BreakEvent::Charge,
                mode,
                self.settings.auto_charge_mode,
                self.settings.auto_drop_mode,
                interval,
            );
            if b > 0 {
                self.auto_charge_idx = (l - b) as i64;
                queued.push(Queued::Charge);
            }
        } else if self.tp_alarm.is_none()
            && ti[0] > -1
            && (self.rec.timex[l - 1] - self.rec.timex[ti[0] as usize])
                > self.settings.tp_max_roast_time
        {
            self.tp_alarm = Some(l - 1);
        } else if self.tp_alarm.is_none() && ti[0] > -1 && ti[1] == 0 && (ti[0] as usize + 8) < l {
            self.after_tp =
                check_tp_alarm_time(&self.rec.timex, &self.rec.bt.raw, ti[0], self.after_tp);
            if self.after_tp {
                let tp = find_tp_index(&ti, &self.rec.timex, &self.rec.bt.raw);
                let v = self.rec.bt.raw[tp];
                if v > tp_lo && v < tp_hi {
                    // the index is kept with mark_tp off (phases, auto DRY/FCs, alarms use it)
                    self.tp_alarm = Some(tp);
                    if self.settings.mark_tp {
                        events.push(RecorderEvent::TurningPoint { index: tp });
                    }
                }
            }
        }

        if self.auto_drop_idx == 0
            && self.settings.auto_drop
            && self.auto_drop_enabled
            && ti[0] > -1
            && ti[6] == 0
            && l >= 5
            && bt_last > drop_threshold
            && (self.rec.timex[l - 1] - self.rec.timex[ti[0] as usize]) > 7.0 * 60.0
        {
            let b = bt_break(
                &self.rec.bt.raw,
                l - 1,
                BreakEvent::Drop,
                mode,
                self.settings.auto_charge_mode,
                self.settings.auto_drop_mode,
                interval,
            );
            if b > 0 {
                self.auto_drop_idx = (l - b) as i64;
                queued.push(Queued::Drop);
            }
        }

        // Python truthiness: a TP index of 0 counts as unset
        let tp_set = self.tp_alarm.is_some_and(|t| t != 0);
        if self.settings.auto_dry
            && self.auto_dry_enabled
            && tp_set
            && ti[0] > -1
            && ti[1] == 0
            && ti[2] == 0
            && bt_last >= self.phases[1] as f64
        {
            queued.push(Queued::Dry);
        }
        if self.settings.auto_fcs
            && self.auto_fcs_enabled
            && tp_set
            && ti[0] > -1
            && ti[2] == 0
            && ti[3] == 0
            && bt_last >= self.phases[2] as f64
        {
            queued.push(Queued::Fcs);
        }

        for q in queued {
            let event = match q {
                Queued::Charge => RoastEvent::Charge,
                Queued::Drop => RoastEvent::Drop,
                Queued::Dry => RoastEvent::DryEnd,
                Queued::Fcs => RoastEvent::FcStart,
            };
            if let Some(e) = self.set_event_auto(event) {
                events.push(e);
            }
        }
    }

    /// Fires the CHARGE timers whose time has come, in time order. Timers that fire while not
    /// recording are dropped: Python's `markCharge` tests `flagstart` and does nothing.
    fn run_due_charge_timers(&mut self, events: &mut Vec<RecorderEvent>) {
        let now = self.clock.now();
        let due = self.charge_timer_due.iter().filter(|&&d| d <= now).count();
        if due == 0 {
            return;
        }
        self.charge_timer_due.retain(|&d| d > now);
        if !self.flagstart {
            return;
        }
        for _ in 0..due {
            self.charge_timer_fire(events);
        }
    }

    /// One firing of the CHARGE timer: `fireChargeTimer` (canvas.py:13885) sets autoChargeIdx to
    /// max(1, len(timex)) without checking CHARGE or the flag, then the queued `markCharge(False)`
    /// runs as a CHARGE press. A press with CHARGE set undoes it (the button is flat), otherwise
    /// CHARGE goes on autoChargeIdx, or on the reading before it when that reading is not stored
    /// yet. With no reading at all nothing is set and autoChargeIdx stays at 1.
    fn charge_timer_fire(&mut self, events: &mut Vec<RecorderEvent>) {
        let n = self.rec.timex.len() as i64;
        self.auto_charge_idx = n.max(1);
        if self.timeindex[0] > -1 {
            self.auto_charge_idx = -1;
            self.timeindex[0] = -1;
            events.push(RecorderEvent::Undone {
                event: RoastEvent::Charge,
            });
            return;
        }
        let aci = self.auto_charge_idx;
        let index = if n > aci {
            aci
        } else if n > aci - 1 {
            aci - 1
        } else {
            return;
        };
        self.timeindex[0] = index;
        events.push(RecorderEvent::Set {
            event: RoastEvent::Charge,
            index: index as usize,
            auto: true,
        });
    }

    fn set_event_auto(&mut self, event: RoastEvent) -> Option<RecorderEvent> {
        self.set_event(event, true)
    }

    /// Port of the set/undo branches of `markCharge`..`markCoolEnd`.
    fn set_event(&mut self, event: RoastEvent, auto: bool) -> Option<RecorderEvent> {
        let n = self.rec.timex.len();
        if !self.flagstart || n <= 1 {
            return None;
        }
        let k = event as usize;
        let is_set = if k == 0 {
            self.timeindex[0] > -1
        } else {
            self.timeindex[k] > 0
        };
        if is_set {
            match event {
                RoastEvent::Charge => {
                    self.auto_charge_idx = -1;
                    self.timeindex[0] = -1;
                }
                RoastEvent::DryEnd => {
                    self.auto_dry_enabled = false;
                    self.timeindex[1] = 0;
                }
                RoastEvent::FcStart => {
                    self.auto_fcs_enabled = false;
                    self.timeindex[2] = 0;
                }
                RoastEvent::Drop => {
                    self.auto_drop_idx = -1;
                    self.auto_drop_enabled = false;
                    self.timeindex[6] = 0;
                }
                other => self.timeindex[other as usize] = 0,
            }
            return Some(RecorderEvent::Undone { event });
        }

        let last = (n - 1) as i64;
        let index: i64 = match event {
            RoastEvent::Charge => {
                if self.auto_charge_idx > 0 {
                    let aci = self.auto_charge_idx;
                    if n as i64 > aci {
                        aci
                    } else if n as i64 > aci - 1 {
                        aci - 1
                    } else {
                        return None;
                    }
                } else {
                    last
                }
            }
            RoastEvent::Drop if self.auto_drop_idx > 0 => {
                let adi = self.auto_drop_idx;
                if n as i64 > adi {
                    adi
                } else {
                    return None;
                }
            }
            _ => last,
        };
        self.timeindex[k] = index;

        let idx = index as usize;
        if self.settings.phases_button && is_proper_temp(Some(self.rec.bt.raw[idx])) {
            match event {
                RoastEvent::DryEnd => self.phases[1] = round_half_even(self.rec.bt.raw[idx]) as i64,
                RoastEvent::FcStart => {
                    self.phases[2] = round_half_even(self.rec.bt.raw[idx]) as i64
                }
                _ => {}
            }
        }
        Some(RecorderEvent::Set {
            event,
            index: idx,
            auto,
        })
    }
}

#[cfg(test)]
mod missing_channel_tests {
    use super::*;
    use artisan_devices::{ManualClock, Sample};

    struct Never;
    impl Device for Never {
        fn connect(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
        fn read(&mut self) -> Result<Sample, DeviceError> {
            Err(DeviceError::NotConnected)
        }
        fn disconnect(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
    }

    #[test]
    fn bt_only_device_reports_no_et_delta() {
        let mut r = Recorder::new(
            Box::new(Never),
            Box::new(ManualClock::new()),
            RecorderSettings::new(TempMode::C, 1.0),
        );
        r.start_recording().unwrap();
        let mut out = None;
        for i in 0..60 {
            let t = i as f64;
            // 12 °C/min, inside the default RoR limits (-10..45 °C/min).
            out = Some(r.push_sample(t, None, Some(100.0 + t * 0.2), &[]));
        }
        let out = out.unwrap();
        assert_eq!(out.delta_et, None, "ET never had a reading");
        assert!(out.delta_bt.is_some());
        let ro = r.readout();
        assert_eq!(ro.delta_et, None);
        assert!(ro.delta_bt.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_devices::{ManualClock, Sample};

    /// A device that returns scripted samples. Test-only.
    struct Scripted {
        samples: std::vec::IntoIter<Sample>,
    }

    impl Device for Scripted {
        fn connect(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
        fn read(&mut self) -> Result<Sample, DeviceError> {
            self.samples.next().ok_or(DeviceError::NotConnected)
        }
        fn disconnect(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
    }

    fn settings() -> RecorderSettings {
        RecorderSettings::new(TempMode::C, 1.0)
    }

    fn rec_with_clock() -> (Recorder, ManualClock) {
        let clock = ManualClock::new();
        let dev = Scripted {
            samples: Vec::new().into_iter(),
        };
        let r = Recorder::new(Box::new(dev), Box::new(clock.clone()), settings());
        (r, clock)
    }

    #[test]
    fn push_builds_series_and_derivatives() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        // BT rises by 0.5 C per second, which is 30 C/min and inside the default limits
        let mut last = None;
        for i in 0..30 {
            let t = i as f64;
            last = r
                .push_sample(t, Some(100.0), Some(120.0 + 0.5 * t), &[])
                .delta_bt;
        }
        assert_eq!(r.timex().len(), 30);
        let d = last.expect("delta inside default limits");
        assert!((d - 30.0).abs() < 0.5, "{d}");
    }

    #[test]
    fn ror_outside_display_limits_is_hidden() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        // 1 C/s = 60 C/min, above the 45 C/min display limit
        let mut last = Some(0.0);
        for i in 0..30 {
            let t = i as f64;
            last = r.push_sample(t, Some(100.0), Some(120.0 + t), &[]).delta_bt;
        }
        assert_eq!(last, None);
    }

    #[test]
    fn dropouts_are_stored_as_minus_one_and_none() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        let out = r.push_sample(0.0, None, Some(120.0), &[]);
        assert_eq!(out.et, None);
        assert_eq!(out.bt, Some(120.0));
        assert_eq!(r.et_readings(), &[-1.0]);
    }

    #[test]
    fn swap_exchanges_channels() {
        let mut s = settings();
        s.swap_et_bt = true;
        let clock = ManualClock::new();
        let mut r = Recorder::new(
            Box::new(Scripted {
                samples: Vec::new().into_iter(),
            }),
            Box::new(clock),
            s,
        );
        r.start_recording().unwrap();
        let out = r.push_sample(0.0, Some(100.0), Some(200.0), &[]);
        assert_eq!(out.et, Some(200.0));
        assert_eq!(out.bt, Some(100.0));
    }

    #[test]
    fn extra_channels_are_stored_per_device() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        let pair = ChannelPair {
            first: Some(50.0),
            second: None,
        };
        let out = r.push_sample(0.0, Some(100.0), Some(120.0), &[pair]);
        assert_eq!(out.extra, vec![(Some(50.0), None)]);
    }

    #[test]
    fn restored_tares_are_padded_and_cut_to_the_channels() {
        let (mut r, _) = rec_with_clock();
        r.restore_channel_tare(&[1.5, -2.0]);
        assert_eq!(&r.channel_tare()[..3], &[1.5, -2.0, 0.0]);
        assert_eq!(r.channel_tare().len(), TARE_CHANNELS);
        r.restore_channel_tare(&vec![3.0; TARE_CHANNELS + 4]);
        assert!(r.channel_tare().iter().all(|&t| t == 3.0));
    }

    #[test]
    fn virtual_devices_are_computed_without_device_channels() {
        let mut s = settings();
        s.extra_math = vec![crate::settings::ExtraDeviceMath {
            virtual_device: true,
            expression1: MathFormula::new("Y2+1".to_string()),
            expression2: MathFormula::new(String::new()),
        }];
        let mut r = Recorder::new(
            Box::new(Scripted {
                samples: Vec::new().into_iter(),
            }),
            Box::new(ManualClock::new()),
            s,
        );
        r.start_recording().unwrap();
        let out = r.push_sample(0.0, Some(100.0), Some(120.0), &[]);
        assert_eq!(out.extra, vec![(Some(121.0), None)]);
        assert_eq!(r.extra_readings(0).map(|(a, _)| a.to_vec()), Some(vec![121.0]));
    }

    #[test]
    fn manual_charge_and_undo_toggle() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        for i in 0..4 {
            r.push_sample(i as f64, Some(100.0), Some(120.0), &[]);
        }
        assert_eq!(
            r.mark_charge(),
            Some(RecorderEvent::Set {
                event: RoastEvent::Charge,
                index: 3,
                auto: false
            })
        );
        assert_eq!(r.timeindex()[0], 3);
        assert_eq!(
            r.mark_charge(),
            Some(RecorderEvent::Undone {
                event: RoastEvent::Charge
            })
        );
        assert_eq!(r.timeindex()[0], -1);
    }

    #[test]
    fn marks_need_recording_and_two_readings() {
        let (mut r, _) = rec_with_clock();
        assert_eq!(r.mark_charge(), None, "not recording");
        r.start_recording().unwrap();
        r.push_sample(0.0, Some(100.0), Some(120.0), &[]);
        assert_eq!(r.mark_charge(), None, "only one reading");
    }

    #[test]
    fn dry_end_sets_phase_target_from_bt() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        for i in 0..3 {
            r.push_sample(i as f64, Some(100.0), Some(152.4), &[]);
        }
        r.mark_dry_end();
        assert_eq!(r.phases()[1], 152);
    }

    #[test]
    fn drop_undo_disables_auto_drop() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        for i in 0..3 {
            r.push_sample(i as f64, Some(100.0), Some(200.0), &[]);
        }
        r.mark_drop();
        assert_eq!(
            r.mark_drop(),
            Some(RecorderEvent::Undone {
                event: RoastEvent::Drop
            })
        );
        assert!(!r.auto_drop_enabled);
    }

    #[test]
    fn stop_recording_no_drop_within_five_minutes() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        r.push_sample(0.0, Some(100.0), Some(120.0), &[]);
        r.push_sample(1.0, Some(100.0), Some(120.0), &[]);
        r.mark_charge();
        // only 1 s since CHARGE: no automatic DROP
        assert_eq!(r.stop_recording(), None);
        assert!(!r.is_recording());
    }

    #[test]
    fn stop_recording_drop_after_five_minutes() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        r.push_sample(0.0, Some(100.0), Some(120.0), &[]);
        r.push_sample(1.0, Some(100.0), Some(120.0), &[]);
        r.mark_charge();
        r.push_sample(400.0, Some(100.0), Some(200.0), &[]);
        let ev = r.stop_recording();
        assert!(matches!(
            ev,
            Some(RecorderEvent::Set {
                event: RoastEvent::Drop,
                auto: false,
                ..
            })
        ));
    }

    #[test]
    fn push_outside_recording_goes_to_monitor_buffer() {
        let (mut r, _) = rec_with_clock();
        r.start_monitoring().unwrap();
        for i in 0..10 {
            r.push_sample(i as f64, Some(100.0), Some(120.0), &[]);
        }
        assert!(
            r.timex().is_empty(),
            "monitoring does not touch the recording"
        );
        assert_eq!(r.readout().time, Some(9.0));
        assert!(!r.readout().recording);
    }

    #[test]
    fn tick_requires_monitoring() {
        let (mut r, _) = rec_with_clock();
        assert!(matches!(r.tick(), Err(DeviceError::NotConnected)));
    }

    #[test]
    fn start_recording_discards_previous_recording() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        r.push_sample(0.0, Some(100.0), Some(120.0), &[]);
        r.stop_recording();
        r.start_recording().unwrap();
        assert!(r.timex().is_empty());
    }

    #[test]
    fn readout_reports_phase_and_elapsed() {
        let (mut r, _) = rec_with_clock();
        assert_eq!(r.readout().phase, Phase::Idle);
        r.start_recording().unwrap();
        for i in 0..3 {
            r.push_sample(i as f64, Some(100.0), Some(120.0), &[]);
        }
        r.mark_charge();
        let ro = r.readout();
        assert_eq!(ro.phase, Phase::Drying);
        assert_eq!(ro.elapsed_since_charge, Some(0.0));
        r.push_sample(3.0, Some(100.0), Some(121.0), &[]);
        assert_eq!(r.readout().elapsed_since_charge, Some(1.0));
    }

    #[test]
    fn to_profile_carries_timeindex_and_curves() {
        let (mut r, _) = rec_with_clock();
        r.start_recording().unwrap();
        for i in 0..3 {
            r.push_sample(i as f64, Some(100.0), Some(120.0 + i as f64), &[]);
        }
        r.mark_charge();
        let p = r.to_profile();
        assert_eq!(p.mode(), 'C');
        assert_eq!(p.timex(), vec![0.0, 1.0, 2.0]);
        assert_eq!(p.temp2(), vec![120.0, 121.0, 122.0]);
        assert_eq!(p.timeindex()[0], 2);
        let round_trip = Profile::from_alog_str(&p.to_alog_string()).unwrap();
        assert_eq!(round_trip.timex(), p.timex());
    }

    /// Settings with the input filters off, so the stored readings are the ones pushed.
    fn unfiltered() -> RecorderSettings {
        let mut st = settings();
        st.skip_input_filter = true;
        st
    }

    #[test]
    fn tare_is_the_median_of_the_last_three_readings_while_recording() {
        let (mut r, _) = rec_with_clock();
        r.set_settings(unfiltered());
        r.start_recording().unwrap();
        for (i, et) in [100.0, 130.0, 110.0, 120.0].into_iter().enumerate() {
            r.push_sample(i as f64, Some(et), Some(150.0), &[]);
        }
        r.set_tare(0);
        // The last three ET readings are 130, 110, 120: their median is 120.
        assert_eq!(r.channel_tare()[0], 120.0);
        r.set_tare(1);
        assert_eq!(r.channel_tare()[1], 150.0);
        assert_eq!(r.channel_tare()[2..], [0.0; TARE_CHANNELS - 2]);
    }

    #[test]
    fn tare_median_of_two_readings_is_their_mean() {
        let (mut r, _) = rec_with_clock();
        r.set_settings(unfiltered());
        r.start_recording().unwrap();
        r.push_sample(0.0, Some(100.0), Some(150.0), &[]);
        r.push_sample(1.0, Some(101.0), Some(150.0), &[]);
        r.set_tare(0);
        assert_eq!(r.channel_tare()[0], 100.5);
    }

    #[test]
    fn tare_with_a_formula_adds_the_reading_to_the_tare() {
        let (mut r, _) = rec_with_clock();
        let mut st = unfiltered();
        // A formula that keeps the reading: a non-blank formula makes the tare accumulate.
        st.et_function = MathFormula::new("Y1");
        r.set_settings(st);
        r.start_recording().unwrap();
        r.push_sample(0.0, Some(100.0), Some(150.0), &[]);
        r.set_tare(0);
        assert_eq!(r.channel_tare()[0], 100.0);
        r.set_tare(0);
        assert_eq!(r.channel_tare()[0], 200.0);
    }

    #[test]
    fn tare_of_extra_channels_and_out_of_range_channels() {
        let (mut r, _) = rec_with_clock();
        r.set_settings(unfiltered());
        r.start_recording().unwrap();
        for i in 0..3 {
            let pair = artisan_devices::ChannelPair { first: Some(50.0), second: Some(60.0) };
            r.push_sample(i as f64, Some(100.0), Some(150.0), &[pair]);
        }
        r.set_tare(2);
        r.set_tare(3);
        assert_eq!(r.channel_tare()[2], 50.0);
        assert_eq!(r.channel_tare()[3], 60.0);
        // Device 1 does not exist: nothing changes, and nothing panics.
        r.set_tare(4);
        r.set_tare(TARE_CHANNELS);
        assert_eq!(r.channel_tare()[4], 0.0);
    }

    #[test]
    fn tare_resets_to_zero_when_not_monitoring() {
        let (mut r, _) = rec_with_clock();
        r.set_settings(unfiltered());
        r.start_recording().unwrap();
        r.push_sample(0.0, Some(100.0), Some(150.0), &[]);
        r.set_tare(0);
        assert_eq!(r.channel_tare()[0], 100.0);
        let _ = r.stop_recording();
        let _ = r.stop_monitoring();
        r.set_tare(1);
        assert_eq!(r.channel_tare()[0], 100.0, "only the given channel is reset");
        assert_eq!(r.channel_tare()[1], 0.0);
        r.set_tare(0);
        assert_eq!(r.channel_tare()[0], 0.0);
    }
}

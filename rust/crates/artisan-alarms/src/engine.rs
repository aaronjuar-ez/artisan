//! The per-sample alarm evaluation from `sample_processing` in `canvas.py`.
//!
//! [`AlarmEngine::evaluate`] takes one [`Tick`] (a snapshot of the roast state) and returns the
//! alarms that fire on it. The engine owns the `alarmstate` bookkeeping and updates it in place,
//! in table order, exactly as the Python loop does. A later alarm in the same tick therefore sees
//! an earlier one as triggered.
//!
//! Python indexes lists with negative numbers (`x[-1]` is the last item). Those lookups are
//! reproduced by [`py_index`]. An index that is out of range raises `IndexError` in Python, which
//! aborts the rest of the tick. Here it is returned as [`EvalError`] in [`TickOutcome::error`].

use crate::action::{parse_action, AlarmAction};
use crate::alarm::{Alarm, AlarmSet, Condition, Source, TimeRef, NO_ALARM};
use thiserror::Error;

/// A snapshot of the roast state for one evaluation.
///
/// The fields mirror the locals and attributes that `sample_processing` reads. The caller
/// supplies them for live recording. Python's manual mode (device 18) does not run this loop,
/// so the caller must not call [`AlarmEngine::evaluate`] there.
#[derive(Debug, Clone, Copy)]
pub struct Tick<'a> {
    /// Seconds on the roast clock: `timeclock.elapsed() / 1000`.
    pub now: f64,
    /// `local_flagstart`: START has been pressed.
    pub flag_start: bool,
    /// `timeindex`: `[CHARGE, DRY, FCs, FCe, SCs, SCe, DROP, COOL]` indices into `timex`.
    /// CHARGE is `-1` when not recorded; the other slots are `0` when not recorded.
    pub timeindex: [i64; 8],
    /// `TPalarmtimeindex`. As in Python, `0` counts as "not set" for the TP criteria.
    pub tp_index: Option<i64>,
    /// `sample_timex`: the times the alarm checks use. Outside recording (START not pressed)
    /// Python passes the last `curvefilter` samples here.
    pub timex: &'a [f64],
    /// `len(self.timex)`: the number of recorded samples. A trigger stores `record_len - 1`
    /// (or `0`) in `alarmstate`. This is not `timex.len()`, because the sample window can be shorter.
    pub record_len: usize,
    /// `sample_temp1`: ET readings.
    pub et: &'a [f64],
    /// `sample_temp2`: BT readings.
    pub bt: &'a [f64],
    /// `sample_delta1`: DeltaET. `None` where Python has `None`.
    pub delta_et: &'a [Option<f64>],
    /// `sample_delta2`: DeltaBT. `None` where Python has `None`.
    pub delta_bt: &'a [Option<f64>],
    /// `sample_extratemp1`, one series per extra device. The number of extra devices is
    /// `extra1.len()`.
    pub extra1: &'a [Vec<f64>],
    /// `sample_extratemp2`, one series per extra device.
    pub extra2: &'a [Vec<f64>],
}

/// An alarm that fired on this tick.
#[derive(Debug, Clone, PartialEq)]
pub struct FiredAlarm {
    /// Zero-based position in the alarm set.
    pub index: usize,
    /// One-based alarm number, as shown to the user (`index + 1`).
    pub number: usize,
    /// Whether to beep before the action.
    pub beep: bool,
    /// Action with its arguments parsed.
    pub action: AlarmAction,
    /// Full alarm text, including any `#comment`.
    pub text: String,
    /// The text between the first and second `#`, if there is a `#`. Python shows it after
    /// "Alarm n triggered".
    pub comment: Option<String>,
}

/// Python would have raised `IndexError` here, which aborts the tick.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("alarm {alarm}: index {index} is out of range for {list}")]
pub struct EvalError {
    /// Zero-based alarm whose evaluation failed.
    pub alarm: usize,
    /// Name of the list that was indexed, as in `canvas.py`.
    pub list: &'static str,
    /// The index that was out of range.
    pub index: i64,
}

/// Result of one [`AlarmEngine::evaluate`] call.
#[derive(Debug, Clone, PartialEq)]
pub struct TickOutcome {
    /// Alarms that fired, in table order. They have already been marked as triggered.
    pub fired: Vec<FiredAlarm>,
    /// Set if evaluation stopped early. Python does this on an `IndexError`: alarms after the
    /// failing one are not checked on this tick, and those before it stay fired.
    pub error: Option<EvalError>,
}

/// Owns an [`AlarmSet`] and the `alarmstate` of each alarm.
#[derive(Debug, Clone, PartialEq)]
pub struct AlarmEngine {
    set: AlarmSet,
    /// `alarmstate`: `-1` if not triggered, otherwise the `timex` index at which it fired.
    states: Vec<i64>,
}

impl AlarmEngine {
    /// Creates an engine with every alarm untriggered.
    pub fn new(set: AlarmSet) -> Self {
        let states = vec![NO_ALARM; set.len()];
        Self { set, states }
    }

    /// The alarm set.
    pub fn alarms(&self) -> &AlarmSet {
        &self.set
    }

    /// Current `alarmstate`, one entry per alarm.
    pub fn states(&self) -> &[i64] {
        &self.states
    }

    /// Whether alarm `index` has fired since the last reset.
    pub fn is_triggered(&self, index: usize) -> bool {
        self.states.get(index).is_some_and(|&s| s != NO_ALARM)
    }

    /// Marks every alarm untriggered. Python does this in `reset()`, so an alarm used once does
    /// not stay disabled for the next roast.
    pub fn reset(&mut self) {
        self.states.fill(NO_ALARM);
    }

    /// Replaces the alarm set and untriggers everything (`selectAlarmSet`, `importalarms`).
    pub fn replace_set(&mut self, set: AlarmSet) {
        self.states = vec![NO_ALARM; set.len()];
        self.set = set;
    }

    /// Arms or disarms alarm `index` (the `alarm(n,bool)` command). Returns `false` if there is
    /// no such alarm.
    pub fn set_enabled(&mut self, index: usize, enabled: bool) -> bool {
        match self.set.alarms.get_mut(index) {
            Some(alarm) => {
                alarm.enabled = enabled;
                true
            }
            None => false,
        }
    }

    /// Overwrites `alarmstate`. Returns `false`, changing nothing, if `states` has the wrong
    /// length.
    pub fn set_states(&mut self, states: &[i64]) -> bool {
        if states.len() != self.states.len() {
            return false;
        }
        self.states.copy_from_slice(states);
        true
    }

    /// Evaluates every armed alarm against `tick` and returns those that fire.
    ///
    /// Only the "not triggered" alarms are looked at, and an alarm fires when all of these hold:
    /// its guard and negguard pass, its time reference is reached, and either its offset has
    /// elapsed or its temperature criterion holds. The time and temperature criteria are
    /// independent. Either one can fire the alarm, so a temperature criterion can fire an alarm
    /// before its offset has elapsed.
    pub fn evaluate(&mut self, tick: &Tick<'_>) -> TickOutcome {
        let mut fired = Vec::new();
        let trigger_index = (len_i64_of(tick.record_len) - 1).max(0);
        for index in 0..self.set.alarms.len() {
            match self.check(index, tick) {
                Ok(false) => {}
                Ok(true) => {
                    self.states[index] = trigger_index;
                    let alarm = &self.set.alarms[index];
                    fired.push(fired_alarm(index, alarm));
                }
                Err(error) => {
                    return TickOutcome {
                        fired,
                        error: Some(error),
                    };
                }
            }
        }
        TickOutcome { fired, error: None }
    }

    /// Whether alarm `i` fires on `tick`. Does not change state.
    fn check(&self, i: usize, tick: &Tick<'_>) -> Result<bool, EvalError> {
        let alarm = &self.set.alarms[i];
        let states = self.states.as_slice();
        let n = states.len();
        if !alarm.enabled || states[i] != NO_ALARM {
            return Ok(false);
        }
        let guard_ok =
            alarm.guard < 0 || direct_index(n, alarm.guard).is_some_and(|k| states[k] != NO_ALARM);
        let negguard_ok = alarm.negguard < 0
            || direct_index(n, alarm.negguard).is_some_and(|k| states[k] == NO_ALARM);
        if !guard_ok || !negguard_ok || !time_gate(alarm, tick) {
            return Ok(false);
        }

        let mut ready = false;
        if alarm.offset > 0 {
            let elapsed = elapsed_since_reference(i, alarm, tick, states)?;
            if elapsed >= alarm.offset as f64 {
                ready = true;
            }
        }

        // For IF ALARM, compare against the reading at the moment the guard fired.
        let mut alarm_idx: Option<i64> = None;
        if alarm.time == TimeRef::IfAlarm {
            let if_state = get(states, alarm.guard, i, "alarmstate")?;
            if if_state != NO_ALARM {
                alarm_idx = Some(if if_state < len_i64(tick.timex) {
                    if_state
                } else {
                    -1
                });
            }
        }

        if let Some(temp) = source_reading(i, alarm, tick, alarm_idx)? {
            if temp != -1.0 {
                let limit = alarm.temperature;
                let hit = match alarm.condition {
                    Condition::Above => temp > limit,
                    Condition::Below => temp < limit,
                    Condition::Equal => temp == limit,
                    Condition::NotEqual => temp != limit,
                    Condition::Other(_) => false,
                } || (alarm_idx.is_some() && temp == limit);
                if hit {
                    ready = true;
                }
            }
        }
        Ok(ready)
    }
}

/// The gate from `canvas.py`: whether the alarm's time reference allows it to fire on this tick.
fn time_gate(alarm: &Alarm, tick: &Tick<'_>) -> bool {
    let flag = tick.flag_start;
    let ti = tick.timeindex;
    let tp_set = tick.tp_index.is_some_and(|k| k != 0);
    match alarm.time {
        TimeRef::On => true,
        TimeRef::IfAlarm => alarm.guard != NO_ALARM,
        TimeRef::Charge => flag && ti[0] > -1,
        TimeRef::Tp => flag && ti[0] > -1 && tp_set,
        t if t.is_start_like() => flag,
        t => t.event_slot().is_some_and(|slot| flag && ti[slot] > 0),
    }
}

/// Seconds since the reference event, or the clock time when there is no event to refer to.
///
/// Mirrors the `alarm_time` branches in `canvas.py`. In the cases where Python keeps the raw
/// clock, the result is `now`.
fn elapsed_since_reference(
    i: usize,
    alarm: &Alarm,
    tick: &Tick<'_>,
    states: &[i64],
) -> Result<f64, EvalError> {
    let flag = tick.flag_start;
    let ti = tick.timeindex;
    let tp = tick.tp_index.filter(|&k| k != 0);
    if alarm.time.is_start_like() {
        return Ok(tick.now);
    }
    if alarm.time == TimeRef::IfAlarm && flag {
        let state = get(states, alarm.guard, i, "alarmstate")?;
        return Ok(tick.now - get(tick.timex, state, i, "timex")?);
    }
    let anchor: Option<i64> = if !flag {
        None
    } else {
        match alarm.time {
            TimeRef::Charge if ti[0] > -1 => Some(ti[0]),
            TimeRef::Tp => tp,
            t => t
                .event_slot()
                .and_then(|slot| (ti[slot] > 0).then_some(ti[slot])),
        }
    };
    match anchor {
        Some(index) => Ok(tick.now - get(tick.timex, index, i, "timex")?),
        None => Ok(tick.now),
    }
}

/// The reading the temperature criterion compares, or `None` if there is no usable reading.
///
/// Mirrors the source chain in `canvas.py`. Raw sources that match nothing give `None`. A
/// DeltaET or DeltaBT whose last reading is `None` also gives `None`.
fn source_reading(
    i: usize,
    alarm: &Alarm,
    tick: &Tick<'_>,
    alarm_idx: Option<i64>,
) -> Result<Option<f64>, EvalError> {
    match alarm.source {
        Source::DeltaEt => delta_reading(tick.delta_et, alarm_idx, i, "delta1"),
        Source::DeltaBt => delta_reading(tick.delta_bt, alarm_idx, i, "delta2"),
        Source::Et => Ok(Some(reading(tick.et, alarm_idx, i, "temp1")?)),
        Source::Bt => Ok(Some(reading(tick.bt, alarm_idx, i, "temp2")?)),
        Source::Extra { device, odd } if device < len_i64(tick.extra1) => {
            let first = get_ref(tick.extra1, device, i, "extratemp1")?;
            if !odd && !first.is_empty() {
                return Ok(Some(extra_reading(first, alarm_idx, i, "extratemp1")?));
            }
            let second = get_ref(tick.extra2, device, i, "extratemp2")?;
            if second.is_empty() {
                Ok(None)
            } else {
                Ok(Some(extra_reading(second, alarm_idx, i, "extratemp2")?))
            }
        }
        _ => Ok(None),
    }
}

/// `series[-1]`, minus `series[alarm_idx]` when there is an IF ALARM reference.
fn reading(
    series: &[f64],
    alarm_idx: Option<i64>,
    i: usize,
    list: &'static str,
) -> Result<f64, EvalError> {
    let mut value = get(series, -1, i, list)?;
    if let Some(k) = alarm_idx {
        value -= get(series, k, i, list)?;
    }
    Ok(value)
}

/// As [`reading`], but the IF ALARM reference is used only when it is inside the series.
fn extra_reading(
    series: &[f64],
    alarm_idx: Option<i64>,
    i: usize,
    list: &'static str,
) -> Result<f64, EvalError> {
    let mut value = get(series, -1, i, list)?;
    if let Some(k) = alarm_idx {
        if k < len_i64(series) {
            value -= get(series, k, i, list)?;
        }
    }
    Ok(value)
}

/// DeltaET or DeltaBT. `None` if the last reading is `None`. A `None` reference is skipped.
fn delta_reading(
    series: &[Option<f64>],
    alarm_idx: Option<i64>,
    i: usize,
    list: &'static str,
) -> Result<Option<f64>, EvalError> {
    let Some(mut value) = get(series, -1, i, list)? else {
        return Ok(None);
    };
    if let Some(k) = alarm_idx {
        if let Some(reference) = get(series, k, i, list)? {
            value -= reference;
        }
    }
    Ok(Some(value))
}

fn fired_alarm(index: usize, alarm: &Alarm) -> FiredAlarm {
    FiredAlarm {
        index,
        number: index + 1,
        beep: alarm.beep,
        action: parse_action(alarm.action, &alarm.description),
        text: alarm.description.clone(),
        comment: alarm.description.split('#').nth(1).map(str::to_owned),
    }
}

fn len_i64<T>(slice: &[T]) -> i64 {
    len_i64_of(slice.len())
}

fn len_i64_of(len: usize) -> i64 {
    i64::try_from(len).unwrap_or(i64::MAX)
}

/// `x[idx]` with Python's negative indexing. `None` if out of range.
fn py_index(len: usize, idx: i64) -> Option<usize> {
    let len = i64::try_from(len).ok()?;
    let real = if idx < 0 { idx.checked_add(len)? } else { idx };
    usize::try_from(real).ok().filter(|&k| k < len as usize)
}

/// `0 <= idx < len`, with no negative wrap. Used for guard and negguard.
fn direct_index(len: usize, idx: i64) -> Option<usize> {
    usize::try_from(idx).ok().filter(|&k| k < len)
}

fn get_ref<'a, T>(
    slice: &'a [T],
    idx: i64,
    alarm: usize,
    list: &'static str,
) -> Result<&'a T, EvalError> {
    py_index(slice.len(), idx)
        .map(|k| &slice[k])
        .ok_or(EvalError {
            alarm,
            list,
            index: idx,
        })
}

fn get<T: Copy>(slice: &[T], idx: i64, alarm: usize, list: &'static str) -> Result<T, EvalError> {
    get_ref(slice, idx, alarm, list).copied()
}

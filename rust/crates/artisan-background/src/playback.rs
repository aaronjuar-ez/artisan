//! Background event playback, ported from `playbackevent` and
//! `updateReplayedBackgroundEvents` in `canvas.py`.
//!
//! The GUI side effects (slider moves, beeps, messages, Fuji PID commands) are
//! returned as [`ReplayAction`] values. The caller applies them in order. Replay
//! timing follows the three replay modes:
//!
//! * `0`: by time,
//! * `1` / `2`: by BT / ET once the turning point is reached,
//! * `3` / `4`: mixed, by BT / ET when the next value is lower than the last one
//!   registered on the foreground, otherwise by time.

use std::collections::HashSet;

use artisan_units::events::events_internal_to_external_value;

use crate::background::Background;
use crate::numeric::{line_through, py_round_int};

/// Settings that control playback (the `qmc` and `aw` attributes in Python).
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayConfig {
    /// `replayType`: 0 time, 1 BT, 2 ET, 3 mixed BT, 4 mixed ET.
    pub replay_type: u8,
    /// `backgroundPlaybackEvents`: whether slider moves and ramps are active.
    pub playback_enabled: bool,
    /// `specialeventplayback[k]`, `specialeventplaybackramp[k]`,
    /// `specialeventplaybackaid[k]` for the four custom event types.
    pub playback: [bool; 4],
    pub playback_ramp: [bool; 4],
    pub playback_aid: [bool; 4],
    /// `backgroundReproduce` and `backgroundReproduceBeep`.
    pub reproduce: bool,
    pub reproduce_beep: bool,
    /// `detectBackgroundEventTime` in seconds.
    pub detect_time: f64,
    /// `qmc.ramp_lookahead` in seconds.
    pub ramp_lookahead: f64,
    /// `device == 0` (Fuji PID), which enables the `::` PID commands.
    pub fuji_device: bool,
    /// `autoChargeFlag`.
    pub auto_charge: bool,
    /// Sampling interval in seconds (`delay / 1000`).
    pub sample_interval: f64,
    /// `replayDropType`: 0 time, 1 BT, 2 ET. Set by `playbackdropmode(n)`. Read by
    /// [`ReplayState::playback_drop`].
    pub replay_drop_type: u8,
    /// `backgroundPlaybackDROP`: replay the background's DROP. Set by `playbackdropmode(n)`.
    pub background_playback_drop: bool,
}

/// The foreground state that playback reads. Missing readings are `NaN`.
#[derive(Debug, Clone, PartialEq)]
pub struct Foreground<'a> {
    pub timex: &'a [f64],
    /// `timeindex` of the foreground (only CHARGE, index 0, and DROP, index 6, are used).
    pub timeindex: [i64; 8],
    /// `flagstart`: recording is running.
    pub flagstart: bool,
    /// Registered foreground special events: index into `timex`, type, internal value.
    pub specialevents: &'a [usize],
    pub specialeventstype: &'a [i64],
    pub specialeventsvalue: &'a [f64],
    /// Raw ET and BT readings (`temp1`, `temp2`).
    pub temp1: &'a [f64],
    pub temp2: &'a [f64],
    /// Current ET and BT readings (`ctemp1`, `ctemp2`).
    pub ctemp1: &'a [f64],
    pub ctemp2: &'a [f64],
    /// `TPalarmtimeindex`: index of the turning point in `timex`, once found.
    pub tp_index: Option<usize>,
}

/// A side effect to apply to the GUI, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum ReplayAction {
    /// Beep for a reproduction announcement.
    Beep,
    /// Announce background event `event` (index into `Background::events`)
    /// `timed` seconds ahead. `transparent` selects the alternating highlight.
    Message { event: usize, timed: f64, transparent: bool },
    /// Send the `::` command string of event `event` to the Fuji PID.
    PidCommand { event: usize },
    /// Move slider `slider` to `value` and release it (`moveslider` +
    /// `sliderReleased(force=True)`).
    SetSlider { slider: usize, value: i64 },
    /// Ramp slider `slider` to `value` (`moveslider` + `fireslideraction_internal`).
    Ramp { slider: usize, value: f64 },
    /// Clear a previously shown reproduction message, if one is showing.
    ClearMessage,
}

/// Replay bookkeeping that persists between calls.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplayState {
    /// Background events already replayed (`replayedBackgroundEvents`).
    pub replayed: HashSet<usize>,
    /// Background events that already beeped (`beepedBackgroundEvents`).
    pub beeped: HashSet<usize>,
    /// The background DROP was already marked by the replay (`autoDropIdx` is no longer 0 in
    /// Python). Set by [`ReplayState::playback_drop`] and never cleared within a roast.
    pub drop_done: bool,
}

/// Minimum time after CHARGE before a background DROP is replayed, in seconds
/// (`playbackdrop_min_roasttime`, canvas.py:429, 4 min).
pub const PLAYBACK_DROP_MIN_ROAST_TIME: f64 = 4.0 * 60.0;

/// A background DROP that the replay marks now (`playbackdrop` in `canvas.py`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackDrop {
    /// The index Python gives `autoDropIdx`: `len(timex) - 2`, the sample before the newest one.
    /// The recorder API marks the newest sample instead (see `live.rs`).
    pub index: usize,
}

fn last_valid(v: &[f64]) -> Option<f64> {
    v.last().copied().filter(|x| !x.is_nan())
}

/// Value of the external slider scale for an internal event value.
fn external(v: f64) -> f64 {
    events_internal_to_external_value(Some(v)) as f64
}

impl ReplayState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Recomputes the already-replayed events for the current time
    /// (`updateReplayedBackgroundEvents`). Call after a left/right background move
    /// and when playback is switched on.
    pub fn update_replayed(&mut self, bg: &Background, fg: &Foreground<'_>, now: f64, cfg: &ReplayConfig) {
        self.replayed.clear();
        if !fg.flagstart {
            return;
        }
        let sample_interval = cfg.sample_interval;
        let start = if fg.timeindex[0] != -1 {
            fg.timex.get(fg.timeindex[0] as usize).copied().unwrap_or(0.0)
        } else {
            0.0
        };
        let additional_samples = if cfg.auto_charge { 3.0 } else { 2.0 };
        let mut now = now;
        let mut short_after_charge = false;
        if fg.timeindex[0] != -1 && now - start < additional_samples * sample_interval {
            now -= additional_samples * sample_interval;
            short_after_charge = true;
        }
        for (i, ev) in bg.events.iter().enumerate() {
            let Some(&t) = bg.time.get(ev.index) else {
                continue;
            };
            if (t - now) <= 0.0 && !(short_after_charge && t < 0.0) {
                self.replayed.insert(i);
            }
        }
    }

    /// Switches playback on: marks events before now as already replayed
    /// (`turn_playback_event_ON`). The caller sets `playback_enabled` in `cfg`.
    pub fn turn_on(&mut self, bg: &Background, fg: &Foreground<'_>, now: f64, cfg: &mut ReplayConfig) {
        if !cfg.playback_enabled {
            self.update_replayed(bg, fg, now, cfg);
            cfg.playback_enabled = true;
        }
    }

    /// Switches playback off (`turn_playback_event_OFF`).
    pub fn turn_off(&mut self, cfg: &mut ReplayConfig) {
        cfg.playback_enabled = false;
        self.replayed.clear();
    }

    /// Decides which background events fire at `now` (`playbackevent`).
    ///
    /// Events already in `replayed` never fire twice. Returns the actions to apply.
    pub fn playback(&mut self, bg: &Background, fg: &Foreground<'_>, now: f64, cfg: &ReplayConfig) -> Vec<ReplayAction> {
        let mut actions: Vec<ReplayAction> = Vec::new();
        if fg.timex.is_empty() {
            return actions;
        }
        let rt = cfg.replay_type;
        let mut reproducing: Option<usize> = None;
        let mut end_reached: [bool; 4] = [false; 4];
        for k in 0..4 {
            end_reached[k] = !cfg.playback[k];
        }
        let mut ramps: [Option<f64>; 4] = [None; 4];
        let mut slider_events: Vec<(usize, i64)> = Vec::new();
        let mut next_by_temp_checked: [bool; 4] = [false; 4];

        for (i, ev) in bg.events.iter().enumerate() {
            if end_reached.iter().all(|&e| e) {
                break;
            }
            if !(0..4).contains(&ev.etype) {
                continue;
            }
            let k = ev.etype as usize;
            let bge = ev.index;
            let in_range = bg.timeindex[6] == 0 || bge as i64 <= bg.timeindex[6];
            if self.replayed.contains(&i) || end_reached[k] || !in_range || bg.time.get(bge).is_none() {
                continue;
            }
            let last_fg_idx = fg.specialeventstype.iter().rposition(|&t| t == k as i64);
            let value_decreasing = last_fg_idx
                .map(|j| j < fg.specialeventsvalue.len() && fg.specialeventsvalue[j] > ev.value)
                .unwrap_or(false);
            let timed = bg.time[bge] - now;
            let mut delta = 99999.0_f64;

            if rt == 0 || (matches!(rt, 3 | 4) && !value_decreasing) {
                delta = timed;
            } else if !next_by_temp_checked[k] && (rt == 1 || (rt == 3 && value_decreasing)) {
                if fg.tp_index.is_some() {
                    if let (Some(c), Some(&s)) = (last_valid(fg.ctemp2), bg.stemp2.get(bge)) {
                        delta = s - c;
                    }
                    next_by_temp_checked[k] = true;
                } else {
                    delta = timed;
                }
            } else if !next_by_temp_checked[k] && (rt == 2 || (rt == 4 && value_decreasing)) {
                if fg.tp_index.is_some() {
                    if let (Some(c), Some(&s)) = (last_valid(fg.ctemp1), bg.stemp1.get(bge)) {
                        delta = s - c;
                    }
                    next_by_temp_checked[k] = true;
                } else {
                    delta = timed;
                }
            }

            if reproducing.is_none() && cfg.playback_aid[k] && cfg.reproduce && 0.0 < timed && timed < cfg.detect_time {
                if cfg.reproduce_beep && !self.beeped.contains(&i) {
                    self.beeped.insert(i);
                    actions.push(ReplayAction::Beep);
                }
                let transparent = py_round_int(timed).rem_euclid(2) == 1;
                actions.push(ReplayAction::Message { event: i, timed, transparent });
                reproducing = Some(i);
            }

            if delta <= 0.0 {
                if cfg.fuji_device && ev.text.contains("::") {
                    actions.push(ReplayAction::PidCommand { event: i });
                }
                if cfg.playback_enabled && cfg.playback[k] {
                    let v = external(ev.value) as i64;
                    match slider_events.iter_mut().find(|(s, _)| *s == k) {
                        Some(entry) => entry.1 = v,
                        None => slider_events.push((k, v)),
                    }
                }
                self.replayed.insert(i);
            } else if cfg.playback_enabled {
                end_reached[k] = true;
                if cfg.playback[k] && cfg.playback_ramp[k] {
                    ramps[k] = ramp_value(bg, fg, i, k, rt, value_decreasing, last_fg_idx, now, cfg);
                }
            }
        }

        for (slider, value) in slider_events {
            actions.push(ReplayAction::SetSlider { slider, value });
        }
        for (slider, r) in ramps.iter().enumerate() {
            if let Some(value) = *r {
                actions.push(ReplayAction::Ramp { slider, value });
            }
        }
        if reproducing.is_none() {
            actions.push(ReplayAction::ClearMessage);
        }
        actions
    }

    /// Decides whether the background's DROP is replayed now (`playbackdrop`, called after each
    /// sample while `backgroundPlaybackDROP` is on). Returns the DROP to mark, once.
    ///
    /// Python's guards, all required: recording (`local_flagstart`), CHARGE set, DROP not set
    /// in the foreground, the background has a DROP, the roast is past
    /// [`PLAYBACK_DROP_MIN_ROAST_TIME`] since CHARGE, and the replay DROP is due. `now` is the
    /// time of the newest sample (`timeclock.elapsed()` in Python). Missing samples fail the
    /// check, as Python's exceptions do.
    pub fn playback_drop(
        &mut self,
        bg: &Background,
        fg: &Foreground<'_>,
        now: f64,
        cfg: &ReplayConfig,
    ) -> Option<PlaybackDrop> {
        if !cfg.background_playback_drop || self.drop_done || !fg.flagstart {
            return None;
        }
        let charge = usize::try_from(fg.timeindex[0]).ok()?;
        let last = *fg.timex.last()?;
        let charge_time = *fg.timex.get(charge)?;
        let elapsed = last - charge_time;
        // a NaN time is not past the minimum
        if elapsed.is_nan() || elapsed <= PLAYBACK_DROP_MIN_ROAST_TIME || fg.timeindex[6] != 0 {
            return None;
        }
        let bi = usize::try_from(bg.timeindex[6]).ok().filter(|&i| i > 0)?;
        let due = match cfg.replay_drop_type {
            // by time: the background's DROP time has been reached
            0 => bg.time.get(bi).is_some_and(|&t| t - now <= 0.0),
            // by BT, then by ET, after the turning point
            1 => drop_reached_by_temp(fg.ctemp2, &bg.stemp2, bi, fg.tp_index),
            2 => drop_reached_by_temp(fg.ctemp1, &bg.stemp1, bi, fg.tp_index),
            _ => false,
        };
        if !due {
            return None;
        }
        let index = fg.timex.len().checked_sub(2)?;
        self.drop_done = true;
        Some(PlaybackDrop { index })
    }
}

/// Whether the foreground temperature `current` (the last reading of the replayed curve) has
/// reached the background's temperature at `bi` (the `BT`/`ET` branches of `playbackdrop`).
fn drop_reached_by_temp(ctemp: &[f64], stemp: &[f64], bi: usize, tp_index: Option<usize>) -> bool {
    // Python truthiness: a TP index of 0 counts as unset
    if tp_index.unwrap_or(0) == 0 {
        return false;
    }
    let Some(&current) = ctemp.last().filter(|v| !v.is_nan()) else {
        return false;
    };
    stemp.get(bi).is_some_and(|&s| s - current <= 0.0)
}

/// The ramp value for event `i` of type `k`, interpolated between the last
/// registered event and the next one (the ramp block of `playbackevent`).
#[allow(clippy::too_many_arguments)]
fn ramp_value(
    bg: &Background,
    fg: &Foreground<'_>,
    i: usize,
    k: usize,
    rt: u8,
    value_decreasing: bool,
    last_fg_idx: Option<usize>,
    now: f64,
    cfg: &ReplayConfig,
) -> Option<f64> {
    let ev = &bg.events[i];
    let bge = ev.index;
    let next_value = external(ev.value);

    // last registered background event of this type before index i
    let last_bg_idx = bg.events[..i].iter().rposition(|e| e.etype == k as i64);
    let last_bg_time = last_bg_idx.map(|j| bg.time[bg.events[j].index]);
    // last registered foreground event of this type
    let last_fg_time = last_fg_idx.and_then(|j| fg.specialevents.get(j)).and_then(|&ti| fg.timex.get(ti).copied());
    let tp_time = fg.tp_index.and_then(|t| fg.timex.get(t).copied());

    let mut last_event_idx: Option<usize> = last_bg_idx;
    let mut last_event_time: Option<f64> = last_bg_time;
    let mut last_event_value: Option<f64> = None;
    let mut last_event_temp1: Option<f64> = None;
    let mut last_event_temp2: Option<f64> = None;

    match (last_fg_idx, last_bg_time, last_fg_time) {
        (Some(fi), Some(bt), Some(ft)) if ft > bt => {
            last_event_idx = Some(fi);
            last_event_time = Some(ft);
            last_event_value = Some(external(fg.specialeventsvalue[fi]));
            if let Some(tp) = tp_time {
                if tp < ft && fg.specialevents.len() > fi {
                    let idx = fg.specialevents[fi];
                    last_event_temp1 = fg.temp1.get(idx).copied();
                    last_event_temp2 = fg.temp2.get(idx).copied();
                }
            }
        }
        _ => {
            if let (Some(bi), Some(bt)) = (last_bg_idx, last_bg_time) {
                last_event_idx = Some(bi);
                last_event_time = Some(bt);
                last_event_value = Some(external(bg.events[bi].value));
                if let Some(tp) = tp_time {
                    if tp < bt && bg.events.len() > bi {
                        let idx = bg.events[bi].index;
                        last_event_temp1 = bg.temp1.get(idx).copied();
                        last_event_temp2 = bg.temp2.get(idx).copied();
                    }
                }
            }
        }
    }

    last_event_idx?;
    let ratio_by_bt = rt == 1 || (rt == 3 && value_decreasing);
    let ratio_by_et = rt == 2 || (rt == 4 && value_decreasing);
    let n2 = fg.temp2.len();
    let n1 = fg.temp1.len();
    let bt_ok = last_event_temp2.is_some()
        && ratio_by_bt
        && n2 > 1
        && fg.temp2[n2 - 1] != -1.0
        && fg.temp2[n2 - 2] != -1.0
        && fg.temp2[n2 - 1] >= fg.temp2[n2 - 2]
        && bg.temp2.len() > bge;
    let et_ok = last_event_temp1.is_some()
        && ratio_by_et
        && n1 > 1
        && fg.temp1[n1 - 1] != -1.0
        && fg.temp1[n1 - 2] != -1.0
        && fg.temp1[n1 - 1] >= fg.temp1[n1 - 2]
        && bg.temp1.len() > bge;
    // Python: `if (BT case) ... elif (ET case) ...`, so a failed BT case falls through.
    let (mut last_temp, mut next_temp, mut current_temp): (Option<f64>, Option<f64>, Option<f64>) = (None, None, None);
    if bt_ok {
        last_temp = last_event_temp2;
        next_temp = Some(bg.temp2[bge]);
        current_temp = Some(fg.temp2[n2 - 1]);
    } else if et_ok {
        last_temp = last_event_temp1;
        next_temp = Some(bg.temp1[bge]);
        current_temp = Some(fg.temp1[n1 - 1]);
    }

    if (ratio_by_bt || ratio_by_et) && last_temp.is_some() && next_temp.is_some() && current_temp.is_some() {
        let (lt, nt, ct) = (last_temp?, next_temp?, current_temp?);
        if lt.min(nt) <= ct && ct <= lt.max(nt) {
            if let Some(lv) = last_event_value {
                return Some(line_through(lt, lv, nt, next_value, ct));
            }
        }
        return None;
    }

    // time-based ramp
    let time_mode_ok = rt == 0
        || (last_event_temp1.is_none() && last_event_temp2.is_none())
        || (last_event_temp2.is_some() && (rt == 1 || (rt == 3 && !value_decreasing)))
        || (last_event_temp1.is_some() && rt == 2)
        || (rt == 4 && !value_decreasing);
    if last_temp.is_none() && next_temp.is_none() && time_mode_ok && last_event_time.is_some() && bg.time.len() > bge {
        let last_time = last_event_time?;
        let next_time = bg.time[bge];
        let lv = last_event_value?;
        if last_time <= now && now <= next_time {
            let look = now + cfg.ramp_lookahead;
            let mut next_after: Option<usize> = None;
            if look >= next_time {
                next_after = bg.events[i + 1..]
                    .iter()
                    .position(|e| e.etype == k as i64)
                    .map(|p| i + 1 + p);
            }
            match next_after {
                None => return Some(line_through(last_time, lv, next_time, next_value, look)),
                Some(nn) => {
                    let nne = &bg.events[nn];
                    if bg.timeindex[6] == 0 || (nne.index as i64) < bg.timeindex[6] {
                        if let Some(&nt_time) = bg.time.get(nne.index) {
                            let nn_value = external(nne.value);
                            return Some(line_through(next_time, next_value, nt_time, nn_value, look));
                        }
                    }
                }
            }
        }
    }
    None
}

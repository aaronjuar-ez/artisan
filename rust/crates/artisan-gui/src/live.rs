//! A live roast: the recorder, the sample log the chart and alarms read, the palette buttons and
//! sliders, the special events they record, the alarm engine, and the actions that buttons,
//! sliders and alarms trigger.
//!
//! Nothing here touches egui. The app calls [`LiveSession::poll`] from the frame loop and
//! [`LiveSession::apply`] for the control buttons. Tests drive the same methods with a simulator
//! and a manual clock.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use artisan_alarms::{AlarmAction, AlarmEngine, AlarmSet, AlarmSets, EventMark, Tick};
use artisan_background::follow::{follow_setpoint, FollowCurve, FollowParams, SvSmoother};
use artisan_background::playback::{Foreground, ReplayAction, ReplayConfig, ReplayState};
use artisan_background::projection::{self, Projections, ProjectionInput};
use artisan_background::Background;
use artisan_devices::clock::Clock;
use artisan_devices::{DeviceError, TransportError};
use artisan_events::button::ButtonKind;
use artisan_events::event::{DEFAULT_EVENT_TYPE_NAMES, EVENT_SLIDERS, NO_EVENT_TYPE};
use artisan_events::profile::EventProfile;
use artisan_events::{EventAction, EventList, Palette, SpecialEvent};
use artisan_profile::{Profile, RoastEvent};
use artisan_pyliteral::Value;
use artisan_recorder::{Readout as RecorderReadout, Recorder, RecorderSettings, TickOutput};

use artisan_pid::Gains;
use artisan_ui_devices::ExtraDevices;
use artisan_ui_pid::{PidController, PidEvent, PidOutput, PidSettings, SvMode};
use artisan_units::{convert_temp, TempUnit};

use crate::command::{self, Op};
use crate::control::{Effect, State};
use crate::device::{Output, Takes, Write};
use crate::format::temp_unit;
use crate::pid;
use crate::model::{Readout, RoastView};
use crate::ror::delta_samples;
use crate::schedule::TickScheduler;

/// Messages kept for the readout strip. The strip shows the newest one.
pub const MAX_MESSAGES: usize = 50;
/// A background event this many seconds ahead gets its playback aid message.
const DETECT_TIME_SECS: f64 = 10.0;

/// Per-sample values of the running roast, in recorder order. Dropouts are `None` in the
/// temperature and rate columns.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Log {
    pub t: Vec<f64>,
    pub et: Vec<Option<f64>>,
    pub bt: Vec<Option<f64>>,
    pub delta_et: Vec<Option<f64>>,
    pub delta_bt: Vec<Option<f64>>,
    /// Extra device channels: `extra1[k][i]` is the first channel of extra device `k` at sample `i`.
    pub extra1: Vec<Vec<f64>>,
    pub extra2: Vec<Vec<f64>>,
    /// The PID setpoint at each sample, `None` while the PID is off.
    pub sv: Vec<Option<f64>>,
}

impl Log {
    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    fn push(&mut self, out: &TickOutput) {
        let before = self.t.len();
        self.t.push(out.time);
        self.et.push(out.et);
        self.bt.push(out.bt);
        self.delta_et.push(out.delta_et);
        self.delta_bt.push(out.delta_bt);
        self.sv.push(None);
        let channels = self.extra1.len().max(out.extra.len());
        while self.extra1.len() < channels {
            self.extra1.push(vec![-1.0; before]);
            self.extra2.push(vec![-1.0; before]);
        }
        for k in 0..channels {
            let (a, b) = out.extra.get(k).copied().unwrap_or((None, None));
            self.extra1[k].push(a.unwrap_or(-1.0));
            self.extra2[k].push(b.unwrap_or(-1.0));
        }
    }

    /// Values with dropouts as `-1`, the Python convention the alarm engine reads.
    pub fn sentinel(values: &[Option<f64>]) -> Vec<f64> {
        values.iter().map(|v| v.unwrap_or(-1.0)).collect()
    }

    /// Values with dropouts as NaN, for the view.
    pub fn nan(values: &[Option<f64>]) -> Vec<f64> {
        values.iter().map(|v| v.unwrap_or(f64::NAN)).collect()
    }
}

/// One monitoring or recording run.
pub struct LiveSession {
    recorder: Recorder,
    clock: Box<dyn Clock>,
    scheduler: TickScheduler,
    log: Log,
    /// The extra devices this run records, for their labels, colours and curve flags.
    extra_devices: ExtraDevices,
    palette: Palette,
    slider_values: Vec<f64>,
    specials: EventList,
    alarms: Option<AlarmEngine>,
    /// Messages for the readout strip: alarm reports and notes on actions that did not run.
    messages: Vec<String>,
    /// Alarm popups raised since the app last took them, for the WebLCD clients (`showAlarmPopup`).
    popups: Vec<(String, i64)>,
    /// `alarms(false)`: alarms still fire and report, but their actions do not run.
    silent_alarms: bool,
    /// Whether actions may start external programs (the Device panel setting, off by default).
    allow_programs: bool,
    /// Header fields edited in Roast Properties while the run was on screen. [`LiveSession::profile`]
    /// writes them over the recorded profile, so the saved `.alog` carries the edits.
    metadata: BTreeMap<String, Value>,
    /// Background playback bookkeeping: which background events have fired or beeped.
    replay: ReplayState,
    /// Playback settings. `playback_enabled` says whether playback is on for this run.
    replay_cfg: ReplayConfig,
    /// Samples the playback has already run on, so a frame without a new sample does nothing.
    replay_samples: usize,
    /// Samples the background DROP replay has already checked (`playbackdrop` runs once per sample).
    replay_drop_samples: usize,
    /// The playback aid message for the background event coming up, if any.
    replay_message: Option<String>,
    /// Playback switched by a Playback ON/OFF alarm, for the app to apply to its toggle.
    playback_request: Option<bool>,
    /// `flagKeepON`: switch ON again after OFF. The app restarts the run; see `keep_on`.
    keep_on: bool,
    /// The software PID. Its settings come from the preferences; a profile can change them.
    pid: PidController,
    /// Artisan's device id (`qmc.device`), for the commands that depend on it.
    device_id: i64,
    /// The stored alarm sets, for `alarmset(...)`.
    alarm_sets: AlarmSets,
    /// The event type names (`etypes`) the saved profile carries, with the fifth, `--`.
    etype_names: [String; 5],
    /// Alarms an `alarmset(...)` command activated, until the app takes them.
    activated_alarms: Option<AlarmSet>,
    /// Where the PID's output goes for this session's device.
    pid_output: Output,
    /// The setpoint last sent to a device that runs its own PID.
    pid_sent_sv: Option<f64>,
    /// Whether the "not supported" message was shown for this session.
    pid_warned: bool,
    /// Artisan command pieces still to run. Non-empty only while a `sleep` holds them back.
    pending_commands: VecDeque<String>,
    /// When the held-back commands may run again, on the session clock.
    sleep_until: Option<Duration>,
    /// `lastArtisanResult`, read by the `_` symbol of a command. Set by the PID switches.
    last_result: Option<f64>,
}

/// Keys the recorder and the event lists own. Edits never overwrite them.
const RECORDED_KEYS: [&str; 10] = [
    "mode",
    "timex",
    "temp1",
    "temp2",
    "timeindex",
    "phases",
    "samplinginterval",
    "extratimex",
    "extratemp1",
    "extratemp2",
];

impl LiveSession {
    /// `clock` times the reads; `period` is the time between readings.
    pub fn new(recorder: Recorder, clock: Box<dyn Clock>, period: Duration) -> Self {
        let replay_cfg = replay_config(recorder.settings());
        let pid = PidController::new(PidSettings::for_mode(recorder.settings().mode.as_char()));
        Self {
            recorder,
            clock,
            scheduler: TickScheduler::new(period),
            log: Log::default(),
            extra_devices: ExtraDevices::default(),
            palette: Palette::default(),
            slider_values: Vec::new(),
            specials: EventList::new(),
            alarms: None,
            messages: Vec::new(),
            popups: Vec::new(),
            silent_alarms: false,
            allow_programs: false,
            metadata: BTreeMap::new(),
            replay: ReplayState::new(),
            replay_cfg,
            replay_samples: 0,
            replay_drop_samples: 0,
            replay_message: None,
            playback_request: None,
            keep_on: false,
            pid,
            device_id: 0,
            alarm_sets: AlarmSets::default(),
            etype_names: DEFAULT_EVENT_TYPE_NAMES.map(str::to_owned),
            activated_alarms: None,
            pid_output: Output::Unsupported,
            pid_sent_sv: None,
            pid_warned: false,
            pending_commands: VecDeque::new(),
            sleep_until: None,
            last_result: None,
        }
    }

    /// Sets Artisan's device id (`qmc.device`) of the session's device.
    pub fn set_device_id(&mut self, id: i64) {
        self.device_id = id;
    }

    /// The software PID.
    pub fn pid(&self) -> &PidController {
        &self.pid
    }

    /// The software PID, for the PID screen and profile loads.
    pub fn pid_mut(&mut self) -> &mut PidController {
        &mut self.pid
    }

    /// Replaces the PID settings. The controller stays as it is (on or off).
    pub fn set_pid_settings(&mut self, settings: PidSettings) {
        self.pid.set_settings(settings);
    }

    /// Chooses where the PID output goes. Set once, when the session's device is built.
    pub fn set_pid_output(&mut self, output: Output) {
        // Background `::` commands go to a Fuji PID only (canvas.py: `self.device == 0`); Fuji is
        // the output that takes an SV.
        self.replay_cfg.fuji_device = matches!(output, Output::Device { takes: Takes::Sv, .. });
        self.pid_output = output;
    }

    /// Switches the PID on at the start of a run, if it was on when the run was started.
    pub fn carry_pid(&mut self, on: bool) {
        if on {
            self.pid.on();
        }
    }

    /// Whether a run is monitoring or recording.
    pub fn is_running(&self) -> bool {
        let state = self.state();
        state.monitoring || state.recording
    }

    /// The setpoint and duty to show while the PID is on.
    pub fn pid_status(&self) -> Option<(f64, Option<f64>)> {
        self.pid.is_on().then(|| (self.pid.sv(), self.pid.duty()))
    }

    /// The setpoint of each run of samples where the PID was on, as `[seconds from CHARGE, SV]`
    /// points on the axis of a view whose CHARGE is `origin`.
    pub fn sv_segments(&self, origin: f64) -> Vec<Vec<[f64; 2]>> {
        let mut segments = Vec::new();
        let mut current = Vec::new();
        for (t, sv) in self.log.t.iter().zip(&self.log.sv) {
            match sv {
                Some(sv) => current.push([t - origin, *sv]),
                None if !current.is_empty() => segments.push(std::mem::take(&mut current)),
                None => {}
            }
        }
        if !current.is_empty() {
            segments.push(current);
        }
        segments
    }

    /// The playback aid message, if a background event is close.
    /// Whether Keep ON is set (`flagKeepON`).
    pub fn keep_on(&self) -> bool {
        self.keep_on
    }

    pub fn set_keep_on(&mut self, on: bool) {
        self.keep_on = on;
    }

    /// Number of samples in the run (`len(timex)`).
    pub fn sample_count(&self) -> usize {
        self.log.len()
    }

    /// Takes the popups raised since the last call: each alarm's full text with the alarm timeout,
    /// and each `popup(m,t)` command's message and timeout (0: none).
    pub fn take_popups(&mut self) -> Vec<(String, i64)> {
        std::mem::take(&mut self.popups)
    }

    /// Takes the playback switch requested by a Playback ON/OFF alarm since the last call.
    /// canvas.py: `turn_playback_event_ON/OFF` set `backgroundPlaybackEvents`, the same flag the
    /// background dialog's checkbox shows.
    pub fn take_playback_request(&mut self) -> Option<bool> {
        self.playback_request.take()
    }

    pub fn replay_message(&self) -> Option<&str> {
        self.replay_message.as_deref()
    }

    pub fn recorder(&self) -> &Recorder {
        &self.recorder
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn slider_values_mut(&mut self) -> &mut [f64] {
        &mut self.slider_values
    }

    pub fn messages(&self) -> &[String] {
        &self.messages
    }

    #[cfg(test)]
    pub fn silent_alarms(&self) -> bool {
        self.silent_alarms
    }

    /// Sets the extra devices whose curves the view draws and the saved profile lists. Their
    /// formulas go to the recorder through its settings, before the session starts.
    pub fn set_extra_devices(&mut self, devices: ExtraDevices) {
        self.extra_devices = devices;
    }

    /// Allows or forbids actions that start external programs.
    pub fn set_allow_programs(&mut self, allow: bool) {
        self.allow_programs = allow;
    }

    pub fn state(&self) -> State {
        State {
            monitoring: self.recorder.is_monitoring(),
            recording: self.recorder.is_recording(),
        }
    }

    /// Temperature unit character for the recorder's mode.
    pub fn mode_char(&self) -> char {
        self.recorder.settings().mode.as_char()
    }

    /// Seconds until the next reading is due, for `request_repaint_after`.
    pub fn wait(&self) -> Duration {
        let now = self.clock.now();
        let scheduled = self.scheduler.wait(now);
        // A `sleep` in an Artisan command wakes the frame loop when it ends.
        match self.sleep_until {
            Some(until) => scheduled.min(until.saturating_sub(now)),
            None => scheduled,
        }
    }

    /// Replaces the palette. Sliders return to their minimum.
    pub fn set_palette(&mut self, palette: Palette) {
        self.slider_values = palette.sliders.iter().map(|s| s.range.min as f64).collect();
        self.palette = palette;
    }

    /// Replaces the alarm set. The engine starts untriggered.
    pub fn set_alarms(&mut self, set: AlarmSet) {
        self.alarms = Some(AlarmEngine::new(set));
        self.messages.clear();
    }

    /// Sets the four custom event type names the saved profile carries (`etypes`).
    pub fn set_etype_names(&mut self, names: [String; 4]) {
        let [a, b, c, d] = names;
        self.etype_names = [a, b, c, d, DEFAULT_EVENT_TYPE_NAMES[4].to_owned()];
    }

    /// Sets the stored alarm sets the `alarmset(...)` command picks from.
    pub fn set_alarm_sets(&mut self, sets: AlarmSets) {
        self.alarm_sets = sets;
    }

    /// The alarms an `alarmset(...)` command made the ones in use, once, for the app to keep.
    pub fn take_activated_alarms(&mut self) -> Option<AlarmSet> {
        self.activated_alarms.take()
    }

    /// `alarmset(<n>)` (main.py ~10509): an integer is clamped to 0..9 and that set is activated;
    /// anything else is read as a label and activates the first set with it, if any. Python
    /// `eval`s a label argument, so only a quoted string is a label here; a bare word, which is
    /// a NameError there, does nothing in both. The echo is shown where Python sends it.
    fn run_alarm_set(&mut self, arg: &str) {
        let index = match arg.trim().parse::<i64>() {
            Ok(n) => Some(artisan_alarms::command_index(n)),
            Err(_) => quoted(arg.trim()).and_then(|label| self.alarm_sets.find_label(label)),
        };
        let Some(set) = index.and_then(|i| self.alarm_sets.activate(i as i64)) else {
            return;
        };
        // selectAlarmSet resets the alarm states (canvas.py:5878), as a new engine starts
        self.set_alarms(set.clone());
        self.activated_alarms = Some(set);
        self.note(format!("Artisan Command: alarmset({arg})"));
    }

    /// Removes the alarm set.
    pub fn clear_alarms(&mut self) {
        self.alarms = None;
        self.messages.clear();
    }

    /// Applies a control effect. Monitoring and recording clear the previous run as the recorder
    /// does; a second start while already running changes nothing.
    pub fn apply(&mut self, effect: Effect) -> Result<(), String> {
        let state = self.state();
        let result = match effect {
            Effect::StartMonitoring if !state.monitoring => {
                self.log.clear();
                self.specials = EventList::new();
                self.scheduler.reset();
                self.recorder.start_monitoring()
            }
            Effect::StartMonitoring => Ok(()),
            Effect::StopMonitoring => {
                // Without samples the PID cannot run, so a stop switches it off and the heater with it.
                self.stop_pid();
                self.recorder.stop_monitoring().map(|_| ())
            }
            Effect::StartRecording if !state.recording => {
                self.log.clear();
                self.specials = EventList::new();
                self.scheduler.reset();
                if let Some(engine) = self.alarms.as_mut() {
                    engine.reset();
                }
                self.messages.clear();
                self.silent_alarms = false;
                self.replay = ReplayState::new();
                self.replay_cfg.playback_enabled = false;
                self.replay_samples = 0;
                self.replay_drop_samples = 0;
                self.replay_message = None;
                self.recorder.start_recording()
            }
            Effect::StartRecording => Ok(()),
            Effect::StopRecording => {
                self.recorder.stop_recording();
                Ok(())
            }
            Effect::Mark(event) => {
                self.recorder.mark_event(event);
                Ok(())
            }
        };
        result.map_err(describe)
    }

    /// Reads one sample if monitoring and one is due. Returns `Ok(true)` when a sample was taken.
    /// A timeout from the device is not an error: the next call tries again.
    #[cfg(test)]
    pub fn poll(&mut self) -> Result<bool, String> {
        self.poll_with(None)
    }

    /// As [`LiveSession::poll`]. `background` is the loaded background profile, which the PID
    /// follows in background mode.
    pub fn poll_with(&mut self, background: Option<&Background>) -> Result<bool, String> {
        if self.sleep_until.is_some_and(|until| self.clock.now() >= until) {
            self.sleep_until = None;
            self.resume_commands();
        }
        if !self.recorder.is_monitoring() {
            return Ok(false);
        }
        // Python fires the CHARGE timer from the event loop, between readings
        let _ = self.recorder.poll_charge_timer();
        if !self.scheduler.due(self.clock.now()) {
            return Ok(false);
        }
        match self.recorder.tick() {
            Ok(out) => {
                self.on_sample(&out, background);
                Ok(true)
            }
            Err(DeviceError::Transport(TransportError::Timeout)) => Ok(false),
            Err(e) => Err(describe(e)),
        }
    }

    fn on_sample(&mut self, out: &TickOutput, background: Option<&Background>) {
        self.log.push(out);
        self.pid_step(out, background);
        if self.recorder.is_recording() {
            self.evaluate_alarms();
        }
    }

    /// Runs the PID on a new sample and carries out its output.
    fn pid_step(&mut self, out: &TickOutput, background: Option<&Background>) {
        let source = self.pid.settings().source;
        let pv = match source {
            1 => out.bt,
            2 => out.et,
            _ => None,
        };
        let background_sv = match (self.pid.mode(), background) {
            (SvMode::Background, Some(bg)) => {
                let curve = match source {
                    1 => Some(FollowCurve::Bt),
                    2 => Some(FollowCurve::Et),
                    _ => None,
                };
                curve.and_then(|curve| {
                    let s = self.pid.settings();
                    let params = FollowParams {
                        curve,
                        lookahead: f64::from(s.lookahead),
                        sv_min: s.sv_min,
                        sv_max: s.sv_max,
                        sv_value: s.manual_sv,
                        fg_timeindex: self.recorder.timeindex(),
                    };
                    // The smoother is the controller's own, so the follow is left unsmoothed here.
                    follow_setpoint(bg, out.time, &params, &mut SvSmoother::new(0))
                })
            }
            _ => None,
        };
        let result = self.pid.tick(out.time, pv, background_sv);
        if let Some(last) = self.log.sv.last_mut() {
            *last = self.pid.is_on().then_some(result.sv);
        }
        self.pid_report(result);
    }

    /// Switches the PID off after a stop, and sends its off to the heater.
    fn stop_pid(&mut self) {
        if !self.pid.is_on() {
            return;
        }
        self.pid.off();
        if let Some(now) = self.log.t.last().copied() {
            let result = self.pid.tick(now, None, None);
            self.pid_report(result);
        }
    }

    /// Raises the alarm action of a ramp/soak row whose segment has been passed.
    /// pid_control.py: `processAlarmSignal.emit(0, svBeeps[i], svActions[i], svDescriptions[i])`
    /// when `svActions[i] > -1`. As in `processAlarm`, silent alarms skip the action, and the
    /// popup action (0) shows the description; here it goes to the message line.
    fn ramp_soak_row_action(&mut self, index: usize) {
        let Some(row) = self.pid.settings().rows.get(index) else { return };
        if row.action < 0 || self.silent_alarms {
            return;
        }
        let (code, text) = (i64::from(row.action), row.description.clone());
        if code == 0 {
            self.note(format!("Ramp/soak {}: {text}", index + 1));
        }
        self.run_alarm_action(0, artisan_alarms::parse_action(code, &text), &text);
    }

    /// Writes the PID's events as messages and sends its output to the device.
    fn pid_report(&mut self, result: PidOutput) {
        for event in &result.events {
            self.note(pid::message(*event));
            if let PidEvent::RampSoak(artisan_pid::RampSoakEvent::SegmentPassed { index }) = *event {
                self.ramp_soak_row_action(index);
            }
        }
        let on = self.pid.is_on();
        let switched_off = result.events.contains(&PidEvent::Off);
        let device = match &self.pid_output {
            Output::Device { outbox, takes } => Some((Arc::clone(outbox), *takes)),
            _ => None,
        };
        match device {
            Some((outbox, Takes::Duty)) => {
                if on {
                    if let Some(duty) = result.duty {
                        outbox.push(Write::Duty(duty));
                    }
                } else if switched_off {
                    // A heater left at its last duty would keep heating with the PID off.
                    outbox.push(Write::Duty(0.0));
                }
                self.report_device_errors();
            }
            Some((outbox, Takes::Sv)) => {
                if on && self.pid_sent_sv != Some(result.sv) {
                    self.pid_sent_sv = Some(result.sv);
                    outbox.push(Write::Sv(result.sv));
                }
                self.report_device_errors();
            }
            None => {
                if on && matches!(self.pid_output, Output::Unsupported) && !self.pid_warned {
                    self.pid_warned = true;
                    self.note(pid::UNSUPPORTED);
                }
            }
        }
    }

    /// Shows the errors the device reported for PID writes.
    fn report_device_errors(&mut self) {
        let errors = match &self.pid_output {
            Output::Device { outbox, .. } => outbox.take_errors(),
            _ => Vec::new(),
        };
        for error in errors {
            self.note(error);
        }
    }

    /// Runs the alarm engine on the log and carries out the actions it returns.
    fn evaluate_alarms(&mut self) {
        let Some(engine) = self.alarms.as_mut() else {
            return;
        };
        let et = Log::sentinel(&self.log.et);
        let bt = Log::sentinel(&self.log.bt);
        let timeindex = self.recorder.timeindex();
        let tick = Tick {
            now: self.log.t.last().copied().unwrap_or(0.0),
            flag_start: true,
            timeindex,
            tp_index: self.recorder.tp_index().map(|i| i as i64),
            timex: &self.log.t,
            record_len: self.log.len(),
            et: &et,
            bt: &bt,
            delta_et: &self.log.delta_et,
            delta_bt: &self.log.delta_bt,
            extra1: &self.log.extra1,
            extra2: &self.log.extra2,
        };
        let outcome = engine.evaluate(&tick);
        for fired in outcome.fired {
            let text = fired.comment.as_deref().unwrap_or(&fired.text).to_owned();
            self.note(format!("Alarm {}: {text}", fired.number));
            // Silent alarms still fire and report; only their actions are skipped.
            if !self.silent_alarms {
                self.run_alarm_action(fired.number, fired.action, &fired.text);
            }
        }
        if let Some(e) = outcome.error {
            self.note(format!("Alarm check stopped: {e}"));
        }
    }

    /// Adds a message for the readout strip, keeping the newest [`MAX_MESSAGES`].
    fn note(&mut self, message: impl Into<String>) {
        self.messages.push(message.into());
        let excess = self.messages.len().saturating_sub(MAX_MESSAGES);
        self.messages.drain(..excess);
    }

    /// Carries out one alarm action (`processAlarm`). Actions the GUI cannot run say so in a
    /// message, and out-of-range buttons are skipped without a message, as Python does.
    fn run_alarm_action(&mut self, number: usize, action: AlarmAction, text: &str) {
        match action {
            // processAlarm emits the whole alarm string (with any `#` parts) to showAlarmPopup.
            AlarmAction::PopUp => self.popups.push((text.to_owned(), crate::web_lcd::ALARM_POPUP_TIMEOUT)),
            AlarmAction::None | AlarmAction::Unknown(_) | AlarmAction::ResetCanvasColor => {}
            AlarmAction::CallProgram { command } => self.call_program(&command),
            AlarmAction::EventButtons(specs) => {
                for spec in specs {
                    let Some(button) = spec else {
                        self.note(format!("Alarm {number}: button number is not a number"));
                        continue;
                    };
                    let Some(index) = usize::try_from(button.button)
                        .ok()
                        .filter(|&i| i < self.palette.buttons.len())
                    else {
                        continue;
                    };
                    if let Err(e) = self.press(index, button.overwrite) {
                        self.note(format!("Alarm {number}: {e}"));
                    }
                }
            }
            AlarmAction::Slider { slider, value } => self.alarm_slider(number, usize::from(slider), value),
            AlarmAction::Start => self.report_op(number, Op::Start),
            AlarmAction::Off => self.report_op(number, Op::Off),
            AlarmAction::Mark(mark) => self.report_op(number, Op::Mark(mark)),
            // Ramp/soak on selects the ramp/soak table as the setpoint source; off goes back to the
            // manual SV. The PID itself is switched by the PID codes.
            // canvas.py processAlarm: RampSoak ON sets svMode = 1 and pidOn();
            // RampSoak OFF sets svMode = 0 and pidOff().
            AlarmAction::RampSoakOn => {
                self.pid.set_mode(SvMode::RampSoak);
                self.pid.on();
            }
            AlarmAction::RampSoakOff => {
                self.pid.set_mode(SvMode::Manual);
                self.pid.off();
            }
            AlarmAction::PidOn => self.pid.on(),
            AlarmAction::PidOff => self.pid.off(),
            AlarmAction::Sv(None) => self.note(format!("Alarm {number}: SV value is not a number")),
            AlarmAction::Sv(Some(sv)) => self.pid.set_manual_sv(sv),
            AlarmAction::PlaybackOn => self.playback_request = Some(true),
            AlarmAction::PlaybackOff => self.playback_request = Some(false),
            // The chart stays monochrome (DESIGN.md), so the colour is reported and not shown.
            AlarmAction::SetCanvasColor(Some(color)) => {
                self.note(format!("Alarm {number}: canvas colour {color} is not shown"));
            }
            AlarmAction::SetCanvasColor(None) => {}
        }
    }

    /// Runs an operation for an alarm and reports a failure with the alarm number.
    fn report_op(&mut self, number: usize, op: Op) {
        if let Err(e) = self.run_op(op) {
            self.note(format!("Alarm {number}: {e}"));
        }
    }

    /// Alarm slider action: clamps the requested value to the slider's range, moves the slider,
    /// records it as a special event and fires the slider's own action.
    fn alarm_slider(&mut self, number: usize, index: usize, value: i64) {
        let Some(range) = self.palette.sliders.get(index).map(|s| s.range) else {
            self.note(format!("Alarm {number}: there is no slider {}", index + 1));
            return;
        };
        // `clamp` panics when min > max, so the bounds are applied one at a time.
        let clamped = value.max(range.min).min(range.max) as f64;
        if let Some(slot) = self.slider_values.get_mut(index) {
            *slot = clamped;
        }
        if let Err(e) = self.slider_event(index, clamped, &format!("A{number} (S{})", index + 1)) {
            self.note(format!("Alarm {number}: {e}"));
        }
    }

    /// Presses palette button `index`. Records a special event if the button asks for one.
    pub fn press_button(&mut self, index: usize) -> Result<(), String> {
        self.press(index, None)
    }

    /// Presses palette button `index`, with `overwrite` replacing the button's value (`n>value`
    /// in an alarm).
    fn press(&mut self, index: usize, overwrite: Option<i64>) -> Result<(), String> {
        let button = self
            .palette
            .buttons
            .get(index)
            .ok_or_else(|| format!("No button {}", index + 1))?
            .clone();
        let last: Vec<Option<i64>> = (0..EVENT_SLIDERS)
            .map(|e| self.specials.last_value_of_type(e as i64).map(|v| v as i64))
            .collect();
        let press = button
            .press(&self.palette.sliders, &last, overwrite)
            .map_err(|e| format!("{}: {e}", button.label))?;
        // Only the event part needs a recording. Buttons that just run a command, such as
        // START or OFF, work while monitoring.
        if press.record_event {
            self.require_recording()?;
        }
        if let Some(m) = press.slider_move {
            if let Some(slot) = self.slider_values.get_mut(m.etype) {
                *slot = m.new_value;
            }
        }
        if press.record_event {
            let etype = match button.kind() {
                ButtonKind::Absolute { etype }
                | ButtonKind::Relative { etype }
                | ButtonKind::RelativePercent { etype } => etype as i64,
                ButtonKind::NoEvent | ButtonKind::Untyped | ButtonKind::Other(_) => NO_EVENT_TYPE,
            };
            let value = press.slider_move.map_or(button.value, |m| m.new_value);
            self.record_special(etype, value, &button.label)?;
        }
        self.run_event_action(press.action, &press.command);
        Ok(())
    }

    /// Records the current value of slider `index` as a special event and fires its action.
    /// Called when the slider is released, so a drag records one event.
    pub fn release_slider(&mut self, index: usize) -> Result<(), String> {
        self.require_recording()?;
        let units = self
            .palette
            .sliders
            .get(index)
            .ok_or_else(|| format!("No slider {}", index + 1))?
            .units
            .clone();
        let raw = self.slider_values.get(index).copied().unwrap_or(0.0);
        // main.py recordsliderevent: the description is the value sent to the
        // action (offset + factor * position, 2 decimals, trailing zeros dropped)
        // followed by the slider's units.
        let sent = self.palette.sliders[index].event_value(raw).map_err(|e| e.to_string())?;
        let label = format!("{}{units}", artisan_units::float2str(artisan_units::float2float(sent, 2)));
        self.slider_event(index, raw, &label)
    }

    /// Records slider `index` at position `raw` and fires the slider's action for that position.
    fn slider_event(&mut self, index: usize, raw: f64, description: &str) -> Result<(), String> {
        self.require_recording()?;
        let (value, fired) = {
            let slider = self
                .palette
                .sliders
                .get(index)
                .ok_or_else(|| format!("No slider {}", index + 1))?;
            (
                // main.py stores the slider *position* in Artisan's internal event
                // encoding (eventsExternal2InternalValue), not the scaled value.
                artisan_units::events_external_to_internal_value(raw.round() as i64),
                slider.command_for(raw).map_err(|e| e.to_string())?,
            )
        };
        self.record_special(index as i64, value, description)?;
        if let Some((action, command)) = fired {
            self.run_event_action(action, &command);
        }
        Ok(())
    }

    /// Carries out a button or slider action. Artisan commands and program calls run; the
    /// other action kinds need hardware this GUI does not have, so they are reported.
    fn run_event_action(&mut self, action: EventAction, command: &str) {
        match action {
            EventAction::None => {}
            EventAction::ArtisanCommand => self.run_artisan_command(command),
            EventAction::CallProgram | EventAction::CallProgramWithArgument => self.call_program(command),
            other => self.note(format!("{} is not supported yet", other.label())),
        }
    }

    /// Runs a `;`-separated Artisan command. Each failure is reported in a message, and the
    /// commands after it still run.
    /// A `sleep` does not block the GUI: the commands after it wait in `pending_commands` until
    /// the clock passes the end of the sleep, and [`LiveSession::poll_with`] runs them then.
    pub fn run_artisan_command(&mut self, text: &str) {
        self.pending_commands.extend(command::pieces(text).into_iter().map(str::to_owned));
        self.resume_commands();
    }

    /// Runs the pending pieces in order until one of them starts a sleep.
    fn resume_commands(&mut self) {
        while self.sleep_until.is_none() {
            let Some(piece) = self.pending_commands.pop_front() else { break };
            self.run_piece(&piece);
        }
    }

    /// Reads one piece with the `_` symbol replaced by the last result (`0` before any), and
    /// carries it out. A failure is reported and the pieces after it still run.
    fn run_piece(&mut self, piece: &str) {
        let last = self.last_result.map_or_else(|| "0".to_owned(), |v| v.to_string());
        let op = command::parse_one(&piece.replace('_', &last));
        if let Err(e) = self.run_op(op) {
            self.note(e);
        }
    }

    /// Sets the software PID's settings, keeping the rest.
    fn change_pid_settings(&mut self, change: impl FnOnce(&mut PidSettings)) {
        let mut settings = self.pid.settings().clone();
        change(&mut settings);
        self.pid.set_settings(settings);
    }

    /// Carries out one parsed Artisan command. Returns the reason when it does not run.
    fn run_op(&mut self, op: Op) -> Result<(), String> {
        match op {
            Op::On => self.apply(Effect::StartMonitoring),
            Op::Start => self.apply(Effect::StartRecording),
            Op::Off if self.state().monitoring => self.apply(Effect::StopMonitoring),
            Op::Off => Ok(()),
            Op::Mark(mark) => {
                self.require_recording()?;
                if mark.should_run(&self.recorder.timeindex(), self.log.len()) {
                    self.recorder.mark_event(mark_event(mark));
                }
                Ok(())
            }
            Op::AlarmEnabled { number, enabled } => {
                let index = number.checked_sub(1).and_then(|i| usize::try_from(i).ok());
                match (index, self.alarms.as_mut()) {
                    (Some(i), Some(engine)) => {
                        if engine.set_enabled(i, enabled) {
                            Ok(())
                        } else {
                            Err(format!("There is no alarm {number}"))
                        }
                    }
                    _ => Err(format!("There is no alarm {number}")),
                }
            }
            Op::KeepOn(on) => {
                self.keep_on = on;
                // main.py's messages, including its "disable".
                self.note(if on { "Keep ON enabled" } else { "Keep ON disable" });
                Ok(())
            }
            Op::AlarmsEnabled(on) => {
                self.silent_alarms = !on;
                self.note(if on { "Alarms on" } else { "Alarms off" });
                Ok(())
            }
            Op::ButtonStyle => Ok(()),
            Op::AutoCharge(on) => {
                let mut settings = self.recorder.settings().clone();
                settings.auto_charge = on;
                self.recorder.set_settings(settings);
                self.replay_cfg.auto_charge = on;
                self.note(if on { "autoCHARGE on" } else { "autoCHARGE off" });
                Ok(())
            }
            Op::AutoDrop(on) => {
                let mut settings = self.recorder.settings().clone();
                settings.auto_drop = on;
                self.recorder.set_settings(settings);
                self.note(if on { "autoDROP on" } else { "autoDROP off" });
                Ok(())
            }
            Op::Sleep(duration) => {
                if !duration.is_zero() {
                    self.sleep_until = Some(self.clock.now() + duration);
                }
                Ok(())
            }
            Op::Message(text) => {
                self.note(text);
                Ok(())
            }
            Op::Popup(text, timeout) => {
                self.popups.push((text.clone(), timeout));
                self.note(text);
                Ok(())
            }
            // pidOn/pidOff in canvas.py set svMode and switch the PID; `lastArtisanResult` is set
            // here as Python's handler sets it (PIDon only while monitoring).
            Op::PidOn => {
                if self.state().monitoring {
                    self.last_result = Some(1.0);
                }
                self.pid.on();
                Ok(())
            }
            Op::PidOff => {
                self.last_result = Some(0.0);
                self.pid.off();
                Ok(())
            }
            Op::PidToggle => {
                let turns_on = self.state().monitoring && !self.pid.is_on();
                self.last_result = Some(if turns_on { 1.0 } else { 0.0 });
                if self.pid.is_on() {
                    self.pid.off();
                } else {
                    self.pid.on();
                }
                Ok(())
            }
            Op::PidMode(n) => {
                let (mode, text) = match n {
                    0 => (SvMode::Manual, "PID mode manual"),
                    1 => (SvMode::RampSoak, "PID mode Ramp/Soak"),
                    2 => (SvMode::Background, "PID mode background"),
                    // Python does nothing for other numbers.
                    _ => return Ok(()),
                };
                self.pid.set_mode(mode);
                self.note(text);
                Ok(())
            }
            Op::PidSv(sv) => {
                self.pid.set_manual_sv(sv.max(0.0));
                Ok(())
            }
            Op::PidSvCelsius(celsius) => {
                let target = if self.mode_char() == 'F' { TempUnit::F } else { TempUnit::C };
                let sv = convert_temp(celsius, Some(TempUnit::C), Some(target));
                self.pid.set_manual_sv(sv.max(0.0));
                Ok(())
            }
            Op::AdjustSv(by) => {
                self.pid.adjust_manual_sv(by as f64);
                Ok(())
            }
            Op::PidGains { kp, ki, kd } => {
                self.change_pid_settings(|s| s.gains = Gains { kp, ki, kd });
                Ok(())
            }
            Op::PidSource(source) => {
                self.change_pid_settings(|s| s.source = source);
                Ok(())
            }
            Op::PidLookahead(seconds) => {
                self.change_pid_settings(|s| s.lookahead = seconds);
                self.note(format!("PID Lookahead: {seconds}"));
                Ok(())
            }
            Op::PidWeights { beta, gamma } => {
                self.change_pid_settings(|s| {
                    if let Some(beta) = beta {
                        s.p_weight = beta;
                    }
                    if let Some(gamma) = gamma {
                        s.d_weight = gamma;
                    }
                });
                Ok(())
            }
            Op::ReplayLookahead(seconds) => {
                self.replay_cfg.ramp_lookahead = seconds as f64;
                self.note(format!("Replay Lookahead: {seconds}"));
                Ok(())
            }
            Op::PlaybackMode(n) => {
                // (replay type, playback on) as playbackmode in main.py sets them.
                let (replay_type, on, text) = match n {
                    0 => (0, false, "playback off"),
                    1 => (0, true, "playback by time"),
                    2 => (1, true, "playback by BT"),
                    3 => (2, true, "playback by ET"),
                    4 => (3, true, "playback by time/BT"),
                    5 => (4, true, "playback by time/ET"),
                    _ => return Ok(()),
                };
                self.replay_cfg.replay_type = replay_type;
                self.playback_request = Some(on);
                self.note(text);
                Ok(())
            }
            Op::Playback { number, enabled } => {
                // Python ignores event types outside 1 to 4.
                let index = number.checked_sub(1).and_then(|i| usize::try_from(i).ok());
                if let Some(slot) = index.and_then(|i| self.replay_cfg.playback.get_mut(i)) {
                    *slot = enabled;
                }
                Ok(())
            }
            Op::Ramp { number, enabled } => {
                let index = number.checked_sub(1).and_then(|i| usize::try_from(i).ok());
                if let Some(slot) = index.and_then(|i| self.replay_cfg.playback_ramp.get_mut(i)) {
                    *slot = enabled;
                }
                Ok(())
            }
            Op::PlaybackDropMode(n) => {
                // (replay DROP type, playback DROP on) as playbackdropmode in main.py sets them.
                let (drop_type, on, text) = match n {
                    0 => (0, false, "playback DROP off"),
                    1 => (0, true, "playback DROP by time"),
                    2 => (1, true, "playback DROP by BT"),
                    3 => (2, true, "playback DROP by ET"),
                    // Python does nothing for other numbers.
                    _ => return Ok(()),
                };
                self.replay_cfg.replay_drop_type = drop_type;
                self.replay_cfg.background_playback_drop = on;
                self.note(text);
                Ok(())
            }
            Op::PidDerivativeLimit(limit) => {
                self.change_pid_settings(|s| s.derivative_limit = limit.max(0.0));
                Ok(())
            }
            Op::PidIntegralLimit(factor) => {
                self.change_pid_settings(|s| s.integral_limit_factor = factor.clamp(0.0, 1.0));
                Ok(())
            }
            Op::PidIwp(on) => {
                self.change_pid_settings(|s| s.integral_windup_prevention = on);
                Ok(())
            }
            Op::AlarmSet(arg) => {
                self.run_alarm_set(&arg);
                Ok(())
            }
            Op::PidRs(arg) => {
                // Python ignores numbers on the Fuji (0) and Delta DTA (26) PIDs; labels still
                // load. Where Python echoes the command to its message line, so does this.
                let numbers_apply = !matches!(self.device_id, 0 | 26);
                if self.pid.pid_rs_command(&arg, numbers_apply).echoes() {
                    self.note(format!("Artisan Command: pidRS({arg})"));
                }
                Ok(())
            }
            Op::Tare(channel) => {
                // Python's setTare only acts on a valid channel while monitoring. The echo line
                // is not shown (PORTING_NOTES.md).
                if let Some(channel) = channel {
                    self.recorder.set_tare(channel);
                }
                Ok(())
            }
            Op::Unsupported(text) => Err(format!("{text} is not supported yet")),
            Op::Malformed(text) => Err(format!("Could not read {text}")),
        }
    }

    /// Starts an external program without waiting for it. Only runs if the user allowed programs.
    fn call_program(&mut self, command: &str) {
        let words = command::split_words(command);
        let Some((program, args)) = words.split_first() else {
            self.note("No program to call");
            return;
        };
        if !self.allow_programs {
            self.note(format!("Not calling {program}: allow external programs in the Device panel"));
            return;
        }
        let spawned = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                // Wait on a helper thread so the child is reaped without blocking the UI.
                thread::spawn(move || {
                    let _ = child.wait();
                });
                self.note(format!("Calling {program}"));
            }
            Err(e) => self.note(format!("Could not call {program}: {e}")),
        }
    }

    fn require_recording(&self) -> Result<(), String> {
        if self.recorder.is_recording() {
            Ok(())
        } else {
            Err("Start recording to record events".into())
        }
    }

    fn record_special(&mut self, etype: i64, value: f64, description: &str) -> Result<(), String> {
        self.require_recording()?;
        let index = self.log.len().checked_sub(1).ok_or("No samples yet")? as i64;
        self.specials.add_event(index, etype, description, value);
        Ok(())
    }

    /// ET and BT projections ahead of the last reading (`updateProjection`, linear mode, the
    /// Python default). `right` is the right edge in seconds from CHARGE. Curve times are on the
    /// absolute axis, as the foreground's `timex` is.
    pub fn projections(&self, right: f64) -> Projections {
        let et = Log::nan(&self.log.et);
        let bt = Log::nan(&self.log.bt);
        let delta_et = Log::nan(&self.log.delta_et);
        let delta_bt = Log::nan(&self.log.delta_bt);
        let samples = delta_samples(&self.log.t);
        projection::projections(&ProjectionInput {
            timex: &self.log.t,
            timeindex: self.recorder.timeindex(),
            ctemp1: &et,
            ctemp2: &bt,
            delta1: &delta_et,
            delta2: &delta_bt,
            xlim_right: right,
            projection_mode: 0,
            delta_bt_samples: samples,
            delta_et_samples: samples,
            sample_interval: self.recorder.settings().interval,
            bt_visible: true,
            et_visible: true,
        })
    }

    /// Runs background event playback for this frame (`playbackevent`). `want` is the user's
    /// Playback setting and `background` the loaded background. Playback runs only while recording,
    /// and only when a new sample has arrived since the last call. Events already passed when
    /// playback is switched on are marked as replayed, so they do not fire late.
    pub fn playback_tick(&mut self, want: bool, background: Option<&Background>) {
        // Python runs playbackdrop after each sample whether or not event playback is on.
        self.playback_drop_tick(background);
        let Some(bg) = background.filter(|_| want) else {
            self.replay.turn_off(&mut self.replay_cfg);
            self.replay_message = None;
            return;
        };
        if !self.recorder.is_recording() {
            self.replay_message = None;
            return;
        }
        if self.replay_cfg.playback_enabled && self.log.len() == self.replay_samples {
            return;
        }
        let snapshot = self.foreground_snapshot();
        let fg = snapshot.foreground();
        let Some(&now) = snapshot.timex.last() else {
            return;
        };
        self.replay.turn_on(bg, &fg, now, &mut self.replay_cfg);
        self.replay_samples = self.log.len();
        let actions = self.replay.playback(bg, &fg, now, &self.replay_cfg);
        for action in actions {
            self.apply_replay(bg, action);
        }
    }

    /// Marks the background's DROP when its replay is due (`playbackdrop`). Python calls it after
    /// each sample, and only while `backgroundPlaybackDROP` is on and a background is loaded. The
    /// DROP is marked as the DROP command marks it. Python's message: none, the DROP only.
    fn playback_drop_tick(&mut self, background: Option<&Background>) {
        let Some(bg) = background.filter(|_| self.replay_cfg.background_playback_drop) else {
            return;
        };
        if !self.recorder.is_recording() || self.log.len() == self.replay_drop_samples {
            return;
        }
        self.replay_drop_samples = self.log.len();
        let snapshot = self.foreground_snapshot();
        let fg = snapshot.foreground();
        let Some(&now) = snapshot.timex.last() else {
            return;
        };
        if self.replay.playback_drop(bg, &fg, now, &self.replay_cfg).is_some() {
            // Python's `autoDropIdx` (len - 2) is not reachable through the recorder, so the DROP
            // lands on the newest sample, as the DROP command puts it.
            if let Err(e) = self.run_op(Op::Mark(EventMark::Drop)) {
                self.note(e);
            }
        }
    }

    fn foreground_snapshot(&self) -> ForegroundSnapshot {
        let placed: Vec<&SpecialEvent> = self.specials.iter().filter(|e| e.index_into_timex >= 0).collect();
        ForegroundSnapshot {
            timex: self.log.t.clone(),
            timeindex: self.recorder.timeindex(),
            flagstart: self.recorder.is_recording(),
            events: placed.iter().map(|e| e.index_into_timex as usize).collect(),
            event_types: placed.iter().map(|e| e.etype).collect(),
            event_values: placed.iter().map(|e| e.value).collect(),
            et: Log::nan(&self.log.et),
            bt: Log::nan(&self.log.bt),
            tp_index: self.recorder.tp_index(),
        }
    }

    /// Sends a background event's Fuji command (`FujiPID.replay`). SETSV sets the setpoint. SETRS
    /// writes the ramp/soak segments and switches ramp/soak on; the Fuji worker plans and sends them.
    fn replay_fuji(&mut self, text: &str) {
        let Output::Device { outbox, takes: Takes::Sv } = &self.pid_output else { return };
        let outbox = Arc::clone(outbox);
        match pid::fuji_replay(text) {
            Some(pid::FujiReplay::SetSv(sv)) => {
                outbox.push(Write::Sv(sv));
                self.pid_sent_sv = Some(sv);
                self.report_device_errors();
            }
            Some(pid::FujiReplay::SetRs) => match artisan_serial_devices::fuji_rampsoak::parse(text) {
                Ok(command) => {
                    outbox.push(Write::RampSoak(command));
                    self.report_device_errors();
                }
                Err(e) => self.note(format!("Background SETRS is not valid: {e}")),
            },
            Some(pid::FujiReplay::Other) => {}
            None => self.note(format!("Could not read background command {text}")),
        }
    }

    /// Carries out one playback action. Beeps are not played; they say so.
    fn apply_replay(&mut self, bg: &Background, action: ReplayAction) {
        match action {
            ReplayAction::Beep => self.note("Background beep is not played"),
            ReplayAction::PidCommand { event } => {
                let text = bg.events.get(event).map_or(String::new(), |e| e.text.clone());
                self.replay_fuji(&text);
            }
            ReplayAction::Message { event, timed, .. } => {
                let text = bg.events.get(event).map_or("", |e| e.text.as_str());
                let label = if text.is_empty() { "Background event" } else { text };
                self.replay_message = Some(format!("{label} in {timed:.0} s"));
            }
            ReplayAction::ClearMessage => self.replay_message = None,
            ReplayAction::SetSlider { slider, value } => {
                if let Err(e) = self.replay_slider(slider, value as f64, true) {
                    self.note(e);
                }
            }
            ReplayAction::Ramp { slider, value } => {
                if let Err(e) = self.replay_slider(slider, value, false) {
                    self.note(e);
                }
            }
        }
    }

    /// Moves slider `index` to `value` for a background event. A move is recorded like a slider
    /// release. A ramp step only fires the slider's action, as Python's `fireslideraction_internal`.
    fn replay_slider(&mut self, index: usize, value: f64, record: bool) -> Result<(), String> {
        let slider = self
            .palette
            .sliders
            .get(index)
            .ok_or_else(|| format!("There is no slider {}", index + 1))?;
        let fired = slider.command_for(value).map_err(|e| e.to_string())?;
        if let Some(slot) = self.slider_values.get_mut(index) {
            *slot = value;
        }
        if record {
            return self.release_slider(index);
        }
        if let Some((action, command)) = fired {
            self.run_event_action(action, &command);
        }
        Ok(())
    }

    /// Whether any sample has been logged yet.
    pub fn has_samples(&self) -> bool {
        !self.log.is_empty()
    }

    /// Stores header edits made to the run's profile. Keys the recorder owns are ignored.
    pub fn set_metadata(&mut self, changes: &[(String, Value)]) {
        for (key, value) in changes {
            if !RECORDED_KEYS.contains(&key.as_str()) {
                self.metadata.insert(key.clone(), value.clone());
            }
        }
    }

    /// The title set by an edit, if any.
    pub fn metadata_title(&self) -> Option<String> {
        match self.metadata.get("title") {
            Some(Value::Str(s)) if !s.trim().is_empty() => Some(s.clone()),
            _ => None,
        }
    }

    /// Mark events and the special events for `.alog` output, as one profile.
    pub fn profile(&self) -> Profile {
        let mut profile = self.recorder.to_profile();
        if !self.extra_devices.devices.is_empty() {
            artisan_ui_devices::profile::write_profile(&self.extra_devices, &mut profile);
        }
        self.pid.save_profile(&mut profile);
        let mut fixed: Vec<String> = profile.data.keys().cloned().collect();
        let fields = EventProfile {
            events: self.specials.clone(),
            etype_names: self.etype_names.clone(),
            slider_units: self.palette.sliders.iter().map(|s| s.units.clone()).collect(),
        }
        .to_profile_fields();
        for (key, value) in fields {
            fixed.push(key.clone());
            profile.set(&key, value);
        }
        // saveProfile writes the alarm table in use, an empty one when there is none (main.py:17022)
        let alarms = self.alarms.as_ref().map(|e| e.alarms().to_profile());
        if let Value::Dict(entries) = alarms.unwrap_or_else(|| AlarmSet::default().to_profile()) {
            for (key, value) in entries {
                if let Value::Str(key) = key {
                    profile.set(&key, value);
                    fixed.push(key);
                }
            }
        }
        for (key, value) in &self.metadata {
            if !fixed.contains(key) && !RECORDED_KEYS.contains(&key.as_str()) {
                profile.set(key, value.clone());
            }
        }
        profile
    }

    /// The extra-device curves of the log, drawn as a loaded profile's are: the devices' labels,
    /// colours and curve flags with the logged channels, times shifted by `origin`.
    fn extra_view(&self, origin: f64) -> Vec<crate::extras::ExtraCurve> {
        let n = self.extra_devices.devices.len().min(self.log.extra1.len());
        if n == 0 {
            return Vec::new();
        }
        fn floats(v: &[f64]) -> Value {
            Value::List(v.iter().map(|&x| Value::Float(x)).collect())
        }
        let mut p = Profile::default();
        artisan_ui_devices::profile::write_profile(&self.extra_devices, &mut p);
        p.set("mode", Value::Str(self.mode_char().to_string()));
        p.set("extratimex", Value::List(vec![floats(&self.log.t); n]));
        p.set("extratemp1", Value::List(self.log.extra1[..n].iter().map(|v| floats(v)).collect()));
        p.set("extratemp2", Value::List(self.log.extra2[..n].iter().map(|v| floats(v)).collect()));
        crate::extras::extra_curves(&p, origin)
    }

    /// Writes the run as `.alog`. Errors if nothing has been sampled.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if self.log.is_empty() {
            return Err("Nothing recorded yet".into());
        }
        self.profile()
            .save_alog(path)
            .map_err(|e| format!("Could not save {}: {e}", path.display()))
    }

    /// The run as a chart view, or `None` before the first sample.
    pub fn view(&self, title: &str) -> Option<RoastView> {
        if self.log.is_empty() {
            return None;
        }
        let view = RoastView::from_live(
            title.to_owned(),
            self.mode_char(),
            &self.log.t,
            &Log::nan(&self.log.et),
            &Log::nan(&self.log.bt),
            Log::nan(&self.log.delta_bt),
            self.recorder.timeindex(),
        );
        let extras = self.extra_view(view.origin);
        Some(RoastView { extras, ..view }.with_special_events(self.specials.as_slice()))
    }

    /// Latest values for the readout strip. `unit` is the degree label for the mode.
    pub fn readout(&self) -> (Readout, &'static str) {
        let r: RecorderReadout = self.recorder.readout();
        let readout = Readout {
            et: r.et,
            bt: r.bt,
            ror: r.delta_bt,
            elapsed: r.elapsed_since_charge,
        };
        (readout, temp_unit(self.mode_char()))
    }

    /// Seconds left on the CHARGE timer while it counts down, `Some(0.0)` in the second it fires;
    /// `None` when the time since CHARGE is shown.
    pub fn charge_timer_remaining(&self) -> Option<f64> {
        self.recorder.charge_timer_remaining()
    }

    /// Changes the recorder settings in place.
    pub fn update_recorder_settings(&mut self, change: impl FnOnce(&mut RecorderSettings)) {
        let mut settings = self.recorder.settings().clone();
        change(&mut settings);
        self.recorder.set_settings(settings);
    }

    /// The extra-device LCDs the devices show (`extraLCDvisibility1/2`): each channel's label,
    /// with Python's `{0}`..`{4}` placeholders filled, and its latest logged value (`None` for a
    /// dropout or before the first sample).
    pub fn extra_lcds(&self) -> Vec<(String, Option<f64>)> {
        let etypes = &self.etype_names[..4];
        let mode = self.mode_char().to_string();
        let latest = |channels: &[Vec<f64>], k: usize| {
            channels.get(k).and_then(|v| v.last()).copied().filter(|v| *v != -1.0 && v.is_finite())
        };
        let mut out = Vec::new();
        for (k, device) in self.extra_devices.devices.iter().enumerate() {
            if device.lcd1 {
                out.push((crate::extras::device_name_subst(&device.name1, etypes, &mode), latest(&self.log.extra1, k)));
            }
            if device.lcd2 {
                out.push((crate::extras::device_name_subst(&device.name2, etypes, &mode), latest(&self.log.extra2, k)));
            }
        }
        out
    }
}

/// Playback settings for a run. Replay is by time, the Python default. Every custom event type
/// moves its slider and shows its aid message. Ramps are off.
fn replay_config(settings: &RecorderSettings) -> ReplayConfig {
    ReplayConfig {
        replay_type: 0,
        playback_enabled: false,
        playback: [true; 4],
        playback_ramp: [false; 4],
        playback_aid: [true; 4],
        reproduce: true,
        reproduce_beep: true,
        detect_time: DETECT_TIME_SECS,
        ramp_lookahead: 0.0,
        fuji_device: false,
        auto_charge: settings.auto_charge,
        sample_interval: settings.interval,
        replay_drop_type: 0,
        background_playback_drop: false,
    }
}

/// Owned copies of what playback reads, so that a [`Foreground`] can borrow them.
struct ForegroundSnapshot {
    timex: Vec<f64>,
    timeindex: [i64; 8],
    flagstart: bool,
    events: Vec<usize>,
    event_types: Vec<i64>,
    event_values: Vec<f64>,
    et: Vec<f64>,
    bt: Vec<f64>,
    tp_index: Option<usize>,
}

impl ForegroundSnapshot {
    fn foreground(&self) -> Foreground<'_> {
        Foreground {
            timex: &self.timex,
            timeindex: self.timeindex,
            flagstart: self.flagstart,
            specialevents: &self.events,
            specialeventstype: &self.event_types,
            specialeventsvalue: &self.event_values,
            temp1: &self.et,
            temp2: &self.bt,
            ctemp1: &self.et,
            ctemp2: &self.bt,
            tp_index: self.tp_index,
        }
    }
}

fn mark_event(mark: EventMark) -> RoastEvent {
    match mark {
        EventMark::Charge => RoastEvent::Charge,
        EventMark::Dry => RoastEvent::DryEnd,
        EventMark::FcStart => RoastEvent::FcStart,
        EventMark::FcEnd => RoastEvent::FcEnd,
        EventMark::ScStart => RoastEvent::ScStart,
        EventMark::ScEnd => RoastEvent::ScEnd,
        EventMark::Drop => RoastEvent::Drop,
        EventMark::Cool => RoastEvent::Cool,
    }
}

/// The text inside matching single or double quotes, as Python's `eval` reads a string literal
/// without escapes.
fn quoted(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\''));
    let inner = inner.or_else(|| text.strip_prefix('"').and_then(|t| t.strip_suffix('"')))?;
    (!inner.contains(['\'', '"', '\\'])).then_some(inner)
}

fn describe(e: DeviceError) -> String {
    e.to_string()
}

/// Loads an `.alrm` file.
pub fn alarms_from_text(text: &str) -> Result<AlarmSet, String> {
    AlarmSet::from_alrm_json(text).map_err(|e| e.to_string())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::control::is_marked;
    use artisan_background::playback::PLAYBACK_DROP_MIN_ROAST_TIME;
    use crate::background::ShownBackground;
    use crate::device::{Outbox, Takes, Write};
    use artisan_devices::clock::ManualClock;
    use artisan_devices::simulator::{SimulatorDevice, SimulatorProfile};
    use artisan_pyliteral::Value;
    use artisan_ui_pid::RampSoakRow;
    use artisan_events::{EventButton, EventSlider, SliderRange};
    use artisan_recorder::{RecorderSettings, TempMode};

    /// 600 s of profile: ET flat at 200, BT rising 0.2 per second from 50.
    fn profile() -> SimulatorProfile {
        SimulatorProfile {
            timex: (0..=600).map(|i| i as f64).collect(),
            temp1: vec![200.0; 601],
            temp2: (0..=600).map(|i| 50.0 + i as f64 * 0.2).collect(),
            extra_timex: Vec::new(),
            extra_temp1: Vec::new(),
            extra_temp2: Vec::new(),
        }
    }

    /// A session on a simulator and a manual clock. The clock moves only when a test moves it.
    pub(crate) fn session() -> (LiveSession, ManualClock) {
        let clock = ManualClock::new();
        let device = SimulatorDevice::new(&profile(), Box::new(clock.clone()), 1.0).unwrap();
        let recorder = Recorder::new(
            Box::new(device),
            Box::new(clock.clone()),
            RecorderSettings::new(TempMode::C, 1.0),
        );
        (LiveSession::new(recorder, Box::new(clock.clone()), Duration::from_secs(1)), clock)
    }

    #[test]
    fn the_charge_timer_counts_down_and_marks_charge() {
        let (mut s, clock) = session();
        s.update_recorder_settings(|r| {
            r.auto_charge = false;
            r.charge_timer = true;
            r.charge_timer_period = 3;
        });
        assert_eq!(s.charge_timer_remaining(), None);
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        assert_eq!(s.charge_timer_remaining(), Some(2.0));
        assert_eq!(s.recorder().timeindex()[0], -1);
        step(&mut s, &clock);
        step(&mut s, &clock);
        step(&mut s, &clock);
        assert!(s.recorder().timeindex()[0] > -1, "the timer set CHARGE");
        assert_eq!(s.charge_timer_remaining(), None);
    }

    #[test]
    fn the_saved_profile_carries_the_alarm_table() {
        let (mut s, _clock) = session();
        let empty = s.profile();
        assert_eq!(empty.data.get("alarmflag"), Some(&Value::List(Vec::new())));
        assert_eq!(empty.data.get("alarmsetlabel"), Some(&Value::Str(String::new())));
        let alrm = r#"{"alarmflags":[1],"alarmguards":[-1],"alarmtimes":[0],"alarmoffsets":[0],
            "alarmconds":[1],"alarmsources":[1],"alarmtemperatures":[150.0],"alarmactions":[0],
            "alarmbeep":[0],"alarmstrings":["turn down"]}"#;
        let mut set = alarms_from_text(alrm).unwrap();
        set.label = "Light".into();
        s.set_alarms(set.clone());
        let saved = s.profile();
        assert_eq!(saved.data.get("alarmsetlabel"), Some(&Value::Str("Light".into())));
        let back = AlarmSet::from_profile(&Value::Dict(
            saved.data.iter().map(|(k, v)| (Value::Str(k.clone()), v.clone())).collect(),
        ))
        .unwrap();
        assert_eq!(back, set);
    }

    #[test]
    fn alarmset_activates_a_stored_set_by_number_or_label() {
        let (mut s, _clock) = session();
        let mut sets = AlarmSets::default();
        let mut light = AlarmSet { label: "Light".into(), ..Default::default() };
        light.alarms.push(Default::default());
        sets.store(2, &light);
        let mut dark = AlarmSet { label: "Dark".into(), ..Default::default() };
        dark.alarms.extend([Default::default(), Default::default()]);
        sets.store(9, &dark);
        s.set_alarm_sets(sets);

        s.run_artisan_command("alarmset(2)");
        let active = s.take_activated_alarms().expect("set 2 activated");
        assert_eq!((active.label.as_str(), active.alarms.len()), ("Light", 1));
        assert_eq!(s.messages().last().map(String::as_str), Some("Artisan Command: alarmset(2)"));
        assert!(s.take_activated_alarms().is_none(), "taken once");

        // numbers are clamped to 0..9
        s.run_artisan_command("alarmset(42)");
        assert_eq!(s.take_activated_alarms().map(|a| a.label), Some("Dark".into()));
        s.run_artisan_command("alarmset('Light')");
        assert_eq!(s.take_activated_alarms().map(|a| a.label), Some("Light".into()));
        // unknown labels and bare words do nothing
        s.run_artisan_command("alarmset('Medium'); alarmset(Light)");
        assert!(s.take_activated_alarms().is_none());
    }

    #[test]
    fn quoted_reads_python_string_literals() {
        assert_eq!(quoted("'Light'"), Some("Light"));
        assert_eq!(quoted("\"Dark roast\""), Some("Dark roast"));
        assert_eq!(quoted("''"), Some(""));
        assert_eq!(quoted("Light"), None);
        assert_eq!(quoted("'mixed\""), None);
    }

    #[test]
    fn pid_rs_loads_a_stored_set_by_number_or_label() {
        let (mut s, _clock) = session();
        let mut settings = s.pid().settings().clone();
        settings.rs_sets[1].label = "Light".into();
        settings.rs_sets[1].rows[0].sv = 205.0;
        settings.rs_sets[2].label = "Dark".into();
        settings.rs_sets[2].rows[0].sv = 215.0;
        s.set_pid_settings(settings);
        s.set_device_id(1);
        s.run_artisan_command("pidRS(2)");
        assert_eq!(s.pid().settings().label, "Light");
        assert_eq!(s.pid().settings().rows[0].sv, 205.0);
        assert_eq!(s.messages().last().map(String::as_str), Some("Artisan Command: pidRS(2)"));
        s.run_artisan_command("pidRS('Dark')");
        assert_eq!(s.pid().settings().rows[0].sv, 215.0);
        // the Fuji PID (device 0) ignores numbers, not labels
        s.set_device_id(0);
        s.run_artisan_command("pidRS(2)");
        assert_eq!(s.pid().settings().label, "Dark");
        s.run_artisan_command("pidRS('Light')");
        assert_eq!(s.pid().settings().label, "Light");
    }

    #[test]
    fn virtual_extra_devices_are_recorded_drawn_and_saved() {
        let mut devices = artisan_ui_devices::ExtraDevices::default();
        devices.add();
        devices.devices[0].expr1 = "Y2+10".into();
        devices.devices[0].name1 = "BT+10".into();
        devices.devices[0].curve2 = false;
        let clock = ManualClock::new();
        let device = SimulatorDevice::new(&profile(), Box::new(clock.clone()), 1.0).unwrap();
        let mut settings = RecorderSettings::new(TempMode::C, 1.0);
        artisan_ui_devices::recorder::apply_to(&devices, &mut settings);
        let recorder = Recorder::new(Box::new(device), Box::new(clock.clone()), settings);
        let mut s = LiveSession::new(recorder, Box::new(clock.clone()), Duration::from_secs(1));
        s.set_extra_devices(devices);
        s.apply(Effect::StartRecording).unwrap();
        for _ in 0..3 {
            step(&mut s, &clock);
        }
        let view = s.view("run").unwrap();
        assert_eq!(view.extras.len(), 1, "the hidden second channel is left out");
        assert_eq!(view.extras[0].label, "BT+10");
        assert_eq!(view.extras[0].t, view.t);
        for (extra, bt) in view.extras[0].values.iter().zip(&view.bt) {
            assert!((extra - (bt + 10.0)).abs() < 1e-9, "{extra} vs {bt}");
        }
        let lcds = s.extra_lcds();
        assert_eq!(lcds.len(), 2, "both LCDs of the new device show");
        assert_eq!(lcds[0].0, "BT+10");
        assert!((lcds[0].1.unwrap() - (view.bt.last().unwrap() + 10.0)).abs() < 1e-9);
        assert_eq!(lcds[1], ("Extra 2".to_owned(), None), "no formula: a dropout");
        let saved = s.profile();
        let listed = |key: &str| saved.get(key).and_then(Value::as_seq).map(<[_]>::len);
        assert_eq!(listed("extradevices"), Some(1));
        assert_eq!(listed("extratemp1"), Some(1));
        assert_eq!(saved.get("extraname1").and_then(Value::as_seq).and_then(|v| v[0].as_str()), Some("BT+10"));
    }

    /// Advances the clock one second and polls once.
    pub(crate) fn step(s: &mut LiveSession, clock: &ManualClock) {
        clock.advance(Duration::from_secs(1));
        assert_eq!(s.poll(), Ok(true));
    }

    /// One sample, then the playback for it, as the app's frame does. `playback_on` is the
    /// Playback switch (events), which does not gate the DROP replay.
    fn step_with_playback(s: &mut LiveSession, clock: &ManualClock, bg: &Background, playback_on: bool) {
        step(s, clock);
        s.playback_tick(playback_on, Some(bg));
    }

    fn step_with_playback_none(s: &mut LiveSession, clock: &ManualClock) {
        step(s, clock);
        s.playback_tick(false, None);
    }

    /// Starts recording and marks CHARGE. The recorder needs two readings before it marks an event.
    pub(crate) fn start_with_charge(s: &mut LiveSession, clock: &ManualClock) {
        s.apply(Effect::StartRecording).unwrap();
        step(s, clock);
        step(s, clock);
        s.apply(Effect::Mark(RoastEvent::Charge)).unwrap();
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Charge));
    }

    /// A palette button with an action code and command text. Its event type is "no event".
    fn button(label: &str, action: i64, command: &str) -> EventButton {
        EventButton {
            event_type: 4,
            action,
            action_string: command.into(),
            label: label.into(),
            ..EventButton::default()
        }
    }

    /// A palette of one untyped button (records an event with no type) and the given buttons.
    fn palette_with(buttons: Vec<EventButton>, sliders: Vec<EventSlider>) -> Palette {
        Palette { buttons, sliders, ..Palette::default() }
    }

    /// An alarm set with one alarm per `(code, text)` pair, each firing once BT passes 60.
    fn alarm_set(actions: &[(i64, &str)]) -> AlarmSet {
        let n = actions.len();
        let codes: Vec<String> = actions.iter().map(|(c, _)| c.to_string()).collect();
        let texts: Vec<String> = actions.iter().map(|(_, t)| format!("{t:?}")).collect();
        let json = format!(
            r#"{{"alarmflags":[{}],"alarmguards":[{}],"alarmtimes":[{}],"alarmoffsets":[{}],
            "alarmconds":[{}],"alarmsources":[{}],"alarmtemperatures":[{}],"alarmactions":[{}],
            "alarmstrings":[{}],"alarmnegguards":[{}]}}"#,
            vec!["1"; n].join(","),
            vec!["-1"; n].join(","),
            vec!["0"; n].join(","),
            vec!["0"; n].join(","),
            vec!["1"; n].join(","),
            vec!["1"; n].join(","),
            vec!["60.0"; n].join(","),
            codes.join(","),
            texts.join(","),
            vec!["-1"; n].join(","),
        );
        alarms_from_text(&json).unwrap()
    }

    #[test]
    fn nothing_is_read_before_monitoring() {
        let (mut s, clock) = session();
        clock.advance(Duration::from_secs(5));
        assert_eq!(s.poll(), Ok(false));
        assert!(s.log.is_empty());
        assert!(s.view("x").is_none());
    }

    #[test]
    fn monitoring_samples_once_per_period() {
        let (mut s, clock) = session();
        s.apply(Effect::StartMonitoring).unwrap();
        assert_eq!(s.poll(), Ok(true), "first reading is due at once");
        clock.advance(Duration::from_millis(500));
        assert_eq!(s.poll(), Ok(false));
        clock.advance(Duration::from_millis(500));
        assert_eq!(s.poll(), Ok(true));
        assert_eq!(s.log.len(), 2);
        assert_eq!(s.log.bt[1], Some(50.0 + 1.0 * 0.2));
        assert!(!s.state().recording);
        assert!(s.view("x").is_some());
    }

    #[test]
    fn stop_monitoring_keeps_the_log_for_saving() {
        let (mut s, clock) = session();
        s.apply(Effect::StartMonitoring).unwrap();
        step(&mut s, &clock);
        s.apply(Effect::StopMonitoring).unwrap();
        assert!(!s.state().monitoring);
        assert_eq!(s.log.len(), 1);
    }

    #[test]
    fn recording_clears_the_monitor_run_and_marks_events() {
        let (mut s, clock) = session();
        s.apply(Effect::StartMonitoring).unwrap();
        step(&mut s, &clock);
        s.apply(Effect::StartRecording).unwrap();
        assert!(s.log.is_empty(), "START discards the monitoring run");
        for _ in 0..3 {
            step(&mut s, &clock);
        }
        s.apply(Effect::Mark(RoastEvent::Charge)).unwrap();
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Charge));
        for _ in 0..3 {
            step(&mut s, &clock);
        }
        s.apply(Effect::Mark(RoastEvent::DryEnd)).unwrap();
        let view = s.view("Roast").unwrap();
        let labels: Vec<&str> = view.events.iter().map(|e| e.label).collect();
        assert_eq!(labels, vec!["CHARGE", "DRY END"]);
        assert_eq!(view.title, "Roast");
        assert_eq!(view.unit, "\u{00b0}C");
    }

    #[test]
    fn readout_comes_from_the_recorder() {
        let (mut s, clock) = session();
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        step(&mut s, &clock);
        let (r, unit) = s.readout();
        assert_eq!(unit, "\u{00b0}C");
        assert_eq!(r.et, Some(200.0));
        assert!((r.bt.unwrap() - 50.4).abs() < 1e-9);
    }

    #[test]
    fn palette_button_records_a_special_event_only_while_recording() {
        let (mut s, clock) = session();
        s.set_palette(Palette {
            buttons: vec![EventButton {
                event_type: 0,
                value: 42.0,
                action: 0,
                label: "Air".into(),
                ..EventButton::default()
            }],
            ..Palette::default()
        });
        s.apply(Effect::StartMonitoring).unwrap();
        step(&mut s, &clock);
        assert!(s.press_button(0).is_err(), "not recording");
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        assert_eq!(s.specials.len(), 1);
        let ev = s.specials.get(0).unwrap();
        // Absolute buttons move slider 1 to the button's value, clamped to its 0..100 range,
        // and the event records that slider position.
        assert_eq!((ev.etype, ev.value, ev.description.as_str()), (0, 100.0, "Air"));
        assert_eq!(ev.index_into_timex, 0);
        assert!(s.press_button(3).is_err(), "no such button");
    }

    #[test]
    fn slider_release_records_its_value_and_profile_carries_the_events() {
        let (mut s, clock) = session();
        let slider = EventSlider { units: "%".into(), ..EventSlider::default() };
        s.set_palette(Palette { sliders: vec![slider], ..Palette::default() });
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        s.slider_values_mut()[0] = 30.0;
        s.release_slider(0).unwrap();
        let ev = s.specials.get(0).unwrap().clone();
        assert_eq!(ev.etype, 0);
        // Internal event encoding of position 30, as main.py recordsliderevent stores it.
        assert_eq!(ev.value, 4.0);
        assert_eq!(ev.description, "30%");

        let dir = std::env::temp_dir().join(format!("artisan-gui-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("run.alog");
        s.save(&path).unwrap();
        let back = Profile::load(&path).unwrap();
        assert!(back.get("specialevents").is_some());
        assert_eq!(back.timex().len(), s.log.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_refuses_an_empty_run() {
        let (s, _clock) = session();
        assert!(s.save(Path::new("/nonexistent/unused.alog")).is_err());
    }

    #[test]
    fn alarm_marks_an_event_once_when_bt_passes_the_limit() {
        let (mut s, clock) = session();
        // BT above 100 (condition 1, source 1 = BT), action 8 = DRY END, not yet fired.
        let alrm = r#"{"alarmflags":[1],"alarmguards":[-1],"alarmtimes":[0],"alarmoffsets":[0],
            "alarmconds":[1],"alarmsources":[1],"alarmtemperatures":[100.0],"alarmactions":[8],
            "alarmstrings":[""]}"#;
        s.set_alarms(alarms_from_text(alrm).unwrap());
        start_with_charge(&mut s, &clock);
        // BT reaches 100 at profile time 250 s, so step past it.
        for _ in 0..300 {
            step(&mut s, &clock);
        }
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::DryEnd), "DRY END was marked by the alarm");
        assert!(s.messages().iter().any(|m| m.starts_with("Alarm 1")));
        let count = s.messages().len();
        for _ in 0..20 {
            step(&mut s, &clock);
        }
        assert_eq!(s.messages().len(), count, "an alarm fires once per recording");
    }

    #[test]
    fn restarting_recording_rearms_alarms() {
        let (mut s, clock) = session();
        let alrm = r#"{"alarmflags":[1],"alarmguards":[-1],"alarmtimes":[0],"alarmoffsets":[0],
            "alarmconds":[1],"alarmsources":[1],"alarmtemperatures":[60.0],"alarmactions":[0],
            "alarmstrings":["hot#note"]}"#;
        s.set_alarms(alarms_from_text(alrm).unwrap());
        start_with_charge(&mut s, &clock);
        for _ in 0..60 {
            step(&mut s, &clock);
        }
        assert!(s.messages().iter().any(|m| m.ends_with("note")));
        s.apply(Effect::StopRecording).unwrap();
        s.apply(Effect::StartRecording).unwrap();
        assert!(s.messages().is_empty());
    }

    #[test]
    fn bad_palette_and_alarm_files_are_reported() {
        assert!(artisan_ui_events::palette_from_apal_text("not a palette", 0).is_err());
        assert!(alarms_from_text("{}").is_err());
    }

    #[test]
    fn artisan_command_button_runs_without_recording_an_event() {
        let (mut s, clock) = session();
        s.set_palette(palette_with(vec![button("Charge", 20, "button(CHARGE)")], vec![]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Charge));
        assert!(s.specials.is_empty(), "a no-event button records nothing");
        assert!(s.messages().is_empty());
    }

    #[test]
    fn artisan_command_button_starts_and_stops_the_recorder() {
        let (mut s, clock) = session();
        s.set_palette(palette_with(
            vec![button("Start", 20, "button(START)"), button("Off", 20, "button(OFF)")],
            vec![],
        ));
        s.apply(Effect::StartMonitoring).unwrap();
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        assert!(s.state().recording);
        s.press_button(1).unwrap();
        assert!(!s.state().monitoring);
        assert!(!s.state().recording);
    }

    #[test]
    fn artisan_command_marks_only_where_the_recorder_guard_allows() {
        let (mut s, clock) = session();
        s.set_palette(palette_with(vec![button("Drop", 20, "button(DROP)")], vec![]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        s.press_button(0).unwrap();
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Drop));
        s.run_artisan_command("button(DROP)");
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Drop), "a second DROP does not undo it");
    }

    #[test]
    fn unsupported_button_action_is_reported_and_the_event_still_records() {
        let (mut s, clock) = session();
        let mut serial = button("Serial", 1, "");
        serial.event_type = 0;
        serial.value = 42.0;
        s.set_palette(palette_with(vec![serial], vec![EventSlider::default()]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        assert_eq!(s.specials.len(), 1);
        assert_eq!(s.messages().last().map(String::as_str), Some("Serial Command is not supported yet"));
    }

    #[test]
    fn call_program_button_is_off_by_default() {
        let (mut s, clock) = session();
        s.set_palette(palette_with(vec![button("Run", 2, "true")], vec![]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        assert_eq!(
            s.messages().last().map(String::as_str),
            Some("Not calling true: allow external programs in the Device panel")
        );
    }

    #[test]
    fn call_program_reports_a_missing_program() {
        let (mut s, clock) = session();
        s.set_allow_programs(true);
        s.set_palette(palette_with(vec![button("Run", 2, "/nonexistent/artisan-test-program")], vec![]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        assert!(s.messages().last().is_some_and(|m| m.starts_with("Could not call /nonexistent")));
    }

    #[cfg(unix)]
    #[test]
    fn call_program_starts_the_program_when_allowed() {
        let (mut s, clock) = session();
        s.set_allow_programs(true);
        s.set_palette(palette_with(vec![button("Run", 2, "true")], vec![]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        assert_eq!(s.messages().last().map(String::as_str), Some("Calling true"));
    }

    #[test]
    fn slider_action_runs_its_artisan_command_on_release() {
        let (mut s, clock) = session();
        // Action index 16 is Artisan Command in the slider action list.
        let slider = EventSlider {
            action: 16,
            command: "button(DRY)".into(),
            units: "%".into(),
            ..EventSlider::default()
        };
        s.set_palette(palette_with(vec![], vec![slider]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        step(&mut s, &clock);
        s.slider_values_mut()[0] = 40.0;
        s.release_slider(0).unwrap();
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::DryEnd));
        assert_eq!(s.specials.len(), 1, "the release still records its own event");
    }

    #[test]
    fn alarm_event_buttons_press_by_index_and_skip_the_rest() {
        let (mut s, clock) = session();
        s.set_palette(palette_with(vec![button("Tick", 0, "")], vec![]));
        // Button 1 is valid, 9 is out of range (silently skipped), "x" is not a number (reported).
        s.set_alarms(alarm_set(&[(2, "1,9,x")]));
        start_with_charge(&mut s, &clock);
        s.palette.buttons[0].event_type = 9;
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        assert_eq!(s.specials.len(), 1, "only button 1 records");
        assert!(s.messages().iter().any(|m| m == "Alarm 1: button number is not a number"));
        assert!(!s.messages().iter().any(|m| m.contains("No button")));
    }

    #[test]
    fn alarm_slider_clamps_moves_and_records() {
        let (mut s, clock) = session();
        let slider = EventSlider {
            range: SliderRange { min: 10, max: 50, coarse: 0 },
            units: "%".into(),
            ..EventSlider::default()
        };
        s.set_palette(palette_with(vec![], vec![slider]));
        s.set_alarms(alarm_set(&[(3, "90")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        assert_eq!(s.slider_values_mut()[0], 50.0, "clamped to the slider maximum");
        assert_eq!(s.specials.len(), 1);
        let ev = s.specials.get(0).unwrap();
        // Python records (slidervalue + 10) / 10 for an alarm-moved slider: (50 + 10) / 10.
        assert_eq!((ev.etype, ev.value, ev.description.as_str()), (0, 6.0, "A1 (S1)"));
    }

    #[test]
    fn alarm_slider_without_a_slider_is_reported() {
        let (mut s, clock) = session();
        s.set_palette(palette_with(vec![], vec![]));
        s.set_alarms(alarm_set(&[(6, "20")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        assert!(s.specials.is_empty());
        assert!(s.messages().iter().any(|m| m == "Alarm 1: there is no slider 4"));
    }

    #[test]
    fn alarm_off_stops_monitoring_and_start_is_harmless() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(15, "")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..80 {
            clock.advance(Duration::from_secs(1));
            let _ = s.poll();
        }
        assert!(!s.state().monitoring, "OFF stops the monitor and the recording");
        assert!(!s.state().recording);
    }

    #[test]
    fn pid_and_ramp_soak_alarm_actions_run_on_the_controller() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(17, ""), (19, ""), (21, "abc"), (21, "55")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        let all = s.messages().join("\n");
        assert!(all.contains("Alarm 3: SV value is not a number"), "{all}");
        assert!(all.contains("SV mode: Ramp-Soak"), "{all}");
        assert!(all.contains("PID on"), "{all}");
        assert!(!all.contains("is not supported yet"), "{all}");
        assert_eq!(s.pid().manual_sv(), 55.0);
    }

    #[test]
    fn alarm_call_program_is_gated_like_button_programs() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(1, "true")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        assert!(s.messages().iter().any(|m| m.starts_with("Not calling true")));
    }

    #[test]
    fn alarm_canvas_colour_is_reported_and_reset_is_quiet() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(24, "#ff0000"), (25, "")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        let all = s.messages().join("\n");
        assert!(all.contains("Alarm 1: canvas colour #ff0000 is not shown"), "{all}");
        assert!(!all.contains("Alarm 2: canvas"), "{all}");
    }

    #[test]
    fn silent_alarms_fire_and_report_but_skip_their_actions() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(8, "")]));
        start_with_charge(&mut s, &clock);
        s.run_artisan_command("alarms(false)");
        assert!(s.silent_alarms());
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        assert!(!is_marked(s.recorder().timeindex(), RoastEvent::DryEnd), "DRY END action was skipped");
        assert!(s.messages().iter().any(|m| m.starts_with("Alarm 1:")));
        s.run_artisan_command("alarms(true)");
        assert!(!s.silent_alarms());
        assert!(s.messages().last().is_some_and(|m| m == "Alarms on"));
    }

    #[test]
    fn popup_alarm_queues_its_whole_text_for_the_web_clients() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(0, "Charge now#note")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        // processAlarm sends the whole alarm string, `#` parts included, to showAlarmPopup.
        assert_eq!(s.take_popups(), vec![("Charge now#note".to_owned(), 10)]);
        assert!(s.take_popups().is_empty(), "taken once");
    }

    #[test]
    fn silent_alarms_raise_no_popup() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(0, "Charge now")]));
        start_with_charge(&mut s, &clock);
        s.run_artisan_command("alarms(false)");
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        assert!(s.messages().iter().any(|m| m.starts_with("Alarm 1:")));
        assert!(s.take_popups().is_empty());
    }

    #[test]
    fn alarm_command_disarms_an_alarm() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(8, "")]));
        start_with_charge(&mut s, &clock);
        s.run_artisan_command("alarm(1,false)");
        for _ in 0..80 {
            step(&mut s, &clock);
        }
        assert!(!is_marked(s.recorder().timeindex(), RoastEvent::DryEnd), "a disarmed alarm does not fire");
        s.run_artisan_command("alarm(2,true)");
        assert!(s.messages().last().is_some_and(|m| m == "There is no alarm 2"));
    }

    #[test]
    fn unsupported_commands_are_reported_and_the_rest_still_run() {
        let (mut s, clock) = session();
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        step(&mut s, &clock);
        s.run_artisan_command("zoom(1); button(CHARGE)");
        let all = s.messages().join("\n");
        assert!(all.contains("zoom(1) is not supported yet"), "{all}");
        step(&mut s, &clock);
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Charge));
    }

    #[test]
    fn pid_limits_and_windup_prevention_are_kept_by_the_controller() {
        let (mut s, _clock) = session();
        s.run_artisan_command("pidDerivativeLimit(120); pidILF(0.25); pidIWP(false)");
        let p = s.pid().settings();
        assert_eq!(p.derivative_limit, 120.0);
        assert_eq!(p.integral_limit_factor, 0.25);
        assert!(!p.integral_windup_prevention);
        assert!(s.messages().is_empty(), "{:?}", s.messages());
        // A later settings change keeps them.
        s.run_artisan_command("pidSource(0)");
        let p = s.pid().settings();
        assert_eq!((p.derivative_limit, p.integral_limit_factor), (120.0, 0.25));
        assert!(!p.integral_windup_prevention);
    }

    #[test]
    fn pid_limits_are_clamped_as_python_does_and_iwp_reads_any_word() {
        let (mut s, _clock) = session();
        s.run_artisan_command("pidDerivativeLimit(-4); pidILF(3)");
        assert_eq!(s.pid().settings().derivative_limit, 0.0);
        assert_eq!(s.pid().settings().integral_limit_factor, 1.0);
        s.run_artisan_command("pidILF(-1)");
        assert_eq!(s.pid().settings().integral_limit_factor, 0.0);
        s.run_artisan_command("pidILF(1e400)");
        assert_eq!(s.pid().settings().integral_limit_factor, 1.0);
        s.run_artisan_command("pidIWP(no); pidIWP(yes)");
        assert!(s.pid().settings().integral_windup_prevention);
        s.run_artisan_command("pidIWP(maybe)");
        assert!(!s.pid().settings().integral_windup_prevention);
        assert!(s.messages().is_empty(), "{:?}", s.messages());
    }

    #[test]
    fn bad_pid_limit_and_tare_arguments_are_reported_and_change_nothing() {
        let (mut s, _clock) = session();
        s.run_artisan_command("pidDerivativeLimit(5.5); pidILF(x); pidILF(inf); tare(x)");
        let p = s.pid().settings();
        assert_eq!(p.derivative_limit, 500.0);
        assert_eq!(p.integral_limit_factor, 1.0);
        assert_eq!(
            s.messages(),
            [
                "Could not read pidDerivativeLimit(5.5)",
                "Could not read pidILF(x)",
                "Could not read pidILF(inf)",
                "Could not read tare(x)",
            ]
        );
    }

    #[test]
    fn playback_drop_mode_sets_the_replay_drop_settings_and_messages() {
        let (mut s, _clock) = session();
        s.run_artisan_command("playbackdropmode(2)");
        assert_eq!(s.replay_cfg.replay_drop_type, 1);
        assert!(s.replay_cfg.background_playback_drop);
        assert_eq!(s.messages().last().map(String::as_str), Some("playback DROP by BT"));
        s.run_artisan_command("playbackdropmode(1)");
        assert_eq!(s.replay_cfg.replay_drop_type, 0);
        assert!(s.replay_cfg.background_playback_drop);
        s.run_artisan_command("playbackdropmode(0)");
        assert!(!s.replay_cfg.background_playback_drop);
        assert_eq!(s.messages().last().map(String::as_str), Some("playback DROP off"));
        s.run_artisan_command("playbackdropmode(3)");
        assert_eq!(s.replay_cfg.replay_drop_type, 2);
        // Out of range does nothing and gives no message; a bad number is reported.
        let count = s.messages().len();
        s.run_artisan_command("playbackdropmode(7)");
        assert_eq!(s.messages().len(), count);
        assert_eq!(s.replay_cfg.replay_drop_type, 2);
        s.run_artisan_command("playbackdropmode(x)");
        assert!(s.messages().last().is_some_and(|m| m == "Could not read playbackdropmode(x)"));
    }

    #[test]
    fn tare_sets_the_channel_from_the_last_readings_while_recording() {
        let (mut s, clock) = session();
        start_with_charge(&mut s, &clock);
        for _ in 0..5 {
            step(&mut s, &clock);
        }
        let et = s.recorder().et_readings().to_vec();
        let bt = s.recorder().bt_readings().to_vec();
        assert!(et.len() >= 3, "{}", et.len());
        s.run_artisan_command("tare(1); tare(2)");
        assert_eq!(s.recorder().channel_tare()[0], median3(&et));
        assert_eq!(s.recorder().channel_tare()[1], median3(&bt));
        assert!(s.messages().is_empty(), "{:?}", s.messages());
        // No extra device 1: tare(3) changes nothing, and tare(0) is not ported, so it does nothing.
        s.run_artisan_command("tare(3); tare(0)");
        assert_eq!(s.recorder().channel_tare()[2], 0.0);
        assert_eq!(s.recorder().channel_tare()[0], median3(&et));
    }

    #[test]
    fn tare_resets_its_channel_when_monitoring_is_off() {
        let (mut s, clock) = session();
        start_with_charge(&mut s, &clock);
        s.run_artisan_command("tare(1)");
        assert_ne!(s.recorder().channel_tare()[0], 0.0);
        s.run_artisan_command("button(OFF)");
        s.run_artisan_command("tare(1)");
        assert_eq!(s.recorder().channel_tare()[0], 0.0);
    }

    /// The median of the last three values, as `setTare` takes it.
    fn median3(values: &[f64]) -> f64 {
        let mut v = values[values.len() - 3..].to_vec();
        v.sort_by(f64::total_cmp);
        v[1]
    }

    /// A session in Fahrenheit, for the `pidSVC` conversion.
    fn fahrenheit_session() -> (LiveSession, ManualClock) {
        let clock = ManualClock::new();
        let device = SimulatorDevice::new(&profile(), Box::new(clock.clone()), 1.0).unwrap();
        let recorder = Recorder::new(
            Box::new(device),
            Box::new(clock.clone()),
            RecorderSettings::new(TempMode::F, 1.0),
        );
        (LiveSession::new(recorder, Box::new(clock.clone()), Duration::from_secs(1)), clock)
    }

    #[test]
    fn button_sets_the_pid_sv_and_switches_it_on() {
        let (mut s, clock) = session();
        s.set_palette(palette_with(vec![button("Pid", 20, "pidSV(150);PIDon")], vec![]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        assert!(s.pid().is_on());
        assert_eq!(s.pid().manual_sv(), 150.0);
        assert!(!s.messages().iter().any(|m| m.contains("not supported")), "{:?}", s.messages());
    }

    #[test]
    fn pid_switches_set_the_underscore_result_like_python() {
        let (mut s, _clock) = session();
        s.apply(Effect::StartMonitoring).unwrap();
        s.run_artisan_command("message(_)");
        assert_eq!(s.messages().last().map(String::as_str), Some("0"), "no result yet");
        s.run_artisan_command("PIDtoggle; message(_)");
        assert!(s.pid().is_on());
        assert_eq!(s.messages().last().map(String::as_str), Some("1"));
        s.run_artisan_command("PIDtoggle; message(_)");
        assert!(!s.pid().is_on());
        assert_eq!(s.messages().last().map(String::as_str), Some("0"));
        s.run_artisan_command("PIDon");
        assert!(s.pid().is_on());
        s.run_artisan_command("PIDoff; message(_)");
        assert!(!s.pid().is_on());
        assert_eq!(s.messages().last().map(String::as_str), Some("0"));
    }

    #[test]
    fn pid_on_without_monitoring_leaves_the_underscore_result_alone() {
        let (mut s, _clock) = session();
        s.run_artisan_command("PIDon");
        assert!(s.pid().is_on(), "the PID switches on anyway, as Python does");
        s.run_artisan_command("message(_)");
        assert_eq!(s.messages().last().map(String::as_str), Some("0"));
    }

    #[test]
    fn sleep_holds_back_the_commands_after_it() {
        let (mut s, clock) = session();
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        s.run_artisan_command("sleep(2); message(later); button(CHARGE)");
        assert!(!is_marked(s.recorder().timeindex(), RoastEvent::Charge));
        assert!(!s.messages().iter().any(|m| m == "later"), "{:?}", s.messages());
        assert_eq!(s.wait(), Duration::from_secs(1), "the frame loop wakes when the sleep ends");
        step(&mut s, &clock);
        assert!(!s.messages().iter().any(|m| m == "later"), "one second of two");
        step(&mut s, &clock);
        assert!(s.messages().iter().any(|m| m == "later"), "{:?}", s.messages());
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Charge));
    }

    #[test]
    fn messages_popups_and_notifications_reach_the_message_line() {
        let (mut s, _clock) = session();
        s.run_artisan_command(r#"message("hi"); popup(Hi, 5); notify(Title, "Body"); popup(a, b)"#);
        let all = s.messages().to_vec();
        assert_eq!(all, vec!["hi", "Hi", "Title: Body", "Could not read popup(a, b)"]);
        assert_eq!(s.take_popups(), vec![("Hi".to_owned(), 5)], "popup also alerts the WebLCDs");
    }

    #[test]
    fn auto_charge_and_drop_switch_the_recorder_settings() {
        let (mut s, _clock) = session();
        s.run_artisan_command("autoCHARGE(no); autoDROP(yes)");
        assert!(!s.recorder().settings().auto_charge);
        assert!(s.recorder().settings().auto_drop);
        assert_eq!(s.messages(), ["autoCHARGE off", "autoDROP on"]);
    }

    #[test]
    fn pid_settings_commands_change_the_controller() {
        let (mut s, _clock) = session();
        s.run_artisan_command("p-i-d(2,0.5,1); pidSource(1); pidLookahead(3); pidWeights(0.7,0.2)");
        let settings = s.pid().settings();
        assert_eq!((settings.gains.kp, settings.gains.ki, settings.gains.kd), (2.0, 0.5, 1.0));
        assert_eq!(settings.source, 2);
        assert_eq!(settings.lookahead, 3);
        assert_eq!((settings.p_weight, settings.d_weight), (0.7, 0.2));
        assert!(s.messages().iter().any(|m| m == "PID Lookahead: 3"), "{:?}", s.messages());
    }

    #[test]
    fn pid_mode_and_sv_arithmetic() {
        let (mut s, _clock) = session();
        s.run_artisan_command("pidSV(100); adjustSV(-5.9); pidmode(1)");
        assert_eq!(s.pid().manual_sv(), 95.0, "adjustSV truncates like int()");
        assert_eq!(s.pid().mode(), SvMode::RampSoak);
        assert!(s.messages().iter().any(|m| m == "PID mode Ramp/Soak"), "{:?}", s.messages());
        s.run_artisan_command("pidmode(9); pidSV(-20)");
        assert_eq!(s.pid().mode(), SvMode::RampSoak, "other numbers do nothing");
        assert_eq!(s.pid().manual_sv(), 0.0, "a negative SV is clamped to 0");
    }

    #[test]
    fn pid_sv_celsius_converts_to_fahrenheit_sessions() {
        let (mut s, _clock) = fahrenheit_session();
        s.run_artisan_command("pidSVC(100)");
        assert_eq!(s.pid().manual_sv(), 212.0);
    }

    #[test]
    fn playback_commands_set_the_playback_request_and_flags() {
        let (mut s, _clock) = session();
        s.run_artisan_command("playbackmode(2); ramp(1,true); playback(3,no); replayLookahead(4)");
        assert_eq!(s.take_playback_request(), Some(true));
        assert_eq!(s.replay_cfg.replay_type, 1);
        assert!(s.replay_cfg.playback_ramp[0]);
        assert!(!s.replay_cfg.playback[2]);
        assert_eq!(s.replay_cfg.ramp_lookahead, 4.0);
        s.run_artisan_command("playbackmode(0)");
        assert_eq!(s.take_playback_request(), Some(false));
    }

    #[test]
    fn malformed_and_silent_commands_do_not_change_the_session() {
        let (mut s, _clock) = session();
        let before = s.pid().manual_sv();
        s.run_artisan_command("pidSV(x); button(2,true); zoom(1)");
        assert_eq!(s.messages(), ["Could not read pidSV(x)", "zoom(1) is not supported yet"]);
        assert_eq!(s.pid().manual_sv(), before);
    }

    #[test]
    fn live_view_carries_the_special_events() {
        let (mut s, clock) = session();
        s.set_palette(palette_with(vec![EventButton { event_type: 9, label: "Tick".into(), value: 7.0, ..button("Tick", 0, "") }], vec![]));
        s.apply(Effect::StartRecording).unwrap();
        step(&mut s, &clock);
        step(&mut s, &clock);
        s.press_button(0).unwrap();
        let view = s.view("Live").unwrap();
        assert_eq!(view.specials.len(), 1);
        assert_eq!(view.specials[0].description, "Tick");
        assert_eq!(view.specials[0].etype, NO_EVENT_TYPE);
        assert!(view.specials[0].bt.is_some());
    }

    /// A background of 601 samples (one per second) with one custom event of type `etype` at
    /// sample `at`. Its value is internal event value `value`.
    fn background_with_event(at: usize, etype: i64, value: f64) -> Background {
        let mut p = Profile::default();
        let floats = |v: Vec<f64>| Value::List(v.into_iter().map(Value::Float).collect());
        p.set("timex", floats((0..601).map(|i| i as f64).collect()));
        p.set("temp1", floats(vec![200.0; 601]));
        p.set("temp2", floats((0..601).map(|i| 50.0 + 0.2 * i as f64).collect()));
        let mut bg = Background::from_profile(&p, &artisan_background::BackgroundSettings::default()).unwrap();
        bg.events.push(artisan_background::BackgroundEvent { index: at, etype, value, text: "Dry".into() });
        bg
    }

    /// A background whose DROP is at `drop` (`timeindex[6]`). Its time axis is the sample index.
    fn background_with_drop(drop: usize) -> Background {
        let mut bg = background_with_event(20, 0, 0.0);
        bg.events.clear();
        bg.timeindex[6] = drop as i64;
        bg
    }

    #[test]
    fn playback_drop_marks_the_background_drop_once_four_minutes_have_passed() {
        // The background DROP (index 10) is already due at CHARGE, but the replay waits for 4 min.
        let bg = background_with_drop(10);
        let (mut s, clock) = session();
        s.run_artisan_command("playbackdropmode(1)");
        start_with_charge(&mut s, &clock);
        let charge = s.recorder().timeindex()[0] as usize;
        let mut marked_at = None;
        for _ in 0..400 {
            step_with_playback(&mut s, &clock, &bg, false);
            if is_marked(s.recorder().timeindex(), RoastEvent::Drop) {
                marked_at = Some(s.recorder().timeindex()[6] as usize);
                break;
            }
        }
        let drop = marked_at.expect("the background DROP is replayed");
        let timex = s.recorder().timex();
        assert!(timex.last().unwrap() - timex[charge] > PLAYBACK_DROP_MIN_ROAST_TIME, "DROP after 4 min");
        assert!(drop + 1 >= timex.len(), "DROP is on one of the newest samples");
        // Marked once: more samples do not move or undo it.
        for _ in 0..20 {
            step_with_playback(&mut s, &clock, &bg, false);
        }
        assert_eq!(s.recorder().timeindex()[6] as usize, drop);
    }

    #[test]
    fn playback_drop_by_time_waits_for_the_background_drop_time() {
        // The background DROP is at 300 s on its time axis; the roast is past 4 min by then.
        let bg = background_with_drop(300);
        let (mut s, clock) = session();
        s.run_artisan_command("playbackdropmode(1)");
        start_with_charge(&mut s, &clock);
        let mut before = None;
        for _ in 0..400 {
            if is_marked(s.recorder().timeindex(), RoastEvent::Drop) {
                break;
            }
            before = s.recorder().timex().last().copied();
            step_with_playback(&mut s, &clock, &bg, false);
        }
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Drop), "the DROP is replayed");
        let at = *s.recorder().timex().last().unwrap();
        assert!(at >= 300.0, "marked at {at}, before the DROP time");
        assert!(before.is_some_and(|b| b < 300.0), "marked on the first sample at the DROP time, not later");
    }

    #[test]
    fn playback_drop_does_nothing_when_off_without_a_background_or_with_a_drop_set() {
        let (mut s, clock) = session();
        // playbackdropmode(0) turns the replay off; event playback being on does not matter.
        s.run_artisan_command("playbackdropmode(0)");
        start_with_charge(&mut s, &clock);
        for _ in 0..400 {
            step_with_playback(&mut s, &clock, &background_with_drop(10), true);
        }
        assert!(!is_marked(s.recorder().timeindex(), RoastEvent::Drop), "playback DROP off");

        // On, but no background is loaded.
        s.run_artisan_command("playbackdropmode(1)");
        for _ in 0..400 {
            step_with_playback_none(&mut s, &clock);
        }
        assert!(!is_marked(s.recorder().timeindex(), RoastEvent::Drop), "no background");

        // A DROP the user already set is kept as it is.
        s.apply(Effect::Mark(RoastEvent::Drop)).unwrap();
        let set = s.recorder().timeindex()[6];
        for _ in 0..20 {
            step_with_playback(&mut s, &clock, &background_with_drop(10), false);
        }
        assert_eq!(s.recorder().timeindex()[6], set, "an existing DROP is not replaced");
    }

    #[test]
    fn playback_alarms_switch_the_app_toggle() {
        for (code, want) in [(22, true), (23, false)] {
            let (mut s, clock) = session();
            s.set_alarms(alarm_set(&[(code, "")]));
            start_with_charge(&mut s, &clock);
            let mut got = None;
            for _ in 0..60 {
                step(&mut s, &clock);
                got = got.or(s.take_playback_request());
            }
            assert_eq!(got, Some(want), "alarm action {code}");
            assert!(!s.messages().iter().any(|m| m.contains("not supported")), "{:?}", s.messages());
        }
    }

    #[test]
    fn background_setsv_goes_to_a_fuji_pid() {
        let outbox = Arc::new(Outbox::default());
        let (mut s, clock) = session();
        s.set_pid_output(Output::Device { outbox: Arc::clone(&outbox), takes: Takes::Sv });
        let mut bg = background_with_event(20, 0, 0.0);
        bg.events[0].text = "SETSV::230.5".into();
        start_with_charge(&mut s, &clock);
        s.playback_tick(true, Some(&bg));
        let mut writes = Vec::new();
        for _ in 0..60 {
            step(&mut s, &clock);
            s.playback_tick(true, Some(&bg));
            writes.extend(outbox.take_writes());
        }
        assert_eq!(writes, vec![Write::Sv(230.5)]);
    }

    #[test]
    fn background_setrs_goes_to_a_fuji_pid_as_a_ramp_soak_command() {
        let outbox = Arc::new(Outbox::default());
        let (mut s, clock) = session();
        s.set_pid_output(Output::Device { outbox: Arc::clone(&outbox), takes: Takes::Sv });
        let text = "SETRS::280.0::3::0::SETRS::300.0::4::1";
        let mut bg = background_with_event(20, 0, 0.0);
        bg.events[0].text = text.into();
        start_with_charge(&mut s, &clock);
        s.playback_tick(true, Some(&bg));
        let mut writes = Vec::new();
        for _ in 0..60 {
            step(&mut s, &clock);
            s.playback_tick(true, Some(&bg));
            writes.extend(outbox.take_writes());
        }
        let expected = artisan_serial_devices::fuji_rampsoak::parse(text).expect("parses");
        assert_eq!(writes, vec![Write::RampSoak(expected)]);
        assert!(!s.messages().iter().any(|m| m.contains("SETRS")), "{:?}", s.messages());
    }

    #[test]
    fn projections_run_ahead_of_the_live_curves_from_charge() {
        let (mut s, clock) = session();
        assert!(s.projections(100.0).bt.unwrap().tx.is_empty(), "nothing projected before CHARGE");
        start_with_charge(&mut s, &clock);
        for _ in 0..30 {
            step(&mut s, &clock);
        }
        let last = *s.log.t.last().unwrap();
        let charge = s.log.t[s.recorder().timeindex()[0] as usize];
        let projected = s.projections(last + 120.0 - charge);
        let bt = projected.bt.unwrap();
        assert!(!bt.tx.is_empty());
        assert_eq!(bt.tx[0], last);
        assert!((bt.tx.last().unwrap() - (last + 120.0)).abs() < 1e-9);
        // BT rises, so the projection rises from the last reading.
        assert!(bt.temp.last().unwrap() > bt.temp.first().unwrap());
    }

    #[test]
    fn playback_moves_the_slider_when_a_background_event_is_reached() {
        let (mut s, clock) = session();
        let slider = EventSlider { units: "%".into(), ..EventSlider::default() };
        s.set_palette(palette_with(vec![], vec![slider]));
        let bg = background_with_event(100, 0, artisan_units::events_external_to_internal_value(50));
        start_with_charge(&mut s, &clock);
        s.playback_tick(true, Some(&bg));
        for _ in 0..200 {
            if !s.specials.is_empty() {
                break;
            }
            step(&mut s, &clock);
            s.playback_tick(true, Some(&bg));
        }
        assert_eq!(s.specials.len(), 1, "the event is recorded once");
        let ev = s.specials.get(0).unwrap().clone();
        assert_eq!(ev.etype, 0);
        assert!(ev.description.ends_with('%'), "{}", ev.description);
        assert_eq!(s.slider_values_mut()[0], 50.0);
        assert!(s.replay_message().is_none(), "the aid message clears once the event has passed");
    }

    #[test]
    fn playback_shows_an_aid_message_before_the_event() {
        let (mut s, clock) = session();
        let slider = EventSlider { units: "%".into(), ..EventSlider::default() };
        s.set_palette(palette_with(vec![], vec![slider]));
        let bg = background_with_event(105, 0, artisan_units::events_external_to_internal_value(50));
        start_with_charge(&mut s, &clock);
        s.playback_tick(true, Some(&bg));
        for _ in 0..200 {
            if s.replay_message().is_some() {
                break;
            }
            step(&mut s, &clock);
            s.playback_tick(true, Some(&bg));
        }
        assert!(s.replay_message().is_some_and(|m| m.starts_with("Dry in ")), "{:?}", s.replay_message());
        assert!(s.specials.is_empty(), "the slider waits for the event time");
    }

    #[test]
    fn playback_is_off_until_switched_on_and_skips_events_already_passed() {
        let (mut s, clock) = session();
        let slider = EventSlider { units: "%".into(), ..EventSlider::default() };
        s.set_palette(palette_with(vec![], vec![slider]));
        let bg = background_with_event(100, 0, artisan_units::events_external_to_internal_value(50));
        start_with_charge(&mut s, &clock);
        for _ in 0..110 {
            step(&mut s, &clock);
            s.playback_tick(false, Some(&bg));
        }
        assert!(s.specials.is_empty(), "playback off: nothing moves");
        // Switched on after the event time: it is marked as replayed and does not fire late.
        s.playback_tick(true, Some(&bg));
        for _ in 0..20 {
            step(&mut s, &clock);
            s.playback_tick(true, Some(&bg));
        }
        assert!(s.specials.is_empty(), "an event already passed is not replayed");
    }

    /// A background of one sample per second from 0 to 600 with BT rising 0.2 degrees a second from
    /// 50, the same curve as the simulator's BT.
    fn background_bt() -> ShownBackground {
        let mut p = Profile::default();
        p.set("mode", Value::Str("C".into()));
        p.set("timex", Value::List((0..=600).map(|i| Value::Float(f64::from(i))).collect()));
        p.set("temp1", Value::List(vec![Value::Float(200.0); 601]));
        p.set("temp2", Value::List((0..=600).map(|i| Value::Float(50.0 + 0.2 * f64::from(i))).collect()));
        p.set(
            "timeindex",
            Value::List([-1_i64, 0, 0, 0, 0, 0, 0, 0].iter().map(|&i| Value::Int(i)).collect()),
        );
        ShownBackground::from_profile(&p, "background").unwrap()
    }

    /// A session whose PID reads `source` (1 BT, 2 ET) with a manual SV of `sv`.
    fn pid_session(source: u32, sv: f64) -> (LiveSession, ManualClock) {
        let (mut s, clock) = session();
        let mut settings = PidSettings::for_mode('C');
        settings.source = source;
        settings.manual_sv = sv;
        s.set_pid_settings(settings);
        (s, clock)
    }

    /// Advances the clock one second and polls once with the given background.
    fn step_with(s: &mut LiveSession, clock: &ManualClock, background: Option<&Background>) {
        clock.advance(Duration::from_secs(1));
        assert_eq!(s.poll_with(background), Ok(true));
    }

    #[test]
    fn the_pid_reads_the_source_it_is_set_to() {
        // SV 150. BT is near 50, far below it, so the duty is at its top. ET is 200, above it, so the
        // duty is at its bottom.
        for (source, duty) in [(1, 100.0), (2, 0.0)] {
            let (mut s, clock) = pid_session(source, 150.0);
            start_with_charge(&mut s, &clock);
            s.pid_mut().on();
            step_with(&mut s, &clock, None);
            assert_eq!(s.pid().duty(), Some(duty), "source {source}");
            assert_eq!(s.pid().sv(), 150.0);
            assert_eq!(s.sv_segments(0.0).len(), 1, "the setpoint is logged while the PID is on");
        }
    }

    #[test]
    fn the_logged_setpoint_is_absent_while_the_pid_is_off() {
        let (mut s, clock) = pid_session(1, 150.0);
        start_with_charge(&mut s, &clock);
        step(&mut s, &clock);
        assert!(s.sv_segments(0.0).is_empty());
        assert!(s.pid_status().is_none());
        s.pid_mut().on();
        step(&mut s, &clock);
        assert_eq!(s.pid_status().map(|(sv, _)| sv), Some(150.0));
    }

    #[test]
    fn background_mode_follows_the_background_bt_ahead_by_the_lookahead() {
        let bg = background_bt();
        let (mut s, clock) = session();
        let mut settings = PidSettings::for_mode('C');
        settings.source = 1;
        settings.lookahead = 10;
        s.set_pid_settings(settings);
        start_with_charge(&mut s, &clock);
        s.pid_mut().set_mode(SvMode::Background);
        s.pid_mut().on();
        for _ in 0..5 {
            step_with(&mut s, &clock, Some(bg.background()));
        }
        // The background is smoothed, so the check is against the follow function itself, at the
        // lookahead, and not a straight line.
        let now = s.log.t.last().copied().unwrap();
        let params = FollowParams {
            curve: FollowCurve::Bt,
            lookahead: 10.0,
            sv_min: 0.0,
            sv_max: 999.0,
            sv_value: 180.0,
            fg_timeindex: s.recorder().timeindex(),
        };
        let expected = follow_setpoint(bg.background(), now, &params, &mut SvSmoother::new(0)).unwrap();
        assert!((s.pid().sv() - expected).abs() < 1e-9, "sv {} expected {expected}", s.pid().sv());
        let unshifted = follow_setpoint(bg.background(), now, &FollowParams { lookahead: 0.0, ..params }, &mut SvSmoother::new(0));
        assert_ne!(unshifted, Some(s.pid().sv()), "the lookahead moves the setpoint");
    }

    #[test]
    fn background_mode_without_a_background_keeps_the_setpoint() {
        let (mut s, clock) = pid_session(1, 150.0);
        start_with_charge(&mut s, &clock);
        s.pid_mut().set_mode(SvMode::Background);
        s.pid_mut().on();
        step_with(&mut s, &clock, None);
        assert_eq!(s.pid().sv(), 150.0);
    }

    #[test]
    fn pid_and_ramp_soak_alarms_drive_the_controller() {
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(19, ""), (17, ""), (21, "140")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..60 {
            step(&mut s, &clock);
        }
        assert!(s.pid().is_on(), "PID ON alarm");
        assert_eq!(s.pid().mode(), SvMode::RampSoak, "RampSoak ON alarm");
        assert_eq!(s.pid().manual_sv(), 140.0, "SV alarm");
        assert!(!s.messages().iter().any(|m| m.contains("is not supported yet")), "{:?}", s.messages());
    }

    #[test]
    fn ramp_soak_alarms_also_switch_the_pid_like_python() {
        // canvas.py: RampSoak ON (17) = svMode 1 + pidOn(); RampSoak OFF (18) = svMode 0 + pidOff().
        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(17, "")]));
        start_with_charge(&mut s, &clock);
        for _ in 0..60 {
            step(&mut s, &clock);
        }
        assert!(s.pid().is_on(), "RampSoak ON alone switches the PID on");
        assert_eq!(s.pid().mode(), SvMode::RampSoak);

        let (mut s, clock) = session();
        s.set_alarms(alarm_set(&[(18, "")]));
        s.pid_mut().on();
        start_with_charge(&mut s, &clock);
        for _ in 0..60 {
            step(&mut s, &clock);
        }
        assert!(!s.pid().is_on(), "RampSoak OFF switches the PID off");
        assert_eq!(s.pid().mode(), SvMode::Manual);
    }

    #[test]
    fn pid_off_alarm_switches_the_pid_off_and_the_heater_to_zero() {
        let outbox = Arc::new(Outbox::default());
        let (mut s, clock) = pid_session(1, 150.0);
        s.set_pid_output(Output::Device { outbox: Arc::clone(&outbox), takes: Takes::Duty });
        s.set_alarms(alarm_set(&[(20, "")]));
        s.pid_mut().on();
        start_with_charge(&mut s, &clock);
        for _ in 0..60 {
            step(&mut s, &clock);
        }
        assert!(!s.pid().is_on(), "PID OFF alarm");
        let writes = outbox.take_writes();
        assert_eq!(writes.last(), Some(&Write::Duty(0.0)), "{writes:?}");
    }

    #[test]
    fn stopping_the_run_switches_the_pid_off_and_sends_zero_duty() {
        let outbox = Arc::new(Outbox::default());
        let (mut s, clock) = pid_session(1, 150.0);
        s.set_pid_output(Output::Device { outbox: Arc::clone(&outbox), takes: Takes::Duty });
        s.apply(Effect::StartMonitoring).unwrap();
        s.pid_mut().on();
        for _ in 0..3 {
            step(&mut s, &clock);
        }
        assert_eq!(outbox.take_writes().last(), Some(&Write::Duty(100.0)));
        s.apply(Effect::StopMonitoring).unwrap();
        assert!(!s.pid().is_on());
        assert_eq!(outbox.take_writes(), vec![Write::Duty(0.0)]);
    }

    #[test]
    fn a_device_without_pid_output_is_told_once() {
        let (mut s, clock) = pid_session(1, 150.0);
        s.set_pid_output(Output::Unsupported);
        start_with_charge(&mut s, &clock);
        s.pid_mut().on();
        for _ in 0..3 {
            step(&mut s, &clock);
        }
        let told = s.messages().iter().filter(|m| m.as_str() == pid::UNSUPPORTED).count();
        assert_eq!(told, 1, "{:?}", s.messages());
    }

    #[test]
    fn sv_writes_go_out_when_the_setpoint_changes_only() {
        let outbox = Arc::new(Outbox::default());
        let (mut s, clock) = pid_session(1, 150.0);
        s.set_pid_output(Output::Device { outbox: Arc::clone(&outbox), takes: Takes::Sv });
        s.apply(Effect::StartMonitoring).unwrap();
        s.pid_mut().on();
        step(&mut s, &clock);
        step(&mut s, &clock);
        assert_eq!(outbox.take_writes(), vec![Write::Sv(150.0)]);
        s.pid_mut().set_manual_sv(160.0);
        step(&mut s, &clock);
        assert_eq!(outbox.take_writes(), vec![Write::Sv(160.0)]);
    }

    #[test]
    fn ramp_soak_rows_raise_their_alarm_action_once_passed() {
        let (mut s, clock) = pid_session(1, 100.0);
        let mut settings = s.pid().settings().clone();
        settings.rows = vec![
            RampSoakRow { sv: 150.0, ramp: 0, soak: 2, action: 0, description: "first done".into(), ..RampSoakRow::default() },
            RampSoakRow { sv: 160.0, ramp: 0, soak: 2, action: 21, description: "175".into(), ..RampSoakRow::default() },
            RampSoakRow { sv: 170.0, ramp: 0, soak: 100, ..RampSoakRow::default() },
        ];
        s.set_pid_settings(settings);
        s.apply(Effect::StartMonitoring).unwrap();
        s.pid_mut().set_mode(SvMode::RampSoak);
        s.pid_mut().on();
        for _ in 0..8 {
            step(&mut s, &clock);
        }
        let popups = s.messages().iter().filter(|m| m.contains("first done")).count();
        assert_eq!(popups, 1, "row 1 popup once: {:?}", s.messages());
        assert_eq!(s.pid().manual_sv(), 175.0, "row 2 SV action ran");
    }

    #[test]
    fn the_run_keeps_the_pid_keys_for_its_profile() {
        let (mut s, _clock) = session();
        let mut settings = PidSettings::for_mode('C');
        settings.gains.kp = 7.5;
        settings.label = "Test".into();
        settings.rows = vec![RampSoakRow { sv: 120.0, ramp: 60, soak: 30, ..RampSoakRow::default() }];
        s.set_pid_settings(settings.clone());
        let profile = s.profile();
        let mut loaded = PidController::new(PidSettings::for_mode('C'));
        loaded.load_profile(&profile);
        assert_eq!(loaded.settings().gains, settings.gains);
        assert_eq!(loaded.settings().label, "Test");
        assert_eq!(loaded.settings().rows, settings.rows);
    }
}

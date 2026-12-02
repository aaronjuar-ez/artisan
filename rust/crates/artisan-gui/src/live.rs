//! A live roast: the recorder, the sample log the chart and alarms read, the palette buttons and
//! sliders, the special events they record, and the alarm engine.
//!
//! Nothing here touches egui. The app calls [`LiveSession::poll`] from the frame loop and
//! [`LiveSession::apply`] for the control buttons. Tests drive the same methods with a simulator
//! and a manual clock.

use std::path::Path;
use std::time::Duration;

use artisan_alarms::{AlarmAction, AlarmEngine, AlarmSet, EventMark, Tick};
use artisan_devices::clock::Clock;
use artisan_devices::{DeviceError, TransportError};
use artisan_events::button::ButtonKind;
use artisan_events::event::{DEFAULT_EVENT_TYPE_NAMES, EVENT_SLIDERS, NO_EVENT_TYPE};
use artisan_events::profile::EventProfile;
use artisan_events::{EventList, Palette};
use artisan_profile::{Profile, RoastEvent};
use artisan_recorder::{Readout as RecorderReadout, Recorder, TickOutput};

use crate::control::{Effect, State};
use crate::format::temp_unit;
use crate::model::{Readout, RoastView};
use crate::schedule::TickScheduler;

/// Alarm messages kept for the readout strip.
pub const MAX_ALARM_MESSAGES: usize = 5;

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
    palette: Palette,
    slider_values: Vec<f64>,
    specials: EventList,
    alarms: Option<AlarmEngine>,
    alarm_messages: Vec<String>,
}

impl LiveSession {
    /// `clock` times the reads; `period` is the time between readings.
    pub fn new(recorder: Recorder, clock: Box<dyn Clock>, period: Duration) -> Self {
        Self {
            recorder,
            clock,
            scheduler: TickScheduler::new(period),
            log: Log::default(),
            palette: Palette::default(),
            slider_values: Vec::new(),
            specials: EventList::new(),
            alarms: None,
            alarm_messages: Vec::new(),
        }
    }

    pub fn recorder(&self) -> &Recorder {
        &self.recorder
    }

    pub fn log(&self) -> &Log {
        &self.log
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn slider_values(&self) -> &[f64] {
        &self.slider_values
    }

    pub fn slider_values_mut(&mut self) -> &mut [f64] {
        &mut self.slider_values
    }

    pub fn specials(&self) -> &EventList {
        &self.specials
    }

    pub fn alarm_messages(&self) -> &[String] {
        &self.alarm_messages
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
        self.scheduler.wait(self.clock.now())
    }

    /// Replaces the palette. Sliders return to their minimum.
    pub fn set_palette(&mut self, palette: Palette) {
        self.slider_values = palette.sliders.iter().map(|s| s.range.min as f64).collect();
        self.palette = palette;
    }

    /// Replaces the alarm set. The engine starts untriggered.
    pub fn set_alarms(&mut self, set: AlarmSet) {
        self.alarms = Some(AlarmEngine::new(set));
        self.alarm_messages.clear();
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
            Effect::StopMonitoring => self.recorder.stop_monitoring().map(|_| ()),
            Effect::StartRecording if !state.recording => {
                self.log.clear();
                self.specials = EventList::new();
                self.scheduler.reset();
                if let Some(engine) = self.alarms.as_mut() {
                    engine.reset();
                }
                self.alarm_messages.clear();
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
    pub fn poll(&mut self) -> Result<bool, String> {
        if !self.recorder.is_monitoring() {
            return Ok(false);
        }
        if !self.scheduler.due(self.clock.now()) {
            return Ok(false);
        }
        match self.recorder.tick() {
            Ok(out) => {
                self.on_sample(&out);
                Ok(true)
            }
            Err(DeviceError::Transport(TransportError::Timeout)) => Ok(false),
            Err(e) => Err(describe(e)),
        }
    }

    fn on_sample(&mut self, out: &TickOutput) {
        self.log.push(out);
        if self.recorder.is_recording() {
            self.evaluate_alarms();
        }
    }

    /// Runs the alarm engine on the log and performs the `Mark` actions it returns.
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
            let text = fired.comment.unwrap_or(fired.text);
            self.push_message(format!("Alarm {}: {text}", fired.number));
            if let AlarmAction::Mark(mark) = fired.action {
                let now = self.recorder.timeindex();
                if mark.should_run(&now, self.log.len()) {
                    self.recorder.mark_event(mark_event(mark));
                }
            }
        }
        if let Some(e) = outcome.error {
            self.push_message(format!("Alarm check stopped: {e}"));
        }
    }

    fn push_message(&mut self, message: String) {
        self.alarm_messages.push(message);
        let excess = self.alarm_messages.len().saturating_sub(MAX_ALARM_MESSAGES);
        self.alarm_messages.drain(..excess);
    }

    /// Presses palette button `index`. Records a special event if the button asks for one.
    pub fn press_button(&mut self, index: usize) -> Result<(), String> {
        self.require_recording()?;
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
            .press(&self.palette.sliders, &last, None)
            .map_err(|e| format!("{}: {e}", button.label))?;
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
        Ok(())
    }

    /// Records the current value of slider `index` as a special event. Called when the slider is
    /// released, so a drag records one event.
    pub fn release_slider(&mut self, index: usize) -> Result<(), String> {
        self.require_recording()?;
        let slider = self
            .palette
            .sliders
            .get(index)
            .ok_or_else(|| format!("No slider {}", index + 1))?;
        let raw = self.slider_values.get(index).copied().unwrap_or(0.0);
        let value = slider.event_value(raw).map_err(|e| e.to_string())?;
        let label = if slider.units.is_empty() {
            format!("Slider {}", index + 1)
        } else {
            format!("Slider {} {}", index + 1, slider.units)
        };
        self.record_special(index as i64, value, &label)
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

    /// Mark events and the special events for `.alog` output, as one profile.
    pub fn profile(&self) -> Profile {
        let mut profile = self.recorder.to_profile();
        let fields = EventProfile {
            events: self.specials.clone(),
            etype_names: DEFAULT_EVENT_TYPE_NAMES.map(str::to_owned),
            slider_units: self.palette.sliders.iter().map(|s| s.units.clone()).collect(),
        }
        .to_profile_fields();
        for (key, value) in fields {
            profile.set(&key, value);
        }
        profile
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
        Some(RoastView::from_live(
            title.to_owned(),
            self.mode_char(),
            &self.log.t,
            &Log::nan(&self.log.et),
            &Log::nan(&self.log.bt),
            Log::nan(&self.log.delta_bt),
            self.recorder.timeindex(),
        ))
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

fn describe(e: DeviceError) -> String {
    e.to_string()
}

/// Loads the first palette of a `.apal` file. Other palettes in the file are ignored.
pub fn palette_from_apal(text: &str) -> Result<Palette, String> {
    let book = artisan_events::parse_apal(text).map_err(|e| e.to_string())?;
    book.palettes
        .into_iter()
        .next()
        .ok_or_else(|| "The palette file has no palettes".to_owned())
}

/// Loads an `.alrm` file.
pub fn alarms_from_text(text: &str) -> Result<AlarmSet, String> {
    AlarmSet::from_alrm_json(text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_devices::clock::ManualClock;
    use artisan_devices::simulator::{SimulatorDevice, SimulatorProfile};
    use artisan_events::{EventButton, EventSlider};
    use crate::control::is_marked;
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
    fn session() -> (LiveSession, ManualClock) {
        let clock = ManualClock::new();
        let device = SimulatorDevice::new(&profile(), Box::new(clock.clone()), 1.0).unwrap();
        let recorder = Recorder::new(
            Box::new(device),
            Box::new(clock.clone()),
            RecorderSettings::new(TempMode::C, 1.0),
        );
        (LiveSession::new(recorder, Box::new(clock.clone()), Duration::from_secs(1)), clock)
    }

    /// Advances the clock one second and polls once.
    fn step(s: &mut LiveSession, clock: &ManualClock) {
        clock.advance(Duration::from_secs(1));
        assert_eq!(s.poll(), Ok(true));
    }

    /// Starts recording and marks CHARGE. The recorder needs two readings before it marks an event.
    fn start_with_charge(s: &mut LiveSession, clock: &ManualClock) {
        s.apply(Effect::StartRecording).unwrap();
        step(s, clock);
        step(s, clock);
        s.apply(Effect::Mark(RoastEvent::Charge)).unwrap();
        assert!(is_marked(s.recorder().timeindex(), RoastEvent::Charge));
    }

    #[test]
    fn nothing_is_read_before_monitoring() {
        let (mut s, clock) = session();
        clock.advance(Duration::from_secs(5));
        assert_eq!(s.poll(), Ok(false));
        assert!(s.log().is_empty());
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
        assert_eq!(s.log().len(), 2);
        assert_eq!(s.log().bt[1], Some(50.0 + 1.0 * 0.2));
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
        assert_eq!(s.log().len(), 1);
    }

    #[test]
    fn recording_clears_the_monitor_run_and_marks_events() {
        let (mut s, clock) = session();
        s.apply(Effect::StartMonitoring).unwrap();
        step(&mut s, &clock);
        s.apply(Effect::StartRecording).unwrap();
        assert!(s.log().is_empty(), "START discards the monitoring run");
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
        assert_eq!(s.specials().len(), 1);
        let ev = s.specials().get(0).unwrap();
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
        let ev = s.specials().get(0).unwrap().clone();
        assert_eq!(ev.etype, 0);
        assert_eq!(ev.value, 30.0);
        assert_eq!(ev.description, "Slider 1 %");

        let dir = std::env::temp_dir().join(format!("artisan-gui-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("run.alog");
        s.save(&path).unwrap();
        let back = Profile::load(&path).unwrap();
        assert!(back.get("specialevents").is_some());
        assert_eq!(back.timex().len(), s.log().len());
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
        assert!(s.alarm_messages().iter().any(|m| m.starts_with("Alarm 1")));
        let count = s.alarm_messages().len();
        for _ in 0..20 {
            step(&mut s, &clock);
        }
        assert_eq!(s.alarm_messages().len(), count, "an alarm fires once per recording");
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
        assert!(s.alarm_messages().iter().any(|m| m.ends_with("note")));
        s.apply(Effect::StopRecording).unwrap();
        s.apply(Effect::StartRecording).unwrap();
        assert!(s.alarm_messages().is_empty());
    }

    #[test]
    fn bad_palette_and_alarm_files_are_reported() {
        assert!(palette_from_apal("not a palette").is_err());
        assert!(alarms_from_text("{}").is_err());
    }
}

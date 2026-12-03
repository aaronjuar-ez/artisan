//! The egui application: top bar with the roast controls, device panel, readout strip, chart,
//! palette strip and events column. Layout and drawing live here; the numbers come from
//! [`crate::model`] and the live session in [`crate::live`].

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use crate::autosave;
use crate::background::{BackgroundValues, ShownBackground, ALIGN_EVENTS, NUDGES};
use crate::chart::{self, ChartLayout};
use crate::control::{self, Control, Effect, State, EVENT_BUTTONS};
use crate::device::{self, needs_station, SPEEDS};
use crate::format::{self, reading};
use crate::live::{self, LiveSession};
use crate::marks;
use crate::message_log::{self, MessageLog};
use crate::model::{join_ranges, range, Readout, RoastView};
use crate::pid;
use crate::prefs::{self, Prefs, SourceKind};
use crate::screen::Screen;
use crate::stats;
use crate::theme::{self, BODY_SIZE, EVENT_LABEL_SIZE, READOUT_SIZE};
use crate::tools;
use crate::web_lcd::{self, WebLcdHost};
use artisan_alarms::AlarmSet;
use artisan_autosave::{plan_automatic_save, AutosaveEvent};
use artisan_background::projection::Curve;
use artisan_designer::DesignerOptions;
use artisan_devices::clock::SystemClock;
use artisan_events::event::EVENT_SLIDERS;
use artisan_events::Palette;
use artisan_profile::Profile;
use artisan_recorder::{MathFormula, Recorder, RecorderSettings, TempMode};
use artisan_ui_comparator::ComparatorView;
use artisan_ui_designer::DesignerView;
use artisan_ui_pid::{PidController, PidPanel, PidSettings};
use artisan_ui_transposer::{Outcome, TransposerView};
use artisan_ui_alarms::{AlarmDialogState, AlarmTableOutcome, AlarmTableView, SourceNames};
use artisan_ui_devices::{ExtraDevices, ExtraDevicesOutcome, ExtraDevicesView, LabelContext};
use artisan_ui_events::{EventsConfig, EventsEditorOutcome, EventsEditorState, EventsEditorView};
use artisan_ui_properties::{DialogContext, DialogResult, RoastPropertiesView};
use eframe::egui::{self, Align, Align2, Color32, Frame, FontFamily, FontId, Layout, Margin, RichText, Ui};
use egui_plot::{AxisHints, HPlacement, Line, LineStyle, PlotBounds, PlotPoint, PlotPoints, Points, Text, VLine};

/// Width of the events column.
const EVENTS_WIDTH: f32 = 240.0;
/// Top bar title when nothing is loaded.
const APP_TITLE: &str = "Artisan";
/// Top bar title while a live session is shown.
const LIVE_TITLE: &str = "Live roast";
/// Shown when no profile is loaded.
const EMPTY_HINT: &str = "Open a roast profile (.alog or .json)";
/// Second line of the empty state.
const EMPTY_HINT_LIVE: &str = "or press ON to monitor the simulator or a serial meter";
/// Shortest wait between frames while monitoring.
const MIN_REPAINT: Duration = Duration::from_millis(16);
/// Width of the label column in the device panel.
const LABEL_WIDTH: f32 = 96.0;
/// Height of the slider step band, as a fraction of the temperature span.
const STEP_BAND: f64 = 0.15;
/// How close, in screen pixels, the pointer must be to a special event marker for its hover text.
const HIT_RADIUS: f32 = 8.0;
/// Environment variable that starts the window on a screen other than the roast view. For
/// screenshots and checks; the app never saves the screen it was last on.
const SCREEN_ENV: &str = "ARTISAN_GUI_SCREEN";
/// Title of a profile made in the designer, shown until it is saved under a name.
const DESIGNED_NAME: &str = "Designed profile";
/// Environment variable that loads a background profile at startup. It is not remembered.
const BACKGROUND_ENV: &str = "ARTISAN_GUI_BACKGROUND";
/// How far past the last reading the live plot reaches when projections are shown, in seconds.
const PROJECTION_SPAN_SECS: f64 = 120.0;

pub struct ArtisanApp {
    /// A profile opened from a file. It takes precedence over the live run while shown.
    view: Option<RoastView>,
    /// The profile behind `view`, as the tools and Save use it. `None` when the live run is shown.
    profile: Option<Profile>,
    /// Where `profile` came from: the file name, or the designed-profile name.
    profile_name: String,
    /// The screen shown. Starts on the roast view on every launch.
    screen: Screen,
    properties: Option<RoastPropertiesView>,
    /// The profile the Properties screen opened on. An Apply is measured against it.
    properties_base: Option<Profile>,
    compare: Option<ComparatorView>,
    designer: Option<DesignerView>,
    transposer: Option<TransposerView>,
    /// The alarm table editor while its screen is open.
    alarm_table: Option<AlarmTableView>,
    /// The event buttons and sliders editor while its screen is open.
    events_editor: Option<EventsEditorView>,
    /// The extra devices table while its screen is open.
    extra_devices_view: Option<ExtraDevicesView>,
    /// The WebLCDs server, while it runs.
    weblcds: Option<WebLcdHost>,
    /// The PID screen's panel. Its settings are in the active controller (the live session's, else
    /// `idle_pid`), and they are kept in the preferences.
    pid_panel: PidPanel,
    /// The PID used before a run has a session. Once a session exists it is not used again.
    idle_pid: PidController,
    /// Bumped whenever the shown view changes, so the plot resets its bounds.
    generation: u64,
    show_events: bool,
    /// The phase bar under the chart and the statistics column, for an opened profile.
    show_stats: bool,
    show_path: bool,
    show_device: bool,
    /// Draw the slider step lines in a band under the RoR band.
    show_steps: bool,
    /// Port names from the last scan, offered as quiet buttons in the device panel.
    ports: Vec<String>,
    path_input: String,
    /// What the path field's Load reads: Artisan's own format or a foreign roast log.
    open_format: crate::importing::FileFormat,
    /// The last error or message, shown in the path bar.
    error: Option<String>,
    /// Seconds (relative to CHARGE) under the pointer on the previous frame.
    /// The readout strip is drawn before the chart, so it reads last frame's hover.
    hover: Option<f64>,
    prefs: Prefs,
    /// What was last written to the settings file.
    saved_prefs: Prefs,
    prefs_path: Option<PathBuf>,
    /// Whether monitoring was on at the last frame, to see OFF happen.
    was_monitoring: bool,
    /// The message history (Python `messagehist`).
    message_log: MessageLog,
    /// How many of the live session's messages are in the history.
    live_messages_logged: usize,
    /// The status line text last put in the history.
    logged_status: Option<String>,
    /// When Keep ON switches ON again after an OFF (canvas.py waits 300 ms).
    keep_on_at: Option<std::time::Instant>,
    palette: Option<Palette>,
    alarms: Option<AlarmSet>,
    live: Option<LiveSession>,
    /// The background profile drawn behind the roast, aligned to the foreground. Shared with the
    /// chart and readout for a frame, which is why it is reference counted.
    background: Option<Rc<ShownBackground>>,
    /// The path typed in the background row.
    background_input: String,
    /// Whether the background row is open.
    show_background: bool,
    /// Dotted projections of ET and BT ahead of the live readings.
    show_projection: bool,
    /// Background event playback while recording.
    playback_on: bool,
}

impl ArtisanApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        let prefs_path = prefs::default_path();
        let prefs = prefs_path.as_deref().map(Prefs::load).unwrap_or_default();
        theme::apply(&cc.egui_ctx, prefs.dark);
        let mut app = ArtisanApp {
            prefs: prefs.clone(),
            saved_prefs: prefs,
            prefs_path,
            ..ArtisanApp::empty()
        };
        app.idle_pid = PidController::new(app.prefs.pid.clone());
        app.load_palette();
        app.load_alarms();
        if app.prefs.weblcds_on {
            app.start_weblcds();
        }
        if let Some(path) = initial {
            app.load(&path);
        }
        app.load_startup_background();
        if let Some(screen) = std::env::var(SCREEN_ENV).ok().as_deref().and_then(Screen::parse) {
            app.open_screen(screen);
        }
        app
    }

    /// App state with nothing loaded and default preferences.
    fn empty() -> Self {
        ArtisanApp {
            view: None,
            profile: None,
            profile_name: String::new(),
            screen: Screen::Roast,
            properties: None,
            properties_base: None,
            compare: None,
            designer: None,
            transposer: None,
            alarm_table: None,
            events_editor: None,
            extra_devices_view: None,
            weblcds: None,
            pid_panel: PidPanel::default(),
            idle_pid: PidController::new(PidSettings::for_mode('C')),
            generation: 0,
            show_events: true,
            show_stats: false,
            show_path: false,
            show_device: false,
            show_steps: false,
            ports: Vec::new(),
            path_input: String::new(),
            open_format: crate::importing::FileFormat::Artisan,
            error: None,
            hover: None,
            prefs: Prefs::default(),
            saved_prefs: Prefs::default(),
            prefs_path: None,
            was_monitoring: false,
            message_log: MessageLog::default(),
            live_messages_logged: 0,
            logged_status: None,
            keep_on_at: None,
            palette: None,
            alarms: None,
            live: None,
            background: None,
            background_input: String::new(),
            show_background: false,
            show_projection: false,
            playback_on: false,
        }
    }

    fn load(&mut self, path: &Path) {
        self.open(crate::importing::FileFormat::Artisan, path);
    }

    /// Opens `path` as `format`. An imported log is shown like an opened profile; Python then
    /// clears the file name so saving does not overwrite the foreign file, and here saving
    /// always goes to the path typed in the field.
    fn open(&mut self, format: crate::importing::FileFormat, path: &Path) {
        match crate::importing::read(format, path) {
            Ok(profile) => {
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let pid_result = self.load_pid_settings(&profile);
                self.show_profile(profile, name);
                if let Err(e) = pid_result {
                    self.error = Some(e);
                }
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Rebuilds the view of the loaded profile, e.g. after the RoR formula changed.
    fn refresh_view(&mut self) {
        if let Some(profile) = self.profile.as_ref() {
            self.view = Some(RoastView::from_profile(profile, &self.profile_name, &self.prefs.delta_bt_function));
        }
    }

    /// Makes `profile` the one on screen. `name` titles it when the profile has no title.
    fn show_profile(&mut self, profile: Profile, name: &str) {
        self.view = Some(RoastView::from_profile(&profile, name, &self.prefs.delta_bt_function));
        self.profile = Some(profile);
        self.profile_name = name.to_owned();
        self.generation += 1;
        self.error = None;
        self.hover = None;
        self.show_path = false;
    }

    /// Loads the PID keys of an opened profile into the PID in use. A run in progress keeps its
    /// settings, so the profile's are refused then.
    fn load_pid_settings(&mut self, profile: &Profile) -> Result<(), String> {
        if self.live.as_ref().is_some_and(LiveSession::is_running) {
            return Err("The PID settings of this profile are not loaded during a run".into());
        }
        self.active_pid_mut().load_profile(profile);
        Ok(())
    }

    /// The PID in use: the live session's, else the idle one.
    fn active_pid(&self) -> &PidController {
        self.live.as_ref().map_or(&self.idle_pid, LiveSession::pid)
    }

    fn active_pid_mut(&mut self) -> &mut PidController {
        match self.live.as_mut() {
            Some(live) => live.pid_mut(),
            None => &mut self.idle_pid,
        }
    }

    /// The profile the tools work on: the one on screen if it was loaded, else the run once it
    /// has samples. The name labels it in the comparator.
    fn current_profile(&self) -> Option<(Profile, String)> {
        if let Some(profile) = &self.profile {
            return Some((profile.clone(), self.profile_name.clone()));
        }
        let live = self.live.as_ref().filter(|l| l.has_samples())?;
        Some((live.profile(), LIVE_TITLE.to_owned()))
    }

    /// Shows a screen. Whatever tool was open closes first. A tool that needs a profile leaves
    /// the roast view in place and says why when there is none; the designer falls back to default
    /// curves.
    fn open_screen(&mut self, screen: Screen) {
        self.error = None;
        self.close_tools();
        match screen {
            Screen::Roast => self.close_tools(),
            Screen::Properties => {
                let Some(profile) = self.current_profile().map(|(p, _)| p) else {
                    self.error = Some("Open or record a profile to edit its properties".into());
                    return;
                };
                match RoastPropertiesView::new(&profile, DialogContext::default()) {
                    Ok(view) => {
                        self.properties = Some(view);
                        self.properties_base = Some(profile);
                        self.screen = Screen::Properties;
                    }
                    Err(e) => self.error = Some(format!("Could not open properties: {e}")),
                }
            }
            Screen::Compare => {
                let mut view = ComparatorView::new(tools::compare_settings());
                if let Some((profile, name)) = self.current_profile() {
                    if let Err(e) = view.add_profile(&profile, &name) {
                        self.error = Some(format!("Could not compare {name}: {e}"));
                    }
                }
                self.compare = Some(view);
                self.screen = Screen::Compare;
            }
            Screen::Designer => match self.new_designer() {
                Ok(view) => {
                    self.designer = Some(view);
                    self.screen = Screen::Designer;
                }
                Err(e) => self.error = Some(format!("Could not open the designer: {e}")),
            },
            Screen::Transpose => {
                let Some(profile) = self.profile.clone() else {
                    self.error = Some("Open a profile to transpose it".into());
                    return;
                };
                let stamp = tools::transpose_stamp(chrono::Local::now());
                self.transposer = Some(TransposerView::new(profile, stamp));
                self.screen = Screen::Transpose;
            }
            Screen::Pid => {
                self.pid_panel = PidPanel::new(if self.prefs.fahrenheit { 'F' } else { 'C' });
                self.screen = Screen::Pid;
            }
            Screen::Alarms => {
                let mut set = self.alarms.clone().unwrap_or_default();
                set.label = self.prefs.alarm_label.clone();
                let state = AlarmDialogState {
                    set,
                    sets: self.prefs.alarm_sets.clone(),
                    alarms_file: self.prefs.alarms_path.trim().to_owned(),
                    ..AlarmDialogState::default()
                };
                self.alarm_table = Some(AlarmTableView::new(state, SourceNames::default()));
                self.screen = Screen::Alarms;
            }
            Screen::Events => {
                let state = EventsEditorState::new(self.palette.clone().unwrap_or_default(), self.prefs.buttons_per_row);
                let config = self.prefs.events_config.clone();
                let view = EventsEditorView::new(state, config.etype_names.clone())
                    .with_config(config)
                    .with_path(self.prefs.palette_path.trim());
                self.events_editor = Some(view);
                self.screen = Screen::Events;
            }
            Screen::Log => self.screen = Screen::Log,
            Screen::ExtraDevices => {
                let labels = LabelContext {
                    etypes: self.prefs.events_config.etype_names.clone(),
                    mode: if self.prefs.fahrenheit { "F" } else { "C" }.to_owned(),
                };
                self.extra_devices_view = Some(ExtraDevicesView::new(self.prefs.extra_devices.clone(), labels));
                self.screen = Screen::ExtraDevices;
            }
        }
    }

    /// The designer starts from the current profile when it has landmarks, else from the default.
    fn new_designer(&mut self) -> Result<DesignerView, String> {
        if let Some((profile, _)) = self.current_profile() {
            match DesignerView::from_profile(profile.clone(), 0, DesignerOptions::default()) {
                Ok(view) => return Ok(view),
                Err(e) => self.error = Some(format!("Starting from default curves: {e}")),
            }
        }
        let designer = tools::default_designer(self.prefs.fahrenheit)?;
        Ok(DesignerView::new(designer, Profile::default()))
    }

    /// Drops the tool screens and returns to the roast view.
    fn close_tools(&mut self) {
        self.screen = Screen::Roast;
        self.properties = None;
        self.properties_base = None;
        self.compare = None;
        self.designer = None;
        self.transposer = None;
        self.alarm_table = None;
        self.events_editor = None;
        self.extra_devices_view = None;
    }

    /// Ends Roast Properties. Cancel changes nothing; Apply replaces the loaded profile, or on a
    /// run in progress writes the edited header fields into the run's saved profile.
    fn finish_properties(&mut self, result: DialogResult) {
        let base = self.properties_base.take();
        self.close_tools();
        let DialogResult::Apply(updated) = result else {
            return;
        };
        if self.profile.is_some() {
            let name = self.profile_name.clone();
            self.show_profile(updated, &name);
        } else {
            match (self.live.as_mut(), base) {
                (Some(live), Some(base)) => live.set_metadata(&tools::changed_fields(&base, &updated)),
                _ => self.error = Some("Nothing to apply the properties to".into()),
            }
        }
    }

    /// Ends the designer: the made profile is loaded as the current profile, unsaved until Save.
    fn adopt_designed(&mut self, profile: Profile) {
        self.close_tools();
        self.show_profile(profile, DESIGNED_NAME);
    }

    /// Ends the transposer. Apply replaces the loaded profile with the transformed one; nothing is
    /// saved until Save. Apply with no target changes anything leaves the profile as it was.
    fn finish_transpose(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Applied(profile) => {
                let name = self.profile_name.clone();
                self.close_tools();
                self.show_profile(profile, &name);
            }
            Outcome::Unchanged => self.close_tools(),
        }
    }

    /// Ends the alarm editor. Apply makes the edited table the alarms in use, for the run in
    /// progress too, and remembers its file. Back leaves the alarms as they were.
    fn finish_alarms(&mut self, state: AlarmDialogState) {
        self.close_tools();
        if let Some(live) = self.live.as_mut() {
            live.set_alarms(state.set.clone());
            live.set_alarm_sets(state.sets.clone());
        }
        self.prefs.alarm_label = state.set.label.clone();
        self.prefs.alarm_sets = state.sets;
        self.alarms = Some(state.set);
        self.prefs.alarms_path = state.alarms_file;
        self.error = None;
    }

    /// Ends the events editor. Apply makes the edited buttons and sliders the palette in use, for
    /// the run in progress too (its sliders return to their minimum), and remembers the editor's
    /// file. Back leaves the palette as it was.
    /// The Config tab's values are kept in the preferences; the next ON uses the auto CHARGE and
    /// DROP switches and the event type names.
    fn finish_events(&mut self, state: EventsEditorState, path: String, config: EventsConfig) {
        self.close_tools();
        if let Some(live) = self.live.as_mut() {
            live.set_palette(state.palette.clone());
            // Python's Events dialog sets these flags at once; the CHARGE timer is read at START
            live.update_recorder_settings(|s| apply_events_config(&config, s));
        }
        self.prefs.events_config = config;
        self.palette = Some(state.palette);
        self.prefs.buttons_per_row = state.buttons_per_row;
        self.prefs.palette_path = path;
        self.error = None;
    }

    /// Ends the extra devices table. Apply stores the devices in the preferences; the next ON
    /// records them. A run in progress keeps the devices it started with.
    fn finish_extra_devices(&mut self, devices: ExtraDevices) {
        self.close_tools();
        self.prefs.extra_devices = devices;
        self.error = None;
    }

    /// Starts the WebLCDs server on the port in the preferences. A failure is reported and leaves
    /// it off.
    fn start_weblcds(&mut self) {
        match WebLcdHost::start(self.prefs.weblcds_port) {
            Ok(host) => {
                self.weblcds = Some(host);
                self.prefs.weblcds_on = true;
            }
            Err(e) => {
                self.error = Some(e);
                self.prefs.weblcds_on = false;
            }
        }
    }

    fn stop_weblcds(&mut self) {
        if let Some(host) = self.weblcds.take() {
            host.stop();
        }
        self.prefs.weblcds_on = false;
    }

    /// Builds a session from the current preferences, with the loaded palette and alarms.
    fn new_session(&self) -> Result<LiveSession, String> {
        let clock = SystemClock::new();
        let built = device::build(&self.prefs.source(), Box::new(clock.clone()))?;
        let mode = if self.prefs.fahrenheit { TempMode::F } else { TempMode::C };
        let mut settings = RecorderSettings::new(mode, built.interval);
        settings.et_function = MathFormula::new(self.prefs.et_function.clone());
        settings.bt_function = MathFormula::new(self.prefs.bt_function.clone());
        settings.delta_et_function = MathFormula::new(self.prefs.delta_et_function.clone());
        settings.delta_bt_function = MathFormula::new(self.prefs.delta_bt_function.clone());
        artisan_ui_devices::recorder::apply_to(&self.prefs.extra_devices, &mut settings);
        apply_events_config(&self.prefs.events_config, &mut settings);
        let mut recorder = Recorder::new(built.device, Box::new(clock.clone()), settings);
        recorder.restore_channel_tare(&self.prefs.channel_tare);
        let mut session = LiveSession::new(recorder, Box::new(clock), built.period);
        session.set_keep_on(self.prefs.keep_on);
        session.set_pid_settings(self.prefs.pid.clone());
        session.set_pid_output(built.output);
        session.set_palette(self.palette.clone().unwrap_or_default());
        session.set_allow_programs(self.prefs.allow_programs);
        session.set_extra_devices(self.prefs.extra_devices.clone());
        session.set_device_id(self.prefs.serial_id);
        session.set_etype_names(self.prefs.events_config.etype_names.clone());
        session.set_alarm_sets(self.prefs.alarm_sets.clone());
        if let Some(set) = self.alarms.clone() {
            session.set_alarms(set);
        }
        Ok(session)
    }

    /// Runs a control press. Starting a run builds a fresh session from the current device settings.
    fn dispatch(&mut self, control: Control) {
        let state = self.live.as_ref().map_or(State::default(), LiveSession::state);
        let Some(effect) = control::plan(control, state) else {
            return;
        };
        let starts = matches!(effect, Effect::StartMonitoring | Effect::StartRecording);
        let result = if starts && !state.monitoring {
            // A new run replaces the loaded profile on screen. A PID switched on before the run
            // starts stays on.
            self.view = None;
            self.profile = None;
            self.generation += 1;
            let pid_on = self.active_pid().is_on();
            match self.new_session() {
                Ok(mut session) => {
                    session.carry_pid(pid_on);
                    self.live_messages_logged = 0;
                    if let Some(host) = self.weblcds.as_ref() {
                        host.push(&web_lcd::reset_values());
                    }
                    self.live.insert(session).apply(effect)
                }
                Err(e) => Err(e),
            }
        } else {
            match self.live.as_mut() {
                Some(live) => live.apply(effect),
                None => Err("No device is running".into()),
            }
        };
        self.report(result);
    }

    fn report(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => self.error = None,
            Err(e) => self.error = Some(e),
        }
    }

    /// Autosaves at the moment monitoring stops (OFF), as Python does.
    fn check_autosave(&mut self) {
        let monitoring = self.live.as_ref().is_some_and(|live| live.state().monitoring);
        if let Some(live) = self.live.as_ref() {
            // keepON(...) commands change the flag inside the session; it is a saved setting.
            self.prefs.keep_on = live.keep_on();
        }
        if self.was_monitoring && !monitoring {
            if let Some(host) = self.weblcds.as_ref() {
                host.push(&web_lcd::off_values());
            }
            self.autosave_roast();
            // OffMonitorCloseDown: with Keep ON and more than 10 samples, ON again after 300 ms.
            if self.prefs.keep_on && self.live.as_ref().is_some_and(|l| l.sample_count() > 10) {
                self.keep_on_at = Some(std::time::Instant::now() + KEEP_ON_DELAY);
            }
        }
        self.was_monitoring = monitoring;
    }

    /// Writes the roast that just ended to the autosave folder. Needs autosave on, and CHARGE and DROP set.
    fn autosave_roast(&mut self) {
        let settings = autosave::settings(&self.prefs);
        if !settings.enabled {
            return;
        }
        let Some(profile) = self.live.as_ref().map(LiveSession::profile) else {
            return;
        };
        if !autosave::has_charge_and_drop(&profile) {
            return;
        }
        let state = autosave::state(&profile, autosave::now());
        let events = plan_automatic_save(&settings, &state, false, |dir| Path::new(dir).is_dir());
        for event in events {
            let AutosaveEvent::Alog { path } = event else {
                continue;
            };
            // The PID keys in use are written with the roast, as Save does.
            let mut saved = profile.clone();
            self.active_pid().save_profile(&mut saved);
            self.error = Some(match saved.save_alog(Path::new(&path)) {
                Ok(()) => format!("Autosaved {path}"),
                Err(e) => format!("Autosave failed for {path}: {e}"),
            });
        }
    }

    /// Reads any due sample and keeps the frame loop awake while monitoring.
    fn poll_live(&mut self, ctx: &egui::Context) {
        let background = self.background.as_deref().map(ShownBackground::background);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        live.set_allow_programs(self.prefs.allow_programs);
        let polled = live.poll_with(background);
        // Alarm popups go to the clients before the sample, as processAlarm runs before the LCD update.
        let popups = live.take_popups();
        if let Some(host) = self.weblcds.as_ref().filter(|_| self.prefs.weblcds_alerts) {
            for (text, timeout) in &popups {
                host.push(&web_lcd::alarm_popup_values(text, *timeout));
            }
        }
        match polled {
            Ok(true) => {
                if let Some(host) = self.weblcds.as_ref() {
                    host.push(&web_lcd::sample_values(&live.recorder().readout()));
                }
            }
            Ok(false) => {}
            Err(e) => self.error = Some(e),
        }
        if let Some(on) = live.take_playback_request() {
            self.playback_on = on;
        }
        live.playback_tick(self.playback_on, background);
        // an alarmset(n) command activated a stored set: it is the alarms in use from now on
        if let Some(set) = live.take_activated_alarms() {
            self.prefs.alarm_label = set.label.clone();
            self.alarms = Some(set);
        }
        // a tare(n) command changed a tare: keep it for the next run and the next start
        let tares = live.recorder().channel_tare();
        if tares != self.prefs.channel_tare.as_slice() {
            self.prefs.channel_tare = tares.to_vec();
        }
        if live.state().monitoring {
            ctx.request_repaint_after(live.wait().max(MIN_REPAINT));
        }
    }

    fn load_palette(&mut self) {
        let path = self.prefs.palette_path.trim().to_owned();
        if path.is_empty() {
            self.palette = None;
            return;
        }
        let loaded = std::fs::read_to_string(&path)
            .map_err(|e| format!("Could not read {path}: {e}"))
            .and_then(|text| artisan_ui_events::palette_from_apal_text(&text, 0));
        match loaded {
            Ok(EventsEditorState { palette, buttons_per_row }) => {
                // Python's setPalette takes the palette's row length too
                self.prefs.buttons_per_row = buttons_per_row;
                if let Some(live) = self.live.as_mut() {
                    live.set_palette(palette.clone());
                }
                self.palette = Some(palette);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Lists the serial ports the system reports, for the device panel.
    fn scan_ports(&mut self) {
        match artisan_devices::serial::available_ports() {
            Ok(ports) => self.ports = ports.into_iter().map(|p| p.name).collect(),
            Err(e) => self.error = Some(format!("Could not list ports: {e}")),
        }
    }

    fn load_alarms(&mut self) {
        let path = self.prefs.alarms_path.trim().to_owned();
        if path.is_empty() {
            self.alarms = None;
            if let Some(live) = self.live.as_mut() {
                live.clear_alarms();
            }
            return;
        }
        let loaded = std::fs::read_to_string(&path)
            .map_err(|e| format!("Could not read {path}: {e}"))
            .and_then(|text| live::alarms_from_text(&text));
        match loaded {
            Ok(set) => {
                if let Some(live) = self.live.as_mut() {
                    live.set_alarms(set.clone());
                }
                self.alarms = Some(set);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Writes the profile on screen as `.alog` to the path in the path field: the loaded or
    /// designed profile, else the recorded run.
    fn save(&mut self) {
        let path = self.path_input.trim().to_owned();
        let result = if path.is_empty() {
            Err("Type a path in the field above to save".to_owned())
        } else {
            match (&self.profile, self.live.as_ref()) {
                (Some(profile), _) => {
                    // The PID keys in use are written with the profile, as a run's are.
                    let mut saved = profile.clone();
                    self.active_pid().save_profile(&mut saved);
                    saved
                        .save_alog(Path::new(&path))
                        .map_err(|e| format!("Could not save {path}: {e}"))
                }
                (None, Some(live)) => live.save(Path::new(&path)),
                (None, None) => Err("Nothing recorded yet".to_owned()),
            }
        };
        match result {
            Ok(()) => self.error = Some(format!("Saved {path}")),
            Err(e) => self.error = Some(e),
        }
    }

    /// Loads the background named by `ARTISAN_GUI_BACKGROUND`, else the one remembered in the
    /// preferences. The environment variable is not remembered.
    fn load_startup_background(&mut self) {
        let path = std::env::var(BACKGROUND_ENV).unwrap_or_else(|_| self.prefs.background_path.clone());
        let path = path.trim().to_owned();
        if path.is_empty() {
            return;
        }
        self.background_input.clone_from(&path);
        self.load_background(Path::new(&path), false);
    }

    /// Loads a background profile. Remembers its path in the preferences when `remember` is set
    /// and the file loads. A failed load keeps the background already shown.
    fn load_background(&mut self, path: &Path, remember: bool) {
        match ShownBackground::load(path) {
            Ok(background) => {
                self.background = Some(Rc::new(background));
                if remember {
                    self.prefs.background_path = path.display().to_string();
                }
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Loads the path typed in the background row.
    fn load_background_input(&mut self) {
        let path = self.background_input.trim().to_owned();
        if path.is_empty() {
            self.error = Some("Type the path of a background profile".into());
            return;
        }
        self.load_background(Path::new(&path), true);
    }

    /// Removes the background and forgets its path.
    fn clear_background(&mut self) {
        self.background = None;
        self.background_input.clear();
        self.prefs.background_path.clear();
        self.error = None;
    }

    /// Aligns the background to the foreground: the loaded profile if one is open, else the live
    /// run. Re-aligns only when the foreground's CHARGE or the alignment choice changed.
    fn align_background(&mut self) {
        let Some(background) = self.background.as_mut() else {
            return;
        };
        let result = match (&self.profile, self.live.as_ref()) {
            (Some(profile), _) => Rc::make_mut(background).align_to(&profile.timex(), profile.timeindex(), false),
            (None, Some(live)) => {
                let recorder = live.recorder();
                Rc::make_mut(background).align_to(recorder.timex(), recorder.timeindex(), live.state().recording)
            }
            (None, None) => return,
        };
        if let Err(e) = result {
            self.error = Some(e);
        }
    }

    /// The background row: the path with Load and Clear, then the alignment and nudges once a
    /// background is loaded, then the live options.
    fn background_bar(&mut self, ui: &mut Ui) {
        let secondary = theme::palette(self.prefs.dark).secondary;
        if let Some(err) = &self.error {
            ui.label(RichText::new(err).color(secondary));
        }
        let loaded = self
            .background
            .as_deref()
            .map(|bg| (bg.align_event(), bg.nudges(), bg.name().to_owned()));
        let mut load = false;
        let mut clear = false;
        row(ui, "Background", secondary, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.background_input)
                    .hint_text("/path/to/profile.alog, .json or .csv")
                    .desired_width(field_width(ui, BUTTONS_2)),
            );
            load |= ui.button("Load").clicked();
            clear |= ui.add_enabled(loaded.is_some(), egui::Button::new("Clear")).clicked();
        });

        let mut align = None;
        let mut nudge = None;
        if let Some((current, (seconds, degrees), name)) = &loaded {
            let current = *current;
            row(ui, "Align", secondary, |ui| {
                for (event, label) in ALIGN_EVENTS {
                    if ui.add(egui::Button::new(label).selected(current == event)).clicked() {
                        align = Some(event);
                    }
                }
                ui.label(RichText::new(format!("{name}: moved {seconds:+} s, {degrees:+}\u{00b0}")).color(secondary));
            });
            row(ui, "Nudge", secondary, |ui| {
                for (label, direction, step) in NUDGES {
                    if ui.add(egui::Button::new(label)).clicked() {
                        nudge = Some((direction, step));
                    }
                }
            });
        }

        let mut toggle_projection = false;
        let mut toggle_playback = false;
        row(ui, "Live", secondary, |ui| {
            toggle_projection |= ui.add(egui::Button::new("Projection").selected(self.show_projection)).clicked();
            toggle_playback |= ui.add(egui::Button::new("Playback").selected(self.playback_on)).clicked();
            let hint = if loaded.is_some() {
                "dotted projections; background events play while recording"
            } else {
                "load a background to play its events"
            };
            ui.label(RichText::new(hint).color(secondary));
        });

        if load {
            self.load_background_input();
        }
        if clear {
            self.clear_background();
        }
        if let Some(event) = align {
            if let Some(background) = self.background.as_mut() {
                Rc::make_mut(background).choose_alignment(event);
            }
        }
        if let Some((direction, step)) = nudge {
            if let Some(background) = self.background.as_mut() {
                if let Err(e) = Rc::make_mut(background).nudge(direction, step) {
                    self.error = Some(e);
                }
            }
        }
        if toggle_projection {
            self.show_projection = !self.show_projection;
        }
        if toggle_playback {
            self.playback_on = !self.playback_on;
        }
    }

    /// Writes changed preferences to the settings file.
    fn persist_prefs(&mut self) {
        // The PID settings in use are the ones kept, whatever screen changed them.
        if self.prefs.pid != *self.active_pid().settings() {
            self.prefs.pid = self.active_pid().settings().clone();
        }
        if self.prefs == self.saved_prefs {
            return;
        }
        if let Some(path) = self.prefs_path.clone() {
            if let Err(e) = self.prefs.save(&path) {
                self.error = Some(e);
            }
        }
        self.saved_prefs = self.prefs.clone();
    }

    fn top_bar(&mut self, ui: &mut Ui, title: &str, state: State, timeindex: [i64; 8]) {
        ui.horizontal(|ui| {
            ui.label(title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new("Light/Dark")).clicked() {
                    self.prefs.dark = !self.prefs.dark;
                    theme::apply(ui.ctx(), self.prefs.dark);
                }
                if ui.add(egui::Button::new("Save")).clicked() {
                    self.save();
                }
                if ui.add(egui::Button::new("Device").selected(self.show_device)).clicked() {
                    self.show_device = !self.show_device;
                }
                if ui.add(egui::Button::new("Events").selected(self.show_events)).clicked() {
                    self.show_events = !self.show_events;
                }
                if ui.add(egui::Button::new("Stats").selected(self.show_stats)).clicked() {
                    self.show_stats = !self.show_stats;
                }
                if ui.add(egui::Button::new("Background").selected(self.show_background)).clicked() {
                    self.show_background = !self.show_background;
                }
                if ui.add(egui::Button::new("Open").selected(self.show_path)).clicked() {
                    self.show_path = !self.show_path;
                }
                // Right to left: added last sits leftmost, so the bar reads Properties, Compare, Designer.
                for screen in [Screen::Log, Screen::Designer, Screen::Transpose, Screen::Compare, Screen::Properties, Screen::Pid, Screen::Alarms, Screen::Events, Screen::ExtraDevices] {
                    if ui.add(egui::Button::new(screen.label()).frame(false)).clicked() {
                        self.open_screen(screen);
                    }
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            let monitor = Control::Monitor;
            if ui
                .add(egui::Button::new(control::monitor_label(state)).selected(control::selected(monitor, state)))
                .clicked()
            {
                self.dispatch(monitor);
            }
            let record = Control::Record;
            if ui
                .add(egui::Button::new(control::record_label(state)).selected(control::selected(record, state)))
                .clicked()
            {
                self.dispatch(record);
            }
            ui.add_space(8.0);
            for event in EVENT_BUTTONS {
                let control = Control::Event(event);
                let enabled = control::enabled(control, state);
                let active = control::is_marked(timeindex, event);
                let button = egui::Button::new(event.label()).selected(active);
                if ui.add_enabled(enabled, button).clicked() {
                    self.dispatch(control);
                }
            }
        });
    }

    fn path_bar(&mut self, ui: &mut Ui) {
        // The message comes first: after the full-width field it would be pushed off screen.
        if let Some(err) = &self.error {
            ui.label(RichText::new(err).color(theme::palette(self.prefs.dark).secondary));
        }
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("open_format")
                .selected_text(self.open_format.label())
                .width(FORMAT_MENU - 16.0)
                .show_ui(ui, |ui| {
                    for format in crate::importing::FileFormat::ALL {
                        ui.selectable_value(&mut self.open_format, format, format.label());
                    }
                });
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.path_input)
                    .hint_text(self.open_format.hint())
                    .desired_width(field_width(ui, BUTTON_1)),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let load = ui.button("Load").clicked() || enter;
            let typed = self.path_input.trim().to_owned();
            if load && !typed.is_empty() {
                self.open(self.open_format, Path::new(&typed));
            }
        });
    }

    /// A tool screen: a slim bar with Back, then the tool in place of the chart.
    fn tool_frame(&mut self, ui: &mut Ui) {
        let p = theme::palette(self.prefs.dark);
        let bar = Frame::NONE.fill(p.panel).inner_margin(Margin::symmetric(16, 8));
        let mut back = false;
        egui::Panel::top("tool_bar")
            .frame(bar)
            .show_separator_line(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    back = ui.add(egui::Button::new("Back").frame(false)).clicked();
                    ui.label(RichText::new(self.screen.label()).color(p.secondary));
                    if let Some(err) = &self.error {
                        ui.label(RichText::new(err).color(p.secondary));
                    }
                });
            });
        let mut finished = None;
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(p.canvas))
            .show(ui, |ui| finished = self.tool_body(ui));
        match finished {
            Some(Finished::Properties(result)) => self.finish_properties(result),
            Some(Finished::Designed(profile)) => self.adopt_designed(profile),
            Some(Finished::Transposed(outcome)) => self.finish_transpose(outcome),
            Some(Finished::Alarms(state)) => self.finish_alarms(state),
            Some(Finished::Events(state, path, config)) => self.finish_events(state, path, config),
            Some(Finished::ExtraDevices(devices)) => self.finish_extra_devices(devices),
            None if back => self.open_screen(Screen::Roast),
            None => {}
        }
    }

    /// Puts new messages in the history: the live session's message line and the status line.
    fn log_messages(&mut self) {
        let stamp = message_log::stamp_now();
        if let Some(live) = self.live.as_ref() {
            let messages = live.messages();
            for m in messages.iter().skip(self.live_messages_logged) {
                self.message_log.push(&stamp, m);
            }
            self.live_messages_logged = messages.len();
        }
        if self.error != self.logged_status {
            if let Some(status) = &self.error {
                self.message_log.push(&stamp, status);
            }
            self.logged_status = self.error.clone();
        }
    }

    /// Draws the open tool and reports what it finished this frame.
    fn tool_body(&mut self, ui: &mut Ui) -> Option<Finished> {
        match self.screen {
            Screen::Roast => None,
            Screen::Log => {
                let p = theme::palette(self.prefs.dark);
                Frame::NONE.inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
                    if self.message_log.is_empty() {
                        ui.label(RichText::new("No messages yet").color(p.secondary));
                    }
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        for (n, line) in self.message_log.numbered() {
                            ui.horizontal(|ui| {
                                ui.add_sized([40.0, 16.0], egui::Label::new(RichText::new(n.to_string()).color(p.secondary)));
                                ui.label(RichText::new(line).color(p.text));
                            });
                        }
                    });
                });
                None
            }
            Screen::Properties => {
                let view = self.properties.as_mut()?;
                view.ui(ui);
                view.take_result().map(Finished::Properties)
            }
            Screen::Compare => {
                if let Some(view) = self.compare.as_mut() {
                    view.ui(ui);
                }
                None
            }
            Screen::Designer => {
                let view = self.designer.as_mut()?;
                view.ui(ui);
                view.take_profile().map(Finished::Designed)
            }
            Screen::Transpose => {
                let view = self.transposer.as_mut()?;
                view.ui(ui);
                view.take_outcome().map(Finished::Transposed)
            }
            Screen::Alarms => {
                let dark = self.prefs.dark;
                let view = self.alarm_table.as_mut()?;
                let mut outcome = None;
                Frame::NONE
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| outcome = view.ui(ui, dark));
                match outcome? {
                    AlarmTableOutcome::Apply(state) => Some(Finished::Alarms(state)),
                    // Load and Save only change the editor's table and its file; Apply uses them.
                    AlarmTableOutcome::Loaded(_) | AlarmTableOutcome::Saved(_) | AlarmTableOutcome::Failed(_) => None,
                }
            }
            Screen::Events => {
                let dark = self.prefs.dark;
                let view = self.events_editor.as_mut()?;
                let mut outcome = None;
                Frame::NONE
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| outcome = view.ui(ui, dark));
                match outcome? {
                    EventsEditorOutcome::Apply(state) => {
                        Some(Finished::Events(state, view.path().trim().to_owned(), view.config().clone()))
                    }
                    // Load and Save only change the editor's palette and its file; Apply uses them.
                    EventsEditorOutcome::Loaded(_) | EventsEditorOutcome::Saved(_) | EventsEditorOutcome::Failed(_) => None,
                }
            }
            Screen::ExtraDevices => {
                let dark = self.prefs.dark;
                let view = self.extra_devices_view.as_mut()?;
                let mut outcome = None;
                Frame::NONE
                    .inner_margin(Margin::symmetric(16, 8))
                    .show(ui, |ui| outcome = view.ui(ui, dark));
                match outcome? {
                    ExtraDevicesOutcome::Apply(devices) => Some(Finished::ExtraDevices(devices)),
                }
            }
            Screen::Pid => {
                let ctl = match self.live.as_mut() {
                    Some(live) => live.pid_mut(),
                    None => &mut self.idle_pid,
                };
                let panel = &mut self.pid_panel;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        ui.vertical(|ui| panel.ui(ui, ctl));
                    });
                });
                None
            }
        }
    }

    /// The device panel: a hairline-separated list of rows with text buttons.
    fn device_bar(&mut self, ui: &mut Ui) {
        let secondary = theme::palette(self.prefs.dark).secondary;
        let mut load_palette = false;
        let mut load_alarms = false;
        let mut scan_ports = false;

        row(ui, "Source", secondary, |ui| {
            for (kind, label) in [(SourceKind::Simulator, "Simulator"), (SourceKind::Serial, "Serial meter")] {
                if ui.add(egui::Button::new(label).selected(self.prefs.source == kind)).clicked() {
                    self.prefs.source = kind;
                }
            }
        });
        match self.prefs.source {
            SourceKind::Simulator => {
                row(ui, "Profile", secondary, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.prefs.sim_profile)
                            .hint_text("/path/to/profile.alog")
                            .desired_width(f32::INFINITY),
                    );
                });
                row(ui, "Speed", secondary, |ui| {
                    for speed in SPEEDS {
                        let selected = self.prefs.sim_speed == speed;
                        if ui.add(egui::Button::new(format!("{speed:.0}x")).selected(selected)).clicked() {
                            self.prefs.sim_speed = speed;
                        }
                    }
                });
            }
            SourceKind::Serial => {
                row(ui, "Meter id", secondary, |ui| {
                    ui.add(egui::DragValue::new(&mut self.prefs.serial_id).range(0..=999));
                    let name = u16::try_from(self.prefs.serial_id)
                        .ok()
                        .and_then(artisan_devices::registry::device_name)
                        .unwrap_or("Unknown id");
                    ui.label(RichText::new(name).color(secondary));
                });
                if needs_station(u16::try_from(self.prefs.serial_id).unwrap_or(u16::MAX)) {
                    row(ui, "Station", secondary, |ui| {
                        ui.add(egui::DragValue::new(&mut self.prefs.serial_station).range(0..=255));
                        ui.label(RichText::new("unit number of the PID").color(secondary));
                    });
                }
                row(ui, "Port", secondary, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.prefs.serial_port)
                            .hint_text("/dev/ttyUSB0")
                            .desired_width(field_width(ui, BUTTON_1)),
                    );
                    scan_ports |= ui.button("Scan").clicked();
                });
                if !self.ports.is_empty() {
                    let ports = self.ports.clone();
                    row(ui, "Found", secondary, |ui| {
                        for name in ports {
                            if ui.add(egui::Button::new(name.as_str()).frame(false)).clicked() {
                                self.prefs.serial_port = name;
                            }
                        }
                    });
                }
            }
        }
        row(ui, "Units", secondary, |ui| {
            for (fahrenheit, label) in [(false, "\u{00b0}C"), (true, "\u{00b0}F")] {
                if ui.add(egui::Button::new(label).selected(self.prefs.fahrenheit == fahrenheit)).clicked() {
                    self.prefs.fahrenheit = fahrenheit;
                }
            }
            ui.label(RichText::new("applies at the next ON").color(secondary));
        });
        row(ui, "Palette", secondary, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.palette_path)
                    .hint_text("/path/to/palette.apal")
                    .desired_width(field_width(ui, BUTTON_1)),
            );
            load_palette |= ui.button("Load").clicked();
        });
        row(ui, "Alarms", secondary, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.alarms_path)
                    .hint_text("/path/to/alarms.alrm")
                    .desired_width(field_width(ui, BUTTON_1)),
            );
            load_alarms |= ui.button("Load").clicked();
        });
        row(ui, "Programs", secondary, |ui| {
            let on = self.prefs.allow_programs;
            if ui.add(egui::Button::new("Allow external programs").selected(on)).clicked() {
                self.prefs.allow_programs = !on;
            }
            ui.label(RichText::new("buttons and alarms may start them").color(secondary));
        });
        row(ui, "Autosave", secondary, |ui| {
            let on = self.prefs.autosave;
            if ui.add(egui::Button::new("Autosave roasts").selected(on)).clicked() {
                self.prefs.autosave = !on;
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.autosave_path)
                    .hint_text("/folder for autosaved .alog files")
                    .desired_width(field_width(ui, 0.0)),
            );
        });
        let delta_bt_before = self.prefs.delta_bt_function.clone();
        let formulas = [
            ("ET", "ETfunction", &mut self.prefs.et_function),
            ("BT", "BTfunction", &mut self.prefs.bt_function),
            ("ET RoR", "DeltaETfunction", &mut self.prefs.delta_et_function),
            ("BT RoR", "DeltaBTfunction", &mut self.prefs.delta_bt_function),
        ];
        for (label, key, text) in formulas {
            row(ui, label, secondary, |ui| {
                ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text(format!("{key}, e.g. x * 1.1"))
                        .font(egui::TextStyle::Monospace)
                        .desired_width(240.0),
                );
                ui.label(RichText::new(formula_note(text)).color(secondary));
            });
        }
        if self.prefs.delta_bt_function != delta_bt_before {
            self.refresh_view();
        }
        let mut toggle_weblcds = false;
        let port_before = self.prefs.weblcds_port;
        row(ui, "WebLCDs", secondary, |ui| {
            let on = self.weblcds.is_some();
            toggle_weblcds |= ui.add(egui::Button::new(if on { "On" } else { "Off" }).selected(on)).clicked();
            ui.add(egui::DragValue::new(&mut self.prefs.weblcds_port).range(1..=65535).prefix("port "));
            let status = match self.weblcds.as_ref().and_then(WebLcdHost::addr) {
                Some(addr) => format!("running on port {}", addr.port()),
                None => "page at /artisan".to_owned(),
            };
            ui.label(RichText::new(status).color(secondary));
            ui.add_enabled(on, egui::Checkbox::new(&mut self.prefs.weblcds_alerts, "Alarm popups"));
        });
        if toggle_weblcds {
            if self.weblcds.is_some() {
                self.stop_weblcds();
            } else {
                self.start_weblcds();
            }
        } else if self.prefs.weblcds_port != port_before && self.weblcds.is_some() {
            self.stop_weblcds();
            self.start_weblcds();
        }
        if scan_ports {
            self.scan_ports();
        }
        if load_palette {
            self.load_palette();
        }
        if load_alarms {
            self.load_alarms();
        }
    }

    /// The readout strip. `background` holds the background's ET and BT at the shown time, when a
    /// background is loaded; they appear as small grey numbers under the ET and BT readings.
    fn readout_strip(
        &self,
        ui: &mut Ui,
        r: Readout,
        unit: &str,
        alarm: Option<&str>,
        background: Option<BackgroundValues>,
        replay: Option<&str>,
    ) {
        let extras = self.live.as_ref().map(LiveSession::extra_lcds).unwrap_or_default();
        // Before CHARGE the CHARGE timer counts down in place of the time (updateLCDtime)
        let countdown = self.live.as_ref().and_then(LiveSession::charge_timer_remaining);
        let p = theme::palette(self.prefs.dark);
        let bg_text = |v: Option<f64>| format!("BG {}", reading(v, 1));
        let cells = [
            (format!("ET {unit}"), reading(r.et, 1), background.map(|b| bg_text(b.et))),
            (format!("BT {unit}"), reading(r.bt, 1), background.map(|b| bg_text(b.bt))),
            ("\u{0394}BT \u{00b0}/min".to_owned(), reading(r.ror, 1), None),
            match countdown {
                Some(left) => ("CHARGE in".to_owned(), format::format_mmss(left), None),
                None => (
                    "Time".to_owned(),
                    r.elapsed.map_or(format::EMPTY.to_owned(), format::format_mmss),
                    None,
                ),
            },
        ];
        let extra_cells = extras.iter().map(|(label, v)| (label.clone(), reading(*v, 1), None));
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 40.0;
                for (label, value, bg_line) in cells.into_iter().chain(extra_cells) {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(label).color(p.secondary));
                        ui.label(
                            RichText::new(value)
                                .font(FontId::new(READOUT_SIZE, FontFamily::Monospace))
                                .color(p.text),
                        );
                        if let Some(line) = bg_line {
                            ui.label(RichText::new(line).size(BODY_SIZE).color(p.secondary));
                        }
                    });
                }
            });
            if let Some(message) = replay {
                ui.label(RichText::new(message).color(p.text));
            }
            if let Some(message) = alarm {
                ui.label(RichText::new(message).color(p.secondary));
            }
        });
    }

    fn events_column(&mut self, ui: &mut Ui, view: &RoastView) {
        let p = theme::palette(self.prefs.dark);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Events").color(p.secondary));
            if ui.add(egui::Button::new("Slider steps").selected(self.show_steps)).clicked() {
                self.show_steps = !self.show_steps;
            }
        });
        ui.add_space(8.0);
        egui::Grid::new("events_grid")
            .num_columns(3)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                for ev in &view.events {
                    ui.label(RichText::new(ev.label).color(p.secondary));
                    ui.monospace(format::format_mmss(ev.t));
                    ui.monospace(format!("{} {}", reading(ev.bt, 1), view.unit));
                    ui.end_row();
                }
            });
    }

    /// The chart. With `follow`, the bounds track the data each frame so a live curve stays in view.
    fn chart(
        &mut self,
        ui: &mut Ui,
        view: &RoastView,
        follow: bool,
        background: Option<&ShownBackground>,
        sv_segments: &[Vec<[f64; 2]>],
    ) {
        let p = theme::palette(self.prefs.dark);
        let mark_tp = self.prefs.events_config.mark_tp;
        let xmin = view.t.first().copied().unwrap_or(0.0);
        let mut xmax = view.t.last().copied().unwrap_or(1.0).max(xmin + 1.0);
        // Projections run ahead of the last reading, so the live plot makes room for them.
        let projections = if follow && self.show_projection {
            xmax += PROJECTION_SPAN_SECS;
            self.live.as_ref().map(|live| live.projections(xmax))
        } else {
            None
        };
        let proj_et = projection_points(projections.as_ref().and_then(|pr| pr.et.as_ref()), view.origin);
        let proj_bt = projection_points(projections.as_ref().and_then(|pr| pr.bt.as_ref()), view.origin);
        let projected_temps = proj_et
            .iter()
            .chain(&proj_bt)
            .map(|pt| pt[1])
            .chain(sv_segments.iter().flatten().map(|pt| pt[1]));
        let temp_range = join_ranges(
            join_ranges(view.temp_range(), background.and_then(ShownBackground::temp_range)),
            range(projected_temps),
        );
        let ror_range = join_ranges(view.ror_range(), background.and_then(ShownBackground::ror_range));
        let layout = ChartLayout::new(temp_range, ror_range);
        let (ror_base, ymax) = layout.y_bounds();
        // The slider step band sits under the RoR band, and only takes room when shown.
        let step_height = if self.show_steps {
            (layout.temp_hi - layout.temp_lo) * STEP_BAND
        } else {
            0.0
        };
        let step_bottom = ror_base - layout.gap - step_height;
        let ymin = if self.show_steps { step_bottom } else { ror_base };
        // The background's curves on this roast's axis, drawn first so the roast sits on top.
        let background_lines = background.map(|bg| {
            let s = bg.series(view.origin);
            (
                chart::series_segments(&s.t, &s.et, |y| y),
                chart::series_segments(&s.t, &s.bt, |y| y),
                chart::series_segments(&s.t, &s.ror, |r| layout.ror_to_y(r)),
                bg.event_times(view.origin),
            )
        });

        // Extra-device channels: thin lines in their stored colours, labelled at their last point.
        let extra_lines: Vec<_> = view
            .extras
            .iter()
            .map(|c| {
                let segments = if c.on_delta {
                    chart::series_segments(&c.t, &c.values, |r| layout.ror_to_y(r))
                } else {
                    chart::series_segments(&c.t, &c.values, |y| y)
                };
                (c.label.as_str(), segments, crate::extras::curve_color(&c.color, p.canvas, p.text))
            })
            .filter(|(_, segments, _)| !segments.is_empty())
            .collect();
        let et = chart::series_segments(&view.t, &view.et, |y| y);
        let bt = chart::series_segments(&view.t, &view.bt, |y| y);
        let ror = chart::series_segments(&view.t, &view.ror, |r| layout.ror_to_y(r));
        let marks = layout.y_marks();
        let x_marks = chart::time_marks(xmin, xmax, 12);
        // Stack event labels that would overlap: one label is ~70 px wide, so
        // keep labels at least ~8% of the visible time span apart per row.
        let event_times: Vec<f64> = view.events.iter().map(|e| e.t).collect();
        let label_rows = chart::label_rows(&event_times, (xmax - xmin) * 0.08);
        let label_step = (ymax - ymin) * 0.035;

        let steps: Vec<(usize, Vec<[f64; 2]>)> = if self.show_steps {
            (0..EVENT_SLIDERS)
                .map(|k| {
                    let path = marks::step_path(&view.slider_samples(k), xmax, |v| {
                        marks::step_y(v, step_bottom, step_height)
                    });
                    (k, path)
                })
                .filter(|(_, path)| !path.is_empty())
                .collect()
        } else {
            Vec::new()
        };
        // Special events sit on the BT curve, one series per marker shape. `hits` pairs each
        // marker with its hover text.
        let mut series: Vec<Vec<[f64; 2]>> = vec![Vec::new(); marks::MARKER_SLOTS];
        let mut hits: Vec<(String, [f64; 2])> = Vec::new();
        for special in &view.specials {
            let Some(bt) = special.bt else { continue };
            let at = [special.t, bt];
            series[marks::marker_slot(special.etype)].push(at);
            let time = format::format_mmss(special.t);
            let text = if special.description.is_empty() {
                time
            } else {
                format!("{} at {time}", special.description)
            };
            hits.push((text, at));
        }

        let plot = egui_plot::Plot::new(("roast", self.generation))
            .show_background(false)
            .show_grid(true)
            .grid_color(p.hairline)
            .show_x(false)
            .show_y(false)
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_double_click_reset(false)
            .auto_bounds(false)
            .default_x_bounds(xmin, xmax)
            .default_y_bounds(ymin, ymax)
            .custom_x_axes(vec![AxisHints::new_x()
                .formatter(|m, _| format::format_mmss(m.value))
                .tick_label_color(p.secondary)])
            .custom_y_axes(vec![
                AxisHints::new_y()
                    .placement(HPlacement::Left)
                    .tick_label_color(p.secondary)
                    .formatter(move |m, _| {
                        if layout.in_temp_zone(m.value) {
                            format!("{:.0}", m.value)
                        } else {
                            String::new()
                        }
                    }),
                AxisHints::new_y()
                    .placement(HPlacement::Right)
                    .tick_label_color(p.secondary)
                    .formatter(move |m, _| {
                        if layout.in_ror_zone(m.value) {
                            format!("{:.0}", layout.y_to_ror(m.value))
                        } else {
                            String::new()
                        }
                    }),
            ])
            .x_grid_spacer(move |_| {
                x_marks
                    .iter()
                    .map(|&(value, step_size)| egui_plot::GridMark { value, step_size })
                    .collect()
            })
            .y_grid_spacer(move |_| {
                marks
                    .iter()
                    .map(|&(value, step_size)| egui_plot::GridMark { value, step_size })
                    .collect()
            });

        let response = plot.show(ui, |plot_ui| {
            if follow {
                plot_ui.set_plot_bounds(PlotBounds::from_min_max([xmin, ymin], [xmax, ymax]));
            }
            if let Some((et_segs, bt_segs, ror_segs, events)) = &background_lines {
                let hairline = theme::tint(p.secondary, p.canvas, 0.6);
                for &t in events {
                    plot_ui.vline(VLine::new("Background", t).color(hairline).width(1.0).style(LineStyle::dotted_dense()));
                }
                for (segments, color) in [
                    (et_segs, theme::tint(p.et, p.canvas, 0.6)),
                    (bt_segs, theme::tint(p.bt, p.canvas, 0.6)),
                    (ror_segs, theme::tint(p.bt, p.canvas, 0.75)),
                ] {
                    for seg in segments {
                        plot_ui.line(Line::new("Background", PlotPoints::new(seg.clone())).color(color).width(1.0));
                    }
                }
            }
            for (name, segments, color) in &extra_lines {
                for seg in segments {
                    plot_ui.line(Line::new(*name, PlotPoints::new(seg.clone())).color(*color).width(1.0));
                }
                if let Some(&[x, y]) = segments.last().and_then(|s| s.last()) {
                    if !name.is_empty() {
                        plot_ui.text(
                            Text::new(*name, PlotPoint::new(x, y), RichText::new(*name).color(*color))
                                .anchor(Align2::RIGHT_BOTTOM),
                        );
                    }
                }
            }
            for (ev, row) in view.events.iter().zip(&label_rows) {
                plot_ui.vline(VLine::new(ev.label, ev.t).color(p.secondary).width(1.0));
                plot_ui.text(
                    Text::new(
                        ev.label,
                        PlotPoint::new(ev.t, layout.temp_hi - *row as f64 * label_step),
                        RichText::new(ev.label)
                            .size(EVENT_LABEL_SIZE)
                            .color(p.secondary),
                    )
                    .anchor(Align2::LEFT_TOP),
                );
            }
            // The turning point, as Python annotates it when mark TP is on (canvas.py:8306)
            if let Some([t, bt]) = view.tp.filter(|_| mark_tp) {
                plot_ui.points(
                    Points::new("TP", PlotPoints::new(vec![[t, bt]]))
                        .shape(egui_plot::MarkerShape::Circle)
                        .filled(false)
                        .radius(4.0)
                        .color(p.secondary),
                );
                let label = format!("TP {}", format::format_mmss(t));
                plot_ui.text(
                    Text::new("TP", PlotPoint::new(t, bt), RichText::new(label).size(EVENT_LABEL_SIZE).color(p.secondary))
                        .anchor(Align2::LEFT_TOP),
                );
            }
            // The PID setpoint: a thin dashed line, labelled at its last point.
            for segment in sv_segments.iter().filter(|seg| seg.len() > 1) {
                plot_ui.line(
                    Line::new("SV", PlotPoints::new(segment.clone()))
                        .color(p.secondary)
                        .style(LineStyle::dashed_dense())
                        .width(1.0),
                );
            }
            if let Some(&[x, y]) = sv_segments.last().and_then(|seg| seg.last()) {
                plot_ui.text(
                    Text::new("SV", PlotPoint::new(x, y), RichText::new("SV").color(p.secondary))
                        .anchor(Align2::RIGHT_BOTTOM),
                );
            }
            for (k, path) in &steps {
                let name = format!("S{}", k + 1);
                if let Some(&[x, y]) = path.last() {
                    plot_ui.text(
                        Text::new(name.as_str(), PlotPoint::new(x, y), RichText::new(name.as_str()).color(p.secondary))
                            .anchor(Align2::RIGHT_BOTTOM),
                    );
                }
                plot_ui.line(
                    Line::new(name, PlotPoints::new(path.clone()))
                        .color(p.secondary)
                        .width(1.0),
                );
            }
            for (slot, points) in series.iter().enumerate() {
                if points.is_empty() {
                    continue;
                }
                plot_ui.points(
                    Points::new("Events", PlotPoints::new(points.clone()))
                        .shape(marks::marker_shape(slot))
                        .filled(true)
                        .radius(3.5)
                        .color(p.secondary),
                );
            }
            for (name, segments, color) in [
                ("ET", &et, p.et),
                ("BT", &bt, p.bt),
                ("\u{0394}BT", &ror, p.bt_ror),
            ] {
                let Some(&[x, y]) = segments.last().and_then(|s| s.last()) else { continue };
                for seg in segments {
                    plot_ui.line(
                        Line::new(name, PlotPoints::new(seg.clone()))
                            .color(color)
                            .width(1.5),
                    );
                }
                plot_ui.text(
                    Text::new(name, PlotPoint::new(x, y), RichText::new(name).color(color))
                        .anchor(Align2::RIGHT_BOTTOM),
                );
            }
            for (points, color) in [(&proj_et, p.et), (&proj_bt, p.bt)] {
                if points.len() > 1 {
                    plot_ui.line(
                        Line::new("Projection", PlotPoints::new(points.clone()))
                            .color(theme::tint(color, p.canvas, 0.35))
                            .style(LineStyle::dotted_dense())
                            .width(1.5),
                    );
                }
            }
            plot_ui.pointer_coordinate().map(|p| p.x)
        });
        self.hover = response.inner;

        // Hover text for the special event nearest the pointer, if any is close enough.
        if let Some(pointer) = response.response.hover_pos() {
            let screen: Vec<[f32; 2]> = hits
                .iter()
                .map(|(_, at)| {
                    let pos = response.transform.position_from_point(&PlotPoint::new(at[0], at[1]));
                    [pos.x, pos.y]
                })
                .collect();
            if let Some(i) = marks::nearest_within([pointer.x, pointer.y], &screen, HIT_RADIUS) {
                let _ = response.response.clone().on_hover_text(hits[i].0.as_str());
            }
        }
    }

    fn empty_state(&self, ui: &mut Ui) {
        let p = theme::palette(self.prefs.dark);
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(EMPTY_HINT).color(p.secondary));
                ui.label(RichText::new(EMPTY_HINT_LIVE).color(p.secondary));
            });
        });
    }
}

/// A projected curve as plot points, on the shown roast's axis (seconds from CHARGE). Points
/// without a finite time or temperature are left out.
fn projection_points(curve: Option<&Curve>, origin: f64) -> Vec<[f64; 2]> {
    curve.map_or_else(Vec::new, |c| {
        c.tx
            .iter()
            .zip(&c.temp)
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|(x, y)| [x - origin, *y])
            .collect()
    })
}

/// Python's auto CHARGE/DROP mode: 1 is sensitive, anything else standard.
/// The Events Config settings the recorder reads: autoCHARGE/DROP with their sensitivity, the
/// CHARGE timer (read at START) and mark TP.
fn apply_events_config(events: &EventsConfig, settings: &mut RecorderSettings) {
    settings.auto_charge = events.auto_charge;
    settings.auto_drop = events.auto_drop;
    settings.auto_charge_mode = sensitivity(events.auto_charge_mode);
    settings.auto_drop_mode = sensitivity(events.auto_drop_mode);
    settings.charge_timer = events.charge_timer;
    settings.charge_timer_period = events.charge_timer_period;
    settings.mark_tp = events.mark_tp;
}

fn sensitivity(mode: i64) -> artisan_recorder::Sensitivity {
    if mode == 1 {
        artisan_recorder::Sensitivity::Sensitive
    } else {
        artisan_recorder::Sensitivity::Standard
    }
}

/// What a tool screen finished in a frame: its Apply or Cancel, or the profile the designer made.
enum Finished {
    Properties(DialogResult),
    Designed(Profile),
    Transposed(Outcome),
    Alarms(AlarmDialogState),
    /// The events editor's Apply, with the path in its file field.
    Events(EventsEditorState, String, EventsConfig),
    ExtraDevices(ExtraDevices),
}

/// Sliders and custom buttons of the palette, in a slim bottom strip. Buttons and sliders
/// record special events only while recording.
fn palette_strip(ui: &mut Ui, live: &mut LiveSession, recording: bool, per_row: i64) -> Result<(), String> {
    let labels: Vec<String> = live.palette().buttons.iter().map(|b| b.label.clone()).collect();
    let visible: Vec<bool> = live.palette().buttons.iter().map(|b| b.visibility != 0).collect();
    let rows = crate::button_rows::button_rows(&visible, usize::try_from(per_row).unwrap_or(1));
    let ranges: Vec<(usize, String, f64, f64)> = live
        .palette()
        .sliders
        .iter()
        .take(EVENT_SLIDERS)
        .enumerate()
        // Python shows a slider only when its visibility is set (`eventslidervisibilities`)
        .filter(|(_, s)| s.visibility != 0)
        .map(|(i, s)| (i, format!("Slider {}", i + 1), s.range.min as f64, s.range.max as f64))
        .collect();
    let mut presses = Vec::new();
    let mut releases = Vec::new();
    let values = live.slider_values_mut();
    if !ranges.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (i, label, min, max) in &ranges {
                let i = *i;
                let Some(value) = values.get_mut(i) else { break };
                let slider = egui::Slider::new(value, *min..=*max).integer().text(label.as_str());
                let response = ui.add_enabled(recording, slider);
                if response.drag_stopped() || (response.changed() && !response.dragged()) {
                    releases.push(i);
                }
            }
        });
    }
    // one centred bar per row, as Python's button bars
    for row in &rows {
        ui.vertical_centered(|ui| {
            ui.horizontal(|ui| {
                for &i in row {
                    if ui.add_enabled(recording, egui::Button::new(labels[i].as_str())).clicked() {
                        presses.push(i);
                    }
                }
            });
        });
    }
    let mut first_error = None;
    for i in releases {
        if let Err(e) = live.release_slider(i) {
            first_error.get_or_insert(e);
        }
    }
    for i in presses {
        if let Err(e) = live.press_button(i) {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// One labelled row of the device panel, followed by a hairline.
/// The status shown beside a formula field.
fn formula_note(text: &str) -> String {
    match MathFormula::new(text.to_owned()).error() {
        Some(e) => format!("not valid: {e}"),
        None if text.trim().is_empty() => "none".to_owned(),
        None => "applies to new roasts".to_owned(),
    }
}

/// Delay before Keep ON switches ON again (canvas.py `QTimer.singleShot(300, ...)`).
const KEEP_ON_DELAY: Duration = Duration::from_millis(300);

/// Room kept to the right of a path field for one or two short buttons ("Load", "Clear").
const BUTTON_1: f32 = 64.0;
const BUTTONS_2: f32 = 128.0;
/// Width of the file-format menu in front of the open path field.
const FORMAT_MENU: f32 = 144.0;

/// Width of a text field that leaves `reserve` for the widgets after it in the same row, so a
/// trailing button stays inside the panel instead of widening it.
fn field_width(ui: &Ui, reserve: f32) -> f32 {
    (ui.available_width() - reserve).max(120.0)
}

fn row(ui: &mut Ui, name: &str, label_color: Color32, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([LABEL_WIDTH, 24.0], egui::Label::new(RichText::new(name).color(label_color)));
        add(ui);
    });
    ui.separator();
}

impl eframe::App for ArtisanApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_live(&ctx);
        self.check_autosave();
        self.log_messages();
        if let Some(at) = self.keep_on_at {
            if std::time::Instant::now() >= at {
                self.keep_on_at = None;
                if !self.live.as_ref().is_some_and(|l| l.state().monitoring) {
                    self.dispatch(Control::Monitor);
                }
            } else {
                ctx.request_repaint_after(at - std::time::Instant::now());
            }
        }
        if self.screen.is_tool() {
            self.tool_frame(ui);
            self.persist_prefs();
            return;
        }

        let dark = self.prefs.dark;
        let p = theme::palette(dark);
        let bar = Frame::NONE
            .fill(p.panel)
            .inner_margin(Margin::symmetric(16, 8));

        // Take the opened profile out for this frame so panels can borrow it while the chart
        // needs `&mut self` for the hover state. Put it back at the end, unless a run started
        // during this frame (`dispatch` bumps `generation` and clears the view).
        let generation = self.generation;
        let loaded = self.view.take();
        let live_title = self
            .live
            .as_ref()
            .and_then(LiveSession::metadata_title)
            .unwrap_or_else(|| LIVE_TITLE.to_owned());
        let live_view = self.live.as_ref().and_then(|l| l.view(&live_title));
        let follow = loaded.is_none() && live_view.is_some();
        let shown: Option<&RoastView> = loaded.as_ref().or(live_view.as_ref());
        let state = self.live.as_ref().map_or(State::default(), LiveSession::state);
        let timeindex = self
            .live
            .as_ref()
            .map_or([-1, 0, 0, 0, 0, 0, 0, 0], |l| l.recorder().timeindex());
        let title = shown.map_or(APP_TITLE, |v| v.title.as_str());

        egui::Panel::top("top_bar")
            .frame(bar)
            .show_separator_line(true)
            .show(ui, |ui| self.top_bar(ui, title, state, timeindex));

        if self.show_path || (shown.is_none() && self.error.is_some()) {
            egui::Panel::top("path_bar")
                .frame(bar)
                .show_separator_line(true)
                .show(ui, |ui| self.path_bar(ui));
        }

        if self.show_device {
            egui::Panel::top("device_bar")
                .frame(bar)
                .show_separator_line(true)
                .show(ui, |ui| self.device_bar(ui));
        }

        if self.show_background {
            egui::Panel::top("background_bar")
                .frame(bar)
                .show_separator_line(true)
                .show(ui, |ui| self.background_bar(ui));
        }
        self.align_background();
        let background = self.background.clone();

        // The readout: the hovered sample if the pointer is over the chart, else the latest values.
        let live_readout = self.live.as_ref().map(LiveSession::readout);
        let readout = match (shown, follow) {
            (Some(v), false) => Some((
                self.hover.map_or_else(|| v.final_readout(), |t| v.readout_at(t)),
                v.unit,
            )),
            (Some(v), true) => Some(match (self.hover, live_readout) {
                (Some(t), _) => (v.readout_at(t), v.unit),
                (None, Some(live)) => live,
                (None, None) => (v.final_readout(), v.unit),
            }),
            (None, _) => live_readout,
        };
        let alarm = self
            .live
            .as_ref()
            .and_then(|l| l.messages().last().cloned());
        let replay = self.live.as_ref().and_then(|l| l.replay_message().map(str::to_owned));
        let background_values = match (&readout, shown, background.as_deref()) {
            (Some((r, _)), Some(v), Some(bg)) => r.elapsed.map(|t| bg.values_at(t + v.origin)),
            _ => None,
        };
        // While the PID is on, its setpoint and duty follow the readouts as small grey numbers.
        let pid_line = match (follow, self.live.as_ref().and_then(LiveSession::pid_status), &readout) {
            (true, Some((sv, duty)), Some((_, unit))) => Some(pid::status_line(sv, duty, unit)),
            _ => None,
        };
        if let Some((r, unit)) = readout {
            egui::Panel::top("readout")
                .frame(bar)
                .show_separator_line(true)
                .show(ui, |ui| {
                    self.readout_strip(ui, r, unit, alarm.as_deref(), background_values, replay.as_deref());
                    if let Some(line) = &pid_line {
                        ui.label(RichText::new(line).size(BODY_SIZE).color(theme::palette(dark).secondary));
                    }
                });
        }

        if self.live.is_some() {
            let recording = state.recording;
            let has_palette = self
                .live
                .as_ref()
                .is_some_and(|l| !l.palette().buttons.is_empty() || l.palette().sliders.iter().any(|s| s.visibility != 0));
            if has_palette {
                let per_row = self.prefs.buttons_per_row;
                let mut error = None;
                egui::Panel::bottom("palette")
                    .frame(bar)
                    .show_separator_line(true)
                    .show(ui, |ui| {
                        if let Some(live) = self.live.as_mut() {
                            error = palette_strip(ui, live, recording, per_row).err();
                        }
                    });
                if error.is_some() {
                    self.error = error;
                }
            }
        }

        // Statistics are for the opened profile only; `profile` is None while a live run is shown.
        let stats = if self.show_stats {
            let background = self.background.as_deref().map(ShownBackground::profile);
            let mode = self.prefs.statistics_mode;
            let unit = self.prefs.energy_result_unit;
            self.profile.as_ref().map(|p| stats::StatsView::new(p, background, mode, unit))
        } else {
            None
        };
        if let Some(stats) = &stats {
            let mut switch = false;
            egui::Panel::bottom("phase_strip")
                .frame(bar)
                .show_separator_line(true)
                .show(ui, |ui| {
                    stats::phase_strip(ui, stats.bar.as_ref(), dark);
                    switch = stats::line_label(ui, stats.line.as_deref(), dark);
                });
            if switch {
                self.prefs.statistics_mode = stats::next_mode(self.prefs.statistics_mode);
            }
        }

        if self.show_events {
            if let Some(view) = shown {
                egui::Panel::right("events")
                    .exact_size(EVENTS_WIDTH)
                    .resizable(false)
                    .frame(bar)
                    .show_separator_line(true)
                    .show(ui, |ui| self.events_column(ui, view));
            }
        }
        if let Some(stats) = &stats {
            egui::Panel::right("statistics")
                .exact_size(EVENTS_WIDTH)
                .resizable(false)
                .frame(bar)
                .show_separator_line(true)
                .show(ui, |ui| stats::summary_column(ui, &stats.summary, dark));
        }

        // The live run's PID setpoint, drawn as a dashed line on the chart.
        let sv_segments = match (shown, follow, self.live.as_ref()) {
            (Some(view), true, Some(live)) => live.sv_segments(view.origin),
            _ => Vec::new(),
        };
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(p.canvas))
            .show(ui, |ui| match shown {
                Some(view) => self.chart(ui, view, follow, background.as_deref(), &sv_segments),
                None => self.empty_state(ui),
            });

        self.restore_view(loaded, generation);
        self.persist_prefs();
    }
}

impl ArtisanApp {
    /// Puts back the view taken at the start of a frame, unless the view changed during the frame.
    fn restore_view(&mut self, view: Option<RoastView>, generation_at_start: u64) {
        if self.generation == generation_at_start {
            self.view = view;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_notes_say_none_valid_or_why_not() {
        assert_eq!(formula_note("  "), "none");
        assert_eq!(formula_note("x * 1.1"), "applies to new roasts");
        assert!(formula_note("x * 1.1 +").starts_with("not valid: "), "{}", formula_note("x * 1.1 +"));
    }
    use artisan_profile::RoastEvent;

    #[test]
    fn background_is_loaded_remembered_and_cleared() {
        let mut app = ArtisanApp::empty();
        app.load_background(&sample_path(), true);
        assert!(app.background.is_some());
        assert_eq!(app.prefs.background_path, sample_path().display().to_string());
        app.clear_background();
        assert!(app.background.is_none());
        assert!(app.prefs.background_path.is_empty());
    }

    #[test]
    fn a_bad_background_is_reported_and_the_shown_one_kept() {
        let mut app = ArtisanApp::empty();
        app.load_background(&sample_path(), true);
        app.load_background(Path::new("/nonexistent/bg.alog"), true);
        assert!(app.error.as_deref().is_some_and(|e| e.starts_with("Could not open")));
        assert!(app.background.is_some());
        assert_eq!(app.prefs.background_path, sample_path().display().to_string());
    }

    #[test]
    fn background_aligns_its_charge_to_the_loaded_profiles_charge() {
        let foreground = Profile::load(sample_path()).unwrap();
        let background = ShownBackground::load(&sample_path().with_extension("json")).unwrap();
        let charge_bg = background.background().timeindex[0] as usize;
        let charge_fg = foreground.event_index(artisan_profile::RoastEvent::Charge).unwrap();
        let fg_time = foreground.timex()[charge_fg];
        let mut app = ArtisanApp::empty();
        app.show_profile(foreground, "profile1");
        app.background = Some(Rc::new(background));
        app.align_background();
        let aligned = app.background.as_ref().unwrap().background();
        assert!((aligned.time[charge_bg] - fg_time).abs() < 1e-9);
    }

    #[test]
    fn open_during_frame_keeps_the_loaded_profile() {
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog"));
        let mut app = ArtisanApp::empty();
        // Frame start: the (empty) view is taken out.
        let generation = app.generation;
        let taken = app.view.take();
        // The Open form loads a profile mid-frame.
        app.load(&path);
        assert!(app.view.is_some());
        // Frame end must not put the stale view back.
        app.restore_view(taken, generation);
        assert!(app.view.is_some(), "loaded profile was discarded");
    }

    #[test]
    fn frame_without_load_restores_view() {
        let mut app = ArtisanApp::empty();
        let generation = app.generation;
        let taken = app.view.take();
        app.restore_view(taken, generation);
        assert!(app.view.is_none());
    }

    #[test]
    fn strings_match_spec() {
        assert_eq!(APP_TITLE, "Artisan");
        assert_eq!(EMPTY_HINT, "Open a roast profile (.alog or .json)");
    }

    #[test]
    fn starting_a_run_drops_the_loaded_profile() {
        let mut app = ArtisanApp::empty();
        app.prefs.source = SourceKind::Simulator;
        app.prefs.sim_profile = "/nonexistent/profile.alog".into();
        let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog"));
        app.load(&path);
        let generation = app.generation;
        app.dispatch(Control::Monitor);
        assert!(app.view.is_none());
        assert!(app.generation > generation);
        // The profile file does not exist, so the run cannot start and the error says why.
        assert!(app.live.is_none());
        assert!(app.error.as_deref().is_some_and(|e| e.contains("nonexistent")));
    }

    #[test]
    fn keep_on_switches_on_again_after_off_with_more_than_ten_samples() {
        for (steps, restarts) in [(12, true), (8, false)] {
            let (mut live, clock) = crate::live::tests::session();
            live.apply(crate::control::Effect::StartMonitoring).unwrap();
            for _ in 0..steps {
                crate::live::tests::step(&mut live, &clock);
            }
            live.run_artisan_command("keepON(true)");
            let mut app = ArtisanApp::empty();
            app.live = Some(live);
            app.check_autosave();
            assert!(app.prefs.keep_on, "the command sets the saved flag");
            app.dispatch(Control::Monitor);
            assert!(!app.live.as_ref().unwrap().state().monitoring, "OFF");
            app.check_autosave();
            assert_eq!(app.keep_on_at.is_some(), restarts, "{steps} samples");
        }
    }

    #[test]
    fn controls_without_a_run_do_nothing_harmful() {
        let mut app = ArtisanApp::empty();
        app.dispatch(Control::Event(RoastEvent::Drop));
        assert!(app.live.is_none());
        assert!(app.error.is_none());
    }

    #[test]
    fn save_needs_a_path_and_a_run() {
        let mut app = ArtisanApp::empty();
        app.save();
        assert_eq!(app.error.as_deref(), Some("Type a path in the field above to save"));
        app.path_input = "/nonexistent/out.alog".into();
        app.save();
        assert_eq!(app.error.as_deref(), Some("Nothing recorded yet"));
    }

    fn sample_path() -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog"))
    }

    /// A scratch directory under the workspace target directory, for files the tests write.
    fn test_dir() -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/gui-test");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The header fields an edit in Roast Properties changes: a new title and a new weight.
    fn edit_title_and_weight(mut profile: Profile) -> Profile {
        profile.set("title", artisan_pyliteral::Value::Str("Ethiopia Yirgacheffe".into()));
        profile.set(
            "weight",
            artisan_pyliteral::Value::List(vec![
                artisan_pyliteral::Value::Float(250.0),
                artisan_pyliteral::Value::Float(200.0),
                artisan_pyliteral::Value::Str("g".into()),
            ]),
        );
        profile
    }

    #[test]
    fn properties_need_a_profile_and_stay_on_the_roast_view() {
        let mut app = ArtisanApp::empty();
        app.open_screen(Screen::Properties);
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.properties.is_none());
        assert!(app.error.as_deref().is_some_and(|e| e.contains("Open or record")));
    }

    #[test]
    fn compare_opens_empty_without_a_profile_and_back_returns() {
        let mut app = ArtisanApp::empty();
        app.open_screen(Screen::Compare);
        assert_eq!(app.screen, Screen::Compare);
        assert!(app.compare.as_ref().unwrap().comparison().profiles.is_empty());
        app.open_screen(Screen::Roast);
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.compare.is_none());
    }

    #[test]
    fn compare_starts_with_the_loaded_profile_and_ror_limits_on() {
        let mut app = ArtisanApp::empty();
        app.load(&sample_path());
        app.open_screen(Screen::Compare);
        assert_eq!(app.screen, Screen::Compare);
        let comparison = app.compare.as_ref().unwrap().comparison();
        assert_eq!(comparison.profiles.len(), 1);
        assert!(comparison.settings.ror_limit_flag);
        assert!(app.error.is_none());
        // Back keeps the loaded profile on the roast view.
        app.open_screen(Screen::Roast);
        assert!(app.view.is_some());
        assert!(app.profile.is_some());
    }

    #[test]
    fn designer_starts_from_the_loaded_profile() {
        let mut app = ArtisanApp::empty();
        app.load(&sample_path());
        let mode = app.profile.as_ref().unwrap().mode();
        app.open_screen(Screen::Designer);
        assert_eq!(app.screen, Screen::Designer);
        assert_eq!(app.designer.as_ref().unwrap().designer().mode, mode);
    }

    #[test]
    fn designer_without_a_profile_starts_on_default_curves() {
        let mut app = ArtisanApp::empty();
        app.open_screen(Screen::Designer);
        assert_eq!(app.screen, Screen::Designer);
        assert!(app.designer.is_some());
        assert!(app.error.is_none());
    }

    #[test]
    fn designer_output_becomes_the_loaded_profile() {
        let mut app = ArtisanApp::empty();
        app.open_screen(Screen::Designer);
        let created = app.designer.as_ref().unwrap().create_profile().unwrap();
        app.adopt_designed(created.clone());
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.designer.is_none());
        assert_eq!(app.profile.as_ref(), Some(&created));
        assert_eq!(app.view.as_ref().unwrap().t.len(), created.timex().len());
        assert_eq!(app.view.as_ref().unwrap().title, DESIGNED_NAME);
    }

    #[test]
    fn apply_in_properties_replaces_title_and_weight() {
        let mut app = ArtisanApp::empty();
        app.load(&sample_path());
        let original = app.profile.clone().unwrap();
        app.open_screen(Screen::Properties);
        assert_eq!(app.screen, Screen::Properties);
        let edited = edit_title_and_weight(app.properties_base.clone().unwrap());
        app.finish_properties(DialogResult::Apply(edited.clone()));
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.properties.is_none());
        let (now, name) = app.current_profile().unwrap();
        assert_eq!(now.title(), "Ethiopia Yirgacheffe");
        assert_eq!(now.get("weight"), edited.get("weight"));
        assert_eq!(now.timex(), original.timex(), "the curve is not touched");
        assert_eq!(app.view.as_ref().unwrap().title, "Ethiopia Yirgacheffe");
        assert_eq!(name, "profile1");
    }

    #[test]
    fn cancel_in_properties_changes_nothing() {
        let mut app = ArtisanApp::empty();
        app.load(&sample_path());
        let before = app.current_profile().unwrap().0;
        app.open_screen(Screen::Properties);
        app.finish_properties(DialogResult::Cancel);
        assert_eq!(app.screen, Screen::Roast);
        assert_eq!(app.current_profile().unwrap().0, before);
    }

    #[test]
    fn saved_file_carries_the_applied_title() {
        let mut app = ArtisanApp::empty();
        app.load(&sample_path());
        app.open_screen(Screen::Properties);
        let edited = edit_title_and_weight(app.properties_base.clone().unwrap());
        app.finish_properties(DialogResult::Apply(edited));
        let path = test_dir().join("applied-profile.alog");
        app.path_input = path.display().to_string();
        app.save();
        assert!(app.error.as_deref().is_some_and(|e| e.starts_with("Saved")), "{:?}", app.error);
        let reloaded = Profile::load(&path).unwrap();
        assert_eq!(reloaded.title(), "Ethiopia Yirgacheffe");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn apply_on_a_run_in_progress_lands_in_the_saved_run() {
        let (mut live, clock) = crate::live::tests::session();
        crate::live::tests::start_with_charge(&mut live, &clock);
        for _ in 0..5 {
            crate::live::tests::step(&mut live, &clock);
        }
        let mut app = ArtisanApp::empty();
        app.live = Some(live);
        app.open_screen(Screen::Properties);
        assert_eq!(app.screen, Screen::Properties);
        let edited = edit_title_and_weight(app.properties_base.clone().unwrap());
        app.finish_properties(DialogResult::Apply(edited.clone()));
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.profile.is_none(), "the run stays the profile");
        let live = app.live.as_ref().unwrap();
        assert_eq!(live.profile().title(), "Ethiopia Yirgacheffe");
        assert_eq!(live.profile().get("weight"), edited.get("weight"));
        assert!(!live.profile().timex().is_empty(), "the recorded samples are kept");
        assert_eq!(live.metadata_title().as_deref(), Some("Ethiopia Yirgacheffe"));

        let path = test_dir().join("run-with-edits.alog");
        live.save(&path).unwrap();
        assert_eq!(Profile::load(&path).unwrap().title(), "Ethiopia Yirgacheffe");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn alarm_editor_apply_makes_its_table_the_alarms_in_use() {
        let mut app = ArtisanApp::empty();
        app.open_screen(Screen::Alarms);
        assert_eq!(app.screen, Screen::Alarms);
        let view = app.alarm_table.as_mut().expect("editor open");
        assert!(view.table().is_empty());
        view.add();
        view.add();
        let mut state = view.state();
        state.alarms_file = "/tmp/edited.alrm".into();
        app.finish_alarms(state);
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.alarm_table.is_none());
        assert_eq!(app.alarms.as_ref().map(AlarmSet::len), Some(2));
        assert_eq!(app.prefs.alarms_path, "/tmp/edited.alrm");
    }

    #[test]
    fn alarm_editor_starts_from_the_alarms_in_use() {
        let mut app = ArtisanApp::empty();
        let mut set = AlarmSet::default();
        set.alarms.push(Default::default());
        app.alarms = Some(set);
        app.open_screen(Screen::Alarms);
        assert_eq!(app.alarm_table.as_ref().map(|v| v.table().len()), Some(1));
        // Back leaves them alone
        app.open_screen(Screen::Roast);
        assert_eq!(app.alarms.as_ref().map(AlarmSet::len), Some(1));
    }

    #[test]
    fn events_editor_apply_makes_its_buttons_the_palette_in_use() {
        let mut app = ArtisanApp::empty();
        app.prefs.palette_path = "/tmp/in-use.apal".into();
        app.open_screen(Screen::Events);
        assert_eq!(app.screen, Screen::Events);
        let view = app.events_editor.as_mut().expect("editor open");
        assert_eq!(view.path(), "/tmp/in-use.apal");
        assert!(view.buttons().is_empty());
        view.add();
        view.add();
        let state = view.state();
        let mut config = EventsConfig::default();
        config.etype_names[0] = "Fan".into();
        config.auto_charge = false;
        app.finish_events(state, "/tmp/edited.apal".into(), config);
        assert_eq!(app.prefs.events_config.etype_names[0], "Fan");
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.events_editor.is_none());
        assert_eq!(app.palette.as_ref().map(|p| p.buttons.len()), Some(2));
        assert_eq!(app.prefs.palette_path, "/tmp/edited.apal");
    }

    #[test]
    fn events_editor_starts_from_the_palette_in_use_and_back_keeps_it() {
        let mut app = ArtisanApp::empty();
        let mut palette = Palette::default();
        palette.buttons.push(Default::default());
        app.palette = Some(palette);
        app.open_screen(Screen::Events);
        let view = app.events_editor.as_mut().expect("editor open");
        assert_eq!(view.buttons().len(), 1);
        view.add();
        app.open_screen(Screen::Roast);
        assert_eq!(app.palette.as_ref().map(|p| p.buttons.len()), Some(1));
    }

    #[test]
    fn extra_devices_apply_goes_to_the_prefs_and_the_next_run_records_them() {
        let mut app = ArtisanApp::empty();
        app.open_screen(Screen::ExtraDevices);
        let view = app.extra_devices_view.as_mut().expect("table open");
        assert_eq!(view.add(), Some(0));
        let mut devices = view.devices().clone();
        devices.devices[0].expr1 = "Y2+10".into();
        app.finish_extra_devices(devices);
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.extra_devices_view.is_none());
        assert_eq!(app.prefs.extra_devices.devices[0].expr1, "Y2+10");
        // they survive a restart
        let saved = app.prefs.apply(&artisan_settings::Settings::default());
        assert_eq!(Prefs::from_settings(&saved).extra_devices, app.prefs.extra_devices);
    }

    #[test]
    fn a_new_run_uses_the_events_config() {
        let mut app = ArtisanApp::empty();
        app.prefs.sim_profile = format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"));
        app.prefs.events_config.auto_charge = false;
        app.prefs.events_config.auto_drop_mode = 1;
        app.prefs.events_config.etype_names[2] = "Gas".into();
        app.prefs.events_config.charge_timer = true;
        app.prefs.events_config.charge_timer_period = 90;
        app.prefs.events_config.mark_tp = false;
        let session = app.new_session().unwrap();
        let settings = session.recorder().settings();
        assert!(settings.charge_timer && !settings.mark_tp);
        assert_eq!(settings.charge_timer_period, 90);
        assert!(!settings.auto_charge);
        assert!(settings.auto_drop);
        assert_eq!(settings.auto_drop_mode, artisan_recorder::Sensitivity::Sensitive);
        let etypes = session.profile().get("etypes").and_then(artisan_pyliteral::Value::as_seq).map(|v| v.to_vec());
        assert_eq!(etypes.as_ref().and_then(|v| v[2].as_str()), Some("Gas"));
        assert_eq!(etypes.as_ref().and_then(|v| v[4].as_str()), Some("--"));
    }

    #[test]
    fn the_log_keeps_live_messages_and_status_lines_once() {
        let mut app = ArtisanApp::empty();
        app.prefs.sim_profile = format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"));
        let mut session = app.new_session().unwrap();
        session.run_artisan_command("message(hi)");
        app.live = Some(session);
        app.error = Some("Autosaved x.alog".into());
        app.log_messages();
        app.log_messages();
        let lines: Vec<String> = app.message_log.numbered().iter().map(|(n, m)| format!("{n} {}", &m[13..])).collect();
        assert_eq!(lines, ["2 Autosaved x.alog", "1 hi"]);
    }

    #[test]
    fn a_new_run_starts_with_the_saved_tares() {
        let mut app = ArtisanApp::empty();
        app.prefs.sim_profile = format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"));
        app.prefs.channel_tare[0] = 2.5;
        app.prefs.channel_tare[3] = -1.0;
        let session = app.new_session().unwrap();
        assert_eq!(session.recorder().channel_tare()[0], 2.5);
        assert_eq!(session.recorder().channel_tare()[3], -1.0);
    }

    #[test]
    fn transposer_needs_a_loaded_profile() {
        let mut app = ArtisanApp::empty();
        app.open_screen(Screen::Transpose);
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.transposer.is_none());
        assert!(app.error.is_some());
    }

    #[test]
    fn transposer_apply_replaces_the_loaded_profile() {
        let mut app = ArtisanApp::empty();
        app.load(&sample_path());
        app.open_screen(Screen::Transpose);
        assert_eq!(app.screen, Screen::Transpose);
        let mut moved = app.profile.clone().unwrap();
        moved.set("title", artisan_pyliteral::Value::Str("Transposed".into()));
        app.finish_transpose(Outcome::Applied(moved));
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.transposer.is_none());
        assert_eq!(app.profile.as_ref().unwrap().str_field("title"), Some("Transposed"));
    }

    #[test]
    fn transposer_without_targets_leaves_the_profile() {
        let mut app = ArtisanApp::empty();
        app.load(&sample_path());
        let before = app.profile.clone();
        app.open_screen(Screen::Transpose);
        app.finish_transpose(Outcome::Unchanged);
        assert_eq!(app.screen, Screen::Roast);
        assert_eq!(app.profile, before);
    }

    #[test]
    fn switching_to_the_roast_view_closes_every_tool() {
        let mut app = ArtisanApp::empty();
        app.load(&sample_path());
        app.open_screen(Screen::Compare);
        app.open_screen(Screen::Designer);
        assert!(app.compare.is_none(), "one tool at a time");
        assert_eq!(app.screen, Screen::Designer);
        app.open_screen(Screen::Roast);
        assert_eq!(app.screen, Screen::Roast);
        assert!(app.designer.is_none());
        assert!(app.properties.is_none() && app.compare.is_none());
    }
}

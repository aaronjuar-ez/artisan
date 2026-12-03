//! Persisted GUI preferences in an `artisan-settings` (Qt INI) file in the platform config dir.
//!
//! Units, the serial device id and port use Artisan's own keys (`Mode`, `Device/id`,
//! `SerialPort/comport`) through [`AppSettings`], so an Artisan settings file stays readable.
//! The rest use `Gui/...` keys. Unknown keys in the file are kept.

use std::path::{Path, PathBuf};

use artisan_alarms::AlarmSets;
use artisan_settings::{AppSettings, ExtraDevices, Mode, Settings};
use artisan_ui_events::EventsConfig;
use artisan_ui_pid::PidSettings;

use crate::device::{Source, SPEEDS};
use crate::pid;

/// Which reading source the device panel selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Simulator,
    Serial,
}

/// The GUI preferences that survive a restart.
#[derive(Debug, Clone, PartialEq)]
pub struct Prefs {
    pub dark: bool,
    /// Degrees Fahrenheit when true, Celsius otherwise.
    pub fahrenheit: bool,
    pub source: SourceKind,
    pub sim_profile: String,
    pub sim_speed: f64,
    pub serial_id: i64,
    pub serial_port: String,
    /// Unit number of a Fuji or Delta PID (0..=255). Other meters ignore it.
    pub serial_station: i64,
    pub palette_path: String,
    pub alarms_path: String,
    /// Whether event buttons, sliders and alarms may start external programs.
    pub allow_programs: bool,
    /// Autosave each roast with CHARGE and DROP set, on OFF.
    pub autosave: bool,
    /// Folder for autosaved `.alog` files. Empty when none is set.
    pub autosave_path: String,
    /// The background profile last loaded by the user. Empty when none.
    pub background_path: String,
    /// The software PID's settings, kept as one JSON value under `Gui/pid`.
    pub pid: PidSettings,
    /// Whether the WebLCDs server runs.
    pub weblcds_on: bool,
    /// Port of the WebLCDs server.
    pub weblcds_port: u16,
    /// Send alarm popups to the WebLCD clients (Artisan's `WebLCDsAlerts`).
    pub weblcds_alerts: bool,
    /// Math formulas, under Artisan's own keys (`ETfunction`, `BTfunction`, `DeltaETfunction`,
    /// `DeltaBTfunction`). Empty means none.
    pub et_function: String,
    pub bt_function: String,
    pub delta_et_function: String,
    pub delta_bt_function: String,
    /// Keep ON (`KeepON`): switch ON again after OFF.
    pub keep_on: bool,
    /// The extra devices, under Artisan's own `ExtraDev/` keys.
    pub extra_devices: ExtraDevices,
    /// Event buttons per row of the palette strip (`ExtraEventButtons/buttonlistmaxlen`).
    pub buttons_per_row: i64,
    /// What the statistics line shows (`RoC/statisticsmode`): 0 computed values, 1 roast
    /// properties, 2 total energy and CO2, 3 roast energy and CO2.
    pub statistics_mode: i64,
    /// The unit of the energy results (`EnergyUse/energyresultunit_setup`), an index into BTU, kJ,
    /// kCal, kWh, hph, Wh (canvas.py `powerunits` without the /h).
    pub energy_result_unit: i64,
    /// Tare values by channel (`ChannelTares`): ET, BT, then two per extra device. Kept across
    /// runs and restarts, as Python keeps `channel_tare_values` on the main window.
    pub channel_tare: Vec<f64>,
    /// The ten stored alarm sets (`Alarms/alarmsets`).
    pub alarm_sets: AlarmSets,
    /// The label of the alarms in use (`Alarms/alarmsetlabel`).
    pub alarm_label: String,
    /// The Events dialog's Config tab: event type names, auto CHARGE/DROP and the event display
    /// switches, under Artisan's `events/` keys.
    pub events_config: EventsConfig,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            dark: false,
            fahrenheit: false,
            source: SourceKind::Simulator,
            sim_profile: String::new(),
            sim_speed: 1.0,
            serial_id: 101,
            serial_port: String::new(),
            serial_station: 1,
            palette_path: String::new(),
            alarms_path: String::new(),
            allow_programs: false,
            autosave: false,
            autosave_path: String::new(),
            background_path: String::new(),
            pid: PidSettings::for_mode('C'),
            weblcds_on: false,
            weblcds_alerts: false,
            weblcds_port: crate::web_lcd::DEFAULT_PORT,
            et_function: String::new(),
            bt_function: String::new(),
            delta_et_function: String::new(),
            delta_bt_function: String::new(),
            keep_on: false,
            extra_devices: ExtraDevices::default(),
            buttons_per_row: artisan_ui_events::BUTTONS_PER_ROW_DEFAULT,
            statistics_mode: 1,
            energy_result_unit: 0,
            channel_tare: vec![0.0; artisan_recorder::TARE_CHANNELS],
            alarm_sets: AlarmSets::default(),
            alarm_label: String::new(),
            events_config: EventsConfig::default(),
        }
    }
}

impl Prefs {
    /// Reads the preferences from a settings file, with defaults for missing keys.
    pub fn from_settings(s: &Settings) -> Self {
        let d = Self::default();
        let app = AppSettings::from_settings(s);
        let speed = s.get_f64("Gui/sim_speed", d.sim_speed);
        Self {
            dark: s.get_bool("Gui/dark", d.dark),
            fahrenheit: app.mode == Mode::Fahrenheit,
            source: if s.get_str("Gui/source", "simulator") == "serial" {
                SourceKind::Serial
            } else {
                SourceKind::Simulator
            },
            sim_profile: s.get_str("Gui/sim_profile", &d.sim_profile),
            sim_speed: if SPEEDS.contains(&speed) { speed } else { d.sim_speed },
            serial_id: app.device,
            serial_port: app.comport,
            serial_station: s.get_f64("Gui/serial_station", d.serial_station as f64).round() as i64,
            palette_path: s.get_str("Gui/palette", &d.palette_path),
            alarms_path: s.get_str("Gui/alarms", &d.alarms_path),
            allow_programs: s.get_bool("Gui/allow_programs", d.allow_programs),
            autosave: s.get_bool("Gui/autosave", d.autosave),
            autosave_path: s.get_str("Gui/autosave_path", &d.autosave_path),
            background_path: s.get_str("Gui/background", &d.background_path),
            pid: pid::settings_from_json(&s.get_str("Gui/pid", ""), &PidSettings::for_mode('C')),
            weblcds_on: s.get_bool("Gui/weblcds_on", d.weblcds_on),
            weblcds_alerts: s.get_bool("Gui/weblcds_alerts", d.weblcds_alerts),
            weblcds_port: u16::try_from(s.get_i64("Gui/weblcds_port", i64::from(d.weblcds_port))).ok().filter(|p| *p > 0).unwrap_or(d.weblcds_port),
            et_function: app.et_function.clone(),
            bt_function: app.bt_function.clone(),
            delta_et_function: app.delta_et_function.clone(),
            delta_bt_function: app.delta_bt_function.clone(),
            keep_on: app.keep_on,
            extra_devices: ExtraDevices::from_settings(s),
            buttons_per_row: s.get_i64("ExtraEventButtons/buttonlistmaxlen", d.buttons_per_row),
            statistics_mode: s.get_i64("RoC/statisticsmode", d.statistics_mode),
            energy_result_unit: s.get_i64("EnergyUse/energyresultunit_setup", d.energy_result_unit),
            channel_tare: s.get_f64_list("ChannelTares", &d.channel_tare),
            // Python keeps the sets it has when the stored value has the wrong shape
            alarm_sets: AlarmSets::from_settings(s).unwrap_or_default(),
            alarm_label: artisan_alarms::label_from_settings(s),
            events_config: EventsConfig::from_settings(s),
        }
    }

    /// Returns `base` with these preferences written over it. Keys this struct does not own are kept.
    pub fn apply(&self, base: &Settings) -> Settings {
        let mut app = AppSettings::from_settings(base);
        app.mode = if self.fahrenheit { Mode::Fahrenheit } else { Mode::Celsius };
        app.device = self.serial_id;
        app.comport = self.serial_port.clone();
        app.et_function = self.et_function.clone();
        app.bt_function = self.bt_function.clone();
        app.delta_et_function = self.delta_et_function.clone();
        app.delta_bt_function = self.delta_bt_function.clone();
        app.keep_on = self.keep_on;
        let mut out = app.apply_changes(base);
        out.set_bool("Gui/dark", self.dark);
        out.set_str(
            "Gui/source",
            match self.source {
                SourceKind::Simulator => "simulator",
                SourceKind::Serial => "serial",
            },
        );
        out.set_str("Gui/sim_profile", &self.sim_profile);
        out.set_f64("Gui/sim_speed", self.sim_speed);
        out.set_f64("Gui/serial_station", self.serial_station as f64);
        out.set_str("Gui/palette", &self.palette_path);
        out.set_str("Gui/alarms", &self.alarms_path);
        out.set_bool("Gui/allow_programs", self.allow_programs);
        out.set_bool("Gui/autosave", self.autosave);
        out.set_str("Gui/autosave_path", &self.autosave_path);
        out.set_str("Gui/background", &self.background_path);
        out.set_str("Gui/pid", &pid::settings_to_json(&self.pid));
        out.set_bool("Gui/weblcds_on", self.weblcds_on);
        out.set_i64("Gui/weblcds_port", i64::from(self.weblcds_port));
        out.set_bool("Gui/weblcds_alerts", self.weblcds_alerts);
        self.extra_devices.write_settings(&mut out);
        out.set_i64("ExtraEventButtons/buttonlistmaxlen", self.buttons_per_row);
        out.set_i64("RoC/statisticsmode", self.statistics_mode);
        out.set_i64("EnergyUse/energyresultunit_setup", self.energy_result_unit);
        out.set_f64_list("ChannelTares", &self.channel_tare);
        self.alarm_sets.write_settings(&self.alarm_label, &mut out);
        // after AppSettings, which writes five of the same `events/` keys unchanged
        self.events_config.write_settings(&mut out);
        out
    }

    /// The device the panel currently selects.
    pub fn source(&self) -> Source {
        match self.source {
            SourceKind::Simulator => Source::Simulator {
                profile: PathBuf::from(self.sim_profile.trim()),
                speed: self.sim_speed,
            },
            SourceKind::Serial => Source::Serial {
                id: u16::try_from(self.serial_id).unwrap_or(0),
                port: self.serial_port.trim().to_owned(),
                station: u8::try_from(self.serial_station.clamp(0, 255)).unwrap_or(0),
            },
        }
    }

    /// Loads preferences from `path`. A missing or unreadable file gives the defaults.
    pub fn load(path: &Path) -> Self {
        Settings::load(path).map(|s| Self::from_settings(&s)).unwrap_or_default()
    }

    /// Writes preferences to `path`, creating its folder, and keeps any other keys already there.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        }
        let base = Settings::load(path).unwrap_or_default();
        self.apply(&base)
            .save(path)
            .map_err(|e| format!("Could not save settings: {e}"))
    }
}

/// The settings file in the platform config directory, if one can be determined.
pub fn default_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("org", "artisan", "Artisan")
        .map(|d| d.config_dir().join("artisan-gui.aset"))
}

#[cfg(test)]
mod tests {
    use artisan_ui_pid::RampSoakRow;
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("artisan-gui-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn missing_file_gives_defaults() {
        let path = temp_file("missing.aset");
        let _ = std::fs::remove_file(&path);
        assert_eq!(Prefs::load(&path), Prefs::default());
    }

    #[test]
    fn save_and_load_round_trip() {
        let path = temp_file("round.aset");
        let prefs = Prefs {
            dark: true,
            fahrenheit: true,
            source: SourceKind::Serial,
            sim_profile: "/roasts/guji.alog".into(),
            sim_speed: 4.0,
            serial_id: 19,
            serial_port: "/dev/ttyUSB0".into(),
            serial_station: 3,
            palette_path: "/palettes/main.apal".into(),
            alarms_path: "/alarms/first.alrm".into(),
            allow_programs: true,
            autosave: true,
            autosave_path: "/roasts/autosave".into(),
            background_path: "/roasts/background.alog".into(),
            pid: pid_settings(),
            weblcds_on: true,
            weblcds_alerts: true,
            weblcds_port: 9001,
            et_function: "Y1 + 2".into(),
            bt_function: String::new(),
            delta_et_function: String::new(),
            delta_bt_function: "x * 1.1".into(),
            keep_on: true,
            extra_devices: {
                let mut devices = ExtraDevices::default();
                devices.add();
                devices.devices[0].name1 = "Inlet".into();
                devices.devices[0].expr2 = "Y1-Y2".into();
                devices
            },
            buttons_per_row: 7,
            statistics_mode: 0,
            energy_result_unit: 3,
            channel_tare: {
                let mut tares = vec![0.0; artisan_recorder::TARE_CHANNELS];
                tares[1] = -1.25;
                tares
            },
            alarm_sets: {
                let mut sets = AlarmSets::default();
                let mut table = artisan_alarms::AlarmSet { label: "Light".into(), ..Default::default() };
                table.alarms.push(Default::default());
                sets.store(3, &table);
                sets
            },
            alarm_label: "Light".into(),
            events_config: {
                let mut config = EventsConfig::default();
                config.etype_names[1] = "Fan".into();
                config.auto_drop = false;
                config.clamp_events = true;
                config
            },
        };
        prefs.save(&path).unwrap();
        assert_eq!(Prefs::load(&path), prefs);
        let _ = std::fs::remove_file(&path);
    }

    /// PID settings that differ from the defaults in every kind of field.
    fn pid_settings() -> PidSettings {
        let mut pid = PidSettings::for_mode('C');
        pid.manual_sv = 165.0;
        pid.lookahead = 20;
        pid.duty_max = 90.0;
        pid.label = "Guji".into();
        pid.rows = vec![RampSoakRow { sv: 130.0, ramp: 200, soak: 60, ..RampSoakRow::default() }];
        pid
    }

    #[test]
    fn pid_settings_are_kept_in_the_preferences() {
        let path = temp_file("pid.aset");
        let prefs = Prefs { pid: pid_settings(), ..Prefs::default() };
        prefs.save(&path).unwrap();
        let back = Prefs::load(&path);
        assert_eq!(back.pid, pid_settings());
        assert_eq!(Prefs::default().pid, PidSettings::for_mode('C'));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_keeps_keys_it_does_not_own() {
        let path = temp_file("keep.aset");
        let mut base = Settings::new();
        base.set_str("Other/keep", "yes");
        base.save(&path).unwrap();
        Prefs::default().save(&path).unwrap();
        let back = Settings::load(&path).unwrap();
        assert_eq!(back.get_str("Other/keep", ""), "yes");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn external_programs_are_off_by_default() {
        assert!(!Prefs::default().allow_programs);
        assert!(!Prefs::from_settings(&Settings::new()).allow_programs);
    }

    #[test]
    fn unknown_speed_falls_back_to_real_time() {
        let mut s = Settings::new();
        s.set_f64("Gui/sim_speed", 3.0);
        assert_eq!(Prefs::from_settings(&s).sim_speed, 1.0);
    }

    #[test]
    fn selected_device_becomes_a_source() {
        let sim = Prefs { sim_profile: " roast.alog ".into(), sim_speed: 2.0, ..Prefs::default() };
        assert_eq!(
            sim.source(),
            Source::Simulator { profile: PathBuf::from("roast.alog"), speed: 2.0 }
        );
        let serial = Prefs {
            source: SourceKind::Serial,
            serial_id: 101,
            serial_port: "/dev/ttyUSB1".into(),
            ..Prefs::default()
        };
        assert_eq!(
            serial.source(),
            Source::Serial { id: 101, port: "/dev/ttyUSB1".into(), station: 1 }
        );
    }

    #[test]
    fn default_path_is_named_for_the_gui() {
        if let Some(p) = default_path() {
            assert!(p.ends_with("artisan-gui.aset"));
        }
    }

    #[test]
    fn weblcds_settings_round_trip_and_default_off() {
        let d = Prefs::default();
        assert!(!d.weblcds_on);
        assert!(!d.weblcds_alerts);
        assert_eq!(d.weblcds_port, 8080);
        let set = Prefs { weblcds_on: true, weblcds_alerts: true, weblcds_port: 9123, ..Prefs::default() };
        let back = Prefs::from_settings(&set.apply(&Settings::new()));
        assert!(back.weblcds_on);
        assert!(back.weblcds_alerts);
        assert_eq!(back.weblcds_port, 9123);
    }
}

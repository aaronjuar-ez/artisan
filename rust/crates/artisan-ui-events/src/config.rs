//! The Config tab of the Events dialog, without egui: the four event type names and the event
//! display and annotation settings that the tab edits, with Python's defaults and the keys they
//! are stored under.
//!
//! Line numbers refer to `src/artisanlib/events.py` (`EventsDlg`, the Config tab and
//! `updatetypes`) unless noted. The settings keys are those `main.py` reads in `settingsLoad` and
//! writes in `saveAllSettings`; the group is `events` except where a field says otherwise.

use artisan_settings::Settings;

/// The number of event types with an editable name (`etype0` to `etype3`). Type 5 is always `--`.
pub const ETYPE_NAME_COUNT: usize = 4;
/// The number of event types in the Config tab, with the fixed `--` as type 5.
pub const ETYPE_COUNT: usize = 5;

/// The default names of types 1 to 5 (`etypesdefault`, `canvas.py:1421`). The names are
/// translated in Python; the port keeps the English.
pub const DEFAULT_ETYPE_NAMES_ALL: [&str; ETYPE_COUNT] = ["Air", "Drum", "Damper", "Burner", "--"];
/// The alternative default names (`alt_etypesdefault`, `canvas.py:1428`), used for a type whose
/// `default_etypes_set` flag is set.
pub const ALT_ETYPE_NAMES_ALL: [&str; ETYPE_COUNT] = ["Fan", "Drum", "Cooling", "Heater", "--"];

/// The fewest and most characters of an event description (`eventslabelschars` spin box,
/// `events.py:320`, range 1 to 20).
pub const EVENT_LABEL_CHARS_MIN: i64 = 1;
pub const EVENT_LABEL_CHARS_MAX: i64 = 20;
/// The most seconds of the CHARGE timer (`chargeTimerSpinner.setRange(0,60)`).
pub const CHARGE_TIMER_MAX: i64 = 60;

/// The Markers combo, as `barstyles` lists it (`events.py:329`). Position 0 is blank, which
/// means "no event display" (`eventsshowflag` 0).
pub const BAR_STYLE_LABELS: [&str; 6] = ["", "Flag", "Bar", "Step", "Step+", "Combo"];

/// The sensitivity combos of CHARGE and DROP (`autoEventModes`, `events.py:595`).
pub const AUTO_MODE_LABELS: [&str; 2] = ["Standard", "Sensitive"];

/// The Config tab's values, as Python keeps them on `aw.qmc`.
///
/// Fields that are checkboxes are `bool`. Python stores them as 0 or 1 (or as the checkbox's
/// `bool`), and [`EventsConfig::from_settings`] reads any non-zero value as on. Fields that are
/// spin boxes or combo boxes keep the number they hold, clamped as the widget shows it; see
/// [`EventsConfig::normalised`].
#[derive(Debug, Clone, PartialEq)]
pub struct EventsConfig {
    /// The names of types 1 to 4 (`etypes[0..4]`). Each is non-empty when stored, see
    /// [`etype_names_are_storable`].
    pub etype_names: [String; ETYPE_NAME_COUNT],
    /// `default_etypes_set`: for each type, whether its default name is the alternative one.
    /// Only the first four entries matter for names; the fifth is kept for the file.
    pub default_etypes_set: [bool; ETYPE_COUNT],
    /// `showEtypes`: which types are drawn (`showEtype1` to `showEtype5`).
    pub show_etypes: [bool; ETYPE_COUNT],
    /// `eventsshowflag`: whether events are drawn at all. Off is the blank Markers position.
    pub show_events: bool,
    /// `eventsGraphflag`: the Markers style, 0 Flag, 1 Bar, 2 Step, 3 Step+, 4 Combo. Kept as
    /// stored; see [`bar_style_index`] for a value outside 0 to 4.
    pub graph_style: i64,
    /// `clampEvents` (Snap): custom events are drawn on the temperature scale.
    pub clamp_events: bool,
    /// `renderEventsDescr` (Descr.): descriptions are drawn instead of type and value tags.
    pub render_events_descr: bool,
    /// `eventslabelschars`: the most characters of a description, 1 to 20.
    pub events_label_chars: i64,
    /// `annotationsflag` (Annotations): the event annotations on the curves.
    pub annotations_flag: bool,
    /// `showeventsonbt` (Show on BT): type 5 flags anchor on BT.
    pub show_events_on_bt: bool,
    /// `eventsbuttonflag` (Event Button): the button that records events during a roast.
    pub event_button: bool,
    /// `chargeTimerFlag` (Timer, key `chargeTimer`): counts down from START to CHARGE.
    pub charge_timer: bool,
    /// `chargeTimerPeriod`: seconds from START to CHARGE, 0 to 60.
    pub charge_timer_period: i64,
    /// `autoChargeFlag` (CHARGE, key `autoCharge`): marks CHARGE automatically.
    pub auto_charge: bool,
    /// `autoDropFlag` (DROP, key `autoDrop`): marks DROP automatically.
    pub auto_drop: bool,
    /// `autoChargeMode`: 0 Standard, 1 Sensitive.
    pub auto_charge_mode: i64,
    /// `autoDropMode`: 0 Standard, 1 Sensitive.
    pub auto_drop_mode: i64,
    /// `markTPflag` (TP, key `markTP`): a marker at the turning point.
    pub mark_tp: bool,
    /// `showmet` (MET, group `ExtrasMoreInfo`): a marker at the maximum ET between TP and DROP.
    pub show_met: bool,
    /// `showtimeguide` (Time Guide, group `ExtrasMoreInfo`): a vertical line at the current time.
    pub show_time_guide: bool,
}

impl Default for EventsConfig {
    /// Python's defaults: `canvas.py` (`eventsGraphflag` 2, `eventsshowflag` 1, `annotationsflag`
    /// 1, `autoChargeFlag` and `autoDropFlag` True, `markTPflag` True, `showtimeguide` True and
    /// the rest False or 0), `main.py:1703` (`eventsbuttonflag` 0) and the default type names.
    fn default() -> Self {
        Self {
            etype_names: default_etype_names(&[false; ETYPE_COUNT]),
            default_etypes_set: [false; ETYPE_COUNT],
            show_etypes: [true; ETYPE_COUNT],
            show_events: true,
            graph_style: 2,
            clamp_events: false,
            render_events_descr: false,
            events_label_chars: 6,
            annotations_flag: true,
            show_events_on_bt: false,
            event_button: false,
            charge_timer: false,
            charge_timer_period: 0,
            auto_charge: true,
            auto_drop: true,
            auto_charge_mode: 0,
            auto_drop_mode: 0,
            mark_tp: true,
            show_met: false,
            show_time_guide: true,
        }
    }
}

/// The default name of type `index` (0 to 4): the alternative name when its flag in
/// `default_etypes_set` is set, else the standard one (`get_etype_default`, `canvas.py:2625`).
pub fn etype_default(index: usize, default_etypes_set: &[bool; ETYPE_COUNT]) -> String {
    let names = if default_etypes_set[index] { ALT_ETYPE_NAMES_ALL } else { DEFAULT_ETYPE_NAMES_ALL };
    names[index].to_owned()
}

/// The default names of types 1 to 4 for `default_etypes_set` (`get_etypes_defaults`,
/// `canvas.py:2629`, without the fixed fifth entry).
pub fn default_etype_names(default_etypes_set: &[bool; ETYPE_COUNT]) -> [String; ETYPE_NAME_COUNT] {
    [0, 1, 2, 3].map(|i| etype_default(i, default_etypes_set))
}

/// Whether a set of names can be saved (`updatetypes`, `events.py:3772`): every name must be
/// non-empty. Python tests `len(text)`, so a name of spaces is accepted, and nothing is trimmed.
pub fn etype_names_are_storable(names: &[String]) -> bool {
    names.iter().all(|name| !name.is_empty())
}

/// The position of the Markers combo for the stored style (`events.py:341-344`). Off is blank
/// (position 0); on, the combo shows `graph_style` + 1. A style outside 0 to 4 is not in the
/// combo, so the combo shows blank, as Qt keeps its position when `setCurrentIndex` is given a
/// position past the list.
pub fn bar_style_index(show_events: bool, graph_style: i64) -> usize {
    if !show_events || !(0..=4).contains(&graph_style) {
        0
    } else {
        // `graph_style` is 0 to 4 here, so the position is 1 to 5.
        usize::try_from(graph_style + 1).unwrap_or(0)
    }
}

/// The Snap checkbox is enabled for the styles 2 to 4 (Step, Step+, Combo), as the dialog
/// enables it (`events.py:326-327`, `3399-3402`). For Flag and Bar it is disabled and keeps its value.
pub fn clamp_enabled(graph_style: i64) -> bool {
    (2..=4).contains(&graph_style)
}

impl EventsConfig {
    /// Sets the Markers combo to `position` (`eventsGraphTypeflagChanged`, `events.py:3397-3409`).
    /// Position 0 turns the events off and sets the style to 0. Positions 1 to 5 turn them on
    /// with style `position - 1`. Returns `false` for a position past the combo.
    pub fn set_bar_style_index(&mut self, position: usize) -> bool {
        match position {
            0 => {
                self.show_events = false;
                self.graph_style = 0;
                true
            }
            1..=5 => {
                self.show_events = true;
                self.graph_style = i64::try_from(position).unwrap_or(1) - 1;
                true
            }
            _ => false,
        }
    }

    /// The values as the widgets hold them when Apply saves them (`updatetypes`,
    /// `events.py:3757-3769`):
    ///
    /// * the label length and the CHARGE timer are kept in their spin box ranges;
    /// * an auto mode other than 0 or 1 is saved as 0 (Standard), the combo's first position,
    ///   because Qt ignores the out-of-range `setCurrentIndex`.
    ///
    /// The Markers style is kept as stored. Python saves that combo at once, not on OK, and
    /// shows a value outside it as blank without changing it.
    pub fn normalised(mut self) -> Self {
        self.events_label_chars = self.events_label_chars.clamp(EVENT_LABEL_CHARS_MIN, EVENT_LABEL_CHARS_MAX);
        self.charge_timer_period = self.charge_timer_period.clamp(0, CHARGE_TIMER_MAX);
        if !(0..=1).contains(&self.auto_charge_mode) {
            self.auto_charge_mode = 0;
        }
        if !(0..=1).contains(&self.auto_drop_mode) {
            self.auto_drop_mode = 0;
        }
        self
    }

    /// Reads the Config tab's settings from a settings file, as `settingsLoad` does.
    ///
    /// * `events/default_etypes_set` first, then `events/etypes`. A stored name of `''` loads as
    ///   the default of its type, and a missing `etypes` key loads the defaults (`main.py:18226-18237`).
    /// * `events/autoChargeDrop`, the old single key for both auto marks. It applies only where
    ///   `autoCharge` and `autoDrop` are missing (`main.py:18245-18253`).
    /// * `ExtrasMoreInfo/showmet` and `ExtrasMoreInfo/showtimeguide` (`main.py:19486`, `19494`).
    ///
    /// The spin boxes are clamped as the dialog shows them, so a stored value outside its range
    /// loads as the nearest value in range.
    pub fn from_settings(settings: &Settings) -> Self {
        let defaults = Self::default();

        let set_flags = settings.get_i64_list("events/default_etypes_set", &[0; ETYPE_COUNT]);
        let mut default_etypes_set = [false; ETYPE_COUNT];
        for (i, flag) in default_etypes_set.iter_mut().enumerate() {
            *flag = set_flags.get(i).copied().unwrap_or(0) != 0;
        }

        let mut etype_names = default_etype_names(&default_etypes_set);
        if settings.contains("events/etypes") {
            let stored = settings.get_str_list("events/etypes", &[]);
            for (i, name) in etype_names.iter_mut().enumerate() {
                if let Some(text) = stored.get(i).filter(|s| !s.is_empty()) {
                    name.clone_from(text);
                }
            }
        }

        let shown = settings.get_bool_list("events/showEtypes", &[true; ETYPE_COUNT]);
        let mut show_etypes = [true; ETYPE_COUNT];
        for (i, flag) in show_etypes.iter_mut().enumerate() {
            *flag = shown.get(i).copied().unwrap_or(true);
        }

        // The old key: when present, it sets both auto marks unless their own keys are stored.
        let legacy = settings
            .contains("events/autoChargeDrop")
            .then(|| settings.get_bool("events/autoChargeDrop", false));
        let fallback = legacy.unwrap_or(defaults.auto_charge);

        Self {
            etype_names,
            default_etypes_set,
            show_etypes,
            show_events: settings.get_i64("events/eventsshowflag", 1) != 0,
            graph_style: settings.get_i64("events/eventsGraphflag", defaults.graph_style),
            clamp_events: settings.get_bool("events/clampEvents", defaults.clamp_events),
            render_events_descr: settings.get_bool("events/renderEventsDescr", defaults.render_events_descr),
            events_label_chars: settings.get_i64("events/eventslabelschars", defaults.events_label_chars),
            annotations_flag: settings.get_i64("events/annotationsflag", 1) != 0,
            show_events_on_bt: settings.get_bool("events/showeventsonbt", defaults.show_events_on_bt),
            event_button: settings.get_i64("events/eventsbuttonflag", 0) != 0,
            charge_timer: settings.get_bool("events/chargeTimer", defaults.charge_timer),
            charge_timer_period: settings.get_i64("events/chargeTimerPeriod", defaults.charge_timer_period),
            auto_charge: settings.get_bool("events/autoCharge", fallback),
            auto_drop: settings.get_bool("events/autoDrop", fallback),
            auto_charge_mode: settings.get_i64("events/autoChargeMode", defaults.auto_charge_mode),
            auto_drop_mode: settings.get_i64("events/autoDropMode", defaults.auto_drop_mode),
            mark_tp: settings.get_bool("events/markTP", defaults.mark_tp),
            show_met: settings.get_bool("ExtrasMoreInfo/showmet", defaults.show_met),
            show_time_guide: settings.get_bool("ExtrasMoreInfo/showtimeguide", defaults.show_time_guide),
        }
        .normalised()
    }

    /// Writes the Config tab's settings, as `saveAllSettings` does with no defaults to compare
    /// against (every key is written).
    ///
    /// `events/etypes` holds `''` for the names equal to their defaults, and the key is removed
    /// when all four names are at their defaults (`main.py:20318-20328`).
    pub fn write_settings(&self, settings: &mut Settings) {
        settings.set_i64_list(
            "events/default_etypes_set",
            &self.default_etypes_set.map(i64::from),
        );
        let defaults = default_etype_names(&self.default_etypes_set);
        if (0..ETYPE_NAME_COUNT).any(|i| self.etype_names[i] != defaults[i]) {
            // Python writes all five entries (`self.qmc.etypes[:]`): the fixed `--` is at its
            // default, so it is the blank fifth entry.
            let mut stored: Vec<String> = (0..ETYPE_NAME_COUNT)
                .map(|i| {
                    if self.etype_names[i] == defaults[i] {
                        String::new()
                    } else {
                        self.etype_names[i].clone()
                    }
                })
                .collect();
            stored.push(String::new());
            settings.set_str_list("events/etypes", &stored);
        } else {
            settings.remove("events/etypes");
        }
        settings.set_bool_list("events/showEtypes", &self.show_etypes);
        settings.set_i64("events/eventsshowflag", i64::from(self.show_events));
        settings.set_i64("events/eventsGraphflag", self.graph_style);
        settings.set_bool("events/clampEvents", self.clamp_events);
        settings.set_bool("events/renderEventsDescr", self.render_events_descr);
        settings.set_i64("events/eventslabelschars", self.events_label_chars);
        settings.set_i64("events/annotationsflag", i64::from(self.annotations_flag));
        settings.set_bool("events/showeventsonbt", self.show_events_on_bt);
        settings.set_i64("events/eventsbuttonflag", i64::from(self.event_button));
        settings.set_bool("events/chargeTimer", self.charge_timer);
        settings.set_i64("events/chargeTimerPeriod", self.charge_timer_period);
        settings.set_bool("events/autoCharge", self.auto_charge);
        settings.set_bool("events/autoDrop", self.auto_drop);
        settings.set_i64("events/autoChargeMode", self.auto_charge_mode);
        settings.set_i64("events/autoDropMode", self.auto_drop_mode);
        settings.set_bool("events/markTP", self.mark_tp);
        settings.set_bool("ExtrasMoreInfo/showmet", self.show_met);
        settings.set_bool("ExtrasMoreInfo/showtimeguide", self.show_time_guide);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_events::event::DEFAULT_EVENT_TYPE_NAMES;

    #[test]
    fn default_names_are_the_shared_defaults() {
        let shared = DEFAULT_EVENT_TYPE_NAMES;
        assert_eq!(DEFAULT_ETYPE_NAMES_ALL, shared, "the same names as artisan-events");
        assert_eq!(EventsConfig::default().etype_names, ["Air", "Drum", "Damper", "Burner"]);
    }

    #[test]
    fn defaults_match_python() {
        let c = EventsConfig::default();
        assert_eq!(c.show_etypes, [true; 5]);
        assert!(c.show_events, "eventsshowflag 1");
        assert_eq!(c.graph_style, 2, "Step");
        assert!(!c.clamp_events);
        assert!(!c.render_events_descr);
        assert_eq!(c.events_label_chars, 6);
        assert!(c.annotations_flag, "annotationsflag 1");
        assert!(!c.show_events_on_bt);
        assert!(!c.event_button, "eventsbuttonflag 0");
        assert!(!c.charge_timer);
        assert_eq!(c.charge_timer_period, 0);
        assert!(c.auto_charge && c.auto_drop, "auto marks on");
        assert_eq!((c.auto_charge_mode, c.auto_drop_mode), (0, 0));
        assert!(c.mark_tp, "markTPflag True");
        assert!(!c.show_met);
        assert!(c.show_time_guide, "showtimeguide True");
    }

    #[test]
    fn blank_name_is_refused_but_whitespace_is_accepted() {
        let names = |v: [&str; 4]| v.map(str::to_owned).to_vec();
        assert!(etype_names_are_storable(&names(["Air", "Drum", "Damper", "Burner"])));
        assert!(!etype_names_are_storable(&names(["Air", "", "Damper", "Burner"])));
        assert!(etype_names_are_storable(&names([" ", "x", "y", "z"])), "len() > 0, nothing trimmed");
    }

    #[test]
    fn default_name_depends_on_the_alternative_flag() {
        let mut set = [false; 5];
        assert_eq!(etype_default(0, &set), "Air");
        set[0] = true;
        assert_eq!(etype_default(0, &set), "Fan");
        assert_eq!(etype_default(1, &set), "Drum", "Drum is the same in both sets");
        assert_eq!(etype_default(4, &set), "--");
        assert_eq!(default_etype_names(&set), ["Fan", "Drum", "Damper", "Burner"]);
    }

    #[test]
    fn markers_combo_positions_map_to_style_and_show_flag() {
        assert_eq!(bar_style_index(false, 2), 0, "off is blank whatever the style");
        assert_eq!(bar_style_index(true, 0), 1, "Flag");
        assert_eq!(bar_style_index(true, 1), 2, "Bar");
        assert_eq!(bar_style_index(true, 2), 3, "Step");
        assert_eq!(bar_style_index(true, 3), 4, "Step+");
        assert_eq!(bar_style_index(true, 4), 5, "Combo");
        assert_eq!(bar_style_index(true, 5), 0, "a style past the combo shows blank");
        assert_eq!(bar_style_index(true, -1), 0);
    }

    #[test]
    fn choosing_the_blank_position_turns_events_off_with_style_zero() {
        let mut c = EventsConfig { graph_style: 3, ..EventsConfig::default() };
        assert!(c.set_bar_style_index(0));
        assert_eq!((c.show_events, c.graph_style), (false, 0));
        assert!(c.set_bar_style_index(5));
        assert_eq!((c.show_events, c.graph_style), (true, 4));
        assert!(!c.set_bar_style_index(6), "past the combo");
        assert_eq!((c.show_events, c.graph_style), (true, 4));
    }

    #[test]
    fn snap_is_enabled_for_step_step_plus_and_combo_only() {
        let enabled: Vec<bool> = (0..=4).map(clamp_enabled).collect();
        assert_eq!(enabled, [false, false, true, true, true]);
    }

    #[test]
    fn spin_boxes_and_modes_are_kept_in_range_on_apply() {
        let c = EventsConfig {
            events_label_chars: 40,
            charge_timer_period: -3,
            auto_charge_mode: 2,
            auto_drop_mode: 1,
            ..EventsConfig::default()
        }
        .normalised();
        assert_eq!(c.events_label_chars, EVENT_LABEL_CHARS_MAX);
        assert_eq!(c.charge_timer_period, 0);
        assert_eq!(c.auto_charge_mode, 0, "an unknown mode is saved as Standard");
        assert_eq!(c.auto_drop_mode, 1);
        let low = EventsConfig { events_label_chars: 0, charge_timer_period: 90, ..EventsConfig::default() }.normalised();
        assert_eq!((low.events_label_chars, low.charge_timer_period), (1, 60));
    }

    #[test]
    fn graph_style_is_kept_as_stored() {
        let c = EventsConfig { graph_style: 9, ..EventsConfig::default() }.normalised();
        assert_eq!(c.graph_style, 9, "the Markers combo saves at once, not on Apply");
    }

    #[test]
    fn default_settings_write_no_etypes_key_and_read_back_equal() {
        let mut settings = Settings::new();
        EventsConfig::default().write_settings(&mut settings);
        assert!(!settings.contains("events/etypes"), "all names are defaults: the key is removed");
        assert_eq!(EventsConfig::from_settings(&settings), EventsConfig::default());
    }

    #[test]
    fn changed_names_are_written_with_blanks_for_the_defaults() {
        let mut c = EventsConfig::default();
        c.etype_names[1] = "Fan Drum".to_owned();
        let mut settings = Settings::new();
        c.write_settings(&mut settings);
        assert_eq!(settings.get_str_list("events/etypes", &[]), ["", "Fan Drum", "", "", ""]);
        assert_eq!(EventsConfig::from_settings(&settings).etype_names, c.etype_names);
    }

    #[test]
    fn blank_stored_names_load_as_the_default_of_their_type() {
        let mut settings = Settings::new();
        settings.set_i64_list("events/default_etypes_set", &[0, 0, 1, 0, 0]);
        settings.set_str_list("events/etypes", &["".to_owned(), "Mill".to_owned(), "".to_owned(), "".to_owned()]);
        let c = EventsConfig::from_settings(&settings);
        assert_eq!(c.etype_names, ["Air", "Mill", "Cooling", "Burner"]);
    }

    #[test]
    fn a_short_stored_name_list_is_filled_with_defaults() {
        let mut settings = Settings::new();
        settings.set_str_list("events/etypes", &["Heat".to_owned()]);
        let c = EventsConfig::from_settings(&settings);
        assert_eq!(c.etype_names, ["Heat", "Drum", "Damper", "Burner"]);
    }

    #[test]
    fn legacy_auto_key_sets_both_marks_until_their_own_keys_exist() {
        let mut only_legacy = Settings::new();
        only_legacy.set_bool("events/autoChargeDrop", false);
        let c = EventsConfig::from_settings(&only_legacy);
        assert!(!c.auto_charge && !c.auto_drop);

        let mut mixed = only_legacy.clone();
        mixed.set_bool("events/autoDrop", true);
        let m = EventsConfig::from_settings(&mixed);
        assert!(!m.auto_charge, "autoCharge falls back to the legacy key");
        assert!(m.auto_drop, "autoDrop has its own key");

        let mut none = Settings::new();
        none.set_bool("events/autoCharge", false);
        let n = EventsConfig::from_settings(&none);
        assert!(!n.auto_charge);
        assert!(n.auto_drop, "no legacy key: the default is on");
    }

    #[test]
    fn stored_flags_load_as_checkboxes_and_write_back_as_0_or_1() {
        let mut settings = Settings::new();
        settings.set_i64("events/annotationsflag", 2);
        settings.set_i64("events/eventsshowflag", 0);
        let c = EventsConfig::from_settings(&settings);
        assert!(c.annotations_flag);
        assert!(!c.show_events);
        let mut out = Settings::new();
        c.write_settings(&mut out);
        assert_eq!(out.get_i64("events/annotationsflag", -1), 1);
        assert_eq!(out.get_i64("events/eventsshowflag", -1), 0);
    }

    #[test]
    fn show_flags_are_kept_for_five_types_and_default_when_missing() {
        let mut settings = Settings::new();
        settings.set_bool_list("events/showEtypes", &[false, true]);
        let c = EventsConfig::from_settings(&settings);
        assert_eq!(c.show_etypes, [false, true, true, true, true]);
    }

    #[test]
    fn view_keys_are_the_ones_app_settings_reads() {
        let mut settings = Settings::new();
        settings.set_i64("events/eventsbuttonflag", 1);
        settings.set_i64("events/eventslabelschars", 9);
        settings.set_bool("events/showeventsonbt", true);
        let c = EventsConfig::from_settings(&settings);
        let app = artisan_settings::AppSettings::from_settings(&settings);
        assert_eq!(app.events_button_flag, 1);
        assert!(c.event_button);
        assert_eq!(app.events_label_chars, 9);
        assert_eq!(c.events_label_chars, 9);
        assert_eq!(app.show_events_on_bt, c.show_events_on_bt);
    }

    #[test]
    fn the_extras_flags_live_in_their_own_group() {
        let mut settings = Settings::new();
        settings.set_bool("ExtrasMoreInfo/showmet", true);
        settings.set_bool("ExtrasMoreInfo/showtimeguide", false);
        let c = EventsConfig::from_settings(&settings);
        assert!(c.show_met);
        assert!(!c.show_time_guide);
        assert!(!settings.contains("events/showmet"));
    }
}

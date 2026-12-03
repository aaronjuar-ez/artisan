//! Checks the Config tab against Python's output (tests/gen_config_reference.py and
//! tests/fixtures/python_config.json).
//!
//! * The defaults of [`EventsConfig`] are Python's `canvas.py` and `main.py` values.
//! * The default names, and the names `settingsLoad` gives for each stored `etypes` list, are the
//!   same as `get_etype_default` and the `settingsLoad` statement give.
//! * The `etypes` list `saveAllSettings` writes, or removes, is the one [`EventsConfig`] writes.
//! * Apply keeps the names only when none is blank, as `updatetypes` does.
//! * The Markers combo and the Snap box follow `EventsDlg.__init__` and
//!   `eventsGraphTypeflagChanged`.
//! * The settings keys and groups are the ones `main.py` saves and loads.

use artisan_settings::Settings;
use artisan_ui_events::config::{
    bar_style_index, clamp_enabled, default_etype_names, etype_default, etype_names_are_storable,
    EventsConfig,
};
use serde_json::Value as J;

const REFERENCE: &str = include_str!("fixtures/python_config.json");

fn reference() -> J {
    serde_json::from_str(REFERENCE).expect("python_config.json parses")
}

fn strings(v: &J) -> Vec<String> {
    v.as_array()
        .expect("list")
        .iter()
        .map(|x| x.as_str().expect("string").to_owned())
        .collect()
}

fn bools(v: &J) -> Vec<bool> {
    v.as_array().expect("list").iter().map(|x| x.as_bool().expect("bool")).collect()
}

fn flags(v: &J) -> [bool; 5] {
    let items: Vec<i64> = v.as_array().expect("list").iter().map(|x| x.as_i64().expect("int")).collect();
    std::array::from_fn(|i| items[i] != 0)
}

fn int(v: &J) -> i64 {
    v.as_i64().expect("int")
}

fn opt_strings(v: &J) -> Option<Vec<String>> {
    if v.is_null() { None } else { Some(strings(v)) }
}

fn cases(r: &J, group: &str) -> Vec<J> {
    r[group].as_array().expect("list").clone()
}

#[test]
fn defaults_match_python() {
    let r = reference();
    let d = &r["defaults"];
    let c = EventsConfig::default();
    assert_eq!(c.graph_style, int(&d["eventsGraphflag"]));
    assert_eq!(c.show_events, int(&d["eventsshowflag"]) != 0);
    assert_eq!(c.clamp_events, d["clampEvents"].as_bool().unwrap());
    assert_eq!(c.render_events_descr, d["renderEventsDescr"].as_bool().unwrap());
    assert_eq!(c.events_label_chars, int(&d["eventslabelschars"]));
    assert_eq!(c.annotations_flag, int(&d["annotationsflag"]) != 0);
    assert_eq!(c.show_events_on_bt, d["showeventsonbt"].as_bool().unwrap());
    assert_eq!(c.show_etypes.to_vec(), bools(&d["showEtypes"]));
    assert_eq!(c.charge_timer, d["chargeTimerFlag"].as_bool().unwrap());
    assert_eq!(c.charge_timer_period, int(&d["chargeTimerPeriod"]));
    assert_eq!(c.auto_charge, d["autoChargeFlag"].as_bool().unwrap());
    assert_eq!(c.auto_drop, d["autoDropFlag"].as_bool().unwrap());
    assert_eq!(c.auto_charge_mode, int(&d["autoChargeMode"]));
    assert_eq!(c.auto_drop_mode, int(&d["autoDropMode"]));
    assert_eq!(c.mark_tp, d["markTPflag"].as_bool().unwrap());
    assert_eq!(c.show_met, d["showmet"].as_bool().unwrap());
    assert_eq!(c.show_time_guide, d["showtimeguide"].as_bool().unwrap());
    assert_eq!(c.event_button, int(&d["eventsbuttonflag"]) != 0);
    let etypes = strings(&d["etypes"]);
    assert_eq!(c.etype_names.to_vec(), etypes[..4].to_vec());
    assert_eq!(strings(&d["etypesdefault"]), etypes, "the standard names");
    assert_eq!(
        strings(&d["alt_etypesdefault"]),
        ["Fan", "Drum", "Cooling", "Heater", "--"],
        "the alternative names"
    );
    assert_eq!(flags(&d["default_etypes_set"]), [false; 5]);
}

#[test]
fn default_names_follow_the_alternative_flags() {
    let r = reference();
    for case in cases(&r, "default_names") {
        let set = flags(&case["default_etypes_set"]);
        let defaults = strings(&case["defaults"]);
        assert_eq!(default_etype_names(&set).to_vec(), defaults[..4].to_vec(), "{case}");
        for (i, name) in strings(&case["per_type"]).iter().enumerate() {
            assert_eq!(&etype_default(i, &set), name, "{case}: type {i}");
        }
    }
}

#[test]
fn stored_names_load_as_settingsload_loads_them() {
    let r = reference();
    for case in cases(&r, "load") {
        let mut settings = Settings::new();
        let set: Vec<i64> = flags(&case["default_etypes_set"]).iter().map(|b| i64::from(*b)).collect();
        settings.set_i64_list("events/default_etypes_set", &set);
        if let Some(stored) = opt_strings(&case["stored"]) {
            settings.set_str_list("events/etypes", &stored);
        }
        let loaded = EventsConfig::from_settings(&settings);

        // Python's list, as `settingsLoad` leaves it. A list shorter than four names is padded
        // with the defaults here; Python leaves it short (a broken state the port does not keep).
        let py = strings(&case["etypes"]);
        let set = flags(&case["default_etypes_set"]);
        let expected: Vec<String> = (0..4)
            .map(|i| py.get(i).cloned().unwrap_or_else(|| etype_default(i, &set)))
            .collect();
        assert_eq!(loaded.etype_names.to_vec(), expected, "{case}");
    }
}

#[test]
fn saved_names_match_saveallsettings() {
    let r = reference();
    for case in cases(&r, "save") {
        let names = strings(&case["etypes"]);
        let set = flags(&case["default_etypes_set"]);
        let config = EventsConfig {
            etype_names: [names[0].clone(), names[1].clone(), names[2].clone(), names[3].clone()],
            default_etypes_set: set,
            ..EventsConfig::default()
        };
        let mut settings = Settings::new();
        config.write_settings(&mut settings);
        let removed = case["removed"].as_bool().unwrap();
        assert_eq!(!settings.contains("events/etypes"), removed, "{case}");
        if let Some(written) = opt_strings(&case["written"]) {
            assert_eq!(settings.get_str_list("events/etypes", &[]), written, "{case}");
        }
        // What is written reads back as the same names.
        assert_eq!(EventsConfig::from_settings(&settings).etype_names, config.etype_names, "{case}");
    }
}

#[test]
fn apply_keeps_the_names_only_when_none_is_blank() {
    let r = reference();
    for case in cases(&r, "names_block") {
        let typed = strings(&case["typed"]);
        let saved = case["messages"]
            .as_array()
            .expect("list")
            .iter()
            .any(|m| m == "Event configuration saved");
        assert_eq!(etype_names_are_storable(&typed), saved, "{case}");
        let expected = if saved {
            typed.clone()
        } else {
            vec!["Air".to_owned(), "Drum".into(), "Damper".into(), "Burner".into()]
        };
        assert_eq!(strings(&case["etypes"]), expected, "{case}");
        assert_eq!(case["closed"].as_bool().unwrap(), saved, "the dialog closes only when saved");
        assert_eq!(case["redraws"].as_i64().unwrap(), i64::from(saved), "{case}");
    }
}

#[test]
fn markers_combo_positions_follow_python() {
    let r = reference();
    for case in cases(&r, "bar_init") {
        let show = int(&case["show"]) != 0;
        let graph = int(&case["graph"]);
        assert_eq!(bar_style_index(show, graph) as i64, int(&case["position"]), "{case}");
        // Snap is only set disabled at start-up when the style is outside 2 to 4; otherwise it
        // keeps its enabled default.
        let snap = case["snap_enabled"].as_bool().unwrap_or(true);
        assert_eq!(clamp_enabled(graph), snap, "{case}");
    }
    for case in cases(&r, "bar_change") {
        let mut config = EventsConfig {
            show_events: int(&case["show"]) != 0,
            graph_style: int(&case["graph"]),
            ..EventsConfig::default()
        };
        assert!(config.set_bar_style_index(int(&case["position"]) as usize), "{case}");
        assert_eq!(config.show_events, int(&case["result_show"]) != 0, "{case}");
        assert_eq!(config.graph_style, int(&case["result_graph"]), "{case}");
        assert_eq!(clamp_enabled(config.graph_style), case["snap_enabled"].as_bool().unwrap(), "{case}");
    }
}

#[test]
fn settings_keys_and_groups_match_main_py() {
    let r = reference();
    let config = EventsConfig {
        etype_names: ["Heat".into(), "Fan".into(), "Mix".into(), "Cool".into()],
        ..EventsConfig::default()
    };
    let mut settings = Settings::new();
    config.write_settings(&mut settings);
    let mut written: Vec<String> = settings.iter().map(|(k, _)| k.to_owned()).collect();
    written.sort();

    let mut expected: Vec<String> = cases(&r, "keys")
        .iter()
        .map(|k| {
            let group = k["save_group"].as_str().expect("saved by saveAllSettings");
            assert_eq!(k["load_group"], k["save_group"], "{k}: loaded from the same group");
            format!("{group}/{}", k["key"].as_str().unwrap())
        })
        .collect();
    expected.sort();
    assert_eq!(written, expected);
}

//! Checks the energy statistics line (`statisticsmode` 2 and 3) against the text Python writes,
//! recorded by tests/reference/gen_energy_line_cases.py from `tgraphcanvas.writecharacteristics`
//! and `calcEnergyuse` in canvas.py. The base profile and the case overrides are those of
//! energy_reference.rs; the expected labels are in tests/fixtures/energy_line_expected.txt, a
//! Python literal parsed with artisan-pyliteral.
//!
//! The comparison is exact, character for character.

use artisan_pyliteral::{parse, Value};
use artisan_roast_properties::energy::EnergySettings;
use artisan_roast_properties::energy_line::{
    energy_statistics_line, EnergyLineLabels, EnergyLineMode, EnergyLineOptions,
};
use indexmap::IndexMap;

const BASE_PROFILE: &str = include_str!("fixtures/profile1_energy.txt");
const EXPECTED: &str = include_str!("fixtures/energy_line_expected.txt");

/// One recorded case.
struct Case {
    overrides: IndexMap<String, Value>,
    mode: EnergyLineMode,
    show: bool,
    result_unit: i64,
    locale: String,
    graph_font: i64,
    legacy_windows: bool,
    expected: Option<String>,
}

fn field<'a>(m: &'a IndexMap<String, Value>, key: &str) -> &'a Value {
    m.get(key).unwrap_or_else(|| panic!("fixture field {key} missing"))
}

fn decode_case(v: &Value) -> Case {
    let m = v.clone().into_str_map().expect("case is a dict");
    let overrides = field(&m, "overrides").clone().into_str_map().expect("overrides is a dict");
    let mode = match field(&m, "mode").as_i64().expect("mode is an int") {
        2 => EnergyLineMode::Total,
        3 => EnergyLineMode::Roast,
        other => panic!("unexpected statisticsmode {other}"),
    };
    Case {
        overrides,
        mode,
        show: field(&m, "show").as_bool().unwrap(),
        result_unit: field(&m, "result_unit").as_i64().unwrap(),
        locale: field(&m, "locale").as_str().unwrap().to_string(),
        graph_font: field(&m, "graph_font").as_i64().unwrap(),
        legacy_windows: field(&m, "legacy_windows").as_bool().unwrap(),
        expected: match field(&m, "expected") {
            Value::None => None,
            other => Some(other.as_str().expect("expected label is a str").to_string()),
        },
    }
}

fn cases() -> Vec<Case> {
    parse(EXPECTED)
        .expect("expected fixture parses")
        .as_seq()
        .expect("fixture is a list")
        .iter()
        .map(decode_case)
        .collect()
}

/// The profile of one case: the base profile with the case overrides applied.
fn case_profile(overrides: &IndexMap<String, Value>) -> IndexMap<String, Value> {
    let mut profile = parse(BASE_PROFILE).expect("base profile parses").into_str_map().expect("dict");
    for (key, value) in overrides {
        if let Some(idx) = key.strip_prefix("extratemp2_") {
            let idx: usize = idx.parse().expect("index");
            match profile.get_mut("extratemp2") {
                Some(Value::List(lists)) => lists[idx] = value.clone(),
                _ => panic!("extratemp2 is not a list"),
            }
        } else {
            profile.insert(key.clone(), value.clone());
        }
    }
    profile
}

#[test]
fn energy_line_matches_python() {
    let cases = cases();
    assert!(cases.len() >= 200, "fixture has {} cases", cases.len());
    let mut failures = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let profile = case_profile(&case.overrides);
        let mut settings = EnergySettings::default();
        settings.apply_profile(&profile).expect("settings load");
        let opts = EnergyLineOptions {
            show: case.show,
            mode: case.mode,
            result_unit: case.result_unit,
            locale: case.locale.clone(),
            graph_font: case.graph_font,
            legacy_windows: case.legacy_windows,
            labels: EnergyLineLabels::default(),
        };
        let got = energy_statistics_line(&profile, &settings, &opts);
        if got != case.expected {
            failures.push(format!(
                "case {i} (mode {:?}, unit {}, locale {}, font {}, legacy {}, show {}): {:?} vs python {:?}",
                case.mode, case.result_unit, case.locale, case.graph_font, case.legacy_windows,
                case.show, got, case.expected
            ));
        }
    }
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}

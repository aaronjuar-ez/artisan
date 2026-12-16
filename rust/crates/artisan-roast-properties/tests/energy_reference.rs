//! Checks the energy and CO2 calculations against values recorded from the Python sources
//! (tests/reference/gen_energy_cases.py). The base profile is the energy part of
//! src/test/data/profile1.alog; each case overrides the keys it changes. The expected values
//! are read from tests/fixtures/energy_expected.txt, a Python literal parsed with artisan-pyliteral.
//!
//! The comparison is exact: the Rust code performs the same floating point operations in the
//! same order as `calcEnergyuse` and `measureFromprofile`.

use artisan_pyliteral::{parse, Value};
use artisan_roast_properties::energy::{calc_energy_use, measure_from_profile, EnergyProfile, EnergySettings};
use indexmap::IndexMap;

const BASE_PROFILE: &str = include_str!("fixtures/profile1_energy.txt");
const EXPECTED: &str = include_str!("fixtures/energy_expected.txt");

/// One expected detail entry: load_pct, duration, btus, co2g, label, kind, source, sort order.
type ExpectedBtu = (f64, f64, f64, f64, String, i64, i64, i64);

/// One recorded case, decoded from the fixture.
struct Case {
    overrides: IndexMap<String, Value>,
    bean_weight: String,
    error: bool,
    metrics: Option<Vec<f64>>,
    btus: Vec<ExpectedBtu>,
    heat: Vec<f64>,
    cool: Vec<f64>,
    heat_duration: f64,
    cool_duration: f64,
}

fn field<'a>(m: &'a IndexMap<String, Value>, key: &str) -> &'a Value {
    m.get(key).unwrap_or_else(|| panic!("fixture field {key} missing"))
}

fn decode_case(v: &Value) -> Case {
    let m = v.clone().into_str_map().expect("case is a dict");
    let overrides = field(&m, "overrides").clone().into_str_map().expect("overrides is a dict");
    let btus = field(&m, "btus")
        .as_seq()
        .expect("btus list")
        .iter()
        .map(|e| {
            let f = e.as_seq().expect("btu tuple");
            (
                f[0].as_f64().unwrap(),
                f[1].as_f64().unwrap(),
                f[2].as_f64().unwrap(),
                f[3].as_f64().unwrap(),
                f[4].as_str().unwrap().to_string(),
                f[5].as_i64().unwrap(),
                f[6].as_i64().unwrap(),
                f[7].as_i64().unwrap(),
            )
        })
        .collect();
    Case {
        overrides,
        bean_weight: field(&m, "bean_weight").as_str().unwrap().to_string(),
        error: field(&m, "error").as_bool().unwrap(),
        metrics: match field(&m, "metrics") {
            Value::None => None,
            other => Some(other.as_f64_vec().expect("metrics list")),
        },
        btus,
        heat: field(&m, "heat").as_f64_vec().unwrap(),
        cool: field(&m, "cool").as_f64_vec().unwrap(),
        heat_duration: field(&m, "heat_duration").as_f64().unwrap(),
        cool_duration: field(&m, "cool_duration").as_f64().unwrap(),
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

fn load(case: &Case) -> (EnergySettings, EnergyProfile) {
    let profile = case_profile(&case.overrides);
    let mut settings = EnergySettings::default();
    settings.apply_profile(&profile).expect("settings load");
    let ep = EnergyProfile::from_profile(&profile).expect("profile load");
    (settings, ep)
}

#[test]
fn energy_matches_python() {
    let mut failures = Vec::new();
    for (i, case) in cases().iter().enumerate() {
        let (settings, ep) = load(case);
        let out = calc_energy_use(&settings, &ep, &case.bean_weight);

        if out.error.is_some() != case.error {
            failures.push(format!("case {i}: error {:?}, python error {}", out.error, case.error));
            continue;
        }
        match (&out.metrics, &case.metrics) {
            (None, None) => {}
            (Some(m), Some(want)) => {
                for (k, (key, got)) in m.entries().into_iter().enumerate() {
                    if got != want[k] {
                        failures.push(format!("case {i}: {key} = {got:?}, python {:?}", want[k]));
                    }
                }
            }
            (got, want) => failures.push(format!("case {i}: metrics {got:?} vs python {want:?}")),
        }
        if out.btu_list.len() != case.btus.len() {
            failures.push(format!("case {i}: {} entries, python {}", out.btu_list.len(), case.btus.len()));
            continue;
        }
        for (j, (e, want)) in out.btu_list.iter().zip(case.btus.iter()).enumerate() {
            let got = (
                e.load_pct,
                e.duration,
                e.btus,
                e.co2g,
                e.load_label.clone(),
                e.kind.code(),
                e.source_type,
                e.sort_order,
            );
            if got != *want {
                failures.push(format!("case {i} entry {j}: {got:?} vs python {want:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures[..failures.len().min(20)].join("\n"));
}

#[test]
fn measure_matches_python() {
    let mut failures = Vec::new();
    for (i, case) in cases().iter().enumerate() {
        let (settings, ep) = load(case);
        let m = measure_from_profile(&settings, &ep);
        if m.heat_energy.as_slice() != case.heat.as_slice() || m.cool_energy.as_slice() != case.cool.as_slice() {
            failures.push(format!(
                "case {i}: energies {:?} {:?} vs python {:?} {:?}",
                m.heat_energy, m.cool_energy, case.heat, case.cool
            ));
        }
        if m.heat_duration != case.heat_duration || m.cool_duration != case.cool_duration {
            failures.push(format!(
                "case {i}: durations {} {} vs python {} {}",
                m.heat_duration, m.cool_duration, case.heat_duration, case.cool_duration
            ));
        }
    }
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures[..failures.len().min(20)].join("\n"));
}

#[test]
fn settings_round_trip_through_profile() {
    let profile = case_profile(&IndexMap::new());
    let mut settings = EnergySettings::default();
    settings.apply_profile(&profile).unwrap();
    let mut written = IndexMap::new();
    settings.write_profile(&mut written);
    let mut reloaded = EnergySettings::default();
    reloaded.apply_profile(&written).unwrap();
    assert_eq!(settings, reloaded);
    assert_eq!(settings.loadratings, vec![17346.0, 746.0, 0.0, 0.0]);
    assert_eq!(settings.preheat_duration, 2100.0);
}

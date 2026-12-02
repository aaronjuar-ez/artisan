//! Checks the energy and CO2 calculations against values recorded from the Python sources
//! (tests/reference/gen_energy_cases.py). The base profile is the energy part of
//! src/test/data/profile1.alog; each case overrides the keys it changes.
//!
//! The comparison is exact: the Rust code performs the same floating point operations in the
//! same order as `calcEnergyuse` and `measureFromprofile`.

use artisan_pyliteral::{parse, Value};
use artisan_roast_properties::energy::{calc_energy_use, measure_from_profile, EnergyProfile, EnergySettings};
use indexmap::IndexMap;

pub struct EnergyCase {
    pub overrides: &'static str,
    pub bean_weight: &'static str,
    pub error: bool,
    pub metrics: Option<[f64; 21]>,
    pub btus: &'static [(f64, f64, f64, f64, &'static str, i64, i64, i64)],
    pub heat: [f64; 4],
    pub cool: [f64; 4],
    pub heat_duration: f64,
    pub cool_duration: f64,
}

include!("generated/energy_cases.rs");

const BASE_PROFILE: &str = include_str!("fixtures/profile1_energy.txt");

/// The profile of one case: the base profile with the case overrides applied.
fn case_profile(overrides: &str) -> IndexMap<String, Value> {
    let mut profile = parse(BASE_PROFILE).expect("base profile parses").into_str_map().expect("dict");
    let over = parse(overrides).expect("overrides parse").into_str_map().expect("dict");
    for (key, value) in over {
        if let Some(idx) = key.strip_prefix("extratemp2_") {
            let idx: usize = idx.parse().expect("index");
            match profile.get_mut("extratemp2") {
                Some(Value::List(lists)) => lists[idx] = value,
                _ => panic!("extratemp2 is not a list"),
            }
        } else {
            profile.insert(key, value);
        }
    }
    profile
}

#[test]
fn energy_matches_python() {
    let mut failures = Vec::new();
    for (i, case) in ENERGY_CASES.iter().enumerate() {
        let profile = case_profile(case.overrides);
        let mut settings = EnergySettings::default();
        settings.apply_profile(&profile).expect("settings load");
        let ep = EnergyProfile::from_profile(&profile).expect("profile load");
        let out = calc_energy_use(&settings, &ep, case.bean_weight);

        if out.error.is_some() != case.error {
            failures.push(format!("case {i}: error {:?}, python error {}", out.error, case.error));
            continue;
        }
        match (&out.metrics, case.metrics) {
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
            let got = (e.load_pct, e.duration, e.btus, e.co2g, e.load_label.as_str(), e.kind.code(), e.source_type, e.sort_order);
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
    for (i, case) in ENERGY_CASES.iter().enumerate() {
        let profile = case_profile(case.overrides);
        let mut settings = EnergySettings::default();
        settings.apply_profile(&profile).expect("settings load");
        let ep = EnergyProfile::from_profile(&profile).expect("profile load");
        let m = measure_from_profile(&settings, &ep);
        if m.heat_energy != case.heat || m.cool_energy != case.cool {
            failures.push(format!("case {i}: energies {:?} {:?} vs python {:?} {:?}", m.heat_energy, m.cool_energy, case.heat, case.cool));
        }
        if m.heat_duration != case.heat_duration || m.cool_duration != case.cool_duration {
            failures.push(format!("case {i}: durations {} {} vs python {} {}", m.heat_duration, m.cool_duration, case.heat_duration, case.cool_duration));
        }
    }
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures[..failures.len().min(20)].join("\n"));
}

#[test]
fn settings_round_trip_through_profile() {
    let profile = case_profile("{}");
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

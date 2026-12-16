//! Checks the cupping score, set-score, label normalisation and preset label lists against values
//! recorded from the Python `canvas.py` and `cup_profile.py` (tests/reference/gen_cupping_cases.py).

use artisan_roast_properties::cupping::{normalise_label, set_total_score, total_score, ARTISAN, C, CQI, COFFEE_GEEK, E, IIAC, INTELLIGENTSIA, SCA, SCAA, SWEET_MARIAS, WCRC};

include!("generated/cupping_cases.rs");

#[test]
fn presets_match_python() {
    let rust: [(&str, &[&str]); 11] = [
        ("artisanflavordefaultlabels", ARTISAN),
        ("SCAAflavordefaultlabels", SCAA),
        ("SCAflavordefaultlabels", SCA),
        ("CQIflavordefaultlabels", CQI),
        ("SweetMariasflavordefaultlabels", SWEET_MARIAS),
        ("Cflavordefaultlabels", C),
        ("Eflavordefaultlabels", E),
        ("coffeegeekflavordefaultlabels", COFFEE_GEEK),
        ("Intelligentsiaflavordefaultlabels", INTELLIGENTSIA),
        ("IstitutoInternazionaleAssaggiatoriCaffe", IIAC),
        ("WorldCoffeeRoastingChampionship", WCRC),
    ];
    assert_eq!(rust.len(), PRESET_LABELS_PY.len());
    for ((name, labels), (py_name, py_labels)) in rust.iter().zip(PRESET_LABELS_PY) {
        assert_eq!(name, py_name);
        assert_eq!(labels, py_labels, "preset {name}");
    }
}

#[test]
fn total_score_matches_python() {
    for (flavors, corr, want) in SCORE_CASES {
        let got = total_score(flavors, *corr);
        assert_eq!(got, *want, "flavors={flavors:?} correction={corr}");
    }
}

#[test]
fn set_total_score_matches_python() {
    for (k, value, want) in SET_SCORE_CASES {
        let mut f = vec![5.0; *k];
        set_total_score(&mut f, *value);
        assert_eq!(f.as_slice(), *want, "k={k} value={value}");
    }
}

#[test]
fn label_normalisation_matches_python() {
    for (input, want) in NORMALISE_CASES {
        assert_eq!(normalise_label(input), *want, "input={input:?}");
    }
}

//! Checks the editor against Python's output (tests/gen_events_reference.py).
//!
//! * The `.apal` text Python writes (`backuppaletteeventbuttons`, `serialize`) is read and written
//!   again by the Rust code to the same bytes.
//! * The action lists match Python's `custom_button_actions`, `sliderActionTypes` and their
//!   sorted forms.
//! * `saveSliderSettings`, run unchanged on stub widgets, stores the same values as
//!   [`coerce_slider`] gives for the same widget states.

use artisan_events::apal::{parse_apal, write_apal};
use artisan_events::slider::{EventSlider, SliderRange};
use artisan_ui_events::labels::{
    button_action_sorted, slider_action_sorted, step_from_combo_index, BUTTON_ACTION_LABELS,
    SLIDER_ACTION_LABELS,
};
use artisan_ui_events::{apal_text, coerce_slider, EventsEditorState};
use serde_json::Value as J;

const REFERENCE: &str = include_str!("fixtures/python_events.json");

fn reference() -> J {
    serde_json::from_str(REFERENCE).expect("python_events.json parses")
}

fn names(v: &J) -> Vec<String> {
    v.as_array()
        .expect("list")
        .iter()
        .map(|x| x.as_str().expect("string").to_owned())
        .collect()
}

fn case<'a>(reference: &'a J, name: &str) -> &'a J {
    reference["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("case {name} is in the fixture"))
}

#[test]
fn combo_lists_match_python() {
    let r = reference();
    let custom = names(&r["custom_button_actions"]);
    assert_eq!(BUTTON_ACTION_LABELS.to_vec(), custom);
    let sorted: Vec<String> = button_action_sorted()
        .into_iter()
        .map(|i| BUTTON_ACTION_LABELS[i].to_owned())
        .collect();
    assert_eq!(sorted, names(&r["custom_button_actions_sorted"]));

    let slider = names(&r["slider_action_types"]);
    assert_eq!(SLIDER_ACTION_LABELS.to_vec(), slider);
    let slider_sorted: Vec<String> = slider_action_sorted()
        .into_iter()
        .map(|i| SLIDER_ACTION_LABELS[i].to_owned())
        .collect();
    assert_eq!(slider_sorted, names(&r["slider_action_types_sorted"]));
}

#[test]
fn apal_text_written_by_python_is_read_and_written_back_exactly() {
    // A book of ten filled palettes is reproduced byte for byte.
    let r = reference();
    let text = case(&r, "ten filled palettes")["text"].as_str().unwrap();
    let book = parse_apal(text).unwrap();
    assert_eq!(write_apal(&book), text, "writer output differs from Python's repr");
}

#[test]
fn every_python_book_reads_back_to_the_same_palettes() {
    // Python writes the offset column of an empty palette as integers, and the Rust writer writes
    // floats. The values are the same, so the books must read back equal.
    let r = reference();
    let cases = r["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 4);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let text = c["text"].as_str().unwrap();
        let book = parse_apal(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let again = parse_apal(&write_apal(&book)).unwrap();
        assert_eq!(again, book, "{name}: the Rust text reads back to other palettes");
    }
}

#[test]
fn python_palette_values_are_read_as_the_editor_shows_them() {
    let r = reference();
    let book = parse_apal(case(&r, "two palettes")["text"].as_str().unwrap()).unwrap();
    assert_eq!(book.max_lengths, vec![6, 14, 2, 50, 14, 14, 14, 14, 14, 14]);
    let roast = &book.palettes[0];
    assert_eq!(roast.label, "Roast A");
    assert_eq!(roast.buttons[1].label, "Burner\u{2013}up");
    assert_eq!(roast.buttons[1].description, "tab\there");
    assert_eq!(roast.buttons[1].value, -1.0, "a stored -1.0 is kept");
    assert_eq!(roast.buttons[2].action_string, "just this\nand that");
    assert_eq!(roast.sliders[0].range.min, 10);
    assert!(roast.sliders[0].bernoulli);
    assert_eq!(roast.sliders[0].quantifier.max, 80);
    let fan = &book.palettes[3];
    assert_eq!(fan.label, "Fan \u{1F525}");
    assert_eq!(fan.buttons[0].label, "A\u{00e4}\u{00df}");
    assert!(book.palettes[9].is_empty());
}

#[test]
fn saving_one_palette_from_the_editor_gives_python_s_book() {
    let r = reference();
    let c = case(&r, "palette in the last slot");
    let text = c["text"].as_str().unwrap();
    let python = parse_apal(text).unwrap();
    let state = EventsEditorState::from_book(&python, 9).unwrap();
    let saved = parse_apal(&apal_text(&state, 9).unwrap()).unwrap();
    assert_eq!(saved, python, "the editor's book holds the same palettes as Python's");
}

/// The stored slider state for one widget state, as the Sliders tab would hold it: the action
/// combo position maps through the sorted list, and the step combo through the step mapping.
fn slider_from_widgets(w: &J) -> EventSlider {
    let combo = w["action"].as_u64().unwrap() as usize;
    EventSlider {
        visibility: i64::from(w["vis"].as_bool().unwrap()),
        action: slider_action_sorted()[combo] as i64,
        command: w["command"].as_str().unwrap().to_owned(),
        offset: w["offset"].as_f64().unwrap(),
        factor: w["factor"].as_f64().unwrap(),
        range: SliderRange {
            min: w["min"].as_i64().unwrap(),
            max: w["max"].as_i64().unwrap(),
            coarse: step_from_combo_index(w["step"].as_u64().unwrap() as usize),
        },
        temp: w["temp"].as_bool().unwrap(),
        units: w["unit"].as_str().unwrap().to_owned(),
        bernoulli: w["bern"].as_bool().unwrap(),
        ..EventSlider::default()
    }
}

#[test]
fn slider_coercion_matches_python_save_slider_settings() {
    let r = reference();
    let cases = r["slider_save_cases"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let widgets = c["widgets"].as_array().unwrap();
        let expected = c["expected"].as_array().unwrap();
        for (i, (w, e)) in widgets.iter().zip(expected).enumerate() {
            let mut s = slider_from_widgets(w);
            coerce_slider(i, &mut s);
            let ctx = format!("{name}, slider {i}");
            assert_eq!(s.visibility, e["vis"].as_i64().unwrap(), "{ctx}: visibility");
            assert_eq!(s.action, e["action"].as_i64().unwrap(), "{ctx}: action");
            assert_eq!(s.command, e["command"].as_str().unwrap(), "{ctx}: command");
            assert_eq!(s.offset, e["offset"].as_f64().unwrap(), "{ctx}: offset");
            assert_eq!(s.factor, e["factor"].as_f64().unwrap(), "{ctx}: factor");
            assert_eq!(s.range.min, e["min"].as_i64().unwrap(), "{ctx}: min");
            assert_eq!(s.range.max, e["max"].as_i64().unwrap(), "{ctx}: max");
            assert_eq!(i64::from(s.bernoulli), e["bern"].as_i64().unwrap(), "{ctx}: bernoulli");
            assert_eq!(s.range.coarse, e["coarse"].as_i64().unwrap(), "{ctx}: step");
            assert_eq!(i64::from(s.temp), e["temp"].as_i64().unwrap(), "{ctx}: temp");
            assert_eq!(s.units, e["unit"].as_str().unwrap(), "{ctx}: unit");
        }
    }
}

#[test]
fn python_keeps_a_zero_factor_on_sliders_two_to_four() {
    // events.py:3433-3439 test `== 1` for sliders 2 to 4, so the zero factor survives the save.
    let r = reference();
    let c = r["slider_save_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "zero factors")
        .unwrap();
    let expected = c["expected"].as_array().unwrap();
    assert_eq!(expected[0]["factor"].as_f64(), Some(1.0));
    assert_eq!(expected[1]["factor"].as_f64(), Some(0.0));
    assert_eq!(expected[2]["factor"].as_f64(), Some(0.0));
}

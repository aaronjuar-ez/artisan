//! The combo box choices of the Events dialog, and how their positions map to stored values.
//!
//! Each list is the Python list in `events.py`, in the order Python builds it. The mappings are
//! the ones the Python handlers apply when a combo box changes or the table is filled.

use artisan_events::button::EventButton;

/// Button action names, indexed by the Python list position (`custom_button_actions`,
/// `events.py`). The stored action code is [`button_action_code`] of that position.
pub const BUTTON_ACTION_LABELS: [&str; 23] = [
    "",
    "Serial Command",
    "Call Program",
    "Multiple Event",
    "Modbus Command",
    "DTA Command",
    "IO Command",
    "Hottop Heater",
    "Hottop Fan",
    "Hottop Command",
    "p-i-d",
    "Fuji Command",
    "PWM Command",
    "VOUT Command",
    "S7 Command",
    "Aillio R1 Heater",
    "Aillio R1 Fan",
    "Aillio R1 Drum",
    "Aillio R1 Command",
    "Artisan Command",
    "RC Command",
    "WebSocket Command",
    "Stepper Command",
];

/// Slider action names, indexed by the stored slider action (`sliderActionTypes`, `events.py`).
/// Index 4 is "Call Program", which is action code 7 (`CallProgramWithArgument`).
pub const SLIDER_ACTION_LABELS: [&str; 20] = [
    "",
    "Serial Command",
    "Modbus Command",
    "DTA Command",
    "Call Program",
    "Hottop Heater",
    "Hottop Fan",
    "Hottop Command",
    "Fuji Command",
    "PWM Command",
    "VOUT Command",
    "IO Command",
    "S7 Command",
    "Aillio R1 Heater",
    "Aillio R1 Fan",
    "Aillio R1 Drum",
    "Artisan Command",
    "RC Command",
    "WebSocket Command",
    "Stepper Command",
];

/// The step size labels of a slider (`sliderStepSizes`). Position 0 is step 1, 1 is 5, 2 is 10.
pub const STEP_LABELS: [&str; 3] = ["1", "5", "10"];

/// The stored action code for the button action at Python position `index` (`events.py`,
/// `setactioneventbutton`): positions above 6 are shifted by one, because code 7 is
/// `CallProgramWithArgument`, which buttons do not offer.
pub fn button_action_code(index: usize) -> i64 {
    if index > 6 {
        index as i64 + 1
    } else {
        index as i64
    }
}

/// The position in [`BUTTON_ACTION_LABELS`] shown for a stored button action code
/// (`createEventbuttonTable`). Codes above 7 are shifted down by one, as Python does, so code 7
/// shows as "Hottop Heater" (position 7). `None` if the position is past the list.
pub fn button_action_index(code: i64) -> Option<usize> {
    let shown = if code > 7 { code - 1 } else { code };
    usize::try_from(shown)
        .ok()
        .filter(|i| *i < BUTTON_ACTION_LABELS.len())
}

/// The button action names in the order the combo box lists them: Python sorts the names
/// (`custom_button_actions_sorted`). Each entry is the position in [`BUTTON_ACTION_LABELS`].
pub fn button_action_sorted() -> Vec<usize> {
    let mut order: Vec<usize> = (0..BUTTON_ACTION_LABELS.len()).collect();
    order.sort_by(|a, b| BUTTON_ACTION_LABELS[*a].cmp(BUTTON_ACTION_LABELS[*b]));
    order
}

/// The slider action names in combo order (`sliderActionTypesSorted`). Each entry is the stored
/// slider action index.
pub fn slider_action_sorted() -> Vec<usize> {
    let mut order: Vec<usize> = (0..SLIDER_ACTION_LABELS.len()).collect();
    order.sort_by(|a, b| SLIDER_ACTION_LABELS[*a].cmp(SLIDER_ACTION_LABELS[*b]));
    order
}

/// The type combo box labels (`std_extra_events` in `createEventbuttonTable`): an empty entry,
/// the four custom event type names, `--`, then `±name` for the four, then `±name%`.
///
/// Python takes the names from the dialog's edit fields, which is what the names are here.
pub fn type_labels(etype_names: &[String; 4]) -> Vec<String> {
    let mut out = vec![String::new()];
    out.extend(etype_names.iter().cloned());
    out.push("--".to_owned());
    out.extend(etype_names.iter().map(|n| format!("\u{00B1}{n}")));
    out.extend(etype_names.iter().map(|n| format!("\u{00B1}{n}%")));
    out
}

/// The type combo position for a stored event type (`createEventbuttonTable`, `events.py:2839-2850`).
/// Type 4 is position 0 and type 9 is position 5. Types 0 to 3 and 5 to 8 are one more than their
/// value, and types 10 to 13 keep their value. `None` for other values, which Python leaves on
/// the combo's default item.
pub fn type_combo_index(event_type: i64) -> Option<usize> {
    match event_type {
        4 => Some(0),
        9 => Some(5),
        t @ 0..=8 => Some((t + 1) as usize),
        t @ 10..=13 => Some(t as usize),
        _ => None,
    }
}

/// The stored event type for a type combo position (`settypeeventbutton`): position 0 is type 4,
/// position 5 is type 9, positions 1 to 4 and 6 to 9 are types 0 to 3 and 5 to 8, and positions
/// 10 to 13 are types 10 to 13. `None` past the list.
pub fn type_from_combo_index(index: usize) -> Option<i64> {
    match index {
        0 => Some(4),
        5 => Some(9),
        i @ 1..=4 => Some(i as i64 - 1),
        i @ 6..=9 => Some(i as i64 - 1),
        i @ 10..=13 => Some(i as i64),
        _ => None,
    }
}

/// The step combo position for a stored slider step (`slidercoarse2stepSizePos`). Stored 1 is
/// position 2 (steps of 10), stored 2 is position 1 (steps of 5), anything else is position 0.
pub fn step_combo_index(coarse: i64) -> usize {
    match coarse {
        1 => 2,
        2 => 1,
        _ => 0,
    }
}

/// The stored step for a step combo position. The mapping is its own inverse, so this is the
/// same swap as [`step_combo_index`]: position 1 gives 2, position 2 gives 1, position 0 gives 0.
pub fn step_from_combo_index(index: usize) -> i64 {
    step_combo_index(index as i64) as i64
}

/// The text a button label shows: a newline is written as the two characters `\n`
/// (`createEventbuttonTable`).
pub fn label_text(label: &str) -> String {
    label.replace('\n', "\\n")
}

/// The stored label for the text typed in the cell: the two characters `\n` become a newline
/// (`setlabeleventbutton`).
pub fn label_from_text(text: &str) -> String {
    text.replace("\\n", "\n")
}

/// Sets a button's type from a type combo position, leaving the other fields alone.
/// Returns false for a position past the list.
pub fn set_type_from_combo(button: &mut EventButton, index: usize) -> bool {
    match type_from_combo_index(index) {
        Some(t) => {
            button.event_type = t;
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_action_codes_skip_call_program_with_argument() {
        assert_eq!(button_action_code(0), 0);
        assert_eq!(button_action_code(2), 2, "Call Program is code 2 for buttons");
        assert_eq!(button_action_code(6), 6);
        assert_eq!(button_action_code(7), 8, "Hottop Heater is code 8, not 7");
        assert_eq!(button_action_code(22), 23, "Stepper Command is code 23");
    }

    #[test]
    fn button_action_codes_read_back_to_the_same_position() {
        for index in 0..BUTTON_ACTION_LABELS.len() {
            let code = button_action_code(index);
            assert_eq!(button_action_index(code), Some(index), "code {code}");
        }
        assert_eq!(button_action_index(7), Some(7), "code 7 is shown as Hottop Heater, as Python does");
        assert_eq!(button_action_index(24), None, "past the list");
        assert_eq!(button_action_index(-1), None);
    }

    #[test]
    fn button_actions_are_sorted_as_python_sorts_them() {
        let names: Vec<&str> = button_action_sorted()
            .into_iter()
            .map(|i| BUTTON_ACTION_LABELS[i])
            .collect();
        assert_eq!(names.len(), 23);
        assert_eq!(names[0], "");
        assert_eq!(names[1], "Aillio R1 Command");
        assert_eq!(names[names.len() - 1], "p-i-d", "lower case sorts after capitals");
        let mut expected: Vec<&str> = BUTTON_ACTION_LABELS.to_vec();
        expected.sort();
        assert_eq!(names, expected);
    }

    #[test]
    fn slider_actions_are_sorted_as_python_sorts_them() {
        let names: Vec<&str> = slider_action_sorted()
            .into_iter()
            .map(|i| SLIDER_ACTION_LABELS[i])
            .collect();
        assert_eq!(names[0], "");
        assert_eq!(names[names.len() - 1], "WebSocket Command");
        let mut expected: Vec<&str> = SLIDER_ACTION_LABELS.to_vec();
        expected.sort();
        assert_eq!(names, expected);
    }

    #[test]
    fn type_combo_positions_round_trip() {
        let labels = type_labels(&["Air".into(), "Drum".into(), "Damper".into(), "Burner".into()]);
        assert_eq!(labels.len(), 14);
        assert_eq!(labels[0], "");
        assert_eq!(labels[1], "Air");
        assert_eq!(labels[5], "--");
        assert_eq!(labels[6], "\u{00B1}Air");
        assert_eq!(labels[10], "\u{00B1}Air%");
        assert_eq!(labels[13], "\u{00B1}Burner%");
        for index in 0..labels.len() {
            let t = type_from_combo_index(index).unwrap();
            assert_eq!(type_combo_index(t), Some(index), "type {t}");
        }
        assert_eq!(type_from_combo_index(14), None);
        assert_eq!(type_combo_index(14), None);
        assert_eq!(type_combo_index(-1), None);
    }

    #[test]
    fn step_positions_swap_one_and_two() {
        assert_eq!(step_combo_index(0), 0);
        assert_eq!(step_combo_index(1), 2, "steps of 10");
        assert_eq!(step_combo_index(2), 1, "steps of 5");
        assert_eq!(step_combo_index(3), 0, "anything else shows as 1");
        for index in 0..3 {
            assert_eq!(step_combo_index(step_from_combo_index(index)), index);
        }
    }

    #[test]
    fn label_newlines_are_written_as_backslash_n() {
        assert_eq!(label_text("a\nb"), "a\\nb");
        assert_eq!(label_from_text("a\\nb"), "a\nb");
        assert_eq!(label_from_text(&label_text("x\ny")), "x\ny");
    }
}

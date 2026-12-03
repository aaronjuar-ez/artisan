//! The edited data of the Events editor, without egui: the state the panel returns, the button
//! row operations and the slider coercions Python applies when it saves.
//!
//! Line numbers in the comments refer to `src/artisanlib/events.py` unless noted.

use artisan_events::apal::{parse_apal, write_apal, PaletteBook, MAX_PALETTES};
use artisan_events::button::EventButton;
use artisan_events::event::EVENT_SLIDERS;
use artisan_events::slider::EventSlider;
use artisan_events::Palette;
use artisan_units::{events_external_to_internal_value, events_internal_to_external_value};

use crate::labels::{button_action_code, button_action_index, button_action_sorted, SLIDER_ACTION_LABELS};

/// Fewest buttons per row (`buttonpalettemaxlen_min` in `main.py`).
pub const BUTTONS_PER_ROW_MIN: i64 = 2;
/// Most buttons per row (`buttonpalettemaxlen_max` in `main.py`).
pub const BUTTONS_PER_ROW_MAX: i64 = 50;
/// Buttons per row when none is set (`buttonpalettemaxlen_default` in `main.py`).
pub const BUTTONS_PER_ROW_DEFAULT: i64 = 14;
/// Largest button value typed in the Value cell (`QIntValidator(-999, 999)`).
pub const VALUE_LIMIT: i64 = 999;
/// Largest slider Min and Max (`eventsMaxValue` in `main.py`).
pub const SLIDER_LIMIT: i64 = 999;
/// Slider factor range and decimals (`E1factor`: -999 to 999, 4 decimals).
pub const FACTOR_LIMIT: f64 = 999.0;
pub const FACTOR_DECIMALS: i32 = 4;
/// Slider offset range and decimals (`E1offset`: -9999 to 9999, 2 decimals).
pub const OFFSET_LIMIT: f64 = 9999.0;
pub const OFFSET_DECIMALS: i32 = 2;

/// What the Events editor holds, and what Apply returns.
///
/// `palette` is the palette being edited: its extra buttons, its four sliders (with their
/// quantifiers, which the editor does not change) and its label. `buttons_per_row` is
/// `buttonlistmaxlen`, the row length of the button panel, which also limits the number of
/// buttons to `buttons_per_row * MAX_PALETTES`.
#[derive(Debug, Clone, PartialEq)]
pub struct EventsEditorState {
    /// The palette being edited.
    pub palette: Palette,
    /// Buttons per row, `BUTTONS_PER_ROW_MIN..=BUTTONS_PER_ROW_MAX`.
    pub buttons_per_row: i64,
}

impl Default for EventsEditorState {
    fn default() -> Self {
        Self {
            palette: Palette::default(),
            buttons_per_row: BUTTONS_PER_ROW_DEFAULT,
        }
    }
}

impl EventsEditorState {
    /// A state for `palette`, with `buttons_per_row` limited to its range and the slider list
    /// padded or cut to [`EVENT_SLIDERS`] entries.
    pub fn new(mut palette: Palette, buttons_per_row: i64) -> Self {
        palette.sliders.resize(EVENT_SLIDERS, EventSlider::default());
        Self {
            palette,
            buttons_per_row: clamp_buttons_per_row(buttons_per_row),
        }
    }

    /// The palette at `index` of a `.apal` book, with its own buttons per row (`maxlen`).
    /// `None` if `index` is not a palette of the book.
    pub fn from_book(book: &PaletteBook, index: usize) -> Option<Self> {
        let palette = book.palettes.get(index)?.clone();
        let per_row = book.max_lengths.get(index).copied().unwrap_or(BUTTONS_PER_ROW_DEFAULT);
        Some(Self::new(palette, per_row))
    }

    /// A book holding this palette at `index`. The other palettes are empty, and every
    /// `maxlen` entry is `buttons_per_row`. `None` if `index` is not a palette.
    pub fn to_book(&self, index: usize) -> Option<PaletteBook> {
        if index >= MAX_PALETTES {
            return None;
        }
        let mut book = PaletteBook {
            palettes: vec![Palette::default(); MAX_PALETTES],
            max_lengths: vec![self.buttons_per_row; MAX_PALETTES],
        };
        book.palettes[index] = self.palette.clone();
        Some(book)
    }

    /// The most buttons the panel accepts: `buttons_per_row * MAX_PALETTES`
    /// (`insertextraeventbutton`, `events.py:3268`).
    pub fn capacity(&self) -> usize {
        self.buttons_per_row.max(0) as usize * MAX_PALETTES
    }
}

/// Clamps a buttons-per-row value to its spin box range (`nbuttonsSpinBox`).
pub fn clamp_buttons_per_row(n: i64) -> i64 {
    n.clamp(BUTTONS_PER_ROW_MIN, BUTTONS_PER_ROW_MAX)
}

/// The defaults of a new button row (`insertextraeventbutton`, `events.py:3282-3290`): type 4
/// (no event), value 0, action 0, empty command, visibility ON, colour `#808080`, text colour
/// `white` and label `E`.
pub fn new_button() -> EventButton {
    EventButton {
        event_type: 4,
        value: 0.0,
        action: 0,
        visibility: 1,
        action_string: String::new(),
        label: "E".to_owned(),
        description: String::new(),
        color: "#808080".to_owned(),
        text_color: "white".to_owned(),
    }
}

/// Add: appends a row to the table (`addextraeventbuttonSlot`, `events.py:3292-3305`). When a row is selected, the new
/// row is a copy of it, as Python copies the selected row's fields. Otherwise it is a new row.
/// Returns the index of the new row, or `None` if the table is full.
pub fn add_button(buttons: &mut Vec<EventButton>, selected: Option<usize>, capacity: usize) -> Option<usize> {
    if buttons.len() >= capacity {
        return None;
    }
    let row = selected
        .and_then(|s| buttons.get(s))
        .cloned()
        .unwrap_or_else(new_button);
    buttons.push(row);
    Some(buttons.len() - 1)
}

/// Insert: puts a row before the selected one, a copy of it (`insertextraeventbutton` with
/// `insert=True`). With no selection the new row is a new row appended at the end. Returns the
/// index of the new row, or `None` if the table is full.
pub fn insert_button(buttons: &mut Vec<EventButton>, selected: Option<usize>, capacity: usize) -> Option<usize> {
    if buttons.len() >= capacity {
        return None;
    }
    match selected.filter(|s| *s < buttons.len()) {
        Some(s) => {
            let row = buttons[s].clone();
            buttons.insert(s, row);
            Some(s)
        }
        None => {
            buttons.push(new_button());
            Some(buttons.len() - 1)
        }
    }
}

/// Delete: removes the selected row, or the last row when none is selected
/// (`delextraeventbutton`). Returns `None`, as the rebuilt table has no selection. Nothing
/// happens on an empty table.
pub fn delete_button(buttons: &mut Vec<EventButton>, selected: Option<usize>) -> Option<usize> {
    if buttons.is_empty() {
        return None;
    }
    let at = selected.filter(|s| *s < buttons.len()).unwrap_or(buttons.len() - 1);
    buttons.remove(at);
    None
}

/// The Value cell's text for a button: the external value, as `eventsvalues` shows it.
pub fn button_value_text(button: &EventButton) -> String {
    events_internal_to_external_value(Some(button.value)).to_string()
}

/// Sets a button's value from the Value cell's text (`setvalueeventbutton`, `str2eventsvalue`).
///
/// Blank text stores -1.0, not 0.0 (`canvas.py`, `str2eventsvalue`), which the cell then shows
/// as `0`. Text that is not an integer in `-999..=999` is refused: the value is kept and the
/// result is `false`.
pub fn set_button_value_text(button: &mut EventButton, text: &str) -> bool {
    let st = text.trim();
    if st.is_empty() {
        button.value = -1.0;
        return true;
    }
    match st.parse::<i64>() {
        Ok(n) if (-VALUE_LIMIT..=VALUE_LIMIT).contains(&n) => {
            button.value = events_external_to_internal_value(n);
            true
        }
        _ => false,
    }
}

/// The Visibility combo: position 0 is OFF, 1 is ON. A stored value other than 1 shows as OFF
/// (Python's `setCurrentIndex` ignores positions past the list).
pub fn visibility_combo_index(button: &EventButton) -> usize {
    usize::from(button.visibility == 1)
}

/// Sets a button's visibility from the Visibility combo position: 1 for ON, 0 for OFF
/// (`setvisibilitytyeventbutton`).
pub fn set_visibility_combo(button: &mut EventButton, index: usize) {
    button.visibility = i64::from(index == 1);
}

/// The position in the sorted action list of a button's action, `None` when the code has no
/// name in the list.
pub fn button_action_choice(button: &EventButton) -> Option<usize> {
    let position = button_action_index(button.action)?;
    button_action_sorted().iter().position(|p| *p == position)
}

/// Sets a button's action from a position in the sorted action list
/// (`setactioneventbutton`). Returns false for a position past the list.
pub fn set_button_action_choice(button: &mut EventButton, choice: usize) -> bool {
    match button_action_sorted().get(choice) {
        Some(position) => {
            button.action = button_action_code(*position);
            true
        }
        None => false,
    }
}

/// Formats an opaque colour as Python's `QColor.name()` does: `#rrggbb`, lower case.
pub fn hex_color(rgb: (u8, u8, u8)) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

/// Reads a colour string for display: `#rgb`, `#rrggbb`, or one of the basic named colours
/// Qt accepts. `None` for anything else.
pub fn parse_color(text: &str) -> Option<(u8, u8, u8)> {
    let t = text.trim();
    if let Some(hex) = t.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let v = u16::from_str_radix(hex, 16).ok()?;
                let r = ((v >> 8) & 0xf) as u8;
                let g = ((v >> 4) & 0xf) as u8;
                let b = (v & 0xf) as u8;
                Some((r * 17, g * 17, b * 17))
            }
            6 => {
                let v = u32::from_str_radix(hex, 16).ok()?;
                Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
            }
            _ => None,
        };
    }
    let named = match t.to_ascii_lowercase().as_str() {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "lime" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "orange" => (255, 165, 0),
        "navy" => (0, 0, 128),
        "maroon" => (128, 0, 0),
        "purple" => (128, 0, 128),
        "teal" => (0, 128, 128),
        "olive" => (128, 128, 0),
        _ => return None,
    };
    Some(named)
}

/// Rounds `x` to `decimals` places, ties to even, as a spin box with that many decimals holds it.
fn round_to(x: f64, decimals: i32) -> f64 {
    let p = 10f64.powi(decimals);
    (x * p).round_ties_even() / p
}

/// Coerces slider `index` (0 to 3) as `saveSliderSettings` and the slider widgets do when the
/// settings are stored (`events.py:3412-3466`):
///
/// * visibility becomes 0 or 1 (`int(checkbox.isChecked())`);
/// * an action index outside the combo becomes 0, the "no action" entry the combo shows;
/// * factor and offset are rounded to their spin box decimals and kept in their ranges;
/// * a zero factor becomes 1.0 for slider 0 only, see the note on the factor rule below;
/// * Min and Max are kept in `0..=999` and stored as (smaller, larger);
/// * a step other than 1 or 2 is stored as 0, which the step combo shows as "1".
///
/// Factor rule: Python tests `== 0` for slider 0 (`events.py:3430`) but `== 1` for sliders 1 to
/// 3 (`events.py:3433`, `3436`, `3439`), which sets them to 1.0 when they already are 1.0. A
/// zero factor on sliders 1 to 3 is kept, and this port keeps it too.
pub fn coerce_slider(index: usize, slider: &mut EventSlider) {
    slider.visibility = i64::from(slider.visibility != 0);
    if !(0..SLIDER_ACTION_LABELS.len() as i64).contains(&slider.action) {
        slider.action = 0;
    }
    slider.factor = round_to(slider.factor, FACTOR_DECIMALS).clamp(-FACTOR_LIMIT, FACTOR_LIMIT);
    if index == 0 && slider.factor == 0.0 {
        slider.factor = 1.0;
    }
    slider.offset = round_to(slider.offset, OFFSET_DECIMALS).clamp(-OFFSET_LIMIT, OFFSET_LIMIT);
    let a = slider.range.min.clamp(0, SLIDER_LIMIT);
    let b = slider.range.max.clamp(0, SLIDER_LIMIT);
    slider.range.min = a.min(b);
    slider.range.max = a.max(b);
    if !matches!(slider.range.coarse, 1 | 2) {
        slider.range.coarse = 0;
    }
}

/// Coerces every slider of a palette as [`coerce_slider`] does.
pub fn coerce_sliders(sliders: &mut [EventSlider]) {
    for (i, slider) in sliders.iter_mut().enumerate() {
        coerce_slider(i, slider);
    }
}

/// Reads a palette from the text of a `.apal` file: palette `index`, with its buttons per row.
pub fn palette_from_apal_text(text: &str, index: usize) -> Result<EventsEditorState, String> {
    let book = parse_apal(text).map_err(|e| e.to_string())?;
    EventsEditorState::from_book(&book, index).ok_or_else(|| format!("The palette file has no palette {index}"))
}

/// The `.apal` text of this state as palette `index` (`backuppaletteeventbuttons`).
pub fn apal_text(state: &EventsEditorState, index: usize) -> Result<String, String> {
    state
        .to_book(index)
        .map(|book| write_apal(&book))
        .ok_or_else(|| format!("Palette {index} does not exist"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_events::slider::SliderRange;

    fn b(label: &str, action: i64) -> EventButton {
        EventButton {
            label: label.into(),
            action,
            ..new_button()
        }
    }

    #[test]
    fn new_rows_have_python_defaults() {
        let d = new_button();
        assert_eq!(d.event_type, 4);
        assert_eq!(d.value, 0.0);
        assert_eq!(d.action, 0);
        assert_eq!(d.action_string, "");
        assert_eq!(d.visibility, 1, "new buttons are ON");
        assert_eq!(d.label, "E");
        assert_eq!(d.description, "");
        assert_eq!(d.color, "#808080");
        assert_eq!(d.text_color, "white");
    }

    #[test]
    fn add_without_selection_appends_a_default_row() {
        let mut rows = vec![b("A", 1)];
        assert_eq!(add_button(&mut rows, None, 10), Some(1));
        assert_eq!(rows[1], new_button());
    }

    #[test]
    fn add_with_selection_copies_the_selected_row_to_the_end() {
        let mut rows = vec![b("A", 1), b("B", 2)];
        assert_eq!(add_button(&mut rows, Some(0), 10), Some(2));
        assert_eq!(rows[2].label, "A", "Python copies the selected row's fields");
        assert_eq!(rows[2].action, 1);
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn insert_with_selection_puts_a_copy_before_it() {
        let mut rows = vec![b("A", 1), b("B", 2)];
        assert_eq!(insert_button(&mut rows, Some(1), 10), Some(1));
        assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["A", "B", "B"]);
    }

    #[test]
    fn insert_without_selection_appends_a_default_row() {
        let mut rows = vec![b("A", 1)];
        assert_eq!(insert_button(&mut rows, None, 10), Some(1));
        assert_eq!(rows[1], new_button());
        assert_eq!(insert_button(&mut rows, Some(99), 10), Some(2), "a stale selection is ignored");
    }

    #[test]
    fn delete_removes_the_selection_or_the_last_row() {
        let mut rows = vec![b("A", 1), b("B", 2), b("C", 3)];
        assert_eq!(delete_button(&mut rows, Some(0)), None);
        assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["B", "C"]);
        delete_button(&mut rows, None);
        assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["B"]);
        delete_button(&mut rows, None);
        assert!(rows.is_empty());
        assert_eq!(delete_button(&mut rows, None), None, "nothing to delete");
    }

    #[test]
    fn adding_and_inserting_stop_at_the_capacity() {
        let mut rows = vec![b("A", 1), b("B", 2)];
        assert_eq!(add_button(&mut rows, None, 2), None);
        assert_eq!(insert_button(&mut rows, Some(0), 2), None);
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn capacity_is_buttons_per_row_times_palettes() {
        let state = EventsEditorState { buttons_per_row: 6, ..EventsEditorState::default() };
        assert_eq!(state.capacity(), 60);
    }

    #[test]
    fn value_text_follows_the_external_scale() {
        let mut btn = new_button();
        assert!(set_button_value_text(&mut btn, "91"));
        assert!((btn.value - 10.1).abs() < 1e-9);
        assert_eq!(button_value_text(&btn), "91");
        assert!(set_button_value_text(&mut btn, " -100 "));
        assert_eq!(btn.value, -11.0);
        assert_eq!(button_value_text(&btn), "-100");
    }

    #[test]
    fn blank_value_stores_minus_one_and_shows_zero() {
        let mut btn = new_button();
        assert!(set_button_value_text(&mut btn, "  "));
        assert_eq!(btn.value, -1.0, "str2eventsvalue returns -1 for blank text");
        assert_eq!(button_value_text(&btn), "0");
    }

    #[test]
    fn value_text_outside_the_validator_range_is_refused() {
        let mut btn = new_button();
        btn.value = 2.5;
        assert!(!set_button_value_text(&mut btn, "1000"));
        assert!(!set_button_value_text(&mut btn, "-"));
        assert!(!set_button_value_text(&mut btn, "1.5"));
        assert_eq!(btn.value, 2.5, "refused text keeps the value");
    }

    #[test]
    fn visibility_combo_is_off_then_on() {
        let mut btn = new_button();
        set_visibility_combo(&mut btn, 0);
        assert_eq!(btn.visibility, 0);
        assert_eq!(visibility_combo_index(&btn), 0);
        set_visibility_combo(&mut btn, 1);
        assert_eq!(btn.visibility, 1);
        assert_eq!(visibility_combo_index(&btn), 1);
    }

    #[test]
    fn action_choices_set_the_stored_code() {
        let mut btn = new_button();
        let sorted = button_action_sorted();
        // "Hottop Heater" is the 8th name in the sorted list, Python position 7 -> code 8
        let hottop = sorted
            .iter()
            .position(|p| crate::labels::BUTTON_ACTION_LABELS[*p] == "Hottop Heater")
            .unwrap();
        assert!(set_button_action_choice(&mut btn, hottop));
        assert_eq!(btn.action, 8);
        assert_eq!(button_action_choice(&btn), Some(hottop));
        assert!(!set_button_action_choice(&mut btn, 23), "past the list");
        assert_eq!(btn.action, 8);
    }

    #[test]
    fn every_action_choice_round_trips_through_the_code() {
        for choice in 0..button_action_sorted().len() {
            let mut btn = new_button();
            assert!(set_button_action_choice(&mut btn, choice));
            assert_eq!(button_action_choice(&btn), Some(choice), "choice {choice}");
        }
    }

    #[test]
    fn hex_colours_are_lower_case_like_qcolor_name() {
        assert_eq!(hex_color((0xAB, 0x0C, 0xFF)), "#ab0cff");
        assert_eq!(parse_color("#AB0CFF"), Some((0xAB, 0x0C, 0xFF)));
        assert_eq!(parse_color("#fa0"), Some((0xff, 0xaa, 0x00)));
        assert_eq!(parse_color("white"), Some((255, 255, 255)));
        assert_eq!(parse_color("Grey"), Some((128, 128, 128)));
        assert_eq!(parse_color("#12"), None);
        assert_eq!(parse_color("chartreuse-ish"), None);
    }

    #[test]
    fn slider_visibility_and_action_are_coerced_as_python_saves_them() {
        let mut s = EventSlider { visibility: 7, action: 40, ..EventSlider::default() };
        coerce_slider(0, &mut s);
        assert_eq!(s.visibility, 1);
        assert_eq!(s.action, 0, "an action past the combo is saved as no action");
        let mut t = EventSlider { visibility: 0, action: 19, ..EventSlider::default() };
        coerce_slider(1, &mut t);
        assert_eq!(t.visibility, 0);
        assert_eq!(t.action, 19, "the last action is kept");
    }

    #[test]
    fn zero_factor_is_one_only_on_slider_zero() {
        let mut first = EventSlider { factor: 0.0, ..EventSlider::default() };
        coerce_slider(0, &mut first);
        assert_eq!(first.factor, 1.0);
        let mut second = EventSlider { factor: 0.0, ..EventSlider::default() };
        coerce_slider(1, &mut second);
        assert_eq!(second.factor, 0.0, "events.py:3433 tests == 1, so a zero factor stays");
    }

    #[test]
    fn factor_and_offset_are_rounded_and_clamped_to_their_spin_boxes() {
        let mut s = EventSlider { factor: 1000.0, offset: 0.12345, ..EventSlider::default() };
        coerce_slider(2, &mut s);
        assert_eq!(s.factor, 999.0);
        assert_eq!(s.offset, 0.12);
        let mut t = EventSlider { factor: -0.123456, offset: -20000.0, ..EventSlider::default() };
        coerce_slider(3, &mut t);
        assert_eq!(t.factor, -0.1235);
        assert_eq!(t.offset, -9999.0);
    }

    #[test]
    fn min_and_max_are_ordered_and_limited() {
        let mut s = EventSlider {
            range: SliderRange { min: 500, max: -3, coarse: 0 },
            ..EventSlider::default()
        };
        coerce_slider(1, &mut s);
        assert_eq!((s.range.min, s.range.max), (0, 500));
        let mut t = EventSlider {
            range: SliderRange { min: 30, max: 5000, coarse: 0 },
            ..EventSlider::default()
        };
        coerce_slider(1, &mut t);
        assert_eq!((t.range.min, t.range.max), (30, 999));
    }

    #[test]
    fn step_outside_one_and_two_is_stored_as_zero() {
        let mut s = EventSlider {
            range: SliderRange { min: 0, max: 100, coarse: 7 },
            ..EventSlider::default()
        };
        coerce_slider(0, &mut s);
        assert_eq!(s.range.coarse, 0);
    }

    #[test]
    fn state_pads_the_sliders_and_clamps_buttons_per_row() {
        let mut palette = Palette::default();
        palette.sliders.truncate(2);
        let state = EventsEditorState::new(palette, 99);
        assert_eq!(state.palette.sliders.len(), EVENT_SLIDERS);
        assert_eq!(state.buttons_per_row, BUTTONS_PER_ROW_MAX);
        assert_eq!(EventsEditorState::new(Palette::default(), 0).buttons_per_row, BUTTONS_PER_ROW_MIN);
    }

    #[test]
    fn book_slot_holds_the_palette_with_its_buttons_per_row() {
        let mut state = EventsEditorState::default();
        state.palette.label = "Roast".into();
        let book = state.to_book(3).unwrap();
        assert_eq!(book.palettes[3].label, "Roast");
        assert!(book.palettes[0].is_empty());
        assert_eq!(book.max_lengths, vec![BUTTONS_PER_ROW_DEFAULT; MAX_PALETTES]);
        let back = EventsEditorState::from_book(&book, 3).unwrap();
        assert_eq!(back, state);
        assert!(state.to_book(MAX_PALETTES).is_none());
        assert!(EventsEditorState::from_book(&book, MAX_PALETTES).is_none());
    }
}

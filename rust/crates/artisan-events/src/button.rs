//! Extra event buttons: their configuration and what a press computes (`recordextraevent` in `main.py`).
//!
//! Button event types (`extraeventstypes`):
//!
//! | value  | meaning                                  |
//! |--------|------------------------------------------|
//! | `0..=3`  | custom type, absolute value           |
//! | `4`      | no event type, the button only acts   |
//! | `5..=8`  | custom type, relative `+/-` steps     |
//! | `9`      | untyped (`--`) event                  |
//! | `10..=13`| custom type, relative `+/-` percent   |
//!
//! Nothing is executed here. [`EventButton::press`] works out the action, its
//! argument and the slider update the caller should apply.

use artisan_units::events_internal_to_external_value;

use crate::action::{format_positional, strip_comment, ActionArgument, EventAction, FormatError};
use crate::slider::{EventSlider, SliderError};

/// Errors from a button press.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ButtonError {
    /// The stored action code is not one of the known actions.
    #[error("unknown action code {0}")]
    UnknownAction(i64),
    /// The button's event type refers to a slider that does not exist.
    #[error("event type {0} has no slider")]
    NoSlider(usize),
    /// The command template could not be formatted.
    #[error(transparent)]
    Format(#[from] FormatError),
    /// The slider could not compute the value.
    #[error(transparent)]
    Slider(#[from] SliderError),
}

/// The meaning of a button's event type value (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Type 4: the button fires its action and records nothing.
    NoEvent,
    /// Type 9: an untyped event, recorded with the formatted action string.
    Untyped,
    /// Types 0..=3: the value is set absolutely.
    Absolute {
        /// The custom event type, `0..=3`.
        etype: usize,
    },
    /// Types 5..=8: the value is added as `+/-` steps.
    Relative {
        /// The custom event type, `0..=3`.
        etype: usize,
    },
    /// Types 10..=13: the value is added as a `+/-` percentage of the last value.
    RelativePercent {
        /// The custom event type, `0..=3`.
        etype: usize,
    },
    /// Any other stored value.
    Other(i64),
}

/// An extra button's configuration (one entry of the palette's button columns).
#[derive(Debug, Clone, PartialEq)]
pub struct EventButton {
    /// `extraeventstypes`, see [`ButtonKind`].
    pub event_type: i64,
    /// `extraeventsvalues`: internal event value.
    pub value: f64,
    /// The action code (`extraeventsactions`), see [`EventAction`].
    pub action: i64,
    /// `extraeventsvisibility` (raw value).
    pub visibility: i64,
    /// Command template (`extraeventsactionstrings`).
    pub action_string: String,
    /// Button label (`extraeventslabels`).
    pub label: String,
    /// Tooltip text (`extraeventsdescriptions`).
    pub description: String,
    /// Background colour (`extraeventbuttoncolor`).
    pub color: String,
    /// Text colour (`extraeventbuttontextcolor`).
    pub text_color: String,
}

impl Default for EventButton {
    fn default() -> Self {
        Self {
            event_type: 4,
            value: 0.0,
            action: 0,
            visibility: 0,
            action_string: String::new(),
            label: String::new(),
            description: String::new(),
            color: String::new(),
            text_color: String::new(),
        }
    }
}

/// A slider update a press asks for (`moveslider` and the relative base).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderMove {
    /// The slider and event type, `0..=3`.
    pub etype: usize,
    /// The new slider position, clamped to the slider range.
    pub new_value: f64,
}

/// The result of pressing a button, for the caller to carry out.
#[derive(Debug, Clone, PartialEq)]
pub struct ButtonPress {
    /// The action to run.
    pub action: EventAction,
    /// The argument to pass to the action, with comments stripped and the template filled in.
    pub command: String,
    /// True if an event should be recorded now.
    pub record_event: bool,
    /// True for relative buttons pressed with value 0. The action is expected to report the event itself once it has a result.
    pub awaits_response: bool,
    /// The slider update, for typed buttons.
    pub slider_move: Option<SliderMove>,
}

impl EventButton {
    /// The meaning of [`EventButton::event_type`].
    pub fn kind(&self) -> ButtonKind {
        match self.event_type {
            t @ 0..=3 => ButtonKind::Absolute { etype: t as usize },
            4 => ButtonKind::NoEvent,
            t @ 5..=8 => ButtonKind::Relative {
                etype: (t - 5) as usize,
            },
            9 => ButtonKind::Untyped,
            t @ 10..=13 => ButtonKind::RelativePercent {
                etype: (t - 10) as usize,
            },
            other => ButtonKind::Other(other),
        }
    }

    /// The external value the button sends: [`events_internal_to_external_value`] of [`EventButton::value`].
    pub fn external_value(&self) -> i64 {
        events_internal_to_external_value(Some(self.value))
    }

    /// Works out what pressing the button does.
    ///
    /// * `sliders` are the four event sliders, `last_values` the relative base
    ///   per slider (`extraeventsactionslastvalue`).
    /// * `value_override` replaces the button's external value, as the Python
    ///   `value` argument does (used during replay).
    ///
    /// Relative and percent values are added to the base, or used as they are if
    /// there is none. The result is clamped to the slider range, then mapped
    /// through the slider's factor, offset and Bernoulli settings. Results are
    /// rounded unless the action is VOUT.
    pub fn press(
        &self,
        sliders: &[EventSlider],
        last_values: &[Option<i64>],
        value_override: Option<i64>,
    ) -> Result<ButtonPress, ButtonError> {
        let action = u8::try_from(self.action)
            .ok()
            .and_then(EventAction::from_code)
            .ok_or(ButtonError::UnknownAction(self.action))?;
        let cmd_value = value_override.unwrap_or_else(|| self.external_value());
        let stripped = strip_comment(&self.action_string);

        match self.kind() {
            ButtonKind::NoEvent => Ok(ButtonPress {
                action,
                command: stripped.to_owned(),
                record_event: false,
                awaits_response: false,
                slider_move: None,
            }),
            ButtonKind::Untyped => Ok(ButtonPress {
                action,
                command: format_positional(stripped, &cmd_value.to_string())?,
                record_event: true,
                awaits_response: false,
                slider_move: None,
            }),
            ButtonKind::Absolute { etype }
            | ButtonKind::Relative { etype }
            | ButtonKind::RelativePercent { etype } => {
                let kind = self.kind();
                let slider = sliders.get(etype).ok_or(ButtonError::NoSlider(etype))?;
                let base = last_values.get(etype).copied().flatten();
                let relative = !matches!(kind, ButtonKind::Absolute { .. });
                let new_value = match (kind, base) {
                    (ButtonKind::RelativePercent { .. }, Some(p)) => {
                        (p + (((p * cmd_value) as f64) / 100.0).round_ties_even() as i64) as f64
                    }
                    (ButtonKind::Relative { .. }, Some(p)) => (p + cmd_value) as f64,
                    _ => cmd_value as f64,
                };
                let new_value = new_value
                    .min(slider.range.max as f64)
                    .max(slider.range.min as f64);

                let actual = slider.event_value(new_value)?;
                let arg = if action == EventAction::VoutCommand {
                    ActionArgument::Float(actual)
                } else {
                    ActionArgument::Int(actual.round_ties_even() as i64)
                };
                let (command, record_event) = if action.forwards_value() {
                    ((new_value.trunc() as i64).to_string(), true)
                } else {
                    // a failing template leaves the stripped string as it is
                    let formatted = format_positional(stripped, &arg.to_python_str())
                        .unwrap_or_else(|_| stripped.to_owned());
                    (formatted, true)
                };
                let awaits_response = relative && cmd_value == 0;
                Ok(ButtonPress {
                    action,
                    command,
                    record_event: record_event && !awaits_response,
                    awaits_response,
                    slider_move: Some(SliderMove { etype, new_value }),
                })
            }
            ButtonKind::Other(_) => Ok(ButtonPress {
                action,
                command: stripped.to_owned(),
                record_event: false,
                awaits_response: false,
                slider_move: None,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slider::SliderRange;

    fn sliders() -> Vec<EventSlider> {
        (0..4)
            .map(|_| EventSlider {
                range: SliderRange {
                    min: 0,
                    max: 100,
                    coarse: 0,
                },
                ..EventSlider::default()
            })
            .collect()
    }

    fn button(event_type: i64, value: f64, action: i64, text: &str) -> EventButton {
        EventButton {
            event_type,
            value,
            action,
            action_string: text.into(),
            ..EventButton::default()
        }
    }

    #[test]
    fn kinds_follow_the_encoding() {
        assert_eq!(
            button(2, 0.0, 0, "").kind(),
            ButtonKind::Absolute { etype: 2 }
        );
        assert_eq!(button(4, 0.0, 0, "").kind(), ButtonKind::NoEvent);
        assert_eq!(
            button(7, 0.0, 0, "").kind(),
            ButtonKind::Relative { etype: 2 }
        );
        assert_eq!(button(9, 0.0, 0, "").kind(), ButtonKind::Untyped);
        assert_eq!(
            button(13, 0.0, 0, "").kind(),
            ButtonKind::RelativePercent { etype: 3 }
        );
        assert_eq!(button(14, 0.0, 0, "").kind(), ButtonKind::Other(14));
    }

    #[test]
    fn absolute_press_formats_and_moves_slider() {
        // internal 10.1 is external 91
        let b = button(1, 10.1, 4, "w {} # comment");
        let press = b.press(&sliders(), &[None; 4], None).unwrap();
        assert_eq!(press.action, EventAction::ModbusCommand);
        assert_eq!(press.command, "w 91");
        assert!(press.record_event);
        assert_eq!(
            press.slider_move,
            Some(SliderMove {
                etype: 1,
                new_value: 91.0
            })
        );
    }

    #[test]
    fn relative_press_adds_to_base_and_clamps() {
        let b = button(5, 1.1, 1, "x{}"); // relative to type 0, external +1
        let press = b
            .press(&sliders(), &[Some(99), None, None, None], None)
            .unwrap();
        assert_eq!(press.command, "x100");
        assert_eq!(
            press.slider_move,
            Some(SliderMove {
                etype: 0,
                new_value: 100.0
            })
        );
        let zero = button(5, 0.0, 1, "x{}");
        let waiting = zero.press(&sliders(), &[None; 4], Some(0)).unwrap();
        assert!(waiting.awaits_response);
        assert!(!waiting.record_event);
    }

    #[test]
    fn percent_press_uses_rounded_percentage_of_base() {
        // type 10 is +/- percent on slider 0; type 11 would be slider 1
        let b = button(10, 1.1, 1, "p{}"); // +1 percent of base 50 -> 50 + round(0.5) = 50
        let press = b
            .press(&sliders(), &[Some(50), None, None, None], None)
            .unwrap();
        assert_eq!(press.slider_move.unwrap().new_value, 50.0);
        let b2 = button(10, 2.1, 1, "p{}"); // external 11 -> 50 + round(5.5) = 56 (ties to even)
        let press2 = b2
            .press(&sliders(), &[Some(50), None, None, None], None)
            .unwrap();
        assert_eq!(press2.slider_move.unwrap().new_value, 56.0);
    }

    #[test]
    fn forwarding_and_vout_rules() {
        let heater = button(0, 3.7, 8, "ignored {}");
        let p = heater.press(&sliders(), &[None; 4], None).unwrap();
        assert_eq!(p.command, "27");
        // VOUT keeps the float: external 25 is sent as 25.0
        let vout = button(0, 3.5, 14, "out({})");
        let v = vout.press(&sliders(), &[None; 4], None).unwrap();
        assert_eq!(v.command, "out(25.0)");
    }

    #[test]
    fn untyped_and_no_event() {
        let untyped = button(9, 2.1, 1, "send {} # note");
        let p = untyped.press(&sliders(), &[None; 4], None).unwrap();
        assert_eq!(p.command, "send 11");
        assert!(p.record_event);
        let none = button(4, 0.0, 1, "just this");
        let q = none.press(&sliders(), &[None; 4], None).unwrap();
        assert!(!q.record_event);
        assert_eq!(q.command, "just this");
    }

    #[test]
    fn unknown_action_is_reported() {
        assert_eq!(
            button(4, 0.0, 99, "").press(&sliders(), &[None; 4], None),
            Err(ButtonError::UnknownAction(99))
        );
    }
}

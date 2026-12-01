//! Event sliders: configuration, slider-to-event value mapping and the command a slider fires.
//!
//! Ported from `calcEventValue`, `calcSliderSendValue` and
//! `fireslideraction_internal` in `main.py`, with no execution.

use crate::action::{format_positional, ActionArgument, EventAction, FormatError};
use crate::quantifier::QuantifierConfig;

/// Errors from slider value computations.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SliderError {
    /// Bernoulli scaling divides by `max - min`, which is zero here (Python raises ZeroDivisionError).
    #[error("Bernoulli scaling needs a slider range with max > min")]
    ZeroRange,
    /// The command template could not be formatted with the argument.
    #[error(transparent)]
    Format(#[from] FormatError),
}

/// The slider's lower and upper limits and its coarse step setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliderRange {
    /// `eventslidermin`.
    pub min: i64,
    /// `eventslidermax`.
    pub max: i64,
    /// `eventslidercoarse`: 1 = steps of 10, 2 = steps of 5, otherwise steps of 1.
    pub coarse: i64,
}

impl Default for SliderRange {
    fn default() -> Self {
        Self {
            min: 0,
            max: 100,
            coarse: 0,
        }
    }
}

/// One event slider's configuration (one entry of the palette's slider columns).
#[derive(Debug, Clone, PartialEq)]
pub struct EventSlider {
    /// `eventslidervisibilities` (raw value, shown per state).
    pub visibility: i64,
    /// Index into [`crate::action::SLIDER_ACTION_LIST`] (`eventslideractions`).
    pub action: i64,
    /// Command template, with `{}` for the argument (`eventslidercommands`).
    pub command: String,
    /// Added to the scaled value (`eventslideroffsets`).
    pub offset: f64,
    /// Multiplies the value (`eventsliderfactors`).
    pub factor: f64,
    /// Slider limits and coarse step.
    pub range: SliderRange,
    /// `eventslidertemp`: slider values are temperatures.
    pub temp: bool,
    /// Unit appended to the description of the recorded event (`eventsliderunits`).
    pub units: String,
    /// `eventsliderBernoulli`: apply the Bernoulli (gas-law) curve before the factor and offset.
    pub bernoulli: bool,
    /// The quantifier attached to this slider.
    pub quantifier: QuantifierConfig,
}

impl Default for EventSlider {
    fn default() -> Self {
        Self {
            visibility: 0,
            action: 0,
            command: String::new(),
            offset: 0.0,
            factor: 1.0,
            range: SliderRange::default(),
            temp: false,
            units: String::new(),
            bernoulli: false,
            quantifier: QuantifierConfig::default(),
        }
    }
}

impl EventSlider {
    /// The action this slider fires, `None` for "no action" or an unknown index.
    pub fn action(&self) -> Option<EventAction> {
        if self.action == 0 {
            return None;
        }
        EventAction::from_slider_index(self.action)
    }

    /// Maps a slider position to the event value (`calcEventValue`).
    ///
    /// With Bernoulli scaling the position first goes through
    /// `delta * ((x - min) / delta)^2 + min`, where `delta = max - min`. Then
    /// the result is `factor * x + offset`.
    pub fn event_value(&self, slider_value: f64) -> Result<f64, SliderError> {
        let mut x = slider_value;
        if self.bernoulli {
            let min = self.range.min as f64;
            let delta = (self.range.max - self.range.min) as f64;
            if delta == 0.0 {
                return Err(SliderError::ZeroRange);
            }
            x = delta * ((x - min) / delta).powf(2.0) + min;
        }
        Ok(self.factor * x + self.offset)
    }

    /// The argument the action receives for the slider position `slider_value`.
    ///
    /// Returns `None` if the slider fires no action.
    pub fn argument(
        &self,
        slider_value: f64,
    ) -> Result<Option<(EventAction, ActionArgument)>, SliderError> {
        let Some(action) = self.action() else {
            return Ok(None);
        };
        let value = self.event_value(slider_value)?;
        Ok(Some((action, ActionArgument::for_action(action, value))))
    }

    /// The command string a slider fires for `slider_value`, before comment stripping (`fireslideraction_internal`).
    ///
    /// Forwarding actions (Hottop heater or fan, Aillio) send the rounded
    /// integer. Other actions fill the `{}` in [`EventSlider::command`]. The
    /// template may not use named fields, which Python's positional format rejects.
    pub fn command_for(
        &self,
        slider_value: f64,
    ) -> Result<Option<(EventAction, String)>, SliderError> {
        let Some((action, arg)) = self.argument(slider_value)? else {
            return Ok(None);
        };
        let cmd = if action.forwards_value() {
            arg.rounded_int().to_string()
        } else {
            format_positional(&self.command, &arg.to_python_str())?
        };
        Ok(Some((action, cmd)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slider() -> EventSlider {
        EventSlider {
            action: 1,
            command: "set({})".into(),
            ..EventSlider::default()
        }
    }

    #[test]
    fn linear_mapping() {
        let s = EventSlider {
            factor: -0.5,
            offset: 10.0,
            ..slider()
        };
        assert_eq!(s.event_value(20.0), Ok(0.0));
    }

    #[test]
    fn bernoulli_mapping() {
        let s = EventSlider {
            bernoulli: true,
            range: SliderRange {
                min: 10,
                max: 100,
                coarse: 0,
            },
            factor: 2.0,
            offset: -3.0,
            ..slider()
        };
        // 90 * ((55 - 10) / 90)^2 + 10 = 32.5; 2 * 32.5 - 3 = 62
        assert_eq!(s.event_value(55.0), Ok(62.0));
        let flat = EventSlider {
            bernoulli: true,
            range: SliderRange {
                min: 5,
                max: 5,
                coarse: 0,
            },
            ..slider()
        };
        assert_eq!(flat.event_value(5.0), Err(SliderError::ZeroRange));
    }

    #[test]
    fn command_rounds_for_integer_actions() {
        let s = EventSlider {
            action: 5,
            command: "heater={}".into(),
            ..slider()
        }; // Hottop Heater, forwards
        assert_eq!(
            s.command_for(37.5).unwrap(),
            Some((EventAction::HottopHeater, "38".to_owned()))
        );
        let m = EventSlider {
            action: 2,
            command: "w {}".into(),
            ..slider()
        }; // Modbus, keeps the float
        assert_eq!(
            m.command_for(2.5).unwrap(),
            Some((EventAction::ModbusCommand, "w 2.5".to_owned()))
        );
        let rounded = EventSlider {
            action: 1,
            command: "x{}".into(),
            ..slider()
        }; // Serial, rounds 2.5 to 2
        assert_eq!(
            rounded.command_for(2.5).unwrap(),
            Some((EventAction::SerialCommand, "x2".to_owned()))
        );
    }

    #[test]
    fn no_action_and_bad_templates() {
        let none = EventSlider {
            action: 0,
            ..slider()
        };
        assert_eq!(none.command_for(3.0).unwrap(), None);
        let named = EventSlider {
            command: "{BT}".into(),
            ..slider()
        };
        assert!(matches!(
            named.command_for(3.0),
            Err(SliderError::Format(_))
        ));
    }
}

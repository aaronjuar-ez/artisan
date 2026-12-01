//! Special events and the control-channel tracking the importers share.
//!
//! Artisan special event types used by the importers: 0 fan, 1 drum (speed),
//! 3 heater/burner (power), 4 free note.

use artisan_pyliteral::Value;

use crate::profile::{ints, strs, Profile};
use crate::util::{py_round, PyResult, Raise};

pub(crate) const FAN: i64 = 0;
pub(crate) const DRUM: i64 = 1;
pub(crate) const POWER: i64 = 3;

/// How the importers render the special event label, e.g. `f'{v:.1f}%'`.
#[derive(Clone, Copy)]
pub(crate) enum Label {
    /// `f'{v:.1f}%'`
    Dec1,
    /// `f'{v:.0f}%'`
    Dec0,
    /// `f"{v}%"`, i.e. Python's `repr(float)` followed by `%`
    Repr,
}

impl Label {
    fn render(self, v: f64) -> String {
        match self {
            Label::Dec1 => format!("{v:.1}%"),
            Label::Dec0 => format!("{v:.0}%"),
            Label::Repr => format!("{}%", artisan_pyliteral::float_repr(v)),
        }
    }
}

/// Parallel lists of special events, appended in lock-step.
#[derive(Default)]
pub(crate) struct SpecialEvents {
    pub index: Vec<i64>,
    pub kind: Vec<i64>,
    pub value: Vec<Value>,
    pub text: Vec<String>,
}

impl SpecialEvents {
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn push(&mut self, index: i64, kind: i64, value: Value, text: String) {
        self.index.push(index);
        self.kind.push(kind);
        self.value.push(value);
        self.text.push(text);
    }

    /// Removes the most recent event of `kind`. Raises if there is none,
    /// as the Python `next(...)` does.
    pub fn remove_last(&mut self, kind: i64) -> PyResult<()> {
        let pos = self
            .kind
            .iter()
            .rposition(|&k| k == kind)
            .ok_or_else(|| Raise("StopIteration".into()))?;
        self.index.remove(pos);
        self.kind.remove(pos);
        self.value.remove(pos);
        self.text.remove(pos);
        Ok(())
    }

    /// Writes the four `specialevents*` keys if there are any events.
    pub fn write_to(&self, p: &mut Profile) {
        if self.is_empty() {
            return;
        }
        p.insert("specialevents".into(), ints(&self.index));
        p.insert("specialeventstype".into(), ints(&self.kind));
        p.insert("specialeventsvalue".into(), crate::profile::list(self.value.clone()));
        p.insert("specialeventsStrings".into(), strs(&self.text));
    }
}

/// Last-two-value tracking for one control channel (drum speed, burner power,
/// fan, heater). It emits one event per change and removes the event again when
/// the value flips back, which is how the Python importers drop fluctuations.
#[derive(Default)]
pub(crate) struct Channel {
    pub current: Option<f64>,
    pub last: Option<f64>,
    /// True once an event was emitted for this channel (even if later removed).
    pub event_seen: bool,
}

/// Feeds one value of a channel into the tracker.
pub(crate) fn track(
    ch: &mut Channel,
    ev: &mut SpecialEvents,
    kind: i64,
    v: f64,
    row: i64,
    event_value: &dyn Fn(i64) -> f64,
    label: Label,
) -> PyResult<()> {
    if ch.current != Some(v) {
        if ch.last == Some(v) {
            // a fluctuation: drop the last event of this kind again
            ev.remove_last(kind)?;
            ch.current = ch.last;
            ch.last = None;
        } else {
            ch.last = ch.current;
            ch.current = Some(v);
            ch.event_seen = true;
            let value = event_value(py_round(v)?);
            ev.push(row, kind, Value::Float(value), label.render(v));
        }
    } else {
        ch.last = None;
    }
    Ok(())
}

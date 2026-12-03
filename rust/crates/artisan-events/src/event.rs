//! Special events recorded during a roast (`specialevents*` in `canvas.py`).
//!
//! Python keeps four parallel lists (`specialevents`, `specialeventstype`,
//! `specialeventsStrings`, `specialeventsvalue`). Here they are one list of
//! [`SpecialEvent`] records, so the lists cannot get out of step. The profile
//! layer pads or truncates on load the way `consolidateSpecialEvents` does.

/// Number of custom event types (`etypes[0..4]`).
pub const CUSTOM_EVENT_TYPES: i64 = 4;

/// Event type meaning "no type" (`etypes[4]`, shown as `--`).
pub const NO_EVENT_TYPE: i64 = 4;

/// Number of event sliders (`eventsliders` in `main.py`).
pub const EVENT_SLIDERS: usize = 4;

/// Default names of the event types, `etypesdefault`.
pub const DEFAULT_EVENT_TYPE_NAMES: [&str; 5] = ["Air", "Drum", "Damper", "Burner", "--"];

/// Alternative default names of the event types, `alt_etypesdefault`.
pub const ALT_EVENT_TYPE_NAMES: [&str; 5] = ["Fan", "Drum", "Cooling", "Heater", "--"];

/// One special event.
///
/// `index_into_timex` indexes the roast's `timex` array and is not a time in
/// seconds. `etype` is `0..=3` for the custom types and [`NO_EVENT_TYPE`] for
/// `--`. Values are internal event values (see `artisan_units`).
#[derive(Debug, Clone, PartialEq)]
pub struct SpecialEvent {
    /// Index into the roast's `timex` array.
    pub index_into_timex: i64,
    /// Event type: `0..=3` custom types, `4` for none.
    pub etype: i64,
    /// Internal event value, e.g. `10.1` for external value `91`.
    pub value: f64,
    /// Free-text description.
    pub description: String,
}

impl SpecialEvent {
    /// Creates an event.
    pub fn new(
        index_into_timex: i64,
        etype: i64,
        value: f64,
        description: impl Into<String>,
    ) -> Self {
        Self {
            index_into_timex,
            etype,
            value,
            description: description.into(),
        }
    }

    /// True if the type is one of the four custom types.
    pub fn is_custom_type(&self) -> bool {
        (0..CUSTOM_EVENT_TYPES).contains(&self.etype)
    }
}

/// The ordered list of special events of a roast.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventList {
    events: Vec<SpecialEvent>,
}

impl EventList {
    /// Creates an empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wraps existing events, keeping their order.
    pub fn from_events(events: Vec<SpecialEvent>) -> Self {
        Self { events }
    }

    /// Number of events.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// True if there are no events.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The events in list order.
    pub fn as_slice(&self) -> &[SpecialEvent] {
        &self.events
    }

    /// Mutable access to the events. Used by the clustering code, which edits values in place.
    pub(crate) fn as_mut_slice(&mut self) -> &mut [SpecialEvent] {
        &mut self.events
    }

    /// Iterates over the events in list order.
    pub fn iter(&self) -> std::slice::Iter<'_, SpecialEvent> {
        self.events.iter()
    }

    /// The event at `idx`, if any.
    pub fn get(&self, idx: usize) -> Option<&SpecialEvent> {
        self.events.get(idx)
    }

    /// Consumes the list and returns its events.
    pub fn into_vec(self) -> Vec<SpecialEvent> {
        self.events
    }

    /// Appends an event (`addEvent`).
    pub fn add_event(
        &mut self,
        index_into_timex: i64,
        etype: i64,
        description: impl Into<String>,
        value: f64,
    ) {
        self.events.push(SpecialEvent::new(
            index_into_timex,
            etype,
            value,
            description,
        ));
    }

    /// Replaces the event at `idx` (`setEvent`). Returns false, changing nothing, if `idx` is out of range.
    pub fn set_event(
        &mut self,
        idx: usize,
        index_into_timex: i64,
        etype: i64,
        description: impl Into<String>,
        value: f64,
    ) -> bool {
        match self.events.get_mut(idx) {
            Some(slot) => {
                *slot = SpecialEvent::new(index_into_timex, etype, value, description);
                true
            }
            None => false,
        }
    }

    /// Removes the events at `positions` (`deleteEvents`).
    ///
    /// Positions are removed from highest to lowest, so the caller can pass
    /// them in any order. Out-of-range positions are ignored.
    pub fn remove_positions(&mut self, positions: &[usize]) {
        let mut sorted: Vec<usize> = positions.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        for idx in sorted.into_iter().rev() {
            if idx < self.events.len() {
                self.events.remove(idx);
            }
        }
    }

    /// Sorts the events by time index (`orderEvents`).
    ///
    /// Negative indices are clamped to `0` first, as Python does. The sort is
    /// stable. Returns true if the order changed.
    pub fn order(&mut self) -> bool {
        for ev in &mut self.events {
            ev.index_into_timex = ev.index_into_timex.max(0);
        }
        let before: Vec<i64> = self.events.iter().map(|e| e.index_into_timex).collect();
        self.events.sort_by_key(|e| e.index_into_timex);
        let after: Vec<i64> = self.events.iter().map(|e| e.index_into_timex).collect();
        before != after
    }

    /// Value of the last event of type `etype` in list order (`lastEventValue`).
    pub fn last_value_of_type(&self, etype: i64) -> Option<f64> {
        self.events
            .iter()
            .rev()
            .find(|e| e.etype == etype)
            .map(|e| e.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> EventList {
        EventList::from_events(vec![
            SpecialEvent::new(30, 1, 2.0, "c"),
            SpecialEvent::new(-4, 0, 3.0, "a"),
            SpecialEvent::new(10, 0, 4.5, "b"),
            SpecialEvent::new(10, 2, 5.0, "d"),
        ])
    }

    #[test]
    fn order_clamps_and_is_stable() {
        let mut ev = sample();
        assert!(ev.order());
        let times: Vec<i64> = ev.iter().map(|e| e.index_into_timex).collect();
        assert_eq!(times, vec![0, 10, 10, 30]);
        let names: Vec<&str> = ev.iter().map(|e| e.description.as_str()).collect();
        assert_eq!(names, vec!["a", "b", "d", "c"]);
        assert!(!ev.order());
    }

    #[test]
    fn remove_positions_handles_any_order() {
        let mut ev = sample();
        ev.remove_positions(&[3, 1, 1, 99]);
        let names: Vec<&str> = ev.iter().map(|e| e.description.as_str()).collect();
        assert_eq!(names, vec!["c", "b"]);
    }

    #[test]
    fn set_and_add() {
        let mut ev = EventList::new();
        ev.add_event(5, 3, "x", 1.0);
        assert!(ev.set_event(0, 6, 1, "y", 2.0));
        assert!(!ev.set_event(1, 0, 0, "", 0.0));
        assert_eq!(ev.get(0), Some(&SpecialEvent::new(6, 1, 2.0, "y")));
    }

    #[test]
    fn last_value_of_type_uses_list_order() {
        let ev = sample();
        // list order, not time order: "b" (4.5) comes after "a" in the list
        assert_eq!(ev.last_value_of_type(0), Some(4.5));
        assert_eq!(ev.last_value_of_type(3), None);
    }
}

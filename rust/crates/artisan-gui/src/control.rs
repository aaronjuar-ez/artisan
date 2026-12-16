//! The roast control buttons as a pure state machine.
//!
//! Each button press becomes at most one [`Effect`], computed from the recorder's
//! monitoring and recording flags. The app applies the effect to the live session.

use artisan_profile::RoastEvent;

/// A control in the top bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// ON / OFF: monitoring (the device is read and the curves are drawn).
    Monitor,
    /// START / STOP: recording.
    Record,
    /// A roast event button.
    Event(RoastEvent),
}

/// What the recorder is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    pub monitoring: bool,
    pub recording: bool,
}

/// The recorder call a press asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    StartMonitoring,
    /// Also stops a running recording, as `Recorder::stop_monitoring` does.
    StopMonitoring,
    /// Starts monitoring first if needed.
    StartRecording,
    StopRecording,
    /// Sets the event, or undoes it if already set (`Recorder::mark_event`).
    Mark(RoastEvent),
}

/// Whether a control can be pressed in `state`. Event buttons need a recording.
pub fn enabled(control: Control, state: State) -> bool {
    match control {
        Control::Monitor | Control::Record => true,
        Control::Event(_) => state.recording,
    }
}

/// Whether a toggle shows its inverted (active) fill.
pub fn selected(control: Control, state: State) -> bool {
    match control {
        Control::Monitor => state.monitoring,
        Control::Record => state.recording,
        Control::Event(_) => false,
    }
}

/// The effect of pressing `control` in `state`, or `None` if the press does nothing.
pub fn plan(control: Control, state: State) -> Option<Effect> {
    match control {
        Control::Monitor if state.monitoring => Some(Effect::StopMonitoring),
        Control::Monitor => Some(Effect::StartMonitoring),
        Control::Record if state.recording => Some(Effect::StopRecording),
        Control::Record => Some(Effect::StartRecording),
        Control::Event(e) if state.recording => Some(Effect::Mark(e)),
        Control::Event(_) => None,
    }
}

/// Label for the monitor toggle: the action a press performs.
pub fn monitor_label(state: State) -> &'static str {
    if state.monitoring { "OFF" } else { "ON" }
}

/// Label for the record toggle: the action a press performs.
pub fn record_label(state: State) -> &'static str {
    if state.recording { "STOP" } else { "START" }
}

/// Whether the event has been set in `timeindex` (`Recorder::timeindex`). Uses the same rule as
/// `artisan_profile::Profile::event_index`: CHARGE is set at index 0 or more, the others above 0.
pub fn is_marked(timeindex: [i64; 8], event: RoastEvent) -> bool {
    let i = timeindex[event as usize];
    match event {
        RoastEvent::Charge => i >= 0,
        _ => i > 0,
    }
}

/// Event buttons in top-bar order.
pub const EVENT_BUTTONS: [RoastEvent; 8] = RoastEvent::ALL;

#[cfg(test)]
mod tests {
    use super::*;

    const IDLE: State = State { monitoring: false, recording: false };
    const MONITORING: State = State { monitoring: true, recording: false };
    const RECORDING: State = State { monitoring: true, recording: true };

    #[test]
    fn monitor_toggles_both_ways() {
        assert_eq!(plan(Control::Monitor, IDLE), Some(Effect::StartMonitoring));
        assert_eq!(plan(Control::Monitor, MONITORING), Some(Effect::StopMonitoring));
        assert_eq!(plan(Control::Monitor, RECORDING), Some(Effect::StopMonitoring));
    }

    #[test]
    fn record_starts_and_stops() {
        assert_eq!(plan(Control::Record, IDLE), Some(Effect::StartRecording));
        assert_eq!(plan(Control::Record, MONITORING), Some(Effect::StartRecording));
        assert_eq!(plan(Control::Record, RECORDING), Some(Effect::StopRecording));
    }

    #[test]
    fn event_buttons_only_work_while_recording() {
        for e in EVENT_BUTTONS {
            assert_eq!(plan(Control::Event(e), IDLE), None);
            assert_eq!(plan(Control::Event(e), MONITORING), None);
            assert_eq!(plan(Control::Event(e), RECORDING), Some(Effect::Mark(e)));
            assert!(!enabled(Control::Event(e), MONITORING));
            assert!(enabled(Control::Event(e), RECORDING));
        }
    }

    #[test]
    fn toggles_are_always_enabled_and_show_state() {
        for s in [IDLE, MONITORING, RECORDING] {
            assert!(enabled(Control::Monitor, s));
            assert!(enabled(Control::Record, s));
        }
        assert!(!selected(Control::Monitor, IDLE));
        assert!(selected(Control::Monitor, MONITORING));
        assert!(!selected(Control::Record, MONITORING));
        assert!(selected(Control::Record, RECORDING));
        assert!(!selected(Control::Event(RoastEvent::Drop), RECORDING));
    }

    #[test]
    fn labels_name_the_next_action() {
        assert_eq!(monitor_label(IDLE), "ON");
        assert_eq!(monitor_label(MONITORING), "OFF");
        assert_eq!(record_label(MONITORING), "START");
        assert_eq!(record_label(RECORDING), "STOP");
    }

    #[test]
    fn marked_follows_profile_rule() {
        let idle = [-1, 0, 0, 0, 0, 0, 0, 0];
        assert!(!is_marked(idle, RoastEvent::Charge));
        assert!(!is_marked(idle, RoastEvent::DryEnd));
        let set = [0, 5, 0, 0, 0, 0, 0, 0];
        assert!(is_marked(set, RoastEvent::Charge));
        assert!(is_marked(set, RoastEvent::DryEnd));
        assert!(!is_marked(set, RoastEvent::FcStart));
    }

    #[test]
    fn event_buttons_follow_top_bar_order() {
        let labels: Vec<&str> = EVENT_BUTTONS.iter().map(|e| e.label()).collect();
        assert_eq!(
            labels,
            ["CHARGE", "DRY END", "FC START", "FC END", "SC START", "SC END", "DROP", "COOL"]
        );
    }
}

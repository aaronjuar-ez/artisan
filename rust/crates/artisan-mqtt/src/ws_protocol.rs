//! Pure WebSocket message logic from `wsport.py`: request/response
//! correlation by message id, and the push messages that drive recording
//! (startRoasting, endRoasting, addEvent).

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};

use serde_json::Value;

use crate::pyjson;

/// JSON field names and push-message names (`wsport.py` attributes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolSettings {
    pub id_node: String,
    pub machine_node: String,
    pub command_node: String,
    pub data_node: String,
    pub push_message_node: String,
    pub request_data_command: String,
    pub charge_message: String,
    pub drop_message: String,
    pub add_event_message: String,
    pub event_node: String,
    pub dry_node: String,
    pub fcs_node: String,
    pub fce_node: String,
    pub scs_node: String,
    pub sce_node: String,
    /// Start recording when CHARGE arrives and recording is off.
    pub start_on_charge: bool,
    /// Stop monitoring two sampling periods after DROP while recording.
    pub off_on_drop: bool,
}

impl Default for ProtocolSettings {
    fn default() -> Self {
        ProtocolSettings {
            id_node: "id".into(),
            machine_node: "roasterID".into(),
            command_node: "command".into(),
            data_node: "data".into(),
            push_message_node: "pushMessage".into(),
            request_data_command: "getData".into(),
            charge_message: "startRoasting".into(),
            drop_message: "endRoasting".into(),
            add_event_message: "addEvent".into(),
            event_node: "event".into(),
            dry_node: "colorChangeEvent".into(),
            fcs_node: "firstCrackBeginningEvent".into(),
            fce_node: "firstCrackEndEvent".into(),
            scs_node: "secondCrackBeginningEvent".into(),
            sce_node: "secondCrackEndEvent".into(),
            start_on_charge: false,
            off_on_drop: false,
        }
    }
}

/// A push message from the server: `{"pushMessage": name, "data": ...}`.
#[derive(Debug, Clone, PartialEq)]
pub struct PushMessage {
    pub name: String,
    pub data: Option<Value>,
}

/// What the device sees of Artisan's recorder when a push message arrives.
#[derive(Debug, Clone, PartialEq)]
pub struct RecorderState {
    /// Recording is running (`qmc.flagstart`).
    pub flagstart: bool,
    /// Event time indexes: [CHARGE, DRY, FCs, FCe, SCs, SCe, DROP]. 0 means not yet set; -1 means unset CHARGE.
    pub timeindex: [i64; 7],
    /// Sampling period in ms (`qmc.delay`).
    pub delay: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Dry,
    FcStart,
    FcEnd,
    ScStart,
    ScEnd,
}

/// An action the application should take in response to a push message.
/// Python emits these as Qt signals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PushAction {
    ToggleRecorder,
    /// markCHARGE after a delay in ms.
    MarkChargeDelayed(f64),
    MarkDrop,
    ToggleMonitor,
    MarkEvent(EventKind),
}

/// Decides which actions a push message triggers (`wsport.consumer`, push branch).
pub fn push_actions(settings: &ProtocolSettings, msg: &PushMessage, rec: &RecorderState) -> Vec<PushAction> {
    let mut actions = Vec::new();
    let name = msg.name.as_str();
    if !settings.charge_message.is_empty() && name == settings.charge_message {
        if settings.start_on_charge && !rec.flagstart {
            actions.push(PushAction::ToggleRecorder);
        }
        if rec.timeindex[0] == -1 {
            let delay = if rec.flagstart { 1.0 } else { rec.delay * 2.0 };
            actions.push(PushAction::MarkChargeDelayed(delay));
        }
    } else if !settings.drop_message.is_empty() && name == settings.drop_message {
        if rec.flagstart && rec.timeindex[6] == 0 {
            actions.push(PushAction::MarkDrop);
        }
        if settings.off_on_drop && rec.flagstart {
            actions.push(PushAction::ToggleMonitor);
        }
    } else if !settings.add_event_message.is_empty() && name == settings.add_event_message && rec.flagstart {
        let event = msg.data.as_ref().and_then(|d| d.get(&settings.event_node)).and_then(Value::as_str);
        if let Some(event) = event {
            let table = [
                (settings.dry_node.as_str(), 1usize, EventKind::Dry),
                (settings.fcs_node.as_str(), 2, EventKind::FcStart),
                (settings.fce_node.as_str(), 3, EventKind::FcEnd),
                (settings.scs_node.as_str(), 4, EventKind::ScStart),
                (settings.sce_node.as_str(), 5, EventKind::ScEnd),
            ];
            // The first event whose name matches and whose time index is still unset wins.
            if let Some((_, _, kind)) = table.iter().find(|(node, idx, _)| event == *node && rec.timeindex[*idx] == 0) {
                actions.push(PushAction::MarkEvent(*kind));
            }
        }
    }
        actions
}

/// Pending request/response slots (`wsport.pending_events`).
///
/// `register` creates a waiting slot. `set_response` completes it and wakes
/// the waiting `Receiver`.
#[derive(Default)]
pub struct PendingRequests {
    slots: HashMap<u64, Slot>,
}

enum Slot {
    Waiting(Sender<Value>),
    Done(Value),
}

impl PendingRequests {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers request `id` and returns a receiver that fires when the response arrives.
    pub fn register(&mut self, id: u64) -> Receiver<Value> {
        let (tx, rx) = channel();
        self.slots.insert(id, Slot::Waiting(tx));
        rx
    }

    /// Removes the slot for `id`. Returns false when there was none (Python raises KeyError).
    pub fn remove(&mut self, id: u64) -> bool {
        self.slots.remove(&id).is_some()
    }

    /// Stores the response for `id`, waking the waiter. No-op for unknown ids or already completed slots.
    pub fn set_response(&mut self, id: u64, value: Value) -> bool {
        match self.slots.get(&id) {
            Some(Slot::Waiting(tx)) => {
                let _ = tx.send(value.clone());
                self.slots.insert(id, Slot::Done(value));
                true
            }
            _ => false,
        }
    }

    /// Takes the response for `id` if it has arrived. Always removes the slot.
    pub fn get_response(&mut self, id: u64) -> Option<Value> {
        match self.slots.remove(&id) {
            Some(Slot::Done(v)) => Some(v),
            _ => None,
        }
    }

    pub fn contains(&self, id: u64) -> bool {
        self.slots.contains_key(&id)
    }

    pub fn is_waiting(&self, id: u64) -> bool {
        matches!(self.slots.get(&id), Some(Slot::Waiting(_)))
    }
}

/// Result of parsing one JSON line from the server.
#[derive(Debug, Clone, PartialEq)]
pub enum Inbound {
    /// A reply to a request (the object contains `id_node`).
    Response { id: Option<u64>, value: Value },
    Push(PushMessage),
    Ignored,
}

/// Classifies one decoded JSON value (`wsport.consumer`).
pub fn classify(settings: &ProtocolSettings, value: Value) -> Inbound {
    let obj = match value.as_object() {
        Some(o) => o,
        None => return Inbound::Ignored,
    };
    if obj.contains_key(&settings.id_node) {
        let id = obj.get(&settings.id_node).and_then(Value::as_u64);
        return Inbound::Response { id, value };
    }
    if !settings.push_message_node.is_empty() {
        if let Some(name) = obj.get(&settings.push_message_node).and_then(Value::as_str) {
            return Inbound::Push(PushMessage {
                name: name.to_string(),
                data: obj.get(&settings.data_node).cloned(),
            });
        }
    }
    Inbound::Ignored
}

/// Parses one line and applies it. Replies complete `pending`. Push messages are returned.
pub fn consume_line(
    settings: &ProtocolSettings,
    pending: &mut PendingRequests,
    line: &str,
) -> Result<Option<PushMessage>, serde_json::Error> {
    let value: Value = serde_json::from_str(line)?;
    match classify(settings, value) {
        Inbound::Response { id: Some(id), value } => {
            pending.set_response(id, value);
            Ok(None)
        }
        Inbound::Response { id: None, .. } => Ok(None),
        Inbound::Push(msg) => Ok(Some(msg)),
        Inbound::Ignored => Ok(None),
    }
}

/// Splits a frame on newlines and consumes each non-empty line. Malformed lines are skipped and counted.
/// Python instead aborts the connection; this port keeps going.
pub fn consume_text(settings: &ProtocolSettings, pending: &mut PendingRequests, text: &str) -> (Vec<PushMessage>, usize) {
    let mut pushes = Vec::new();
    let mut bad = 0;
    for line in text.split('\n') {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match consume_line(settings, pending, line) {
            Ok(Some(msg)) => pushes.push(msg),
            Ok(None) => {}
            Err(_) => bad += 1,
        }
    }
    (pushes, bad)
}

/// Serialises an outgoing request as Python does: compact separators, ASCII-only.
pub fn encode_request(request: &Value) -> String {
    pyjson::dumps(request, true)
}

#[cfg(test)]
mod tests {
    //! Ports of `src/test/unitary/artisanlib/test_wsport.py`, plus push-message cases.
    use super::*;
    use serde_json::json;

    fn s() -> ProtocolSettings {
        ProtocolSettings::default()
    }

    fn rec(flagstart: bool, timeindex: [i64; 7]) -> RecorderState {
        RecorderState { flagstart, timeindex, delay: 3.0 }
    }

    fn push(name: &str, data: Option<Value>) -> PushMessage {
        PushMessage { name: name.into(), data }
    }

    // --- TestWSPortInitialization (protocol-level defaults) ---

    #[test]
    fn json_nodes_defaults() {
        let p = s();
        assert_eq!(p.id_node, "id");
        assert_eq!(p.machine_node, "roasterID");
        assert_eq!(p.command_node, "command");
        assert_eq!(p.data_node, "data");
        assert_eq!(p.push_message_node, "pushMessage");
        assert_eq!(p.request_data_command, "getData");
    }

    #[test]
    fn push_message_defaults() {
        let p = s();
        assert_eq!(p.charge_message, "startRoasting");
        assert_eq!(p.drop_message, "endRoasting");
        assert_eq!(p.add_event_message, "addEvent");
    }

    #[test]
    fn event_node_defaults() {
        let p = s();
        assert_eq!(p.event_node, "event");
        assert_eq!(p.dry_node, "colorChangeEvent");
        assert_eq!(p.fcs_node, "firstCrackBeginningEvent");
        assert_eq!(p.fce_node, "firstCrackEndEvent");
        assert_eq!(p.scs_node, "secondCrackBeginningEvent");
        assert_eq!(p.sce_node, "secondCrackEndEvent");
    }

    #[test]
    fn flag_defaults() {
        let p = s();
        assert!(!p.start_on_charge);
        assert!(!p.off_on_drop);
    }

    #[test]
    fn pending_starts_empty() {
        let p = PendingRequests::new();
        assert!(!p.contains(1));
    }

    // --- TestWSPortRequestEventHandling ---

    #[test]
    fn register_request_creates_unset_event() {
        let mut p = PendingRequests::new();
        let rx = p.register(12345);
        assert!(p.contains(12345));
        assert!(p.is_waiting(12345));
        assert!(rx.try_recv().is_err(), "event must not be set yet");
    }

    #[test]
    fn remove_request_response_success() {
        let mut p = PendingRequests::new();
        p.register(12345);
        assert!(p.remove(12345));
        assert!(!p.contains(12345));
    }

    #[test]
    fn remove_request_response_nonexistent() {
        let mut p = PendingRequests::new();
        assert!(!p.remove(99999));
    }

    #[test]
    fn set_request_response_with_event_wakes_waiter() {
        let mut p = PendingRequests::new();
        let rx = p.register(12345);
        let response = json!({"result": "success", "data": "test"});
        assert!(p.set_response(12345, response.clone()));
        assert_eq!(rx.try_recv().unwrap(), response);
        assert_eq!(p.get_response(12345), Some(response));
    }

    #[test]
    fn set_request_response_nonexistent_id_is_noop() {
        let mut p = PendingRequests::new();
        assert!(!p.set_response(99999, json!({"result": "success"})));
        assert!(!p.contains(99999));
    }

    #[test]
    fn get_request_response_success() {
        let mut p = PendingRequests::new();
        p.register(12345);
        p.set_response(12345, json!({"result": "success", "data": "test"}));
        assert_eq!(p.get_response(12345), Some(json!({"result": "success", "data": "test"})));
        assert!(!p.contains(12345), "removed after retrieval");
    }

    #[test]
    fn get_request_response_while_pending_is_none_and_removes() {
        let mut p = PendingRequests::new();
        p.register(12345);
        assert_eq!(p.get_response(12345), None);
        assert!(!p.contains(12345));
    }

    #[test]
    fn get_request_response_nonexistent() {
        let mut p = PendingRequests::new();
        assert_eq!(p.get_response(99999), None);
    }

    // --- TestWSPortMessageHandling ---

    #[test]
    fn consumer_with_id_node_completes_pending_request() {
        let mut p = PendingRequests::new();
        let rx = p.register(12345);
        let msg = json!({"id": 12345, "result": "success", "data": "test"}).to_string();
        let (pushes, bad) = consume_text(&s(), &mut p, &msg);
        assert!(pushes.is_empty());
        assert_eq!(bad, 0);
        let got = rx.try_recv().expect("waiter woken");
        assert_eq!(got["id"], json!(12345));
        assert_eq!(p.get_response(12345).unwrap()["id"], json!(12345));
    }

    #[test]
    fn consumer_with_invalid_json_errors() {
        let mut p = PendingRequests::new();
        assert!(consume_line(&s(), &mut p, "invalid json {").is_err());
    }

    #[test]
    fn consume_text_skips_bad_lines_and_counts_them() {
        let mut p = PendingRequests::new();
        let (pushes, bad) = consume_text(&s(), &mut p, "{\"pushMessage\":\"startRoasting\"}\nnot json\n\n");
        assert_eq!(pushes, vec![push("startRoasting", None)]);
        assert_eq!(bad, 1);
    }

    #[test]
    fn id_takes_priority_over_push_message() {
        let v = json!({"id": 1, "pushMessage": "endRoasting"});
        assert!(matches!(classify(&s(), v), Inbound::Response { id: Some(1), .. }));
    }

    #[test]
    fn non_object_and_unknown_messages_are_ignored() {
        assert_eq!(classify(&s(), json!([1, 2])), Inbound::Ignored);
        assert_eq!(classify(&s(), json!({"other": 1})), Inbound::Ignored);
        assert_eq!(classify(&s(), json!({"pushMessage": 5})), Inbound::Ignored);
    }

    #[test]
    fn push_message_carries_data() {
        let v = json!({"pushMessage": "setRoastingProcessName", "data": {"name": "Test roast 123"}});
        assert_eq!(
            classify(&s(), v),
            Inbound::Push(push("setRoastingProcessName", Some(json!({"name": "Test roast 123"}))))
        );
    }

    // --- Push actions (wsport.consumer push branch) ---

    #[test]
    fn charge_starts_recorder_when_configured_and_marks_charge_with_delay() {
        let mut p = s();
        p.start_on_charge = true;
        let m = push("startRoasting", None);
        assert_eq!(
            push_actions(&p, &m, &rec(false, [-1, 0, 0, 0, 0, 0, 0])),
            vec![PushAction::ToggleRecorder, PushAction::MarkChargeDelayed(6.0)]
        );
    }

    #[test]
    fn charge_while_recording_marks_charge_immediately() {
        let m = push("startRoasting", None);
        assert_eq!(push_actions(&s(), &m, &rec(true, [-1, 0, 0, 0, 0, 0, 0])), vec![PushAction::MarkChargeDelayed(1.0)]);
    }

    #[test]
    fn charge_ignored_when_charge_already_marked() {
        let m = push("startRoasting", None);
        assert!(push_actions(&s(), &m, &rec(true, [5, 0, 0, 0, 0, 0, 0])).is_empty());
    }

    #[test]
    fn drop_marks_drop_and_toggles_monitor_when_configured() {
        let mut p = s();
        p.off_on_drop = true;
        let m = push("endRoasting", None);
        assert_eq!(
            push_actions(&p, &m, &rec(true, [1, 0, 0, 0, 0, 0, 0])),
            vec![PushAction::MarkDrop, PushAction::ToggleMonitor]
        );
    }

    #[test]
    fn drop_when_not_recording_does_nothing() {
        let mut p = s();
        p.off_on_drop = true;
        assert!(push_actions(&p, &push("endRoasting", None), &rec(false, [0; 7])).is_empty());
    }

    #[test]
    fn drop_already_set_does_not_mark_again() {
        let m = push("endRoasting", None);
        assert!(push_actions(&s(), &m, &rec(true, [1, 0, 0, 0, 0, 0, 9])).is_empty());
    }

    #[test]
    fn add_event_marks_each_unset_event_once() {
        let cases = [
            ("colorChangeEvent", EventKind::Dry, 1),
            ("firstCrackBeginningEvent", EventKind::FcStart, 2),
            ("firstCrackEndEvent", EventKind::FcEnd, 3),
            ("secondCrackBeginningEvent", EventKind::ScStart, 4),
            ("secondCrackEndEvent", EventKind::ScEnd, 5),
        ];
        for (name, kind, idx) in cases {
            let m = push("addEvent", Some(json!({"event": name})));
            let mut ti = [1, 0, 0, 0, 0, 0, 0];
            assert_eq!(push_actions(&s(), &m, &rec(true, ti)), vec![PushAction::MarkEvent(kind)], "{name}");
            ti[idx] = 7;
            assert!(push_actions(&s(), &m, &rec(true, ti)).is_empty(), "{name} already set");
        }
    }

    #[test]
    fn add_event_ignored_when_not_recording_or_without_event() {
        let m = push("addEvent", Some(json!({"event": "colorChangeEvent"})));
        assert!(push_actions(&s(), &m, &rec(false, [0; 7])).is_empty());
        assert!(push_actions(&s(), &push("addEvent", Some(json!({"x": 1}))), &rec(true, [0; 7])).is_empty());
        assert!(push_actions(&s(), &push("addEvent", None), &rec(true, [0; 7])).is_empty());
    }

    #[test]
    fn empty_message_names_disable_handlers() {
        let mut p = s();
        p.charge_message = String::new();
        assert!(push_actions(&p, &push("", None), &rec(true, [-1; 7])).is_empty());
    }

    // --- Outgoing encoding ---

    #[test]
    fn request_encoding_is_compact_and_ascii() {
        let req = json!({"command": "getData", "id": 7, "roasterID": 0, "name": "café"});
        assert_eq!(encode_request(&req), r#"{"command":"getData","id":7,"roasterID":0,"name":"caf\u00e9"}"#);
    }
}

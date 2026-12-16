//! Kaleido roaster WebSocket text protocol codec. Port of the message codec in `artisanlib/kaleido.py`.
//!
//! Transport (WebSocket, ping/await timing, the write queue) belongs to the host. This module
//! provides the encoder (`create_msg`), the decoder for `{sid,VAR:value,...}` frames, typed state
//! storage, and the message decisions of `pidON`/`pidOFF`/`setSV`/`markTP`.
//!
//! NOTE: `create_msg` reproduces the shipping Python logic, in which float variables are sent
//! with `.0f` (integer) formatting and integer variables with one decimal. The comments in the
//! source and the commented-out tests describe the opposite. See the crate report.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::py_round;

pub const DEFAULT_DATA_STREAM: &str = "A0";
/// Prefix for single-variable await keys, as `_single_await_var_prefix` in the source.
pub const SINGLE_AWAIT_PREFIX: &str = "!";

pub const OPEN_TIMEOUT: Duration = Duration::from_secs(6);
pub const INIT_TIMEOUT: Duration = Duration::from_secs(6);
pub const PING_TIMEOUT: Duration = Duration::from_millis(1200);
pub const SEND_TIMEOUT: Duration = Duration::from_millis(600);
pub const READ_TIMEOUT: Duration = Duration::from_secs(5);
pub const PING_RETRY_DELAY: Duration = Duration::from_secs(1);
pub const RECONNECT_DELAY: Duration = Duration::from_millis(500);
pub const SEND_BUTTON_TIMEOUT: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarKind {
    Int,
    Float,
    Str,
}

/// Classifies a variable name (`intVar`, `floatVar`, `strVar`).
pub fn var_kind(var: &str) -> VarKind {
    match var {
        "sid" | "HP" | "FC" | "RC" | "AH" | "HS" | "EV" | "CS" => VarKind::Int,
        "TU" | "SC" | "CL" | "SN" => VarKind::Str,
        _ => VarKind::Float,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Str(String),
}

/// One variable set by a received message.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub var: String,
    pub value: Value,
    /// True if the message carried exactly one var/value pair (the host clears the `!var` await key).
    pub single_response: bool,
}

/// Last known device state, keyed by variable.
#[derive(Debug, Clone, Default)]
pub struct State {
    values: BTreeMap<String, Value>,
}

impl State {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.values.clear();
    }

    pub fn get(&self, var: &str) -> Option<&Value> {
        self.values.get(var)
    }

    /// Device status id, or `None` before the first message.
    pub fn sid(&self) -> Option<i64> {
        match self.values.get("sid") {
            Some(Value::Int(i)) => Some(*i),
            _ => None,
        }
    }

    fn float_or(&self, var: &str, default: f64) -> f64 {
        match self.values.get(var) {
            Some(Value::Float(f)) => *f,
            Some(Value::Int(i)) => *i as f64,
            _ => default,
        }
    }

    fn int_or(&self, var: &str, default: i64) -> i64 {
        match self.values.get(var) {
            Some(Value::Int(i)) => *i,
            _ => default,
        }
    }

    /// `getBTET`: `(bt, et, sid)`, or `(-1, -1, 0)` before the first status.
    pub fn bt_et_sid(&self) -> (f64, f64, i64) {
        match self.sid() {
            Some(sid) => (self.float_or("BT", -1.0), self.float_or("ET", -1.0), sid),
            None => (-1.0, -1.0, 0),
        }
    }

    /// `getSVAT`: `(set point, ambient)`.
    pub fn sv_at(&self) -> (f64, f64) {
        (self.float_or("TS", -1.0), self.float_or("AT", -1.0))
    }

    /// `getDrumAH`: `(drum speed, auto heating)`.
    pub fn drum_ah(&self) -> (f64, f64) {
        (self.int_or("RC", -1) as f64, self.int_or("AH", -1) as f64)
    }

    /// `getHeaterFan`: `(heater power, fan speed)`.
    pub fn heater_fan(&self) -> (f64, f64) {
        (self.int_or("HP", -1) as f64, self.int_or("FC", -1) as f64)
    }

    /// Parses `{sid,VAR:value,...}` and stores the values. Returns the updates applied, or an
    /// empty list for a malformed message. Mirrors `process_message`: if a value fails to
    /// convert to a number for an integer variable, the remaining pairs are skipped.
    pub fn process_message(&mut self, message: &str) -> Vec<Update> {
        if !(message.len() > 2 && message.starts_with('{') && message.ends_with('}')) {
            return Vec::new();
        }
        let inner = &message[1..message.len() - 1];
        let elems: Vec<&str> = inner.split(',').collect();
        let Ok(sid_f) = elems[0].parse::<f64>() else {
            return Vec::new();
        };
        if !sid_f.is_finite() {
            return Vec::new();
        }
        let sid = py_round(sid_f) as i64;
        let mut updates = Vec::new();
        self.values.insert("sid".to_owned(), Value::Int(sid));
        updates.push(Update {
            var: "sid".to_owned(),
            value: Value::Int(sid),
            single_response: false,
        });

        let single = elems.len() - 1 == 1;
        for el in &elems[1..] {
            let comp: Vec<&str> = el.split(':').collect();
            if comp.len() > 1 {
                match self.set_value(comp[0], comp[1]) {
                    Some(value) => updates.push(Update {
                        var: comp[0].to_owned(),
                        value,
                        single_response: single,
                    }),
                    None => break,
                }
            }
        }
        updates
    }

    /// Returns the stored value, or `None` if the value cannot be converted for an integer variable.
    fn set_value(&mut self, var: &str, raw: &str) -> Option<Value> {
        let value = match var_kind(var) {
            VarKind::Int => {
                let f = raw.trim().parse::<f64>().ok()?;
                if !f.is_finite() {
                    return None;
                }
                Value::Int(py_round(f) as i64)
            }
            VarKind::Str => Value::Str(raw.to_owned()),
            VarKind::Float => match raw.trim().parse::<f64>() {
                Ok(f) => Value::Float(f),
                // unknown or non-numeric value: keep the original text
                Err(_) => Value::Str(raw.to_owned()),
            },
        };
        self.values.insert(var.to_owned(), value.clone());
        Some(value)
    }
}

/// Python `repr`-style formatting for non-finite floats (`nan`, `inf`, `-inf`).
fn py_nonfinite(f: f64) -> String {
    if f.is_nan() {
        "nan".to_owned()
    } else if f > 0.0 {
        "inf".to_owned()
    } else {
        "-inf".to_owned()
    }
}

/// Python `f'{f:.{n}f'}` for finite values (round half to even on the exact binary value).
fn fmt_fixed(f: f64, n: usize) -> String {
    if f.is_finite() {
        format!("{:.*}", n, f)
    } else {
        py_nonfinite(f)
    }
}

/// Strips trailing zeros and then a trailing decimal point: `rstrip('0').rstrip('.')`.
fn strip_zeros(s: &str) -> &str {
    s.trim_end_matches('0').trim_end_matches('.')
}

/// Encodes a message as `create_msg` does. `value = None` makes a query `{[TAG]}`.
pub fn create_msg(tag: &str, value: Option<&str>) -> String {
    let Some(value) = value else {
        return format!("{{[{tag}]}}\n");
    };
    let encoded: String = match var_kind(tag) {
        VarKind::Str => value.to_owned(),
        kind => match value.trim().parse::<f64>() {
            Ok(f) if kind == VarKind::Float => fmt_fixed(f, 0),
            Ok(f) => strip_zeros(&fmt_fixed(f, 1)).to_owned(),
            Err(_) => value.to_owned(), // non-numeric such as "UP" or "DW"
        },
    };
    format!("{{[{tag} {encoded}]}}\n")
}

/// The data-read request sent for `getBTET` (`send_request('RD', 'A0', 'BT')`).
pub fn read_data_request() -> String {
    create_msg("RD", Some(DEFAULT_DATA_STREAM))
}

/// The messages sent during initialization: ping, temperature unit, start guard.
pub fn init_messages(mode: &str) -> Vec<String> {
    vec![
        create_msg("PI", None),
        create_msg("TU", Some(mode)),
        create_msg("SC", Some("AR")),
    ]
}

/// `pidON`: message to send if the PID is known to be off (`AH` is 0). Unknown state sends nothing.
pub fn pid_on(state: &State) -> Option<String> {
    (state.int_or("AH", -1) == 0).then(|| create_msg("AH", Some("1")))
}

/// `pidOFF`: message to send unless the PID is known to be off. Unknown state sends `AH 0`.
pub fn pid_off(state: &State) -> Option<String> {
    (state.int_or("AH", -1) != 0).then(|| create_msg("AH", Some("0")))
}

/// `setSV`: message to send if the set point differs. The value is formatted with one decimal
/// and trailing zeros removed before encoding, as in the source.
pub fn set_sv(state: &State, sv: f64) -> Option<String> {
    let current = state.float_or("TS", -1.0);
    (current != sv).then(|| create_msg("TS", Some(strip_zeros(&format!("{:.1}", sv)))))
}

/// `markTP`: marks a turning point (`EV 2`).
pub fn mark_tp() -> String {
    create_msg("EV", Some("2"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_variables() {
        assert_eq!(var_kind("sid"), VarKind::Int);
        assert_eq!(var_kind("HP"), VarKind::Int);
        assert_eq!(var_kind("TU"), VarKind::Str);
        assert_eq!(var_kind("SN"), VarKind::Str);
        assert_eq!(var_kind("BT"), VarKind::Float);
    }

    #[test]
    fn creates_queries_and_commands() {
        assert_eq!(create_msg("PI", None), "{[PI]}\n");
        assert_eq!(create_msg("TU", Some("C")), "{[TU C]}\n");
        assert_eq!(create_msg("AH", Some("1")), "{[AH 1]}\n");
        assert_eq!(create_msg("RD", Some("A0")), "{[RD A0]}\n");
        assert_eq!(create_msg("SC", Some("AR")), "{[SC AR]}\n");
    }

    #[test]
    fn int_variables_are_sent_with_one_decimal_stripped() {
        assert_eq!(create_msg("HP", Some("75")), "{[HP 75]}\n");
        assert_eq!(create_msg("HP", Some("75.0")), "{[HP 75]}\n");
        assert_eq!(create_msg("HP", Some("UP")), "{[HP UP]}\n");
    }

    #[test]
    fn float_variables_are_sent_as_rounded_integers_as_in_source() {
        // Shipping behaviour (see module note): float tags use `.0f`.
        assert_eq!(create_msg("TS", Some("200.0")), "{[TS 200]}\n");
        assert_eq!(create_msg("TS", Some("200.5")), "{[TS 200]}\n");
        assert_eq!(create_msg("TS", Some("201.5")), "{[TS 202]}\n");
        assert_eq!(create_msg("TS", Some("DW")), "{[TS DW]}\n");
    }

    #[test]
    fn set_sv_formats_then_encodes() {
        let s = State::new();
        assert_eq!(set_sv(&s, 200.0).as_deref(), Some("{[TS 200]}\n"));
        assert_eq!(set_sv(&s, 185.7).as_deref(), Some("{[TS 186]}\n"));
    }

    #[test]
    fn parses_status_frame_and_reports_updates() {
        let mut s = State::new();
        let updates = s.process_message("{5,BT:200.5,ET:180.0}");
        assert_eq!(s.sid(), Some(5));
        assert_eq!(s.bt_et_sid(), (200.5, 180.0, 5));
        assert_eq!(updates.len(), 3);
        assert!(!updates[1].single_response);
    }

    #[test]
    fn single_pair_flag_is_set() {
        let mut s = State::new();
        let updates = s.process_message("{5,BT:200.5}");
        assert!(updates[1].single_response);
        assert_eq!(updates[0].value, Value::Int(5));
    }

    #[test]
    fn sid_is_rounded_half_to_even() {
        let mut s = State::new();
        s.process_message("{5.7}");
        assert_eq!(s.sid(), Some(6));
        s.process_message("{4.5}");
        assert_eq!(s.sid(), Some(4));
        s.process_message("{5.5}");
        assert_eq!(s.sid(), Some(6));
    }

    #[test]
    fn rejects_malformed_messages() {
        let mut s = State::new();
        assert!(s.process_message("5,BT:200.5}").is_empty());
        assert!(s.process_message("{5,BT:200.5").is_empty());
        assert!(s.process_message("{}").is_empty());
        assert!(s.process_message("[5,BT:200.5]").is_empty());
        assert!(s.process_message("{invalid}").is_empty());
        assert_eq!(s.sid(), None);
        assert_eq!(s.bt_et_sid(), (-1.0, -1.0, 0));
    }

    #[test]
    fn non_numeric_integer_value_stops_processing() {
        let mut s = State::new();
        let updates = s.process_message("{3,HP:abc,BT:100}");
        assert_eq!(updates.len(), 1); // only sid
        assert_eq!(s.get("BT"), None);
    }

    #[test]
    fn unknown_float_value_is_kept_as_text() {
        let mut s = State::new();
        s.process_message("{1,BT:oops}");
        assert_eq!(s.get("BT"), Some(&Value::Str("oops".to_owned())));
    }

    #[test]
    fn getters_return_defaults() {
        let s = State::new();
        assert_eq!(s.sv_at(), (-1.0, -1.0));
        assert_eq!(s.drum_ah(), (-1.0, -1.0));
        assert_eq!(s.heater_fan(), (-1.0, -1.0));
        let mut s = State::new();
        s.process_message("{5,TS:200,AT:25.5,RC:120,AH:1,HP:75,FC:50}");
        assert_eq!(s.sv_at(), (200.0, 25.5));
        assert_eq!(s.drum_ah(), (120.0, 1.0));
        assert_eq!(s.heater_fan(), (75.0, 50.0));
    }

    #[test]
    fn pid_commands_follow_state() {
        let mut s = State::new();
        assert_eq!(pid_on(&s), None); // unknown: nothing sent
        assert_eq!(pid_off(&s).as_deref(), Some("{[AH 0]}\n")); // unknown: sent
        s.process_message("{1,AH:0}");
        assert_eq!(pid_on(&s).as_deref(), Some("{[AH 1]}\n"));
        assert_eq!(pid_off(&s), None);
    }

    #[test]
    fn init_and_markers() {
        assert_eq!(
            init_messages("C"),
            vec!["{[PI]}\n", "{[TU C]}\n", "{[SC AR]}\n"]
        );
        assert_eq!(mark_tp(), "{[EV 2]}\n");
        assert_eq!(read_data_request(), "{[RD A0]}\n");
    }
}

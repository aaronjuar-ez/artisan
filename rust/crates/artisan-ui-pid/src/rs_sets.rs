//! The stored ramp/soak sets of the software PID (`RS_sv*` in `artisanlib/pid_control.py`),
//! the `pidRS(...)` command that loads one of them, and their JSON form.
//!
//! Python keeps three sets (`RSLen`), each with a label and 8 rows. Loading a set copies its
//! label and rows into the active table (`setRSpattern`, pid_control.py:1824). Storing copies the
//! active table into a set. Python has no such action: its RS tabs store on OK
//! (`saveRSs`, pid_dialogs.py:1552). The panel's Store button is the Rust equivalent.
//!
//! The sets are plain data here. The app keeps them with the other PID settings
//! (`PidController::settings`), in the same JSON object as the rest.

use crate::controller::{PidController, PidSettings, RampSoakRow, MAX_SEGMENTS};
use serde_json::{json, Value};

#[cfg(test)]
mod tests;

/// Number of stored ramp/soak sets (`RSLen`, pid_control.py:1191).
pub const RS_SETS: usize = 3;

/// Python passes only the first 300 characters of the `pidRS` argument to `eval()`
/// (`eval_limit`, main.py:8563).
const EVAL_LIMIT: usize = 300;

/// One stored ramp/soak set: its label and its rows (`RS_svLabels[n]` and the seven
/// `RS_sv*[n]` lists). The default has 8 empty rows, as `RS_svValues` etc. start out in
/// pid_control.py:1192-1198.
#[derive(Debug, Clone, PartialEq)]
pub struct RsSet {
    /// Label of the set (`RS_svLabels`). `pidRS('label')` finds the set by it.
    pub label: String,
    /// Rows of the set, at most [`MAX_SEGMENTS`].
    pub rows: Vec<RampSoakRow>,
}

impl Default for RsSet {
    fn default() -> Self {
        Self { label: String::new(), rows: vec![RampSoakRow::default(); MAX_SEGMENTS] }
    }
}

/// What `pidRS(...)` did. [`PidRsOutcome::echoes`] says whether Python echoes the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PidRsOutcome {
    /// Set `n` (0-based) was loaded into the active table.
    Loaded(usize),
    /// A number outside `1..=RS_SETS`: Python echoes the command, and nothing is loaded.
    OutOfRange,
    /// Nothing was loaded and nothing is echoed.
    Ignored,
}

impl PidRsOutcome {
    /// Whether Python sends the `Artisan Command: pidRS(...)` echo (main.py:10449-10458).
    pub fn echoes(self) -> bool {
        !matches!(self, PidRsOutcome::Ignored)
    }
}

impl PidSettings {
    /// Index (0-based) of the first set labelled `label`, as `findRSset` (pid_control.py:1842).
    /// The match is exact and case-sensitive. An empty label matches an empty set label, and
    /// every new set has one, so `pidRS('')` loads set 1.
    pub fn find_rs_set(&self, label: &str) -> Option<usize> {
        self.rs_sets.iter().position(|set| set.label == label)
    }

    /// Copies set `n` (0-based) into the label and rows of the active table, as `setRSpattern`
    /// (pid_control.py:1824). Returns `false` when there is no set `n`. Python then does nothing.
    /// Only the label and rows change, as in Python: the alarms already triggered are kept.
    pub fn load_rs_set(&mut self, n: usize) -> bool {
        let Some(set) = self.rs_sets.get(n) else {
            return false;
        };
        self.label = set.label.clone();
        self.rows = set.rows.clone();
        true
    }

    /// Copies the active label and rows into set `n` (0-based). Returns `false` when there is no set `n`.
    pub fn store_rs_set(&mut self, n: usize) -> bool {
        let Some(set) = self.rs_sets.get_mut(n) else {
            return false;
        };
        set.label = self.label.clone();
        set.rows = self.rows.clone();
        true
    }
}

impl PidController {
    /// Loads set `n` (0-based) into the active table. Ramp/soak restarts from the new rows as
    /// [`PidController::set_settings`] does for any table edit. Returns `false` when there is no set `n`.
    pub fn load_rs_set(&mut self, n: usize) -> bool {
        let mut s = self.settings().clone();
        if !s.load_rs_set(n) {
            return false;
        }
        self.set_settings(s);
        true
    }

    /// Stores the active table into set `n` (0-based). Returns `false` when there is no set `n`.
    pub fn store_rs_set(&mut self, n: usize) -> bool {
        let mut s = self.settings().clone();
        if !s.store_rs_set(n) {
            return false;
        }
        self.set_settings(s);
        true
    }

    /// Applies the argument of `pidRS(...)`, as main.py reads it (action 20, lines 10441-10458).
    ///
    /// * A number (`pidRS(2)`, `pidRS(2.9)`, `pidRS('2')`, `pidRS(True)`) selects set `n` when
    ///   `1 <= n <= RS_SETS` (`n - 1` is the index). Python takes `int()` of the value, so 2.9 is 2.
    ///   A number outside the range is echoed and does nothing. A number of 0 or below does nothing.
    /// * Otherwise a quoted label (`pidRS('Roast')`) selects the first set with that label.
    ///   An unknown label does nothing.
    /// * `numbers_apply` is `false` on devices 0 and 26. Python ignores numbers there, and a
    ///   label still works.
    ///
    /// Expressions are not evaluated (`pidRS(1+1)` does nothing here, where Python loads set 2),
    /// as in `artisan-gui`'s command parser.
    pub fn pid_rs_command(&mut self, arg: &str, numbers_apply: bool) -> PidRsOutcome {
        match read_arg(arg) {
            Arg::Number(rs) => {
                if !numbers_apply || rs <= 0 {
                    PidRsOutcome::Ignored
                } else if rs <= RS_SETS as i128 {
                    let n = (rs - 1) as usize;
                    self.load_rs_set(n);
                    PidRsOutcome::Loaded(n)
                } else {
                    PidRsOutcome::OutOfRange
                }
            }
            Arg::Label(label) => match self.settings().find_rs_set(&label) {
                Some(n) => {
                    self.load_rs_set(n);
                    PidRsOutcome::Loaded(n)
                }
                None => PidRsOutcome::Ignored,
            },
            Arg::Unreadable => PidRsOutcome::Ignored,
        }
    }
}

/// The argument of `pidRS`, after Python's `eval` and `int()` (main.py:10442-10458).
#[derive(Debug, Clone, PartialEq)]
enum Arg {
    /// `int(eval(arg))` works. Python takes the set number from it.
    Number(i128),
    /// `int(eval(arg))` fails and `str(eval(arg))` is the label.
    Label(String),
    /// Python's `eval` fails (a bare name, an expression, bad quoting), so nothing is done.
    Unreadable,
}

fn read_arg(arg: &str) -> Arg {
    let text: String = arg.chars().take(EVAL_LIMIT).collect();
    let t = text.trim();
    if let Some(inner) = string_literal(t) {
        // int('2') works, so a quoted number is a number.
        return match py_int(inner) {
            Some(n) => Arg::Number(n),
            None => Arg::Label(inner.to_owned()),
        };
    }
    match t {
        "True" => return Arg::Number(1),
        "False" => return Arg::Number(0),
        _ => {}
    }
    if let Some(n) = py_int_literal(t) {
        return Arg::Number(n);
    }
    if let Some(f) = py_float_literal(t) {
        // int(float) truncates toward zero; a value too large for i128 is not handled.
        let truncated = f.trunc();
        if truncated.abs() < 1e30 {
            return Arg::Number(truncated as i128);
        }
    }
    Arg::Unreadable
}

/// The text of a plain Python string literal, `'...'` or `"..."`. Escapes are not handled: a
/// backslash makes the literal unreadable here.
fn string_literal(t: &str) -> Option<&str> {
    let quote = t.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let inner = t.strip_prefix(quote)?.strip_suffix(quote)?;
    if inner.contains(quote) || inner.contains('\\') {
        return None;
    }
    Some(inner)
}

/// `int(text)` for a string: surrounding whitespace, a sign, digits with single underscores
/// between them.
fn py_int(text: &str) -> Option<i128> {
    let t = text.trim();
    let (negative, digits) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let valid = !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_');
    if !valid {
        return None;
    }
    let clean: String = digits.chars().filter(|c| *c != '_').collect();
    let magnitude: i128 = clean.parse().unwrap_or(i128::MAX);
    Some(if negative { -magnitude } else { magnitude })
}

/// An integer literal as `eval` reads it: an optional sign and digits. Leading zeros
/// (`010`) are a syntax error in Python 3, so they are unreadable.
fn py_int_literal(t: &str) -> Option<i128> {
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    if digits.len() > 1 && digits.starts_with('0') && digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    py_int(t)
}

/// A float literal with a point or an exponent, as `eval` reads it. `None` for an integer
/// literal and for anything else.
fn py_float_literal(t: &str) -> Option<f64> {
    if !t.contains(['.', 'e', 'E']) {
        return None;
    }
    if !t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-')) {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The stored sets as a JSON array, for the PID preferences (`"rs_sets"`). Each element is
/// `{"label": ..., "rows": [{"sv", "ramp", "soak", "action", "beep", "description"}, ...]}`,
/// the same row shape as `artisan-gui`'s settings JSON.
pub fn rs_sets_to_json(s: &PidSettings) -> Value {
    Value::Array(
        s.rs_sets
            .iter()
            .map(|set| {
                json!({
                    "label": set.label,
                    "rows": set.rows.iter().map(row_to_json).collect::<Vec<Value>>(),
                })
            })
            .collect(),
    )
}

/// Reads the sets written by [`rs_sets_to_json`] into `s`. Missing or unreadable parts keep the
/// value `s` already has, so older preferences without the key load unchanged. Sets past
/// [`RS_SETS`] are ignored, as Python reads only `RSLen` of them.
pub fn apply_rs_sets_json(s: &mut PidSettings, v: &Value) {
    let Some(items) = v.as_array() else {
        return;
    };
    for (slot, item) in s.rs_sets.iter_mut().zip(items) {
        if let Some(label) = item.get("label").and_then(Value::as_str) {
            slot.label = label.to_owned();
        }
        if let Some(rows) = item.get("rows").and_then(Value::as_array) {
            slot.rows = rows.iter().map(row_from_json).take(MAX_SEGMENTS).collect();
        }
    }
}

fn row_to_json(r: &RampSoakRow) -> Value {
    json!({
        "sv": r.sv,
        "ramp": r.ramp,
        "soak": r.soak,
        "action": r.action,
        "beep": r.beep,
        "description": r.description,
    })
}

fn row_from_json(v: &Value) -> RampSoakRow {
    let d = RampSoakRow::default();
    RampSoakRow {
        sv: v.get("sv").and_then(Value::as_f64).unwrap_or(d.sv),
        ramp: v.get("ramp").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(d.ramp),
        soak: v.get("soak").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(d.soak),
        action: v.get("action").and_then(Value::as_i64).and_then(|a| i32::try_from(a).ok()).unwrap_or(d.action),
        beep: v.get("beep").and_then(Value::as_bool).unwrap_or(d.beep),
        description: v.get("description").and_then(Value::as_str).unwrap_or_default().to_owned(),
    }
}

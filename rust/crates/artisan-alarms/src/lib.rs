//! Port of Artisan's alarm rules.
//!
//! * [`Alarm`], [`AlarmSet`]: the alarm table, with the `.alrm` (JSON) and `.alog` profile forms.
//! * [`AlarmEngine`]: the per-sample evaluation from `canvas.py`. Given a [`Tick`] it returns the
//!   [`FiredAlarm`]s for that sample and keeps the trigger-once `alarmstate`.
//! * [`AlarmAction`]: the parsed action for each alarm code. The engine returns these; it does not
//!   perform them.
//!
//! The crate is pure. It reads nothing from the GUI and performs no I/O beyond the text it is given.

mod action;
mod alarm;
mod engine;

pub use action::{parse_action, AlarmAction, ButtonRef, EventMark};
pub use alarm::{Alarm, AlarmError, AlarmSet, Condition, Source, TimeRef, NO_ALARM};
pub use engine::{AlarmEngine, EvalError, FiredAlarm, Tick, TickOutcome};

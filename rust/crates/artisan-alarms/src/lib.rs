//! Port of Artisan's alarm rules.
//!
//! * [`Alarm`], [`AlarmSet`]: the alarm table, with the `.alrm` (JSON) and `.alog` profile forms.
//! * [`AlarmSets`]: the ten stored alarm sets (`alarmsets`, `alarmsetlabel`) and the transfers
//!   between them and the table, with their settings keys (module `sets`).
//! * [`AlarmEngine`]: the per-sample evaluation from `canvas.py`. Given a [`Tick`] it returns the
//!   [`FiredAlarm`]s for that sample and keeps the trigger-once `alarmstate`.
//! * [`AlarmAction`]: the parsed action for each alarm code. The engine returns these; it does not
//!   perform them.
//!
//! The crate is pure. It reads nothing from the GUI and performs no I/O beyond the text it is given.

mod action;
mod alarm;
mod engine;
mod sets;

pub use action::{parse_action, AlarmAction, ButtonRef, EventMark};
pub use alarm::{Alarm, AlarmError, AlarmSet, Condition, Source, TimeRef, NO_ALARM};
pub use engine::{AlarmEngine, EvalError, FiredAlarm, Tick, TickOutcome};
pub use sets::{
    command_index, label_from_settings, AlarmSets, StoredAlarmSet, ALARMSET_COUNT, ALARMSET_ITEMS,
    SETTINGS_LABEL, SETTINGS_SETS,
};

//! Alarm table editor: an egui panel after Artisan's Alarms dialog (`src/artisanlib/alarms.py`,
//! `AlarmDlg`).
//!
//! * [`AlarmTableView`] is the panel. [`AlarmTableView::ui`] shows it and returns the
//!   [`AlarmTableOutcome`] the application acts on (Apply, Load, Save).
//! * [`AlarmTable`] is the model behind it: the rows and the edit rules, without egui.
//! * [`load_alrm`] and [`save_alrm`] are the `.alrm` (JSON) files of the Load and Save buttons.
//!
//! The crate does no file dialogs and does not touch the application: paths are text, and the
//! app decides what Apply means for its alarm lists. The `.alog` profile form is not read here.

mod file;
mod table;
mod view;

pub use file::{load_alrm, save_alrm};
pub use table::{
    action_labels, combo_after_set, comma2dot, guard_from_text, guard_text, offset_text,
    parse_offset, parse_temperature, temperature_text, AlarmTable, SourceNames, ACTION_COUNT,
    ALARMSET_COUNT, CONDITION_LABELS, MAX_OFFSET_SECONDS, TIME_CHOICES, TIME_LABELS,
};
pub use artisan_alarms::{AlarmSets, StoredAlarmSet};
pub use view::{AlarmDialogState, AlarmTableOutcome, AlarmTableView};

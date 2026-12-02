//! The alarm table of the Alarms dialog, without egui.
//!
//! [`AlarmTable`] holds the rows as the dialog shows them and applies each edit the way
//! `src/artisanlib/alarms.py` (`AlarmDlg`) does. Python keeps the table in widgets and copies it
//! into the `qmc.alarm*` lists on save (`savealarms`). Here the rows are the table, so the
//! save-time rules are applied at each edit, and [`AlarmTable::to_set`] is the save result.
//!
//! The coercion rules follow what Python displays: a row whose stored value has no matching
//! combo-box entry is shown as Python would show it, and what Python would write back on save is
//! what the table keeps. See the "Alarm table editor" section of `rust/PORTING_NOTES.md`.

use artisan_alarms::{Alarm, AlarmSet, Condition, Source, TimeRef, NO_ALARM};

/// Number of alarm sets (`tgraphcanvas.ALARMSET_COUNT`).
pub const ALARMSET_COUNT: usize = 10;

/// Largest offset the Time column can hold, 59:59 in mm:ss.
pub const MAX_OFFSET_SECONDS: i64 = 59 * 60 + 59;

/// Time column entries in combo-box order (`setalarmtablerow`, `timeComboBox`).
pub const TIME_CHOICES: [TimeRef; 12] = [
    TimeRef::On,
    TimeRef::Start,
    TimeRef::Charge,
    TimeRef::Tp,
    TimeRef::Dry,
    TimeRef::FcStart,
    TimeRef::FcEnd,
    TimeRef::ScStart,
    TimeRef::ScEnd,
    TimeRef::Drop,
    TimeRef::Cool,
    TimeRef::IfAlarm,
];

/// Labels of [`TIME_CHOICES`], in the same order.
pub const TIME_LABELS: [&str; 12] = [
    "ON", "START", "CHARGE", "TP", "DRY END", "FC START", "FC END", "SC START", "SC END", "DROP",
    "COOL END", "If Alarm",
];

/// `tgraphcanvas.alarmtime2menuidx`: combo index for each alarm time (index = raw value, negative
/// values wrap as Python list indices do).
const ALARMTIME_TO_MENU: [usize; 12] = [2, 4, 5, 6, 7, 8, 9, 10, 3, 0, 11, 1];

/// `tgraphcanvas.menuidx2alarmtime`: raw alarm time for each combo index.
const MENU_TO_ALARMTIME: [i64; 12] = [9, -1, 0, 8, 1, 2, 3, 4, 5, 6, 7, 10];

/// Condition column labels (`condComboBox`), index = raw `alarmcond`.
pub const CONDITION_LABELS: [&str; 4] = ["<", ">", "=", "\u{2260}"];

/// Number of entries in the Action column (blank, then codes 0 to 25).
pub const ACTION_COUNT: usize = 27;

/// Names of the sources the Source column offers.
///
/// Python builds the list in `AlarmDlg.buildAlarmSourceList`: a blank entry, the two rate-of-rise
/// entries (`deltaLabelUTF8` + name), ET and BT, then the two names of every extra device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceNames {
    /// Prefix of the rate-of-rise entries (`deltaLabelUTF8`: "Delta" on Linux).
    pub delta: String,
    /// Name of the ET curve.
    pub et: String,
    /// Name of the BT curve.
    pub bt: String,
    /// `(extraname1, extraname2)` of each extra device, in device order.
    pub extra_devices: Vec<(String, String)>,
    /// Event names of the four Slider entries of the Action column (`etypesf(0..=3)`).
    pub sliders: [String; 4],
}

impl Default for SourceNames {
    fn default() -> Self {
        Self {
            delta: "Delta".into(),
            et: "ET".into(),
            bt: "BT".into(),
            extra_devices: Vec::new(),
            sliders: ["Air".into(), "Drum".into(), "Damper".into(), "Burner".into()],
        }
    }
}

impl SourceNames {
    /// Number of extra devices.
    pub fn devices(&self) -> usize {
        self.extra_devices.len()
    }

    /// Number of entries in the Source combo box (`len(aitems)`).
    pub fn entries(&self) -> i64 {
        5 + 2 * i64::try_from(self.devices()).unwrap_or(i64::MAX / 4)
    }

    /// Labels of the Source combo box, in combo-box order.
    pub fn labels(&self) -> Vec<String> {
        let mut out = vec![
            String::new(),
            format!("{}{}", self.delta, self.et),
            format!("{}{}", self.delta, self.bt),
            self.et.clone(),
            self.bt.clone(),
        ];
        for (a, b) in &self.extra_devices {
            out.push(a.clone());
            out.push(b.clone());
        }
        out
    }
}

/// Labels of the Action combo box (`actionComboBox`), in combo-box order. Entry `k` is the
/// action code `k - 1`; entry 0 is blank (code -1).
pub fn action_labels(sliders: &[String; 4]) -> Vec<String> {
    let mut out: Vec<String> = [
        "", "Pop Up", "Call Program", "Event Button",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    out.extend(sliders.iter().map(|s| format!("Slider {s}")));
    out.extend(
        [
            "START", "DRY END", "FC START", "FC END", "SC START", "SC END", "DROP", "COOL END",
            "OFF", "CHARGE", "RampSoak ON", "RampSoak OFF", "PID ON", "PID OFF", "SV",
            "Playback ON", "Playback OFF", "Set Canvas Color", "Reset Canvas Color",
        ]
        .iter()
        .map(|s| (*s).to_owned()),
    );
    debug_assert_eq!(out.len(), ACTION_COUNT);
    out
}

/// What a combo box shows after `setCurrentIndex(index)` on `count` entries.
///
/// Qt clears the box for -1, ignores any other index out of range (the box keeps the index it
/// had, which is 0 for these boxes, as they are filled before they are set), and selects valid
/// indices.
pub fn combo_after_set(index: i64, count: i64) -> i64 {
    if index == -1 {
        -1
    } else if (0..count).contains(&index) {
        index
    } else {
        0
    }
}

/// Guard number shown in the If Alarm and But Not columns: `0` for none, otherwise 1-based.
pub fn guard_text(guard: i64) -> String {
    if guard > NO_ALARM {
        (guard + 1).to_string()
    } else {
        "0".into()
    }
}

/// Parses the text of an If Alarm or But Not cell as `savealarms` does.
///
/// The text is a 1-based alarm number, `0` for none. Python keeps it only if it names an
/// alarm of this table (`-1 < n-1 < rows`); anything else, including text that is not a number,
/// is stored as "none" (`NO_ALARM`). A row may name itself.
pub fn guard_from_text(text: &str, rows: usize) -> i64 {
    let n = text.trim().parse::<i64>().ok().map(|v| v - 1);
    match n {
        Some(g) if g > NO_ALARM && g < i64::try_from(rows).unwrap_or(i64::MAX) => g,
        _ => NO_ALARM,
    }
}

/// Clock text of an offset, `mm:ss`.
pub fn offset_text(seconds: i64) -> String {
    let s = seconds.clamp(0, MAX_OFFSET_SECONDS);
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// Parses an offset typed as `mm:ss` (minutes and seconds each up to 59, as the Time column
/// accepts). `None` for anything else.
pub fn parse_offset(text: &str) -> Option<i64> {
    let (m, s) = text.trim().split_once(':')?;
    let m: i64 = m.trim().parse().ok()?;
    let s: i64 = s.trim().parse().ok()?;
    if (0..=59).contains(&m) && (0..=59).contains(&s) {
        Some(m * 60 + s)
    } else {
        None
    }
}

/// Port of `util.comma2dot`: makes a number's decimal separator a dot.
pub fn comma2dot(text: &str) -> String {
    let s = text.trim();
    let last_dot = s.rfind('.');
    let last_pos = s.rfind(',');
    if let Some(dot) = last_dot {
        let dot_is_last = match last_pos {
            None => true,
            Some(c) => dot > c,
        };
        if dot_is_last {
            if dot + 1 == s.len() {
                return s.replace([',', '.'], "");
            }
            return format!(
                "{}{}",
                s[..dot].replace([',', '.'], ""),
                s[dot..].replace(',', "").trim_end_matches('0').trim_end_matches('.')
            );
        }
    }
    if let Some(comma) = last_pos {
        if comma + 1 == s.len() {
            return s.replace([',', '.'], "");
        }
        return format!(
            "{}.{}",
            s[..comma].replace([',', '.'], ""),
            s[comma + 1..].trim_end_matches('0').trim_end_matches('.')
        );
    }
    s.to_owned()
}

/// Temperature as `savealarms` reads it: `float(comma2dot(text))`, or 0.0 when that fails.
pub fn parse_temperature(text: &str) -> f64 {
    comma2dot(text).parse::<f64>().unwrap_or(0.0)
}

/// Temperature text as the Value column shows it: one decimal (`float2float(t, 1)`), with NaN
/// shown as 0.0.
pub fn temperature_text(t: f64) -> String {
    format!("{:.1}", round1(t))
}

/// Rounds to one decimal the way `float2float(f, 1)` does (`float('%.1f' % f)`).
pub(crate) fn round1(t: f64) -> f64 {
    if t.is_nan() {
        return 0.0;
    }
    format!("{t:.1}").parse().unwrap_or(0.0)
}

/// Offset as the Time column keeps it. Python's `time2QTime` makes a QTime whose minute is
/// `offset // 60`; past 59 minutes that QTime is invalid and the widget does not take it, which
/// leaves it at 00:00. Negative offsets show as 0.
fn coerce_offset(offset: i64) -> i64 {
    if offset < 0 || offset > MAX_OFFSET_SECONDS {
        0
    } else {
        offset
    }
}

/// Alarm time as the Time column keeps it. The combo index is `alarmtime2menuidx[raw]`, which
/// Python indexes with wrap-around for negative values, so -2 shows "If Alarm" and is saved as 10.
/// Values Python cannot index raise in `setalarmtablerow`; the port shows START for those.
fn coerce_time(raw: i64) -> TimeRef {
    let index = if raw < 0 { raw + 12 } else { raw };
    match usize::try_from(index).ok().and_then(|i| ALARMTIME_TO_MENU.get(i)) {
        Some(&menu) => TimeRef::from_raw(MENU_TO_ALARMTIME[menu]),
        None => TimeRef::Start,
    }
}

/// Index of an alarm time in [`TIME_CHOICES`], or `None` if the time has no entry.
pub fn time_index(time: TimeRef) -> Option<usize> {
    TIME_CHOICES.iter().position(|t| *t == time)
}

/// Source combo index (`alarmsource + 3`), or `None` when the value has no entry.
pub fn source_index(source: Source, entries: i64) -> Option<usize> {
    let index = source.raw() + 3;
    if (0..entries).contains(&index) {
        usize::try_from(index).ok()
    } else {
        None
    }
}

/// Source as the Source column keeps it. A value past the end of the list is shown as ET
/// (index 3), so it is saved as ET. A negative index is passed to `setCurrentIndex` as it is.
fn coerce_source(raw: i64, entries: i64) -> Source {
    let index = if raw + 3 < entries { combo_after_set(raw + 3, entries) } else { 3 };
    Source::from_raw(index - 3)
}

/// Condition combo index (`alarmcond`), or `None` when the value has no entry.
pub fn condition_index(condition: Condition) -> Option<usize> {
    let raw = condition.raw();
    usize::try_from(raw).ok().filter(|i| *i < CONDITION_LABELS.len())
}

/// Action combo index (`alarmaction + 1`), or `None` when the code has no entry.
pub fn action_index(code: i64) -> Option<usize> {
    usize::try_from(code + 1).ok().filter(|i| *i < ACTION_COUNT)
}

/// The alarm rows of one alarm set, as the Alarms dialog edits them.
#[derive(Debug, Clone, PartialEq)]
pub struct AlarmTable {
    label: String,
    rows: Vec<Alarm>,
    entries: i64,
}

impl AlarmTable {
    /// Builds the table from an alarm set, with `devices` extra devices in the Source list.
    ///
    /// Each row is coerced as the dialog would show it, so [`AlarmTable::to_set`] returns what
    /// Python would save.
    pub fn new(set: &AlarmSet, sources: &SourceNames) -> Self {
        let mut table = Self { label: set.label.clone(), rows: Vec::new(), entries: sources.entries() };
        table.replace_alarms(set, sources);
        table
    }

    /// Replaces the rows with those of `set`, keeping the label (the Load button does this).
    pub fn replace_alarms(&mut self, set: &AlarmSet, sources: &SourceNames) {
        self.entries = sources.entries();
        let n = set.alarms.len();
        self.rows = set
            .alarms
            .iter()
            .map(|a| Alarm {
                enabled: a.enabled,
                guard: guard_after_display(a.guard, n),
                negguard: guard_after_display(a.negguard, n),
                time: coerce_time(a.time.raw()),
                offset: coerce_offset(a.offset),
                condition: Condition::from_raw(combo_after_set(a.condition.raw(), 4)),
                source: coerce_source(a.source.raw(), self.entries),
                temperature: round1(a.temperature),
                action: combo_after_set(a.action + 1, ACTION_COUNT as i64) - 1,
                beep: a.beep,
                description: a.description.clone(),
            })
            .collect();
    }

    /// Sets the Source entries for a different number of extra devices. Rows are coerced again,
    /// as Python rebuilds the table when it is shown.
    pub fn set_sources(&mut self, sources: &SourceNames) {
        let set = self.to_set();
        self.replace_alarms(&set, sources);
    }

    /// The alarm set this table would save (`savealarms`).
    pub fn to_set(&self) -> AlarmSet {
        AlarmSet { label: self.label.clone(), alarms: self.rows.clone() }
    }

    /// The label of the set.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Sets the label of the set.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
    }

    /// The rows in table order.
    pub fn rows(&self) -> &[Alarm] {
        &self.rows
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// True when there are no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Mutable access to a row, for the fields with no coding (Status, Beep, Description).
    pub fn row_mut(&mut self, i: usize) -> Option<&mut Alarm> {
        self.rows.get_mut(i)
    }

    /// Number of Source combo entries this table was built for.
    pub fn entries(&self) -> i64 {
        self.entries
    }

    /// Adds a row with the defaults of `addalarm` (no row selected): ON, no guards, START, offset
    /// 0, `>`, BT, 500, Pop Up, no beep, empty description. Returns its index.
    pub fn add_default(&mut self) -> usize {
        self.rows.push(Alarm::default());
        self.rows.len() - 1
    }

    /// Appends a copy of row `i` (`addalarm` with that row selected). `None` if there is no
    /// such row.
    pub fn duplicate(&mut self, i: usize) -> Option<usize> {
        let copy = self.rows.get(i)?.clone();
        self.rows.push(copy);
        Some(self.rows.len() - 1)
    }

    /// Inserts a copy of row `i` before it (`insertalarm`). Guard references to rows at or after
    /// `i` move one row down, in every row. `None` if there is no such row.
    pub fn insert_before(&mut self, i: usize) -> Option<usize> {
        let copy = self.rows.get(i)?.clone();
        self.rows.insert(i, copy);
        for row in &mut self.rows {
            if row.guard >= i as i64 {
                row.guard += 1;
            }
            if row.negguard >= i as i64 {
                row.negguard += 1;
            }
        }
        Some(i)
    }

    /// Deletes row `selected`, or the last row when none is selected (`deletealarm`).
    ///
    /// Guard references are moved as Python does it: a reference to a row after the deleted one
    /// moves up by one, and a reference to the deleted row itself moves to the row above it (a
    /// quirk the port keeps). With no selection, references to the removed last row are cleared.
    ///
    /// Returns the row to select afterwards: the row that took the deleted one's place, if any.
    pub fn delete(&mut self, selected: Option<usize>) -> Option<usize> {
        match selected.filter(|i| *i < self.rows.len()) {
            Some(i) => {
                self.rows.remove(i);
                for row in &mut self.rows {
                    if row.guard >= i as i64 {
                        row.guard -= 1;
                    }
                    if row.negguard >= i as i64 {
                        row.negguard -= 1;
                    }
                }
                (i < self.rows.len()).then_some(i)
            }
            None => {
                self.rows.pop();
                let n = self.rows.len();
                for row in &mut self.rows {
                    if row.guard >= n as i64 {
                        row.guard = NO_ALARM;
                    }
                    if row.negguard >= n as i64 {
                        row.negguard = NO_ALARM;
                    }
                }
                None
            }
        }
    }

    /// Removes every row and the label (`clearalarms`).
    pub fn clear(&mut self) {
        self.rows.clear();
        self.label.clear();
    }

    /// Sets the Status flag of every row (`alarmson`).
    pub fn set_all_enabled(&mut self, on: bool) {
        for row in &mut self.rows {
            row.enabled = on;
        }
    }

    /// The If Alarm cell took `text`. See [`guard_from_text`].
    pub fn set_guard_text(&mut self, i: usize, text: &str) {
        let n = self.rows.len();
        if let Some(row) = self.rows.get_mut(i) {
            row.guard = guard_from_text(text, n);
        }
    }

    /// The But Not cell took `text`. See [`guard_from_text`].
    pub fn set_negguard_text(&mut self, i: usize, text: &str) {
        let n = self.rows.len();
        if let Some(row) = self.rows.get_mut(i) {
            row.negguard = guard_from_text(text, n);
        }
    }

    /// The Time cell took `text` as mm:ss. Text that is not a valid time leaves the row as it was,
    /// since the time widget does not take it. Returns whether the text was taken.
    pub fn set_offset_text(&mut self, i: usize, text: &str) -> bool {
        match (parse_offset(text), self.rows.get_mut(i)) {
            (Some(seconds), Some(row)) => {
                row.offset = seconds;
                true
            }
            _ => false,
        }
    }

    /// The Value cell took `text`. See [`parse_temperature`].
    pub fn set_temperature_text(&mut self, i: usize, text: &str) {
        if let Some(row) = self.rows.get_mut(i) {
            row.temperature = parse_temperature(text);
        }
    }

    /// The From combo box chose `index` (0 to 11 in [`TIME_CHOICES`]). Other indices are ignored.
    pub fn set_time_index(&mut self, i: usize, index: i64) {
        if let (Ok(k), Some(row)) = (usize::try_from(index), self.rows.get_mut(i)) {
            if let Some(time) = TIME_CHOICES.get(k) {
                row.time = *time;
            }
        }
    }

    /// The Source combo box chose `index`. Stored as `index - 3` (`alarmsource`).
    pub fn set_source_index(&mut self, i: usize, index: i64) {
        if let Some(row) = self.rows.get_mut(i) {
            row.source = Source::from_raw(index - 3);
        }
    }

    /// The Condition combo box chose `index`, stored as is (`alarmcond`).
    pub fn set_condition_index(&mut self, i: usize, index: i64) {
        if let Some(row) = self.rows.get_mut(i) {
            row.condition = Condition::from_raw(index);
        }
    }

    /// The Action combo box chose `index`. Stored as `index - 1` (`alarmaction`).
    pub fn set_action_index(&mut self, i: usize, index: i64) {
        if let Some(row) = self.rows.get_mut(i) {
            row.action = index - 1;
        }
    }

    /// Source combo index of row `i`, or `None` when the row's source has no entry.
    pub fn source_combo(&self, i: usize) -> Option<usize> {
        self.rows.get(i).and_then(|r| source_index(r.source, self.entries))
    }
}

/// Guard as the table keeps it after a build or a delete: a reference to a row that exists.
fn guard_after_display(guard: i64, rows: usize) -> i64 {
    if guard >= 0 && guard < i64::try_from(rows).unwrap_or(i64::MAX) {
        guard
    } else {
        NO_ALARM
    }
}

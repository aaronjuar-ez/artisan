//! Artisan's ten stored alarm sets: `alarmsets` and `alarmsetlabel` in `canvas.py`, the transfers
//! between the alarm table and a set in `alarms.py`, and their `Alarms/...` settings keys in
//! `main.py`.
//!
//! A stored set keeps Python's twelve items as parallel lists (`makeAlarmSet`), not as rows. The
//! lists can differ in length, because Python stores what it is given. [`AlarmSets`] has exactly
//! [`ALARMSET_COUNT`] slots. The table is an [`AlarmSet`] of rows, and the rules that move one
//! into the other are the methods of [`AlarmSets`].

use crate::{Alarm, AlarmSet, Condition, Source, TimeRef};
use artisan_settings::{Settings, Value, Variant};

/// Number of stored alarm sets (`ALARMSET_COUNT`, `canvas.py:263`).
pub const ALARMSET_COUNT: usize = 10;

/// Number of items in one stored set (`ALARMSET_ITEMS`, `canvas.py:264`).
pub const ALARMSET_ITEMS: usize = 12;

/// Settings key of the current label (`Alarms/alarmsetlabel`, `main.py:18578` and `20856`).
pub const SETTINGS_LABEL: &str = "Alarms/alarmsetlabel";

/// Settings key of the stored sets (`Alarms/alarmsets`, `main.py:18628` and `20873`).
pub const SETTINGS_SETS: &str = "Alarms/alarmsets";

/// One stored alarm set: Python's `AlarmSet` dict, the twelve items in the order that
/// `alarmSet2Lists` writes them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StoredAlarmSet {
    /// `label`: the set's name.
    pub label: String,
    /// `flags` (`alarmflag`): 1 when armed, 0 otherwise.
    pub flags: Vec<i64>,
    /// `guards` (`alarmguard`): zero-based alarm index, or -1.
    pub guards: Vec<i64>,
    /// `negguards` (`alarmnegguard`): zero-based alarm index, or -1.
    pub negguards: Vec<i64>,
    /// `times` (`alarmtime`): raw time reference.
    pub times: Vec<i64>,
    /// `offsets` (`alarmoffset`): seconds.
    pub offsets: Vec<i64>,
    /// `sources` (`alarmsource`): raw source code.
    pub sources: Vec<i64>,
    /// `conditions` (`alarmcond`): raw condition code.
    pub conditions: Vec<i64>,
    /// `temperatures` (`alarmtemperature`).
    pub temperatures: Vec<f64>,
    /// `actions` (`alarmaction`): raw action code.
    pub actions: Vec<i64>,
    /// `beeps` (`alarmbeep`): 1 to beep, 0 otherwise.
    pub beeps: Vec<i64>,
    /// `alarmstrings` (`alarmstrings`): the action argument and comment text.
    pub alarmstrings: Vec<String>,
}

impl StoredAlarmSet {
    /// The table as Python's `savealarms` leaves it, as a stored set (`makeAlarmSet` with the
    /// table lists). The label is the table's label.
    pub fn from_alarm_set(set: &AlarmSet) -> Self {
        Self {
            label: set.label.clone(),
            flags: set.alarms.iter().map(|a| i64::from(a.enabled)).collect(),
            guards: set.alarms.iter().map(|a| a.guard).collect(),
            negguards: set.alarms.iter().map(|a| a.negguard).collect(),
            times: set.alarms.iter().map(|a| a.time.raw()).collect(),
            offsets: set.alarms.iter().map(|a| a.offset).collect(),
            sources: set.alarms.iter().map(|a| a.source.raw()).collect(),
            conditions: set.alarms.iter().map(|a| a.condition.raw()).collect(),
            temperatures: set.alarms.iter().map(|a| a.temperature).collect(),
            actions: set.alarms.iter().map(|a| a.action).collect(),
            beeps: set.alarms.iter().map(|a| i64::from(a.beep)).collect(),
            alarmstrings: set.alarms.iter().map(|a| a.description.clone()).collect(),
        }
    }

    /// The set as table rows, for Activate (`selectAlarmSet` copies the lists to the table).
    ///
    /// There is one row per `flags` item. Python would fail to build the table when the other
    /// lists are shorter; here a missing item takes the [`Alarm::default`] value for its field.
    pub fn to_alarm_set(&self) -> AlarmSet {
        let d = Alarm::default();
        let alarms = (0..self.flags.len())
            .map(|i| Alarm {
                enabled: self.flags[i] != 0,
                guard: at(&self.guards, i, d.guard),
                negguard: at(&self.negguards, i, d.negguard),
                time: TimeRef::from_raw(at(&self.times, i, d.time.raw())),
                offset: at(&self.offsets, i, d.offset),
                condition: Condition::from_raw(at(&self.conditions, i, d.condition.raw())),
                source: Source::from_raw(at(&self.sources, i, d.source.raw())),
                temperature: self.temperatures.get(i).copied().unwrap_or(d.temperature),
                action: at(&self.actions, i, d.action),
                beep: at(&self.beeps, i, 0) != 0,
                description: self.alarmstrings.get(i).cloned().unwrap_or_default(),
            })
            .collect();
        AlarmSet { label: self.label.clone(), alarms }
    }

    /// `lists2AlarmSet`: builds a set from its twelve items as they come from settings. Any
    /// other number of items gives an empty set (`emptyAlarmSet`).
    ///
    /// Item 0 is the label. Items 1 to 11 are lists. A non-list item counts as an empty list,
    /// as Python would fail on it later. Text items are read with Python's `str`, `int` and
    /// `float` coercions.
    pub fn from_items(items: &[Variant]) -> Self {
        if items.len() != ALARMSET_ITEMS {
            return Self::default();
        }
        let list = |i: usize| elements(&items[i]);
        Self {
            label: Value::Typed(items[0].clone()).py_str(),
            flags: ints(&list(1)),
            guards: ints(&list(2)),
            negguards: ints(&list(3)),
            times: ints(&list(4)),
            offsets: ints(&list(5)),
            sources: ints(&list(6)),
            conditions: ints(&list(7)),
            temperatures: floats(&list(8)),
            actions: ints(&list(9)),
            beeps: ints(&list(10)),
            alarmstrings: list(11).iter().map(|v| Value::Typed(v.clone()).py_str()).collect(),
        }
    }

    /// `alarmSet2Lists`: the twelve items written to settings. Each list is a `QVariantList`, so
    /// an empty list stays a list.
    pub fn to_items(&self) -> Vec<Variant> {
        vec![
            Variant::String(self.label.clone()),
            int_list(&self.flags),
            int_list(&self.guards),
            int_list(&self.negguards),
            int_list(&self.times),
            int_list(&self.offsets),
            int_list(&self.sources),
            int_list(&self.conditions),
            Variant::List(self.temperatures.iter().map(|t| Variant::Double(*t)).collect()),
            int_list(&self.actions),
            int_list(&self.beeps),
            Variant::List(self.alarmstrings.iter().map(|s| Variant::String(s.clone())).collect()),
        ]
    }
}

/// The ten stored alarm sets (`canvas.py` `alarmsets`).
#[derive(Debug, Clone, PartialEq)]
pub struct AlarmSets {
    sets: Vec<StoredAlarmSet>,
}

impl Default for AlarmSets {
    /// Ten empty sets, as `tgraphcanvas.__init__` makes them.
    fn default() -> Self {
        Self { sets: vec![StoredAlarmSet::default(); ALARMSET_COUNT] }
    }
}

impl AlarmSets {
    /// Builds the sets from `sets`. Extra sets are dropped and missing ones are empty, so there
    /// are always [`ALARMSET_COUNT`] slots.
    pub fn from_sets(mut sets: Vec<StoredAlarmSet>) -> Self {
        sets.resize(ALARMSET_COUNT, StoredAlarmSet::default());
        Self { sets }
    }

    /// The sets in slot order.
    pub fn as_slice(&self) -> &[StoredAlarmSet] {
        &self.sets
    }

    /// Number of slots, always [`ALARMSET_COUNT`].
    pub fn len(&self) -> usize {
        self.sets.len()
    }

    /// Always false: there are always [`ALARMSET_COUNT`] slots.
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// `getAlarmSet`: the set in slot `n`, or `None` when `n` is out of range (negative too).
    pub fn get(&self, n: i64) -> Option<&StoredAlarmSet> {
        slot(n).and_then(|i| self.sets.get(i))
    }

    /// `findAlarmSet`: the first slot whose label equals `label` exactly. An empty label matches
    /// the first empty set, as it does in Python.
    pub fn find_label(&self, label: &str) -> Option<usize> {
        self.sets.iter().position(|s| s.label == label)
    }

    /// Store Alarm Set (`setAlarmSet` in `alarms.py`): copies the table into slot `n`, with the
    /// table's label. Returns false and changes nothing when `n` is out of range.
    ///
    /// The alarms file name is not part of the sets, so the caller clears it on success, as
    /// Python does.
    pub fn store(&mut self, n: i64, table: &AlarmSet) -> bool {
        match slot(n).filter(|i| *i < self.sets.len()) {
            Some(i) => {
                self.sets[i] = StoredAlarmSet::from_alarm_set(table);
                true
            }
            None => false,
        }
    }

    /// Activate Alarm Set (`selectAlarmSet`): the table that slot `n` gives, with the set's label
    /// as the table's label. `None` when `n` is out of range.
    pub fn activate(&self, n: i64) -> Option<AlarmSet> {
        self.get(n).map(StoredAlarmSet::to_alarm_set)
    }

    /// Reads `Alarms/alarmsets` as `main.py` does (`18628` to `18631`).
    ///
    /// Returns `None` when the key is absent, or unless it is a list of exactly
    /// [`ALARMSET_COUNT`] lists of exactly [`ALARMSET_ITEMS`] items each. Python then keeps the
    /// sets it already has, so the caller should keep its own.
    pub fn from_settings(settings: &Settings) -> Option<Self> {
        // Qt writes a list of two or more lists as comma-separated `@Variant(...)` elements. A
        // single outer list is one typed `@Variant(...)`. Both are read.
        let outer: Vec<Variant> = match settings.value(SETTINGS_SETS)? {
            Value::Typed(Variant::List(items)) => items.clone(),
            Value::List(elements) => elements
                .iter()
                .map(|e| match e {
                    Value::Typed(v) => Some(v.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?,
            _ => return None,
        };
        if outer.len() != ALARMSET_COUNT {
            return None;
        }
        let mut sets = Vec::with_capacity(ALARMSET_COUNT);
        for item in &outer {
            match item {
                Variant::List(items) if items.len() == ALARMSET_ITEMS => {
                    sets.push(StoredAlarmSet::from_items(items));
                }
                _ => return None,
            }
        }
        Some(Self { sets })
    }

    /// Writes `Alarms/alarmsetlabel` (the current label) and `Alarms/alarmsets`, as `main.py`
    /// does at `20856` and `20873`.
    pub fn write_settings(&self, label: &str, settings: &mut Settings) {
        settings.set_str(SETTINGS_LABEL, label);
        let outer = self.sets.iter().map(|s| Variant::List(s.to_items())).collect();
        settings.set_value(SETTINGS_SETS, Value::from_variants(outer));
    }
}

/// Reads `Alarms/alarmsetlabel` as `main.py` does. A missing key gives the empty label.
pub fn label_from_settings(settings: &Settings) -> String {
    settings.get_str(SETTINGS_LABEL, "")
}

/// The slot that `alarmset(<n>)` selects from a script command (`main.py:10511`): `n` clamped
/// to 0 through 9.
pub fn command_index(n: i64) -> usize {
    n.clamp(0, (ALARMSET_COUNT - 1) as i64) as usize
}

/// The slot index for `n`, or `None` when `n` is negative or past the last slot. The upper
/// bound is checked by the caller, which knows the slot count.
fn slot(n: i64) -> Option<usize> {
    usize::try_from(n).ok()
}

fn at<T: Copy>(v: &[T], i: usize, default: T) -> T {
    v.get(i).copied().unwrap_or(default)
}

/// The items of a Python list held in a variant. Scalars and invalid values give no items.
fn elements(v: &Variant) -> Vec<Variant> {
    match v {
        Variant::List(items) => items.clone(),
        Variant::StringList(items) => items.iter().map(|s| Variant::String(s.clone())).collect(),
        _ => Vec::new(),
    }
}

fn ints(items: &[Variant]) -> Vec<i64> {
    items.iter().map(|v| Value::Typed(v.clone()).py_int()).collect()
}

fn floats(items: &[Variant]) -> Vec<f64> {
    items.iter().map(|v| Value::Typed(v.clone()).py_float()).collect()
}

fn int_list(values: &[i64]) -> Variant {
    Variant::List(
        values
            .iter()
            .map(|&i| match i32::try_from(i) {
                Ok(small) => Variant::Int(small),
                Err(_) => Variant::LongLong(i),
            })
            .collect(),
    )
}

//! Rules of Artisan's stored alarm sets: slots, Store and Activate, the lists <-> items
//! conversions, and the `Alarms/alarmsets` settings. Each test names the Python rule it checks.

use artisan_alarms::{
    command_index, label_from_settings, Alarm, AlarmSet, AlarmSets, Condition, Source,
    StoredAlarmSet, TimeRef, ALARMSET_COUNT, ALARMSET_ITEMS, NO_ALARM,
};
use artisan_settings::{Settings, Value, Variant};

fn table(label: &str) -> AlarmSet {
    AlarmSet {
        label: label.into(),
        alarms: vec![
            Alarm { description: "Start".into(), ..Alarm::default() },
            Alarm {
                enabled: false,
                guard: 0,
                negguard: 1,
                time: TimeRef::Dry,
                offset: 90,
                condition: Condition::Below,
                source: Source::Et,
                temperature: 180.5,
                action: 2,
                beep: true,
                description: "Dry end#note".into(),
            },
        ],
    }
}

fn stored(label: &str, flags: &[i64]) -> StoredAlarmSet {
    StoredAlarmSet {
        label: label.into(),
        flags: flags.to_vec(),
        guards: vec![NO_ALARM; flags.len()],
        negguards: vec![NO_ALARM; flags.len()],
        times: vec![-1; flags.len()],
        offsets: vec![0; flags.len()],
        sources: vec![1; flags.len()],
        conditions: vec![1; flags.len()],
        temperatures: vec![500.0; flags.len()],
        actions: vec![0; flags.len()],
        beeps: vec![0; flags.len()],
        alarmstrings: vec![String::new(); flags.len()],
    }
}

/// `tgraphcanvas.__init__`: ten empty sets, and the label is empty.
#[test]
fn starts_with_ten_empty_sets() {
    let sets = AlarmSets::default();
    assert_eq!(ALARMSET_COUNT, 10);
    assert_eq!(sets.len(), 10);
    assert!(!sets.is_empty());
    assert!(sets.as_slice().iter().all(|s| *s == StoredAlarmSet::default()));
}

/// `from_sets` keeps exactly ten slots, padding with empty sets and dropping extra ones.
#[test]
fn from_sets_pads_and_truncates_to_the_slot_count() {
    let short = AlarmSets::from_sets(vec![stored("A", &[1])]);
    assert_eq!(short.len(), 10);
    assert_eq!(short.get(0).unwrap().label, "A");
    assert_eq!(short.get(9).unwrap(), &StoredAlarmSet::default());

    let long = AlarmSets::from_sets(vec![StoredAlarmSet::default(); 12]);
    assert_eq!(long.len(), 10);
}

/// `getAlarmSet`: `0 <= n < len`, otherwise None.
#[test]
fn get_is_none_outside_zero_to_nine() {
    let sets = AlarmSets::default();
    assert!(sets.get(0).is_some());
    assert!(sets.get(9).is_some());
    assert!(sets.get(-1).is_none());
    assert!(sets.get(10).is_none());
    assert!(sets.get(i64::MAX).is_none());
}

/// `findAlarmSet`: the first slot whose label is equal. An empty label matches the first empty
/// set, not "no label".
#[test]
fn find_label_returns_the_first_exact_match() {
    let sets = AlarmSets::from_sets(vec![
        stored("", &[]),
        stored("Fan", &[1]),
        stored("Fan", &[0]),
    ]);
    assert_eq!(sets.find_label("Fan"), Some(1));
    assert_eq!(sets.find_label("fan"), None, "comparison is case sensitive");
    assert_eq!(sets.find_label(""), Some(0), "an empty label matches the first empty set");
    assert_eq!(sets.find_label("Drum"), None);
}

/// Store Alarm Set: `setAlarmSet` copies the table into the slot with the table's label.
#[test]
fn store_copies_the_table_into_the_slot_with_its_label() {
    let mut sets = AlarmSets::default();
    let t = table("Roast");
    assert!(sets.store(3, &t));
    let slot = sets.get(3).unwrap();
    assert_eq!(slot.label, "Roast");
    assert_eq!(slot.flags, vec![1, 0]);
    assert_eq!(slot.negguards, vec![NO_ALARM, 1]);
    assert_eq!(slot.temperatures, vec![500.0, 180.5]);
    assert_eq!(slot.alarmstrings, vec!["Start".to_string(), "Dry end#note".to_string()]);
    assert_eq!(slot.times, vec![-1, TimeRef::Dry.raw()]);
    assert_eq!(slot.sources, vec![1, Source::Et.raw()]);
    assert_eq!(slot.conditions, vec![1, Condition::Below.raw()]);
    assert_eq!(slot.beeps, vec![0, 1]);
    assert_eq!(sets.get(2).unwrap(), &StoredAlarmSet::default(), "other slots are not touched");
}

/// Store with an index outside the sets changes nothing (the dialog only offers 0 to 9).
#[test]
fn store_out_of_range_changes_nothing() {
    let mut sets = AlarmSets::default();
    let before = sets.clone();
    assert!(!sets.store(-1, &table("x")));
    assert!(!sets.store(10, &table("x")));
    assert_eq!(sets, before);
}

/// Activate Alarm Set: `selectAlarmSet` gives the table the set's rows and its label.
#[test]
fn activate_gives_the_rows_and_the_set_label() {
    let mut sets = AlarmSets::default();
    let t = table("Roast");
    sets.store(0, &t);
    let back = sets.activate(0).expect("slot 0 exists");
    assert_eq!(back, t, "store then activate returns the same table");
    assert_eq!(back.label, "Roast");
}

/// Activate with an index outside the sets gives nothing.
#[test]
fn activate_out_of_range_gives_none() {
    let sets = AlarmSets::default();
    assert_eq!(sets.activate(-1), None);
    assert_eq!(sets.activate(10), None);
}

/// Activate an empty set: an empty table with an empty label, as `emptyAlarmSet` is.
#[test]
fn activating_an_empty_set_gives_an_empty_table() {
    let sets = AlarmSets::default();
    let t = sets.activate(5).unwrap();
    assert_eq!(t, AlarmSet::default());
}

/// `makeAlarmSet` from the table lists: flags are 1 or 0, not the Rust bool.
#[test]
fn flags_and_beeps_are_stored_as_ints() {
    let s = StoredAlarmSet::from_alarm_set(&table("L"));
    assert_eq!(s.flags, vec![1, 0]);
    assert_eq!(s.beeps, vec![0, 1]);
}

/// Rows and lists convert both ways without loss.
#[test]
fn rows_and_lists_round_trip() {
    let t = table("Round");
    let s = StoredAlarmSet::from_alarm_set(&t);
    assert_eq!(s.to_alarm_set(), t);
    assert_eq!(StoredAlarmSet::from_alarm_set(&s.to_alarm_set()), s);
}

/// Lists of different lengths: one row per flag, and the other items fall back to the
/// `Alarm::default` values. Python would fail when it builds the table.
#[test]
fn short_lists_use_the_defaults_for_missing_items() {
    let s = StoredAlarmSet {
        label: "Short".into(),
        flags: vec![1, 0, 1],
        temperatures: vec![42.0],
        alarmstrings: vec!["only first".into()],
        ..StoredAlarmSet::default()
    };
    let t = s.to_alarm_set();
    assert_eq!(t.alarms.len(), 3);
    assert_eq!(t.alarms[0].temperature, 42.0);
    assert_eq!(t.alarms[1].temperature, Alarm::default().temperature);
    assert_eq!(t.alarms[2].description, "");
    assert_eq!(t.alarms[0].guard, NO_ALARM);
    assert_eq!(t.alarms[0].time, TimeRef::Start);
    assert!(!t.alarms[1].enabled);
}

/// `lists2AlarmSet`: twelve items give the set; any other count gives an empty set.
#[test]
fn from_items_needs_exactly_twelve_items() {
    let items = stored("Fan", &[1]).to_items();
    assert_eq!(items.len(), ALARMSET_ITEMS);
    assert_eq!(StoredAlarmSet::from_items(&items), stored("Fan", &[1]));

    assert_eq!(StoredAlarmSet::from_items(&items[..11]), StoredAlarmSet::default());
    let mut more = items.clone();
    more.push(Variant::Invalid);
    assert_eq!(StoredAlarmSet::from_items(&more), StoredAlarmSet::default());
}

/// Items written by `alarmSet2Lists` read back as the same set, including large ints.
#[test]
fn to_items_and_from_items_round_trip() {
    let s = StoredAlarmSet {
        label: "Wide".into(),
        flags: vec![1, 0],
        guards: vec![0, NO_ALARM],
        negguards: vec![NO_ALARM, 1],
        times: vec![-1, 5_000_000_000],
        offsets: vec![0, 3599],
        sources: vec![-3, 4],
        conditions: vec![0, 3],
        temperatures: vec![-12.5, 500.0],
        actions: vec![-1, 25],
        beeps: vec![1, 0],
        alarmstrings: vec!["a#b".into(), String::new()],
    };
    assert_eq!(StoredAlarmSet::from_items(&s.to_items()), s);
}

/// An empty list in a set stays a list, so the items keep their twelve slots.
#[test]
fn an_empty_set_writes_twelve_lists() {
    let items = StoredAlarmSet::default().to_items();
    assert_eq!(items[0], Variant::String(String::new()));
    for item in &items[1..] {
        assert_eq!(item, &Variant::List(Vec::new()));
    }
}

/// The write side: `Alarms/alarmsetlabel` and `Alarms/alarmsets`, and the read side gets them
/// back.
#[test]
fn settings_round_trip_through_ini_text() {
    let mut sets = AlarmSets::default();
    sets.store(1, &table("Roast"));
    sets.store(9, &table("Last"));
    let mut settings = Settings::new();
    sets.write_settings("Current", &mut settings);

    let text = settings.to_ini_bytes();
    let back = Settings::from_ini_bytes(&text);
    assert_eq!(label_from_settings(&back), "Current");
    assert_eq!(AlarmSets::from_settings(&back), Some(sets));
}

/// The label key is text. An absent key reads as the empty label, as `main.py` does.
#[test]
fn an_absent_label_reads_as_empty() {
    assert_eq!(label_from_settings(&Settings::new()), "");
}

/// `main.py:18628`: `alarmsets` absent means the sets stay as they are.
#[test]
fn absent_alarmsets_key_gives_none() {
    assert_eq!(AlarmSets::from_settings(&Settings::new()), None);
}

/// `main.py:18630`: only exactly ten sets of exactly twelve items are read.
#[test]
fn wrong_shape_gives_none() {
    let set = |items: usize| Variant::List(vec![Variant::Invalid; items]);

    let mut settings = Settings::new();
    settings.set_value(
        "Alarms/alarmsets",
        Value::Typed(Variant::List((0..9).map(|_| set(12)).collect())),
    );
    assert_eq!(AlarmSets::from_settings(&settings), None, "nine sets");

    let mut settings = Settings::new();
    let mut outer: Vec<Variant> = (0..10).map(|_| set(12)).collect();
    outer[4] = set(11);
    settings.set_value("Alarms/alarmsets", Value::Typed(Variant::List(outer)));
    assert_eq!(AlarmSets::from_settings(&settings), None, "one set with eleven items");

    let mut settings = Settings::new();
    settings.set_value("Alarms/alarmsets", Value::Typed(Variant::Invalid));
    assert_eq!(AlarmSets::from_settings(&settings), None, "an empty list");
}

/// `alarmset(<n>)` from a script: the number is clamped to 0 through 9 (`main.py:10511`).
#[test]
fn command_index_is_clamped() {
    assert_eq!(command_index(-5), 0);
    assert_eq!(command_index(0), 0);
    assert_eq!(command_index(3), 3);
    assert_eq!(command_index(9), 9);
    assert_eq!(command_index(42), 9);
}

/// A shipped machine file (`src/includes/Machines/IKAWA/HOME.aset`) stores its alarm sets in
/// Python's layout, so it must read as ten sets. Its sets are all empty.
#[test]
fn a_shipped_machine_file_reads_as_ten_empty_sets() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/includes/Machines/IKAWA/HOME.aset");
    let settings = Settings::load(path).expect("shipped machine file");
    let sets = AlarmSets::from_settings(&settings).expect("ten sets of twelve items");
    assert_eq!(sets.len(), 10);
    assert_eq!(label_from_settings(&settings), "");
    assert!(sets.as_slice().iter().all(|s| s.flags.is_empty() && s.label.is_empty()));
}

/// The writer matches Python's bytes: ten empty sets and an empty label give the same
/// `alarmsetlabel` and `alarmsets` lines as the shipped `HOME.aset`, which Artisan wrote.
#[test]
fn empty_sets_write_the_same_lines_as_the_shipped_file() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/includes/Machines/IKAWA/HOME.aset");
    let shipped = std::fs::read_to_string(path).expect("shipped machine file");
    let wanted: Vec<&str> = shipped
        .lines()
        .filter(|l| l.starts_with("alarmsetlabel=") || l.starts_with("alarmsets="))
        .collect();
    assert_eq!(wanted.len(), 2);

    let mut settings = Settings::new();
    AlarmSets::default().write_settings("", &mut settings);
    let written = String::from_utf8(settings.to_ini_bytes()).expect("INI is UTF-8");
    let ours: Vec<&str> = written
        .lines()
        .filter(|l| l.starts_with("alarmsetlabel=") || l.starts_with("alarmsets="))
        .collect();
    assert_eq!(ours, wanted);
}

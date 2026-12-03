//! `.alrm` JSON and `.alog` profile round trips, checked against Python's output.

use artisan_alarms::{Alarm, AlarmError, AlarmSet, Condition, Source, TimeRef};
use artisan_pyliteral::parse;

/// Output of Python's `json.dump(..., indent=None, separators=(',', ':'), ensure_ascii=False)`
/// plus the trailing newline, from `exportalarmsJSON`.
const PYTHON_ALRM: &str = "{\"alarmflags\":[1,0],\"alarmguards\":[-1,0],\"alarmnegguards\":[-1,0],\"alarmtimes\":[-1,10],\"alarmoffsets\":[0,15],\"alarmconds\":[1,2],\"alarmsources\":[1,3],\"alarmtemperatures\":[500.0,-12.5],\"alarmactions\":[0,2],\"alarmbeep\":[0,1],\"alarmstrings\":[\"Turn on fan#Fan\",\"3>5,2 \\\"quoted\\\" Ölfilter ✓\"]}\n";

/// Python's `repr()` of the profile dict that `saveProfile` builds from the same alarms.
const PYTHON_PROFILE_REPR: &str = "{'alarmsetlabel': 'Fan', 'alarmflag': [1, 0], 'alarmguard': [-1, 0], 'alarmnegguard': [-1, 0], 'alarmtime': [-1, 10], 'alarmoffset': [0, 15], 'alarmcond': [1, 2], 'alarmsource': [1, 3], 'alarmtemperature': [500.0, -12.5], 'alarmaction': [0, 2], 'alarmbeep': [0, 1], 'alarmstrings': ['Turn on fan#Fan', '3>5,2 \"quoted\" Ölfilter ✓']}";

fn sample_set() -> AlarmSet {
    AlarmSet {
        label: "Fan".into(),
        alarms: vec![
            Alarm {
                enabled: true,
                guard: -1,
                negguard: -1,
                time: TimeRef::Start,
                offset: 0,
                condition: Condition::Above,
                source: Source::Bt,
                temperature: 500.0,
                action: 0,
                beep: false,
                description: "Turn on fan#Fan".into(),
            },
            Alarm {
                enabled: false,
                guard: 0,
                negguard: 0,
                time: TimeRef::IfAlarm,
                offset: 15,
                condition: Condition::Equal,
                source: Source::Extra {
                    device: 0,
                    odd: true,
                },
                temperature: -12.5,
                action: 2,
                beep: true,
                description: "3>5,2 \"quoted\" Ölfilter ✓".into(),
            },
        ],
    }
}

#[test]
fn alrm_output_is_byte_identical_to_python() {
    let mut set = sample_set();
    set.label.clear(); // .alrm files have no label
    assert_eq!(set.to_alrm_json(), PYTHON_ALRM);
}

#[test]
fn alrm_input_reads_python_output() {
    let set = AlarmSet::from_alrm_json(PYTHON_ALRM).expect("parse");
    let mut want = sample_set();
    want.label.clear();
    assert_eq!(set, want);
}

#[test]
fn alrm_missing_negguards_and_beep_default_to_zero() {
    let text = r#"{"alarmflags":[1,1],"alarmguards":[-1,0],"alarmtimes":[-1,-1],
        "alarmoffsets":[0,0],"alarmconds":[1,1],"alarmsources":[1,0],
        "alarmtemperatures":[500,50],"alarmactions":[0,0],"alarmstrings":["",""]}"#;
    let set = AlarmSet::from_alrm_json(text).expect("parse");
    assert_eq!(
        set.alarms[0].negguard, 0,
        "Python fills alarmnegguards with 0"
    );
    assert!(!set.alarms[1].beep);
    assert_eq!(set.alarms[1].temperature, 50.0);
}

#[test]
fn alrm_reports_missing_keys_and_length_mismatches() {
    let missing = r#"{"alarmflags":[1]}"#;
    assert_eq!(
        AlarmSet::from_alrm_json(missing),
        Err(AlarmError::MissingKey("alarmguards".into()))
    );
    let short = PYTHON_ALRM.replace("\"alarmoffsets\":[0,15]", "\"alarmoffsets\":[0]");
    assert_eq!(
        AlarmSet::from_alrm_json(&short),
        Err(AlarmError::LengthMismatch {
            key: "alarmoffsets".into(),
            expected: 2,
            found: 1
        })
    );
    assert!(matches!(
        AlarmSet::from_alrm_json("[1,2]"),
        Err(AlarmError::BadType { .. })
    ));
    assert!(matches!(
        AlarmSet::from_alrm_json("{"),
        Err(AlarmError::Json(_))
    ));
}

#[test]
fn profile_output_matches_python_repr() {
    let mut set = sample_set();
    set.label = "Fan".into();
    assert_eq!(set.to_profile().to_repr(), PYTHON_PROFILE_REPR);
}

#[test]
fn profile_round_trips() {
    let set = sample_set();
    let back = AlarmSet::from_profile(&set.to_profile()).expect("round trip");
    assert_eq!(back, set);
}

#[test]
fn profile_mismatched_lists_fall_back_to_defaults_like_python() {
    // alarmflag has 3 entries. alarmguard has 2, so Python uses [0, 0, 0] (not -1).
    // alarmnegguard is absent, so it also becomes [0, 0, 0].
    let profile = parse(
        "{'alarmsetlabel': 'x', 'alarmflag': [1, 0, 1], 'alarmguard': [-1, 2], \
         'alarmtime': [9, 10, 8], 'alarmoffset': [5, 0, 20], 'alarmcond': [0, 1, 2], \
         'alarmsource': [1, 0, 3], 'alarmtemperature': [100.0, 200.0, 300.5], \
         'alarmaction': [0, 1, 2], 'alarmbeep': [1, 0, 0], 'alarmstrings': ['a', 'b#c', '1,2']}",
    )
    .expect("literal");
    let set = AlarmSet::from_profile(&profile).expect("load");
    assert_eq!(set.label, "x");
    assert_eq!(set.len(), 3);
    assert!(
        set.alarms.iter().all(|a| a.guard == 0),
        "alarmguard default is 0"
    );
    assert!(set.alarms.iter().all(|a| a.negguard == 0));
    assert_eq!(set.alarms[0].time, TimeRef::On);
    assert_eq!(set.alarms[1].time, TimeRef::IfAlarm);
    assert_eq!(set.alarms[2].time, TimeRef::Tp);
    assert_eq!(
        set.alarms[2].source,
        Source::Extra {
            device: 0,
            odd: true
        }
    );
    assert!(set.alarms[0].enabled && !set.alarms[1].enabled && set.alarms[2].enabled);
    assert!(set.alarms[0].beep && !set.alarms[1].beep);
    assert_eq!(set.alarms[1].description, "b#c");
}

#[test]
fn profile_without_alarm_flags_is_an_empty_set() {
    let set =
        AlarmSet::from_profile(&parse("{'alarmsetlabel': 'none'}").expect("literal")).unwrap();
    assert!(set.is_empty());
    assert_eq!(set.label, "none");
}

#[test]
fn profile_wrong_type_is_an_error() {
    let profile = parse("{'alarmflag': 'oops'}").expect("literal");
    assert!(matches!(
        AlarmSet::from_profile(&profile),
        Err(AlarmError::BadType { .. })
    ));
}

#[test]
fn clamp_sources_moves_out_of_range_sources_to_bt() {
    let mut set = AlarmSet {
        label: String::new(),
        alarms: [-3, -2, 0, 1, 2, 3, 4, 5, 6]
            .into_iter()
            .map(|raw| Alarm {
                source: Source::from_raw(raw),
                ..Alarm::default()
            })
            .collect(),
    };
    // With no extra devices the combo has 5 items (indices 0..=4), so raw sources 2.. are
    // invalid; BT (raw 1, index 4) is valid.
    set.clamp_sources(0);
    let raws: Vec<i64> = set.alarms.iter().map(|a| a.source.raw()).collect();
    assert_eq!(raws, vec![-3, -2, 0, 1, 1, 1, 1, 1, 1]);
}

#[test]
fn clamp_sources_keeps_sources_for_present_devices() {
    let mut set = AlarmSet {
        label: String::new(),
        alarms: [2, 3, 4, 5, 6]
            .into_iter()
            .map(|raw| Alarm {
                source: Source::from_raw(raw),
                ..Alarm::default()
            })
            .collect(),
    };
    set.clamp_sources(2); // 9 combo items, so raw sources up to 5 are valid
    let raws: Vec<i64> = set.alarms.iter().map(|a| a.source.raw()).collect();
    assert_eq!(raws, vec![2, 3, 4, 5, 1]);
}

#[test]
fn source_and_condition_raw_codes_round_trip() {
    for raw in -6..12 {
        assert_eq!(Source::from_raw(raw).raw(), raw);
        assert_eq!(TimeRef::from_raw(raw).raw(), raw);
        assert_eq!(Condition::from_raw(raw).raw(), raw);
    }
    assert_eq!(
        Source::from_raw(4),
        Source::Extra {
            device: 1,
            odd: false
        }
    );
    assert_eq!(
        Source::from_raw(5),
        Source::Extra {
            device: 1,
            odd: true
        }
    );
}

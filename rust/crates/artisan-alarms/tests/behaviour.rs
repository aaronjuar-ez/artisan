//! Behaviour of each condition type, guard and bookkeeping rule in the alarm engine.

mod common;

use artisan_alarms::{Alarm, Condition, Source, TimeRef, NO_ALARM};
use common::{engine, fire, World};

/// An alarm armed on `time` with the given offset and no temperature criterion.
fn timed(time: TimeRef, offset: i64) -> Alarm {
    Alarm {
        time,
        offset,
        source: Source::NoSource,
        ..Alarm::default()
    }
}

/// An alarm with no time reference and a temperature criterion on `source`.
fn temp_alarm(source: Source, condition: Condition, temperature: f64) -> Alarm {
    Alarm {
        time: TimeRef::On,
        offset: 0,
        source,
        condition,
        temperature,
        ..Alarm::default()
    }
}

// ---- time criteria -------------------------------------------------------------------------

#[test]
fn offset_is_measured_from_charge() {
    let mut w = World::new(10);
    w.timeindex[0] = 2; // CHARGE at timex[2] = 20 s
    let mut e = engine(vec![timed(TimeRef::Charge, 30)]);
    w.now = 49.9;
    assert_eq!(fire(&mut e, &w), Vec::<usize>::new());
    w.now = 50.0;
    assert_eq!(fire(&mut e, &w), vec![1]);
    assert_eq!(e.states(), &[9], "trigger index is len(timex) - 1");
}

#[test]
fn charge_not_recorded_blocks_the_alarm() {
    let mut w = World::new(10);
    w.now = 500.0;
    let mut e = engine(vec![timed(TimeRef::Charge, 30)]);
    assert!(fire(&mut e, &w).is_empty());
}

#[test]
fn zero_offset_with_no_source_never_fires_on_time() {
    // Python only checks the time when offset > 0, and NoSource has no temperature.
    let mut w = World::new(10);
    w.timeindex[1] = 3;
    w.now = 10_000.0;
    let mut e = engine(vec![timed(TimeRef::Dry, 0)]);
    assert!(fire(&mut e, &w).is_empty());
}

#[test]
fn start_is_clock_time_and_needs_start_pressed() {
    let mut w = World::new(5);
    w.now = 50.0;
    w.flag_start = false;
    let mut e = engine(vec![timed(TimeRef::Start, 10)]);
    assert!(fire(&mut e, &w).is_empty(), "START gate needs flag_start");
    w.flag_start = true;
    assert_eq!(fire(&mut e, &w), vec![1]);
}

#[test]
fn on_is_clock_time_without_start() {
    let mut w = World::new(5);
    w.flag_start = false;
    w.now = 5.0;
    let mut e = engine(vec![timed(TimeRef::On, 5)]);
    assert_eq!(fire(&mut e, &w), vec![1]);
}

#[test]
fn dry_requires_a_recorded_dry_end() {
    let mut w = World::new(10);
    w.now = 100.0;
    let mut e = engine(vec![timed(TimeRef::Dry, 10)]);
    assert!(fire(&mut e, &w).is_empty(), "timeindex[1] == 0 blocks DRY");

    w.timeindex[1] = 3; // DRY END at 30 s
    w.now = 39.0;
    assert!(fire(&mut e, &w).is_empty());
    w.now = 40.0;
    assert_eq!(fire(&mut e, &w), vec![1]);
}

#[test]
fn tp_needs_charge_and_a_nonzero_tp_index() {
    let mut w = World::new(10);
    w.timeindex[0] = 1;
    w.now = 100.0;
    let mut e = engine(vec![timed(TimeRef::Tp, 10)]);
    assert!(fire(&mut e, &w).is_empty(), "no TP recorded");

    w.tp_index = Some(0); // Python treats 0 as false
    assert!(fire(&mut e, &w).is_empty());

    w.tp_index = Some(4); // TP at 40 s
    w.now = 49.0;
    assert!(fire(&mut e, &w).is_empty());
    w.now = 50.0;
    assert_eq!(fire(&mut e, &w), vec![1]);

    let mut w2 = World::new(10);
    w2.timeindex[0] = -1; // CHARGE not recorded
    w2.tp_index = Some(4);
    w2.now = 100.0;
    let mut e2 = engine(vec![timed(TimeRef::Tp, 10)]);
    assert!(fire(&mut e2, &w2).is_empty());
}

#[test]
fn if_alarm_offset_counts_from_the_guard_trigger() {
    let mut w = World::new(4); // guard fires at index 3 (30 s)
    let mut e = engine(vec![
        timed(TimeRef::On, 3), // guard, fires on the clock
        Alarm {
            time: TimeRef::IfAlarm,
            guard: 0,
            offset: 10,
            source: Source::NoSource,
            ..Alarm::default()
        },
    ]);
    w.now = 3.0;
    assert_eq!(fire(&mut e, &w), vec![1]);
    assert_eq!(e.states(), &[3, -1]);

    w.now = 39.0; // 39 - 30 = 9 < 10
    assert!(fire(&mut e, &w).is_empty());
    w.now = 40.0; // 40 - 30 = 10
    assert_eq!(fire(&mut e, &w), vec![2]);
}

#[test]
fn raw_negative_time_behaves_like_start() {
    let mut w = World::new(5);
    w.now = 12.0;
    let mut e = engine(vec![timed(TimeRef::Other(-2), 10)]);
    assert_eq!(fire(&mut e, &w), vec![1]);
}

#[test]
fn unknown_raw_time_never_fires_on_time() {
    let mut w = World::new(5);
    w.now = 1000.0;
    let mut e = engine(vec![timed(TimeRef::Other(11), 10)]);
    assert!(fire(&mut e, &w).is_empty());
}

// ---- temperature criteria -------------------------------------------------------------------

#[test]
fn each_condition_compares_the_bt_reading() {
    let cases = [
        (Condition::Above, 50.0, true),
        (Condition::Above, 100.0, false),
        (Condition::Above, 150.0, false),
        (Condition::Below, 50.0, false),
        (Condition::Below, 150.0, true),
        (Condition::Equal, 100.0, true),
        (Condition::Equal, 99.9, false),
        (Condition::NotEqual, 99.9, true),
        (Condition::NotEqual, 100.0, false),
    ];
    for (cond, limit, expect) in cases {
        let mut w = World::new(3);
        w.now = 1.0;
        let mut e = engine(vec![temp_alarm(Source::Bt, cond, limit)]);
        let fired = !fire(&mut e, &w).is_empty();
        assert_eq!(fired, expect, "{cond:?} against {limit}");
    }
}

#[test]
fn unknown_condition_never_matches_a_plain_reading() {
    let mut w = World::new(3);
    w.now = 1.0;
    let mut e = engine(vec![temp_alarm(Source::Et, Condition::Other(4), 0.0)]);
    assert!(fire(&mut e, &w).is_empty());
}

#[test]
fn reading_of_minus_one_never_fires_a_temperature_alarm() {
    let mut w = World::new(3);
    w.et = vec![-1.0; 3];
    w.now = 1.0;
    let mut e = engine(vec![temp_alarm(Source::Et, Condition::NotEqual, 5.0)]);
    assert!(fire(&mut e, &w).is_empty());
}

#[test]
fn temperature_criterion_fires_before_the_offset_has_elapsed() {
    // Time and temperature are alternatives: the temperature can fire the alarm early.
    let mut w = World::new(3);
    w.timeindex[0] = 1;
    w.bt = vec![100.0, 150.0, 150.0];
    w.now = 5.0;
    let mut e = engine(vec![Alarm {
        time: TimeRef::Charge,
        offset: 1000,
        source: Source::Bt,
        condition: Condition::Above,
        temperature: 100.0,
        ..Alarm::default()
    }]);
    assert_eq!(fire(&mut e, &w), vec![1]);
}

#[test]
fn delta_source_with_none_reading_does_not_fire() {
    let mut w = World::new(3);
    w.now = 1.0;
    w.delta_et = vec![Some(1.0), Some(2.0), None];
    let mut e = engine(vec![temp_alarm(Source::DeltaEt, Condition::Above, 0.5)]);
    assert!(fire(&mut e, &w).is_empty(), "last DeltaET is None");

    w.delta_et[2] = Some(2.0);
    assert_eq!(fire(&mut e, &w), vec![1]);
}

#[test]
fn delta_bt_uses_its_own_series() {
    let mut w = World::new(3);
    w.now = 1.0;
    w.delta_bt = vec![Some(0.0), Some(0.0), Some(7.0)];
    w.delta_et = vec![Some(9.0); 3];
    let mut e = engine(vec![temp_alarm(Source::DeltaBt, Condition::Above, 5.0)]);
    assert_eq!(fire(&mut e, &w), vec![1]);
}

#[test]
fn extra_device_sources_map_to_first_and_second_readings() {
    // raw 2 = extratemp1[0], raw 3 = extratemp2[0] (see the Source docs).
    let base = |extra1: Vec<Vec<f64>>, extra2: Vec<Vec<f64>>| {
        let mut w = World::new(2);
        w.now = 1.0;
        w.extra1 = extra1;
        w.extra2 = extra2;
        w
    };
    let alarm = |raw: i64| temp_alarm(Source::from_raw(raw), Condition::Above, 100.0);

    let w = base(vec![vec![50.0, 50.0]], vec![vec![200.0, 200.0]]);
    assert!(fire(&mut engine(vec![alarm(2)]), &w).is_empty());
    assert_eq!(fire(&mut engine(vec![alarm(3)]), &w), vec![1]);
}

#[test]
fn even_extra_source_falls_back_to_second_reading_when_first_is_empty() {
    // Python: `if source % 2 == 0 and len(extratemp1[d]) > 0: ... elif len(extratemp2[d]) > 0`.
    let mut w = World::new(2);
    w.now = 1.0;
    w.extra1 = vec![vec![]];
    w.extra2 = vec![vec![200.0, 200.0]];
    let mut e = engine(vec![temp_alarm(
        Source::from_raw(2),
        Condition::Above,
        100.0,
    )]);
    assert_eq!(fire(&mut e, &w), vec![1]);
}

#[test]
fn odd_extra_source_does_not_fall_back_to_first_reading() {
    let mut w = World::new(2);
    w.now = 1.0;
    w.extra1 = vec![vec![200.0, 200.0]];
    w.extra2 = vec![vec![]];
    let mut e = engine(vec![temp_alarm(
        Source::from_raw(3),
        Condition::Above,
        100.0,
    )]);
    assert!(fire(&mut e, &w).is_empty());
}

#[test]
fn extra_source_beyond_the_device_count_never_fires() {
    let mut w = World::new(2);
    w.now = 1.0;
    w.extra1 = vec![vec![200.0, 200.0]];
    w.extra2 = vec![vec![200.0, 200.0]];
    let mut e = engine(vec![temp_alarm(
        Source::from_raw(4),
        Condition::Above,
        100.0,
    )]);
    assert!(fire(&mut e, &w).is_empty());
}

#[test]
fn if_alarm_compares_against_the_reading_at_the_guard_trigger() {
    // Guard fires at index 3 (BT 120). Later BT 135 is 15 above it.
    let mut w = World::new(4);
    w.bt = vec![100.0, 105.0, 110.0, 120.0];
    w.now = 5.0;
    let mut e = engine(vec![
        timed(TimeRef::On, 5),
        Alarm {
            time: TimeRef::IfAlarm,
            guard: 0,
            source: Source::Bt,
            condition: Condition::Above,
            temperature: 10.0,
            ..Alarm::default()
        },
    ]);
    assert_eq!(
        fire(&mut e, &w),
        vec![1],
        "guard fires; a 0 rise is not above 10"
    );

    w.timex.push(60.0);
    w.bt.push(135.0);
    w.et.push(0.0);
    w.delta_et.push(Some(0.0));
    w.delta_bt.push(Some(0.0));
    w.now = 6.0;
    assert_eq!(fire(&mut e, &w), vec![2]);
}

#[test]
fn if_alarm_equality_clause_fires_on_zero_difference() {
    // For IF ALARM the equality clause is always active, so a zero rise matches `=`.
    let mut w = World::new(4);
    w.bt = vec![100.0, 100.0, 100.0, 120.0];
    w.now = 5.0;
    let mut e = engine(vec![
        timed(TimeRef::On, 5),
        Alarm {
            time: TimeRef::IfAlarm,
            guard: 0,
            source: Source::Bt,
            condition: Condition::Below,
            temperature: 0.0, // `<` 0 never holds for a zero difference
            ..Alarm::default()
        },
    ]);
    assert_eq!(fire(&mut e, &w), vec![1, 2]);
}

#[test]
fn if_alarm_sees_a_guard_that_fired_earlier_in_the_same_tick() {
    let mut w = World::new(4);
    w.bt = vec![100.0; 4];
    w.now = 5.0;
    let mut e = engine(vec![
        timed(TimeRef::On, 5),
        Alarm {
            time: TimeRef::IfAlarm,
            guard: 0,
            source: Source::Bt,
            condition: Condition::Above,
            temperature: -100.0,
            ..Alarm::default()
        },
    ]);
    assert_eq!(fire(&mut e, &w), vec![1, 2]);
}

// ---- guards and bookkeeping -----------------------------------------------------------------

#[test]
fn guard_blocks_until_the_guard_alarm_has_fired() {
    let mut w = World::new(3);
    w.now = 1.0;
    let mut e = engine(vec![
        timed(TimeRef::On, 5),
        Alarm {
            guard: 0,
            ..temp_alarm(Source::Bt, Condition::Above, 0.0)
        },
    ]);
    assert!(fire(&mut e, &w).is_empty());

    w.now = 5.0;
    assert_eq!(
        fire(&mut e, &w),
        vec![1, 2],
        "guard fires first in the same tick"
    );
}

#[test]
fn negguard_blocks_once_the_other_alarm_has_fired() {
    let mut w = World::new(3);
    w.now = 3.0;
    let mut e = engine(vec![
        timed(TimeRef::On, 3),
        Alarm {
            negguard: 0,
            ..timed(TimeRef::On, 3)
        },
    ]);
    assert_eq!(
        fire(&mut e, &w),
        vec![1],
        "negguard sees alarm 1 triggered on this tick"
    );
    w.now = 100.0;
    assert!(fire(&mut e, &w).is_empty());
}

#[test]
fn negguard_passes_while_the_other_alarm_has_not_fired() {
    let mut w = World::new(3);
    w.now = 1.0;
    let mut e = engine(vec![
        timed(TimeRef::On, 5),
        Alarm {
            negguard: 0,
            ..temp_alarm(Source::Bt, Condition::Above, 0.0)
        },
    ]);
    assert_eq!(fire(&mut e, &w), vec![2]);
}

#[test]
fn guard_out_of_range_blocks_the_alarm() {
    let mut w = World::new(3);
    w.now = 1.0;
    let mut e = engine(vec![Alarm {
        guard: 7,
        ..temp_alarm(Source::Bt, Condition::Above, 0.0)
    }]);
    assert!(fire(&mut e, &w).is_empty());
}

#[test]
fn alarm_triggers_once_until_reset() {
    let mut w = World::new(3);
    w.now = 1.0;
    let mut e = engine(vec![timed(TimeRef::On, 1)]);
    assert_eq!(fire(&mut e, &w), vec![1]);
    w.now = 2.0;
    assert!(fire(&mut e, &w).is_empty(), "triggered alarms stay quiet");
    assert!(e.is_triggered(0));

    e.reset();
    assert_eq!(e.states(), &[NO_ALARM]);
    assert_eq!(fire(&mut e, &w), vec![1], "re-armed by reset");
}

#[test]
fn disabled_alarm_never_fires_and_can_be_rearmed() {
    let mut w = World::new(3);
    w.now = 10.0;
    let mut e = engine(vec![timed(TimeRef::On, 1)]);
    assert!(e.set_enabled(0, false));
    assert!(fire(&mut e, &w).is_empty());
    assert!(e.set_enabled(0, true));
    assert_eq!(fire(&mut e, &w), vec![1]);
    assert!(!e.set_enabled(5, true), "no such alarm");
}

#[test]
fn trigger_index_is_zero_for_an_empty_timex() {
    let mut w = World::new(0);
    w.now = 10.0;
    let mut e = engine(vec![timed(TimeRef::On, 1)]);
    assert_eq!(fire(&mut e, &w), vec![1]);
    assert_eq!(e.states(), &[0]);
}

#[test]
fn set_states_rejects_a_wrong_length() {
    let mut e = engine(vec![timed(TimeRef::On, 1), timed(TimeRef::On, 1)]);
    assert!(!e.set_states(&[0]));
    assert_eq!(e.states(), &[NO_ALARM, NO_ALARM]);
    assert!(e.set_states(&[0, NO_ALARM]));
    assert!(e.is_triggered(0));
}

#[test]
fn replace_set_untriggers_everything() {
    let mut w = World::new(3);
    w.now = 10.0;
    let mut e = engine(vec![timed(TimeRef::On, 1)]);
    fire(&mut e, &w);
    assert!(e.is_triggered(0));
    e.replace_set(artisan_alarms::AlarmSet {
        label: "new".into(),
        alarms: vec![timed(TimeRef::On, 1), timed(TimeRef::On, 1)],
    });
    assert_eq!(e.states(), &[NO_ALARM, NO_ALARM]);
    assert_eq!(e.alarms().label, "new");
}

// ---- errors and ordering --------------------------------------------------------------------

#[test]
fn index_error_aborts_the_rest_of_the_tick_but_keeps_earlier_firings() {
    let mut w = World::new(3); // timex has indices 0..=2
    w.timeindex[1] = 9; // DRY END recorded past the end of timex
    w.now = 100.0;
    let mut e = engine(vec![
        timed(TimeRef::On, 1),   // fires first
        timed(TimeRef::Dry, 10), // IndexError here
        timed(TimeRef::On, 1),   // never reached
    ]);
    let outcome = e.evaluate(&w.tick());
    assert_eq!(
        outcome.fired.iter().map(|f| f.number).collect::<Vec<_>>(),
        vec![1]
    );
    let error = outcome.error.expect("aborted");
    assert_eq!(error.alarm, 1);
    assert_eq!(error.list, "timex");
    assert_eq!(error.index, 9);
    assert_eq!(e.states(), &[2, NO_ALARM, NO_ALARM]);
}

#[test]
fn empty_series_aborts_a_source_read() {
    let mut w = World::new(3);
    w.bt.clear();
    w.now = 1.0;
    let mut e = engine(vec![temp_alarm(Source::Bt, Condition::Above, 0.0)]);
    let outcome = e.evaluate(&w.tick());
    assert!(outcome.fired.is_empty());
    assert_eq!(outcome.error.map(|e| e.list), Some("temp2"));
}

#[test]
fn trigger_index_uses_the_recorded_length_not_the_sample_window() {
    // Outside recording Python passes the last curvefilter samples as sample_timex, but the
    // trigger index is len(self.timex) - 1, the full recording length.
    let timex = [20.0, 30.0];
    let tick = artisan_alarms::Tick {
        now: 5.0,
        flag_start: false,
        timeindex: [-1, 0, 0, 0, 0, 0, 0, 0],
        tp_index: None,
        timex: &timex,
        record_len: 5,
        et: &[],
        bt: &[],
        delta_et: &[],
        delta_bt: &[],
        extra1: &[],
        extra2: &[],
    };
    let mut e = engine(vec![timed(TimeRef::On, 5)]);
    let outcome = e.evaluate(&tick);
    assert_eq!(outcome.fired.len(), 1);
    assert_eq!(e.states(), &[4]);
}

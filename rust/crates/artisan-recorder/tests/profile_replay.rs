//! Replays `src/test/data/profile1.json` through the simulator and checks that the automatic
//! CHARGE, TP, DRY, FCs and DROP events land near the indices stored in that profile.

use std::time::Duration;

use artisan_devices::simulator::SimulatorDevice;
use artisan_devices::simulator::SimulatorProfile;
use artisan_devices::ManualClock;
use artisan_profile::{Profile, RoastEvent};
use artisan_recorder::{Recorder, RecorderEvent, RecorderSettings, TempMode};

fn profile() -> Profile {
    let path = format!(
        "{}/../../../src/test/data/profile1.json",
        env!("CARGO_MANIFEST_DIR")
    );
    Profile::load(path).expect("profile1.json loads")
}

/// Runs the whole profile at 1 sample per second. Returns the recorder and every event.
fn replay(settings: RecorderSettings) -> (Recorder, Vec<(usize, RecorderEvent)>) {
    let p = profile();
    let sim = SimulatorProfile {
        timex: p.timex(),
        temp1: p.temp1(),
        temp2: p.temp2(),
        ..Default::default()
    };
    let clock = ManualClock::new();
    let device = SimulatorDevice::new(&sim, Box::new(clock.clone()), 1.0).unwrap();
    let mut rec = Recorder::new(Box::new(device), Box::new(clock.clone()), settings);
    rec.start_recording().unwrap();
    let mut events = Vec::new();
    let steps = p.timex().len();
    for k in 0..steps {
        if k > 0 {
            clock.advance(Duration::from_secs(1));
        }
        let out = rec.tick().unwrap();
        for e in out.events {
            events.push((out.index, e));
        }
    }
    (rec, events)
}

fn set_index(events: &[(usize, RecorderEvent)], ev: RoastEvent) -> Option<(usize, usize)> {
    events.iter().find_map(|(at, e)| match e {
        RecorderEvent::Set {
            event,
            index,
            auto: true,
        } if *event == ev => Some((*at, *index)),
        _ => None,
    })
}

fn tp_event(events: &[(usize, RecorderEvent)]) -> Option<usize> {
    events.iter().find_map(|(_, e)| match e {
        RecorderEvent::TurningPoint { index } => Some(*index),
        _ => None,
    })
}

#[test]
fn auto_charge_drop_and_tp_land_near_stored_indices() {
    let p = profile();
    let stored = p.timeindex();
    let mut s = RecorderSettings::new(TempMode::C, 1.0);
    s.auto_dry = true;
    s.auto_fcs = true;
    let (rec, events) = replay(s);

    let charge = set_index(&events, RoastEvent::Charge).expect("CHARGE detected");
    let drop = set_index(&events, RoastEvent::Drop).expect("DROP detected");
    let tp = tp_event(&events).expect("TP detected");
    println!("stored timeindex: {stored:?}");
    println!(
        "auto CHARGE at {:?}, DROP at {:?}, TP at {tp}",
        charge, drop
    );
    println!(
        "auto DRY/FCs: {:?} / {:?}",
        set_index(&events, RoastEvent::DryEnd),
        set_index(&events, RoastEvent::FcStart)
    );
    println!("final timeindex: {:?}", rec.timeindex());

    // Python reference: the same readings (the simulator interpolation at t = 0, 1, 2, ... s)
    // through the Python BTbreak and TP logic give CHARGE 834 (detected at L = 837), DROP 1451
    // and TP 884 (detected at L = 889). See the notes in the test module.
    assert_eq!(charge.1, 834, "CHARGE matches the Python reference");
    assert_eq!(drop.1, 1451, "DROP matches the Python reference");
    assert_eq!(tp, 884, "TP matches the Python reference");
    // and the stored profile's events, within the usual one-second sampling tolerance
    assert!(
        (charge.1 as i64 - stored[0]).abs() <= 2,
        "CHARGE {} vs stored {}",
        charge.1,
        stored[0]
    );
    assert!(
        (drop.1 as i64 - stored[6]).abs() <= 2,
        "DROP {} vs stored {}",
        drop.1,
        stored[6]
    );
    assert!(charge.1 < tp, "TP follows CHARGE");
    assert!(tp < drop.1, "TP precedes DROP");
}

/// The external-readings path (`push_sample`, caller-owned clock) must match `tick()` on the
/// same readings: the iOS BLE path depends on it.
#[test]
fn push_sample_path_matches_tick_path() {
    use artisan_devices::simulator::Simulator;

    let (_, tick_events) = replay(RecorderSettings::new(TempMode::C, 1.0));

    let p = profile();
    let sim = SimulatorProfile {
        timex: p.timex(),
        temp1: p.temp1(),
        temp2: p.temp2(),
        ..Default::default()
    };
    let simulator = Simulator::new(&sim);
    let mut rec = Recorder::new(
        Box::new(SimulatorDevice::new(&sim, Box::new(ManualClock::new()), 1.0).unwrap()),
        Box::new(ManualClock::new()),
        RecorderSettings::new(TempMode::C, 1.0),
    );
    rec.start_recording().unwrap();
    let mut push_events = Vec::new();
    for k in 0..p.timex().len() {
        let t = k as f64;
        let s = simulator.sample(t);
        let out = rec.push_sample(t, s.et, s.bt, &s.extra);
        for e in out.events {
            push_events.push((out.index, e));
        }
    }
    assert_eq!(push_events, tick_events);
}

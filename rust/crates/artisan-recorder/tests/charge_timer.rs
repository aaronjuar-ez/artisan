//! Rules of the CHARGE timer (`chargeTimerFlag`, `chargeTimerPeriod`) and of the TP mark
//! (`markTPflag`), checked against the Python behaviour noted in `rust/PORTING_NOTES.md`
//! (canvas.py: `OnRecorder` 14004, `fireChargeTimer` 13885, `markCharge` 14150, `updateLCDtime`
//! 5634, `markTPTrigger` 14307, `markTP` 14314). `timer_reference.rs` replays the same cases
//! against Python's own results.

use std::time::Duration;

use artisan_devices::simulator::{SimulatorDevice, SimulatorProfile};
use artisan_devices::{Device, DeviceError, ManualClock, Sample};
use artisan_profile::{Profile, RoastEvent};
use artisan_recorder::{Recorder, RecorderEvent, RecorderSettings, TempMode};

/// A device that never produces readings. The tests push samples themselves.
struct NoDevice;

impl Device for NoDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
    fn read(&mut self) -> Result<Sample, DeviceError> {
        Err(DeviceError::NotConnected)
    }
    fn disconnect(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
}

/// Settings with every automatic detection off except the one under test. The sampler's TP
/// detection still runs (it is not switched off), so these tests keep the roasts short.
fn settings(charge_timer: bool, period: i64, mark_tp: bool) -> RecorderSettings {
    let mut s = RecorderSettings::new(TempMode::C, 1.0);
    s.auto_charge = false;
    s.auto_drop = false;
    s.auto_dry = false;
    s.auto_fcs = false;
    s.charge_timer = charge_timer;
    s.charge_timer_period = period;
    s.mark_tp = mark_tp;
    s
}

/// A recorder whose clock starts at `base`, so that START is at `base` and times are offsets.
struct Rig {
    clock: ManualClock,
    rec: Recorder,
    base: Duration,
}

impl Rig {
    fn new(s: RecorderSettings) -> Self {
        let clock = ManualClock::new();
        let base = Duration::from_secs(100);
        clock.set(base);
        let rec = Recorder::new(Box::new(NoDevice), Box::new(clock.clone()), s);
        Rig { clock, rec, base }
    }

    /// Moves the clock to `base + t` seconds.
    fn at(&self, t: f64) {
        self.clock.set(self.base + Duration::from_secs_f64(t));
    }

    fn start(&mut self) {
        self.rec.start_recording().unwrap();
    }

    /// Pushes a reading at `t` (seconds after `base`) and returns the events it fired.
    fn sample(&mut self, t: f64, bt: Option<f64>) -> Vec<RecorderEvent> {
        self.at(t);
        self.rec.push_sample(t, bt, bt, &[]).events
    }

    fn fire_at(&mut self, t: f64) -> Vec<RecorderEvent> {
        self.at(t);
        self.rec.poll_charge_timer()
    }
}

fn charge_index(rec: &Recorder) -> i64 {
    rec.timeindex()[0]
}

// ---- settings ----------------------------------------------------------------------------

#[test]
fn settings_default_to_python_values() {
    let s = RecorderSettings::new(TempMode::F, 2.0);
    assert!(!s.charge_timer);
    assert_eq!(s.charge_timer_period, 0);
    assert!(s.mark_tp);
}

// ---- the CHARGE timer: scheduling and firing -------------------------------------------

#[test]
fn timer_off_never_sets_charge() {
    let mut rig = Rig::new(settings(false, 3, true));
    rig.start();
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(70.0));
    assert!(rig.fire_at(50.0).is_empty());
    assert_eq!(charge_index(&rig.rec), -1);
}

#[test]
fn fires_once_at_the_period_on_the_last_reading() {
    let mut rig = Rig::new(settings(true, 3, true));
    rig.start();
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(70.0));
    assert!(rig.fire_at(2.999).is_empty(), "not before the period");
    let ev = rig.fire_at(3.0);
    assert_eq!(
        ev,
        vec![RecorderEvent::Set {
            event: RoastEvent::Charge,
            index: 1,
            auto: true
        }]
    );
    assert_eq!(charge_index(&rig.rec), 1);
    assert!(rig.fire_at(10.0).is_empty(), "the timer fires once per START");
    assert_eq!(rig.rec.charge_timer_remaining(), None, "CHARGE is set: plain time");
}

#[test]
fn the_timer_is_independent_of_auto_charge() {
    // auto_charge is off in these settings; the timer still sets CHARGE
    let s = settings(true, 2, true);
    assert!(!s.auto_charge);
    let mut rig = Rig::new(s);
    rig.start();
    rig.sample(1.0, Some(60.0));
    rig.sample(1.5, Some(65.0));
    assert_eq!(rig.fire_at(2.0).len(), 1);
}

#[test]
fn a_fire_while_charge_is_set_undoes_it() {
    // markCharge: the button is flat (CHARGE set), so the queued press is an undo
    let mut rig = Rig::new(settings(true, 3, true));
    rig.start();
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(70.0));
    assert_eq!(
        rig.rec.mark_charge(),
        Some(RecorderEvent::Set {
            event: RoastEvent::Charge,
            index: 1,
            auto: false
        })
    );
    assert_eq!(rig.fire_at(3.0), vec![RecorderEvent::Undone { event: RoastEvent::Charge }]);
    assert_eq!(charge_index(&rig.rec), -1);
}

#[test]
fn before_the_first_reading_the_fire_places_nothing_and_leaves_index_one() {
    // fireChargeTimer: autoChargeIdx = max(1, len) = 1; markCharge returns with no reading
    let mut rig = Rig::new(settings(true, 3, true));
    rig.start();
    assert!(rig.fire_at(3.0).is_empty());
    assert_eq!(charge_index(&rig.rec), -1);
    rig.sample(4.0, Some(60.0));
    rig.sample(5.0, Some(70.0));
    rig.sample(6.0, Some(80.0));
    // the manual CHARGE uses autoChargeIdx 1 (index 1), not the newest reading
    assert_eq!(
        rig.rec.mark_charge(),
        Some(RecorderEvent::Set {
            event: RoastEvent::Charge,
            index: 1,
            auto: false
        })
    );
}

#[test]
fn period_zero_fires_at_once_on_the_first_poll() {
    let mut rig = Rig::new(settings(true, 0, true));
    rig.start();
    assert!(rig.fire_at(0.0).is_empty(), "no reading yet");
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(70.0));
    assert_eq!(
        rig.rec.mark_charge(),
        Some(RecorderEvent::Set {
            event: RoastEvent::Charge,
            index: 1,
            auto: false
        })
    );
}

#[test]
fn a_fire_after_stop_does_nothing() {
    // markCharge tests flagstart; the message "CHARGE: Scope is not recording" is not modelled
    let mut rig = Rig::new(settings(true, 3, true));
    rig.start();
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(70.0));
    assert_eq!(rig.rec.stop_recording(), None);
    assert!(rig.fire_at(3.0).is_empty());
    assert_eq!(charge_index(&rig.rec), -1);
}

#[test]
fn a_timer_from_an_earlier_start_fires_into_the_next_recording() {
    // Python never cancels the QTimer: each START adds one, and a later fire sets CHARGE on
    // whatever recording is running.
    let mut rig = Rig::new(settings(true, 3, true));
    rig.start(); // START at 0, timer due at 3
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(65.0));
    rig.rec.stop_recording();
    rig.at(2.5);
    rig.rec.start_recording().unwrap(); // START at 2.5, timer due at 5.5
    rig.sample(2.6, Some(70.0));
    let ev = rig.fire_at(3.0);
    assert_eq!(
        ev,
        vec![RecorderEvent::Set {
            event: RoastEvent::Charge,
            index: 0,
            auto: true
        }],
        "the old timer fires into the new recording with its one reading"
    );
}

#[test]
fn turning_the_timer_on_during_a_roast_does_not_schedule_it() {
    // OnRecorder reads chargeTimerFlag at START only
    let mut rig = Rig::new(settings(false, 3, true));
    rig.start();
    let mut s = rig.rec.settings().clone();
    s.charge_timer = true;
    rig.rec.set_settings(s);
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(70.0));
    assert!(rig.fire_at(3.0).is_empty());
}

#[test]
fn turning_the_timer_off_after_start_does_not_cancel_it() {
    // the fire does not look at the flag, so a timer scheduled at START still fires
    let mut rig = Rig::new(settings(true, 3, true));
    rig.start();
    let mut s = rig.rec.settings().clone();
    s.charge_timer = false;
    rig.rec.set_settings(s);
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(70.0));
    assert_eq!(rig.fire_at(3.0).len(), 1);
}

#[test]
fn a_timer_due_before_stop_fires_before_the_drop_check() {
    // the CHARGE from the timer is in place when OffRecorder checks DROP; here DROP is off, so
    // only the CHARGE is visible
    let mut rig = Rig::new(settings(true, 3, true));
    rig.start();
    rig.sample(1.0, Some(60.0));
    rig.sample(2.0, Some(70.0));
    rig.at(3.5);
    assert_eq!(rig.rec.stop_recording(), None);
    assert_eq!(charge_index(&rig.rec), 1);
    let ev = rig.rec.poll_charge_timer();
    assert_eq!(
        ev,
        vec![RecorderEvent::Set {
            event: RoastEvent::Charge,
            index: 1,
            auto: true
        }],
        "the event is handed out by the next poll"
    );
}

// ---- the countdown on the LCD ---------------------------------------------------------

#[test]
fn countdown_shows_the_period_minus_the_time_since_start() {
    let mut rig = Rig::new(settings(true, 5, true));
    rig.start();
    rig.at(0.0);
    assert_eq!(rig.rec.charge_timer_remaining(), Some(5.0));
    rig.at(2.25);
    assert_eq!(rig.rec.charge_timer_remaining(), Some(2.75));
    rig.at(4.5);
    assert_eq!(rig.rec.charge_timer_remaining(), Some(0.5));
}

#[test]
fn countdown_shows_zero_in_the_one_second_window_then_plain_time() {
    let mut rig = Rig::new(settings(true, 5, true));
    rig.start();
    rig.at(5.0);
    assert_eq!(rig.rec.charge_timer_remaining(), Some(0.0));
    rig.at(5.99);
    assert_eq!(rig.rec.charge_timer_remaining(), Some(0.0));
    rig.at(6.0);
    assert_eq!(rig.rec.charge_timer_remaining(), None, "window over: plain time");
}

#[test]
fn countdown_is_off_without_the_timer_a_zero_period_or_a_set_charge() {
    let mut off = Rig::new(settings(false, 5, true));
    off.start();
    off.at(1.0);
    assert_eq!(off.rec.charge_timer_remaining(), None);

    let mut zero = Rig::new(settings(true, 0, true));
    zero.start();
    zero.at(0.5);
    assert_eq!(zero.rec.charge_timer_remaining(), None);

    let mut set = Rig::new(settings(true, 5, true));
    set.start();
    set.sample(1.0, Some(60.0));
    set.sample(2.0, Some(70.0));
    set.rec.mark_charge(); // CHARGE on the newest reading
    set.at(2.0);
    assert_eq!(set.rec.charge_timer_remaining(), None);
}

#[test]
fn countdown_is_off_when_not_recording() {
    let mut rig = Rig::new(settings(true, 5, true));
    rig.start();
    rig.rec.stop_recording();
    rig.at(1.0);
    assert_eq!(rig.rec.charge_timer_remaining(), None);
}

// ---- the TP mark -------------------------------------------------------------------------

/// CHARGE set at the second reading, so the TP trigger has a CHARGE to work from.
fn charged(mark_tp: bool) -> Rig {
    let mut rig = Rig::new(settings(false, 0, mark_tp));
    rig.start();
    rig.sample(1.0, Some(100.0));
    rig.sample(2.0, Some(120.0));
    rig.rec.mark_charge();
    rig
}

#[test]
fn trigger_marks_the_newest_reading_when_no_tp_is_set() {
    let mut rig = charged(true);
    rig.sample(3.0, Some(140.0));
    assert_eq!(
        rig.rec.trigger_tp(),
        Some(RecorderEvent::TurningPoint { index: 2 })
    );
    assert_eq!(rig.rec.tp_index(), Some(2));
}

#[test]
fn trigger_keeps_an_existing_tp_index() {
    let mut rig = charged(true);
    rig.sample(3.0, Some(140.0));
    rig.rec.trigger_tp();
    rig.sample(4.0, Some(150.0));
    assert_eq!(
        rig.rec.trigger_tp(),
        Some(RecorderEvent::TurningPoint { index: 2 })
    );
    assert_eq!(rig.rec.tp_index(), Some(2));
}

#[test]
fn trigger_does_nothing_with_mark_tp_off() {
    let mut rig = charged(false);
    rig.sample(3.0, Some(140.0));
    assert_eq!(rig.rec.trigger_tp(), None);
    assert_eq!(rig.rec.tp_index(), None, "the index is not set either");
}

#[test]
fn trigger_sets_the_index_but_draws_nothing_when_not_recording_or_without_charge() {
    let mut stopped = charged(true);
    stopped.sample(3.0, Some(140.0));
    stopped.rec.stop_recording();
    assert_eq!(stopped.rec.trigger_tp(), None);
    assert_eq!(stopped.rec.tp_index(), Some(2));

    let mut uncharged = Rig::new(settings(false, 0, true));
    uncharged.start();
    uncharged.sample(1.0, Some(100.0));
    uncharged.sample(2.0, Some(120.0));
    assert_eq!(uncharged.rec.trigger_tp(), None);
    assert_eq!(uncharged.rec.tp_index(), Some(1));
}

#[test]
fn trigger_draws_nothing_on_a_dropout_or_out_of_range_index() {
    let mut rig = charged(true);
    rig.sample(3.0, None);
    assert_eq!(rig.rec.trigger_tp(), None);
    assert_eq!(rig.rec.tp_index(), Some(2), "the index is set; the mark is not");
}

#[test]
fn mark_tp_off_keeps_an_existing_index_and_stops_marking() {
    let mut rig = charged(true);
    rig.sample(3.0, Some(140.0));
    assert!(rig.rec.trigger_tp().is_some());
    let mut s = rig.rec.settings().clone();
    s.mark_tp = false;
    rig.rec.set_settings(s);
    rig.sample(4.0, Some(150.0));
    assert_eq!(rig.rec.trigger_tp(), None);
    assert_eq!(rig.rec.tp_index(), Some(2));
}

/// Replays the stored profile with the sampler's own TP detection, with `mark_tp` as given.
fn replay_profile(mark_tp: bool) -> (Option<usize>, Vec<RecorderEvent>) {
    let path = format!(
        "{}/../../../src/test/data/profile1.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let p = Profile::load(path).expect("profile1.json loads");
    let sim = SimulatorProfile {
        timex: p.timex(),
        temp1: p.temp1(),
        temp2: p.temp2(),
        ..Default::default()
    };
    let mut s = RecorderSettings::new(TempMode::C, 1.0);
    s.auto_dry = true;
    s.auto_fcs = true;
    s.mark_tp = mark_tp;
    let clock = ManualClock::new();
    let device = SimulatorDevice::new(&sim, Box::new(clock.clone()), 1.0).unwrap();
    let mut rec = Recorder::new(Box::new(device), Box::new(clock.clone()), s);
    rec.start_recording().unwrap();
    let mut events = Vec::new();
    for k in 0..p.timex().len() {
        if k > 0 {
            clock.advance(Duration::from_secs(1));
        }
        events.extend(rec.tick().unwrap().events);
    }
    (rec.tp_index(), events)
}

#[test]
fn sampler_still_recognizes_the_tp_with_mark_tp_off() {
    let (tp_on, events_on) = replay_profile(true);
    let (tp_off, events_off) = replay_profile(false);
    assert!(tp_on.is_some(), "profile1 has a TP");
    assert_eq!(tp_off, tp_on, "the index is the same with the mark off");
    let marked = |ev: &[RecorderEvent]| {
        ev.iter()
            .any(|e| matches!(e, RecorderEvent::TurningPoint { .. }))
    };
    assert!(marked(&events_on), "with the mark on the TP event is sent");
    assert!(!marked(&events_off), "with the mark off no TP event is sent");
    // the other automatic events are unchanged (DRY and FCs use the TP index)
    let sets = |ev: &[RecorderEvent]| {
        ev.iter()
            .filter(|e| matches!(e, RecorderEvent::Set { .. }))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(sets(&events_off), sets(&events_on));
}

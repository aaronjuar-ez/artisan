//! Shared builder for roast-state snapshots used by the behaviour tests.

#![allow(dead_code)]

use artisan_alarms::{Alarm, AlarmEngine, AlarmSet, Tick};

/// Owned roast state; [`World::tick`] borrows it as a [`Tick`].
#[derive(Debug, Clone)]
pub struct World {
    pub now: f64,
    pub flag_start: bool,
    pub timeindex: [i64; 8],
    pub tp_index: Option<i64>,
    pub timex: Vec<f64>,
    pub et: Vec<f64>,
    pub bt: Vec<f64>,
    pub delta_et: Vec<Option<f64>>,
    pub delta_bt: Vec<Option<f64>>,
    pub extra1: Vec<Vec<f64>>,
    pub extra2: Vec<Vec<f64>>,
}

impl World {
    /// `len` samples at 10 s spacing, BT and ET flat at 100, START pressed, nothing recorded.
    pub fn new(len: usize) -> Self {
        Self {
            now: 0.0,
            flag_start: true,
            timeindex: [-1, 0, 0, 0, 0, 0, 0, 0],
            tp_index: None,
            timex: (0..len).map(|k| k as f64 * 10.0).collect(),
            et: vec![100.0; len],
            bt: vec![100.0; len],
            delta_et: vec![Some(0.0); len],
            delta_bt: vec![Some(0.0); len],
            extra1: vec![],
            extra2: vec![],
        }
    }

    pub fn tick(&self) -> Tick<'_> {
        Tick {
            now: self.now,
            flag_start: self.flag_start,
            timeindex: self.timeindex,
            tp_index: self.tp_index,
            timex: &self.timex,
            record_len: self.timex.len(),
            et: &self.et,
            bt: &self.bt,
            delta_et: &self.delta_et,
            delta_bt: &self.delta_bt,
            extra1: &self.extra1,
            extra2: &self.extra2,
        }
    }
}

pub fn engine(alarms: Vec<Alarm>) -> AlarmEngine {
    AlarmEngine::new(AlarmSet {
        label: String::new(),
        alarms,
    })
}

/// Evaluates one tick and returns the one-based numbers of the alarms that fired.
pub fn fire(engine: &mut AlarmEngine, world: &World) -> Vec<usize> {
    let outcome = engine.evaluate(&world.tick());
    assert!(
        outcome.error.is_none(),
        "unexpected abort: {:?}",
        outcome.error
    );
    outcome.fired.iter().map(|f| f.number).collect()
}

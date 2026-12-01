//! Live sample collection. STUB: to be implemented.
use crate::{AnalysisSettings, EventKind, LiveReadout, RoastEventMark, TempUnit};
use artisan_profile::Profile;

pub(crate) struct Recorder {
    title: String,
    unit: TempUnit,
    timex: Vec<f64>,
    et: Vec<f64>,
    bt: Vec<f64>,
}

impl Recorder {
    pub fn new(title: String, unit: TempUnit) -> Self {
        Recorder { title, unit, timex: vec![], et: vec![], bt: vec![] }
    }
    pub fn push(&mut self, t: f64, et: f64, bt: f64) {
        self.timex.push(t);
        self.et.push(et);
        self.bt.push(bt);
    }
    pub fn mark(&mut self, _kind: EventKind) -> Option<RoastEventMark> {
        None
    }
    pub fn clear(&mut self, _kind: EventKind) {}
    pub fn readout(&self, _s: &AnalysisSettings) -> LiveReadout {
        let n = f64::NAN;
        LiveReadout { elapsed_s: n, et: n, bt: n, ror_et: n, ror_bt: n, charged: false, dropped: false }
    }
    pub fn len(&self) -> usize {
        self.timex.len()
    }
    pub fn to_profile(&self) -> Profile {
        let _ = (&self.title, self.unit);
        Profile::default()
    }
    pub fn reset(&mut self) {
        self.timex.clear();
        self.et.clear();
        self.bt.clear();
    }
}

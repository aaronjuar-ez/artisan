//! Deterministic roast simulator. STUB: to be implemented.
use crate::{DeviceSample, TempUnit};

pub(crate) struct Simulator {
    unit: TempUnit,
    seed: u64,
}

impl Simulator {
    pub fn new(unit: TempUnit, seed: u64) -> Self {
        Simulator { unit, seed }
    }
    pub fn sample(&mut self, time_s: f64) -> DeviceSample {
        let _ = (self.unit, self.seed);
        DeviceSample { time_s, et: f64::NAN, bt: f64::NAN }
    }
    pub fn charge_time_s(&self) -> f64 {
        30.0
    }
}

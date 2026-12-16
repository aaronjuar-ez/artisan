//! Profile replay. Port of `artisanlib/simulator.py`.
//!
//! The Python class takes a profile dict. The port takes plain vectors, so this crate
//! does not depend on `artisan-profile`. Each curve is sampled by linear interpolation
//! at a time `tx`, clamped to the first and last point (numpy `interp` behaviour).
//!
//! [`SimulatorDevice`] adds a clock and a speed factor. Profile time advances at
//! `elapsed * speed` seconds from the moment of `connect`, so a 600 s profile at
//! speed 10 replays in 60 s. Tests can drive it with a [`crate::ManualClock`].
//!
//! Unit conversion (C/F) is not done here. The caller passes temperatures already in
//! the unit the logger expects.

use std::time::Duration;

use crate::clock::Clock;
use crate::{from_error_value, ChannelPair, Device, DeviceError, Sample, PY_ERROR_VALUE};

/// Profile curves as plain vectors. Extra arrays are indexed by extra device.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SimulatorProfile {
    pub timex: Vec<f64>,
    pub temp1: Vec<f64>,
    pub temp2: Vec<f64>,
    pub extra_timex: Vec<Vec<f64>>,
    pub extra_temp1: Vec<Vec<f64>>,
    pub extra_temp2: Vec<Vec<f64>>,
}

/// Linear interpolation over `(xs, ys)`, clamped at both ends. `None` for empty or mismatched input or a NaN query.
fn interp(xs: &[f64], ys: &[f64], at: f64) -> Option<f64> {
    if xs.is_empty() || xs.len() != ys.len() || at.is_nan() {
        return None;
    }
    let n = xs.len();
    if at <= xs[0] {
        return Some(ys[0]);
    }
    if at >= xs[n - 1] {
        return Some(ys[n - 1]);
    }
    // First index whose x is greater than `at`; it is at least 1 and at most n-1 here.
    let i = xs.partition_point(|&x| x <= at);
    if i == 0 || i >= n {
        return Some(if i == 0 { ys[0] } else { ys[n - 1] });
    }
    let (x0, x1) = (xs[i - 1], xs[i]);
    let (y0, y1) = (ys[i - 1], ys[i]);
    if x1 == x0 {
        return Some(y0);
    }
    Some(y0 + (y1 - y0) * (at - x0) / (x1 - x0))
}

/// One extra device's curves, all trimmed to the same start as the main curves.
#[derive(Debug, Clone, PartialEq)]
struct ExtraCurves {
    timex: Vec<f64>,
    temp1: Vec<f64>,
    temp2: Vec<f64>,
}

/// Replays a profile at profile time. Does not depend on a clock.
#[derive(Debug, Clone, PartialEq)]
pub struct Simulator {
    timex: Vec<f64>,
    temp1: Vec<f64>,
    temp2: Vec<f64>,
    extras: Vec<ExtraCurves>,
}

impl Simulator {
    /// Builds the replay curves. Like Python's `removeEmptyPrefix`, leading samples whose BT
    /// (`temp2`) is the error value are dropped, and timestamps are shifted so the first kept
    /// sample is at 0 s. If no BT sample is valid, every curve is empty and reads return `None`.
    pub fn new(profile: &SimulatorProfile) -> Self {
        let empty = Self {
            timex: Vec::new(),
            temp1: Vec::new(),
            temp2: Vec::new(),
            extras: Vec::new(),
        };
        let Some(start) = profile.temp2.iter().position(|&t| t != PY_ERROR_VALUE) else {
            return empty;
        };
        let tail =
            |v: &[f64]| -> Vec<f64> { v.get(start..).map(<[f64]>::to_vec).unwrap_or_default() };
        let shift = |mut v: Vec<f64>| -> Vec<f64> {
            if let Some(&first) = v.first() {
                for x in &mut v {
                    *x -= first;
                }
            }
            v
        };
        let extras = profile
            .extra_timex
            .iter()
            .enumerate()
            .map(|(i, timex)| ExtraCurves {
                timex: shift(tail(timex)),
                temp1: tail(profile.extra_temp1.get(i).map_or(&[][..], Vec::as_slice)),
                temp2: tail(profile.extra_temp2.get(i).map_or(&[][..], Vec::as_slice)),
            })
            .collect();
        Self {
            timex: shift(tail(&profile.timex)),
            temp1: tail(&profile.temp1),
            temp2: tail(&profile.temp2),
            extras,
        }
    }

    /// Profile length in seconds (the last kept timestamp), or 0 for an empty profile.
    pub fn duration(&self) -> f64 {
        self.timex.last().copied().unwrap_or(0.0)
    }

    /// Main channels `(et, bt)` at profile time `tx`. Python `read`.
    pub fn read(&self, tx: f64) -> (Option<f64>, Option<f64>) {
        (
            interp(&self.timex, &self.temp1, tx),
            interp(&self.timex, &self.temp2, tx),
        )
    }

    /// Extra device `i` at profile time `tx`, as `(temp2, temp1)`. Python `readextra` returns
    /// this order, which is the reverse of `read`. The order is kept for compatibility.
    pub fn read_extra(&self, i: usize, tx: f64) -> Option<(Option<f64>, Option<f64>)> {
        let e = self.extras.get(i)?;
        Some((
            interp(&e.timex, &e.temp2, tx),
            interp(&e.timex, &e.temp1, tx),
        ))
    }

    /// A full sample at profile time `tx`. The time is `tx`, and the error value maps to `None`.
    pub fn sample(&self, tx: f64) -> Sample {
        let (et, bt) = self.read(tx);
        let extra = (0..self.extras.len())
            .map(|i| {
                let (first, second) = self.read_extra(i, tx).unwrap_or((None, None));
                ChannelPair {
                    first: first.and_then(from_error_value),
                    second: second.and_then(from_error_value),
                }
            })
            .collect();
        Sample {
            time: Some(tx),
            et: et.and_then(from_error_value),
            bt: bt.and_then(from_error_value),
            extra,
        }
    }
}

/// A [`Device`] that replays a [`Simulator`] against an injected clock.
pub struct SimulatorDevice {
    simulator: Simulator,
    clock: Box<dyn Clock>,
    speed: f64,
    started_at: Option<Duration>,
}

impl SimulatorDevice {
    /// `speed` is the profile-seconds per wall-clock second (1.0 is real time). It must be finite and positive.
    pub fn new(
        profile: &SimulatorProfile,
        clock: Box<dyn Clock>,
        speed: f64,
    ) -> Result<Self, DeviceError> {
        if !(speed.is_finite() && speed > 0.0) {
            return Err(DeviceError::Config(
                "simulator speed must be a positive finite number",
            ));
        }
        Ok(Self {
            simulator: Simulator::new(profile),
            clock,
            speed,
            started_at: None,
        })
    }

    /// Current profile time, or `None` when not connected.
    pub fn profile_time(&self) -> Option<f64> {
        let started = self.started_at?;
        Some(self.clock.now().saturating_sub(started).as_secs_f64() * self.speed)
    }

    pub fn simulator(&self) -> &Simulator {
        &self.simulator
    }
}

impl Device for SimulatorDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.started_at = Some(self.clock.now());
        Ok(())
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        let tx = self.profile_time().ok_or(DeviceError::NotConnected)?;
        Ok(self.simulator.sample(tx))
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.started_at = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;

    fn profile() -> SimulatorProfile {
        SimulatorProfile {
            timex: vec![0.0, 10.0, 20.0, 30.0],
            temp1: vec![100.0, 120.0, 140.0, 160.0],
            temp2: vec![50.0, 60.0, 70.0, 80.0],
            ..Default::default()
        }
    }

    fn approx(a: Option<f64>, b: f64) {
        let a = a.expect("expected a value");
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn interpolates_between_points() {
        let s = Simulator::new(&profile());
        let (et, bt) = s.read(15.0);
        approx(et, 130.0);
        approx(bt, 65.0);
    }

    #[test]
    fn exact_points_and_start() {
        let s = Simulator::new(&profile());
        approx(s.read(0.0).0, 100.0);
        approx(s.read(0.0).1, 50.0);
        approx(s.read(20.0).0, 140.0);
    }

    #[test]
    fn clamps_outside_profile_range() {
        let s = Simulator::new(&profile());
        approx(s.read(-5.0).0, 100.0);
        approx(s.read(999.0).0, 160.0);
        approx(s.read(999.0).1, 80.0);
    }

    #[test]
    fn nan_query_yields_none() {
        let s = Simulator::new(&profile());
        assert_eq!(s.read(f64::NAN), (None, None));
    }

    #[test]
    fn empty_profile_reads_none() {
        let s = Simulator::new(&SimulatorProfile::default());
        assert_eq!(s.read(1.0), (None, None));
        assert_eq!(s.duration(), 0.0);
    }

    #[test]
    fn leading_error_values_are_removed_and_time_is_shifted() {
        let p = SimulatorProfile {
            timex: vec![0.0, 5.0, 10.0, 15.0],
            temp1: vec![90.0, 100.0, 110.0, 120.0],
            temp2: vec![-1.0, -1.0, 60.0, 70.0],
            ..Default::default()
        };
        let s = Simulator::new(&p);
        // Kept samples start at index 2, so time 0 maps to the first valid BT sample.
        approx(s.read(0.0).1, 60.0);
        approx(s.read(0.0).0, 110.0);
        approx(s.read(5.0).1, 70.0);
        assert_eq!(s.duration(), 5.0);
    }

    #[test]
    fn all_error_bt_gives_empty_simulator() {
        let p = SimulatorProfile {
            timex: vec![0.0, 1.0],
            temp1: vec![1.0, 2.0],
            temp2: vec![-1.0, -1.0],
            ..Default::default()
        };
        assert_eq!(Simulator::new(&p).read(0.5), (None, None));
    }

    #[test]
    fn mismatched_lengths_yield_none() {
        let p = SimulatorProfile {
            timex: vec![0.0, 1.0, 2.0],
            temp1: vec![1.0, 2.0],
            temp2: vec![1.0, 2.0, 3.0],
            ..Default::default()
        };
        assert_eq!(Simulator::new(&p).read(1.0).0, None);
    }

    #[test]
    fn extra_channels_return_temp2_then_temp1() {
        let p = SimulatorProfile {
            timex: vec![0.0, 10.0, 20.0],
            temp1: vec![100.0, 100.0, 100.0],
            temp2: vec![50.0, 50.0, 50.0],
            extra_timex: vec![vec![0.0, 10.0]],
            extra_temp1: vec![vec![200.0, 220.0]],
            extra_temp2: vec![vec![300.0, 340.0]],
        };
        let s = Simulator::new(&p);
        let (first, second) = s.read_extra(0, 5.0).unwrap();
        approx(first, 320.0); // temp2 comes first
        approx(second, 210.0); // then temp1
        assert!(s.read_extra(1, 5.0).is_none());
    }

    #[test]
    fn extra_timex_is_shifted_independently() {
        let p = SimulatorProfile {
            timex: vec![0.0, 10.0],
            temp1: vec![1.0, 2.0],
            temp2: vec![1.0, 2.0],
            extra_timex: vec![vec![100.0, 110.0]],
            extra_temp1: vec![vec![5.0, 15.0]],
            extra_temp2: vec![vec![5.0, 15.0]],
        };
        let s = Simulator::new(&p);
        approx(s.read_extra(0, 5.0).unwrap().1, 10.0);
    }

    #[test]
    fn sample_maps_error_values_and_sets_time() {
        let p = SimulatorProfile {
            timex: vec![0.0, 10.0],
            temp1: vec![100.0, 100.0],
            temp2: vec![50.0, 50.0],
            extra_timex: vec![vec![0.0, 10.0]],
            extra_temp1: vec![vec![-1.0, -1.0]],
            extra_temp2: vec![vec![20.0, 20.0]],
        };
        let smp = Simulator::new(&p).sample(4.0);
        assert_eq!(smp.time, Some(4.0));
        assert_eq!(smp.et, Some(100.0));
        assert_eq!(smp.bt, Some(50.0));
        assert_eq!(
            smp.extra,
            vec![ChannelPair {
                first: Some(20.0),
                second: None
            }]
        );
    }

    #[test]
    fn device_replays_at_speed_factor() {
        let clock = ManualClock::new();
        let mut dev = SimulatorDevice::new(&profile(), Box::new(clock.clone()), 10.0).unwrap();
        dev.connect().unwrap();
        // 3 wall seconds at speed 10 is 30 profile seconds.
        clock.advance(Duration::from_secs(3));
        let smp = dev.read().unwrap();
        assert_eq!(smp.time, Some(30.0));
        approx(smp.et, 160.0);
        approx(smp.bt, 80.0);
    }

    #[test]
    fn device_clamps_after_profile_end() {
        let clock = ManualClock::new();
        let mut dev = SimulatorDevice::new(&profile(), Box::new(clock.clone()), 1.0).unwrap();
        dev.connect().unwrap();
        clock.advance(Duration::from_secs(500));
        approx(dev.read().unwrap().et, 160.0);
    }

    #[test]
    fn device_requires_connect() {
        let clock = ManualClock::new();
        let mut dev = SimulatorDevice::new(&profile(), Box::new(clock), 1.0).unwrap();
        assert!(matches!(dev.read(), Err(DeviceError::NotConnected)));
        dev.connect().unwrap();
        dev.disconnect().unwrap();
        assert!(matches!(dev.read(), Err(DeviceError::NotConnected)));
    }

    #[test]
    fn device_rejects_bad_speed() {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let clock = ManualClock::new();
            assert!(
                SimulatorDevice::new(&profile(), Box::new(clock), bad).is_err(),
                "speed {bad}"
            );
        }
    }

    #[test]
    fn device_reconnect_restarts_from_zero() {
        let clock = ManualClock::new();
        let mut dev = SimulatorDevice::new(&profile(), Box::new(clock.clone()), 1.0).unwrap();
        dev.connect().unwrap();
        clock.advance(Duration::from_secs(10));
        dev.connect().unwrap();
        assert_eq!(dev.read().unwrap().time, Some(0.0));
    }
}

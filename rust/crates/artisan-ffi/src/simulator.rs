//! Deterministic demo roast. The curve is generated once on a fixed grid (with
//! xorshift noise seeded by `seed`) and replayed by the core
//! `artisan_devices::simulator::Simulator`, which interpolates between grid points,
//! so any sampling rate works.
use crate::{DeviceSample, TempUnit};
use artisan_devices::simulator::{Simulator as Replay, SimulatorProfile};
use artisan_units::{convert_temp, TempUnit as CoreUnit};

/// Seconds of preheated drum before the charge.
const CHARGE_S: f64 = 30.0;
/// Seconds from charge to the turning point.
const TP_S: f64 = 90.0;
/// Grid length; covers the ~12 min roast with margin.
const DURATION_S: f64 = 900.0;
const GRID_S: f64 = 0.5;

pub(crate) struct Simulator {
    replay: Replay,
}

impl Simulator {
    pub fn new(unit: TempUnit, seed: u64) -> Self {
        let mut rng = Xorshift::new(seed);
        let core_unit = match unit {
            TempUnit::Celsius => CoreUnit::C,
            TempUnit::Fahrenheit => CoreUnit::F,
        };
        let n = (DURATION_S / GRID_S) as usize + 1;
        let rows: Vec<(f64, f64, f64)> = (0..n)
            .map(|k| {
                let t = k as f64 * GRID_S;
                let (et, bt) = curve_c(t);
                (t, et + rng.noise(0.1), bt + rng.noise(0.15))
            })
            .collect();
        let convert = |v: f64| convert_temp(v, Some(CoreUnit::C), Some(core_unit));
        let profile = SimulatorProfile {
            timex: rows.iter().map(|r| r.0).collect(),
            temp1: rows.iter().map(|r| convert(r.1)).collect(),
            temp2: rows.iter().map(|r| convert(r.2)).collect(),
            ..Default::default()
        };
        Simulator { replay: Replay::new(&profile) }
    }

    pub fn sample(&mut self, time_s: f64) -> DeviceSample {
        let s = self.replay.sample(time_s);
        DeviceSample {
            time_s,
            et: s.et.unwrap_or(f64::NAN),
            bt: s.bt.unwrap_or(f64::NAN),
        }
    }

    pub fn charge_time_s(&self) -> f64 {
        CHARGE_S
    }
}

/// ET and BT in Celsius at time `t` (seconds since start), without noise.
fn curve_c(t: f64) -> (f64, f64) {
    if t < CHARGE_S {
        return (230.0, 200.0);
    }
    let tau = t - CHARGE_S;
    let bt = if tau < TP_S {
        // Fast drop from the hot drum to the turning point, flattening out at TP.
        let x = 1.0 - tau / TP_S;
        200.0 - 110.0 * (1.0 - x * x)
    } else {
        // Rise with declining RoR: about 150 at +5 min, 195 at +9 min, 211 at +11 min.
        90.0 + 186.0 * (1.0 - (-(tau - TP_S) / 540.0).exp())
    };
    let et = 230.0 - 28.0 * (1.0 - (-tau / 40.0).exp()) + 0.03 * tau;
    (et, bt)
}

struct Xorshift(u64);

impl Xorshift {
    fn new(seed: u64) -> Self {
        let s = seed ^ 0x9E37_79B9_7F4A_7C15;
        Xorshift(if s == 0 { 0x2545_F491_4F6C_DD1D } else { s })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform value in `[-amp, amp]`.
    fn noise(&mut self, amp: f64) -> f64 {
        let u = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        (2.0 * u - 1.0) * amp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_anchors() {
        let (_, bt_tp) = curve_c(CHARGE_S + TP_S);
        assert!((bt_tp - 90.0).abs() < 1e-9);
        let (_, bt5) = curve_c(CHARGE_S + 300.0);
        assert!((bt5 - 150.0).abs() < 2.0, "BT at 5 min = {bt5}");
        let (_, bt9) = curve_c(CHARGE_S + 540.0);
        assert!((bt9 - 196.0).abs() < 2.0, "BT at 9 min = {bt9}");
    }

    #[test]
    fn deterministic_per_seed() {
        let mut a = Simulator::new(TempUnit::Celsius, 7);
        let mut b = Simulator::new(TempUnit::Celsius, 7);
        let mut c = Simulator::new(TempUnit::Celsius, 8);
        let (sa, sb, sc) = (a.sample(100.0), b.sample(100.0), c.sample(100.0));
        assert_eq!(sa, sb);
        assert_ne!(sa.bt, sc.bt);
        assert!(a.sample(f64::NAN).bt.is_nan());
    }
}

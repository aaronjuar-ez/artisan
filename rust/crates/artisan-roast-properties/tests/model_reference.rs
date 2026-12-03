//! Checks the profile load of weights, volumes and densities, the computed weight/volume block,
//! and the volume calculator, against values recorded from the Python sources
//! (tests/reference/gen_model_cases.py).

use artisan_pyliteral::parse;
use artisan_roast_properties::calc::{calc_unit_volume, computed_weight_volume, WeightVolumeState};
use artisan_roast_properties::{RoastProperties, Density};
use artisan_roast_properties::py::format_g;
use artisan_units::float2float_weight_volume;

#[derive(Debug, Clone, Copy)]
pub struct ComputedCase {
    weight: (f64, f64, &'static str),
    volume: (f64, f64, &'static str),
    density: (f64, &'static str, f64, &'static str),
    rdw: f64,
    mg: f64,
    mr: f64,
    pd: i64,
    error: bool,
    values: [Option<f64>; 15],
}

/// (profile repr, current weight unit, current volume unit, error, weight, defects, volume, density, density_roasted, end_weight_est)
type LoadCase = (&'static str, &'static str, &'static str, bool, (f64, f64, &'static str), f64, (f64, f64, &'static str), Dens, Dens, Option<i64>);
/// (density value, unit, per, per unit)
type Dens = (f64, &'static str, f64, &'static str);
/// (weight in, weight unit, unit weight text, unit volume text, volume unit, expected value, expected display)
type ResetCase = (Option<f64>, usize, &'static str, &'static str, usize, Option<f64>, &'static str);

include!("generated/model_cases.rs");

fn density(d: (f64, &str, f64, &str)) -> Density {
    Density { value: d.0, unit: d.1.into(), per: d.2, per_unit: d.3.into() }
}

trait IntoTuple {
    fn into_tuple(self) -> (f64, String, f64, String);
}

impl IntoTuple for Density {
    fn into_tuple(self) -> (f64, String, f64, String) {
        (self.value, self.unit, self.per, self.per_unit)
    }
}

#[test]
fn profile_load_matches_python() {
    let mut failures = Vec::new();
    for (i, (profile_text, cur_w, cur_v, error, weight, defects, volume, dens, dens_r, ew)) in LOAD_CASES.iter().enumerate() {
        let v = parse(profile_text).expect("profile repr parses");
        let map = v.into_str_map().expect("profile is a dict");
        let mut p = RoastProperties::default();
        let res = p.apply_profile(&map, cur_w, cur_v);
        if res.is_err() != *error {
            failures.push(format!("load {i}: error {:?} want {error}", res.err()));
            continue;
        }
        let want_weight = (weight.0, weight.1, weight.2.to_string());
        let want_volume = (volume.0, volume.1, volume.2.to_string());
        if p.weight != want_weight {
            failures.push(format!("load {i}: weight {:?} want {want_weight:?}", p.weight));
        }
        if p.roasted_defects_weight != *defects {
            failures.push(format!("load {i}: defects {} want {defects}", p.roasted_defects_weight));
        }
        if p.volume != want_volume {
            failures.push(format!("load {i}: volume {:?} want {want_volume:?}", p.volume));
        }
        if p.density != density(*dens) {
            failures.push(format!("load {i}: density {:?} want {dens:?}", p.density));
        }
        if p.density_roasted != density(*dens_r) {
            failures.push(format!("load {i}: density_roasted {:?} want {dens_r:?}", p.density_roasted));
        }
        if p.end_weight_est != (ew.unwrap_or(0) != 0) {
            failures.push(format!("load {i}: end_weight_est {} want {ew:?}", p.end_weight_est));
        }
    }
    assert!(failures.is_empty(), "{} load mismatches:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn computed_weight_volume_matches_python() {
    let mut failures = Vec::new();
    for (i, c) in COMPUTED_CASES.iter().enumerate() {
        let s = WeightVolumeState {
            weight: (c.weight.0, c.weight.1, c.weight.2.into()),
            volume: (c.volume.0, c.volume.1, c.volume.2.into()),
            density: density(c.density).into_tuple(),
            roasted_defects_weight: c.rdw,
            moisture_greens: c.mg,
            moisture_roasted: c.mr,
            percent_decimals: c.pd,
        };
        let res = computed_weight_volume(&s);
        if res.is_err() != c.error {
            failures.push(format!("computed {i}: error {:?} want {}", res.err(), c.error));
            continue;
        }
        if c.error {
            continue;
        }
        let r = res.unwrap();
        let got: [Option<f64>; 15] = [
            r.weight_loss,
            r.roast_defects_loss,
            r.volume_gain,
            r.moisture_loss,
            r.organic_loss,
            Some(r.volumein),
            Some(r.volumeout),
            Some(r.weightin),
            Some(r.weightout),
            Some(r.roast_defects_weight),
            r.total_yield,
            r.total_loss,
            r.green_density,
            r.roasted_density,
            r.set_density,
        ];
        for (k, (g, w)) in got.iter().zip(c.values.iter()).enumerate() {
            if *g != *w {
                failures.push(format!("computed {i} key {k}: got {g:?} want {w:?} state {s:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} computed mismatches:\n{}", failures.len(), failures[..failures.len().min(20)].join("\n"));
}

#[test]
fn volume_calculator_matches_python() {
    let mut failures = Vec::new();
    for (i, (weight_in, weight_unit, unit_weight, unit_volume, volume_unit, want, display)) in RESET_CASES.iter().enumerate() {
        let got = calc_unit_volume(*weight_in, *weight_unit, unit_weight, unit_volume, *volume_unit);
        let got_display = got.map(|v| format_g(float2float_weight_volume(v))).unwrap_or_default();
        if got != *want || got_display != *display {
            failures.push(format!("reset {i}: got {got:?} {got_display:?} want {want:?} {display:?}"));
        }
    }
    assert!(failures.is_empty(), "{:?}", failures);
}

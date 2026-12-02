//! Replays the weight, volume, density and moisture part of Python `editGraphDlg.close_OK`
//! (recorded by tests/reference/gen_commit_cases.py) against `RoastEdits::commit`.

use artisan_roast_properties::{CommitContext, EditError, RoastEdits, RoastProperties};

#[derive(Debug, Clone, Copy)]
pub struct Inputs {
    weight_in: &'static str,
    weight_out: &'static str,
    weight_out_ph: &'static str,
    defects: &'static str,
    volume_in: &'static str,
    volume_out: &'static str,
    density_in: &'static str,
    density_out: &'static str,
    moisture_greens: &'static str,
    moisture_roasted: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct CommitExpect {
    error: bool,
    weight: (f64, f64, &'static str),
    rdw: f64,
    end_weight_est: bool,
    last_batchsize: f64,
    volume: (f64, f64, &'static str),
    density: f64,
    density_roasted: f64,
    moisture_greens: f64,
    moisture_roasted: f64,
    weight_in: &'static str,
    weight_out: &'static str,
    defects: &'static str,
    density_in: &'static str,
    density_out: &'static str,
    volume_in: &'static str,
    volume_out: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct CommitCase {
    inputs: Inputs,
    weight_unit: usize,
    volume_unit: usize,
    qmc_weight_unit: usize,
    roasted_defects_mode: bool,
    percent_decimals: i64,
    end_weight_est: bool,
    org_w1: f64,
    last_batchsize: f64,
    roastersize_setup: f64,
    expect: CommitExpect,
}

include!("generated/commit_cases.rs");

const WEIGHT_CAP: [&str; 4] = ["g", "Kg", "lb", "oz"];

#[test]
fn commit_matches_python_close_ok() {
    let mut failures = Vec::new();
    for (idx, c) in COMMIT_CASES.iter().enumerate() {
        let i = c.inputs;
        let mut e = RoastEdits {
            weight_in: i.weight_in.into(),
            weight_out: i.weight_out.into(),
            weight_out_placeholder: i.weight_out_ph.into(),
            defects: i.defects.into(),
            defects_placeholder: String::new(),
            volume_in: i.volume_in.into(),
            volume_out: i.volume_out.into(),
            density_in: i.density_in.into(),
            density_out: i.density_out.into(),
            moisture_greens: i.moisture_greens.into(),
            moisture_roasted: i.moisture_roasted.into(),
            modified_density_in: String::new(),
            labels: Default::default(),
            marks: Default::default(),
            weight_unit: c.weight_unit,
            volume_unit: c.volume_unit,
            qmc_weight_unit: c.qmc_weight_unit,
            roasted_defects_mode: c.roasted_defects_mode,
            percent_decimals: c.percent_decimals,
            end_weight_est: c.end_weight_est,
        };
        let mut p = RoastProperties {
            weight: (0.0, 0.0, WEIGHT_CAP[c.qmc_weight_unit].into()),
            roasted_defects_weight: 0.0,
            end_weight_est: c.end_weight_est,
            ..RoastProperties::default()
        };
        let mut ctx = CommitContext {
            current_weight_unit: WEIGHT_CAP[c.qmc_weight_unit].into(),
            last_batchsize: c.last_batchsize,
            roastersize_setup: c.roastersize_setup,
            org_weight_out: c.org_w1,
        };
        let res: Result<(), EditError> = e.commit(&mut p, &mut ctx);
        let x = c.expect;
        let mut check = |name: &str, got: String, want: String| {
            if got != want {
                failures.push(format!("case {idx} {name}: got {got} want {want} (inputs {:?})", c.inputs));
            }
        };
        check("error", res.is_err().to_string(), x.error.to_string());
        check("weight", format!("{:?}", p.weight), format!("{:?}", (x.weight.0, x.weight.1, x.weight.2.to_string())));
        check("rdw", p.roasted_defects_weight.to_string(), x.rdw.to_string());
        check("end_weight_est", p.end_weight_est.to_string(), x.end_weight_est.to_string());
        check("last_batchsize", ctx.last_batchsize.to_string(), x.last_batchsize.to_string());
        check("volume", format!("{:?}", p.volume), format!("{:?}", (x.volume.0, x.volume.1, x.volume.2.to_string())));
        check("density", p.density.value.to_string(), x.density.to_string());
        check("density_roasted", p.density_roasted.value.to_string(), x.density_roasted.to_string());
        check("moisture_greens", p.moisture_greens.to_string(), x.moisture_greens.to_string());
        check("moisture_roasted", p.moisture_roasted.to_string(), x.moisture_roasted.to_string());
        check("weight_in", e.weight_in.clone(), x.weight_in.into());
        check("weight_out", e.weight_out.clone(), x.weight_out.into());
        check("defects", e.defects.clone(), x.defects.into());
        check("density_in", e.density_in.clone(), x.density_in.into());
        check("density_out", e.density_out.clone(), x.density_out.into());
        check("volume_in", e.volume_in.clone(), x.volume_in.into());
        check("volume_out", e.volume_out.clone(), x.volume_out.into());
    }
    assert!(failures.is_empty(), "{} mismatches, first 20:\n{}", failures.len(), failures[..failures.len().min(20)].join("\n"));
}

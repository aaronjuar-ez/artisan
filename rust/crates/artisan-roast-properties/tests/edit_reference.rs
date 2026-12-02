//! Replays the Python RoastProperties edit handlers (recorded by tests/reference/gen_edit_cases.py)
//! against the Rust port and compares every text field, label, mark and the end-weight flag.

use artisan_roast_properties::{EditEvent, RoastEdits};

#[derive(Debug, Clone, Copy)]
pub enum Event {
    WeightIn,
    WeightOut,
    Defects,
    DensityIn,
    DensityOut,
    VolumeIn,
    VolumeOut,
    CalcDensity,
    VolumePercent,
    Percent,
    DefectPercent,
    Organic,
}

#[derive(Debug, Clone, Copy)]
pub struct Inputs {
    weight_in: &'static str,
    weight_out: &'static str,
    weight_out_ph: &'static str,
    defects: &'static str,
    defects_ph: &'static str,
    volume_in: &'static str,
    volume_out: &'static str,
    density_in: &'static str,
    density_out: &'static str,
    moisture_greens: &'static str,
    moisture_roasted: &'static str,
    modified_density_in: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct Expect {
    error: bool,
    end_weight_est: bool,
    marked_weight_out: bool,
    marked_volume_out: bool,
    marked_density_out: bool,
    marked_moisture_roasted: bool,
    weight_in: &'static str,
    weight_out: &'static str,
    defects: &'static str,
    defects_ph: &'static str,
    density_in: &'static str,
    density_out: &'static str,
    volume_in: &'static str,
    volume_out: &'static str,
    modified_density_in: &'static str,
    weight_percent: &'static str,
    density_percent: &'static str,
    volume_percent: &'static str,
    moisture_percent: &'static str,
    defect_percent: &'static str,
    organic_loss_label: &'static str,
    organic_percent_label: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct EditCase {
    event: Event,
    inputs: Inputs,
    weight_unit: usize,
    volume_unit: usize,
    qmc_weight_unit: usize,
    roasted_defects_mode: bool,
    percent_decimals: i64,
    end_weight_est: bool,
    expect: Expect,
}

include!("generated/edit_cases.rs");

fn map_event(e: Event) -> EditEvent {
    match e {
        Event::WeightIn => EditEvent::WeightIn,
        Event::WeightOut => EditEvent::WeightOut,
        Event::Defects => EditEvent::Defects,
        Event::DensityIn => EditEvent::DensityIn,
        Event::DensityOut => EditEvent::DensityOut,
        Event::VolumeIn => EditEvent::VolumeIn,
        Event::VolumeOut => EditEvent::VolumeOut,
        Event::CalcDensity => EditEvent::CalcDensity,
        Event::VolumePercent => EditEvent::VolumePercent,
        Event::Percent => EditEvent::Percent,
        Event::DefectPercent => EditEvent::DefectPercent,
        Event::Organic => EditEvent::Organic,
    }
}

fn build(c: &EditCase) -> RoastEdits {
    let i = c.inputs;
    let mut e = RoastEdits {
        weight_in: i.weight_in.into(),
        weight_out: i.weight_out.into(),
        weight_out_placeholder: i.weight_out_ph.into(),
        defects: i.defects.into(),
        defects_placeholder: i.defects_ph.into(),
        volume_in: i.volume_in.into(),
        volume_out: i.volume_out.into(),
        density_in: i.density_in.into(),
        density_out: i.density_out.into(),
        moisture_greens: i.moisture_greens.into(),
        moisture_roasted: i.moisture_roasted.into(),
        modified_density_in: i.modified_density_in.into(),
        labels: Default::default(),
        marks: Default::default(),
        weight_unit: c.weight_unit,
        volume_unit: c.volume_unit,
        qmc_weight_unit: c.qmc_weight_unit,
        roasted_defects_mode: c.roasted_defects_mode,
        percent_decimals: c.percent_decimals,
        end_weight_est: c.end_weight_est,
    };
    e.check_moisture_out();
    e
}

#[test]
fn edit_handlers_match_python_reference() {
    let mut failures: Vec<String> = Vec::new();
    for (idx, c) in EDIT_CASES.iter().enumerate() {
        let mut e = build(c);
        let res = e.apply(map_event(c.event));
        let x = c.expect;
        let got_error = res.is_err();
        let checks: [(&str, String, String); 22] = [
            ("error", got_error.to_string(), x.error.to_string()),
            ("end_weight_est", e.end_weight_est.to_string(), x.end_weight_est.to_string()),
            ("marked_weight_out", e.marks.weight_out.to_string(), x.marked_weight_out.to_string()),
            ("marked_volume_out", e.marks.volume_out.to_string(), x.marked_volume_out.to_string()),
            ("marked_density_out", e.marks.density_out.to_string(), x.marked_density_out.to_string()),
            ("marked_moisture_roasted", e.marks.moisture_roasted.to_string(), x.marked_moisture_roasted.to_string()),
            ("weight_in", e.weight_in.clone(), x.weight_in.into()),
            ("weight_out", e.weight_out.clone(), x.weight_out.into()),
            ("defects", e.defects.clone(), x.defects.into()),
            ("defects_ph", e.defects_placeholder.clone(), x.defects_ph.into()),
            ("density_in", e.density_in.clone(), x.density_in.into()),
            ("density_out", e.density_out.clone(), x.density_out.into()),
            ("volume_in", e.volume_in.clone(), x.volume_in.into()),
            ("volume_out", e.volume_out.clone(), x.volume_out.into()),
            ("modified_density_in", e.modified_density_in.clone(), x.modified_density_in.into()),
            ("weight_percent", e.labels.weight_percent.clone(), x.weight_percent.into()),
            ("density_percent", e.labels.density_percent.clone(), x.density_percent.into()),
            ("volume_percent", e.labels.volume_percent.clone(), x.volume_percent.into()),
            ("moisture_percent", e.labels.moisture_percent.clone(), x.moisture_percent.into()),
            ("defect_percent", e.labels.defect_percent.clone(), x.defect_percent.into()),
            ("organic_loss_label", e.labels.organic_loss_label.clone(), x.organic_loss_label.into()),
            ("organic_percent_label", e.labels.organic_percent_label.clone(), x.organic_percent_label.into()),
        ];
        for (name, got, want) in checks {
            if got != want {
                failures.push(format!("case {idx} {:?} {name}: got {got:?} want {want:?} (inputs {:?})", c.event, c.inputs));
            }
        }
    }
    assert!(failures.is_empty(), "{} mismatches, first 20:\n{}", failures.len(), failures[..failures.len().min(20)].join("\n"));
}

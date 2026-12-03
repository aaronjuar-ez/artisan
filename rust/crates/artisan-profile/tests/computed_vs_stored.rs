//! Derived values checked against the `computed` dict the Python app stored in profile1.alog.

use artisan_profile::{AucBegin, ComputedInfo, ComputedOptions, Profile};
use artisan_pyliteral::Value;

fn data(name: &str) -> String {
    format!(
        "{}/../../../src/test/data/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

/// Maps each stored key to our value (as f64). `None` when we do not produce it.
fn ours(c: &ComputedInfo, key: &str) -> Option<f64> {
    let f = |x: Option<f64>| x;
    let i = |x: Option<i64>| x.map(|v| v as f64);
    match key {
        "CHARGE_ET" => f(c.charge_et),
        "CHARGE_BT" => f(c.charge_bt),
        "TP_idx" => i(c.tp_idx),
        "TP_time" => f(c.tp_time),
        "TP_ET" => f(c.tp_et),
        "TP_BT" => f(c.tp_bt),
        "MET" => f(c.met),
        "DRY_time" => f(c.dry_time),
        "DRY_ET" => f(c.dry_et),
        "DRY_BT" => f(c.dry_bt),
        "FCs_time" => f(c.fcs_time),
        "FCs_ET" => f(c.fcs_et),
        "FCs_BT" => f(c.fcs_bt),
        "DROP_time" => f(c.drop_time),
        "DROP_ET" => f(c.drop_et),
        "DROP_BT" => f(c.drop_bt),
        "totaltime" => f(c.totaltime),
        "dryphasetime" => f(c.dryphasetime),
        "midphasetime" => f(c.midphasetime),
        "finishphasetime" => f(c.finishphasetime),
        "dry_phase_ror" => f(c.dry_phase_ror),
        "mid_phase_ror" => f(c.mid_phase_ror),
        "finish_phase_ror" => f(c.finish_phase_ror),
        "total_ror" => f(c.total_ror),
        "fcs_ror" => f(c.fcs_ror),
        "dry_phase_delta_temp" => f(c.dry_phase_delta_temp),
        "mid_phase_delta_temp" => f(c.mid_phase_delta_temp),
        "finish_phase_delta_temp" => f(c.finish_phase_delta_temp),
        "total_ts" => i(c.total_ts),
        "total_ts_ET" => i(c.total_ts_et),
        "total_ts_BT" => i(c.total_ts_bt),
        "AUC" => i(c.auc),
        "AUCbase" => f(c.auc_base),
        "AUCfromeventflag" => i(c.auc_from_event_flag),
        "dry_phase_AUC" => i(c.dry_phase_auc),
        "mid_phase_AUC" => i(c.mid_phase_auc),
        "finish_phase_AUC" => i(c.finish_phase_auc),
        "weight_loss" => f(c.weight_loss),
        "roast_defects_loss" => f(c.roast_defects_loss),
        "total_loss" => f(c.total_loss),
        "volume_gain" => f(c.volume_gain),
        "moisture_loss" => f(c.moisture_loss),
        "organic_loss" => f(c.organic_loss),
        "volumein" => f(c.volume_in),
        "volumeout" => f(c.volume_out),
        "weightin" => f(c.weight_in),
        "weightout" => f(c.weight_out),
        "roast_defects_weight" => f(c.roast_defects_weight),
        "total_yield" => f(c.total_yield),
        "green_density" => f(c.green_density),
        "roasted_density" => f(c.roasted_density),
        "set_density" => f(c.set_density),
        "moisture_greens" => f(c.moisture_greens),
        "moisture_roasted" => f(c.moisture_roasted),
        "ambient_humidity" => f(c.ambient_humidity),
        "ambient_pressure" => f(c.ambient_pressure),
        "ambient_temperature" => f(c.ambient_temperature),
        _ => None,
    }
}

fn stored(p: &Profile) -> Vec<(String, f64)> {
    let Some(Value::Dict(items)) = p.get("computed") else {
        panic!("no computed dict")
    };
    items
        .iter()
        .filter_map(|(k, v)| Some((k.as_str()?.to_owned(), v.as_f64()?)))
        .collect()
}

/// Keys the file cannot support: energy/CO2 accounting, bbp (background profile),
/// similarity (det/dbt) and fcs_ror (needs the live BT rate series).
fn out_of_scope(key: &str) -> bool {
    key.starts_with("BTU_")
        || key.starts_with("CO2_")
        || key.starts_with("KWH_")
        || key.starts_with("bbp_")
        || matches!(key, "det" | "dbt" | "fcs_ror")
}

#[test]
fn stored_values_match_with_stored_settings() {
    let p = Profile::load(data("profile1.alog")).unwrap();
    // The stored profile was computed with AUC from DRY END and the base from BT.
    let opts = ComputedOptions {
        auc_begin: AucBegin::DryEnd,
        auc_base_from_bt: true,
        ..Default::default()
    };
    let c = p.computed_with(&opts);
    let mut matched = 0;
    let mut mismatched = Vec::new();
    let mut missing = Vec::new();
    for (k, v) in stored(&p) {
        match ours(&c, &k) {
            Some(o) if (o - v).abs() < 1e-9 => matched += 1,
            Some(o) => mismatched.push(format!("{k}: stored {v}, ours {o}")),
            None => missing.push(k),
        }
    }
    assert!(
        mismatched.is_empty(),
        "values differ:\n{}",
        mismatched.join("\n")
    );
    let unexpected: Vec<_> = missing.iter().filter(|k| !out_of_scope(k)).collect();
    assert!(
        unexpected.is_empty(),
        "not produced but in scope: {unexpected:?}"
    );
    assert_eq!(matched, 50, "number of stored values reproduced");
}

#[test]
fn default_settings_use_artisan_defaults() {
    let p = Profile::load(data("profile1.alog")).unwrap();
    let c = p.computed_with(&ComputedOptions::default());
    // Default AUC begins at TP with base 100 C: Python's 212 F converted to C.
    assert_eq!(c.auc_base, Some(100.0));
    assert_eq!(c.auc_from_event_flag, Some(0));
    assert!(c.auc.unwrap() > 0);
    assert_eq!(c.tp_idx, Some(884));
    assert_eq!(c.fcs_ror, None);
}

#[test]
fn computed_uses_stored_auc_settings() {
    let p = Profile::load(data("profile1.alog")).unwrap();
    let opts = ComputedOptions::from_stored(&p);
    assert_eq!(opts.auc_begin, AucBegin::DryEnd);
    assert!(opts.auc_base_from_bt);
    let c = p.computed();
    assert_eq!(c.auc, Some(192));
    assert_eq!(c.auc_base, Some(148.0));
}

#[test]
fn phases_from_stored_profile() {
    let p = Profile::load(data("profile1.alog")).unwrap();
    let ph = p.phases().expect("complete roast");
    assert_eq!(ph.total_s, 617.0);
    assert_eq!(ph.drying_s, 258.0);
    assert_eq!(ph.maillard_s, 260.0);
    assert_eq!(ph.development_s, 99.0);
    // 258/617 = 41.8 %, 260/617 = 42.1 %, 99/617 = 16.0 %.
    assert_eq!(
        (ph.drying_pct, ph.maillard_pct, ph.development_pct),
        (42, 42, 16)
    );
}

#[test]
fn phases_none_without_drop() {
    let mut p = Profile::load(data("profile1.alog")).unwrap();
    let mut ti = p.timeindex();
    ti[6] = 0;
    p.set(
        "timeindex",
        Value::List(ti.iter().map(|i| Value::Int(*i)).collect()),
    );
    assert!(p.phases().is_none());
}

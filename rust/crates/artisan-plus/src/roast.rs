//! Maps an Artisan profile to the artisan.plus roast record, ported from `plus/roast.py`.
//!
//! The Python functions read the running application (`config.app_window`) for the
//! temperature mode, the selected store, coffee and blend, the background profile and
//! the file's modification date. Here those are the fields of [`RoastContext`].
//!
//! Zero and empty values are kept out of the record (see [`get_template`]), except
//! where the Python code keeps them. The sync record (the subset compared with the
//! server) is hashed with SHA-256 over Python-style `str()` of each value.

use chrono::Local;
use serde_json::{Map, Value as Json};
use sha2::{Digest, Sha256};

use crate::config;
use crate::py::{json_str, json_truthy, num_of};
use crate::stock::{Blend, BlendIngredient};
use crate::util::{
    add2dict, add_all_num2dict, add_all_temp2dict, add_all_time2dict, add_num2dict, add_ror_temp2dict,
    add_string2dict, add_temp2dict, add_temp_diff2dict, add_time2dict, epoch2iso8601, float2float_min,
    limitnum, local_gmt_offset_secs, TempMode,
};
use crate::util::{limittext as _limittext_unused};
use artisan_pyliteral::Value;

/// Application state that the roast record depends on.
#[derive(Debug, Clone, Default)]
pub struct RoastContext<'a> {
    /// The application's current temperature mode.
    pub app_mode: Option<TempMode>,
    /// Local offset from UTC in seconds, sent as `GMT_offset`.
    pub gmt_offset_secs: i64,
    /// Selected artisan.plus store ID.
    pub plus_store: Option<String>,
    /// Selected coffee ID.
    pub plus_coffee: Option<String>,
    /// Selected blend specification.
    pub plus_blend_spec: Option<Blend>,
    /// The background profile, if one is loaded.
    pub background_profile: Option<&'a Value>,
    /// Modification time (epoch seconds) of the profile file, if it is saved.
    pub file_modified_epoch: Option<f64>,
}

impl RoastContext<'_> {
    /// A context with the current local UTC offset and Celsius mode, and nothing selected.
    #[must_use]
    pub fn new() -> Self {
        Self {
            app_mode: Some(TempMode::C),
            gmt_offset_secs: local_gmt_offset_secs(),
            ..Self::default()
        }
    }

    fn app_mode(&self) -> TempMode {
        self.app_mode.unwrap_or(TempMode::C)
    }
}

/// Temperature mode recorded in a profile (`mode` key). Any value other than `'F'`
/// counts as Celsius, as in the Python `== 'F'` test.
fn profile_mode(bp: &Value) -> Option<TempMode> {
    bp.get("mode").and_then(Value::as_str).map(|m| if m == "F" { TempMode::F } else { TempMode::C })
}

/// Python `getTemplate`: the fields of a profile that go to the server as a roast
/// template. Background profiles keep their own temperature mode.
#[must_use]
pub fn get_template(bp: &Value, background: bool, ctx: &RoastContext<'_>) -> Map<String, Json> {
    let mut d = Map::new();
    let app = ctx.app_mode();
    add_num2dict(bp, "roastbatchnr", &mut d, "batch_number", Some(0.0), Some(65534.0), 0, 1.0);
    add_string2dict(bp, "roastbatchprefix", &mut d, "batch_prefix", 50);
    add_num2dict(bp, "roastbatchpos", &mut d, "batch_pos", Some(0.0), Some(255.0), 0, 1.0);

    if let Some(epoch) = bp.get("roastepoch").and_then(num_of) {
        d.insert("date".into(), Json::String(epoch2iso8601(epoch)));
        if let Some(off) = limitnum(Some(-60000.0), Some(60000.0), Some(ctx.gmt_offset_secs as f64)) {
            d.insert("GMT_offset".into(), Json::from(off as i64));
        }
    }

    if let Some(weight) = bp.get("weight").and_then(Value::as_seq) {
        let unit = weight.get(2).and_then(Value::as_str);
        if let Some(unit_idx) = unit.and_then(weight_unit_index) {
            let to_kg = |v: f64| artisan_units::convert_weight(v, unit_idx, 1).ok();
            // start and end weight in kg; out-of-range values become 0
            if let Some(w_in) = weight.first().and_then(num_of) {
                let w = to_kg(w_in).and_then(|w| limitnum(Some(0.0), Some(65534.0), Some(w)));
                d.insert("start_weight".into(), kg_or_zero(w));
            }
            if let Some(w_out) = weight.get(1).and_then(num_of) {
                let w = to_kg(w_out).and_then(|w| limitnum(Some(0.0), Some(65534.0), Some(w)));
                d.insert("end_weight".into(), kg_or_zero(w));
            }
            if let Some(w_defects) = bp.get("defects_weight").and_then(num_of) {
                let w = to_kg(w_defects).and_then(|w| limitnum(Some(0.0), Some(65534.0), Some(w)));
                d.insert("defects_weight".into(), kg_or_zero(w));
            }
        }
    }

    if let Some(dr) = bp
        .get("density_roasted")
        .and_then(Value::as_seq)
        .and_then(|v| v.first())
        .filter(|v| crate::py::truthy(v))
        .and_then(num_of)
    {
        if let Some(n) = limitnum(Some(0.0), Some(1000.0), Some(dr)) {
            if let Some(j) = float2float_min(Some(n), 1) {
                d.insert("density_roasted".into(), j);
            }
        }
    }

    add2dict(bp, config::UUID_TAG, &mut d, "id");
    add2dict(bp, config::SCHEDULE_UUID_TAG, &mut d, "s_item_id");
    add2dict(bp, config::SCHEDULE_DATE_TAG, &mut d, "s_item_date");
    add_num2dict(bp, "moisture_roasted", &mut d, "moisture", Some(0.0), Some(100.0), 1, 1.0);
    add_string2dict(bp, "title", &mut d, "label", 255);
    add_string2dict(bp, "roastertype", &mut d, "machine", 50);
    add_string2dict(bp, "machinesetup", &mut d, "setup", 50);

    if bp.get("roastersize").is_some_and(|v| num_of(v) != Some(0.0)) {
        add_num2dict(bp, "roastersize", &mut d, "roastersize", Some(0.0), Some(999.0), 1, 1.0);
    }
    if bp.get("roasterheating").is_some_and(|v| num_of(v) != Some(0.0)) {
        add_num2dict(bp, "roasterheating", &mut d, "roasterheating", Some(0.0), Some(999.0), 0, 1.0);
    }

    add_num2dict(bp, "whole_color", &mut d, "whole_color", Some(0.0), Some(255.0), 1, 1.0);
    add_num2dict(bp, "ground_color", &mut d, "ground_color", Some(0.0), Some(255.0), 1, 1.0);
    if d.contains_key("whole_color") || d.contains_key("ground_color") {
        add_string2dict(bp, "color_system", &mut d, "color_system", 25);
    }

    let mode = if background { profile_mode(bp) } else { None };
    add_temp2dict(bp, "ambientTemp", &mut d, "temperature", mode, app);
    add_num2dict(bp, "ambient_pressure", &mut d, "pressure", Some(800.0), Some(1200.0), 1, 1.0);
    add_num2dict(bp, "ambient_humidity", &mut d, "humidity", Some(0.0), Some(100.0), 1, 1.0);

    if let Some(cp) = bp.get("computed") {
        // Python aborts the rest of this block on an error (for example a zero
        // totaltime), so AUC is not added in that case. Mirrored by the early return.
        let _ = computed_template(cp, bp, background, app, &mut d);
    }
    d
}

/// The `computed` part of [`get_template`]. Returns `Err` where Python raises.
fn computed_template(cp: &Value, bp: &Value, background: bool, app: TempMode, d: &mut Map<String, Json>) -> Result<(), ()> {
    add_all_temp2dict(
        cp,
        d,
        &[
            ("CHARGE_ET", "charge_temp_ET"),
            ("CHARGE_BT", "charge_temp"),
            ("TP_BT", "TP_temp"),
            ("DRY_BT", "DRY_temp"),
            ("FCs_BT", "FCs_temp"),
            ("FCe_BT", "FCe_temp"),
            ("DROP_BT", "drop_temp"),
            ("DROP_ET", "drop_temp_ET"),
        ],
        app,
    );
    add_all_time2dict(
        cp,
        d,
        &[
            ("CHARGE_time", "charge_time"),
            ("TP_time", "TP_time"),
            ("DRY_time", "DRY_time"),
            ("FCs_time", "FCs_time"),
            ("FCe_time", "FCe_time"),
            ("DROP_time", "drop_time"),
        ],
    );
    if cp.get("fcs_ror").is_some() {
        let mode = if background { profile_mode(bp) } else { None };
        add_ror_temp2dict(cp, "fcs_ror", d, "FCs_RoR", mode, app);
    }
    if cp.get("finishphasetime").is_some() {
        add_time2dict(cp, "finishphasetime", d, "DEV_time");
        if let Some(total) = cp.get("totaltime") {
            let finish = cp.get("finishphasetime").and_then(num_of).ok_or(())?;
            let total = num_of(total).ok_or(())?;
            if total == 0.0 {
                return Err(());
            }
            let ratio = float2float_min(Some(finish / total * 100.0), 1).and_then(|j| j.as_f64());
            if let Some(v) = limitnum(Some(0.0), Some(100.0), ratio) {
                d.insert("DEV_ratio".into(), crate::py::number_json(v));
            }
        }
    }
    add_num2dict(cp, "AUC", d, "AUC", Some(0.0), Some(10000.0), 0, 1.0);
    add_temp2dict(cp, "AUCbase", d, "AUC_base", None, app);
    Ok(())
}

fn weight_unit_index(unit: &str) -> Option<isize> {
    artisan_units::WEIGHT_UNITS.iter().position(|u| *u == unit).and_then(|i| isize::try_from(i).ok())
}

fn kg_or_zero(w: Option<f64>) -> Json {
    match w.and_then(|w| float2float_min(Some(w), 4)) {
        Some(j) => j,
        None => Json::from(0),
    }
}

/// Python `getRoast`: the roast record of the current profile.
///
/// Returns an empty map if `profile` is not a dict, as the Python code does on error.
#[must_use]
pub fn get_roast(profile: &Value, ctx: &RoastContext<'_>) -> Map<String, Json> {
    if !matches!(profile, Value::Dict(_)) {
        return Map::new();
    }
    let p = profile;
    let app = ctx.app_mode();
    let mut d = get_template(p, false, ctx);

    if let Some(id) = d.remove("id") {
        d.insert("roast_id".into(), id);
    }
    match d.remove("start_weight") {
        Some(w) => d.insert("amount".into(), w),
        None => d.insert("amount".into(), Json::from(0)),
    };

    if let Some(est) = p.get("end_weight_est") {
        d.insert("end_weight_est".into(), est.to_json());
    }

    if let Some(cp) = p.get("computed") {
        if cp.get("det").is_some() {
            add_temp_diff2dict(cp, "det", &mut d, "CM_ETD", app);
        }
        if cp.get("dbt").is_some() {
            add_temp_diff2dict(cp, "dbt", &mut d, "CM_BTD", app);
        }
        add_all_num2dict(
            cp,
            &mut d,
            &[
                ("BTU_ELEC", "BTU_ELEC"),
                ("BTU_LPG", "BTU_LPG"),
                ("BTU_NG", "BTU_NG"),
                ("BTU_roast", "BTU_roast"),
                ("BTU_preheat", "BTU_preheat"),
                ("BTU_bbp", "BTU_bbp"),
                ("BTU_cooling", "BTU_cooling"),
                ("BTU_batch", "BTU_batch"),
            ],
            None,
            None,
            1,
            1.0,
        );
        // CO2 is forwarded in kg (Artisan keeps g).
        add_all_num2dict(
            cp,
            &mut d,
            &[
                ("CO2_roast", "CO2_roast"),
                ("CO2_preheat", "CO2_preheat"),
                ("CO2_bbp", "CO2_bbp"),
                ("CO2_cooling", "CO2_cooling"),
                ("CO2_batch", "CO2_batch"),
            ],
            None,
            None,
            3,
            1.0 / 1000.0,
        );
    }

    let location = ctx.plus_store.as_deref().filter(|s| !s.is_empty()).map(|s| Json::String(s.to_owned()));
    let coffee = ctx.plus_coffee.as_deref().filter(|s| !s.is_empty()).map(|s| Json::String(s.to_owned()));
    let blend = if ctx.plus_blend_spec.is_some() && ctx.plus_coffee.is_none() {
        trim_blend_spec(ctx.plus_blend_spec.as_ref()).and_then(|b| serde_json::to_value(b).ok())
    } else {
        None
    };
    // a location is only meaningful together with a coffee or a blend
    let location = if coffee.is_none() && blend.is_none() { None } else { location };
    d.insert("location".into(), location.unwrap_or(Json::Null));
    d.insert("coffee".into(), coffee.unwrap_or(Json::Null));
    d.insert("blend".into(), blend.unwrap_or(Json::Null));

    add_string2dict(p, "roastingnotes", &mut d, "notes", 1023);
    add_string2dict(p, "cuppingnotes", &mut d, "cupping_notes", 1023);

    if let Some(flavors) = p.get("flavors") {
        let correction = p.get("flavors_total_correction").and_then(num_of).unwrap_or(0.0);
        if let Some(values) = flavors.as_seq().map(|s| s.iter().map(num_of).collect::<Option<Vec<f64>>>()) {
            if let Some(values) = values {
                let score = flavor_chart_score(&values, correction);
                if let Some(j) = float2float_min(Some(score), 2) {
                    if j.as_f64() != Some(50.0) {
                        d.insert("cupping_score".into(), j);
                    }
                }
            }
        }
    }

    if let Some(bp) = ctx.background_profile {
        d.insert("template".into(), Json::Object(get_template(bp, true, ctx)));
    }

    if let Some(mod_epoch) = ctx.file_modified_epoch {
        d.insert("modified_at".into(), Json::String(epoch2iso8601(mod_epoch)));
    }
    d
}

/// Python `calcFlavorChartScoreFromFlavors`: the cupping score (0 to 100) for the
/// given flavor ratings. Empty ratings give the default 50.
#[must_use]
pub fn flavor_chart_score(flavors: &[f64], total_correction: f64) -> f64 {
    if flavors.is_empty() {
        return 50.0;
    }
    let sum: f64 = flavors.iter().sum();
    let mean = sum / flavors.len() as f64;
    mean * 10.0 + total_correction
}

/// Python `setFlavorChartScore`: the flavor ratings (one per flavor, `n` of them) that
/// give `value` as the overall score. Values outside `(0, 100]` mean the default 50.
#[must_use]
pub fn flavors_for_score(value: f64, n: usize) -> Vec<f64> {
    let value = if value <= 0.0 || value > 100.0 { 50.0 } else { value };
    vec![value / 10.0; n]
}

// Sync record attributes

/// Attributes whose zero value is dropped from the record, and which are synced both
/// ways.
pub const SYNC_RECORD_ZERO_SUPPRESSED_SYNCED: [&str; 6] =
    ["density_roasted", "batch_number", "batch_pos", "whole_color", "ground_color", "moisture"];

/// Attributes whose zero value is dropped, sent to the server but never received back.
///
/// Mirrors `roast.py`. A comma is missing after `'roasterheating'` in the Python list,
/// so Python joins it with `'BTU_ELEC'`. The joined name is kept here so that the
/// attribute list and hashes match Python.
pub const SYNC_RECORD_ZERO_SUPPRESSED_UNSYNCED: [&str; 19] = [
    "temperature",
    "pressure",
    "humidity",
    "roastersize",
    "roasterheatingBTU_ELEC",
    "BTU_LPG",
    "BTU_NG",
    "BTU_roast",
    "BTU_preheat",
    "BTU_bbp",
    "BTU_cooling",
    "BTU_batch",
    "CO2_roast",
    "CO2_preheat",
    "CO2_bbp",
    "CO2_cooling",
    "CO2_batch",
    "",
    "",
];

/// Attributes dropped when their value is 50 (the default cupping score).
pub const SYNC_RECORD_FIFTY_SUPPRESSED: [&str; 1] = ["cupping_score"];

/// Attributes dropped when their value is the empty string.
pub const SYNC_RECORD_EMPTY_STRING_SUPPRESSED: [&str; 6] =
    ["label", "batch_prefix", "color_system", "machine", "notes", "cupping_notes"];

/// Attributes always sent, even when empty or zero.
pub const SYNC_RECORD_NON_SUPPRESSED: [&str; 9] =
    ["roast_id", "location", "coffee", "blend", "amount", "end_weight", "end_weight_est", "defects_weight", "s_item_id"];

/// Zero-suppressed attributes, synced and unsynced.
#[must_use]
pub fn sync_record_zero_suppressed() -> Vec<&'static str> {
    SYNC_RECORD_ZERO_SUPPRESSED_SYNCED
        .iter()
        .chain(SYNC_RECORD_ZERO_SUPPRESSED_UNSYNCED.iter())
        .copied()
        .filter(|s| !s.is_empty())
        .collect()
}

/// All roast record attributes that take part in the sync record, in hash order.
#[must_use]
pub fn sync_record_attributes() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SYNC_RECORD_NON_SUPPRESSED.to_vec();
    v.extend(sync_record_zero_suppressed());
    v.extend(SYNC_RECORD_FIFTY_SUPPRESSED);
    v.extend(SYNC_RECORD_EMPTY_STRING_SUPPRESSED);
    v
}

/// Python `trimBlendSpec`: the part of a blend that goes to the server.
///
/// `None` if the blend has no label, no ingredients, an ingredient without a coffee
/// or with a ratio not above zero, or ratios that do not sum to at most 1.0001.
#[must_use]
pub fn trim_blend_spec(spec: Option<&Blend>) -> Option<Blend> {
    let spec = spec?;
    if spec.label.is_empty() || spec.ingredients.is_empty() {
        return None;
    }
    let mut res_ingredients = Vec::with_capacity(spec.ingredients.len());
    for i in &spec.ingredients {
        if i.coffee.is_empty() || i.ratio <= 0.0 {
            return None;
        }
        res_ingredients.push(BlendIngredient {
            coffee: i.coffee.clone(),
            ratio: i.ratio,
            ratio_num: i.ratio_num,
            ratio_denom: i.ratio_denom,
            ..BlendIngredient::default()
        });
    }
    let sum: f64 = res_ingredients.iter().map(|i| i.ratio).sum();
    if sum > 0.0 && sum <= 1.0001 {
        Some(Blend { label: spec.label.clone(), ingredients: res_ingredients, ..Blend::default() })
    } else {
        None
    }
}

/// Python `getSyncRecord`: the sync attributes of `record`, and their SHA-256 hash.
///
/// The hash covers the values in [`sync_record_attributes`] order, each as Python
/// `str()` writes it, with no separators.
#[must_use]
pub fn get_sync_record(record: &Map<String, Json>) -> (Map<String, Json>, String) {
    let mut sync = Map::new();
    let mut hasher = Sha256::new();
    for a in sync_record_attributes() {
        if let Some(v) = record.get(a) {
            sync.insert(a.to_owned(), v.clone());
            hasher.update(json_str(v).as_bytes());
        }
    }
    let digest = hasher.finalize();
    (sync, digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether a JSON value is truthy, as in Python. Re-exported for the sync module.
pub(crate) fn is_set(v: &Json) -> bool {
    json_truthy(v)
}

/// The local timezone name, for diagnostics. Not used in the record.
#[must_use]
pub fn local_zone_name() -> String {
    Local::now().format("%Z").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::py::number_json;
    use indexmap::IndexMap;
    use serde_json::json;

    fn dict(pairs: Vec<(&str, Value)>) -> Value {
        let map: IndexMap<String, Value> = pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        Value::from_str_map(map)
    }

    fn ctx() -> RoastContext<'static> {
        RoastContext { app_mode: Some(TempMode::C), gmt_offset_secs: 3600, ..RoastContext::default() }
    }

    fn sample_profile() -> Value {
        dict(vec![
            ("roastbatchnr", Value::Int(42)),
            ("roastbatchprefix", Value::Str("TEST".into())),
            ("roastbatchpos", Value::Int(1)),
            ("title", Value::Str("Test Roast".into())),
            ("roastertype", Value::Str("Test Roaster".into())),
            ("machinesetup", Value::Str("Standard Setup".into())),
            ("roastingnotes", Value::Str("Test notes".into())),
            ("cuppingnotes", Value::Str("Great cupping".into())),
            ("ambientTemp", Value::Float(22.5)),
            ("ambient_pressure", Value::Int(1013)),
            ("ambient_humidity", Value::Int(65)),
            ("moisture_roasted", Value::Float(11.5)),
            ("whole_color", Value::Int(85)),
            ("ground_color", Value::Int(90)),
            ("color_system", Value::Str("Agtron".into())),
            ("mode", Value::Str("C".into())),
            ("roastepoch", Value::Float(1_672_531_200.0)),
            ("weight", Value::List(vec![Value::Float(1000.0), Value::Float(850.0), Value::Str("g".into())])),
            ("defects_weight", Value::Float(10.0)),
            ("density_roasted", Value::List(vec![Value::Float(400.0)])),
            ("roastersize", Value::Float(5.0)),
            ("roasterheating", Value::Str("Gas".into())),
            ("flavors", Value::List(vec![Value::Int(75), Value::Int(80), Value::Int(70), Value::Int(85)])),
            ("flavors_total_correction", Value::Float(0.0)),
            ("computed", dict(vec![
                ("CHARGE_ET", Value::Float(180.0)),
                ("CHARGE_BT", Value::Float(175.0)),
                ("TP_BT", Value::Float(195.0)),
                ("DRY_BT", Value::Float(160.0)),
                ("FCs_BT", Value::Float(205.0)),
                ("FCe_BT", Value::Float(215.0)),
                ("DROP_BT", Value::Float(220.0)),
                ("DROP_ET", Value::Float(225.0)),
                ("TP_time", Value::Float(120.0)),
                ("DRY_time", Value::Float(300.0)),
                ("FCs_time", Value::Float(480.0)),
                ("FCe_time", Value::Float(540.0)),
                ("DROP_time", Value::Float(600.0)),
                ("fcs_ror", Value::Float(2.5)),
                ("finishphasetime", Value::Float(300.0)),
                ("totaltime", Value::Float(600.0)),
                ("det", Value::Float(5.0)),
                ("dbt", Value::Float(3.0)),
                ("BTU_ELEC", Value::Float(1500.0)),
                ("BTU_batch", Value::Float(2000.0)),
                ("CO2_batch", Value::Float(2500.0)),
                ("AUC", Value::Float(123.4)),
                ("AUCbase", Value::Float(100.0)),
            ])),
            ("uuid_placeholder", Value::None),
            ("roastUUID", Value::Str("roast-1".into())),
            ("scheduleID", Value::Str("item-9".into())),
            ("scheduleDate", Value::Str("2026-01-02".into())),
        ])
    }

    fn blend(parts: &[(&str, f64)]) -> Blend {
        Blend {
            label: "Espresso".into(),
            ingredients: parts
                .iter()
                .map(|(c, r)| BlendIngredient { coffee: (*c).into(), ratio: *r, ..BlendIngredient::default() })
                .collect(),
            ..Blend::default()
        }
    }

    // TemplateGeneration

    #[test]
    fn template_maps_basic_fields() {
        let d = get_template(&sample_profile(), false, &ctx());
        assert_eq!(d["batch_number"], json!(42));
        assert_eq!(d["batch_prefix"], json!("TEST"));
        assert_eq!(d["batch_pos"], json!(1));
        assert_eq!(d["label"], json!("Test Roast"));
        assert_eq!(d["machine"], json!("Test Roaster"));
        assert_eq!(d["setup"], json!("Standard Setup"));
        assert_eq!(d["notes"], json!("Test notes"));
        assert_eq!(d["cupping_notes"], json!("Great cupping"));
        assert_eq!(d["moisture"], json!(11.5));
        assert_eq!(d["whole_color"], json!(85));
        assert_eq!(d["ground_color"], json!(90));
        assert_eq!(d["color_system"], json!("Agtron"));
        assert_eq!(d["pressure"], json!(1013));
        assert_eq!(d["humidity"], json!(65));
        assert_eq!(d["temperature"], json!(22.5));
    }

    #[test]
    fn template_converts_dates_and_offsets() {
        let d = get_template(&sample_profile(), false, &ctx());
        assert_eq!(d["date"], json!("2023-01-01T00:00:00.000Z"));
        assert_eq!(d["GMT_offset"], json!(3600));
    }

    #[test]
    fn template_converts_weights_to_kg() {
        let d = get_template(&sample_profile(), false, &ctx());
        assert_eq!(d["start_weight"], json!(1));
        assert_eq!(d["end_weight"], json!(0.85));
        assert_eq!(d["defects_weight"], json!(0.01));
    }

    #[test]
    fn template_converts_pound_weights() {
        let bp = dict(vec![("weight", Value::List(vec![Value::Float(2.0), Value::Float(1.0), Value::Str("lb".into())]))]);
        let d = get_template(&bp, false, &ctx());
        assert_eq!(d["start_weight"], json!(0.9072));
        assert_eq!(d["end_weight"], json!(0.4536));
    }

    #[test]
    fn template_zero_weight_out_of_range_becomes_zero() {
        let bp = dict(vec![("weight", Value::List(vec![Value::Float(-5.0), Value::Float(1.0), Value::Str("g".into())]))]);
        let d = get_template(&bp, false, &ctx());
        assert_eq!(d["start_weight"], json!(0));
        assert_eq!(d["end_weight"], json!(0.001));
    }

    #[test]
    fn template_density_and_ratio_conversions() {
        let d = get_template(&sample_profile(), false, &ctx());
        assert_eq!(d["density_roasted"], json!(400));
        assert_eq!(d["DEV_time"], json!(300));
        assert_eq!(d["DEV_ratio"], json!(50));
        assert_eq!(d["FCs_RoR"], json!(2.5));
        assert_eq!(d["AUC"], json!(123));
        assert_eq!(d["AUC_base"], json!(100));
    }

    #[test]
    fn template_temperatures_follow_profile_and_app_mode() {
        let d = get_template(&sample_profile(), false, &ctx());
        assert_eq!(d["charge_temp"], json!(175));
        assert_eq!(d["drop_temp_ET"], json!(225));
        assert_eq!(d["TP_temp"], json!(195));
    }

    #[test]
    fn template_fahrenheit_app_mode_converts_temperatures() {
        let c = RoastContext { app_mode: Some(TempMode::F), ..RoastContext::default() };
        let bp = dict(vec![("computed", dict(vec![("CHARGE_BT", Value::Float(212.0))]))]);
        let d = get_template(&bp, false, &c);
        assert_eq!(d["charge_temp"], json!(100));
    }

    #[test]
    fn template_background_keeps_its_own_mode() {
        let bp = dict(vec![("mode", Value::Str("F".into())), ("ambientTemp", Value::Float(212.0))]);
        let main = get_template(&bp, false, &ctx());
        assert_eq!(main["temperature"], json!(212));
        let background = get_template(&bp, true, &ctx());
        assert_eq!(background["temperature"], json!(100));
    }

    #[test]
    fn template_drops_zero_and_empty_values() {
        let bp = dict(vec![
            ("roastbatchnr", Value::Int(0)),
            ("title", Value::Str(String::new())),
            ("roastersize", Value::Int(0)),
            ("moisture_roasted", Value::Float(0.0)),
        ]);
        let d = get_template(&bp, false, &ctx());
        assert!(!d.contains_key("batch_number"));
        assert!(!d.contains_key("label"));
        assert!(!d.contains_key("roastersize"));
        assert!(!d.contains_key("moisture"));
    }

    #[test]
    fn template_ignores_non_numeric_roaster_heating() {
        let d = get_template(&sample_profile(), false, &ctx());
        assert!(!d.contains_key("roasterheating"));
    }

    #[test]
    fn template_without_computed_has_no_computed_fields() {
        let bp = dict(vec![("title", Value::Str("Test".into()))]);
        let d = get_template(&bp, false, &ctx());
        assert!(!d.contains_key("charge_temp"));
        assert_eq!(d["label"], json!("Test"));
    }

    #[test]
    fn template_zero_total_time_aborts_auc() {
        let bp = dict(vec![(
            "computed",
            dict(vec![
                ("finishphasetime", Value::Float(120.0)),
                ("totaltime", Value::Float(0.0)),
                ("AUC", Value::Float(50.0)),
            ]),
        )]);
        let d = get_template(&bp, false, &ctx());
        assert!(d.contains_key("DEV_time"));
        assert!(!d.contains_key("DEV_ratio"));
        assert!(!d.contains_key("AUC"), "Python raises here and skips the rest");
    }

    #[test]
    fn template_roast_ids_and_schedule_are_copied() {
        let d = get_template(&sample_profile(), false, &ctx());
        assert_eq!(d["id"], json!("roast-1"));
        assert_eq!(d["s_item_id"], json!("item-9"));
        assert_eq!(d["s_item_date"], json!("2026-01-02"));
    }

    // getRoast

    #[test]
    fn roast_record_renames_and_sets_amount() {
        let c = ctx();
        let r = get_roast(&sample_profile(), &c);
        assert_eq!(r["roast_id"], json!("roast-1"));
        assert!(!r.contains_key("id"));
        assert_eq!(r["amount"], json!(1));
        assert!(!r.contains_key("start_weight"));
    }

    #[test]
    fn roast_record_amount_defaults_to_zero() {
        let r = get_roast(&dict(vec![("title", Value::Str("x".into()))]), &ctx());
        assert_eq!(r["amount"], json!(0));
    }

    #[test]
    fn roast_record_computes_cupping_score_and_drops_default() {
        let r = get_roast(&sample_profile(), &ctx());
        assert_eq!(r["cupping_score"], json!(77.5));
        let bp = dict(vec![("flavors", Value::List(vec![Value::Int(5), Value::Int(5)]))]);
        let r = get_roast(&bp, &ctx());
        assert!(!r.contains_key("cupping_score"), "50 is the default and is dropped");
    }

    #[test]
    fn flavor_chart_score_matches_python() {
        assert_eq!(flavor_chart_score(&[], 0.0), 50.0);
        assert!((flavor_chart_score(&[7.5, 8.0, 7.0, 8.5], 0.0) - 77.5).abs() < 1e-9);
        assert!((flavor_chart_score(&[5.0], 2.0) - 52.0).abs() < 1e-9);
    }

    #[test]
    fn flavors_for_score_clamps_to_default() {
        assert_eq!(flavors_for_score(80.0, 2), vec![8.0, 8.0]);
        assert_eq!(flavors_for_score(0.0, 1), vec![5.0]);
        assert_eq!(flavors_for_score(150.0, 1), vec![5.0]);
    }

    #[test]
    fn roast_record_location_coffee_and_blend_selection() {
        let mut c = ctx();
        c.plus_store = Some("store1".into());
        c.plus_coffee = Some("coffee123".into());
        let r = get_roast(&sample_profile(), &c);
        assert_eq!(r["location"], json!("store1"));
        assert_eq!(r["coffee"], json!("coffee123"));
        assert_eq!(r["blend"], Json::Null);

        let mut c = ctx();
        c.plus_store = Some("store1".into());
        c.plus_blend_spec = Some(blend(&[("coffee1", 0.5), ("coffee2", 0.5)]));
        let r = get_roast(&sample_profile(), &c);
        assert_eq!(r["coffee"], Json::Null);
        assert_eq!(r["blend"]["label"], json!("Espresso"));
        assert_eq!(r["location"], json!("store1"));
    }

    #[test]
    fn roast_record_clears_location_without_coffee_or_blend() {
        let mut c = ctx();
        c.plus_store = Some("store123".into());
        let r = get_roast(&sample_profile(), &c);
        assert_eq!(r["location"], Json::Null);
        assert_eq!(r["coffee"], Json::Null);
        assert_eq!(r["blend"], Json::Null);
    }

    #[test]
    fn roast_record_blend_ignored_when_coffee_is_set() {
        let mut c = ctx();
        c.plus_coffee = Some("coffee1".into());
        c.plus_blend_spec = Some(blend(&[("coffee1", 0.5), ("coffee2", 0.5)]));
        let r = get_roast(&sample_profile(), &c);
        assert_eq!(r["blend"], Json::Null);
    }

    #[test]
    fn roast_record_includes_energy_and_co2_in_kg() {
        let r = get_roast(&sample_profile(), &ctx());
        assert_eq!(r["BTU_ELEC"], json!(1500));
        assert_eq!(r["BTU_batch"], json!(2000));
        assert_eq!(r["CO2_batch"], json!(2.5));
        assert_eq!(r["CM_ETD"], json!(5));
        assert_eq!(r["CM_BTD"], json!(3));
    }

    #[test]
    fn roast_record_end_weight_est_and_background_template() {
        let bg = dict(vec![("title", Value::Str("Background".into()))]);
        let profile = dict(vec![
            ("end_weight_est", Value::Bool(true)),
            ("title", Value::Str("Main".into())),
        ]);
        let mut c = ctx();
        c.background_profile = Some(&bg);
        let r = get_roast(&profile, &c);
        assert_eq!(r["end_weight_est"], json!(true));
        assert_eq!(r["template"]["label"], json!("Background"));
    }

    #[test]
    fn roast_record_modified_at_from_file_mtime() {
        let mut c = ctx();
        c.file_modified_epoch = Some(1_234_567_890.0);
        let r = get_roast(&sample_profile(), &c);
        assert_eq!(r["modified_at"], json!("2009-02-13T23:31:30.000Z"));
        let r = get_roast(&sample_profile(), &ctx());
        assert!(!r.contains_key("modified_at"));
    }

    #[test]
    fn roast_record_not_a_dict_is_empty() {
        assert!(get_roast(&Value::Int(1), &ctx()).is_empty());
    }

    // TrimBlendSpec

    #[test]
    fn trim_keeps_label_and_ingredient_fields() {
        let spec = Blend {
            label: "Test Blend".into(),
            ingredients: vec![
                BlendIngredient { coffee: "coffee123".into(), ratio: 0.6, ratio_num: Some(3), ratio_denom: Some(5), label: Some("x".into()), ..BlendIngredient::default() },
                BlendIngredient { coffee: "coffee456".into(), ratio: 0.4, ratio_num: Some(2), ratio_denom: Some(5), ..BlendIngredient::default() },
            ],
            hr_id: Some("blend-id".into()),
            ..Blend::default()
        };
        let t = trim_blend_spec(Some(&spec)).unwrap();
        assert_eq!(t.label, "Test Blend");
        assert_eq!(t.ingredients.len(), 2);
        assert_eq!(t.ingredients[0].coffee, "coffee123");
        assert_eq!(t.ingredients[0].ratio, 0.6);
        assert_eq!(t.ingredients[0].ratio_num, Some(3));
        assert_eq!(t.ingredients[0].ratio_denom, Some(5));
        assert_eq!(t.ingredients[0].label, None, "extra fields are removed");
        assert_eq!(t.hr_id, None);
        let j = serde_json::to_value(&t).unwrap();
        assert!(j.get("hr_id").is_none());
    }

    #[test]
    fn trim_rejects_invalid_blends() {
        assert!(trim_blend_spec(None).is_none());
        let no_label = Blend { label: String::new(), ..blend(&[("a", 0.5), ("b", 0.5)]) };
        assert!(trim_blend_spec(Some(&no_label)).is_none());
        let empty_coffee = blend(&[("", 0.5), ("b", 0.5)]);
        assert!(trim_blend_spec(Some(&empty_coffee)).is_none());
        let zero_ratio = blend(&[("a", 0.0), ("b", 1.0)]);
        assert!(trim_blend_spec(Some(&zero_ratio)).is_none());
        let too_much = blend(&[("a", 0.7), ("b", 0.7)]);
        assert!(trim_blend_spec(Some(&too_much)).is_none());
        let no_ingredients = Blend { ingredients: vec![], ..blend(&[]) };
        assert!(trim_blend_spec(Some(&no_ingredients)).is_none());
    }

    // Sync record

    #[test]
    fn sync_record_keeps_only_sync_attributes() {
        let record = json!({
            "roast_id": "roast123", "location": "store456", "coffee": "coffee789",
            "amount": 1000, "batch_number": 42, "label": "Test Roast",
            "notes": "Test notes", "random_field": "value", "another_field": 123,
        });
        let (sync, hash) = get_sync_record(record.as_object().unwrap());
        for key in ["roast_id", "location", "coffee", "amount", "batch_number", "label", "notes"] {
            assert!(sync.contains_key(key), "{key}");
        }
        assert!(!sync.contains_key("random_field"));
        assert!(!sync.contains_key("another_field"));
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn sync_record_hash_is_stable_and_sensitive() {
        let a = json!({"roast_id": "roast123", "amount": 1000, "batch_number": 42});
        let b = json!({"roast_id": "roast456", "amount": 1000});
        let (sa1, ha1) = get_sync_record(a.as_object().unwrap());
        let (sa2, ha2) = get_sync_record(a.as_object().unwrap());
        assert_eq!(ha1, ha2);
        assert_eq!(sa1, sa2);
        let (sb, hb) = get_sync_record(b.as_object().unwrap());
        assert_ne!(ha1, hb);
        assert_ne!(sa1, sb);
    }

    #[test]
    fn sync_record_hash_matches_python_str_hashing() {
        // sha256("roast1" + "1000") with Python str() of each value
        let r = json!({"roast_id": "roast1", "amount": 1000});
        let (_, h) = get_sync_record(r.as_object().unwrap());
        let mut hasher = Sha256::new();
        hasher.update(b"roast11000");
        let expect: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(h, expect);
    }

    #[test]
    fn sync_attribute_lists_match_python() {
        assert_eq!(SYNC_RECORD_NON_SUPPRESSED.len(), 9);
        assert!(sync_record_zero_suppressed().contains(&"moisture"));
        assert!(sync_record_zero_suppressed().contains(&"CO2_batch"));
        assert!(!sync_record_zero_suppressed().contains(&"roasterheating"));
        assert!(sync_record_attributes().contains(&"cupping_score"));
        assert!(!sync_record_attributes().contains(&"BTU_ELEC"));
        let _ = number_json(1.0);
        assert!(is_set(&json!(1)));
        assert!(!local_zone_name().is_empty());
    }
}

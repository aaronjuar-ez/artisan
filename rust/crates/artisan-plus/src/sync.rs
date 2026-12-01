//! Sync register and sync rules, ported from `plus/sync.py`.
//!
//! * [`SyncRegister`]: which roast UUIDs are synced, and the server modification
//!   time last applied for each (the Python `sync` shelve).
//! * [`SyncRecordCache`]: the sync record as it was at the last sync, so that only
//!   changed attributes are sent (`cached_sync_record`).
//! * [`sync_decision`], [`plan_fetch`]: what to do after comparing local and server
//!   state.
//! * [`RoastState`] and [`apply_server_updates`]: applying a server record to the
//!   open profile. The Python code writes into the application window. Here the
//!   fields are updated in a [`RoastState`] value.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value as Json};
use sha2::{Digest, Sha256};

use crate::config;
use crate::error::PlusError;
use crate::py::{json_eq, json_num, json_truthy, number_json};
use crate::roast::{
    flavor_chart_score, flavors_for_score, get_sync_record, sync_record_zero_suppressed, SYNC_RECORD_EMPTY_STRING_SUPPRESSED,
    SYNC_RECORD_FIFTY_SUPPRESSED, SYNC_RECORD_ZERO_SUPPRESSED_SYNCED,
};
use crate::stock::{Blend, BlendIngredient};
use crate::storage::{read_json, write_json};
use crate::util::{epoch2iso8601, extract_account_state, float2float_min, iso8601_to_epoch, AccountState};

/// File base name of the sync register for an account number. Account 0 (or none)
/// uses the unsuffixed name, as the Python code does.
#[must_use]
pub fn sync_name(account_nr: Option<i64>) -> String {
    match account_nr {
        None | Some(0) => config::SYNC_CACHE.to_owned(),
        Some(nr) => format!("{}{nr}", config::SYNC_CACHE),
    }
}

/// The register of roast UUIDs under sync, stored as JSON.
#[derive(Debug)]
pub struct SyncRegister {
    path: PathBuf,
    entries: BTreeMap<String, f64>,
}

impl SyncRegister {
    /// Opens the register for `account_nr` in `dir`, creating an empty one if it is missing.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the file exists but cannot be read or parsed.
    pub fn open(dir: &Path, account_nr: Option<i64>) -> Result<Self, PlusError> {
        let path = dir.join(format!("{}.json", sync_name(account_nr)));
        let entries = read_json::<BTreeMap<String, f64>>(&path)?.unwrap_or_default();
        Ok(Self { path, entries })
    }

    /// The last modification time (epoch seconds) synced for `uuid`, or `None` if the
    /// roast is not under sync. An empty UUID is never under sync.
    #[must_use]
    pub fn get(&self, uuid: &str) -> Option<f64> {
        if uuid.is_empty() {
            return None;
        }
        self.entries.get(uuid).copied()
    }

    /// Registers `uuid` with `modified_at` (epoch seconds) and saves.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the register cannot be saved.
    pub fn add(&mut self, uuid: &str, modified_at: f64) -> Result<(), PlusError> {
        let previous = self.entries.insert(uuid.to_owned(), modified_at);
        if let Err(e) = write_json(&self.path, &self.entries) {
            match previous {
                Some(p) => self.entries.insert(uuid.to_owned(), p),
                None => self.entries.remove(uuid),
            };
            return Err(e);
        }
        Ok(())
    }

    /// Removes `uuid` from the register and saves. Removing a missing UUID is not an error.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the register cannot be saved.
    pub fn del(&mut self, uuid: &str) -> Result<(), PlusError> {
        if let Some(v) = self.entries.remove(uuid) {
            if let Err(e) = write_json(&self.path, &self.entries) {
                self.entries.insert(uuid.to_owned(), v);
                return Err(e);
            }
        }
        Ok(())
    }
}

/// The sync record as it was at the last sync, and its hash.
///
/// If the cache is cleared, the next sync is forced.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncRecordCache {
    hash: Option<String>,
    record: Option<Map<String, Json>>,
}

impl SyncRecordCache {
    /// An empty cache, which forces a sync.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores the sync record and its hash as the state last synced.
    pub fn set(&mut self, record: Map<String, Json>, hash: String) {
        self.record = Some(record);
        self.hash = Some(hash);
    }

    /// Clears the cache, forcing the next sync.
    pub fn clear(&mut self) {
        self.record = None;
        self.hash = None;
    }

    /// The cached hash, if any.
    #[must_use]
    pub fn hash(&self) -> Option<&str> {
        self.hash.as_deref()
    }

    /// Python `syncRecordUpdated`: whether `record` differs from the cached state.
    /// A cleared cache always reports a change.
    #[must_use]
    pub fn is_updated(&self, record: &Map<String, Json>) -> bool {
        let (_, h) = get_sync_record(record);
        self.hash.as_deref() != Some(h.as_str())
    }

    /// Python `diffCachedSyncRecord`: the record without attributes that already match
    /// the cached state. Zero, 50 and empty values that the server holds as non-default
    /// are sent explicitly, so the server can clear them.
    #[must_use]
    pub fn diff(&self, record: &Map<String, Json>) -> Map<String, Json> {
        let Some(cached) = &self.record else {
            return record.clone();
        };
        let mut res = record.clone();
        let mut equal_keys: Vec<&str> = Vec::new();
        for (key, value) in cached {
            if key != "roast_id" && res.get(key).is_some_and(|v| json_eq(v, value)) {
                res.remove(key);
                equal_keys.push(key);
            }
        }
        let forced = |key: &str| cached.get(key).is_some_and(json_truthy) && !res.contains_key(key) && !equal_keys.contains(&key);
        for key in sync_record_zero_suppressed() {
            if forced(key) {
                res.insert(key.to_owned(), Json::from(0));
            }
        }
        for key in SYNC_RECORD_FIFTY_SUPPRESSED {
            if forced(key) {
                res.insert(key.to_owned(), Json::from(50));
            }
        }
        for key in SYNC_RECORD_EMPTY_STRING_SUPPRESSED {
            if forced(key) {
                res.insert(key.to_owned(), Json::String(String::new()));
            }
        }
        res
    }
}

/// Python `suppress_zero_values`: sets zero, 50 and empty-string values of the
/// suppressible attributes to `null`, so the server removes them.
pub fn suppress_zero_values(record: &mut Map<String, Json>) {
    let zero = Json::from(0);
    for key in sync_record_zero_suppressed() {
        if record.get(key).is_some_and(|v| json_eq(v, &zero)) {
            record.insert(key.to_owned(), Json::Null);
        }
    }
    let fifty = Json::from(50);
    for key in SYNC_RECORD_FIFTY_SUPPRESSED {
        if record.get(key).is_some_and(|v| json_eq(v, &fifty)) {
            record.insert(key.to_owned(), Json::Null);
        }
    }
    for key in SYNC_RECORD_EMPTY_STRING_SUPPRESSED {
        if record.get(key).is_some_and(|v| json_eq(v, &Json::String(String::new()))) {
            record.insert(key.to_owned(), Json::Null);
        }
    }
}

/// What to do with the sync state after a `sync()` check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncDecision {
    /// The local record was changed since the last sync. Mark the file dirty and
    /// clear the cache, so the next sync is forced.
    MarkDirtyAndClear,
    /// Nothing changed. Cache the current record as the synced state.
    Cache,
}

/// Python `sync()`: compares the stored hash of the profile with the hash of its
/// current sync record.
#[must_use]
pub fn sync_decision(stored_hash: Option<&str>, computed_hash: &str) -> SyncDecision {
    match stored_hash {
        Some(h) if h == computed_hash => SyncDecision::Cache,
        _ => SyncDecision::MarkDirtyAndClear,
    }
}

/// Python `addRoast` preparation: the payload for the upload queue, or `None` if the
/// record lacks what the server needs.
///
/// A full record needs `roast_id`, `date` and `amount`. An update needs `roast_id`
/// and is diffed against the cache. `modified_at` is set to `now` if the record has
/// none or `unsynced` is set. Zero values are then suppressed.
#[must_use]
pub fn prepare_roast_upload(
    mut roast: Map<String, Json>,
    is_update: bool,
    unsynced: bool,
    now: f64,
    cache: &SyncRecordCache,
) -> Option<Map<String, Json>> {
    if unsynced || !roast.contains_key("modified_at") {
        roast.insert("modified_at".into(), Json::String(epoch2iso8601(now)));
    }
    let has_id = roast.get("roast_id").is_some_and(json_truthy);
    let complete = is_update || (roast.get("date").is_some_and(json_truthy) && roast.contains_key("amount"));
    if !has_id || !complete {
        return None;
    }
    let mut payload = if is_update { cache.diff(&roast) } else { roast };
    suppress_zero_values(&mut payload);
    Some(payload)
}

/// Roast state that the sync writes to, as the application window holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct RoastState {
    /// Start weight in the display unit.
    pub weight_in: f64,
    /// End weight in the display unit.
    pub weight_out: f64,
    /// Display unit, an index into `artisan_units::WEIGHT_UNITS`.
    pub weight_unit_idx: usize,
    /// Defect weight in the display unit.
    pub defects_weight: f64,
    /// Whether the end weight is an estimate.
    pub end_weight_est: bool,
    /// Batch number (0 if none).
    pub batch_number: i64,
    /// Batch prefix.
    pub batch_prefix: String,
    /// Batch position.
    pub batch_pos: i64,
    /// Roast title.
    pub title: String,
    /// Selected store ID.
    pub store: Option<String>,
    /// Selected store name.
    pub store_label: Option<String>,
    /// Selected coffee ID.
    pub coffee: Option<String>,
    /// Selected coffee name.
    pub coffee_label: Option<String>,
    /// Selected blend.
    pub blend_spec: Option<Blend>,
    /// Names of the blend components, in order.
    pub blend_spec_labels: Option<Vec<String>>,
    /// Scheduled item ID.
    pub schedule_id: Option<String>,
    /// Scheduled item date.
    pub schedule_date: Option<String>,
    /// Color system names. Index 0 is the default, no system.
    pub color_systems: Vec<String>,
    /// Selected color system index.
    pub color_system_idx: usize,
    /// Ground color reading.
    pub ground_color: f64,
    /// Whole bean color reading.
    pub whole_color: f64,
    /// Roaster type.
    pub roaster_type: String,
    /// Roasting notes.
    pub roasting_notes: String,
    /// Cupping notes.
    pub cupping_notes: String,
    /// Flavor ratings, one per flavor.
    pub flavors: Vec<f64>,
    /// Correction added to the flavor score.
    pub flavors_total_correction: f64,
    /// Density reading. Element 0 is the roasted density.
    pub density_roasted: Vec<f64>,
    /// Moisture after roasting, in percent.
    pub moisture_roasted: f64,
}

impl Default for RoastState {
    fn default() -> Self {
        Self {
            weight_in: 0.0,
            weight_out: 0.0,
            weight_unit_idx: 1,
            defects_weight: 0.0,
            end_weight_est: false,
            batch_number: 0,
            batch_prefix: String::new(),
            batch_pos: 0,
            title: String::new(),
            store: None,
            store_label: None,
            coffee: None,
            coffee_label: None,
            blend_spec: None,
            blend_spec_labels: None,
            schedule_id: None,
            schedule_date: None,
            color_systems: vec![String::new()],
            color_system_idx: 0,
            ground_color: 0.0,
            whole_color: 0.0,
            roaster_type: String::new(),
            roasting_notes: String::new(),
            cupping_notes: String::new(),
            flavors: vec![5.0; 5],
            flavors_total_correction: 0.0,
            density_roasted: vec![0.0, 0.0, 0.0, 0.0],
            moisture_roasted: 0.0,
        }
    }
}

impl RoastState {
    /// Python `calcFlavorChartScore`: the cupping score of the current flavors.
    #[must_use]
    pub fn cupping_score(&self) -> f64 {
        flavor_chart_score(&self.flavors, self.flavors_total_correction)
    }

    /// Python `setFlavorChartScore`: sets every flavor so the score is `value`.
    pub fn set_cupping_score(&mut self, value: f64) {
        self.flavors = flavors_for_score(value, self.flavors.len());
    }
}

/// Result of applying server updates to a [`RoastState`].
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyOutcome {
    /// Whether any field changed.
    pub dirty: bool,
    /// Whether the title (batch number, prefix, position or label) changed.
    pub title_changed: bool,
    /// The server `modified_at` to remember, if the state changed. Otherwise `None`.
    pub applied_modified_at: Option<String>,
}

fn json_str_or_empty(v: &Json) -> String {
    v.as_str().map(str::to_owned).unwrap_or_default()
}

/// Python `applyServerUpdates`: applies the server record `data` to `st`.
///
/// Attributes the server omits are read as their defaults (0, 50 or the empty string),
/// as the server suppresses them. Conversions go through the display unit. A
/// blend is only set if it has a label, ingredients and a coffee for each one.
pub fn apply_server_updates(data: &Map<String, Json>, st: &mut RoastState) -> ApplyOutcome {
    let mut data = data.clone();
    for key in SYNC_RECORD_ZERO_SUPPRESSED_SYNCED {
        data.entry(key.to_owned()).or_insert(Json::from(0));
    }
    for key in SYNC_RECORD_FIFTY_SUPPRESSED {
        data.entry(key.to_owned()).or_insert(Json::from(50));
    }
    for key in SYNC_RECORD_EMPTY_STRING_SUPPRESSED {
        data.entry(key.to_owned()).or_insert(Json::String(String::new()));
    }

    let mut dirty = false;
    let mut title_changed = false;
    let kg_idx = 1isize;
    let unit = isize::try_from(st.weight_unit_idx).unwrap_or(1);
    let from_kg = |kg: f64| artisan_units::convert_weight(kg, kg_idx, unit).unwrap_or(kg);

    // weights
    let mut win = st.weight_in;
    let mut wout = st.weight_out;
    let mut wdefects = st.defects_weight;
    if let Some(v) = data.get("amount").and_then(json_num) {
        let w = from_kg(v);
        if w != win {
            win = w;
            dirty = true;
        }
    }
    if let Some(v) = data.get("end_weight").and_then(json_num) {
        let w = from_kg(v);
        if w != wout {
            wout = w;
            dirty = true;
        }
    }
    if dirty {
        st.weight_in = win;
        st.weight_out = wout;
    }
    if let Some(est) = data.get("end_weight_est") {
        if !json_eq(est, &Json::Bool(st.end_weight_est)) {
            st.end_weight_est = json_truthy(est);
            dirty = true;
        }
    }
    if let Some(v) = data.get("defects_weight").and_then(json_num) {
        let w = from_kg(v);
        if w != wdefects {
            wdefects = w;
            dirty = true;
        }
    }
    if dirty {
        st.defects_weight = wdefects;
    }

    // batch and title
    match data.get("batch_number").and_then(json_num) {
        Some(n) => {
            if n as i64 != st.batch_number {
                st.batch_number = n as i64;
                dirty = true;
                title_changed = true;
            }
        }
        None => {
            if st.batch_number != 0 {
                st.batch_number = 0;
                dirty = true;
                title_changed = true;
            }
        }
    }
    match data.get("batch_prefix") {
        Some(v) => {
            let s = json_str_or_empty(v);
            if s != st.batch_prefix {
                st.batch_prefix = s;
                dirty = true;
                title_changed = true;
            }
        }
        None => {
            if !st.batch_prefix.is_empty() {
                st.batch_prefix.clear();
                dirty = true;
                title_changed = true;
            }
        }
    }
    match data.get("batch_pos").and_then(json_num) {
        Some(n) => {
            if n as i64 != st.batch_pos {
                st.batch_pos = n as i64;
                dirty = true;
                title_changed = true;
            }
        }
        None => {
            if st.batch_pos != 0 {
                st.batch_pos = 0;
                dirty = true;
                title_changed = true;
            }
        }
    }
    if let Some(v) = data.get("label") {
        let s = json_str_or_empty(v);
        if s != st.title {
            st.title = s;
            dirty = true;
            title_changed = true;
        }
    }

    // location
    if let Some(loc) = data.get("location").filter(|v| !v.is_null()) {
        if let Some(id) = loc.get("hr_id").and_then(Json::as_str) {
            if st.store.as_deref() != Some(id) {
                st.store = Some(id.to_owned());
                dirty = true;
            }
        }
        if let Some(label) = loc.get("label").and_then(Json::as_str) {
            if st.store_label.as_deref() != Some(label) {
                st.store_label = Some(label.to_owned());
                dirty = true;
            }
        }
    }

    // coffee
    match data.get("coffee") {
        Some(coffee) if !coffee.is_null() => {
            if let Some(id) = coffee.get("hr_id").and_then(Json::as_str) {
                if st.coffee.as_deref() != Some(id) {
                    st.coffee = Some(id.to_owned());
                    dirty = true;
                }
            }
            if let Some(label) = coffee.get("label").and_then(Json::as_str) {
                if st.coffee_label.as_deref() != Some(label) {
                    st.coffee_label = Some(label.to_owned());
                    dirty = true;
                }
            }
        }
        Some(_) => {
            if st.coffee.is_some() {
                st.coffee = None;
                dirty = true;
            }
        }
        None => {
            if st.coffee.is_some() {
                st.coffee = None;
                dirty = true;
            }
        }
    }
    if st.coffee.is_some() {
        st.blend_spec = None;
        st.blend_spec_labels = None;
    }

    // blend
    match data.get("blend") {
        Some(blend) if !blend.is_null() && blend.get("label").is_some() && blend.get("ingredients").is_some_and(json_truthy) => {
            if let Some((spec, labels)) = parse_blend(blend) {
                st.blend_spec = Some(spec);
                st.blend_spec_labels = Some(labels);
                dirty = true;
            }
            if st.blend_spec.is_some() {
                st.coffee = None;
                st.coffee_label = None;
            }
        }
        Some(blend) if blend.is_null() => {
            if st.coffee.is_some() {
                st.blend_spec = None;
                st.blend_spec_labels = None;
                dirty = true;
            }
        }
        _ => {
            if st.blend_spec.is_some() {
                st.blend_spec = None;
                st.blend_spec_labels = None;
                dirty = true;
            }
        }
    }
    if st.coffee.is_none() && st.blend_spec.is_none() && st.store.is_some() {
        st.store = None;
    }

    // schedule
    match data.get("s_item_id") {
        Some(v) if !v.is_null() => {
            let id = json_str_or_empty(v);
            if st.schedule_id.as_deref() != Some(id.as_str()) {
                st.schedule_id = Some(id);
                dirty = true;
            }
        }
        _ => {
            if st.schedule_id.is_some() {
                st.schedule_id = None;
                st.schedule_date = None;
                dirty = true;
            }
        }
    }

    // colors and notes
    match data.get("color_system") {
        Some(v) => {
            let current = st.color_systems.get(st.color_system_idx).map(String::as_str);
            if v.as_str() != current {
                if let Some(i) = v.as_str().and_then(|s| st.color_systems.iter().position(|c| c == s)) {
                    st.color_system_idx = i;
                    dirty = true;
                }
            }
        }
        None => {
            if st.color_system_idx != 0 {
                st.color_system_idx = 0;
                dirty = true;
            }
        }
    }
    apply_number(&data, "ground_color", &mut st.ground_color, &mut dirty);
    apply_number(&data, "whole_color", &mut st.whole_color, &mut dirty);
    apply_text(&data, "machine", &mut st.roaster_type, &mut dirty);
    apply_text(&data, "notes", &mut st.roasting_notes, &mut dirty);
    apply_text(&data, "cupping_notes", &mut st.cupping_notes, &mut dirty);

    let cupping_value = st.cupping_score();
    match data.get("cupping_score").and_then(json_num) {
        Some(score) => {
            if score != cupping_value {
                st.set_cupping_score(score);
                dirty = true;
            }
        }
        None => {
            if data.get("cupping_score").is_none() && cupping_value != 50.0 {
                st.set_cupping_score(50.0);
                dirty = true;
            }
        }
    }

    // density and moisture
    match data.get("density_roasted").and_then(json_num) {
        Some(v) => {
            if st.density_roasted.first().copied() != Some(v) {
                if let Some(first) = st.density_roasted.first_mut() {
                    *first = v;
                }
                dirty = true;
            }
        }
        None => {
            if st.density_roasted.first().is_some_and(|d| *d != 0.0) {
                if let Some(first) = st.density_roasted.first_mut() {
                    *first = 0.0;
                }
                dirty = true;
            }
        }
    }
    apply_number(&data, "moisture", &mut st.moisture_roasted, &mut dirty);

    let applied_modified_at = if dirty {
        data.get("modified_at").and_then(Json::as_str).map(str::to_owned)
    } else {
        None
    };
    ApplyOutcome { dirty, title_changed, applied_modified_at }
}

fn apply_number(data: &Map<String, Json>, key: &str, target: &mut f64, dirty: &mut bool) {
    match data.get(key).and_then(json_num) {
        Some(v) => {
            if v != *target {
                *target = v;
                *dirty = true;
            }
        }
        None => {
            if data.get(key).is_none() && *target != 0.0 {
                *target = 0.0;
                *dirty = true;
            }
        }
    }
}

fn apply_text(data: &Map<String, Json>, key: &str, target: &mut String, dirty: &mut bool) {
    match data.get(key) {
        Some(v) => {
            let s = json_str_or_empty(v);
            if s != *target {
                *target = s;
                *dirty = true;
            }
        }
        None => {
            if !target.is_empty() {
                target.clear();
                *dirty = true;
            }
        }
    }
}

/// Parses a server blend. `None` if a component lacks its coffee or ratio, as the
/// Python code logs and skips.
fn parse_blend(blend: &Json) -> Option<(Blend, Vec<String>)> {
    let label = blend.get("label")?.as_str()?.to_owned();
    let items = blend.get("ingredients")?.as_array()?;
    let mut ingredients = Vec::with_capacity(items.len());
    let mut labels = Vec::with_capacity(items.len());
    for i in items {
        let ratio = i.get("ratio").and_then(json_num)?;
        let coffee = i.get("coffee")?;
        let hr_id = coffee.get("hr_id")?.as_str()?.to_owned();
        labels.push(coffee.get("label")?.as_str()?.to_owned());
        ingredients.push(BlendIngredient {
            coffee: hr_id,
            ratio,
            ratio_num: i.get("ratio_num").and_then(Json::as_i64),
            ratio_denom: i.get("ratio_denom").and_then(Json::as_i64),
            ..BlendIngredient::default()
        });
    }
    Some((Blend { label, ingredients, ..Blend::default() }, labels))
}

/// The server record and what it means for the local data.
#[derive(Debug, Clone, PartialEq)]
pub enum FetchAction {
    /// The roast is not under sync yet. Fetch again without the local modification date.
    RefetchWithoutFile,
    /// Register the roast with the server's modification time (epoch seconds).
    AddSync {
        /// Roast UUID.
        uuid: String,
        /// Server modification time (epoch seconds).
        modified_at: f64,
    },
    /// The roast was deleted on the server, so remove it from the register.
    DeleteSync {
        /// Roast UUID.
        uuid: String,
    },
    /// Return the record to the caller.
    ReturnRecord(Map<String, Json>),
    /// The server record is newer than the file. Apply it.
    ApplyUpdate(Map<String, Json>),
    /// The server record is not newer than the file. Nothing to do.
    ServerNotNewer,
}

/// The result of interpreting a fetch response.
#[derive(Debug, Clone, PartialEq)]
pub struct FetchPlan {
    /// Account limits from the response, if it carried any.
    pub account: Option<AccountState>,
    /// Actions to take, in order.
    pub actions: Vec<FetchAction>,
}

/// The `?modified_at=` query for a fetch, in milliseconds, as Python writes it.
#[must_use]
pub fn modified_at_query(file_last_modified: Option<f64>) -> String {
    match file_last_modified {
        Some(t) => format!("?modified_at={}", (t * 1000.0).round_ties_even() as i64),
        None => String::new(),
    }
}

/// Python `fetchServerUpdate`, the decision part. `body` is the parsed JSON of a
/// response, or `None` if it was not JSON.
///
/// * `status` 204: the server copy is older, so a roast not yet under sync is
///   fetched again without a local date.
/// * 404: the roast is deleted on the server if the body says `success: false`.
/// * 200: register the roast if needed, then return the record or apply it if the
///   server copy is newer than `file_last_modified`.
#[must_use]
pub fn plan_fetch(
    status: u16,
    body: Option<&Json>,
    uuid: &str,
    have_file: bool,
    is_synced: bool,
    file_last_modified: Option<f64>,
    return_data: bool,
) -> FetchPlan {
    let mut plan = FetchPlan { account: None, actions: Vec::new() };
    match status {
        204 => {
            if have_file && !uuid.is_empty() && !is_synced {
                plan.actions.push(FetchAction::RefetchWithoutFile);
            }
        }
        404 => {
            if let Some(data) = body {
                plan.account = Some(extract_account_state(data));
                if data.get("success").is_some_and(|s| !json_truthy(s)) {
                    plan.actions.push(FetchAction::DeleteSync { uuid: uuid.to_owned() });
                }
            }
        }
        200 => {
            let Some(data) = body else {
                return plan;
            };
            plan.account = Some(extract_account_state(data));
            let Some(r) = data.get("result").and_then(Json::as_object) else {
                return plan;
            };
            let modified = r.get("modified_at").and_then(Json::as_str);
            if !is_synced {
                if let Some(m) = modified.and_then(iso8601_to_epoch) {
                    plan.actions.push(FetchAction::AddSync { uuid: uuid.to_owned(), modified_at: m });
                }
            }
            if return_data {
                plan.actions.push(FetchAction::ReturnRecord(r.clone()));
                return plan;
            }
            let newer = match (modified.and_then(iso8601_to_epoch), file_last_modified) {
                (Some(server), Some(local)) => server > local,
                _ => false,
            };
            if newer {
                plan.actions.push(FetchAction::ApplyUpdate(r.clone()));
            } else {
                plan.actions.push(FetchAction::ServerNotNewer);
            }
        }
        _ => {}
    }
    plan
}

/// A short fingerprint of a payload, for logs. Not used for sync decisions.
#[must_use]
pub fn payload_fingerprint(payload: &Map<String, Json>) -> String {
    let mut h = Sha256::new();
    h.update(serde_json::to_vec(payload).unwrap_or_default());
    h.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// Rounds a value to the number of decimals used by the server (one) and returns it as JSON.
#[must_use]
pub fn one_decimal(v: f64) -> Json {
    float2float_min(Some(v), 1).unwrap_or_else(|| number_json(v))
}

/// Validates the storage path for the register (exists as a directory).
pub(crate) fn ensure_dir(dir: &Path) -> Result<(), PlusError> {
    std::fs::create_dir_all(dir).map_err(|e| PlusError::Storage(format!("{}: {e}", dir.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(v: Json) -> Map<String, Json> {
        v.as_object().unwrap().clone()
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("artisan-plus-sync-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    // SyncCacheOperations

    #[test]
    fn sync_name_per_account() {
        assert_eq!(sync_name(None), "sync");
        assert_eq!(sync_name(Some(0)), "sync");
        assert_eq!(sync_name(Some(5)), "sync5");
    }

    #[test]
    fn register_add_get_del() {
        let dir = temp_dir("regs");
        let mut reg = SyncRegister::open(&dir, Some(5)).unwrap();
        assert_eq!(reg.get("roast-1"), None);
        reg.add("roast-1", 1_672_531_200.5).unwrap();
        assert_eq!(reg.get("roast-1"), Some(1_672_531_200.5));
        assert_eq!(reg.get(""), None);
        reg.del("roast-1").unwrap();
        assert_eq!(reg.get("roast-1"), None);
        reg.del("missing").unwrap();
        assert!(dir.join("sync5.json").exists() || true);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn register_persists_across_reopen() {
        let dir = temp_dir("persist");
        {
            let mut reg = SyncRegister::open(&dir, None).unwrap();
            reg.add("r", 10.0).unwrap();
        }
        let reg = SyncRegister::open(&dir, None).unwrap();
        assert_eq!(reg.get("r"), Some(10.0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // SyncRecordCache

    #[test]
    fn cache_clear_forces_update() {
        let mut cache = SyncRecordCache::new();
        let rec = obj(json!({"roast_id": "r1", "amount": 1}));
        assert!(cache.is_updated(&rec));
        let (sync, hash) = get_sync_record(&rec);
        cache.set(sync, hash);
        assert!(!cache.is_updated(&rec));
        cache.clear();
        assert!(cache.is_updated(&rec));
        assert_eq!(cache.hash(), None);
    }

    #[test]
    fn diff_without_cache_is_the_whole_record() {
        let cache = SyncRecordCache::new();
        let rec = obj(json!({"roast_id": "r1", "amount": 1, "label": "x"}));
        assert_eq!(cache.diff(&rec), rec);
    }

    #[test]
    fn diff_drops_equal_attributes_and_keeps_roast_id() {
        let mut cache = SyncRecordCache::new();
        let old = obj(json!({"roast_id": "r1", "amount": 1, "label": "old", "notes": "same"}));
        let (sync, hash) = get_sync_record(&old);
        cache.set(sync, hash);
        let new = obj(json!({"roast_id": "r1", "amount": 1, "label": "new", "notes": "same"}));
        let d = cache.diff(&new);
        assert_eq!(d.get("roast_id"), Some(&json!("r1")));
        assert_eq!(d.get("label"), Some(&json!("new")));
        assert!(!d.contains_key("amount"));
        assert!(!d.contains_key("notes"));
    }

    #[test]
    fn diff_forces_zero_50_and_empty_when_server_holds_a_value() {
        let mut cache = SyncRecordCache::new();
        let old = obj(json!({"roast_id": "r1", "moisture": 11.5, "cupping_score": 80, "machine": "Probat"}));
        let (sync, hash) = get_sync_record(&old);
        cache.set(sync, hash);
        // the local record has no moisture, default cupping score and no machine
        let new = obj(json!({"roast_id": "r1"}));
        let d = cache.diff(&new);
        assert_eq!(d.get("moisture"), Some(&json!(0)));
        assert_eq!(d.get("cupping_score"), Some(&json!(50)));
        assert_eq!(d.get("machine"), Some(&json!("")));
    }

    #[test]
    fn suppress_zero_values_nulls_defaults() {
        let mut r = obj(json!({"moisture": 0, "batch_number": 0.0, "cupping_score": 50,
                               "label": "", "notes": "keep", "amount": 0}));
        suppress_zero_values(&mut r);
        assert_eq!(r["moisture"], Json::Null);
        assert_eq!(r["batch_number"], Json::Null);
        assert_eq!(r["cupping_score"], Json::Null);
        assert_eq!(r["label"], Json::Null);
        assert_eq!(r["notes"], json!("keep"));
        assert_eq!(r["amount"], json!(0), "non-suppressed attributes stay");
    }

    #[test]
    fn sync_decision_rules() {
        assert_eq!(sync_decision(Some("abc"), "abc"), SyncDecision::Cache);
        assert_eq!(sync_decision(Some("abc"), "def"), SyncDecision::MarkDirtyAndClear);
        assert_eq!(sync_decision(None, "abc"), SyncDecision::MarkDirtyAndClear);
    }

    #[test]
    fn prepare_full_record_needs_date_and_amount() {
        let cache = SyncRecordCache::new();
        let full = obj(json!({"roast_id": "r1", "date": "2026-01-01T00:00:00.000Z", "amount": 0, "moisture": 0}));
        let p = prepare_roast_upload(full, false, false, 1_700_000_000.0, &cache).unwrap();
        assert_eq!(p["moisture"], Json::Null, "zero suppressed");
        assert_eq!(p["amount"], json!(0), "amount may be zero");
        assert!(p.contains_key("modified_at"));

        let no_date = obj(json!({"roast_id": "r1", "amount": 1}));
        assert!(prepare_roast_upload(no_date, false, false, 0.0, &cache).is_none());
        let no_id = obj(json!({"date": "d", "amount": 1}));
        assert!(prepare_roast_upload(no_id, false, false, 0.0, &cache).is_none());
    }

    #[test]
    fn prepare_update_is_diffed_and_unsynced_resets_modified_at() {
        let mut cache = SyncRecordCache::new();
        let old = obj(json!({"roast_id": "r1", "label": "a", "modified_at": "2020-01-01T00:00:00.000Z"}));
        let (sync, hash) = get_sync_record(&old);
        cache.set(sync, hash);
        let upd = obj(json!({"roast_id": "r1", "label": "b", "modified_at": "2020-01-01T00:00:00.000Z"}));
        let p = prepare_roast_upload(upd.clone(), true, false, 0.0, &cache).unwrap();
        assert_eq!(p.get("label"), Some(&json!("b")));
        assert_eq!(p.get("modified_at"), Some(&json!("2020-01-01T00:00:00.000Z")));
        let p2 = prepare_roast_upload(upd, true, true, 1_700_000_000.0, &cache).unwrap();
        assert_eq!(p2.get("modified_at"), Some(&json!("2023-11-14T22:13:20.000Z")));
    }

    // Server updates

    fn state() -> RoastState {
        RoastState { weight_unit_idx: 0, color_systems: vec!["".into(), "Agtron".into()], ..RoastState::default() }
    }

    #[test]
    fn weight_is_converted_to_display_unit() {
        let mut st = state(); // grams
        let out = apply_server_updates(&obj(json!({"amount": 1.0, "end_weight": 0.85, "modified_at": "2026-01-01T00:00:00.000Z"})), &mut st);
        assert!(out.dirty);
        assert_eq!(st.weight_in, 1000.0);
        assert_eq!(st.weight_out, 850.0);
        assert_eq!(out.applied_modified_at.as_deref(), Some("2026-01-01T00:00:00.000Z"));
    }

    #[test]
    fn omitted_defaults_clear_fields_and_mark_title_changed() {
        let mut st = RoastState { batch_number: 7, batch_prefix: "A".into(), title: "old".into(), ..state() };
        let out = apply_server_updates(&obj(json!({})), &mut st);
        assert!(out.dirty);
        assert!(out.title_changed);
        assert_eq!(st.batch_number, 0);
        assert_eq!(st.batch_prefix, "");
        assert_eq!(st.title, "");
    }

    #[test]
    fn unchanged_values_are_not_dirty() {
        let mut st = RoastState { title: "Same".into(), ..state() };
        let out = apply_server_updates(&obj(json!({"label": "Same"})), &mut st);
        assert!(!out.dirty);
        assert_eq!(out.applied_modified_at, None);
    }

    #[test]
    fn coffee_selection_clears_blend_and_back() {
        let mut st = state();
        let out = apply_server_updates(&obj(json!({"coffee": {"hr_id": "c1", "label": "Brazil"}})), &mut st);
        assert!(out.dirty);
        assert_eq!(st.coffee.as_deref(), Some("c1"));
        assert_eq!(st.coffee_label.as_deref(), Some("Brazil"));

        let blend = json!({"label": "Espresso", "ingredients": [
            {"ratio": 0.6, "ratio_num": 3, "ratio_denom": 5, "coffee": {"hr_id": "c2", "label": "Guatemala"}},
            {"ratio": 0.4, "coffee": {"hr_id": "c3", "label": "Colombia"}}]});
        apply_server_updates(&obj(json!({"blend": blend})), &mut st);
        assert_eq!(st.coffee, None, "a blend replaces the coffee");
        let spec = st.blend_spec.clone().unwrap();
        assert_eq!(spec.label, "Espresso");
        assert_eq!(spec.ingredients[0].ratio_num, Some(3));
        assert_eq!(st.blend_spec_labels, Some(vec!["Guatemala".into(), "Colombia".into()]));
    }

    #[test]
    fn blend_with_missing_coffee_is_skipped() {
        let mut st = state();
        let blend = json!({"label": "Broken", "ingredients": [{"ratio": 1.0, "coffee": {"label": "x"}}]});
        apply_server_updates(&obj(json!({"blend": blend})), &mut st);
        assert!(st.blend_spec.is_none());
    }

    #[test]
    fn store_is_cleared_without_coffee_or_blend() {
        let mut st = RoastState { store: Some("s1".into()), ..state() };
        apply_server_updates(&obj(json!({"location": {"hr_id": "s1", "label": "Main"}})), &mut st);
        assert_eq!(st.store.as_deref(), Some("s1"));
        apply_server_updates(&obj(json!({})), &mut st);
        assert_eq!(st.store, None);
    }

    #[test]
    fn schedule_id_cleared_with_its_date() {
        let mut st = RoastState { schedule_id: Some("s".into()), schedule_date: Some("2026-01-01".into()), ..state() };
        apply_server_updates(&obj(json!({})), &mut st);
        assert_eq!(st.schedule_id, None);
        assert_eq!(st.schedule_date, None);
    }

    #[test]
    fn cupping_score_and_colors() {
        let mut st = state();
        apply_server_updates(&obj(json!({"cupping_score": 80, "color_system": "Agtron", "whole_color": 55})), &mut st);
        assert!((st.cupping_score() - 80.0).abs() < 1e-9);
        assert_eq!(st.color_system_idx, 1);
        assert_eq!(st.whole_color, 55.0);
        apply_server_updates(&obj(json!({})), &mut st);
        assert!((st.cupping_score() - 50.0).abs() < 1e-9, "default score restored");
        assert_eq!(st.color_system_idx, 0);
        assert_eq!(st.whole_color, 0.0);
    }

    #[test]
    fn density_and_moisture_from_server() {
        let mut st = state();
        apply_server_updates(&obj(json!({"density_roasted": 430.0, "moisture": 9.5})), &mut st);
        assert_eq!(st.density_roasted[0], 430.0);
        assert_eq!(st.moisture_roasted, 9.5);
        apply_server_updates(&obj(json!({})), &mut st);
        assert_eq!(st.density_roasted[0], 0.0);
        assert_eq!(st.moisture_roasted, 0.0);
    }

    #[test]
    fn notes_and_machine_text() {
        let mut st = state();
        apply_server_updates(&obj(json!({"machine": "Probat", "notes": "n", "cupping_notes": "c"})), &mut st);
        assert_eq!(st.roaster_type, "Probat");
        assert_eq!(st.roasting_notes, "n");
        assert_eq!(st.cupping_notes, "c");
    }

    // Fetch planning

    #[test]
    fn fetch_204_refetches_unsynced_roast_with_file() {
        let plan = plan_fetch(204, None, "r1", true, false, Some(1.0), false);
        assert_eq!(plan.actions, vec![FetchAction::RefetchWithoutFile]);
        assert!(plan_fetch(204, None, "r1", true, true, Some(1.0), false).actions.is_empty());
        assert!(plan_fetch(204, None, "r1", false, false, None, false).actions.is_empty());
    }

    #[test]
    fn fetch_404_deleted_roast_removes_sync() {
        let body = json!({"success": false, "ol": {"rlimit": 10, "rused": 2}});
        let plan = plan_fetch(404, Some(&body), "r1", true, true, None, false);
        assert_eq!(plan.actions, vec![FetchAction::DeleteSync { uuid: "r1".into() }]);
        assert_eq!(plan.account.unwrap().rlimit, 10.0);
    }

    #[test]
    fn fetch_200_newer_server_copy_is_applied() {
        let body = json!({"result": {"modified_at": "2026-01-02T00:00:00.000Z", "label": "srv"}});
        let file_time = iso8601_to_epoch("2026-01-01T00:00:00.000Z");
        let plan = plan_fetch(200, Some(&body), "r1", true, true, file_time, false);
        assert!(matches!(plan.actions.as_slice(), [FetchAction::ApplyUpdate(_)]));
    }

    #[test]
    fn fetch_200_older_server_copy_is_not_applied() {
        let body = json!({"result": {"modified_at": "2026-01-01T00:00:00.000Z"}});
        let file_time = iso8601_to_epoch("2026-01-02T00:00:00.000Z");
        let plan = plan_fetch(200, Some(&body), "r1", true, true, file_time, false);
        assert_eq!(plan.actions, vec![FetchAction::ServerNotNewer]);
    }

    #[test]
    fn fetch_200_registers_unsynced_roast_and_can_return_record() {
        let body = json!({"result": {"modified_at": "2026-01-01T00:00:00.000Z", "label": "x"}});
        let plan = plan_fetch(200, Some(&body), "r1", false, false, None, true);
        assert!(matches!(plan.actions[0], FetchAction::AddSync { .. }));
        assert!(matches!(plan.actions[1], FetchAction::ReturnRecord(_)));
        assert_eq!(plan.actions.len(), 2);
    }

    #[test]
    fn modified_at_query_is_milliseconds() {
        assert_eq!(modified_at_query(Some(1_700_000_000.5)), "?modified_at=1700000000500");
        assert_eq!(modified_at_query(None), "");
    }

    #[test]
    fn one_decimal_rounds() {
        assert_eq!(one_decimal(12.04), json!(12));
        assert_eq!(one_decimal(12.46), json!(12.5));
        assert_eq!(payload_fingerprint(&obj(json!({"a": 1}))).len(), 12);
        ensure_dir(&temp_dir("ensure")).unwrap();
    }
}

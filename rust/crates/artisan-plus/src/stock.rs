//! Stock data model and lookups, ported from `plus/stock.py`.
//!
//! The Python module keeps the stock as a global dict and builds blend lists from it
//! with a worker thread. Here the stock is a value ([`Stock`]), wrapped in a
//! [`Catalog`] that caches the duplicate-origin labels. The Python list builder
//! `getBlends` is not ported (it is a 340-line builder that mutates its input). The blend structure it produces is
//! [`BlendEntry`], and the composition, ratio and rendering rules are ported on it.
//!
//! Coffee labels are built as in Python, with the origin name not translated.

use std::collections::{BTreeMap, HashMap, HashSet};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::schedule::ScheduledItem;
use crate::util::{decode_local, encode_local};

/// Stock in kg below which an entry counts as empty (10 g).
pub const STOCK_EPSILON: f64 = 0.01;

/// Weight units with Artisan's capitalization, as the server stores them.
pub const WEIGHT_UNITS: [&str; 4] = artisan_units::WEIGHT_UNITS;

fn is_none<T>(v: &Option<T>) -> bool {
    v.is_none()
}

/// A unit a coffee is packed in, e.g. a bag of a given size in kg.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoffeeUnit {
    /// Unit name, one of `bag`, `box` or `barrel` (others render as weight).
    pub name: String,
    /// Size of one unit in kg.
    pub size: i64,
}

/// Accepted screen size range of a coffee.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScreenSize {
    /// Smallest screen.
    #[serde(default, skip_serializing_if = "is_none")]
    pub min: Option<i64>,
    /// Largest screen.
    #[serde(default, skip_serializing_if = "is_none")]
    pub max: Option<i64>,
}

/// Picked and landed dates of a crop, as year lists.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CropDate {
    /// Picked year(s), at most two.
    #[serde(default)]
    pub picked: Vec<i64>,
    /// Landed year(s), at most two.
    #[serde(default)]
    pub landed: Vec<i64>,
}

/// Quantity of one coffee at one location.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StockItem {
    /// Location ID.
    #[serde(default)]
    pub location_hr_id: String,
    /// Location name.
    #[serde(default)]
    pub location_label: String,
    /// Amount in kg.
    #[serde(default)]
    pub amount: f64,
}

/// A coffee in stock.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Coffee {
    /// Server ID.
    #[serde(default)]
    pub hr_id: String,
    /// Name of the coffee.
    #[serde(default)]
    pub label: String,
    /// Country or region of origin.
    #[serde(default, skip_serializing_if = "is_none")]
    pub origin: Option<String>,
    /// Varietals.
    #[serde(default)]
    pub varietals: Vec<String>,
    /// Grade. Not sent by the server.
    #[serde(default, skip_serializing_if = "is_none")]
    pub grade: Option<String>,
    /// Quantities per location.
    #[serde(default)]
    pub stock: Vec<StockItem>,
    /// Packing unit.
    #[serde(default, skip_serializing_if = "is_none")]
    pub default_unit: Option<CoffeeUnit>,
    /// Moisture in percent.
    #[serde(default, skip_serializing_if = "is_none")]
    pub moisture: Option<f64>,
    /// Density.
    #[serde(default, skip_serializing_if = "is_none")]
    pub density: Option<i64>,
    /// Screen size.
    #[serde(default, skip_serializing_if = "is_none")]
    pub screen_size: Option<ScreenSize>,
    /// Processing method, optionally `wet / dry`.
    #[serde(default, skip_serializing_if = "is_none")]
    pub processing: Option<String>,
    /// Crop dates.
    #[serde(default, skip_serializing_if = "is_none")]
    pub crop_date: Option<CropDate>,
}

/// One component of a blend.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BlendIngredient {
    /// Coffee ID.
    #[serde(default)]
    pub coffee: String,
    /// Share of the blend, 0 to 1.
    #[serde(default)]
    pub ratio: f64,
    /// Numerator of the ratio, if given as a fraction.
    #[serde(default, skip_serializing_if = "is_none")]
    pub ratio_num: Option<i64>,
    /// Denominator of the ratio, if given as a fraction.
    #[serde(default, skip_serializing_if = "is_none")]
    pub ratio_denom: Option<i64>,
    /// Coffee used in place of this one when the stock runs low.
    #[serde(default, skip_serializing_if = "is_none")]
    pub replace_coffee: Option<String>,
    /// Label of the replacement coffee.
    #[serde(default, rename = "replaceLabel", skip_serializing_if = "is_none")]
    pub replace_label: Option<String>,
    /// Moisture in percent.
    #[serde(default, skip_serializing_if = "is_none")]
    pub moisture: Option<f64>,
    /// Density.
    #[serde(default, skip_serializing_if = "is_none")]
    pub density: Option<i64>,
    /// Smallest screen.
    #[serde(default, skip_serializing_if = "is_none")]
    pub screen_min: Option<i64>,
    /// Largest screen.
    #[serde(default, skip_serializing_if = "is_none")]
    pub screen_max: Option<i64>,
    /// Display label of the component.
    #[serde(default, skip_serializing_if = "is_none")]
    pub label: Option<String>,
}

/// A blend recipe.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Blend {
    /// Blend name.
    #[serde(default)]
    pub label: String,
    /// Components.
    #[serde(default)]
    pub ingredients: Vec<BlendIngredient>,
    /// Server ID.
    #[serde(default, skip_serializing_if = "is_none")]
    pub hr_id: Option<String>,
    /// Moisture in percent.
    #[serde(default, skip_serializing_if = "is_none")]
    pub moisture: Option<f64>,
    /// Density.
    #[serde(default, skip_serializing_if = "is_none")]
    pub density: Option<i64>,
    /// Smallest screen.
    #[serde(default, skip_serializing_if = "is_none")]
    pub screen_min: Option<i64>,
    /// Largest screen.
    #[serde(default, skip_serializing_if = "is_none")]
    pub screen_max: Option<i64>,
}

/// The stock as received from the server.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stock {
    /// Coffees with their quantities.
    #[serde(default)]
    pub coffees: Vec<Coffee>,
    /// Blends.
    #[serde(default)]
    pub blends: Vec<Blend>,
    /// Blends with replacement coffees.
    #[serde(default, rename = "replBlends")]
    pub repl_blends: Vec<Blend>,
    /// Scheduled items.
    #[serde(default)]
    pub schedule: Vec<ScheduledItem>,
    /// Local time of the retrieval (epoch seconds).
    #[serde(default, skip_serializing_if = "is_none")]
    pub retrieved: Option<f64>,
    /// Server time of the data set (epoch seconds).
    #[serde(default, rename = "serverTime", skip_serializing_if = "is_none")]
    pub server_time: Option<i64>,
}

/// A coffee together with one of its stock entries, as shown in the selection list.
#[derive(Debug, Clone, PartialEq)]
pub struct CoffeeEntry<'a> {
    /// Display label, e.g. `Ethiopia Yirgacheffe [Main, 2.5kg]`.
    pub label: String,
    /// The coffee.
    pub coffee: &'a Coffee,
    /// The stock entry.
    pub stock: &'a StockItem,
}

/// A store as `(label, id)`.
pub type Store = (String, String);

/// A blend list entry as `[label, [[coffee, ratio], ...]]`, with encoded strings.
pub type BlendList = (String, Vec<(String, f64)>);

/// Stock with the derived data the label functions need.
#[derive(Debug, Clone)]
pub struct Catalog {
    stock: Stock,
    duplicate_labels: HashSet<String>,
    /// `true` for `"<origin>, <label>"` labels, `false` for `"<label>, <origin>"`.
    pub coffee_label_normal_order: bool,
}

impl Catalog {
    /// Builds a catalog over `stock`, with origin-first labels.
    #[must_use]
    pub fn new(stock: Stock) -> Self {
        let duplicate_labels = duplicate_origin_labels(&stock);
        Self { stock, duplicate_labels, coffee_label_normal_order: true }
    }

    /// The stock this catalog was built from.
    #[must_use]
    pub fn stock(&self) -> &Stock {
        &self.stock
    }

    fn has_duplicate_origin_label(&self, c: &Coffee) -> bool {
        self.duplicate_labels.contains(&origin_label_key(c))
    }

    /// Python `coffeeLabel`: the coffee's name with its origin. If two coffees share
    /// origin and label, the picked year is added to tell them apart.
    #[must_use]
    pub fn coffee_label(&self, c: &Coffee) -> String {
        let mut origin = clean_origin(c.origin.as_deref());
        if c.crop_date.is_some() && self.has_duplicate_origin_label(c) {
            if let Some(picked) = c.crop_date.as_ref().and_then(|cd| cd.picked.first()) {
                if !origin.is_empty() {
                    origin.push(' ');
                }
                origin.push_str(&picked.to_string());
            }
        }
        if origin.is_empty() {
            return c.label.clone();
        }
        if self.coffee_label_normal_order {
            format!("{origin}, {}", c.label)
        } else {
            format!("{}, {origin}", c.label)
        }
    }

    /// Python `getCoffeeLabels`: label to coffee ID, for coffees with stock.
    #[must_use]
    pub fn coffee_labels(&self) -> BTreeMap<String, String> {
        let mut res = BTreeMap::new();
        for c in &self.stock.coffees {
            if c.stock.iter().any(|s| s.amount > STOCK_EPSILON) {
                res.insert(self.coffee_label(c), c.hr_id.clone());
            }
        }
        res
    }

    /// Python `coffee2beans` with this catalog's label order.
    #[must_use]
    pub fn beans_description(&self, c: &Coffee) -> String {
        coffee2beans(c, self.coffee_label_normal_order)
    }

    /// The first coffee with the given ID.
    #[must_use]
    pub fn get_coffee(&self, hr_id: &str) -> Option<&Coffee> {
        self.stock.coffees.iter().find(|c| c.hr_id == hr_id)
    }

    /// Python `getStores`: the locations with stock, sorted by label.
    #[must_use]
    pub fn get_stores(&self) -> Vec<Store> {
        let mut res: BTreeMap<String, String> = BTreeMap::new();
        for c in &self.stock.coffees {
            for s in &c.stock {
                if s.amount > STOCK_EPSILON {
                    res.insert(s.location_label.clone(), s.location_hr_id.clone());
                }
            }
        }
        res.into_iter().collect()
    }

    /// Python `getCoffees`: the coffee entries with stock above the epsilon, sorted by
    /// label. With `store`, only that location is listed and the location is left out
    /// of the label.
    #[must_use]
    pub fn get_coffees(&self, weight_unit_idx: isize, store: Option<&str>) -> Vec<CoffeeEntry<'_>> {
        let mut res: BTreeMap<String, CoffeeEntry<'_>> = BTreeMap::new();
        let with_store_name = store.is_some_and(|s| !s.is_empty());
        for c in &self.stock.coffees {
            let coffee_label = self.coffee_label(c);
            for s in &c.stock {
                let here = store.is_none() || Some(s.location_hr_id.as_str()) == store;
                if here && s.amount > STOCK_EPSILON {
                    let loc = if with_store_name { String::new() } else { format!("{}, ", s.location_label) };
                    let amount = render_amount(s.amount, c.default_unit.as_ref(), weight_unit_idx);
                    let key = format!("{coffee_label} [{loc}{amount}]");
                    res.insert(key.clone(), CoffeeEntry { label: key, coffee: c, stock: s });
                }
            }
        }
        res.into_values().collect()
    }

    /// Python `getCoffeeStore`: the stock entry of a coffee at a store. Like the Python
    /// code, only the first coffee with `coffee_id` is considered.
    #[must_use]
    pub fn get_coffee_store(&self, coffee_id: &str, store_id: &str) -> Option<(&Coffee, &StockItem)> {
        let coffee = self.stock.coffees.iter().find(|c| c.hr_id == coffee_id)?;
        coffee.stock.iter().find(|s| s.location_hr_id == store_id).map(|s| (coffee, s))
    }

    /// Python `getCoffeeStockPosition`: the index of the entry for `coffee_id` at
    /// `stock_id` in `coffees`.
    #[must_use]
    pub fn coffee_stock_position(coffee_id: &str, stock_id: &str, coffees: &[CoffeeEntry<'_>]) -> Option<usize> {
        coffees.iter().position(|e| e.coffee.hr_id == coffee_id && e.stock.location_hr_id == stock_id)
    }
}

fn origin_label_key(c: &Coffee) -> String {
    format!("{}{}", c.origin.as_deref().unwrap_or(""), c.label)
}

fn duplicate_origin_labels(stock: &Stock) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut dups = HashSet::new();
    for c in &stock.coffees {
        let key = origin_label_key(c);
        if !seen.insert(key.clone()) {
            dups.insert(key);
        }
    }
    dups
}

/// Origin text used in labels: stripped, and empty for the string `null`.
fn clean_origin(origin: Option<&str>) -> String {
    match origin.map(str::trim) {
        Some(o) if !o.is_empty() && o != "null" => o.to_owned(),
        _ => String::new(),
    }
}

/// Python `coffee2beans`: a one-line description of a coffee's beans, with processing,
/// grade, varietals and crop years.
///
/// The Python code checks for `'variatals'` (a typo), so varietals are never added.
/// That is mirrored here.
#[must_use]
pub fn coffee2beans(c: &Coffee, normal_order: bool) -> String {
    let origin = clean_origin(c.origin.as_deref());
    let label = &c.label;

    let mut processing = String::new();
    if let Some(p) = c.processing.as_deref() {
        let parts: Vec<&str> = p.trim().split('/').collect();
        let processing_str = if parts.len() > 1 { parts[1].trim() } else { parts[0] };
        if !processing_str.is_empty() && processing_str != "null" {
            processing = format!(" {processing_str}");
        }
    }
    let grade = c.grade.as_ref().map(|g| format!(" {g}")).unwrap_or_default();
    // Python checks `'variatals' in c` (typo), so varietals are never rendered.
    let varietals = String::new();
    let mut bean = format!("{processing}{grade}{varietals}");
    if !bean.is_empty() {
        bean = format!(",{bean}");
    }

    let mut year = String::new();
    if let Some(cy) = &c.crop_date {
        let picked = cy.picked.first().copied();
        let landed = cy.landed.first().copied();
        match (picked, landed) {
            (Some(p), l) if !l.is_some_and(|v| v != 0) => year = p.to_string(),
            (l, Some(l_val)) if !l.is_some_and(|v| v != 0) => year = l_val.to_string(),
            (Some(p), Some(l)) => {
                year = if p == l || l <= p { p.to_string() } else { format!("{p}/{l}") };
            }
            _ => {}
        }
    }

    let label_bean = format!("{label}{bean}");
    if origin.is_empty() {
        return if year.is_empty() { label_bean } else { format!("{label_bean}, {year}") };
    }
    if normal_order {
        if year.is_empty() {
            format!("{origin}, {label_bean}")
        } else {
            format!("{origin}, {label_bean}, {year}")
        }
    } else if year.is_empty() {
        format!("{label_bean}, {origin}")
    } else {
        format!("{label_bean}, {origin} {year}")
    }
}

/// Python `renderAmount`: the amount as units of `default_unit` (e.g. `2bags`) if it
/// is more than one unit, else as a weight.
#[must_use]
pub fn render_amount(amount: f64, default_unit: Option<&CoffeeUnit>, target_unit_idx: isize) -> String {
    if let Some(u) = default_unit {
        if u.size != 0 && amount > u.size as f64 {
            let a = (amount / u.size as f64).floor();
            let word = match (u.name.as_str(), a > 1.0) {
                ("bag", true) => Some("bags"),
                ("bag", false) => Some("bag"),
                ("box", true) => Some("boxes"),
                ("box", false) => Some("box"),
                ("barrel", true) => Some("barrels"),
                ("barrel", false) => Some("barrel"),
                _ => None,
            };
            if let Some(w) = word {
                return format!("{}{w}", a.round_ties_even() as i64);
            }
        }
    }
    artisan_units::render_weight(amount, 1, target_unit_idx, false, 2, true).unwrap_or_default()
}

/// Python `blend2list`: the blend as `[label, [[coffee, ratio], ...]]` with encoded text.
/// `None` for an empty or missing blend.
#[must_use]
pub fn blend2list(blend: Option<&Blend>) -> Option<BlendList> {
    let b = blend?;
    if b.ingredients.is_empty() {
        return None;
    }
    let ingredients = b.ingredients.iter().map(|i| (encode_local(&i.coffee), i.ratio)).collect();
    Some((encode_local(&b.label), ingredients))
}

/// Python `list2blend`: the inverse of [`blend2list`]. `None` if a string does not decode.
#[must_use]
pub fn list2blend(blend_list: Option<&BlendList>) -> Option<Blend> {
    let (label, ingredients) = blend_list?;
    if ingredients.is_empty() {
        return None;
    }
    let label = decode_local(label)?;
    let mut out = Vec::with_capacity(ingredients.len());
    for (coffee, ratio) in ingredients {
        out.push(BlendIngredient { coffee: decode_local(coffee)?, ratio: *ratio, ..BlendIngredient::default() });
    }
    Some(Blend { label, ingredients: out, ..Blend::default() })
}

/// Python `matchBlendDict`: whether two blend specs describe the same blend, by
/// `hr_id` or by the coffees and ratios of their ingredients. The ratio fraction
/// fields are ignored. With `same_label`, the names must also match.
#[must_use]
pub fn match_blend_dict(spec: &Blend, dict: &Blend, same_label: bool) -> bool {
    if same_label && spec.label != dict.label {
        return false;
    }
    if let (Some(a), Some(b)) = (&spec.hr_id, &dict.hr_id) {
        if a == b {
            return true;
        }
    }
    !spec.ingredients.is_empty()
        && spec.ingredients.len() == dict.ingredients.len()
        && spec
            .ingredients
            .iter()
            .zip(&dict.ingredients)
            .all(|(i1, i2)| i1.coffee == i2.coffee && i1.ratio == i2.ratio)
}

/// A blend as the server list builder produces it: the recipe, the stock entry it
/// applies to, and any replacement recipes. Python keeps this as a tuple.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendEntry {
    /// Blend ID (`hr_id`) used as the entry key.
    pub id: String,
    /// The recipe.
    pub blend: Blend,
    /// The stock entry (location) of the blend.
    pub stock: StockItem,
    /// Largest amount in kg the base recipe applies to (0 for no limit).
    pub max_amount: f64,
    /// Labels for each coffee ID used by the blend.
    pub coffee_labels: BTreeMap<String, String>,
    /// Largest amount in kg for the replacement recipes.
    pub replace_max_amount: f64,
    /// Replacement recipes with the largest amount each applies to, in kg.
    pub replacement_blends: Vec<(f64, Blend)>,
    /// Whether replacement recipes are part of this entry.
    pub has_replace: bool,
}

impl BlendEntry {
    /// The blend name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.blend.label
    }

    /// Python `getBlendReplaceMaxAmount`.
    #[must_use]
    pub fn replace_max(&self) -> f64 {
        if self.has_replace { self.replace_max_amount } else { 0.0 }
    }

    /// Python `getBlendReplacementBlends`.
    #[must_use]
    pub fn replacements(&self) -> &[(f64, Blend)] {
        if self.has_replace { &self.replacement_blends } else { &[] }
    }

    /// Python `getBlendBlendDict`: the recipe to use for `weight` kg.
    ///
    /// Without a weight, or when the base recipe covers it, that is the base recipe.
    /// Otherwise the components are composed from the base recipe and the replacements
    /// in order, with the ratios rescaled to the weight.
    #[must_use]
    pub fn blend_dict_for(&self, weight: Option<f64>) -> Blend {
        let Some(weight) = weight else {
            return self.blend.clone();
        };
        if (self.max_amount != 0.0 && weight <= self.max_amount) || !self.has_replace {
            return self.blend.clone();
        }
        let (mut res, max_amounts): (Blend, Vec<(f64, &Blend)>) = if self.max_amount > 0.0 {
            let mut v: Vec<(f64, &Blend)> = vec![(self.max_amount, &self.blend)];
            v.extend(self.replacement_blends.iter().map(|(m, b)| (*m, b)));
            (self.blend.clone(), v)
        } else {
            let Some((_, first)) = self.replacement_blends.first() else {
                return self.blend.clone();
            };
            (first.clone(), self.replacement_blends.iter().map(|(m, b)| (*m, b)).collect())
        };
        if weight > 0.0 {
            compose_blend(&mut res, weight, &max_amounts);
        }
        res
    }

    /// Python `blend2ratio_beans`: the blend name and `(ratio, coffee label)` pairs for
    /// `weight_in` kg, largest ratio first. Labels are HTML-escaped if `html_escape`.
    #[must_use]
    pub fn ratio_beans(&self, catalog: &Catalog, weight_in: f64, html_escape: bool) -> (Option<String>, Vec<(f64, String)>) {
        let blend = self.blend_dict_for(Some(weight_in));
        let mut res = Vec::with_capacity(blend.ingredients.len());
        for i in sorted_by_ratio(&blend.ingredients) {
            let label = match catalog.get_coffee(&i.coffee) {
                None => i.label.clone().unwrap_or_default(),
                Some(c) => catalog.coffee_label(c),
            };
            res.push((i.ratio, if html_escape { html_escape_text(&label) } else { label }));
        }
        (Some(blend.label), res)
    }

    /// Python `blend2weight_beans`: `(weight, coffee label)` pairs. The weight is the
    /// ratio times `weight_in` in kg, rendered in `weight_unit_idx`, or empty if
    /// `weight_in` is 0. Stops at the first coffee without a label.
    #[must_use]
    pub fn weight_beans(&self, weight_unit_idx: isize, weight_in: f64) -> Vec<(String, String)> {
        let blend = self.blend_dict_for(Some(weight_in));
        let mut res = Vec::new();
        for i in sorted_by_ratio(&blend.ingredients) {
            let Some(c) = self.coffee_labels.get(&i.coffee) else {
                break;
            };
            let w = if weight_in != 0.0 {
                artisan_units::render_weight(i.ratio * weight_in, 1, weight_unit_idx, false, 0, false).unwrap_or_default()
            } else {
                String::new()
            };
            res.push((w, c.clone()));
        }
        res
    }

    /// Python `blend2beans`: one line per component, e.g. `"60% 0.6kg Brazil"`.
    /// `weight_in` is in `weight_unit_idx` units. Stops at the first coffee without a label.
    #[must_use]
    pub fn beans(&self, weight_unit_idx: isize, weight_in: f64) -> Vec<String> {
        let kg = artisan_units::convert_weight(weight_in, weight_unit_idx, 1).unwrap_or(0.0);
        let blend = self.blend_dict_for(Some(kg));
        let mut res = Vec::new();
        for i in sorted_by_ratio(&blend.ingredients) {
            let Some(c) = self.coffee_labels.get(&i.coffee) else {
                break;
            };
            let w = if weight_in != 0.0 {
                format!(
                    "{} ",
                    artisan_units::render_weight(i.ratio * weight_in, weight_unit_idx, weight_unit_idx, false, 0, false)
                        .unwrap_or_default()
                )
            } else {
                String::new()
            };
            let pct = (i.ratio * 100.0).round_ties_even() as i64;
            res.push(format!("{pct}% {w}{c}"));
        }
        res
    }
}

/// Python `blend2*` sort: by ratio, largest first. The sort is stable.
fn sorted_by_ratio(ingredients: &[BlendIngredient]) -> Vec<&BlendIngredient> {
    let mut v: Vec<&BlendIngredient> = ingredients.iter().collect();
    v.sort_by(|a, b| b.ratio.partial_cmp(&a.ratio).unwrap_or(std::cmp::Ordering::Equal));
    v
}

/// Python `html.escape(s, quote=True)`.
#[must_use]
pub fn html_escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            c => out.push(c),
        }
    }
    out
}

/// The composition step of `getBlendBlendDict`, in place on `res`.
fn compose_blend(res: &mut Blend, weight: f64, max_amounts: &[(f64, &Blend)]) {
    #[derive(Default)]
    struct Extras {
        label: Option<String>,
        moisture: Option<f64>,
        density: Option<i64>,
        screen_min: Option<i64>,
        screen_max: Option<i64>,
    }
    let mut components: IndexMap<String, f64> = IndexMap::new();
    let mut extras: HashMap<String, Extras> = HashMap::new();
    let mut add = |components: &mut IndexMap<String, f64>, bdi: &BlendIngredient, amount: f64| {
        *components.entry(bdi.coffee.clone()).or_insert(0.0) += bdi.ratio * amount;
        let e = extras.entry(bdi.coffee.clone()).or_default();
        if bdi.label.is_some() {
            e.label = bdi.label.clone();
        }
        if bdi.moisture.is_some() {
            e.moisture = bdi.moisture;
        }
        if bdi.density.is_some() {
            e.density = bdi.density;
        }
        if bdi.screen_min.is_some() {
            e.screen_min = bdi.screen_min;
        }
        if bdi.screen_max.is_some() {
            e.screen_max = bdi.screen_max;
        }
    };

    let mut amount_spent = 0.0;
    for (max_amount, blend) in max_amounts {
        let remaining = (weight - amount_spent).min(*max_amount);
        for bdi in &blend.ingredients {
            add(&mut components, bdi, remaining);
        }
        if weight - amount_spent <= *max_amount {
            amount_spent += remaining;
            break;
        }
        amount_spent += max_amount;
    }
    let missing = weight - amount_spent;
    if missing > 0.0 {
        if let Some((_, last)) = max_amounts.last() {
            for j in &last.ingredients {
                add(&mut components, j, missing);
            }
        }
    }

    let mut ingredients = Vec::with_capacity(components.len());
    let mut moistures: Vec<Option<f64>> = Vec::new();
    let mut densities: Vec<Option<f64>> = Vec::new();
    let mut screen_mins: Vec<Option<i64>> = Vec::new();
    let mut screen_maxs: Vec<Option<i64>> = Vec::new();
    for (c, a) in &components {
        let ratio = a / weight;
        let e = extras.get(c).map(|e| Extras {
            label: e.label.clone(),
            moisture: e.moisture,
            density: e.density,
            screen_min: e.screen_min,
            screen_max: e.screen_max,
        });
        let e = e.unwrap_or_default();
        ingredients.push(BlendIngredient {
            coffee: c.clone(),
            ratio,
            label: e.label,
            moisture: e.moisture,
            density: e.density,
            screen_min: e.screen_min,
            screen_max: e.screen_max,
            ..BlendIngredient::default()
        });
        moistures.push(e.moisture.map(|m| m * ratio));
        densities.push(e.density.map(|d| d as f64 * ratio));
        screen_mins.push(e.screen_min);
        screen_maxs.push(e.screen_max);
    }
    res.ingredients = ingredients;

    // A total is only kept if every component has a value. An empty list counts as
    // complete (Python `all()` on an empty list is True).
    let all_some_f = |v: &[Option<f64>]| v.iter().all(Option::is_some);
    if all_some_f(&moistures) {
        let sum: f64 = moistures.iter().flatten().sum();
        res.moisture = Some(artisan_units::float2float(sum, 1));
    } else {
        res.moisture = None;
    }
    if all_some_f(&densities) {
        let sum: f64 = densities.iter().flatten().sum();
        res.density = Some(sum.round_ties_even() as i64);
    } else {
        res.density = None;
    }
    res.screen_min = None;
    res.screen_max = None;
    let all_some_i = |v: &[Option<i64>]| v.iter().all(Option::is_some);
    if all_some_i(&screen_mins) && all_some_i(&screen_maxs) {
        let sizes: Vec<i64> = screen_mins.iter().chain(screen_maxs.iter()).flatten().copied().collect();
        if let (Some(min), Some(max)) = (sizes.iter().min().copied(), sizes.iter().max().copied()) {
            res.screen_min = Some(min);
            if max != min {
                res.screen_max = Some(max);
            }
        }
    }
}

/// Python `matchBlendSpecStockPosition` (`getBlendSpecStockPosition`): the index of the
/// blend entry at `stock_id` that matches `spec`. A match on the name is tried first,
/// then one ignoring the name (so renamed blends still match).
#[must_use]
pub fn blend_spec_stock_position(spec: &Blend, stock_id: &str, blends: &[BlendEntry]) -> Option<usize> {
    let pos = |same_label: bool| {
        blends.iter().position(|b| {
            b.stock.location_hr_id == stock_id && match_blend_dict(spec, &b.blend_dict_for(None), same_label)
        })
    };
    pos(true).or_else(|| pos(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stock_item(loc_id: &str, loc: &str, amount: f64) -> StockItem {
        StockItem { location_hr_id: loc_id.into(), location_label: loc.into(), amount }
    }

    fn coffee(hr_id: &str, label: &str, origin: Option<&str>, stock: Vec<StockItem>) -> Coffee {
        Coffee {
            hr_id: hr_id.into(),
            label: label.into(),
            origin: origin.map(str::to_owned),
            stock,
            ..Coffee::default()
        }
    }

    fn sample_stock() -> Stock {
        Stock {
            coffees: vec![
                coffee(
                    "coffee123",
                    "Test Coffee",
                    Some("Ethiopia"),
                    vec![stock_item("store1", "Main Store", 5.0), stock_item("store2", "Secondary Store", 0.001)],
                ),
                coffee("coffee456", "Colombia Supremo", Some("Colombia"), vec![stock_item("store2", "Secondary Store", 12.0)]),
            ],
            ..Stock::default()
        }
    }

    fn entry(id: &str, label: &str, ingredients: Vec<(&str, f64)>) -> Blend {
        Blend {
            label: label.into(),
            hr_id: Some(id.into()),
            ingredients: ingredients
                .into_iter()
                .map(|(c, r)| BlendIngredient { coffee: c.into(), ratio: r, ..BlendIngredient::default() })
                .collect(),
            ..Blend::default()
        }
    }

    // StockDataStructures

    #[test]
    fn stock_parses_from_server_json() {
        let json = r#"{
            "coffees": [{"hr_id": "c1", "label": "Brazil", "origin": "Brazil",
                         "stock": [{"location_hr_id": "s1", "location_label": "Main", "amount": 2.5}],
                         "crop_date": {"picked": [2023], "landed": []}}],
            "blends": [{"label": "Espresso", "hr_id": "b1",
                        "ingredients": [{"coffee": "c1", "ratio": 1.0, "ratio_num": 1, "ratio_denom": 1}]}],
            "replBlends": [],
            "schedule": [],
            "serverTime": 1700000000
        }"#;
        let s: Stock = serde_json::from_str(json).unwrap();
        assert_eq!(s.coffees[0].hr_id, "c1");
        assert_eq!(s.coffees[0].stock[0].amount, 2.5);
        assert_eq!(s.coffees[0].crop_date.as_ref().unwrap().picked, vec![2023]);
        assert_eq!(s.blends[0].ingredients[0].ratio_num, Some(1));
        assert_eq!(s.server_time, Some(1_700_000_000));
        assert!(s.repl_blends.is_empty());
    }

    #[test]
    fn stock_parses_with_missing_sections() {
        let s: Stock = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Stock::default());
    }

    // CoffeeOperations / labels

    #[test]
    fn coffee_labels_normal_and_reverse_order() {
        let mut cat = Catalog::new(sample_stock());
        let c = &cat.stock().coffees[0].clone();
        assert_eq!(cat.coffee_label(c), "Ethiopia, Test Coffee");
        cat.coffee_label_normal_order = false;
        assert_eq!(cat.coffee_label(c), "Test Coffee, Ethiopia");
    }

    #[test]
    fn coffee_label_without_origin_is_just_the_label() {
        let cat = Catalog::new(sample_stock());
        let c = coffee("x", "Blend Bits", None, vec![]);
        assert_eq!(cat.coffee_label(&c), "Blend Bits");
        let c = coffee("x", "Blend Bits", Some("null"), vec![]);
        assert_eq!(cat.coffee_label(&c), "Blend Bits");
    }

    #[test]
    fn duplicate_origin_adds_picked_year() {
        let mut s = sample_stock();
        let mut dup = s.coffees[0].clone();
        dup.hr_id = "coffee999".into();
        dup.crop_date = Some(CropDate { picked: vec![2022], landed: vec![] });
        s.coffees.push(dup);
        let cat = Catalog::new(s);
        let c = cat.get_coffee("coffee123").unwrap();
        let label = cat.coffee_label(c);
        assert_eq!(label, "Ethiopia, Test Coffee", "the first duplicate has no crop date");
        let dup = cat.get_coffee("coffee999").unwrap();
        assert_eq!(cat.coffee_label(dup), "Ethiopia 2022, Test Coffee");
    }

    #[test]
    fn coffee_labels_map_only_coffees_with_stock() {
        let mut s = sample_stock();
        s.coffees.push(coffee("empty", "Nothing", Some("Kenya"), vec![stock_item("store1", "Main", 0.0)]));
        let cat = Catalog::new(s);
        let labels = cat.coffee_labels();
        assert_eq!(labels.get("Ethiopia, Test Coffee").map(String::as_str), Some("coffee123"));
        assert!(!labels.values().any(|v| v == "empty"));
    }

    #[test]
    fn stock_epsilon_filtering_for_labels() {
        let s = Stock {
            coffees: vec![coffee("c", "Tiny", Some("X"), vec![stock_item("s", "S", 0.005)])],
            ..Stock::default()
        };
        assert!(Catalog::new(s).coffee_labels().is_empty());
        let s = Stock {
            coffees: vec![coffee("c", "Enough", Some("X"), vec![stock_item("s", "S", 0.02)])],
            ..Stock::default()
        };
        assert_eq!(Catalog::new(s).coffee_labels().len(), 1);
    }

    #[test]
    fn get_coffee_by_id_and_missing() {
        let cat = Catalog::new(sample_stock());
        assert_eq!(cat.get_coffee("coffee123").unwrap().label, "Test Coffee");
        assert!(cat.get_coffee("nonexistent").is_none());
        assert_eq!(cat.get_coffee("coffee123").unwrap().stock.len(), 2);
    }

    #[test]
    fn coffee_store_lookup() {
        let cat = Catalog::new(sample_stock());
        let (c, s) = cat.get_coffee_store("coffee123", "store1").unwrap();
        assert_eq!(c.hr_id, "coffee123");
        assert_eq!(s.location_hr_id, "store1");
        assert!(cat.get_coffee_store("nonexistent", "store1").is_none());
        assert!(cat.get_coffee_store("coffee456", "store1").is_none());
    }

    #[test]
    fn location_label_lookup() {
        let c = coffee("c", "x", None, vec![stock_item("store1", "Main Store", 1.0)]);
        assert_eq!(c.stock.iter().find(|s| s.location_hr_id == "store1").map(|s| s.location_label.as_str()), Some("Main Store"));
        assert!(c.stock.iter().find(|s| s.location_hr_id == "nonexistent").is_none());
    }

    #[test]
    fn coffees_list_filtered_by_store_and_sorted() {
        let cat = Catalog::new(sample_stock());
        let all = cat.get_coffees(0, None);
        // store2 has 0.001 kg of coffee123, below the epsilon, so it is not listed
        assert_eq!(all.len(), 2);
        // sorted by label: "Colombia..." before "Ethiopia..."
        assert!(all[0].label.starts_with("Colombia, Colombia Supremo [Secondary Store, "));
        assert!(all[1].label.starts_with("Ethiopia, Test Coffee [Main Store, "));
        let filtered = cat.get_coffees(0, Some("store2"));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].label, "Colombia, Colombia Supremo [12kg]");
    }

    #[test]
    fn coffees_list_uses_units_when_a_packing_unit_is_set() {
        let mut s = sample_stock();
        s.coffees[1].default_unit = Some(CoffeeUnit { name: "bag".into(), size: 5 });
        let cat = Catalog::new(s);
        let filtered = cat.get_coffees(0, Some("store2"));
        assert!(filtered[0].label.ends_with("[2bags]"), "{}", filtered[0].label);
    }

    #[test]
    fn stores_sorted_by_label_with_stock() {
        let cat = Catalog::new(sample_stock());
        let stores = cat.get_stores();
        assert_eq!(stores, vec![("Main Store".into(), "store1".into()), ("Secondary Store".into(), "store2".into())]);
        assert!(Catalog::new(Stock::default()).get_stores().is_empty());
    }

    #[test]
    fn render_amount_units_and_weight() {
        let bag = CoffeeUnit { name: "bag".into(), size: 5 };
        assert_eq!(render_amount(12.0, Some(&bag), 0), "2bags");
        assert_eq!(render_amount(6.0, Some(&bag), 0), "1bag");
        assert_eq!(render_amount(12.0, Some(&CoffeeUnit { name: "crate".into(), size: 5 }), 1), "12kg");
        assert_eq!(render_amount(2.5, None, 1), "2.5kg");
        assert_eq!(render_amount(0.5, None, 1), "500g");
        assert_eq!(render_amount(2.0, Some(&CoffeeUnit { name: "box".into(), size: 0 }), 1), "2kg");
    }

    #[test]
    fn coffee2beans_layout() {
        let c = Coffee {
            label: "Yirgacheffe".into(),
            origin: Some("Ethiopia".into()),
            processing: Some("Washed / Natural".into()),
            grade: Some("G1".into()),
            crop_date: Some(CropDate { picked: vec![2023], landed: vec![2024] }),
            ..Coffee::default()
        };
        assert_eq!(coffee2beans(&c, true), "Ethiopia, Yirgacheffe, Natural G1, 2023/2024");
        assert_eq!(coffee2beans(&c, false), "Yirgacheffe, Natural G1, Ethiopia 2023/2024");
        let c2 = Coffee { label: "Huila".into(), origin: Some("Colombia".into()), ..Coffee::default() };
        assert_eq!(coffee2beans(&c2, true), "Colombia, Huila");
        let c3 = Coffee {
            label: "X".into(),
            origin: Some("Kenya".into()),
            crop_date: Some(CropDate { picked: vec![2022], landed: vec![2024] }),
            ..Coffee::default()
        };
        assert_eq!(coffee2beans(&c3, true), "Kenya, X, 2022/2024");
    }

    #[test]
    fn coffee2beans_ignores_varietals_like_python() {
        let c = Coffee {
            label: "X".into(),
            origin: Some("Kenya".into()),
            varietals: vec!["SL28".into()],
            ..Coffee::default()
        };
        assert_eq!(coffee2beans(&c, true), "Kenya, X");
    }

    // Blend lists

    #[test]
    fn blend2list_and_list2blend_round_trip() {
        let b = entry("b1", "Café Espresso", vec![("c1", 0.6), ("c2", 0.4)]);
        let list = blend2list(Some(&b)).unwrap();
        assert_eq!(list.0, "Caf\\xe9 Espresso");
        let back = list2blend(Some(&list)).unwrap();
        assert_eq!(back.label, "Café Espresso");
        assert_eq!(back.ingredients.len(), 2);
        assert_eq!(back.ingredients[1].coffee, "c2");
        assert_eq!(back.ingredients[1].ratio, 0.4);
    }

    #[test]
    fn blend2list_empty_or_missing_is_none() {
        assert!(blend2list(None).is_none());
        assert!(blend2list(Some(&Blend { label: "x".into(), ..Blend::default() })).is_none());
        assert!(list2blend(None).is_none());
        assert!(list2blend(Some(&("x".into(), vec![]))).is_none());
    }

    // Blend composition and rendering

    fn base_entry() -> BlendEntry {
        let mut coffee_labels = BTreeMap::new();
        coffee_labels.insert("c1".into(), "Brazil".into());
        coffee_labels.insert("c2".into(), "Guatemala".into());
        BlendEntry {
            id: "b1".into(),
            blend: entry("b1", "Espresso", vec![("c1", 0.6), ("c2", 0.4)]),
            stock: stock_item("store1", "Main", 10.0),
            max_amount: 0.0,
            coffee_labels,
            replace_max_amount: 0.0,
            replacement_blends: vec![],
            has_replace: false,
        }
    }

    #[test]
    fn blend_without_weight_or_replacements_is_the_recipe() {
        let b = base_entry();
        assert_eq!(b.blend_dict_for(None), b.blend);
        assert_eq!(b.blend_dict_for(Some(2.0)), b.blend);
        assert_eq!(b.name(), "Espresso");
        assert_eq!(b.replace_max(), 0.0);
        assert!(b.replacements().is_empty());
    }

    #[test]
    fn blend_with_replacement_composes_ratios_in_order() {
        let mut b = base_entry();
        b.has_replace = true;
        b.max_amount = 1.0;
        b.replacement_blends = vec![(5.0, entry("r1", "Replacement", vec![("c3", 1.0)]))];
        // 2 kg: 1 kg from the base (60/40) and 1 kg from the replacement
        let dict = b.blend_dict_for(Some(2.0));
        let ratio = |c: &str| dict.ingredients.iter().find(|i| i.coffee == c).map(|i| i.ratio);
        assert!((ratio("c1").unwrap() - 0.3).abs() < 1e-9);
        assert!((ratio("c2").unwrap() - 0.2).abs() < 1e-9);
        assert!((ratio("c3").unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(dict.label, "Espresso");
    }

    #[test]
    fn blend_within_base_max_uses_base_recipe() {
        let mut b = base_entry();
        b.has_replace = true;
        b.max_amount = 5.0;
        b.replacement_blends = vec![(5.0, entry("r1", "R", vec![("c3", 1.0)]))];
        assert_eq!(b.blend_dict_for(Some(3.0)).ingredients.len(), 2);
    }

    #[test]
    fn blend_missing_base_fills_from_replacements() {
        let mut b = base_entry();
        b.has_replace = true;
        b.max_amount = 0.0;
        b.replacement_blends = vec![
            (2.0, entry("r1", "R1", vec![("c3", 1.0)])),
            (10.0, entry("r2", "R2", vec![("c4", 1.0)])),
        ];
        let dict = b.blend_dict_for(Some(3.0));
        assert_eq!(dict.label, "R1");
        let ratio = |c: &str| dict.ingredients.iter().find(|i| i.coffee == c).map(|i| i.ratio);
        assert!((ratio("c3").unwrap() - 2.0 / 3.0).abs() < 1e-9);
        assert!((ratio("c4").unwrap() - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn composed_blend_carries_moisture_density_and_screens() {
        let mut b = base_entry();
        b.has_replace = true;
        b.max_amount = 1.0;
        b.blend.ingredients[0].moisture = Some(10.0);
        b.blend.ingredients[0].density = Some(700);
        b.blend.ingredients[1].moisture = Some(12.0);
        b.blend.ingredients[1].density = Some(600);
        b.blend.ingredients[0].screen_min = Some(15);
        b.blend.ingredients[0].screen_max = Some(18);
        b.blend.ingredients[1].screen_min = Some(16);
        b.blend.ingredients[1].screen_max = Some(18);
        b.replacement_blends = vec![(10.0, entry("r", "R", vec![("c1", 1.0)]))];
        // 2 kg: c1 = 0.6 + 1.0 kg (ratio 0.8), c2 = 0.4 kg (ratio 0.2)
        let dict = b.blend_dict_for(Some(2.0));
        let moisture = dict.moisture.unwrap();
        assert!((moisture - 10.4).abs() < 1e-9);
        assert_eq!(dict.density, Some(680));
        assert_eq!(dict.screen_min, Some(15));
        assert_eq!(dict.screen_max, Some(18));
    }

    #[test]
    fn composed_moisture_dropped_when_a_component_has_none() {
        let mut b = base_entry();
        b.has_replace = true;
        b.max_amount = 1.0;
        b.blend.ingredients[0].moisture = Some(10.0);
        b.blend.ingredients[1].moisture = Some(20.0);
        // c3 has no moisture, so the total is dropped
        b.replacement_blends = vec![(10.0, entry("r", "R", vec![("c3", 1.0)]))];
        let dict = b.blend_dict_for(Some(2.0));
        assert_eq!(dict.moisture, None);
        assert_eq!(dict.ingredients.len(), 3);
    }

    #[test]
    fn composed_moisture_sums_when_all_present() {
        let mut b = base_entry();
        b.has_replace = true;
        b.max_amount = 1.0;
        b.blend.ingredients[0].moisture = Some(10.0);
        b.blend.ingredients[1].moisture = Some(20.0);
        let mut r = entry("r", "R", vec![("c3", 1.0)]);
        r.ingredients[0].moisture = Some(15.0);
        b.replacement_blends = vec![(10.0, r)];
        // c1 0.3 * 10 + c2 0.2 * 20 + c3 0.5 * 15 = 14.5
        let dict = b.blend_dict_for(Some(2.0));
        assert_eq!(dict.moisture, Some(14.5));
    }

    #[test]
    fn ratio_beans_sorted_and_escaped() {
        let mut s = sample_stock();
        s.coffees.push(coffee("c1", "Brazil <Santos>", Some("Brazil"), vec![stock_item("s", "S", 5.0)]));
        let cat = Catalog::new(s);
        let b = base_entry();
        let (name, beans) = b.ratio_beans(&cat, 1.0, true);
        assert_eq!(name.as_deref(), Some("Espresso"));
        assert_eq!(beans[0].0, 0.6);
        assert!(beans[0].1.contains("&lt;Santos&gt;"), "{}", beans[0].1);
        // Guatemala has no coffee in the catalog and no ingredient label, so it is empty.
        assert_eq!(beans[1].1, "");
        let (_, raw) = b.ratio_beans(&cat, 1.0, false);
        assert!(raw[0].1.contains("<Santos>"));
    }

    #[test]
    fn weight_beans_render_per_component() {
        let b = base_entry();
        let beans = b.weight_beans(1, 2.0);
        assert_eq!(beans, vec![("1.2kg".to_string(), "Brazil".to_string()), ("800g".to_string(), "Guatemala".to_string())]);
        let beans0 = b.weight_beans(1, 0.0);
        assert!(beans0.iter().all(|(w, _)| w.is_empty()));
    }

    #[test]
    fn beans_lines_with_percentages() {
        let b = base_entry();
        let lines = b.beans(1, 2.0);
        assert_eq!(lines, vec!["60% 1.2kg Brazil".to_string(), "40% 800g Guatemala".to_string()]);
        let lines0 = b.beans(1, 0.0);
        assert_eq!(lines0, vec!["60% Brazil".to_string(), "40% Guatemala".to_string()]);
    }

    #[test]
    fn beans_stop_at_unknown_coffee() {
        let mut b = base_entry();
        b.coffee_labels.remove("c2");
        assert_eq!(b.beans(1, 0.0), vec!["60% Brazil".to_string()]);
    }

    #[test]
    fn html_escape_matches_python() {
        assert_eq!(html_escape_text("<a href=\"x\">'&'</a>"), "&lt;a href=&quot;x&quot;&gt;&#x27;&amp;&#x27;&lt;/a&gt;");
    }

    // BlendMatching

    #[test]
    fn match_blend_by_id_or_ingredients() {
        let a = entry("b1", "Espresso", vec![("c1", 0.6), ("c2", 0.4)]);
        let same_id = Blend { label: "Other".into(), hr_id: Some("b1".into()), ..Blend::default() };
        assert!(match_blend_dict(&a, &same_id, false));
        assert!(!match_blend_dict(&a, &same_id, true), "label must match when requested");
        let same = entry("b9", "Espresso", vec![("c1", 0.6), ("c2", 0.4)]);
        assert!(match_blend_dict(&a, &same, true));
        let other_ratio = entry("b9", "Espresso", vec![("c1", 0.5), ("c2", 0.5)]);
        assert!(!match_blend_dict(&a, &other_ratio, true));
        let empty = Blend { label: "Espresso".into(), ..Blend::default() };
        assert!(!match_blend_dict(&empty, &empty, true));
    }

    #[test]
    fn blend_spec_stock_position_tries_name_then_ignores_it() {
        let mut e1 = base_entry();
        e1.blend = entry("b1", "Espresso", vec![("c1", 0.6), ("c2", 0.4)]);
        let mut e2 = base_entry();
        e2.blend = entry("b2", "Renamed", vec![("c1", 0.6), ("c2", 0.4)]);
        e2.stock = stock_item("store2", "Second", 3.0);
        let blends = vec![e1, e2];
        let spec = entry("x", "Espresso", vec![("c1", 0.6), ("c2", 0.4)]);
        assert_eq!(blend_spec_stock_position(&spec, "store1", &blends), Some(0));
        let renamed = entry("x", "Old Name", vec![("c1", 0.6), ("c2", 0.4)]);
        assert_eq!(blend_spec_stock_position(&renamed, "store2", &blends), Some(1));
        assert_eq!(blend_spec_stock_position(&spec, "nowhere", &blends), None);
    }

    #[test]
    fn epsilon_and_units_constants() {
        assert_eq!(STOCK_EPSILON, 0.01);
        assert_eq!(WEIGHT_UNITS, ["g", "Kg", "lb", "oz"]);
    }
}

//! Cupping (flavour) profile: the flavour labels and values, the total score, and the
//! start angle and aspect of the flavour wheel chart.
//!
//! Ported from `flavorDlg` in `cup_profile.py`, the score functions of `tgraphcanvas` in
//! `canvas.py` (`calcFlavorChartScoreFromFlavors`, `setFlavorChartScore`), and the load and
//! save code for the `flavors*` keys in `main.py`.

pub use crate::cupping_presets::{ARTISAN, C, CQI, COFFEE_GEEK, E, IIAC, INTELLIGENTSIA, SCA, SCAA, SWEET_MARIAS, WCRC};
use crate::py::py_float;
use crate::roast_properties::{decode_unicode_escape, encode_unicode_escape};
use artisan_pyliteral::Value;
use indexmap::IndexMap;

/// Entries of the default-label combo box, in order (`flavorDlg.defaultcombobox`).
/// Index 0 is the empty entry; the last entry is `*CUSTOM*`.
pub const DEFAULT_COMBO: [&str; 13] = [
    "", "artisan", "SCA", "SCAA", "CQI", "SweetMarias", "C", "E", "CoffeeGeek", "Intelligentsia", "IIAC", "WCRC",
    "*CUSTOM*",
];

/// Start angle used when a default label set is chosen.
pub const DEFAULT_START_ANGLE: i64 = 90;

/// Value of a new flavour and of every flavour after a default label set is chosen.
pub const DEFAULT_FLAVOR_VALUE: f64 = 5.0;

/// The preset label list for a combo box index (1 to 11), or `None` for the empty and custom entries.
pub fn preset_labels(combo_index: usize) -> Option<&'static [&'static str]> {
    Some(match combo_index {
        1 => ARTISAN,
        2 => SCA,
        3 => SCAA,
        4 => CQI,
        5 => SWEET_MARIAS,
        6 => C,
        7 => E,
        8 => COFFEE_GEEK,
        9 => INTELLIGENTSIA,
        10 => IIAC,
        11 => WCRC,
        _ => return None,
    })
}

/// Total score of a flavour list: the mean of the values scaled to 100, plus the correction.
///
/// An empty list scores 50, as `calcFlavorChartScoreFromFlavors` does.
pub fn total_score(flavors: &[f64], correction: f64) -> f64 {
    if flavors.is_empty() {
        return 50.0;
    }
    let mut score = 0.0;
    for f in flavors {
        score += f;
    }
    score /= flavors.len() as f64;
    score *= 10.0;
    score += correction;
    score
}

/// Sets every flavour so that the total score (without correction) is `value`.
///
/// Values outside `(0, 100]` are treated as 50, as `setFlavorChartScore` does.
pub fn set_total_score(flavors: &mut [f64], value: f64) {
    let value = if value <= 0.0 || value > 100.0 { 50.0 } else { value };
    let n = value / 10.0;
    for f in flavors.iter_mut() {
        *f = n;
    }
}

/// Converts a label typed with the two characters `\n` into a line break.
pub fn normalise_label(label: &str) -> String {
    if label.contains("\\n") {
        label.split("\\n").collect::<Vec<_>>().join("\n")
    } else {
        label.to_string()
    }
}

/// Flavour values and labels of the cupping profile.
#[derive(Debug, Clone, PartialEq)]
pub struct CuppingProfile {
    pub flavors: Vec<f64>,
    pub flavorlabels: Vec<String>,
    /// Correction added to the total score (`flavors_total_correction`), in `-10..=10`.
    pub flavors_total_correction: f64,
    /// Start angle of the chart in degrees (`flavorstartangle`).
    pub flavorstartangle: i64,
    /// Aspect ratio of the chart (`flavoraspect`), in `0.5..=2.0`.
    pub flavoraspect: f64,
    /// Labels the user typed for `*CUSTOM*` (`customflavorlabels`).
    pub customflavorlabels: Vec<String>,
}

impl Default for CuppingProfile {
    fn default() -> Self {
        let labels: Vec<String> = ARTISAN.iter().map(|s| s.to_string()).collect();
        CuppingProfile {
            flavors: vec![DEFAULT_FLAVOR_VALUE; labels.len()],
            flavorlabels: labels.clone(),
            flavors_total_correction: 0.0,
            flavorstartangle: DEFAULT_START_ANGLE,
            flavoraspect: 1.0,
            customflavorlabels: labels,
        }
    }
}

fn clamp_value(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

impl CuppingProfile {
    /// Reads the cupping keys from a profile, as `main.py` does when loading.
    pub fn from_profile(profile: &IndexMap<String, Value>) -> CuppingProfile {
        let mut c = CuppingProfile::default();
        if let Some(Value::List(fl)) | Some(Value::Tuple(fl)) = profile.get("flavors") {
            c.flavors = fl
                .iter()
                .map(|v| value_to_f64(v).unwrap_or(0.0))
                .map(|v| clamp_value(v, 0.0, 10.0))
                .collect();
        }
        if let Some(Value::List(ls)) | Some(Value::Tuple(ls)) = profile.get("flavorlabels") {
            c.flavorlabels = ls
                .iter()
                .map(|v| match v {
                    Value::Str(s) => decode_unicode_escape(s).unwrap_or_default(),
                    _ => String::new(),
                })
                .collect();
        }
        // keep the flavour values and labels the same length
        if c.flavorlabels.len() > c.flavors.len() {
            let missing = c.flavorlabels.len() - c.flavors.len();
            for _ in 0..missing {
                c.flavors.push(DEFAULT_FLAVOR_VALUE);
            }
        } else {
            c.flavors.truncate(c.flavorlabels.len());
        }
        c.flavors_total_correction = match profile.get("flavors_total_correction").and_then(value_to_f64) {
            Some(v) => clamp_value(v, -10.0, 10.0),
            None => 0.0,
        };
        if let Some(v) = profile.get("flavorstartangle").and_then(value_to_i64) {
            c.flavorstartangle = v;
        }
        c.flavoraspect = match profile.get("flavoraspect").and_then(value_to_f64) {
            Some(v) => clamp_value(v, 0.5, 2.0),
            None => 1.0,
        };
        c
    }

    /// Writes the cupping keys into a profile dictionary.
    pub fn write_profile(&self, profile: &mut IndexMap<String, Value>) {
        profile.insert("flavors".into(), Value::List(self.flavors.iter().map(|f| Value::Float(*f)).collect()));
        profile.insert("flavors_total_correction".into(), Value::Float(self.flavors_total_correction));
        profile.insert(
            "flavorlabels".into(),
            Value::List(self.flavorlabels.iter().map(|l| Value::Str(encode_unicode_escape(l))).collect()),
        );
        profile.insert("flavorstartangle".into(), Value::Int(self.flavorstartangle));
        profile.insert("flavoraspect".into(), Value::Float(self.flavoraspect));
    }

    /// Total score of the profile.
    pub fn total_score(&self) -> f64 {
        total_score(&self.flavors, self.flavors_total_correction)
    }

    /// Value shown for flavour `i`. Profiles from before version 0.5.0 store values in `0..1`,
    /// which are scaled back to `0..10` for display (`createFlavorTable`).
    pub fn display_value(&self, i: usize) -> f64 {
        let v = self.flavors[i];
        let legacy = self.flavors.first().is_some_and(|f| *f < 1.0) && self.flavors.last().is_some_and(|f| *f < 1.0);
        if legacy {
            v * 10.0
        } else {
            v
        }
    }

    /// `setdefault`: applies a default label set chosen from the combo box.
    ///
    /// `last_index` is the previously selected combo entry. Leaving `*CUSTOM*` stores the
    /// current labels as the custom set. Returns `false` when the labels were not changed.
    pub fn apply_default(&mut self, dindex: usize, last_index: usize) -> bool {
        let last = DEFAULT_COMBO.len() - 1;
        if last_index == last {
            self.customflavorlabels = self.flavorlabels.clone();
        }
        if dindex > 0 || dindex < last {
            self.flavorstartangle = DEFAULT_START_ANGLE;
        }
        let labels: Vec<String> = match preset_labels(dindex) {
            Some(p) => p.iter().map(|s| s.to_string()).collect(),
            None if dindex == last => self.customflavorlabels.clone(),
            None => return false,
        };
        self.flavors = vec![DEFAULT_FLAVOR_VALUE; labels.len()];
        self.flavorlabels = labels;
        true
    }

    /// `addlabel`: appends a `???` flavour with the default value.
    pub fn add_label(&mut self) {
        self.flavorlabels.push("???".into());
        self.flavors.push(DEFAULT_FLAVOR_VALUE);
    }

    /// `poplabel`: removes the last flavour, keeping at least one.
    pub fn pop_label(&mut self) {
        let n = self.flavors.len();
        if n > 1 {
            self.flavors.truncate(n - 1);
            self.flavorlabels.truncate(n - 1);
        }
    }

    /// Moves a flavour from `source` to `target` (`moveItem`).
    pub fn move_item(&mut self, source: usize, target: usize) {
        move_item(&mut self.flavors, source, target);
        move_item(&mut self.flavorlabels, source, target);
    }

    /// Swaps two flavours (`swapItems`, used when the Alt/Option key is held).
    pub fn swap_items(&mut self, source: usize, target: usize) {
        self.flavors.swap(source, target);
        self.flavorlabels.swap(source, target);
    }

    /// `moveLeft`: rotates the chart by 5 degrees.
    pub fn move_left(&mut self) {
        self.flavorstartangle += 5;
    }

    /// `moveRight`: rotates the chart back by 5 degrees.
    pub fn move_right(&mut self) {
        self.flavorstartangle -= 5;
    }

    /// Sets the correction, limited to the spin box range `-10..=10`.
    pub fn set_correction(&mut self, v: f64) {
        self.flavors_total_correction = clamp_value(v, -10.0, 10.0);
    }

    /// Sets the aspect ratio, limited to the spin box range `0.5..=2.0`.
    pub fn set_aspect(&mut self, v: f64) {
        self.flavoraspect = clamp_value(v, 0.5, 2.0);
    }
}

/// `moveItem`: `l.insert(target, l.pop(source))`.
fn move_item<T>(l: &mut Vec<T>, source: usize, target: usize) {
    let item = l.remove(source);
    l.insert(target, item);
}

fn value_to_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Str(s) => py_float(s),
        _ => None,
    }
}

fn value_to_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Float(f) if f.is_finite() => Some(f.trunc() as i64),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_scores_fifty() {
        assert_eq!(total_score(&[], 3.0), 50.0);
    }

    #[test]
    fn set_score_out_of_range_is_fifty() {
        let mut f = vec![5.0; 3];
        set_total_score(&mut f, 120.0);
        assert_eq!(f, vec![5.0; 3]);
        set_total_score(&mut f, 0.0);
        assert_eq!(f, vec![5.0; 3]);
    }

    #[test]
    fn list_operations() {
        let mut c = CuppingProfile::default();
        let n = c.flavors.len();
        c.add_label();
        assert_eq!(c.flavorlabels.last().map(String::as_str), Some("???"));
        assert_eq!(c.flavors.len(), n + 1);
        c.pop_label();
        c.pop_label();
        assert_eq!(c.flavors.len(), n - 1);
        c.move_item(0, 2);
        assert_eq!(c.flavorlabels[2], ARTISAN[0]);
        // after the move the list starts with Aftertaste, Clean Cup; swapping them gives Clean Cup first
        c.swap_items(0, 1);
        assert_eq!(c.flavorlabels[0], ARTISAN[2]);
        assert_eq!(c.flavorlabels[1], ARTISAN[1]);
    }

    #[test]
    fn default_combo_sets_labels_and_angle() {
        let mut c = CuppingProfile { flavorstartangle: 10, ..CuppingProfile::default() };
        assert!(c.apply_default(2, 0));
        assert_eq!(c.flavorlabels.len(), SCA.len());
        assert!(c.flavors.iter().all(|f| *f == 5.0));
        assert_eq!(c.flavorstartangle, 90);
        assert!(!c.apply_default(0, 0));
    }

    #[test]
    fn normalise_label_turns_escaped_newlines() {
        assert_eq!(normalise_label("a\\nb"), "a\nb");
        assert_eq!(normalise_label("plain"), "plain");
    }
}

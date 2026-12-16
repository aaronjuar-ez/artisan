//! Weight items and the weighing thresholds of `plus/weight.py`.
//!
//! The scale state machines and the displays are not ported. What is kept is the
//! item model and the pure rules for expected and filled container weights.

/// Which kind of weighing a [`WeightItem`] belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeightItemKind {
    /// Green coffee, weighed before roasting.
    Green,
    /// Roasted coffee, weighed after roasting.
    Roasted,
}

/// A batch to weigh, from a scheduled item or a completed roast.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightItem {
    /// Kind of weighing.
    pub kind: WeightItemKind,
    /// ID of the scheduled item or completed roast.
    pub uuid: String,
    /// Batch number and roast name, or the schedule item name.
    pub title: String,
    /// Blend name, or `None` for a single coffee.
    pub blend_name: Option<String>,
    /// HTML description shown in the scheduler tooltip.
    pub description: String,
    /// `(ratio, component name)` per component. A single coffee has one entry with ratio 1.
    pub descriptions: Vec<(f64, String)>,
    /// Position string such as `"2/5"`.
    pub position: String,
    /// Batch size in kg (target weight for green items).
    pub weight: f64,
    /// Expected yield in kg. Only meaningful for roasted items.
    pub weight_estimate: f64,
    /// Display unit, an index into `artisan_units::WEIGHT_UNITS`.
    pub weight_unit_idx: usize,
}

/// Thresholds and tolerances in grams and percent, as in `WeightManager`.
pub mod thresholds {
    /// Smallest stable weight change that is recognized, in g.
    pub const MIN_STABLE_WEIGHT_CHANGE: i64 = 2;
    /// Smallest custom empty bucket weight, in g.
    pub const MIN_CUSTOM_EMPTY_BUCKET_WEIGHT: i64 = 15;
    /// Smallest empty bucket weight, in g.
    pub const MIN_EMPTY_BUCKET_WEIGHT: i64 = 200;
    /// Largest empty bucket weight, in g.
    pub const MAX_EMPTY_BUCKET_WEIGHT: i64 = 4000;
    /// Smallest empty bucket as percent of the batch size.
    pub const MIN_EMPTY_BUCKET_WEIGHT_BATCH_PERCENT: i64 = 5;
    /// Largest empty bucket as percent of the batch size.
    pub const MAX_EMPTY_BUCKET_WEIGHT_BATCH_PERCENT: i64 = 25;
    /// Smallest tolerance for recognizing an empty green bucket, in g.
    pub const MIN_EMPTY_BUCKET_RECOGNITION_TOLERANCE: i64 = 10;
    /// Tolerance for recognizing an empty green bucket, percent of the bucket weight.
    pub const EMPTY_BUCKET_RECOGNITION_TOLERANCE_PERCENT: f64 = 5.0;
    /// Empty scale tolerance when the readability is below 1 g, in g.
    pub const EMPTY_SCALE_RECOGNITION_TOLERANCE_TIGHT: i64 = 30;
    /// Empty scale tolerance when the readability is 1 g or more, in g.
    pub const EMPTY_SCALE_RECOGNITION_TOLERANCE_LOOSE: i64 = 150;
    /// Tolerance for restarting after a cancelled step, in g.
    pub const CANCELED_STEP_RECOGNITION_TOLERANCE: i64 = 15;
    /// Tolerance for restarting after a completed step, in g.
    pub const DONE_STEP_RECOGNITION_TOLERANCE: i64 = 15;
    /// Tolerance for restarting after a swapped bucket, in g.
    pub const SWAP_STEP_RECOGNITION_TOLERANCE: i64 = 15;
    /// Tolerance for a filled roasted container, percent of the estimate.
    pub const ROASTED_BUCKET_TOLERANCE: i64 = 15;
    /// Tolerance for removing the roasted bucket, in g.
    pub const ROASTED_BUCKET_REMOVAL_TOLERANCE: i64 = 15;
    /// Weight above the empty scale needed for a tap-cancel, in g.
    pub const TAP_CANCEL_THRESHOLD: i64 = 100;
    /// Time for the weight to fall back for a tap-cancel, in ms.
    pub const TAP_CANCEL_PERIOD: i64 = 400;
    /// Time the CANCEL message stays on screen, in ms.
    pub const WAIT_BEFORE_CANCEL: i64 = 3000;
    /// Time the DONE message stays on screen, in ms.
    pub const WAIT_BEFORE_DONE: i64 = 3000;
}

/// Python `roasted_container_weight`: the weight of the roasted container from the
/// configured container list, in g, rounded. `None` if the index is out of range.
#[must_use]
pub fn roasted_container_weight(container_weights: &[f64], idx: isize) -> Option<i64> {
    let i = usize::try_from(idx).ok()?;
    container_weights.get(i).map(|w| w.round_ties_even() as i64)
}

/// Python `expected_roasted_weight`: the expected total weight (container plus
/// roasted coffee) in g, from the item's estimate in kg. `None` if either is missing.
#[must_use]
pub fn expected_roasted_weight(container_weight_g: Option<i64>, estimate_kg: Option<f64>) -> Option<i64> {
    let container = container_weight_g?;
    let kg = estimate_kg?;
    Some((kg * 1000.0 + container as f64).round_ties_even() as i64)
}

/// Python `filled_roasted_bucket_estimated_minimal_weight`: the lower bound (g) of the
/// filled roasted bucket for an estimate of `estimated_roasted_kg`.
#[must_use]
pub fn filled_roasted_bucket_estimated_minimal_weight(estimated_roasted_kg: f64, roasted_bucket_g: f64) -> f64 {
    let estimated = estimated_roasted_kg * 1000.0 + roasted_bucket_g;
    estimated - estimated * thresholds::ROASTED_BUCKET_TOLERANCE as f64 / 100.0
}

/// Python `filled_roasted_bucket_estimated_maximal_weight`: as the minimal bound, but
/// from the batch size in kg.
#[must_use]
pub fn filled_roasted_bucket_estimated_maximal_weight(batchsize_kg: f64, roasted_bucket_g: f64) -> f64 {
    let estimated = batchsize_kg * 1000.0 + roasted_bucket_g;
    estimated - estimated * thresholds::ROASTED_BUCKET_TOLERANCE as f64 / 100.0
}

/// Python `filled_roasted_container_placed`: whether the roasted coffee weight
/// (filled container minus bucket) is within the tolerance of the estimate.
#[must_use]
pub fn filled_roasted_container_placed(filled_container_g: i64, estimated_roasted_kg: f64, roasted_bucket_g: f64) -> bool {
    let estimated_g = estimated_roasted_kg * 1000.0;
    let actual = filled_container_g as f64 - roasted_bucket_g;
    (estimated_g - actual).abs() < estimated_g * thresholds::ROASTED_BUCKET_TOLERANCE as f64 / 100.0
}

/// Python `empty_scale_tolerance`: the tolerance (g) for recognizing an empty scale,
/// from the scale readability in g.
#[must_use]
pub fn empty_scale_tolerance(readability_g: f64) -> i64 {
    if readability_g >= 1.0 {
        thresholds::EMPTY_SCALE_RECOGNITION_TOLERANCE_LOOSE
    } else {
        thresholds::EMPTY_SCALE_RECOGNITION_TOLERANCE_TIGHT
    }
}

/// Python `scale_empty`: whether `current_g` is within `tolerance_g` of `empty_g`.
#[must_use]
pub fn scale_empty(empty_g: i64, current_g: i64, tolerance_g: i64) -> bool {
    (empty_g - current_g).abs() <= tolerance_g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_match_python() {
        use thresholds::*;
        assert_eq!(MIN_STABLE_WEIGHT_CHANGE, 2);
        assert_eq!(MIN_CUSTOM_EMPTY_BUCKET_WEIGHT, 15);
        assert_eq!(MIN_EMPTY_BUCKET_RECOGNITION_TOLERANCE, 10);
        assert_eq!(ROASTED_BUCKET_TOLERANCE, 15);
        assert_eq!(TAP_CANCEL_THRESHOLD, 100);
        assert_eq!(WAIT_BEFORE_DONE, 3000);
        assert_eq!(WAIT_BEFORE_CANCEL, 3000);
        assert_eq!(MIN_EMPTY_BUCKET_WEIGHT, 200);
        assert_eq!(MAX_EMPTY_BUCKET_WEIGHT, 4000);
        assert_eq!(EMPTY_SCALE_RECOGNITION_TOLERANCE_LOOSE, 150);
        assert_eq!(EMPTY_SCALE_RECOGNITION_TOLERANCE_TIGHT, 30);
    }

    #[test]
    fn container_weight_by_index() {
        let weights = [100.0, 150.4, 200.6];
        assert_eq!(roasted_container_weight(&weights, 1), Some(150));
        assert_eq!(roasted_container_weight(&weights, 2), Some(201));
        assert_eq!(roasted_container_weight(&weights, 3), None);
        assert_eq!(roasted_container_weight(&weights, -1), None);
    }

    #[test]
    fn expected_total_weight() {
        // 0.85 kg estimate in a 200 g container
        assert_eq!(expected_roasted_weight(Some(200), Some(0.85)), Some(1050));
        assert_eq!(expected_roasted_weight(None, Some(0.85)), None);
        assert_eq!(expected_roasted_weight(Some(200), None), None);
    }

    #[test]
    fn minimal_and_maximal_bounds() {
        let min = filled_roasted_bucket_estimated_minimal_weight(0.85, 150.0);
        assert_eq!(min, 1000.0 - 1000.0 * 15.0 / 100.0);
        let max = filled_roasted_bucket_estimated_maximal_weight(1.0, 150.0);
        assert!((max - (1150.0 - 1150.0 * 0.15)).abs() < 1e-9);
    }

    #[test]
    fn filled_container_tolerance() {
        // 995 g filled, 150 g bucket: 845 g roasted vs 850 g +-15%
        assert!(filled_roasted_container_placed(995, 0.85, 150.0));
        // 1200 g filled: 1050 g roasted, outside
        assert!(!filled_roasted_container_placed(1200, 0.85, 150.0));
    }

    #[test]
    fn empty_scale_rules() {
        assert_eq!(empty_scale_tolerance(1.0), 150);
        assert_eq!(empty_scale_tolerance(0.1), 30);
        assert!(scale_empty(0, 25, 30));
        assert!(!scale_empty(0, 31, 30));
    }

    #[test]
    fn weight_item_model() {
        let item = WeightItem {
            kind: WeightItemKind::Green,
            uuid: "u".into(),
            title: "Roast 1".into(),
            blend_name: None,
            description: String::new(),
            descriptions: vec![(1.0, "Brazil".into())],
            position: "1/3".into(),
            weight: 12.0,
            weight_estimate: 0.0,
            weight_unit_idx: 1,
        };
        assert_eq!(item.kind, WeightItemKind::Green);
        assert_ne!(item.kind, WeightItemKind::Roasted);
        assert_eq!(item.descriptions[0].1, "Brazil");
    }
}

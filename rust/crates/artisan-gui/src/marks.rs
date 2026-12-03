//! Chart geometry for special events: marker shapes per event type, the slider step path and
//! hover hit tests. Plain functions over numbers, so they are tested without egui.

use egui_plot::MarkerShape;

/// Slider values the step band shows, as Artisan's default slider range.
pub const STEP_RANGE: (f64, f64) = (0.0, 100.0);

/// Number of marker series: the four custom types, then untyped events.
pub const MARKER_SLOTS: usize = 5;

/// Index of the marker series for an event type. Types `0..=3` have their own series, and
/// everything else (untyped `--` events) shares the last one.
pub fn marker_slot(etype: i64) -> usize {
    match etype {
        0..=3 => etype as usize,
        _ => MARKER_SLOTS - 1,
    }
}

/// Monochrome marker shape for an event type. The shapes differ, so types can be told apart
/// without colour.
pub fn marker_shape(slot: usize) -> MarkerShape {
    match slot {
        0 => MarkerShape::Circle,
        1 => MarkerShape::Square,
        2 => MarkerShape::Up,
        3 => MarkerShape::Diamond,
        _ => MarkerShape::Plus,
    }
}

/// Plot y for a slider value in the step band that starts at `bottom` and is `height` tall.
/// Values outside [`STEP_RANGE`] are clamped to the band.
pub fn step_y(value: f64, bottom: f64, height: f64) -> f64 {
    let (lo, hi) = STEP_RANGE;
    let frac = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
    bottom + frac * height
}

/// Points of a step line through `(t, value)` samples. Each value holds until the next sample
/// time, and the last one runs on to `t_end`. `map` converts values to plot y. Empty input
/// gives an empty path.
pub fn step_path(samples: &[(f64, f64)], t_end: f64, map: impl Fn(f64) -> f64) -> Vec<[f64; 2]> {
    let mut path = Vec::with_capacity(samples.len() * 2 + 1);
    let mut last: Option<(f64, f64)> = None;
    for &(t, v) in samples {
        let y = map(v);
        if let Some((_, prev_y)) = last {
            path.push([t, prev_y]);
        }
        path.push([t, y]);
        last = Some((t, y));
    }
    if let Some((t, y)) = last {
        path.push([t_end.max(t), y]);
    }
    path
}

/// Index of the marker nearest to `pointer` within `radius`, in screen units. Ties go to the
/// earlier marker.
pub fn nearest_within(pointer: [f32; 2], markers: &[[f32; 2]], radius: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, m) in markers.iter().enumerate() {
        let d = ((m[0] - pointer[0]).powi(2) + (m[1] - pointer[1]).powi(2)).sqrt();
        if d > radius {
            continue;
        }
        match best {
            Some((_, bd)) if d >= bd => {}
            _ => best = Some((i, d)),
        }
    }
    best.map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_types_have_their_own_series_and_untyped_shares_the_last() {
        let slots: Vec<usize> = [0, 1, 2, 3, 4, 9, -1].into_iter().map(marker_slot).collect();
        assert_eq!(slots, vec![0, 1, 2, 3, 4, 4, 4]);
    }

    #[test]
    fn each_slot_has_a_distinct_shape() {
        let shapes: Vec<String> = (0..MARKER_SLOTS).map(|s| format!("{:?}", marker_shape(s))).collect();
        let mut unique = shapes.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), MARKER_SLOTS, "{shapes:?}");
    }

    #[test]
    fn step_y_maps_the_range_into_the_band_and_clamps() {
        assert_eq!(step_y(0.0, 10.0, 5.0), 10.0);
        assert_eq!(step_y(100.0, 10.0, 5.0), 15.0);
        assert_eq!(step_y(50.0, 10.0, 5.0), 12.5);
        assert_eq!(step_y(-20.0, 10.0, 5.0), 10.0);
        assert_eq!(step_y(400.0, 10.0, 5.0), 15.0);
    }

    #[test]
    fn step_path_holds_each_value_until_the_next_sample() {
        let path = step_path(&[(1.0, 10.0), (3.0, 20.0)], 5.0, |v| v);
        assert_eq!(path, vec![[1.0, 10.0], [3.0, 10.0], [3.0, 20.0], [5.0, 20.0]]);
    }

    #[test]
    fn step_path_empty_and_single_sample() {
        assert!(step_path(&[], 5.0, |v| v).is_empty());
        assert_eq!(step_path(&[(2.0, 7.0)], 6.0, |v| v * 2.0), vec![[2.0, 14.0], [6.0, 14.0]]);
    }

    #[test]
    fn step_path_end_never_precedes_the_last_sample() {
        let path = step_path(&[(4.0, 1.0)], 2.0, |v| v);
        assert_eq!(path.last(), Some(&[4.0, 1.0]));
    }

    #[test]
    fn nearest_marker_needs_to_be_within_the_radius() {
        let markers = [[0.0, 0.0], [10.0, 0.0], [3.0, 4.0]];
        assert_eq!(nearest_within([9.0, 1.0], &markers, 5.0), Some(1));
        assert_eq!(nearest_within([50.0, 50.0], &markers, 5.0), None);
        assert_eq!(nearest_within([3.0, 3.0], &markers, 5.0), Some(2));
    }

    #[test]
    fn nearest_marker_ties_go_to_the_earlier_one() {
        let markers = [[-1.0, 0.0], [1.0, 0.0]];
        assert_eq!(nearest_within([0.0, 0.0], &markers, 2.0), Some(0));
    }
}

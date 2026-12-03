//! Geometry and painting of the flavour radar chart (`flavorchart` in `canvas.py`).
//!
//! Vertices are computed in unit space first, so the tests do not depend on egui. The aspect
//! ratio stretches the vertical axis as matplotlib's `set_aspect` does in the Python chart.

use egui::{Color32, Painter, Pos2, Rect, Stroke};

/// Vertices of the flavour profile in unit space (x right, y up), each within the unit circle
/// scaled by `aspect` along y. Value 10 lies on the rim. Values are clamped to `0..=10`.
pub fn vertices(values: &[f64], start_angle_deg: f64, aspect: f64) -> Vec<[f64; 2]> {
    let n = values.len();
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let r = (v / 10.0).clamp(0.0, 1.0);
            let a = spoke_angle(start_angle_deg, i, n);
            [r * a.cos(), r * a.sin() * aspect]
        })
        .collect()
}

/// Angle in radians of spoke `i` of `n`.
pub fn spoke_angle(start_angle_deg: f64, i: usize, n: usize) -> f64 {
    (start_angle_deg + 360.0 * i as f64 / n.max(1) as f64).to_radians()
}

/// Paints the radar inside `rect`: hairline rings and spokes in `grid`, the flavour outline in
/// `data`. The chart is fitted to the smaller side of `rect`.
pub fn paint(painter: &Painter, rect: Rect, values: &[f64], start_angle_deg: f64, aspect: f64, grid: Color32, data: Color32) {
    let aspect = aspect.clamp(0.5, 2.0);
    let half = (rect.width().min(rect.height()) * 0.5 - 4.0).max(1.0) as f64;
    // the unit ellipse spans `aspect` along y, so scale to fit the larger extent
    let scale = half / aspect.max(1.0);
    let center = rect.center();
    let to_pos = |p: [f64; 2]| Pos2::new(center.x + (p[0] * scale) as f32, center.y - (p[1] * scale) as f32);
    let hairline = Stroke::new(1.0, grid);

    for ring in [0.25, 0.5, 0.75, 1.0] {
        let steps = 72;
        let pts: Vec<Pos2> = (0..=steps)
            .map(|k| {
                let t = std::f64::consts::TAU * k as f64 / steps as f64;
                to_pos([ring * t.cos(), ring * t.sin() * aspect])
            })
            .collect();
        for w in pts.windows(2) {
            painter.line_segment([w[0], w[1]], hairline);
        }
    }

    let n = values.len();
    for i in 0..n {
        let a = spoke_angle(start_angle_deg, i, n);
        painter.line_segment([center, to_pos([a.cos(), a.sin() * aspect])], hairline);
    }

    let verts = vertices(values, start_angle_deg, aspect);
    if verts.len() >= 2 {
        let outline = Stroke::new(1.0, data);
        for i in 0..verts.len() {
            let a = to_pos(verts[i]);
            let b = to_pos(verts[(i + 1) % verts.len()]);
            painter.line_segment([a, b], outline);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_spoke_at_start_angle() {
        let v = vertices(&[10.0, 10.0, 10.0, 10.0], 90.0, 1.0);
        assert_eq!(v.len(), 4);
        assert!(v[0][0].abs() < 1e-9 && (v[0][1] - 1.0).abs() < 1e-9);
        assert!((v[2][0]).abs() < 1e-9 && (v[2][1] + 1.0).abs() < 1e-9);
    }

    #[test]
    fn values_scale_radius_and_clamp() {
        let v = vertices(&[5.0, 20.0, -4.0], 0.0, 1.0);
        assert!((v[0][0] - 0.5).abs() < 1e-9);
        // spoke 1 of 3 sits at 120 degrees, so its radius 1.0 gives x = cos 120 = -0.5
        assert!((v[1][0] + 0.5).abs() < 1e-9);
        assert!((v[1][1] - 3f64.sqrt() / 2.0).abs() < 1e-9);
        assert_eq!(v[2], [0.0, 0.0]);
    }

    #[test]
    fn aspect_stretches_vertical_axis() {
        let v = vertices(&[10.0], 90.0, 2.0);
        assert!((v[0][1] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn empty_profile_has_no_vertices() {
        assert!(vertices(&[], 90.0, 1.0).is_empty());
    }
}

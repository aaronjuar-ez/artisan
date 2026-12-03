//! Colour cycle of the comparator: matplotlib's `tab10` colormap sampled at
//! `numpy.linspace(0, 1, 10)`, which yields the ten tab10 colours in order, and the
//! desaturated "gray" variant used for inactive profiles.

/// The ten `tab10` base colours as RGB bytes.
const TAB10: [[u8; 3]; 10] = [
    [31, 119, 180],
    [255, 127, 14],
    [44, 160, 44],
    [214, 39, 40],
    [148, 103, 189],
    [140, 86, 75],
    [227, 119, 194],
    [127, 127, 127],
    [188, 189, 34],
    [23, 190, 207],
];

/// Available base colours (RGBA floats), in the order the comparator hands them out.
pub fn tab10_colors() -> Vec<[f64; 4]> {
    TAB10
        .iter()
        .map(|c| [c[0] as f64 / 255.0, c[1] as f64 / 255.0, c[2] as f64 / 255.0, 1.0])
        .collect()
}

/// Gray variant of a colour: same HSL lightness and alpha, saturation 0 (`QColor.fromHslF`).
pub fn gray_of(color: [f64; 4]) -> [f64; 4] {
    let max = color[0].max(color[1]).max(color[2]);
    let min = color[0].min(color[1]).min(color[2]);
    let l = (max + min) / 2.0;
    [l, l, l, color[3]]
}

/// `QColor.name()` for an RGB colour: lowercase `#rrggbb`.
pub fn color_hex(color: [f64; 4]) -> String {
    let to8 = |c: f64| (c * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", to8(color[0]), to8(color[1]), to8(color[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_has_ten_distinct_colours() {
        let c = tab10_colors();
        assert_eq!(c.len(), 10);
        assert_eq!(color_hex(c[0]), "#1f77b4");
        assert_eq!(color_hex(c[9]), "#17becf");
    }

    #[test]
    fn gray_uses_lightness() {
        let g = gray_of([1.0, 0.0, 0.0, 1.0]);
        assert!((g[0] - 0.5).abs() < 1e-12);
        assert_eq!(g[0], g[1]);
        assert_eq!(g[3], 1.0);
    }
}

//! Colours of the extra devices. Artisan stores them as text: `#rgb`, `#rrggbb`, `#rrggbbaa`, or one
//! of matplotlib's names. Python sets them from a colour dialog; the panel takes the text as typed.
//! This is a port of the parser in `artisan-gui/src/extras.rs`.

use egui::Color32;

/// Parses a stored colour. Returns `None` for text that is neither a hex colour nor a known name.
/// The alpha of `#rrggbbaa` is ignored: the swatch is drawn opaque.
pub fn parse_colour(s: &str) -> Option<Color32> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let digit = |i: usize| u8::from_str_radix(hex.get(i..i + 1)?, 16).ok();
        let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        return match hex.len() {
            3 => Some(Color32::from_rgb(digit(0)? * 17, digit(1)? * 17, digit(2)? * 17)),
            6 | 8 => Some(Color32::from_rgb(byte(0)?, byte(2)?, byte(4)?)),
            _ => None,
        };
    }
    let rgb = match s.to_ascii_lowercase().as_str() {
        "black" | "k" => (0, 0, 0),
        "white" | "w" => (255, 255, 255),
        "red" | "r" => (255, 0, 0),
        "green" | "g" => (0, 128, 0),
        "blue" | "b" => (0, 0, 255),
        "cyan" | "c" => (0, 191, 191),
        "magenta" | "m" => (191, 0, 191),
        "yellow" | "y" => (191, 191, 0),
        "grey" | "gray" => (128, 128, 128),
        "orange" => (255, 165, 0),
        "purple" => (128, 0, 128),
        "brown" => (165, 42, 42),
        "pink" => (255, 192, 203),
        "navy" => (0, 0, 128),
        "olive" => (128, 128, 0),
        "teal" => (0, 128, 128),
        "maroon" => (128, 0, 0),
        "lime" => (0, 255, 0),
        "silver" => (192, 192, 192),
        "tomato" => (255, 99, 71),
        "slategrey" | "slategray" => (112, 128, 144),
        "lightgrey" | "lightgray" => (211, 211, 211),
        "darkgrey" | "darkgray" => (169, 169, 169),
        _ => return None,
    };
    Some(Color32::from_rgb(rgb.0, rgb.1, rgb.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_names_parse() {
        assert_eq!(parse_colour("#54804e"), Some(Color32::from_rgb(0x54, 0x80, 0x4e)));
        assert_eq!(parse_colour("#fff"), Some(Color32::WHITE));
        assert_eq!(parse_colour("#ad0427ff"), Some(Color32::from_rgb(0xad, 0x04, 0x27)));
        assert_eq!(parse_colour("black"), Some(Color32::BLACK));
        assert_eq!(parse_colour("#12345"), None);
        assert_eq!(parse_colour("chartreuse-ish"), None);
        assert_eq!(parse_colour(""), None);
    }
}

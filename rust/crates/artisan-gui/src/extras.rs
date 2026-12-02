//! Extra-device curves of a loaded profile, as `canvas.redraw` draws them.
//!
//! Each extra device has two channels (`extratemp1[i]`, `extratemp2[i]`) on its own time axis
//! (`extratimex[i]`). A channel is drawn when its `extraCurveVisibilityN[i]` is true (missing
//! entries count as true), against the RoR axis when `extraDeltaN[i]` is set, in the stored
//! `extradevicecolorN[i]`, and labelled with `device_name_subst(extranameN[i])`.
//! Python loops over the shortest of the time, temperature, colour and name lists.
//!
//! Python smooths the stored values before drawing; with its default "Smooth Spikes" on, the
//! `-1` dropouts never reach the plot. Here the stored values are drawn as they are, with `-1`
//! and `None` left out as gaps. Line widths, styles, markers and fills are not used: the chart
//! draws every curve as a thin solid line.

use artisan_pyliteral::Value;
use artisan_profile::Profile;
use eframe::egui::Color32;

/// One channel of an extra device, placed on the view's time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtraCurve {
    /// The channel name after `device_name_subst`.
    pub label: String,
    /// The stored colour text, e.g. `#54804e` or `black`.
    pub color: String,
    /// Drawn against the RoR axis instead of the temperature axis.
    pub on_delta: bool,
    /// Seconds relative to the view's origin (CHARGE).
    pub t: Vec<f64>,
    /// Stored readings, NaN where Python holds `-1` or `None`.
    pub values: Vec<f64>,
}

/// Artisan's default event type names, used when a profile has no `etypes`.
const DEFAULT_ETYPES: [&str; 4] = ["Air", "Drum", "Damper", "Burner"];

fn list<'a>(profile: &'a Profile, key: &str) -> &'a [Value] {
    profile.get(key).and_then(Value::as_seq).unwrap_or(&[])
}

fn flag(profile: &Profile, key: &str, i: usize, default: bool) -> bool {
    list(profile, key).get(i).and_then(Value::as_bool).unwrap_or(default)
}

fn text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_owned()
}

fn numbers(v: Option<&Value>) -> Vec<f64> {
    v.and_then(Value::as_seq)
        .unwrap_or(&[])
        .iter()
        .map(|x| x.as_f64().filter(|&y| y != -1.0).unwrap_or(f64::NAN))
        .collect()
}

/// The visible extra-device channels of `profile`, with times shifted by `origin`.
pub fn extra_curves(profile: &Profile, origin: f64) -> Vec<ExtraCurve> {
    let etypes: Vec<String> = {
        let stored = list(profile, "etypes");
        (0..4)
            .map(|k| stored.get(k).and_then(Value::as_str).unwrap_or(DEFAULT_ETYPES[k]).to_owned())
            .collect()
    };
    let mode = profile.mode().to_string();
    let timex = list(profile, "extratimex");
    let channels = [
        (list(profile, "extratemp1"), list(profile, "extradevicecolor1"), list(profile, "extraname1")),
        (list(profile, "extratemp2"), list(profile, "extradevicecolor2"), list(profile, "extraname2")),
    ];
    let n = channels
        .iter()
        .map(|(temp, color, name)| temp.len().min(color.len()).min(name.len()))
        .fold(timex.len(), usize::min);

    let mut out = Vec::new();
    for i in 0..n {
        let t: Vec<f64> = numbers(timex.get(i)).into_iter().map(|x| x - origin).collect();
        for (c, (temp, color, name)) in channels.iter().enumerate() {
            let k = c + 1;
            if !flag(profile, &format!("extraCurveVisibility{k}"), i, true) {
                continue;
            }
            let mut values = numbers(temp.get(i));
            values.resize(t.len(), f64::NAN);
            out.push(ExtraCurve {
                label: device_name_subst(&text(name.get(i)), &etypes, &mode),
                color: text(color.get(i)),
                on_delta: flag(profile, &format!("extraDelta{k}"), i, false),
                t: t.clone(),
                values,
            });
        }
    }
    out
}

/// Python `device_name.format(etypes[0], etypes[1], etypes[2], etypes[3], mode)`, returning the
/// name unchanged when the format fails (a stray brace, a name like `t{FCS}`, an index past 4).
/// Format specs and conversions (`{0:>5}`, `{0!r}`) are not interpreted; such names stay as they are.
pub fn device_name_subst(name: &str, etypes: &[String], mode: &str) -> String {
    let args: Vec<&str> = etypes.iter().map(String::as_str).take(4).chain([mode]).collect();
    let mut out = String::new();
    let mut chars = name.chars().peekable();
    let mut auto: Option<usize> = None;
    let mut manual = false;
    while let Some(ch) = chars.next() {
        match ch {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '}' => return name.to_owned(),
            '{' => {
                let mut field = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => field.push(c),
                        None => return name.to_owned(),
                    }
                }
                let index = if field.is_empty() {
                    if manual {
                        return name.to_owned();
                    }
                    let next = auto.map_or(0, |a| a + 1);
                    auto = Some(next);
                    next
                } else {
                    if auto.is_some() {
                        return name.to_owned();
                    }
                    manual = true;
                    match field.parse::<usize>() {
                        Ok(k) if field.bytes().all(|b| b.is_ascii_digit()) => k,
                        _ => return name.to_owned(),
                    }
                };
                match args.get(index) {
                    Some(a) => out.push_str(a),
                    None => return name.to_owned(),
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Parses a matplotlib colour as Artisan stores it: `#rgb`, `#rrggbb`, `#rrggbbaa`, or one of the
/// common names. Other names give `None`.
pub fn parse_color(s: &str) -> Option<Color32> {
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
        "green" => (0, 128, 0),
        "g" => (0, 128, 0),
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

/// Relative luminance in `0..=1` (sRGB, rough).
fn luminance(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

/// The colour to draw a curve with: the stored colour, or `ink` when it does not parse or would
/// barely show on `canvas` (black curves on the dark theme, white ones on the light theme).
pub fn curve_color(stored: &str, canvas: Color32, ink: Color32) -> Color32 {
    match parse_color(stored) {
        Some(c) if (luminance(c) - luminance(canvas)).abs() >= 0.2 => c,
        _ => ink,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn etypes() -> Vec<String> {
        DEFAULT_ETYPES.iter().map(|s| s.to_string()).collect()
    }

    fn profile1() -> Profile {
        Profile::load(format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn names_substitute_like_str_format() {
        let e = etypes();
        assert_eq!(device_name_subst("{0} %", &e, "C"), "Air %");
        assert_eq!(device_name_subst("{3}/{4}", &e, "C"), "Burner/C");
        assert_eq!(device_name_subst("{}-{}", &e, "F"), "Air-Drum");
        assert_eq!(device_name_subst("{{x}}", &e, "C"), "{x}");
        assert_eq!(device_name_subst("BT2", &e, "C"), "BT2");
        // Python raises and keeps the name: unknown key, index past the args, mixed numbering,
        // a lone brace.
        for name in ["t{FCS}", "{5}", "{}{1}", "a}b", "x{"] {
            assert_eq!(device_name_subst(name, &e, "C"), name);
        }
    }

    #[test]
    fn colors_parse_hex_and_names() {
        assert_eq!(parse_color("#54804e"), Some(Color32::from_rgb(0x54, 0x80, 0x4e)));
        assert_eq!(parse_color("#fff"), Some(Color32::WHITE));
        assert_eq!(parse_color("#11223344"), Some(Color32::from_rgb(0x11, 0x22, 0x33)));
        assert_eq!(parse_color("black"), Some(Color32::BLACK));
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("chartreuse-ish"), None);
    }

    #[test]
    fn black_curves_fall_back_to_ink_on_dark_canvas() {
        let dark = Color32::from_rgb(18, 18, 18);
        let light = Color32::WHITE;
        let ink = Color32::from_rgb(230, 230, 230);
        assert_eq!(curve_color("black", dark, ink), ink);
        assert_eq!(curve_color("black", light, Color32::BLACK), Color32::BLACK);
        assert_eq!(curve_color("#ff5d00", dark, ink), Color32::from_rgb(255, 93, 0));
        assert_eq!(curve_color("nonsense", light, Color32::BLACK), Color32::BLACK);
    }

    #[test]
    fn profile1_extras_follow_visibility_delta_and_names() {
        let p = profile1();
        let charge = p.timex()[834];
        let curves = extra_curves(&p, charge);
        let labels: Vec<&str> = curves.iter().map(|c| c.label.as_str()).collect();
        // extraCurveVisibility1 = [T, F, F, F, T, F], extraCurveVisibility2 = [T, F, F, F, F, T]
        assert_eq!(labels, ["DRUM", "COOL", "HT", "Duty"]);
        let on_delta: Vec<bool> = curves.iter().map(|c| c.on_delta).collect();
        assert_eq!(on_delta, [false, false, false, false]);
        assert_eq!(curves[0].color, "#000000");
        assert_eq!(curves[2].color, "#ff5d00");
        for c in &curves {
            assert_eq!(c.t.len(), c.values.len());
            assert!(c.values.iter().any(|v| v.is_finite()));
        }
        // times are shifted to CHARGE like the main curves
        let stored = p.get("extratimex").and_then(Value::as_seq).unwrap()[0].as_seq().unwrap()[834].as_f64().unwrap();
        assert!((curves[0].t[834] - (stored - charge)).abs() < 1e-12);
    }

    #[test]
    fn hidden_and_delta_flags_and_dropouts() {
        let mut p = profile1();
        p.set("extraCurveVisibility1", Value::List(vec![Value::Bool(false); 10]));
        p.set("extraCurveVisibility2", Value::List(vec![Value::Bool(true); 2]));
        p.set("extraDelta2", Value::List(vec![Value::Bool(false), Value::Bool(true)]));
        let mut t2 = list(&p, "extratemp2").to_vec();
        let mut first = t2[0].as_seq().unwrap().to_vec();
        first[0] = Value::Float(-1.0);
        first[1] = Value::None;
        t2[0] = Value::List(first);
        p.set("extratemp2", Value::List(t2));
        let curves = extra_curves(&p, 0.0);
        // channel 1 all hidden; channel 2 visible for devices 0 and 1, and by default for the rest
        let labels: Vec<&str> = curves.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["COOL", "mapping", "AT", "", "ET", "Duty"]);
        assert!(!curves[0].on_delta && curves[1].on_delta);
        assert!(curves[0].values[0].is_nan() && curves[0].values[1].is_nan());
    }

    #[test]
    fn profile_without_extras_has_none() {
        let mut p = profile1();
        p.set("extratimex", Value::List(Vec::new()));
        assert!(extra_curves(&p, 0.0).is_empty());
    }
}

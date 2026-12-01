//! Visual theme from DESIGN.md: monochrome chrome, colour only in data,
//! square corners, no shadows, 1px hairlines, inverted fill for active state.

use eframe::egui::style::WidgetVisuals;
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, Style, TextStyle,
    Visuals,
};
use std::collections::BTreeMap;

/// Body text size (DESIGN.md: 13).
pub const BODY_SIZE: f32 = 13.0;
/// Large readout size (DESIGN.md: 28).
pub const READOUT_SIZE: f32 = 28.0;
/// Event marker label size (DESIGN.md chart rule: 10, uppercase).
pub const EVENT_LABEL_SIZE: f32 = 10.0;

/// ET hue in data colour.
pub const ET_HUE: Color32 = Color32::from_rgb(0xD9, 0x36, 0x1E);
/// BT hue in data colour.
pub const BT_HUE: Color32 = Color32::from_rgb(0x1F, 0x4F, 0xD6);

/// Resolved colours for one mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub canvas: Color32,
    pub panel: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub hairline: Color32,
    pub et: Color32,
    pub bt: Color32,
    /// Lighter tint of ET, used for the ET curve's rate if shown.
    pub et_ror: Color32,
    /// Lighter tint of BT, used for the BT rate of rise.
    pub bt_ror: Color32,
}

/// Linear mix of `c` toward `toward` by `amount` in `0.0..=1.0`.
pub fn tint(c: Color32, toward: Color32, amount: f32) -> Color32 {
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
    Color32::from_rgb(
        mix(c.r(), toward.r()),
        mix(c.g(), toward.g()),
        mix(c.b(), toward.b()),
    )
}

/// Colours for light or dark mode.
pub fn palette(dark: bool) -> Palette {
    let (canvas, panel, text, secondary, hairline) = if dark {
        (
            Color32::from_rgb(0x11, 0x11, 0x11),
            Color32::from_rgb(0x18, 0x18, 0x18),
            Color32::from_rgb(0xE8, 0xE8, 0xE8),
            Color32::from_rgb(0x8A, 0x8A, 0x8A),
            Color32::from_rgb(0x2A, 0x2A, 0x2A),
        )
    } else {
        (
            Color32::from_rgb(0xFA, 0xFA, 0xFA),
            Color32::from_rgb(0xFF, 0xFF, 0xFF),
            Color32::from_rgb(0x22, 0x22, 0x22),
            Color32::from_rgb(0x99, 0x99, 0x99),
            Color32::from_rgb(0xE6, 0xE6, 0xE6),
        )
    };
    Palette {
        canvas,
        panel,
        text,
        secondary,
        hairline,
        et: ET_HUE,
        bt: BT_HUE,
        et_ror: tint(ET_HUE, canvas, 0.45),
        bt_ror: tint(BT_HUE, canvas, 0.45),
    }
}

/// Installs both styles on the context and selects one. Called on startup and
/// whenever the Light/Dark toggle changes.
pub fn apply(ctx: &egui::Context, dark: bool) {
    ctx.set_style_of(egui::Theme::Light, style(false));
    ctx.set_style_of(egui::Theme::Dark, style(true));
    ctx.set_theme(if dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
}

/// Liberation Sans: metric-compatible with Arial (derived from Arimo), per DESIGN.md.
const SANS: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Regular.ttf");
/// Liberation Mono, for tabular readout digits.
const MONO: &[u8] = include_bytes!("../assets/fonts/LiberationMono-Regular.ttf");

/// Font set with the bundled Arial-metric sans first and egui's defaults as
/// fallbacks (for symbols and scripts Liberation lacks).
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("sans".into(), std::sync::Arc::new(egui::FontData::from_static(SANS)));
    fonts.font_data.insert("mono".into(), std::sync::Arc::new(egui::FontData::from_static(MONO)));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "sans".into());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    fonts
}

/// Installs the bundled fonts. Call once at startup.
pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
}

/// Complete egui style for light or dark mode.
pub fn style(dark: bool) -> Style {
    let p = palette(dark);
    let mut style = Style {
        visuals: visuals(dark, &p),
        ..Style::default()
    };
    style.text_styles = text_styles();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.menu_margin = Margin::same(8);
    style
}

fn text_styles() -> BTreeMap<TextStyle, FontId> {
    BTreeMap::from([
        (TextStyle::Heading, FontId::new(READOUT_SIZE, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(BODY_SIZE, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(BODY_SIZE, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(BODY_SIZE, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(BODY_SIZE, FontFamily::Monospace)),
    ])
}

fn visuals(dark: bool, p: &Palette) -> Visuals {
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    let hairline = Stroke::new(1.0, p.hairline);
    let text = Stroke::new(1.0, p.text);

    v.dark_mode = dark;
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.window_stroke = hairline;
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.extreme_bg_color = p.canvas;
    v.faint_bg_color = p.canvas;
    v.code_bg_color = p.canvas;
    v.hyperlink_color = p.text;
    v.weak_text_color = Some(p.secondary);
    v.selection.bg_fill = p.text;
    v.selection.stroke = Stroke::new(1.0, p.canvas);

    let transparent = Color32::TRANSPARENT;
    set_widget(&mut v.widgets.noninteractive, p.panel, hairline, text);
    set_widget(&mut v.widgets.inactive, transparent, hairline, text);
    set_widget(&mut v.widgets.hovered, transparent, text, text);
    set_widget(
        &mut v.widgets.active,
        p.text,
        text,
        Stroke::new(1.0, p.canvas),
    );
    set_widget(&mut v.widgets.open, transparent, hairline, text);
    v
}

fn set_widget(w: &mut WidgetVisuals, fill: Color32, stroke: Stroke, fg: Stroke) {
    w.bg_fill = fill;
    w.weak_bg_fill = fill;
    w.bg_stroke = stroke;
    w.fg_stroke = fg;
    w.corner_radius = CornerRadius::ZERO;
    w.expansion = 0.0;
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn bundled_sans_is_first_choice() {
        let f = fonts();
        assert_eq!(f.families[&FontFamily::Proportional][0], "sans");
        assert_eq!(f.families[&FontFamily::Monospace][0], "mono");
        assert!(f.families[&FontFamily::Proportional].len() > 1, "keeps egui fallbacks");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states(v: &Visuals) -> [&WidgetVisuals; 5] {
        [
            &v.widgets.noninteractive,
            &v.widgets.inactive,
            &v.widgets.hovered,
            &v.widgets.active,
            &v.widgets.open,
        ]
    }

    fn luma(c: Color32) -> f32 {
        0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32
    }

    #[test]
    fn no_rounded_corners_anywhere() {
        for dark in [false, true] {
            let v = style(dark).visuals;
            assert_eq!(v.window_corner_radius, CornerRadius::ZERO);
            assert_eq!(v.menu_corner_radius, CornerRadius::ZERO);
            for w in states(&v) {
                assert_eq!(w.corner_radius, CornerRadius::ZERO);
            }
        }
    }

    #[test]
    fn no_shadows() {
        for dark in [false, true] {
            let v = style(dark).visuals;
            assert_eq!(v.window_shadow, Shadow::NONE);
            assert_eq!(v.popup_shadow, Shadow::NONE);
        }
    }

    #[test]
    fn light_and_dark_colours_match_design() {
        let l = palette(false);
        assert_eq!(l.canvas, Color32::from_rgb(0xFA, 0xFA, 0xFA));
        assert_eq!(l.panel, Color32::WHITE);
        assert_eq!(l.text, Color32::from_rgb(0x22, 0x22, 0x22));
        assert_eq!(l.secondary, Color32::from_rgb(0x99, 0x99, 0x99));
        assert_eq!(l.hairline, Color32::from_rgb(0xE6, 0xE6, 0xE6));
        let d = palette(true);
        assert_eq!(d.canvas, Color32::from_rgb(0x11, 0x11, 0x11));
        assert_eq!(d.panel, Color32::from_rgb(0x18, 0x18, 0x18));
        assert_eq!(d.text, Color32::from_rgb(0xE8, 0xE8, 0xE8));
        assert_eq!(d.hairline, Color32::from_rgb(0x2A, 0x2A, 0x2A));
    }

    #[test]
    fn chrome_is_monochrome_and_data_is_coloured() {
        for dark in [false, true] {
            let p = palette(dark);
            for c in [p.canvas, p.panel, p.text, p.secondary, p.hairline] {
                assert_eq!(c.r(), c.g());
                assert_eq!(c.g(), c.b());
            }
            assert!(p.et.r() > p.et.b(), "ET should be red");
            assert!(p.bt.b() > p.bt.r(), "BT should be blue");
        }
    }

    #[test]
    fn ror_tints_sit_between_hue_and_canvas() {
        let p = palette(false);
        assert!(luma(p.bt_ror) > luma(BT_HUE));
        assert!(luma(p.bt_ror) < luma(p.canvas));
        assert!(luma(p.et_ror) > luma(ET_HUE));
    }

    #[test]
    fn strokes_are_one_pixel() {
        for dark in [false, true] {
            let v = style(dark).visuals;
            for w in states(&v) {
                assert!(w.bg_stroke.width <= 1.0);
                assert!(w.fg_stroke.width <= 1.0);
            }
        }
    }

    #[test]
    fn active_state_is_inverted() {
        for dark in [false, true] {
            let p = palette(dark);
            let v = style(dark).visuals;
            assert_eq!(v.widgets.active.bg_fill, p.text);
            assert_eq!(v.widgets.active.fg_stroke.color, p.canvas);
            assert_eq!(v.selection.bg_fill, p.text);
        }
    }

    #[test]
    fn inactive_buttons_have_no_fill() {
        let v = style(false).visuals;
        assert_eq!(v.widgets.inactive.bg_fill, Color32::TRANSPARENT);
        assert_eq!(v.widgets.hovered.bg_fill, Color32::TRANSPARENT);
        assert_eq!(v.widgets.hovered.bg_stroke.color, palette(false).text);
    }

    #[test]
    fn font_sizes_are_body_and_readout_only() {
        let s = style(false);
        let mut sizes: Vec<f32> = s.text_styles.values().map(|f| f.size).collect();
        sizes.sort_by(f32::total_cmp);
        sizes.dedup();
        assert_eq!(sizes, vec![BODY_SIZE, READOUT_SIZE]);
    }

    #[test]
    fn dark_flag_matches_mode() {
        assert!(!style(false).visuals.dark_mode);
        assert!(style(true).visuals.dark_mode);
    }
}

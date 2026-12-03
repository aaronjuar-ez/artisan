//! Roast statistics for an opened profile: the phase bar under the chart, the statistics line under
//! the bar, and the summary column. The numbers and text come from `artisan_profile::stats`; this
//! module only lays them out.

use crate::theme::{self, BODY_SIZE};
use artisan_profile::stats::{
    phase_bar, statistics_line, summary_text, LineMode, Phase, PhaseBar, Row, StatsLineOptions, StatsOptions,
    SummaryStat,
};
use artisan_profile::Profile;
use chrono::{Local, Offset, TimeZone};
use eframe::egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Ui};

/// The summary entries, in the order the column shows them.
const SUMMARY: [SummaryStat; 4] = [
    SummaryStat::DryingPhase,
    SummaryStat::MaillardPhase,
    SummaryStat::FinishPhase,
    SummaryStat::Auc,
];

/// The column is wider than Artisan's summary box, so lines are not cut to 30 characters.
const SUMMARY_NO_CUT: usize = usize::MAX;

/// Height of the phase strip, including the labels above and below the bar.
const STRIP_HEIGHT: f32 = 56.0;

/// What the statistics panels show for one profile.
pub struct StatsView {
    /// The phase bar. `None` when the roast has no FCs or DROP.
    pub bar: Option<PhaseBar>,
    /// The statistics line under the bar, in the chosen `statisticsmode`. `None` where Artisan
    /// writes none.
    pub line: Option<String>,
    /// Summary lines, one per row of the column.
    pub summary: Vec<String>,
}

impl StatsView {
    /// `background` is the loaded background profile, for mode 0's `CM=`.
    pub fn new(profile: &Profile, background: Option<&Profile>, mode: i64) -> Self {
        let bar = phase_bar(profile, &StatsOptions::default());
        let line_opts = StatsLineOptions {
            utc_offset_seconds: local_offset(profile),
            mode: line_mode(mode),
            ..StatsLineOptions::default()
        };
        let line = statistics_line(profile, background, &line_opts);
        let info = profile.computed();
        let text = summary_text(&info, profile.mode(), &SUMMARY, SUMMARY_NO_CUT);
        Self {
            bar,
            line,
            summary: text.lines().map(str::to_owned).collect(),
        }
    }
}

/// Grey tones for the phases. Artisan's own phase colours are not used: the chrome stays
/// monochrome and colour is kept for the curves.
fn fill(p: theme::Palette, phase: Phase) -> Color32 {
    match phase {
        Phase::Dry | Phase::Cool => theme::tint(p.hairline, p.secondary, 0.25),
        Phase::Mid => theme::tint(p.hairline, p.secondary, 0.6),
        Phase::Finish => p.secondary,
    }
}

/// Python `statisticsmode`: 0 computed values, 1 roast properties (the default). Modes 2 and 3
/// (energy and CO2) are not ported; they show mode 1.
fn line_mode(mode: i64) -> LineMode {
    if mode == 0 {
        LineMode::Standard
    } else {
        LineMode::RoastProperties
    }
}

/// The next mode a click on the line switches to. Python cycles through all four modes
/// (`(statisticsmode + 1) % 4`, canvas.py); here only the two ported ones alternate.
pub fn next_mode(mode: i64) -> i64 {
    if mode == 0 {
        1
    } else {
        0
    }
}

/// The statistics line under the phase strip: one line of secondary text, as Artisan writes it
/// under the chart. Nothing is drawn when the line is `None`. Returns whether it was clicked,
/// which switches the mode (Python: a right click outside the axes while not sampling).
pub fn line_label(ui: &mut Ui, line: Option<&str>, dark: bool) -> bool {
    let Some(line) = line else { return false };
    let p = theme::palette(dark);
    let label = eframe::egui::Label::new(RichText::new(line).size(BODY_SIZE).color(p.secondary)).sense(Sense::click());
    let response = ui.add(label).on_hover_text("Click to switch the statistics");
    response.clicked() || response.secondary_clicked()
}

/// The viewer's UTC offset, in seconds, at the roast start: the zone Artisan shows the roast
/// date in. 0 when the profile has no roast epoch.
fn local_offset(profile: &Profile) -> i32 {
    profile
        .roast_epoch()
        .and_then(|e| Local.timestamp_opt(e, 0).single())
        .map_or(0, |t| t.offset().fix().local_minus_utc())
}

/// The phase strip under the chart: phase times and shares above a bar, rises or rates below.
/// The bar's segments are as wide as the phases are long.
pub fn phase_strip(ui: &mut Ui, bar: Option<&PhaseBar>, dark: bool) {
    let p = theme::palette(dark);
    let Some(bar) = bar else {
        ui.label(RichText::new("Phases need FCs and DROP.").color(p.secondary));
        return;
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), STRIP_HEIGHT), Sense::hover());
    let painter = ui.painter_at(rect);
    let bar_top = rect.top() + 20.0;
    let bar_bottom = bar_top + 8.0;
    let total = bar.times[0];
    let segments = [
        (Phase::Dry, bar.times[1]),
        (Phase::Mid, bar.times[2]),
        (Phase::Finish, bar.times[3]),
        (Phase::Cool, bar.times[4]),
    ];
    let mut x = rect.left();
    for (phase, secs) in segments {
        if secs <= 0.0 {
            continue;
        }
        let width = (f64::from(rect.width()) * secs / total) as f32;
        let segment = Rect::from_min_max(pos2(x, bar_top), pos2(x + width, bar_bottom));
        painter.rect_filled(segment, CornerRadius::ZERO, fill(p, phase));
        let centre = x + width / 2.0;
        for label in bar.labels.iter().filter(|l| l.phase == phase && !l.text.is_empty()) {
            let (y, anchor, colour) = match label.row {
                Row::Times => (bar_top - 4.0, Align2::CENTER_BOTTOM, p.text),
                Row::Rates => (bar_bottom + 4.0, Align2::CENTER_TOP, p.secondary),
            };
            painter.text(
                pos2(centre, y),
                anchor,
                &label.text,
                FontId::proportional(BODY_SIZE),
                colour,
            );
        }
        x += width;
    }
}

/// The summary column: a grey heading, then the summary lines in the body size.
pub fn summary_column(ui: &mut Ui, lines: &[String], dark: bool) {
    let p = theme::palette(dark);
    // The row is as tall as the Events heading's row, so the two headings line up.
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        ui.label(RichText::new("Statistics").color(p.secondary));
    });
    ui.add_space(8.0);
    for line in lines {
        ui.label(RichText::new(line).size(BODY_SIZE).color(p.text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile1() -> Profile {
        Profile::load(format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn mode_one_shows_roast_properties_and_mode_zero_the_computed_values() {
        let p = profile1();
        let props = StatsView::new(&p, None, 1).line.unwrap();
        assert!(!props.contains("MET="), "{props}");
        let computed = StatsView::new(&p, None, 0).line.unwrap();
        assert!(computed.starts_with("MET="), "{computed}");
        assert!(!computed.contains("CM="), "no background, no CM: {computed}");
        // energy modes are not ported and show mode 1
        assert_eq!(StatsView::new(&p, None, 2).line, Some(props));
    }

    #[test]
    fn mode_zero_compares_with_the_background() {
        let p = profile1();
        let line = StatsView::new(&p, Some(&p), 0).line.unwrap();
        assert!(line.contains("CM=0.0/0.0"), "{line}");
    }

    #[test]
    fn clicks_alternate_the_ported_modes() {
        assert_eq!(next_mode(1), 0);
        assert_eq!(next_mode(0), 1);
        assert_eq!(next_mode(3), 0);
    }
}

//! Roast statistics for an opened profile: the phase bar under the chart and the summary column.
//! The numbers and text come from `artisan_profile::stats`; this module only lays them out.

use crate::theme::{self, BODY_SIZE};
use artisan_profile::stats::{phase_bar, summary_text, Phase, PhaseBar, Row, StatsOptions, SummaryStat};
use artisan_profile::Profile;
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
    /// Summary lines, one per row of the column.
    pub summary: Vec<String>,
}

impl StatsView {
    pub fn new(profile: &Profile) -> Self {
        let bar = phase_bar(profile, &StatsOptions::default());
        let info = profile.computed();
        let text = summary_text(&info, profile.mode(), &SUMMARY, SUMMARY_NO_CUT);
        Self {
            bar,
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

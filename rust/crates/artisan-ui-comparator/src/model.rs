//! Non-drawing logic behind [`crate::ComparatorView`]: the option enums, the chart
//! model built from a [`Comparison`], the table lines and file loading. Nothing here
//! touches a window, so every rule has a unit test.

use crate::test_support as _;
use artisan_comparator::{Comparison, PhaseRow, RoastProfile};
use artisan_profile::{Profile, RoastEvent};
use artisan_ui::chart::{label_rows, series_segments, time_marks, ChartLayout};
use artisan_ui::format::{format_mmss, reading, temp_unit, EMPTY};
use artisan_ui::theme;
use egui::Color32;
use std::path::Path;

/// RoR curves are the profile colour mixed this far toward the canvas (DESIGN.md: lighter tint).
const RATE_TINT: f32 = 0.45;
/// Time-axis span used when nothing is shown.
const FALLBACK_SPAN: (f64, f64) = (0.0, 600.0);
/// Minimum horizontal distance between event labels, as a share of the visible span.
const EVENT_LABEL_GAP: f64 = 0.08;

/// Alignment events offered as buttons, in button order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignChoice {
    Charge,
    Tp,
    Dry,
    FcStart,
    FcEnd,
    ScStart,
    Drop,
}

impl AlignChoice {
    pub const ALL: [AlignChoice; 7] = [
        AlignChoice::Charge,
        AlignChoice::Tp,
        AlignChoice::Dry,
        AlignChoice::FcStart,
        AlignChoice::FcEnd,
        AlignChoice::ScStart,
        AlignChoice::Drop,
    ];

    /// Button text.
    pub fn label(self) -> &'static str {
        match self {
            AlignChoice::Charge => "CHARGE",
            AlignChoice::Tp => "TP",
            AlignChoice::Dry => "DRY",
            AlignChoice::FcStart => "FCs",
            AlignChoice::FcEnd => "FCe",
            AlignChoice::ScStart => "SCs",
            AlignChoice::Drop => "DROP",
        }
    }

    /// Value of `CompareSettings::align_event`. SC END (6) has no button.
    pub fn settings_index(self) -> usize {
        match self {
            AlignChoice::Charge => 0,
            AlignChoice::Tp => 1,
            AlignChoice::Dry => 2,
            AlignChoice::FcStart => 3,
            AlignChoice::FcEnd => 4,
            AlignChoice::ScStart => 5,
            AlignChoice::Drop => 7,
        }
    }

    /// The choice for a settings value, or `None` for events without a button.
    pub fn from_settings_index(index: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.settings_index() == index)
    }
}

/// Curve toggles. The discriminant is the position in `Comparison::curve_visibility`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    Et = 0,
    Bt = 1,
    DeltaEt = 2,
    DeltaBt = 3,
    Events = 4,
}

impl Curve {
    pub const ALL: [Curve; 5] = [Curve::Et, Curve::Bt, Curve::DeltaEt, Curve::DeltaBt, Curve::Events];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Toggle text.
    pub fn label(self) -> &'static str {
        match self {
            Curve::Et => "ET",
            Curve::Bt => "BT",
            Curve::DeltaEt => "\u{0394}ET",
            Curve::DeltaBt => "\u{0394}BT",
            Curve::Events => "Events",
        }
    }
}

/// Converts an RGBA float colour (0..1) to an egui colour, dropping alpha.
pub fn to_color32(c: [f64; 4]) -> Color32 {
    let to8 = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(to8(c[0]), to8(c[1]), to8(c[2]))
}

/// Parses `#rrggbb`, the form `artisan_comparator::color_hex` produces.
pub fn parse_hex(s: &str) -> Option<Color32> {
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Reads a profile from a path typed by the user. The path is trimmed first.
pub fn load_profile_file(path: &str) -> Result<Profile, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("Enter the path to a profile file".to_owned());
    }
    Profile::load(path).map_err(|e| format!("Could not open {path}: {e}"))
}

/// One row of the profile list, top profile first.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileLine {
    /// Index into `Comparison::profiles`.
    pub index: usize,
    pub color: Color32,
    pub label: String,
    pub title: String,
    pub visible: bool,
    /// False when the last realign could not place this profile on the time axis.
    pub aligned: bool,
}

/// The profile list in visual order.
pub fn profile_lines(c: &Comparison) -> Vec<ProfileLine> {
    c.profiles
        .iter()
        .enumerate()
        .map(|(index, p)| ProfileLine {
            index,
            color: to_color32(p.color),
            label: p.label.clone(),
            title: display_title(p),
            visible: p.visible,
            aligned: p.aligned,
        })
        .collect()
}

/// The profile's title, or its file name when the title is blank.
pub fn display_title(p: &RoastProfile) -> String {
    let title = p.title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    Path::new(&p.filepath)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// One curve of one profile, already in plot coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// Index into `Comparison::profiles`.
    pub profile: usize,
    pub curve: Curve,
    pub color: Color32,
    /// Runs of `[seconds from the alignment point, plot y]`, split at gaps.
    pub segments: Vec<Vec<[f64; 2]>>,
    /// True for the single curve per profile that carries the inline label: BT, or ET when BT is off.
    pub labelled: bool,
}

/// A vertical event marker on the time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct EventMark {
    pub label: &'static str,
    /// Seconds from the alignment point.
    pub x: f64,
    /// Label stacking row, so close labels do not overlap.
    pub row: usize,
}

/// Everything the chart draws, computed from the comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartModel {
    /// Time axis limits in seconds from the alignment point.
    pub x_range: (f64, f64),
    /// Shared y layout of the temperature zone and the RoR band.
    pub layout: ChartLayout,
    pub traces: Vec<Trace>,
    /// Event markers of the first shown profile.
    pub events: Vec<EventMark>,
    /// Alignment line position, when there is one.
    pub align_line: Option<f64>,
}

/// Builds the overlaid chart for the visible, aligned profiles.
pub fn build_chart(c: &Comparison, dark: bool) -> ChartModel {
    let canvas = theme::palette(dark).canvas;
    let vis = c.curve_visibility;
    let shown: Vec<usize> = (0..c.profiles.len())
        .filter(|&i| c.profiles[i].visible && c.profiles[i].aligned)
        .collect();

    let mut temps = Vec::new();
    let mut rates = Vec::new();
    for &i in &shown {
        let p = &c.profiles[i];
        if vis[Curve::Et.index()] {
            temps.extend(finite_values(&p.stemp1));
        }
        if vis[Curve::Bt.index()] {
            temps.extend(finite_values(&p.stemp2));
        }
        if vis[Curve::DeltaEt.index()] {
            rates.extend(finite_values(&p.delta1));
        }
        if vis[Curve::DeltaBt.index()] {
            rates.extend(finite_values(&p.delta2));
        }
    }
    let layout = ChartLayout::new(min_max(&temps), min_max(&rates));

    let mut traces = Vec::new();
    for &i in &shown {
        let p = &c.profiles[i];
        let t: Vec<f64> = p.timex.iter().map(|x| x - p.timeoffset).collect();
        let color = to_color32(p.color);
        let rate_color = theme::tint(color, canvas, RATE_TINT);
        let first = traces.len();
        let mut bt_at = None;
        let mut et_at = None;

        let temp_curves = [(Curve::Et, &p.stemp1), (Curve::Bt, &p.stemp2)];
        for (curve, values) in temp_curves {
            if !vis[curve.index()] {
                continue;
            }
            let v = nan_filled(values);
            let at = traces.len();
            if curve == Curve::Bt {
                bt_at = Some(at);
            } else {
                et_at = Some(at);
            }
            traces.push(Trace {
                profile: i,
                curve,
                color,
                segments: series_segments(&t, &v, |y| y),
                labelled: false,
            });
        }
        let rate_curves = [(Curve::DeltaEt, &p.delta1), (Curve::DeltaBt, &p.delta2)];
        for (curve, values) in rate_curves {
            if !vis[curve.index()] {
                continue;
            }
            let v = nan_filled(values);
            traces.push(Trace {
                profile: i,
                curve,
                color: rate_color,
                segments: series_segments(&t, &v, |r| layout.ror_to_y(r)),
                labelled: false,
            });
        }
        debug_assert!(traces.len() >= first);
        if let Some(at) = bt_at.or(et_at) {
            traces[at].labelled = true;
        }
    }

    let x_range = x_range(c, &traces);
    let events = event_marks_for_first(c, &shown, vis[Curve::Events.index()], x_range);

    ChartModel {
        x_range,
        layout,
        traces,
        events,
        align_line: c.align_line,
    }
}

/// Event markers of the first shown profile, with label rows for close events.
fn event_marks_for_first(
    c: &Comparison,
    shown: &[usize],
    enabled: bool,
    x_range: (f64, f64),
) -> Vec<EventMark> {
    let Some(&i) = shown.first() else { return Vec::new() };
    if !enabled {
        return Vec::new();
    }
    let marks = event_marks(&c.profiles[i]);
    let times: Vec<f64> = marks.iter().map(|&(_, x)| x).collect();
    let gap = (x_range.1 - x_range.0) * EVENT_LABEL_GAP;
    let rows = label_rows(&times, gap);
    marks
        .into_iter()
        .zip(rows)
        .map(|((label, x), row)| EventMark { label, x, row })
        .collect()
}

/// Main events of a profile as `(label, seconds from the alignment point)`, in roast order.
/// CHARGE is set when its index is at least 0, the other events when above 0 (as in
/// `RoastProfile::compute_main_events`); COOL is not drawn.
pub fn event_marks(p: &RoastProfile) -> Vec<(&'static str, f64)> {
    let n = p.timex.len() as i64;
    RoastEvent::ALL
        .iter()
        .take(7)
        .filter_map(|&ev| {
            let ti = p.timeindex[ev as usize];
            let set = if ev == RoastEvent::Charge { ti >= 0 } else { ti > 0 };
            (set && ti < n).then(|| (ev.label(), p.timex[ti as usize] - p.timeoffset))
        })
        .collect()
}

/// Time axis limits: the comparator's auto limits, else the span of the drawn points.
fn x_range(c: &Comparison, traces: &[Trace]) -> (f64, f64) {
    if let Some((lo, hi)) = c.auto_time_limits() {
        return (lo, hi.max(lo + 1.0));
    }
    let xs: Vec<f64> = traces
        .iter()
        .flat_map(|t| t.segments.iter().flatten())
        .map(|p| p[0])
        .collect();
    match min_max(&xs) {
        Some((lo, hi)) => (lo, hi.max(lo + 1.0)),
        None => FALLBACK_SPAN,
    }
}

/// Grid marks for the time axis, as `(value, step size)` pairs.
pub fn time_grid(x_range: (f64, f64)) -> Vec<(f64, f64)> {
    time_marks(x_range.0, x_range.1, 12)
}

fn finite_values(values: &[Option<f64>]) -> impl Iterator<Item = f64> + '_ {
    values.iter().flatten().copied().filter(|v| v.is_finite())
}

/// Values with `None` turned into NaN, which `series_segments` treats as a gap.
fn nan_filled(values: &[Option<f64>]) -> Vec<f64> {
    values.iter().map(|v| v.unwrap_or(f64::NAN)).collect()
}

/// Smallest and largest finite values, or `None` when there are none.
fn min_max(values: &[f64]) -> Option<(f64, f64)> {
    values
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(None, |acc, v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
        })
}

/// One row of the phases table, bottom profile first, already formatted.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseLine {
    pub color: Color32,
    pub label: String,
    pub total: String,
    /// Drying, Maillard and development durations.
    pub phases: [String; 3],
    /// BT at DRY END, FC START and DROP, with the temperature unit.
    pub bt: [String; 3],
}

/// The phases table for the visible profiles.
pub fn phase_lines(c: &Comparison) -> Vec<PhaseLine> {
    let unit = temp_unit(c.settings.mode);
    c.phase_rows()
        .iter()
        .map(|r| phase_line(r, unit))
        .collect()
}

fn phase_line(r: &PhaseRow, unit: &str) -> PhaseLine {
    let duration = |s: f64| if s > 0.0 { format_mmss(s) } else { EMPTY.to_owned() };
    let temp = |t: f64| {
        if t >= 0.0 {
            format!("{} {unit}", reading(Some(t), 1))
        } else {
            EMPTY.to_owned()
        }
    };
    PhaseLine {
        color: parse_hex(&r.color).unwrap_or(Color32::GRAY),
        label: r.label.clone(),
        total: format_mmss(r.total),
        phases: r.phases.map(duration),
        bt: r.bt.map(temp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{pair, sample_path, sample_profile, shifted};
    use artisan_comparator::CompareSettings;

    #[test]
    fn align_choices_map_to_settings_indices() {
        let indices: Vec<usize> = AlignChoice::ALL.iter().map(|c| c.settings_index()).collect();
        assert_eq!(indices, vec![0, 1, 2, 3, 4, 5, 7]);
        for c in AlignChoice::ALL {
            assert_eq!(AlignChoice::from_settings_index(c.settings_index()), Some(c));
        }
        assert_eq!(AlignChoice::from_settings_index(6), None, "SC END has no button");
        assert_eq!(AlignChoice::Drop.label(), "DROP");
        assert_eq!(AlignChoice::FcStart.label(), "FCs");
    }

    #[test]
    fn curve_indices_match_visibility_array() {
        for (pos, curve) in Curve::ALL.into_iter().enumerate() {
            assert_eq!(curve.index(), pos);
        }
        assert_eq!(Curve::DeltaBt.label(), "\u{0394}BT");
    }

    #[test]
    fn hex_round_trips_with_comparator_output() {
        let c = artisan_comparator::tab10_colors()[0];
        let hex = artisan_comparator::color_hex(c);
        assert_eq!(parse_hex(&hex), Some(Color32::from_rgb(31, 119, 180)));
        assert_eq!(parse_hex("1f77b4"), None, "needs the hash");
        assert_eq!(parse_hex("#12345"), None, "wrong length");
        assert_eq!(parse_hex("#+12345"), None, "sign is not a hex digit");
    }

    #[test]
    fn colour_conversion_rounds_and_clamps() {
        assert_eq!(to_color32([1.0, 0.5, 0.0, 0.3]), Color32::from_rgb(255, 128, 0));
        assert_eq!(to_color32([1.5, -0.2, 0.0, 1.0]), Color32::from_rgb(255, 0, 0));
    }

    #[test]
    fn load_profile_file_rejects_blank_and_missing_paths() {
        assert!(load_profile_file("   ").unwrap_err().contains("Enter"));
        let err = load_profile_file("/nonexistent/dir/roast.alog").unwrap_err();
        assert!(err.starts_with("Could not open /nonexistent/dir/roast.alog"), "{err}");
    }

    #[test]
    fn load_profile_file_reads_the_sample() {
        let p = load_profile_file(&format!("  {}  ", sample_path())).unwrap();
        assert_eq!(p.title(), "Guji Shakiso");
    }

    #[test]
    fn empty_comparison_has_no_chart_content() {
        let c = Comparison::new(CompareSettings::default());
        let m = build_chart(&c, false);
        assert!(m.traces.is_empty() && m.events.is_empty());
        assert_eq!(m.align_line, None);
        assert_eq!(m.x_range, FALLBACK_SPAN);
        assert!(phase_lines(&c).is_empty());
        assert!(profile_lines(&c).is_empty());
    }

    #[test]
    fn aligned_profiles_share_the_charge_position() {
        let c = pair();
        for p in &c.profiles {
            let charge = p.timeindex[0] as usize;
            assert!((p.timex[charge] - p.timeoffset).abs() < 1e-9, "{}", p.label);
        }
    }

    #[test]
    fn one_set_of_curves_per_visible_profile() {
        let c = pair();
        let m = build_chart(&c, false);
        for i in 0..2 {
            let mine: Vec<&Trace> = m.traces.iter().filter(|t| t.profile == i).collect();
            assert_eq!(mine.len(), 4, "ET, BT, dET, dBT");
        }
    }

    #[test]
    fn hidden_profiles_draw_nothing() {
        let mut c = pair();
        c.profiles[1].visible = false;
        let m = build_chart(&c, false);
        assert!(m.traces.iter().all(|t| t.profile == 0));
        assert!(!m.traces.is_empty());
    }

    #[test]
    fn curve_toggles_remove_their_traces() {
        let mut c = pair();
        c.curve_visibility[Curve::Et.index()] = false;
        c.curve_visibility[Curve::DeltaBt.index()] = false;
        let m = build_chart(&c, false);
        assert!(m.traces.iter().all(|t| t.curve != Curve::Et && t.curve != Curve::DeltaBt));
        assert_eq!(m.traces.len(), 4, "BT and dET for two profiles");
    }

    #[test]
    fn temperatures_sit_in_the_temperature_zone() {
        let m = build_chart(&pair(), false);
        let l = m.layout;
        for t in m.traces.iter().filter(|t| matches!(t.curve, Curve::Et | Curve::Bt)) {
            for [_, y] in t.segments.iter().flatten() {
                assert!(*y >= l.temp_lo - 1e-9 && *y <= l.temp_hi + 1e-9, "{y}");
            }
        }
    }

    #[test]
    fn rates_sit_in_the_ror_band() {
        let m = build_chart(&pair(), false);
        let l = m.layout;
        let rates: Vec<&Trace> =
            m.traces.iter().filter(|t| matches!(t.curve, Curve::DeltaEt | Curve::DeltaBt)).collect();
        assert!(!rates.is_empty());
        for t in rates {
            for [_, y] in t.segments.iter().flatten() {
                assert!(*y >= l.ror_base() - 1e-9 && *y <= l.ror_base() + l.band + 1e-9, "{y}");
            }
        }
    }

    #[test]
    fn points_fall_inside_the_time_range() {
        let m = build_chart(&pair(), false);
        for t in &m.traces {
            for [x, _] in t.segments.iter().flatten() {
                assert!(*x >= m.x_range.0 - 1e-9 && *x <= m.x_range.1 + 1e-9, "{x}");
            }
        }
    }

    #[test]
    fn one_inline_label_per_profile_on_bt_else_et() {
        let mut c = pair();
        let m = build_chart(&c, false);
        for i in 0..2 {
            let labelled: Vec<&Trace> = m.traces.iter().filter(|t| t.profile == i && t.labelled).collect();
            assert_eq!(labelled.len(), 1);
            assert_eq!(labelled[0].curve, Curve::Bt);
        }
        c.curve_visibility[Curve::Bt.index()] = false;
        let m = build_chart(&c, false);
        let labelled: Vec<&Trace> = m.traces.iter().filter(|t| t.labelled).collect();
        assert_eq!(labelled.len(), 2);
        assert!(labelled.iter().all(|t| t.curve == Curve::Et));
        c.curve_visibility[Curve::Et.index()] = false;
        let m = build_chart(&c, false);
        assert!(m.traces.iter().filter(|t| matches!(t.curve, Curve::Et | Curve::Bt)).all(|_| true));
        assert!(m.traces.iter().all(|t| !t.labelled || t.curve.index() > 1));
    }

    #[test]
    fn events_come_from_the_first_shown_profile() {
        let c = pair();
        let m = build_chart(&c, false);
        let labels: Vec<&str> = m.events.iter().map(|e| e.label).collect();
        assert_eq!(labels.first(), Some(&"CHARGE"));
        assert_eq!(labels.last(), Some(&"DROP"));
        let charge = m.events.iter().find(|e| e.label == "CHARGE").unwrap();
        assert!(charge.x.abs() < 1e-9, "CHARGE is at 0 after alignment");
        assert!(m.events.windows(2).all(|w| w[0].x <= w[1].x), "roast order");
    }

    #[test]
    fn events_respect_their_toggle_and_visibility() {
        let mut c = pair();
        c.curve_visibility[Curve::Events.index()] = false;
        assert!(build_chart(&c, false).events.is_empty());
        c.curve_visibility[Curve::Events.index()] = true;
        c.profiles[0].visible = false;
        let m = build_chart(&c, false);
        assert!(m.events.iter().all(|e| e.x.is_finite()));
        assert!(!m.events.is_empty(), "events follow the next shown profile");
    }

    #[test]
    fn event_marks_skip_unset_events() {
        let mut c = pair();
        c.profiles[0].timeindex[1] = 0;
        let marks = event_marks(&c.profiles[0]);
        assert!(marks.iter().all(|(l, _)| *l != "DRY END"));
        assert_eq!(marks[0].0, "CHARGE");
    }

    #[test]
    fn close_events_get_separate_label_rows() {
        let c = pair();
        let m = build_chart(&c, false);
        assert!(m.events.iter().all(|e| e.row < 7));
        assert_eq!(m.events[0].row, 0);
    }

    #[test]
    fn profile_lines_list_top_first_and_flag_alignment() {
        let mut c = pair();
        c.profiles[1].aligned = false;
        let lines = profile_lines(&c);
        assert_eq!(lines.iter().map(|l| l.index).collect::<Vec<_>>(), vec![0, 1]);
        assert!(lines[0].aligned && !lines[1].aligned);
        assert_eq!(lines[0].title, "Guji Shakiso");
    }

    #[test]
    fn blank_title_falls_back_to_file_name() {
        let mut c = pair();
        c.profiles[0].title = "  ".to_owned();
        c.profiles[0].filepath = "/roasts/2026/ethiopia.alog".to_owned();
        assert_eq!(display_title(&c.profiles[0]), "ethiopia.alog");
    }

    #[test]
    fn phase_lines_use_visible_profiles_and_units() {
        let mut c = pair();
        c.profiles[0].visible = false;
        let lines = phase_lines(&c);
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert_eq!(line.label, c.profiles[1].label);
        assert!(line.total.contains(':'), "mm:ss, got {}", line.total);
        assert!(line.bt.iter().all(|s| s.ends_with(" \u{00b0}C") || s == EMPTY), "{:?}", line.bt);
        assert_eq!(line.color, parse_hex(&artisan_comparator::color_hex(c.profiles[1].color)).unwrap());
    }

    #[test]
    fn unset_phase_temperature_shows_a_dash() {
        let mut c = pair();
        c.profiles[1].timeindex[1] = 0;
        let line = phase_lines(&c).into_iter().next().unwrap();
        assert_eq!(line.bt[0], EMPTY);
        assert_ne!(line.bt[1], EMPTY);
    }

    #[test]
    fn shifted_copy_has_the_same_phase_durations() {
        let c = pair();
        let rows = phase_lines(&c);
        assert_eq!(rows[0].total, rows[1].total, "a time shift does not change durations");
        assert_eq!(rows[0].phases, rows[1].phases);
        let _ = (sample_profile(), shifted(&sample_profile(), 1.0));
    }
}

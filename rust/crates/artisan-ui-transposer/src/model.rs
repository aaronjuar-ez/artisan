//! Transposer state: the loaded profile, the mapping mode and the target fields, with the
//! preview and the result of Apply. No egui here.

use artisan_profile::Profile;
use artisan_transposer::{
    MappingMode, RoastStamp, TargetInputs, TempPreview, TimePreview, TransposeError, Transposed,
    Transposer,
};
use artisan_ui::format::EMPTY;

/// The mapping modes, in the order the dialog's combo box lists them.
pub const MODES: [MappingMode; 3] = [MappingMode::Discrete, MappingMode::Linear, MappingMode::Quadratic];

/// Rows of the time table: DRY END, FC START, SC START and DROP.
pub const TIME_EVENTS: [&str; 4] = ["DRY END", "FC START", "SC START", "DROP"];

/// Rows of the temperature table: CHARGE to DROP.
pub const TEMP_EVENTS: [&str; 5] = ["CHARGE", "DRY END", "FC START", "SC START", "DROP"];

/// Rows of the phases table.
pub const PHASES: [&str; 3] = ["DRYING", "MAILLARD", "FINISHING"];

/// The label of a mapping mode in the mode row.
pub fn mode_label(mode: MappingMode) -> &'static str {
    match mode {
        MappingMode::Discrete => "Discrete",
        MappingMode::Linear => "Linear",
        MappingMode::Quadratic => "Quadratic",
    }
}

/// Sentence case for table row labels, as DESIGN.md asks: `DRY END` becomes `Dry end`. The
/// abbreviations FC and SC stay uppercase.
pub fn sentence_case(label: &str) -> String {
    let words: Vec<String> = label
        .split_whitespace()
        .enumerate()
        .map(|(i, word)| {
            let upper = word.to_uppercase();
            if upper == "FC" || upper == "SC" {
                upper
            } else if i == 0 {
                let lower = word.to_lowercase();
                let mut chars = lower.chars();
                chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
            } else {
                word.to_lowercase()
            }
        })
        .collect();
    words.join(" ")
}

/// A table cell's text: the value, or the dash the tables show when there is none.
pub fn cell(text: &Option<String>) -> String {
    text.clone().unwrap_or_else(|| EMPTY.to_owned())
}

/// What Apply hands back to the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The transformed profile. It replaces the loaded one.
    Applied(Profile),
    /// No target changes anything, so the loaded profile stays as it is.
    Unchanged,
}

/// The profile's own values, as the "Profile" column shows them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceCells {
    /// DRY END, FC START, SC START and DROP as `mm:ss`.
    pub times: [Option<String>; 4],
    /// CHARGE to DROP as temperatures with their unit.
    pub temps: [Option<String>; 5],
    /// DRYING, MAILLARD and FINISHING durations with their shares.
    pub phases: [Option<String>; 3],
}

/// Curves for the chart, in seconds from CHARGE and degrees.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Curves {
    /// ET of the profile as loaded (dashed).
    pub profile_et: Vec<[f64; 2]>,
    /// BT of the profile as loaded (dashed).
    pub profile_bt: Vec<[f64; 2]>,
    /// ET of the result (solid). Empty when the targets could not be applied.
    pub result_et: Vec<[f64; 2]>,
    /// BT of the result (solid).
    pub result_bt: Vec<[f64; 2]>,
    /// The result's DRY END, FC START, SC START and DROP times, with their labels.
    pub events: Vec<(f64, &'static str)>,
}

/// What the screen shows for the current mode and targets.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub source: SourceCells,
    /// Time results. `None` when the time preview failed.
    pub time: Option<TimePreview>,
    /// Temperature results. `None` when the temperature preview failed.
    pub temp: Option<TempPreview>,
    /// The transformed profile, or `None` when a target could not be read.
    pub transposed: Option<Transposed>,
    /// The first error among the three calculations, shown on screen.
    pub error: Option<String>,
    pub curves: Curves,
}

/// The transposer state. Edit targets through [`set_targets`](Self::set_targets) so the preview
/// stays in step with the fields.
#[derive(Debug, Clone)]
pub struct TransposerModel {
    original: Profile,
    stamp: RoastStamp,
    mode: MappingMode,
    targets: TargetInputs,
    preview: Preview,
}

impl TransposerModel {
    /// Starts with the dialog's defaults: discrete mapping and no targets.
    pub fn new(original: Profile, stamp: RoastStamp) -> Self {
        let mode = MappingMode::Discrete;
        let targets = TargetInputs::default();
        let preview = compute(&original, mode, &targets, &stamp);
        Self { original, stamp, mode, targets, preview }
    }

    /// The profile as loaded.
    pub fn original(&self) -> &Profile {
        &self.original
    }

    pub fn mode(&self) -> MappingMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: MappingMode) {
        if mode != self.mode {
            self.mode = mode;
            self.refresh();
        }
    }

    pub fn targets(&self) -> &TargetInputs {
        &self.targets
    }

    /// Replaces the target fields and recalculates when they changed.
    pub fn set_targets(&mut self, targets: TargetInputs) {
        if targets != self.targets {
            self.targets = targets;
            self.refresh();
        }
    }

    /// Empties every target field.
    pub fn clear_targets(&mut self) {
        self.set_targets(TargetInputs::default());
    }

    pub fn preview(&self) -> &Preview {
        &self.preview
    }

    /// The result of Apply: the transformed profile, or [`Outcome::Unchanged`] when no target
    /// applies. An unreadable target is an error and nothing is applied.
    pub fn apply(&self) -> Result<Outcome, String> {
        if let Some(error) = &self.preview.error {
            return Err(error.clone());
        }
        Ok(match &self.preview.transposed {
            Some(t) if t.time_applied || t.temp_applied => Outcome::Applied(t.profile.clone()),
            _ => Outcome::Unchanged,
        })
    }

    fn refresh(&mut self) {
        self.preview = compute(&self.original, self.mode, &self.targets, &self.stamp);
    }
}

/// Runs every calculation for one mode and set of targets. An error in one of them keeps the
/// others, so the tables still show what can be shown.
fn compute(original: &Profile, mode: MappingMode, targets: &TargetInputs, stamp: &RoastStamp) -> Preview {
    let transposer = Transposer::new(original, mode, targets.clone());
    let source = SourceCells {
        times: transposer.profile_time_texts(),
        temps: transposer.profile_temp_texts(),
        phases: transposer.profile_phases().map(|p| p.map(|s| s.text)),
    };
    let mut error: Option<String> = None;
    let mut note = |e: TransposeError| {
        error.get_or_insert_with(|| e.to_string());
    };
    let time = transposer.preview_time().map_err(&mut note).ok();
    let temp = transposer.preview_temp().map_err(&mut note).ok();
    let transposed = transposer.apply(stamp).map_err(&mut note).ok();
    let result_profile = transposed.as_ref().map(|t| &t.profile);
    let events = result_events(time.as_ref());
    let curves = curves(original, result_profile, &events);
    Preview { source, time, temp, transposed, error, curves }
}

/// The result's events for the chart: only those the profile has (the table shows a dash for the
/// others), in time order.
fn result_events(time: Option<&TimePreview>) -> Vec<(f64, &'static str)> {
    let Some(results) = time.and_then(|t| t.results.as_ref()) else {
        return Vec::new();
    };
    let mut events: Vec<(f64, &'static str)> = TIME_EVENTS
        .iter()
        .enumerate()
        .filter(|(i, _)| results.texts[*i].is_some())
        .map(|(i, label)| (results.seconds[i], *label))
        .collect();
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    events
}

/// Chart curves for the loaded profile and, when there is one, the result. Each profile is
/// shifted so its CHARGE is at zero, as the Python chart does.
pub fn curves(original: &Profile, result: Option<&Profile>, events: &[(f64, &'static str)]) -> Curves {
    let (profile_et, profile_bt) = profile_curves(original);
    let (result_et, result_bt) = result.map(profile_curves).unwrap_or_default();
    Curves { profile_et, profile_bt, result_et, result_bt, events: events.to_vec() }
}

/// ET and BT points of one profile. Dropouts (`-1` or non-finite values) are left out.
fn profile_curves(profile: &Profile) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
    let timex = profile.timex();
    let origin = charge_time(profile, &timex);
    (
        series(&timex, &profile.temp1(), origin),
        series(&timex, &profile.temp2(), origin),
    )
}

/// `timex` at the CHARGE index, or zero when the profile has no CHARGE.
fn charge_time(profile: &Profile, timex: &[f64]) -> f64 {
    let idx = profile.timeindex()[0];
    usize::try_from(idx)
        .ok()
        .and_then(|i| timex.get(i))
        .copied()
        .unwrap_or(0.0)
}

fn series(t: &[f64], v: &[f64], origin: f64) -> Vec<[f64; 2]> {
    t.iter()
        .zip(v)
        .filter(|(ti, vi)| ti.is_finite() && vi.is_finite() && **vi != -1.0)
        .map(|(ti, vi)| [ti - origin, *vi])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_pyliteral::Value;

    fn sample() -> Profile {
        Profile::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog"))
            .expect("profile1.alog loads")
    }

    fn stamp() -> RoastStamp {
        RoastStamp {
            epoch: 1_767_225_600,
            tz_offset: 0,
            roastdate: "Thu Jan 01 2026".into(),
            roastisodate: "2026-01-01".into(),
            roasttime: "00:00:00".into(),
        }
    }

    fn with_drop(text: &str) -> TargetInputs {
        let mut t = TargetInputs::default();
        t.time[3] = text.into();
        t
    }

    #[test]
    fn mode_labels_follow_the_combo_box_order() {
        let labels: Vec<_> = MODES.iter().map(|m| mode_label(*m)).collect();
        assert_eq!(labels, ["Discrete", "Linear", "Quadratic"]);
    }

    #[test]
    fn row_labels_are_sentence_case() {
        assert_eq!(sentence_case("DRY END"), "Dry end");
        assert_eq!(sentence_case("CHARGE"), "Charge");
        assert_eq!(sentence_case("FC START"), "FC start");
        assert_eq!(sentence_case("SC START"), "SC start");
        assert_eq!(sentence_case(""), "");
    }

    #[test]
    fn missing_cells_show_the_dash() {
        assert_eq!(cell(&None), EMPTY);
        assert_eq!(cell(&Some("09:30".into())), "09:30");
    }

    #[test]
    fn starts_discrete_with_no_targets_and_nothing_to_apply() {
        let m = TransposerModel::new(sample(), stamp());
        assert_eq!(m.mode(), MappingMode::Discrete);
        assert!(m.preview().time.as_ref().unwrap().results.is_none());
        assert_eq!(m.apply(), Ok(Outcome::Unchanged));
    }

    #[test]
    fn source_column_shows_the_events_the_profile_has() {
        // profile1.alog has DRY END, FC START and DROP, but no SC START.
        let m = TransposerModel::new(sample(), stamp());
        let source = &m.preview().source;
        assert_eq!(cell(&source.times[2]), EMPTY);
        assert_eq!(cell(&source.temps[0]), "185.2C");
        assert_eq!(cell(&source.temps[3]), EMPTY);
        assert!(source.phases.iter().all(Option::is_some));
    }

    #[test]
    fn drop_target_moves_the_result_drop_and_applies() {
        let mut m = TransposerModel::new(sample(), stamp());
        m.set_targets(with_drop("09:30"));
        let results = m.preview().time.as_ref().unwrap().results.as_ref().unwrap().clone();
        assert!((results.seconds[3] - 570.0).abs() < 1e-9);
        assert_eq!(results.texts[3].as_deref(), Some("9:30"));
        let Outcome::Applied(profile) = m.apply().unwrap() else {
            panic!("a time target applies");
        };
        assert_eq!(profile.timex().len(), m.original().timex().len());
    }

    #[test]
    fn apply_resets_the_roast_identity_to_the_stamp() {
        let mut m = TransposerModel::new(sample(), stamp());
        m.set_targets(with_drop("09:30"));
        let Outcome::Applied(profile) = m.apply().unwrap() else {
            panic!("applies");
        };
        assert_eq!(profile.get("roastepoch"), Some(&Value::Int(1_767_225_600)));
        assert_eq!(profile.get("roastUUID"), Some(&Value::None));
    }

    #[test]
    fn unreadable_temperature_target_is_an_error_and_nothing_applies() {
        let mut m = TransposerModel::new(sample(), stamp());
        let mut t = TargetInputs::default();
        t.temp[4] = "hot".into();
        m.set_targets(t);
        assert!(m.preview().error.as_deref().unwrap().contains("hot"));
        assert!(m.apply().is_err());
    }

    #[test]
    fn a_bad_time_target_counts_as_unset() {
        let mut m = TransposerModel::new(sample(), stamp());
        m.set_targets(with_drop("soon"));
        assert!(m.preview().error.is_none());
        assert_eq!(m.apply(), Ok(Outcome::Unchanged));
    }

    #[test]
    fn clearing_targets_drops_the_result() {
        let mut m = TransposerModel::new(sample(), stamp());
        m.set_targets(with_drop("09:30"));
        m.clear_targets();
        assert!(m.preview().time.as_ref().unwrap().results.is_none());
        assert_eq!(m.apply(), Ok(Outcome::Unchanged));
        assert!(m.targets().time.iter().all(String::is_empty));
    }

    #[test]
    fn changing_mode_recalculates_with_the_same_targets() {
        let mut m = TransposerModel::new(sample(), stamp());
        m.set_targets(with_drop("09:30"));
        let discrete = m.preview().curves.result_et.clone();
        m.set_mode(MappingMode::Quadratic);
        assert_eq!(m.mode(), MappingMode::Quadratic);
        assert_eq!(m.targets().time[3], "09:30");
        let drop = m.preview().time.as_ref().unwrap().results.as_ref().unwrap().seconds[3];
        assert!((drop - 570.0).abs() < 1e-9, "{drop}");
        assert_ne!(m.preview().curves.result_et, discrete);
    }

    #[test]
    fn curves_skip_dropouts_and_shift_to_charge() {
        let p = sample();
        let c = curves(&p, None, &[]);
        assert!(c.result_et.is_empty() && c.events.is_empty());
        assert!(c.profile_et.iter().all(|[t, v]| t.is_finite() && v.is_finite()));
        let timex = p.timex();
        let charge = timex[p.timeindex()[0] as usize];
        let first_valid = timex.iter().zip(p.temp1()).find(|(_, v)| *v != -1.0).unwrap();
        assert_eq!(c.profile_et[0], [first_valid.0 - charge, first_valid.1]);
    }

    #[test]
    fn events_are_kept_as_given() {
        let events = [(60.0, "DRY END"), (240.0, "DROP")];
        assert_eq!(curves(&sample(), None, &events).events, events.to_vec());
    }

    #[test]
    fn only_events_with_a_result_reach_the_chart_in_time_order() {
        // profile1.alog has no SC START, so a target for it must not draw a line at CHARGE.
        let mut m = TransposerModel::new(sample(), stamp());
        let t = TargetInputs {
            time: ["3:30".into(), "6:30".into(), "7:00".into(), "9:30".into()],
            ..TargetInputs::default()
        };
        m.set_targets(t);
        let labels: Vec<_> = m.preview().curves.events.iter().map(|(_, l)| *l).collect();
        assert_eq!(labels, ["DRY END", "FC START", "DROP"]);
        let times: Vec<f64> = m.preview().curves.events.iter().map(|(t, _)| *t).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]));
    }
}

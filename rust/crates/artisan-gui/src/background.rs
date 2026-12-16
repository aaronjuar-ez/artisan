//! The reference roast drawn behind the live or loaded one: Artisan's background profile.
//!
//! [`ShownBackground`] keeps the profile as loaded and a copy aligned to the foreground. The copy is
//! rebuilt from the loaded profile whenever the alignment inputs change (a CHARGE mark, a new
//! alignment event), and the manual nudges are applied again after each rebuild. Nothing here
//! touches egui.

use std::path::Path;

use artisan_background::{Background, BackgroundError, BackgroundSettings, Direction};
use artisan_profile::Profile;

/// Alignment events the GUI offers, numbered as `Background::align` numbers them.
pub const ALIGN_EVENTS: [(u8, &str); 4] = [(0, "CHARGE"), (1, "DRY"), (2, "FCs"), (6, "DROP")];

/// Manual moves offered as text buttons: label, direction and step (seconds or degrees).
pub const NUDGES: [(&str, Direction, i64); 8] = [
    ("-10 s", Direction::Left, 10),
    ("-1 s", Direction::Left, 1),
    ("+1 s", Direction::Right, 1),
    ("+10 s", Direction::Right, 10),
    ("-5\u{00b0}", Direction::Down, 5),
    ("-1\u{00b0}", Direction::Down, 1),
    ("+1\u{00b0}", Direction::Up, 1),
    ("+5\u{00b0}", Direction::Up, 5),
];

/// Background ET and BT at one time. `None` where the background has no reading.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BackgroundValues {
    pub et: Option<f64>,
    pub bt: Option<f64>,
}

/// Background curves on the shown roast's time axis: seconds from its CHARGE. Missing readings are NaN.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    pub t: Vec<f64>,
    pub et: Vec<f64>,
    pub bt: Vec<f64>,
    /// Background ΔBT in degrees per minute.
    pub ror: Vec<f64>,
}

/// The foreground inputs the last alignment was computed from.
#[derive(Debug, Clone, PartialEq)]
struct AlignInputs {
    align_event: u8,
    timeindex: [i64; 8],
    flagstart: bool,
}

/// A background profile, as loaded and as aligned and nudged for display.
#[derive(Debug, Clone)]
pub struct ShownBackground {
    name: String,
    /// The loaded profile, for the statistics line's curve similarity (CM).
    profile: Profile,
    /// The profile as loaded, before any alignment or nudge.
    source: Background,
    /// `source` aligned to the foreground and nudged. This is what is drawn.
    aligned: Background,
    align_event: u8,
    /// Manual moves since the last alignment choice, in seconds and degrees.
    nudge_seconds: i64,
    nudge_degrees: i64,
    inputs: Option<AlignInputs>,
}

impl ShownBackground {
    /// Loads a profile file as the background. The format follows the extension: `.alog`,
    /// `.json` or `.csv`.
    pub fn load(path: &Path) -> Result<Self, String> {
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("background");
        let profile = Profile::load(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
        Self::from_profile(&profile, name)
    }

    /// Makes a background from a profile already in memory. Starts aligned on CHARGE, not yet
    /// aligned to any foreground.
    pub fn from_profile(profile: &Profile, name: &str) -> Result<Self, String> {
        let source = Background::from_profile(profile, &BackgroundSettings::default())
            .map_err(|e| format!("Could not use {name} as a background: {e}"))?;
        Ok(Self {
            name: name.to_owned(),
            profile: profile.clone(),
            aligned: source.clone(),
            source,
            align_event: ALIGN_EVENTS[0].0,
            nudge_seconds: 0,
            nudge_degrees: 0,
            inputs: None,
        })
    }

    /// The profile as loaded. CM compares against it with both DROPs lined up, so the alignment
    /// and nudges do not change it.
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// File name without its extension, for the row.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The alignment event, as [`ALIGN_EVENTS`] numbers it.
    pub fn align_event(&self) -> u8 {
        self.align_event
    }

    /// Manual moves since the last alignment choice, as `(seconds, degrees)`.
    pub fn nudges(&self) -> (i64, i64) {
        (self.nudge_seconds, self.nudge_degrees)
    }

    /// The background as drawn: aligned to the foreground and nudged.
    pub fn background(&self) -> &Background {
        &self.aligned
    }

    /// Chooses the alignment event. This clears the nudges. The next [`align_to`](Self::align_to)
    /// applies the choice.
    pub fn choose_alignment(&mut self, event: u8) {
        self.align_event = event;
        self.nudge_seconds = 0;
        self.nudge_degrees = 0;
        self.inputs = None;
    }

    /// Aligns the background to the foreground (`timealign`). `fg_timex` and `fg_timeindex` are the
    /// foreground's time axis and event indices, and `flagstart` says whether a run is recording.
    /// Does nothing when these inputs match the last call.
    pub fn align_to(&mut self, fg_timex: &[f64], fg_timeindex: [i64; 8], flagstart: bool) -> Result<(), String> {
        let inputs = AlignInputs {
            align_event: self.align_event,
            timeindex: fg_timeindex,
            flagstart,
        };
        if self.inputs.as_ref() == Some(&inputs) {
            return Ok(());
        }
        let mut aligned = self.source.clone();
        aligned
            .align(fg_timex, fg_timeindex, self.align_event, flagstart, true)
            .map_err(|e| e.to_string())?;
        apply_nudges(&mut aligned, self.nudge_seconds, self.nudge_degrees).map_err(|e| e.to_string())?;
        self.aligned = aligned;
        self.inputs = Some(inputs);
        Ok(())
    }

    /// Moves the background by `step` seconds (Left/Right) or degrees (Up/Down). The move is kept
    /// through later alignments.
    pub fn nudge(&mut self, direction: Direction, step: i64) -> Result<(), String> {
        self.aligned.movebackground(direction, step).map_err(|e| e.to_string())?;
        match direction {
            Direction::Right => self.nudge_seconds += step,
            Direction::Left => self.nudge_seconds -= step,
            Direction::Up => self.nudge_degrees += step,
            Direction::Down => self.nudge_degrees -= step,
        }
        Ok(())
    }

    /// ET and BT of the background at `seconds` on the foreground's own time axis (the absolute
    /// `timex` times, not relative to CHARGE).
    pub fn values_at(&self, seconds: f64) -> BackgroundValues {
        BackgroundValues {
            et: self.aligned.et_at(seconds, false).filter(|v| v.is_finite()),
            bt: self.aligned.bt_at(seconds, false).filter(|v| v.is_finite()),
        }
    }

    /// The curves on the shown roast's axis. `origin` is that roast's CHARGE time on the absolute axis.
    pub fn series(&self, origin: f64) -> Series {
        let bg = &self.aligned;
        let n = bg.time.len();
        let at = |values: &[f64], i: usize| values.get(i).copied().unwrap_or(f64::NAN);
        Series {
            t: bg.time.iter().map(|t| t - origin).collect(),
            et: (0..n).map(|i| at(&bg.temp1, i)).collect(),
            bt: (0..n).map(|i| at(&bg.temp2, i)).collect(),
            ror: (0..n).map(|i| bg.delta2.get(i).copied().flatten().unwrap_or(f64::NAN)).collect(),
        }
    }

    /// Times of the background's CHARGE, DRY, FCs, FCe, SCs, SCe, DROP and COOL marks on the shown
    /// roast's axis. Unset marks are left out, as the loader leaves them (CHARGE -1, others 0).
    pub fn event_times(&self, origin: f64) -> Vec<f64> {
        let bg = &self.aligned;
        bg.timeindex
            .iter()
            .enumerate()
            .filter_map(|(k, &i)| {
                let set = if k == 0 { i >= 0 } else { i > 0 };
                if !set {
                    return None;
                }
                bg.time.get(usize::try_from(i).ok()?).map(|t| t - origin)
            })
            .collect()
    }

    /// Lowest and highest finite ET or BT.
    pub fn temp_range(&self) -> Option<(f64, f64)> {
        finite_range(self.aligned.temp1.iter().chain(self.aligned.temp2.iter()).copied())
    }

    /// Lowest and highest finite ΔBT.
    pub fn ror_range(&self) -> Option<(f64, f64)> {
        finite_range(self.aligned.delta2.iter().flatten().copied())
    }
}

/// Applies recorded manual moves to a freshly aligned copy.
fn apply_nudges(bg: &mut Background, seconds: i64, degrees: i64) -> Result<(), BackgroundError> {
    if seconds != 0 {
        let direction = if seconds > 0 { Direction::Right } else { Direction::Left };
        bg.movebackground(direction, seconds.abs())?;
    }
    if degrees != 0 {
        let direction = if degrees > 0 { Direction::Up } else { Direction::Down };
        bg.movebackground(direction, degrees.abs())?;
    }
    Ok(())
}

fn finite_range(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values.filter(|v| v.is_finite()).fold(None, |acc, v| {
        Some(match acc {
            None => (v, v),
            Some((lo, hi)) => (lo.min(v), hi.max(v)),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_pyliteral::Value;

    fn sample_path(name: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/")).join(name)
    }

    fn floats(values: impl Iterator<Item = f64>) -> Value {
        Value::List(values.map(Value::Float).collect())
    }

    /// A profile of one sample per second, from 0 to `len - 1`. ET is flat at 200 and BT rises
    /// 0.2 degrees a second from 50. CHARGE is at `charge`, or unset.
    fn synthetic(len: usize, charge: Option<usize>) -> Profile {
        let mut p = Profile::default();
        p.set("mode", Value::Str("C".into()));
        p.set("timex", floats((0..len).map(|i| i as f64)));
        p.set("temp1", floats(std::iter::repeat_n(200.0, len)));
        p.set("temp2", floats((0..len).map(|i| 50.0 + 0.2 * i as f64)));
        let mut ti = [-1_i64, 0, 0, 0, 0, 0, 0, 0];
        if let Some(c) = charge {
            ti[0] = c as i64;
        }
        p.set("timeindex", Value::List(ti.iter().map(|&x| Value::Int(x)).collect()));
        p
    }

    /// The foreground's axis: the same ramp shifted to start at `start`, with CHARGE at `charge`.
    fn foreground_axis(len: usize, charge: Option<usize>) -> (Vec<f64>, [i64; 8]) {
        let timex = (0..len).map(|i| i as f64).collect();
        let mut ti = [-1_i64, 0, 0, 0, 0, 0, 0, 0];
        if let Some(c) = charge {
            ti[0] = c as i64;
        }
        (timex, ti)
    }

    fn background(charge: Option<usize>) -> ShownBackground {
        ShownBackground::from_profile(&synthetic(301, charge), "bg").unwrap()
    }

    #[test]
    fn loads_alog_json_and_csv_by_extension() {
        let alog = ShownBackground::load(&sample_path("profile1.alog")).unwrap();
        assert_eq!(alog.name(), "profile1");
        assert!(alog.background().time.len() > 100);
        let json = ShownBackground::load(&sample_path("profile1.json")).unwrap();
        assert_eq!(json.background().time.len(), alog.background().time.len());

        let dir = std::env::temp_dir().join(format!("artisan-gui-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let csv = dir.join("roast.csv");
        let profile = Profile::load(sample_path("profile1.alog")).unwrap();
        std::fs::write(&csv, profile.to_artisan_csv().unwrap()).unwrap();
        let from_csv = ShownBackground::load(&csv).unwrap();
        assert!(!from_csv.background().time.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_unreadable_file_is_reported() {
        let err = ShownBackground::load(Path::new("/nonexistent/background.alog")).unwrap_err();
        assert!(err.starts_with("Could not open /nonexistent/background.alog"), "{err}");
    }

    #[test]
    fn charge_is_aligned_to_the_foreground_charge() {
        // Background CHARGE at 100 s, foreground CHARGE at 50 s: the background moves 50 s earlier.
        let mut bg = background(Some(100));
        let (timex, ti) = foreground_axis(301, Some(50));
        bg.align_to(&timex, ti, true).unwrap();
        let aligned = bg.background();
        assert_eq!(aligned.time[100], 50.0);
        assert_eq!(bg.nudges(), (0, 0));
    }

    #[test]
    fn a_new_charge_on_the_foreground_realigns_the_background() {
        let mut bg = background(Some(100));
        let (timex, ti) = foreground_axis(301, None);
        bg.align_to(&timex, ti, false).unwrap();
        let before = bg.background().time[100];
        // Foreground CHARGE marked at 60 s.
        let (timex, ti) = foreground_axis(301, Some(60));
        bg.align_to(&timex, ti, true).unwrap();
        assert_eq!(bg.background().time[100], 60.0);
        assert_ne!(before, 60.0);
    }

    #[test]
    fn unchanged_inputs_do_not_recompute() {
        let mut bg = background(Some(100));
        let (timex, ti) = foreground_axis(301, Some(50));
        bg.align_to(&timex, ti, true).unwrap();
        bg.nudge(Direction::Right, 10).unwrap();
        // Same inputs: the nudge stays, and the alignment is not rebuilt underneath it.
        bg.align_to(&timex, ti, true).unwrap();
        assert_eq!(bg.background().time[100], 60.0);
    }

    #[test]
    fn nudges_move_time_and_temperature() {
        let mut bg = background(Some(100));
        let (timex, ti) = foreground_axis(301, Some(50));
        bg.align_to(&timex, ti, true).unwrap();
        let base_bt = bg.background().temp2[10];
        bg.nudge(Direction::Right, 10).unwrap();
        assert_eq!(bg.background().time[100], 60.0);
        bg.nudge(Direction::Left, 1).unwrap();
        assert_eq!(bg.background().time[100], 59.0);
        bg.nudge(Direction::Up, 5).unwrap();
        assert!((bg.background().temp2[10] - (base_bt + 5.0)).abs() < 1e-9);
        bg.nudge(Direction::Down, 1).unwrap();
        assert!((bg.background().temp2[10] - (base_bt + 4.0)).abs() < 1e-9);
        assert_eq!(bg.nudges(), (9, 4));
    }

    #[test]
    fn nudges_survive_a_realignment() {
        let mut bg = background(Some(100));
        let (timex, ti) = foreground_axis(301, Some(50));
        bg.align_to(&timex, ti, true).unwrap();
        bg.nudge(Direction::Right, 10).unwrap();
        bg.nudge(Direction::Up, 5).unwrap();
        let base_bt = bg.source.temp2[10];
        // The foreground's CHARGE moves to 60 s: alignment shifts 40 s later, the nudge adds 10 s.
        let (timex, ti) = foreground_axis(301, Some(60));
        bg.align_to(&timex, ti, true).unwrap();
        assert_eq!(bg.background().time[100], 70.0);
        assert!((bg.background().temp2[10] - (base_bt + 5.0)).abs() < 1e-9);
    }

    #[test]
    fn choosing_an_alignment_clears_the_nudges() {
        let mut bg = background(Some(100));
        let (timex, ti) = foreground_axis(301, Some(50));
        bg.align_to(&timex, ti, true).unwrap();
        bg.nudge(Direction::Right, 10).unwrap();
        bg.choose_alignment(0);
        bg.align_to(&timex, ti, true).unwrap();
        assert_eq!(bg.nudges(), (0, 0));
        assert_eq!(bg.background().time[100], 50.0);
    }

    #[test]
    fn values_are_read_on_the_foreground_axis() {
        let mut bg = background(Some(100));
        let (timex, ti) = foreground_axis(301, Some(50));
        bg.align_to(&timex, ti, true).unwrap();
        // The background's own sample 100 s (BT 70) now sits at 50 s on the foreground axis.
        let at_charge = bg.values_at(50.0);
        assert!((at_charge.bt.unwrap() - 70.0).abs() < 1e-9);
        assert_eq!(at_charge.et, Some(200.0));
        assert_eq!(bg.values_at(-1000.0).bt, None);
    }

    #[test]
    fn series_and_events_sit_on_the_shown_axis() {
        let mut bg = background(Some(100));
        let (timex, ti) = foreground_axis(301, Some(50));
        bg.align_to(&timex, ti, true).unwrap();
        // The shown roast's CHARGE is at 50 s on the absolute axis.
        let series = bg.series(50.0);
        assert_eq!(series.t.len(), series.et.len());
        assert_eq!(series.t[0], -100.0);
        assert_eq!(bg.event_times(50.0), vec![0.0]);
        assert_eq!(bg.temp_range(), Some((50.0, 200.0)));
    }

    #[test]
    fn events_are_left_out_when_unset() {
        let bg = background(None);
        assert!(bg.event_times(0.0).is_empty());
    }
}

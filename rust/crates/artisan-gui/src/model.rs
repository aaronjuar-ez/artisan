//! View model: turns a loaded [`Profile`] into the series, event markers and
//! readouts the UI draws. Everything here is plain data and is unit-tested.

use crate::extras::{extra_curves, ExtraCurve};
use crate::format::temp_unit;
use crate::ror::{ror_per_min, ror_per_min_with};
use artisan_recorder::{MathFormula, ProfileMath, VirtualDeviceSettings};
use artisan_events::{EventProfile, SpecialEvent};
use artisan_profile::{Profile, RoastEvent};
use artisan_pyliteral::Value;
use artisan_units::find_tp_index;

/// A roast event placed on the time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct EventMark {
    pub event: RoastEvent,
    pub label: &'static str,
    /// Seconds relative to CHARGE.
    pub t: f64,
    /// Bean temperature at the event, if available.
    pub bt: Option<f64>,
}

/// A special event (a button press, slider move or alarm record) placed on the time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct SpecialMark {
    /// Event type: `0..=3` for the custom types and slider events, `4` for untyped `--`.
    pub etype: i64,
    /// Seconds relative to CHARGE.
    pub t: f64,
    /// Bean temperature at the event, if finite.
    pub bt: Option<f64>,
    /// Internal event value.
    pub value: f64,
    /// Free text shown on hover.
    pub description: String,
}

/// Values at one point in time. `None` means no finite value is available.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Readout {
    pub et: Option<f64>,
    pub bt: Option<f64>,
    pub ror: Option<f64>,
    /// Seconds relative to CHARGE.
    pub elapsed: Option<f64>,
}

/// Everything needed to draw one roast.
#[derive(Debug, Clone, PartialEq)]
pub struct RoastView {
    pub title: String,
    /// Degree unit label, e.g. `°C`.
    pub unit: &'static str,
    /// Absolute time of CHARGE (the first sample when CHARGE is unset), on the source's own axis.
    /// `t` is measured from it, so background curves on that axis are shifted by this value.
    pub origin: f64,
    /// Sample times in seconds relative to CHARGE (ascending).
    pub t: Vec<f64>,
    pub et: Vec<f64>,
    pub bt: Vec<f64>,
    /// BT rate of rise in degrees per minute (NaN where undefined).
    pub ror: Vec<f64>,
    pub events: Vec<EventMark>,
    /// Special events, in recording order. Events outside the samples are dropped.
    pub specials: Vec<SpecialMark>,
    /// Visible extra-device channels of a loaded profile; empty for live runs.
    pub extras: Vec<ExtraCurve>,
    /// The turning point: time relative to CHARGE and BT. `None` when Python's `findTP` finds none.
    pub tp: Option<[f64; 2]>,
}

fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

/// The TP mark as Python's redraw places it: `findTP` over the markers, drawn only for an index
/// above 0 (canvas.py:8306-8307).
fn tp_mark(timeindex: &[i64; 8], timex: &[f64], t: &[f64], bt: &[f64]) -> Option<[f64; 2]> {
    let i = find_tp_index(timeindex, timex, bt);
    (i > 0 && i < t.len()).then(|| finite(bt[i]).map(|b| [t[i], b])).flatten()
}

impl RoastView {
    /// Builds the view. `fallback_title` is used when the profile has no title.
    /// Time is taken relative to CHARGE, or to the first sample if CHARGE is unset.
    /// `delta_bt_function` is the app's `DeltaBTfunction`; a blank formula leaves the RoR as
    /// computed. Python evaluates it with `eval_math_expression_RT(f, timex[i], 'R2', d)`,
    /// where only `x` is the raw delta (see `artisan_recorder::ProfileMath`).
    pub fn from_profile(profile: &Profile, fallback_title: &str, delta_bt_function: &str) -> Self {
        let timex = profile.timex();
        let et_raw = profile.temp1();
        let bt_raw = profile.temp2();
        let n = timex.len().min(et_raw.len()).min(bt_raw.len());

        let charge = profile
            .event_index(RoastEvent::Charge)
            .filter(|&i| i < n)
            .map(|i| timex[i])
            .unwrap_or_else(|| timex.first().copied().unwrap_or(0.0));

        let t: Vec<f64> = timex[..n].iter().map(|x| x - charge).collect();
        let et = et_raw[..n].to_vec();
        let bt = bt_raw[..n].to_vec();
        let start = profile.event_index(RoastEvent::Charge).filter(|&i| i < n).unwrap_or(0);
        let end = profile.event_index(RoastEvent::Drop).filter(|&i| i < n).unwrap_or(n.saturating_sub(1));
        let formula = MathFormula::new(delta_bt_function.to_owned());
        let ror = if formula.is_blank() {
            ror_per_min(&t, &bt, start..=end, profile.mode() == 'F')
        } else {
            let math = ProfileMath::new(profile, &VirtualDeviceSettings::default());
            // `t` is relative to CHARGE; Python passes the profile's own time axis.
            let eval = |tr: f64, d: f64| math.eval_rt(&formula, tr + charge, "R2", d);
            ror_per_min_with(&t, &bt, start..=end, profile.mode() == 'F', Some(&eval))
        };

        let tp = tp_mark(&profile.timeindex(), &timex[..n], &t, &bt);
        let events = RoastEvent::ALL
            .iter()
            .filter_map(|&event| {
                let i = profile.event_index(event).filter(|&i| i < n)?;
                Some(EventMark {
                    event,
                    label: event.label(),
                    t: t[i],
                    bt: finite(bt[i]),
                })
            })
            .collect();

        let title = match profile.title().trim() {
            "" => fallback_title.to_owned(),
            s => s.to_owned(),
        };
        let specials = EventProfile::from_profile(&Value::from_str_map(profile.data.clone()))
            .map(|p| p.events.into_vec())
            .unwrap_or_default();

        RoastView {
            title,
            unit: temp_unit(profile.mode()),
            origin: charge,
            t,
            et,
            bt,
            ror,
            events,
            specials: Vec::new(),
            extras: extra_curves(profile, charge),
            tp,
        }
        .with_special_events(&specials)
    }

    /// Builds the view of a live recording. `ror` is the recorder's own ΔBT (NaN where undefined),
    /// and `timeindex` places the events the same way `artisan_profile` reads them. Samples
    /// beyond the shortest of `timex`, `et` and `bt` are ignored.
    pub fn from_live(
        title: String,
        mode: char,
        timex: &[f64],
        et: &[f64],
        bt: &[f64],
        mut ror: Vec<f64>,
        timeindex: [i64; 8],
    ) -> Self {
        let n = timex.len().min(et.len()).min(bt.len());
        let indexed = |event: RoastEvent| {
            let i = timeindex[event as usize];
            let set = match event {
                RoastEvent::Charge => i >= 0,
                _ => i > 0,
            };
            (set && (i as usize) < n).then_some(i as usize)
        };
        let charge = indexed(RoastEvent::Charge)
            .map(|i| timex[i])
            .unwrap_or_else(|| timex.first().copied().unwrap_or(0.0));
        let t: Vec<f64> = timex[..n].iter().map(|x| x - charge).collect();
        ror.resize(n, f64::NAN);
        let events = RoastEvent::ALL
            .iter()
            .filter_map(|&event| {
                let i = indexed(event)?;
                Some(EventMark {
                    event,
                    label: event.label(),
                    t: t[i],
                    bt: finite(bt[i]),
                })
            })
            .collect();
        let tp = tp_mark(&timeindex, &timex[..n], &t, &bt[..n]);
        RoastView {
            title,
            unit: temp_unit(mode),
            origin: charge,
            t,
            et: et[..n].to_vec(),
            bt: bt[..n].to_vec(),
            ror: ror[..n].to_vec(),
            events,
            specials: Vec::new(),
            extras: Vec::new(),
            tp,
        }
    }

    /// Places special events on the samples. An event whose index is outside the samples is
    /// dropped. Its BT is the sample's BT when that is finite.
    pub fn with_special_events(mut self, events: &[SpecialEvent]) -> Self {
        let t = &self.t;
        let bt = &self.bt;
        self.specials = events
            .iter()
            .filter_map(|e| {
                let i = usize::try_from(e.index_into_timex).ok()?;
                Some(SpecialMark {
                    etype: e.etype,
                    t: *t.get(i)?,
                    bt: bt.get(i).copied().and_then(finite),
                    value: e.value,
                    description: e.description.clone(),
                })
            })
            .collect();
        self
    }

    /// The `(t, value)` samples of slider `index` (event type `index`), in time order. These
    /// are the points of that slider's step line.
    pub fn slider_samples(&self, index: usize) -> Vec<(f64, f64)> {
        let mut samples: Vec<(f64, f64)> = self
            .specials
            .iter()
            .filter(|s| usize::try_from(s.etype) == Ok(index))
            .map(|s| (s.t, s.value))
            .collect();
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        samples
    }

    /// Index of the sample whose time is closest to `t`.
    fn nearest_index(&self, t: f64) -> Option<usize> {
        if self.t.is_empty() {
            return None;
        }
        let k = self.t.partition_point(|&x| x < t);
        let candidates = [k.checked_sub(1), (k < self.t.len()).then_some(k)];
        candidates
            .into_iter()
            .flatten()
            .min_by(|&a, &b| {
                (self.t[a] - t)
                    .abs()
                    .total_cmp(&(self.t[b] - t).abs())
            })
    }

    /// Values at the sample nearest to `t` (seconds relative to CHARGE).
    pub fn readout_at(&self, t: f64) -> Readout {
        match self.nearest_index(t) {
            Some(i) => Readout {
                et: finite(self.et[i]),
                bt: finite(self.bt[i]),
                ror: finite(self.ror[i]),
                elapsed: finite(self.t[i]),
            },
            None => Readout::default(),
        }
    }

    /// Values at the final sample of the roast.
    pub fn final_readout(&self) -> Readout {
        self.t.last().map_or(Readout::default(), |&t| self.readout_at(t))
    }

    /// Lowest and highest finite temperature across ET and BT.
    pub fn temp_range(&self) -> Option<(f64, f64)> {
        let extras = self.extras.iter().filter(|c| !c.on_delta).flat_map(|c| c.values.iter());
        range(self.et.iter().chain(self.bt.iter()).chain(extras).copied())
    }

    /// Lowest and highest finite RoR value, with the extra curves drawn on the RoR axis.
    pub fn ror_range(&self) -> Option<(f64, f64)> {
        let extras = self.extras.iter().filter(|c| c.on_delta).flat_map(|c| c.values.iter());
        range(self.ror.iter().chain(extras).copied())
    }
}

/// The smallest range covering both ranges, where either may be missing.
pub(crate) fn join_ranges(a: Option<(f64, f64)>, b: Option<(f64, f64)>) -> Option<(f64, f64)> {
    match (a, b) {
        (Some((a0, a1)), Some((b0, b1))) => Some((a0.min(b0), a1.max(b1))),
        (x, None) => x,
        (None, y) => y,
    }
}

/// Lowest and highest finite value.
pub(crate) fn range(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values
        .filter(|v| v.is_finite())
        .fold(None, |acc, v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Seven samples, 10 s apart, CHARGE at index 2 (t=20 s), DROP at index 5 (t=50 s, slot 6).
    fn sample_profile() -> Profile {
        Profile::from_json_str(
            r#"{
                "title": "Test roast",
                "mode": "F",
                "timex": [0, 10, 20, 30, 40, 50, 60],
                "temp1": [200, 210, 220, 230, 240, 250, 260],
                "temp2": [100, 110, 120, 130, 140, 150, 160],
                "timeindex": [2, 0, 0, 0, 0, 0, 5, 0]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn origin_is_the_charge_time() {
        // CHARGE at index 1 (t = 10): the origin is that time, and the axis starts 10 s before it.
        let view = RoastView::from_live("Live".into(), 'C', &[0.0, 10.0, 20.0], &[1.0; 3], &[1.0; 3], vec![], [1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(view.origin, 10.0);
        assert_eq!(view.t[0], -10.0);
    }

    #[test]
    fn delta_bt_function_is_applied_like_python() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog");
        let Ok(p) = Profile::load(path) else { return };
        let plain = RoastView::from_profile(&p, "x", "");
        let halved = RoastView::from_profile(&p, "x", "x / 2");
        let mut compared = 0;
        for (a, b) in plain.ror.iter().zip(&halved.ror) {
            if a.is_finite() && b.is_finite() {
                assert!((a / 2.0 - b).abs() < 1e-9, "{a} / 2 != {b}");
                compared += 1;
            }
        }
        assert!(compared > 100, "{compared}");
        // Only `x` holds the raw delta; R2 is the last live RoR, 0 for a loaded profile.
        let zeros = RoastView::from_profile(&p, "x", "R2 * 1.1");
        assert!(zeros.ror.iter().filter(|v| v.is_finite()).all(|v| v.abs() < 1e-9));
    }

    #[test]
    fn the_tp_mark_is_where_the_computed_tp_is() {
        let path = format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"));
        let p = Profile::load(path).unwrap();
        let v = RoastView::from_profile(&p, "x", "");
        let info = p.computed();
        let [t, bt] = v.tp.unwrap();
        assert!((t - info.tp_time.unwrap()).abs() < 0.06, "{t} {:?}", info.tp_time);
        assert!((bt - info.tp_bt.unwrap()).abs() < 0.06, "{bt} {:?}", info.tp_bt);
        // a TP on the first sample is not marked (`TP_index > 0`)
        let one = RoastView::from_live("x".into(), 'C', &[0.0], &[200.0], &[150.0], Vec::new(), [0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(one.tp, None);
    }

    #[test]
    fn join_ranges_covers_both() {
        assert_eq!(join_ranges(Some((1.0, 5.0)), Some((-2.0, 3.0))), Some((-2.0, 5.0)));
        assert_eq!(join_ranges(None, Some((1.0, 2.0))), Some((1.0, 2.0)));
        assert_eq!(join_ranges(None, None), None);
    }

    #[test]
    fn times_are_relative_to_charge() {
        let v = RoastView::from_profile(&sample_profile(), "x", "");
        assert_eq!(v.t, vec![-20.0, -10.0, 0.0, 10.0, 20.0, 30.0, 40.0]);
        assert_eq!(v.unit, "\u{00b0}F");
        assert_eq!(v.title, "Test roast");
    }

    #[test]
    fn events_are_placed_and_labelled() {
        let v = RoastView::from_profile(&sample_profile(), "x", "");
        let labels: Vec<(&str, f64)> = v.events.iter().map(|e| (e.label, e.t)).collect();
        assert_eq!(labels, vec![("CHARGE", 0.0), ("DROP", 30.0)]);
        assert_eq!(v.events[1].bt, Some(150.0));
    }

    #[test]
    fn readout_picks_nearest_sample() {
        let v = RoastView::from_profile(&sample_profile(), "x", "");
        let r = v.readout_at(12.0);
        assert_eq!(r.elapsed, Some(10.0));
        assert_eq!(r.et, Some(230.0));
        assert_eq!(r.bt, Some(130.0));
        assert_eq!(v.readout_at(-100.0).elapsed, Some(-20.0));
    }

    #[test]
    fn final_readout_is_last_sample() {
        let v = RoastView::from_profile(&sample_profile(), "x", "");
        let r = v.final_readout();
        assert_eq!(r.elapsed, Some(40.0));
        assert_eq!(r.bt, Some(160.0));
    }

    #[test]
    fn ranges_cover_the_extra_curves_on_their_axis() {
        let mut view = RoastView::from_live("t".into(), 'C', &[0.0, 1.0], &[200.0, 210.0], &[100.0, 120.0], vec![5.0, 6.0], [-1, 0, 0, 0, 0, 0, 0, 0]);
        let curve = |on_delta: bool, values: Vec<f64>| crate::extras::ExtraCurve {
            label: String::new(),
            color: String::new(),
            on_delta,
            t: vec![0.0, 1.0],
            values,
        };
        view.extras = vec![curve(false, vec![50.0, f64::NAN]), curve(true, vec![-3.0, 20.0])];
        assert_eq!(view.temp_range(), Some((50.0, 210.0)));
        assert_eq!(view.ror_range(), Some((-3.0, 20.0)));
    }

    #[test]
    fn ranges_cover_both_curves() {
        let v = RoastView::from_profile(&sample_profile(), "x", "");
        assert_eq!(v.temp_range(), Some((100.0, 260.0)));
    }

    #[test]
    fn empty_profile_gives_empty_view() {
        let p = Profile::from_json_str("{}").unwrap();
        let v = RoastView::from_profile(&p, "fallback", "");
        assert_eq!(v.title, "fallback");
        assert!(v.t.is_empty() && v.events.is_empty());
        assert_eq!(v.final_readout(), Readout::default());
        assert_eq!(v.temp_range(), None);
    }

    #[test]
    fn charge_unset_uses_first_sample() {
        let p = Profile::from_json_str(
            r#"{"timex":[5,6,7],"temp1":[1,2,3],"temp2":[1,2,3],"timeindex":[-1]}"#,
        )
        .unwrap();
        let v = RoastView::from_profile(&p, "x", "");
        assert_eq!(v.t, vec![0.0, 1.0, 2.0]);
        assert!(v.events.is_empty());
    }

    #[test]
    fn loads_sample_alog_when_present() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/test/data/profile1.alog");
        if !Path::new(path).exists() {
            return;
        }
        let p = Profile::load(path).unwrap();
        let v = RoastView::from_profile(&p, "x", "");
        assert_eq!(v.title, "Guji Shakiso");
        assert_eq!(v.events[0].label, "CHARGE");
        assert_eq!(v.events[0].t, 0.0);
        assert_eq!(v.t.len(), p.timex().len());
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn live_view_places_events_and_passes_ror_through() {
        let timex = [0.0, 10.0, 20.0, 30.0, 40.0];
        let et = [200.0; 5];
        let bt = [100.0, 110.0, 120.0, 130.0, 140.0];
        let ror = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        // CHARGE at index 1, DRY END at index 3.
        let v = RoastView::from_live("Live".into(), 'C', &timex, &et, &bt, ror.clone(), [1, 3, 0, 0, 0, 0, 0, 0]);
        assert_eq!(v.t, vec![-10.0, 0.0, 10.0, 20.0, 30.0]);
        assert_eq!(v.ror, ror);
        assert_eq!(v.unit, "\u{00b0}C");
        let labels: Vec<(&str, f64)> = v.events.iter().map(|e| (e.label, e.t)).collect();
        assert_eq!(labels, vec![("CHARGE", 0.0), ("DRY END", 20.0)]);
    }

    #[test]
    fn live_view_without_events_starts_at_first_sample() {
        let v = RoastView::from_live("x".into(), 'F', &[5.0, 6.0], &[1.0, 2.0], &[1.0, 2.0], vec![], [-1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(v.t, vec![0.0, 1.0]);
        assert!(v.events.is_empty());
        assert!(v.ror.iter().all(|r| r.is_nan()));
        assert_eq!(v.unit, "\u{00b0}F");
    }
}

#[cfg(test)]
mod special_tests {
    use super::*;
    use artisan_events::SpecialEvent;

    fn live_view() -> RoastView {
        RoastView::from_live(
            "Live".into(),
            'C',
            &[0.0, 10.0, 20.0, 30.0],
            &[200.0, 201.0, 202.0, 203.0],
            &[100.0, f64::NAN, 120.0, 130.0],
            vec![],
            [1, 0, 0, 0, 0, 0, 0, 0],
        )
    }

    #[test]
    fn events_are_placed_on_their_sample_with_bt() {
        let events = [SpecialEvent::new(2, 0, 42.0, "Air")];
        let v = live_view().with_special_events(&events);
        assert_eq!(v.specials.len(), 1);
        let m = &v.specials[0];
        assert_eq!((m.etype, m.t, m.bt, m.value), (0, 10.0, Some(120.0), 42.0));
        assert_eq!(m.description, "Air");
    }

    #[test]
    fn event_with_no_finite_bt_has_no_bt() {
        let v = live_view().with_special_events(&[SpecialEvent::new(1, 4, 0.0, "Tick")]);
        assert_eq!(v.specials[0].bt, None);
        assert_eq!(v.specials[0].etype, 4);
    }

    #[test]
    fn events_outside_the_samples_and_negative_indexes_are_dropped() {
        let events = [
            SpecialEvent::new(-1, 0, 1.0, "neg"),
            SpecialEvent::new(4, 0, 1.0, "past end"),
            SpecialEvent::new(3, 1, 2.0, "last"),
        ];
        let v = live_view().with_special_events(&events);
        let names: Vec<&str> = v.specials.iter().map(|s| s.description.as_str()).collect();
        assert_eq!(names, vec!["last"]);
    }

    #[test]
    fn slider_samples_group_one_type_in_time_order() {
        let events = [
            SpecialEvent::new(3, 1, 30.0, "b"),
            SpecialEvent::new(1, 0, 10.0, "a"),
            SpecialEvent::new(0, 1, 20.0, "c"),
            SpecialEvent::new(2, 4, 99.0, "untyped"),
        ];
        let v = live_view().with_special_events(&events);
        // CHARGE is at index 1 here, so index 0 is at t = -10 s and index 3 at t = 20 s.
        assert_eq!(v.slider_samples(1), vec![(-10.0, 20.0), (20.0, 30.0)]);
        assert_eq!(v.slider_samples(0), vec![(0.0, 10.0)]);
        assert!(v.slider_samples(2).is_empty());
    }

    #[test]
    fn loaded_profile_carries_its_special_events() {
        let p = Profile::from_json_str(
            r#"{
                "timex": [0, 10, 20, 30],
                "temp1": [200, 210, 220, 230],
                "temp2": [100, 110, 120, 130],
                "timeindex": [0, 0, 0, 0, 0, 0, 0, 0],
                "specialevents": [1, 2],
                "specialeventstype": [0, 4],
                "specialeventsvalue": [42.0, 0.0],
                "specialeventsStrings": ["Air", "Tick"]
            }"#,
        )
        .unwrap();
        let v = RoastView::from_profile(&p, "x", "");
        let names: Vec<(&str, f64, Option<f64>)> = v
            .specials
            .iter()
            .map(|s| (s.description.as_str(), s.t, s.bt))
            .collect();
        assert_eq!(names, vec![("Air", 10.0, Some(110.0)), ("Tick", 20.0, Some(120.0))]);
        assert_eq!(v.specials[0].etype, 0);
        assert_eq!(v.specials[0].value, 42.0);
    }

    #[test]
    fn profile_without_special_events_has_none() {
        let p = Profile::from_json_str(r#"{"timex":[0,1],"temp1":[1,2],"temp2":[1,2]}"#).unwrap();
        assert!(RoastView::from_profile(&p, "x", "").specials.is_empty());
    }
}

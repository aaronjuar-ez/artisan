//! Live recording through the core engine `artisan_recorder::Recorder`, fed with
//! external samples (`push_sample`) on the caller's clock. The core applies Artisan's
//! input filters (dropouts, spikes, limits), curve smoothing and live RoR; this module
//! maps it to the FFI types and enforces the event order rules the UI relies on.
//! Automatic CHARGE/DRY/FCs/DROP detection is off for now: the UI marks events.
use crate::profile::{clean_reading, from_core_event, to_core_event};
use crate::{AnalysisSettings, EventKind, LiveReadout, RoastEventMark, TempUnit};
use artisan_devices::{clock::ManualClock, Device, DeviceError, Sample};
use artisan_profile::{Profile, RoastEvent};
use artisan_pyliteral::Value;
use artisan_recorder::{Recorder as Engine, RecorderSettings, TempMode};
use crate::analysis::{delta_convert, unit_values};
use std::time::{SystemTime, UNIX_EPOCH};

/// Samples arrive through `push_sample`; the engine never reads this device.
struct ExternalFeed;

impl Device for ExternalFeed {
    fn connect(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
    fn read(&mut self) -> Result<Sample, DeviceError> {
        Err(DeviceError::NotConnected)
    }
    fn disconnect(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
}

pub(crate) struct Recorder {
    title: String,
    unit: TempUnit,
    interval: f64,
    engine: Engine,
}

fn base_settings(unit: TempUnit, interval: f64) -> RecorderSettings {
    let mode = if unit == TempUnit::Fahrenheit { TempMode::F } else { TempMode::C };
    let mut s = RecorderSettings::new(mode, interval);
    s.auto_charge = false;
    s.auto_drop = false;
    s.auto_dry = false;
    s.auto_fcs = false;
    s
}

fn new_engine(unit: TempUnit, interval: f64) -> Engine {
    let mut e = Engine::new(Box::new(ExternalFeed), Box::new(ManualClock::new()), base_settings(unit, interval));
    // ExternalFeed::connect cannot fail.
    let _ = e.start_recording();
    e
}

impl Recorder {
    pub fn new(title: String, unit: TempUnit) -> Self {
        let interval = 1.0;
        Recorder { title, unit, interval, engine: new_engine(unit, interval) }
    }

    /// Nominal sampling interval (s); the engine sizes its RoR windows from it.
    pub fn set_interval(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 && seconds != self.interval {
            self.interval = seconds;
            let mut s = self.engine.settings().clone();
            s.interval = seconds;
            self.engine.set_settings(s);
        }
    }

    /// Applies the user's smoothing and RoR settings to the engine when they change.
    fn apply(&mut self, settings: &AnalysisSettings) {
        let mut s = self.engine.settings().clone();
        let (curve, span, delta) = (
            settings.smoothing_window.max(1) as usize,
            settings.ror_window_s.max(1.0),
            settings.ror_smoothing_window.max(1) as usize,
        );
        if s.curve_filter != curve || s.delta_bt_span != span || s.delta_bt_filter != delta {
            s.curve_filter = curve;
            s.delta_et_span = span;
            s.delta_bt_span = span;
            s.delta_et_filter = delta;
            s.delta_bt_filter = delta;
            self.engine.set_settings(s);
        }
    }

    /// Feeds one sample (time on the caller's clock, temperatures in the recorder unit,
    /// NaN = dropout). Samples with a non-finite or non-increasing time are ignored.
    pub fn push(&mut self, t: f64, et: f64, bt: f64, settings: &AnalysisSettings) {
        if !t.is_finite() || self.engine.timex().last().is_some_and(|&last| t <= last) {
            return;
        }
        self.apply(settings);
        let opt = |v: f64| v.is_finite().then_some(v);
        self.engine.push_sample(t, opt(et), opt(bt), &[]);
    }

    fn index_of(&self, ev: RoastEvent) -> Option<usize> {
        let i = self.engine.timeindex()[ev as usize];
        let set = if ev == RoastEvent::Charge { i >= 0 } else { i > 0 };
        set.then_some(i as usize)
    }

    /// Marks `kind` at the latest sample. CHARGE first; DRY END, FC, SC and DROP after
    /// CHARGE; COOL after DROP. Re-marking moves the event to the latest sample.
    pub fn mark(&mut self, kind: EventKind) -> Option<RoastEventMark> {
        let ev = to_core_event(kind);
        let last = self.engine.timex().len().checked_sub(1)?;
        let after = |r: RoastEvent| self.index_of(r).is_some_and(|i| last > i);
        let allowed = match ev {
            RoastEvent::Charge => true,
            RoastEvent::Cool => after(RoastEvent::Drop),
            _ => after(RoastEvent::Charge),
        };
        if !allowed {
            return None;
        }
        if self.index_of(ev).is_some() {
            // The engine toggles: undo first so the next mark sets it at the latest sample.
            self.engine.mark_event(ev);
        }
        self.engine.mark_event(ev)?;
        let i = self.index_of(ev)?;
        Some(self.mark_at(ev, i))
    }

    /// Removes an event. Clearing CHARGE clears every event; clearing DROP also clears COOL.
    pub fn clear(&mut self, kind: EventKind) {
        let ev = to_core_event(kind);
        let mut order = match ev {
            RoastEvent::Charge => RoastEvent::ALL.to_vec(),
            RoastEvent::Drop => vec![RoastEvent::Drop, RoastEvent::Cool],
            other => vec![other],
        };
        // Undo dependants before the event they depend on.
        order.reverse();
        for e in order {
            if self.index_of(e).is_some() {
                self.engine.mark_event(e);
            }
        }
    }

    /// Time origin: CHARGE if set, otherwise the first sample.
    fn origin(&self) -> Option<f64> {
        let t = self.engine.timex();
        self.index_of(RoastEvent::Charge).map(|c| t[c]).or_else(|| t.first().copied())
    }

    fn mark_at(&self, ev: RoastEvent, i: usize) -> RoastEventMark {
        let t = self.engine.timex();
        let origin = self.origin().unwrap_or(t[i]);
        let at = |v: &[f64]| v.get(i).copied().map_or(f64::NAN, clean_reading);
        RoastEventMark {
            kind: from_core_event(ev),
            label: ev.label().to_string(),
            time_s: t[i] - origin,
            et: at(self.engine.et_readings()),
            bt: at(self.engine.bt_readings()),
            index: i as u32,
        }
    }

    /// Latest filtered readings and the engine's live RoR, in `settings.unit`.
    pub fn readout(&self, settings: &AnalysisSettings) -> LiveReadout {
        let r = self.engine.readout();
        let (src, dst) = (self.unit, settings.unit);
        let temp = |v: Option<f64>| v.map_or(f64::NAN, |v| unit_values(&[v], src, dst)[0]);
        // RoR is a temperature difference per minute: scale only, no offset.
        let rate = |v: Option<f64>| v.map_or(f64::NAN, |v| delta_convert(v, src, dst));
        let elapsed = match (r.elapsed_since_charge, r.time, self.engine.timex().first()) {
            (Some(e), _, _) => e,
            (None, Some(t), Some(&first)) => t - first,
            _ => f64::NAN,
        };
        LiveReadout {
            elapsed_s: elapsed,
            et: temp(r.et),
            bt: temp(r.bt),
            // The engine repeats the last rate for dropouts and seeds it with 0, so a
            // channel without a current reading (e.g. ET of a bean-only probe) has no RoR.
            ror_et: if r.et.is_some() { rate(r.delta_et) } else { f64::NAN },
            ror_bt: if r.bt.is_some() { rate(r.delta_bt) } else { f64::NAN },
            charged: self.index_of(RoastEvent::Charge).is_some(),
            dropped: self.index_of(RoastEvent::Drop).is_some(),
        }
    }

    pub fn len(&self) -> usize {
        self.engine.timex().len()
    }

    /// The engine's profile (curves, timeindex, phases, interval) plus title and dates.
    pub fn to_profile(&self) -> Profile {
        let mut p = self.engine.to_profile();
        let now = UtcNow::now();
        p.set("title", Value::Str(self.title.clone()));
        p.set("roastdate", Value::Str(now.qt_date()));
        p.set("roastisodate", Value::Str(format!("{:04}-{:02}-{:02}", now.year, now.month, now.day)));
        p.set("roasttime", Value::Str(format!("{:02}:{:02}:{:02}", now.hour, now.minute, now.second)));
        p.set("roastepoch", Value::Int(now.epoch));
        p.set("roasttzoffset", Value::Int(0));
        if p.get("weight").is_none() {
            p.set("weight", Value::List(vec![Value::Float(0.0), Value::Float(0.0), Value::Str("g".into())]));
        }
        if p.get("beans").is_none() {
            p.set("beans", Value::Str(String::new()));
        }
        if p.get("extratimex").is_none() {
            p.set("extratimex", Value::List(vec![]));
        }
        p
    }

    pub fn reset(&mut self) {
        self.engine = new_engine(self.unit, self.interval);
    }
}

struct UtcNow {
    epoch: i64,
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    /// 0 = Sunday.
    weekday: usize,
}

impl UtcNow {
    fn now() -> Self {
        let epoch = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        Self::from_epoch(epoch)
    }

    fn from_epoch(epoch: i64) -> Self {
        let days = epoch.div_euclid(86_400);
        let secs = epoch.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        UtcNow {
            epoch,
            year,
            month,
            day,
            hour: (secs / 3600) as u32,
            minute: ((secs % 3600) / 60) as u32,
            second: (secs % 60) as u32,
            weekday: (days + 4).rem_euclid(7) as usize,
        }
    }

    /// Qt's TextDate, as Artisan stores it: "Fri May 30 2025".
    fn qt_date(&self) -> String {
        const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        format!(
            "{} {} {} {}",
            DAYS[self.weekday],
            MONTHS[(self.month - 1) as usize],
            self.day,
            self.year
        )
    }
}

/// Civil (year, month, day) for a count of days since 1970-01-01 (H. Hinnant's algorithm).
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        let u = UtcNow::from_epoch(1_748_619_128);
        assert_eq!(u.qt_date(), "Fri May 30 2025");
        assert_eq!((u.hour, u.minute, u.second), (15, 32, 8));
    }

    #[test]
    fn order_rules() {
        let st = crate::default_analysis_settings();
        let mut r = Recorder::new("t".into(), TempUnit::Celsius);
        assert!(r.mark(EventKind::Drop).is_none());
        r.push(0.0, 200.0, 100.0, &st);
        r.push(0.5, 200.0, 100.0, &st);
        assert!(r.mark(EventKind::Drop).is_none(), "DROP needs CHARGE");
        assert!(r.mark(EventKind::Charge).is_some());
        assert!(r.mark(EventKind::DryEnd).is_none(), "must be after CHARGE");
        r.push(1.0, 200.0, 99.0, &st);
        assert!(r.mark(EventKind::DryEnd).is_some());
        assert!(r.mark(EventKind::Cool).is_none(), "COOL needs DROP");
        let moved = r.mark(EventKind::DryEnd).unwrap();
        assert_eq!(moved.index, 2, "re-marking moves to the latest sample");
        r.clear(EventKind::Charge);
        assert!(r.engine.timeindex().iter().enumerate().all(|(k, &i)| if k == 0 { i == -1 } else { i == 0 }));
    }
}

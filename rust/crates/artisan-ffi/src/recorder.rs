//! Live sample storage and event marks. Kept minimal so the live engine in
//! `artisan-recorder` can replace it later. RoR comes from `artisan-signal`.
use crate::analysis::{unit_values, window_samples};
use crate::profile::{from_core_event, to_core_event};
use crate::{AnalysisSettings, EventKind, LiveReadout, RoastEventMark, TempUnit};
use artisan_profile::{Profile, RoastEvent};
use artisan_pyliteral::Value;
use artisan_signal::poly_ror;
use std::time::{SystemTime, UNIX_EPOCH};

const NO_EVENT: Option<usize> = None;

pub(crate) struct Recorder {
    title: String,
    unit: TempUnit,
    timex: Vec<f64>,
    et: Vec<f64>,
    bt: Vec<f64>,
    /// Sample index of each event, indexed by `RoastEvent as usize`.
    events: [Option<usize>; 8],
}

impl Recorder {
    pub fn new(title: String, unit: TempUnit) -> Self {
        Recorder { title, unit, timex: vec![], et: vec![], bt: vec![], events: [NO_EVENT; 8] }
    }

    /// Appends a sample. Samples with a non-finite or non-increasing time are ignored.
    pub fn push(&mut self, t: f64, et: f64, bt: f64) {
        if !t.is_finite() || self.timex.last().is_some_and(|&last| t <= last) {
            return;
        }
        self.timex.push(t);
        self.et.push(et);
        self.bt.push(bt);
    }

    /// Marks `kind` at the latest sample, subject to the order rules:
    /// CHARGE sets a new roast and clears the other events; DRY END, FC, SC and DROP
    /// must come after CHARGE; COOL must come after DROP. Re-marking moves the event.
    pub fn mark(&mut self, kind: EventKind) -> Option<RoastEventMark> {
        let ev = to_core_event(kind);
        let last = self.timex.len().checked_sub(1)?;
        match ev {
            RoastEvent::Charge => {
                self.events = [NO_EVENT; 8];
                self.events[ev as usize] = Some(last);
            }
            RoastEvent::Cool => {
                if !self.events[RoastEvent::Drop as usize].is_some_and(|d| last > d) {
                    return None;
                }
                self.events[ev as usize] = Some(last);
            }
            _ => {
                if !self.events[RoastEvent::Charge as usize].is_some_and(|c| last > c) {
                    return None;
                }
                self.events[ev as usize] = Some(last);
            }
        }
        Some(self.mark_at(ev, last))
    }

    /// Removes an event. Clearing CHARGE clears every event; clearing DROP also clears COOL.
    pub fn clear(&mut self, kind: EventKind) {
        match to_core_event(kind) {
            RoastEvent::Charge => self.events = [NO_EVENT; 8],
            RoastEvent::Drop => {
                self.events[RoastEvent::Drop as usize] = NO_EVENT;
                self.events[RoastEvent::Cool as usize] = NO_EVENT;
            }
            ev => self.events[ev as usize] = NO_EVENT,
        }
    }

    /// Time origin: CHARGE if set, otherwise the first sample.
    fn origin(&self) -> Option<f64> {
        self.events[RoastEvent::Charge as usize]
            .map(|c| self.timex[c])
            .or_else(|| self.timex.first().copied())
    }

    fn mark_at(&self, ev: RoastEvent, i: usize) -> RoastEventMark {
        let origin = self.origin().unwrap_or(self.timex[i]);
        RoastEventMark {
            kind: from_core_event(ev),
            label: ev.label().to_string(),
            time_s: self.timex[i] - origin,
            et: crate::profile::clean_reading(self.et[i]),
            bt: crate::profile::clean_reading(self.bt[i]),
            index: i as u32,
        }
    }

    /// Latest readings in `settings.unit`, with RoR over `ror_window_s`.
    pub fn readout(&self, settings: &AnalysisSettings) -> LiveReadout {
        let Some(last) = self.timex.len().checked_sub(1) else {
            let n = f64::NAN;
            return LiveReadout { elapsed_s: n, et: n, bt: n, ror_et: n, ror_bt: n, charged: false, dropped: false };
        };
        let et = unit_values(&self.et, self.unit, settings.unit);
        let bt = unit_values(&self.bt, self.unit, settings.unit);
        let ds = window_samples(&self.timex, settings.ror_window_s);
        LiveReadout {
            elapsed_s: self.timex[last] - self.origin().unwrap_or(self.timex[last]),
            et: et[last],
            bt: bt[last],
            ror_et: ror_latest(&self.timex, &et, last, ds),
            ror_bt: ror_latest(&self.timex, &bt, last, ds),
            charged: self.events[RoastEvent::Charge as usize].is_some(),
            dropped: self.events[RoastEvent::Drop as usize].is_some(),
        }
    }

    pub fn len(&self) -> usize {
        self.timex.len()
    }

    /// Profile of everything recorded so far, in Artisan's keys. Missing readings
    /// are written as -1 so the file loads in Artisan.
    pub fn to_profile(&self) -> Profile {
        let mut p = Profile::default();
        let now = UtcNow::now();
        let missing = |v: &f64| Value::Float(if crate::profile::clean_reading(*v).is_nan() { -1.0 } else { *v });
        let floats = |v: &[f64]| Value::List(v.iter().map(missing).collect());
        p.set("title", Value::Str(self.title.clone()));
        p.set("mode", Value::Str(if self.unit == TempUnit::Fahrenheit { "F" } else { "C" }.to_string()));
        p.set("timex", Value::List(self.timex.iter().map(|t| Value::Float(*t)).collect()));
        p.set("temp1", floats(&self.et));
        p.set("temp2", floats(&self.bt));
        let timeindex = self
            .events
            .iter()
            .enumerate()
            .map(|(k, e)| Value::Int(e.map_or(if k == 0 { -1 } else { 0 }, |i| i as i64)))
            .collect();
        p.set("timeindex", Value::List(timeindex));
        p.set("roastdate", Value::Str(now.qt_date()));
        p.set("roastisodate", Value::Str(format!("{:04}-{:02}-{:02}", now.year, now.month, now.day)));
        p.set("roasttime", Value::Str(format!("{:02}:{:02}:{:02}", now.hour, now.minute, now.second)));
        p.set("roastepoch", Value::Int(now.epoch));
        p.set("roasttzoffset", Value::Int(0));
        p.set("weight", Value::List(vec![Value::Float(0.0), Value::Float(0.0), Value::Str("g".into())]));
        p.set("beans", Value::Str(String::new()));
        p.set("extratimex", Value::List(vec![]));
        p
    }

    pub fn reset(&mut self) {
        self.timex.clear();
        self.et.clear();
        self.bt.clear();
        self.events = [NO_EVENT; 8];
    }
}

/// RoR (°/min) at sample `last`, from a least-squares fit over `ds` samples.
/// NaN if the window holds a missing reading or there is no earlier sample.
fn ror_latest(time_s: &[f64], temp: &[f64], last: usize, ds: usize) -> f64 {
    if last == 0 {
        return f64::NAN;
    }
    let left = last.saturating_sub(ds);
    if temp[left..=last].iter().any(|v| !v.is_finite()) {
        return f64::NAN;
    }
    poly_ror(time_s, temp, ds, last)
}

/// Current UTC time, with no date library.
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
        let mut r = Recorder::new("t".into(), TempUnit::Celsius);
        assert!(r.mark(EventKind::Drop).is_none());
        r.push(0.0, 200.0, 100.0);
        assert!(r.mark(EventKind::Drop).is_none(), "DROP needs CHARGE");
        assert!(r.mark(EventKind::Charge).is_some());
        assert!(r.mark(EventKind::DryEnd).is_none(), "must be after CHARGE");
        r.push(1.0, 200.0, 99.0);
        assert!(r.mark(EventKind::DryEnd).is_some());
        assert!(r.mark(EventKind::Cool).is_none(), "COOL needs DROP");
        r.clear(EventKind::Charge);
        assert_eq!(r.events, [NO_EVENT; 8]);
    }
}

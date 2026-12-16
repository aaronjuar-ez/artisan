//! The Designer model: control points for BT and ET, the spline curves drawn through
//! them, and conversion of the designed curves into a normal profile.
//!
//! This ports the logic of `canvas.py` (designer section) and the point-list handling
//! of `designer.py`. Widgets, mouse hit-testing, the message line and bitblit caches
//! stay in the GUI.

use crate::bspline::Spline;
use crate::fitpack::{splrep, univariate_spline, FitError};
use crate::lists::{arange, py_get};
use artisan_profile::Profile;
use artisan_pyliteral::Value;
use artisan_units::{find_tp_index, string_from_seconds, timearray2index};

/// Sampling step of the drawn designer curves in seconds (`time_step_size` in canvas.py).
pub const TIME_STEP_SIZE: f64 = 2.0;
/// Default ET and BT spline degree.
pub const DEFAULT_SPLINE_DEGREE: usize = 3;
/// Number of landmarks in `timeindex`.
pub const NUM_LANDMARKS: usize = 8;

/// Landmark times of a new designer roast, indexed like `timeindex`
/// (CHARGE, DRY END, FCs, FCe, SCs, SCe, DROP, COOL), in seconds.
const DEFAULT_LANDMARK_TIMES: [f64; NUM_LANDMARKS] = [0.0, 240.0, 540.0, 660.0, 720.0, 750.0, 780.0, 1020.0];

/// SV command template. The Python source forgot the `f` prefix, so the braces are
/// written out literally. This is mirrored on purpose (see PORTING_NOTES.md).
const SV_COMMAND_TEMPLATE: &str = "SETSV::{self.temp1[self.timeindex[i+1]]:.1f}";

/// Errors from the designer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DesignerError {
    /// The profile has no CHARGE or no DROP.
    #[error("profile is missing CHARGE or DROP")]
    MissingLandmarks,
    /// Only `'C'` and `'F'` have default temperatures.
    #[error("unsupported temperature mode {0:?}")]
    UnsupportedMode(char),
    /// A spline fit failed (too few points, unordered times, ...).
    #[error("spline fit failed: {0}")]
    Fit(#[from] FitError),
    /// An index into `timex` is out of range (Python raises IndexError here).
    #[error("index {0} is out of range")]
    IndexOutOfRange(i64),
    /// There are no control points.
    #[error("the designer has no points")]
    Empty,
}

/// Spline and sampling options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesignerOptions {
    /// Requested ET spline degree (1 to 5).
    pub et_degree: usize,
    /// Requested BT spline degree (1 to 5).
    pub bt_degree: usize,
    /// Sampling step of the drawn curves in seconds.
    pub time_step: f64,
}

impl Default for DesignerOptions {
    fn default() -> Self {
        DesignerOptions {
            et_degree: DEFAULT_SPLINE_DEGREE,
            bt_degree: DEFAULT_SPLINE_DEGREE,
            time_step: TIME_STEP_SIZE,
        }
    }
}

/// A special event (one entry of the parallel `specialevents*` lists).
#[derive(Debug, Clone, PartialEq)]
pub struct SpecialEvent {
    /// Index into `timex`.
    pub index: i64,
    /// Event type code.
    pub event_type: i64,
    /// Description. Machine commands contain `::`.
    pub description: String,
    /// Event value.
    pub value: f64,
}

/// Playback events to create on conversion (`reproducedesigner` in Python).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reproduce {
    /// No playback events; existing events are kept.
    None,
    /// BT rate of change for each landmark segment. Replaces all events.
    BtRateOfChange,
    /// ET rate of change for each landmark segment. Replaces all events.
    EtRateOfChange,
    /// ET set-point commands (`SETSV`).
    SvCommands,
    /// PID ramp command (`SETRS`).
    RampCommands,
}

/// Curves sampled from the designer splines.
#[derive(Debug, Clone, PartialEq)]
pub struct Curves {
    /// Sample times in seconds.
    pub times: Vec<f64>,
    /// ET values at `times`.
    pub et: Vec<f64>,
    /// BT values at `times`.
    pub bt: Vec<f64>,
    /// ET rate of change in degrees per minute at `times`.
    pub et_ror: Vec<f64>,
    /// BT rate of change in degrees per minute at `times`.
    pub bt_ror: Vec<f64>,
}

/// The designed curves on a one-second grid, before they are written into a profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    /// Time values, one per second.
    pub timex: Vec<f64>,
    /// ET values.
    pub temp1: Vec<f64>,
    /// BT values.
    pub temp2: Vec<f64>,
    /// Landmark indices into `timex`.
    pub timeindex: [i64; NUM_LANDMARKS],
    /// Special event indices remapped onto `timex`.
    pub special_events: Vec<i64>,
}

/// Designer state: control points and landmarks.
///
/// `timex`, `temp1` and `temp2` always have the same length. `timeindex` holds indices
/// into them, `-1` for an unset CHARGE and `0` for any other unset landmark, as in
/// Artisan.
#[derive(Debug, Clone, PartialEq)]
pub struct Designer {
    /// Temperature unit, `'C'` or `'F'`, used in event text.
    pub mode: char,
    /// Control point times in seconds.
    pub timex: Vec<f64>,
    /// Control point ET values.
    pub temp1: Vec<f64>,
    /// Control point BT values.
    pub temp2: Vec<f64>,
    /// Landmark indices into the control points.
    pub timeindex: [i64; NUM_LANDMARKS],
    /// Spline and sampling options.
    pub options: DesignerOptions,
}

impl Designer {
    /// Starts a designer roast from the default points (`designerinit`).
    ///
    /// `include_sce` and `include_cool` say whether the SC END and COOL landmarks are
    /// enabled. Two intermediate points are added, one after CHARGE and one between DRY
    /// END and FCs.
    pub fn new_default(
        mode: char,
        include_sce: bool,
        include_cool: bool,
        options: DesignerOptions,
    ) -> Result<Self, DesignerError> {
        let (temp1_init, temp2_init, tp_et, tp_bt, mid_et, mid_bt): ([f64; 8], [f64; 8], f64, f64, f64, f64) =
            match mode {
                'C' => (
                    [230.0, 230.0, 230.0, 230.0, 225.0, 220.0, 215.0, 150.0],
                    [210.0, 150.0, 198.0, 207.0, 212.0, 213.0, 215.0, 150.0],
                    230.0,
                    110.0,
                    230.0,
                    174.0,
                ),
                'F' => (
                    [446.0, 446.0, 446.0, 446.0, 437.0, 428.0, 419.0, 302.0],
                    [410.0, 300.0, 388.0, 404.0, 413.0, 415.5, 419.0, 302.0],
                    446.0,
                    230.0,
                    446.0,
                    345.0,
                ),
                other => return Err(DesignerError::UnsupportedMode(other)),
            };
        // `timeindex` starts as after a reset: CHARGE unset (-1), the rest unset (0)
        let mut timeindex: [i64; NUM_LANDMARKS] = [-1, 0, 0, 0, 0, 0, 0, 0];
        let mut timex = Vec::new();
        let mut temp1 = Vec::new();
        let mut temp2 = Vec::new();
        let mut idx: i64 = 0;
        for i in 0..NUM_LANDMARKS {
            if (i != 5 || include_sce) && (i != 7 || include_cool) {
                timex.push(DEFAULT_LANDMARK_TIMES[i]);
                temp1.push(temp1_init[i]);
                temp2.push(temp2_init[i]);
                timeindex[i] = idx;
                idx += 1;
            }
        }
        timex.insert(1, 90.0);
        temp1.insert(1, tp_et);
        temp2.insert(1, tp_bt);
        timex.insert(3, 360.0);
        temp1.insert(3, mid_et);
        temp2.insert(3, mid_bt);
        for ti in timeindex.iter_mut() {
            if *ti >= 2 {
                *ti += 2;
            } else if *ti >= 1 {
                *ti += 1;
            }
        }
        Ok(Designer { mode, timex, temp1, temp2, timeindex, options })
    }

    /// Starts a designer roast from an existing profile (`initfromprofile`).
    ///
    /// With `num_nodes > 0` the ET and BT curves from CHARGE to DROP are fitted with
    /// `splrep` (`s = n/2`, degree `min(3, num_nodes - 1)`) and sampled at `num_nodes`
    /// evenly spaced times. If the fit is not possible, points are taken at evenly
    /// spaced indices instead, as in Python. With `num_nodes == 0` the landmarks and the
    /// lowest BT point are used.
    pub fn from_profile(profile: &Profile, num_nodes: usize, options: DesignerOptions) -> Result<Self, DesignerError> {
        let timeindex = profile.timeindex();
        if timeindex[0] == -1 || timeindex[6] == 0 {
            return Err(DesignerError::MissingLandmarks);
        }
        let base = Designer {
            mode: profile.mode(),
            timex: profile.timex(),
            temp1: profile.temp1(),
            temp2: profile.temp2(),
            timeindex,
            options,
        };
        if base.timex.is_empty() {
            return Err(DesignerError::Empty);
        }
        // Landmark times before any change. Python maps out-of-range indices
        // (including the unset -1) to 0.
        let hold: Vec<f64> = base
            .timeindex
            .iter()
            .map(|&idx| py_get(&base.timex, idx).filter(|_| idx >= 0).unwrap_or(0.0))
            .collect();

        if num_nodes > 0 {
            if let Some((ft, f1, f2)) = fit_spline_to_profile(&base, num_nodes) {
                let timeindex = time_index_update(&ft, &hold);
                return Ok(Designer { mode: base.mode, timex: ft, temp1: f1, temp2: f2, timeindex, options });
            }
        }

        // Landmark method: CHARGE, the landmarks and, if it is low enough, the lowest BT point.
        let lp = find_tp_index(&base.timeindex, &base.timex, &base.temp2);
        let mut lp_point: Option<(f64, f64)> = None;
        if !base.timeindex.contains(&(lp as i64)) {
            let lp_time = base.timex[lp];
            let lp_temp2 = base.temp2[lp];
            // only a turning point at least 20 degrees below the CHARGE BT is used
            let charge_bt = base.temp2[py_index(&base.temp2, base.timeindex[0])?];
            if charge_bt >= lp_temp2 + 20.0 {
                lp_point = Some((lp_time, lp_temp2));
            }
        }

        let charge = py_index(&base.timex, base.timeindex[0])?;
        let mut timex = vec![base.timex[charge]];
        let mut temp1 = vec![base.temp1[charge]];
        let mut temp2 = vec![base.temp2[charge]];
        for &idx in base.timeindex.iter().skip(1) {
            if idx != 0 {
                let i = py_index(&base.timex, idx)?;
                timex.push(base.timex[i]);
                temp1.push(base.temp1[i]);
                temp2.push(base.temp2[i]);
            }
        }
        let timeindex = time_index_update(&timex, &hold);
        let mut d = Designer { mode: base.mode, timex, temp1, temp2, timeindex, options };
        if let Some((x, y)) = lp_point {
            d.add_point(x, y);
        }
        Ok(d)
    }

    /// Degrees used for ET and BT after clamping to the number of points, as
    /// `redrawdesigner` does: a degree that is not below the point count is replaced by
    /// `min(5, max(1, points - 1))`.
    pub fn effective_degrees(&self) -> (usize, usize) {
        let n = self.timex.len();
        (clamp_degree(self.options.et_degree, n), clamp_degree(self.options.bt_degree, n))
    }

    /// Times at which the curves are sampled: `arange(first, last, time_step)`.
    pub fn sample_times(&self) -> Vec<f64> {
        match (self.timex.first(), self.timex.last()) {
            (Some(&first), Some(&last)) => arange(first, last, self.options.time_step),
            _ => Vec::new(),
        }
    }

    /// Fits ET and BT and samples them at [`Designer::sample_times`]. Rates of change are
    /// in degrees per minute.
    pub fn curves(&self) -> Result<Curves, DesignerError> {
        let (et_spl, bt_spl) = self.splines()?;
        let times = self.sample_times();
        Ok(Curves {
            et: et_spl.eval_many(&times),
            bt: bt_spl.eval_many(&times),
            et_ror: per_minute(&et_spl, &times),
            bt_ror: per_minute(&bt_spl, &times),
            times,
        })
    }

    /// Lowest BT on a one-second grid from the first to the last point, as `(bt, time)`
    /// (`findTPdes`). The first occurrence wins.
    pub fn bt_minimum(&self) -> Result<(f64, f64), DesignerError> {
        let (_, bt_spl) = self.splines()?;
        let (Some(&first), Some(&last)) = (self.timex.first(), self.timex.last()) else {
            return Err(DesignerError::Empty);
        };
        let grid = arange(first, last + 1.0, 1.0);
        let mut best: Option<(f64, f64)> = None;
        for (&t, v) in grid.iter().zip(bt_spl.eval_many(&grid)) {
            let better = match best {
                None => true,
                Some((b, _)) => v < b,
            };
            if better {
                best = Some((v, t));
            }
        }
        best.ok_or(DesignerError::Empty)
    }

    /// Adds a control point at `(x, y)` (`addpoint` without the dialog).
    ///
    /// A point after the last point is appended, and one before the first point is
    /// inserted at the front (the index of the CHARGE landmark moves with it). A point
    /// inside the range is inserted before the first later point. Each of these gets
    /// the ET or BT value nearer to `y`. Returns the index of the new point, or `None`
    /// if nothing was inserted.
    ///
    /// The Python code returns `0` for a point appended at the end and `len - 1` for one
    /// inserted at the front. This returns the actual index of the new point in both
    /// cases.
    pub fn add_point(&mut self, x: f64, y: f64) -> Option<usize> {
        let n = self.timex.len();
        if n == 0 {
            return None;
        }
        if x > self.timex[n - 1] {
            let d1 = (self.temp1[n - 1] - y).abs();
            let d2 = (self.temp2[n - 1] - y).abs();
            if d2 < d1 {
                self.temp2.push(y);
                self.temp1.push(self.temp1[n - 1]);
            } else {
                self.temp2.push(self.temp2[n - 1]);
                self.temp1.push(y);
            }
            self.timex.push(x);
            return Some(n);
        }
        if x < self.timex[0] {
            let d1 = (self.temp1[0] - y).abs();
            let d2 = (self.temp2[0] - y).abs();
            if d2 < d1 {
                self.temp2.insert(0, y);
                self.temp1.insert(0, self.temp1[0]);
            } else {
                self.temp2.insert(0, self.temp2[0]);
                self.temp1.insert(0, y);
            }
            self.timex.insert(0, x);
            if self.timeindex[0] != -1 {
                self.timeindex[0] += 1;
            }
            for ti in self.timeindex.iter_mut().skip(1) {
                if *ti != 0 {
                    *ti += 1;
                }
            }
            return Some(0);
        }
        let i = self.timex.iter().position(|&v| v > x)?;
        let d1 = (self.temp1[i] - y).abs();
        let d2 = (self.temp2[i] - y).abs();
        if (d2 < d1 || self.temp1[i] == -1.0) && self.temp2[i] != -1.0 {
            self.temp2.insert(i, y);
            self.temp1.insert(i, self.temp1[i]);
        } else if self.temp1[i] != -1.0 {
            self.temp2.insert(i, self.temp2[i]);
            self.temp1.insert(i, y);
        }
        if !(self.temp1[i] == -1.0 && self.temp2[i] == -1.0) {
            self.timex.insert(i, x);
            for ti in self.timeindex.iter_mut() {
                if *ti >= i as i64 {
                    *ti += 1;
                }
            }
        }
        Some(i)
    }

    /// Removes the control point nearest to `x` (`removepoint`).
    ///
    /// CHARGE and DROP are never removed. Any other landmark on the point is unset.
    /// Returns `true` if a point was removed.
    pub fn remove_point(&mut self, x: f64) -> bool {
        let n = self.timex.len();
        let Some(i) = self.timex.iter().position(|&v| v > x) else {
            return false;
        };
        // Python's timex[i - 1] wraps to the last element when i == 0.
        let prev = if i == 0 { n - 1 } else { i - 1 };
        let index: i64 = if (self.timex[i] - x).abs() < (self.timex[prev] - x).abs() {
            i as i64
        } else {
            i as i64 - 1
        };
        if let Some(pos) = self.timeindex.iter().position(|&ti| ti == index) {
            if pos == 0 || pos == 6 {
                return false;
            }
            self.timeindex[pos] = 0;
        }
        // Python pop(): a negative index counts from the end
        let Some(real) = py_index_opt(n, index) else {
            return false;
        };
        self.timex.remove(real);
        self.temp1.remove(real);
        self.temp2.remove(real);
        for ti in self.timeindex.iter_mut() {
            if *ti > index {
                *ti = (*ti - 1).max(0);
            }
        }
        true
    }

    /// Moves control point `index` to `(x, y)`, on the ET curve if `et` is set and on
    /// the BT curve otherwise (`on_motion`). If the point is then less than 10 s from a
    /// neighbour, the points are spread out with [`Designer::unrarefy`] and `true` is
    /// returned.
    pub fn move_point(&mut self, index: usize, x: f64, y: f64, et: bool) -> bool {
        if index >= self.timex.len() {
            return false;
        }
        self.timex[index] = x;
        if et {
            self.temp1[index] = y;
        } else {
            self.temp2[index] = y;
        }
        let n = self.timex.len();
        let left = index > 0 && (self.timex[index] - self.timex[index - 1]).abs() < 10.0;
        let right = index + 1 < n && (self.timex[index] - self.timex[index + 1]).abs() < 10.0;
        if left || right {
            self.unrarefy();
            return true;
        }
        false
    }

    /// Spreads out close neighbours (`unrarefy_designer`): a point less than 20 s after
    /// the previous one is moved to 20 s after it.
    pub fn unrarefy(&mut self) {
        for i in 0..self.timex.len().saturating_sub(1) {
            if (self.timex[i] - self.timex[i + 1]).abs() < 20.0 {
                self.timex[i + 1] = self.timex[i] + 20.0;
            }
        }
    }

    /// Samples the curves on a one-second grid from the first to the last point and
    /// remaps the landmarks and `special_events` onto it (`convert_designer`).
    pub fn convert(&self, special_events: &[i64]) -> Result<Converted, DesignerError> {
        let (et_spl, bt_spl) = self.splines()?;
        let (Some(&first), Some(&last)) = (self.timex.first(), self.timex.last()) else {
            return Err(DesignerError::Empty);
        };
        let timez = arange(first, last + 1.0, 1.0);
        let btvals = bt_spl.eval_many(&timez);
        let etvals = et_spl.eval_many(&timez);

        let mut remapped = Vec::with_capacity(special_events.len());
        for &ev in special_events {
            let old_time = py_get(&self.timex, ev).ok_or(DesignerError::IndexOutOfRange(ev))?;
            remapped.push(timez.iter().position(|&tp| tp > old_time).map_or(ev, |p| p as i64));
        }

        let mut maintimes = Vec::with_capacity(NUM_LANDMARKS);
        for &ti in &self.timeindex {
            maintimes.push(py_get(&self.timex, ti).ok_or(DesignerError::IndexOutOfRange(ti))?);
        }
        let timeindex = time_index_update(&timez, &maintimes);
        Ok(Converted { timex: timez, temp1: etvals, temp2: btvals, timeindex, special_events: remapped })
    }

    /// Converts the designer into a profile based on `base` (`convert_designer`).
    ///
    /// Sets `timex`, `temp1`, `temp2` and `timeindex`. The `specialevents*` lists are
    /// remapped, then replaced by the playback events for `reproduce` if that is not
    /// [`Reproduce::None`]. For each device listed in `extradevices`, the extra series
    /// are reset to `-1`. Other keys of `base` are kept.
    pub fn to_profile(&self, base: &Profile, reproduce: Reproduce) -> Result<Profile, DesignerError> {
        let existing = read_special_events(base);
        let indices: Vec<i64> = existing.iter().map(|e| e.index).collect();
        let converted = self.convert(&indices)?;
        let remapped: Vec<SpecialEvent> = existing
            .into_iter()
            .zip(converted.special_events.iter())
            .map(|(mut e, &i)| {
                e.index = i;
                e
            })
            .collect();

        let temp = Designer {
            mode: self.mode,
            timex: converted.timex.clone(),
            temp1: converted.temp1.clone(),
            temp2: converted.temp2.clone(),
            timeindex: converted.timeindex,
            options: self.options,
        };
        let events = if reproduce == Reproduce::None {
            remapped
        } else {
            temp.reproduce_events(reproduce, remapped)?
        };

        let mut profile = base.clone();
        profile.set("timex", float_list(&converted.timex));
        profile.set("temp1", float_list(&converted.temp1));
        profile.set("temp2", float_list(&converted.temp2));
        profile.set("timeindex", Value::List(converted.timeindex.iter().map(|&i| Value::Int(i)).collect()));
        if base.get("specialevents").is_some() || reproduce != Reproduce::None {
            write_special_events(&mut profile, &events);
        }
        if let Some(devices) = base.get("extradevices").and_then(Value::as_seq) {
            let n = devices.len();
            let num = converted.timex.len();
            let minus_ones = Value::List(vec![Value::Float(-1.0); num]);
            profile.set("extratimex", Value::List(vec![float_list(&converted.timex); n]));
            profile.set("extratemp1", Value::List(vec![minus_ones.clone(); n]));
            profile.set("extratemp2", Value::List(vec![minus_ones; n]));
        }
        Ok(profile)
    }

    /// Creates playback events from the landmarks (`designer_create_*`).
    ///
    /// `existing` are the events already present. The BT and ET rate events replace all
    /// of them. The ramp and SV commands first remove events whose description holds a
    /// `::` command, then add theirs.
    pub fn reproduce_events(&self, kind: Reproduce, existing: Vec<SpecialEvent>) -> Result<Vec<SpecialEvent>, DesignerError> {
        match kind {
            Reproduce::None => Ok(existing),
            Reproduce::BtRateOfChange => self.rate_events(&self.temp2, "BT"),
            Reproduce::EtRateOfChange => self.rate_events(&self.temp1, "ET"),
            Reproduce::SvCommands => {
                let mut events = clean_pid_commands(existing);
                let ti = self.timeindex;
                for (i, &idx) in ti.iter().enumerate().take(NUM_LANDMARKS - 1) {
                    if i > 0 && idx != 0 {
                        events.push(SpecialEvent {
                            index: idx,
                            event_type: 0,
                            description: SV_COMMAND_TEMPLATE.to_owned(),
                            value: 0.0,
                        });
                    }
                }
                Ok(events)
            }
            Reproduce::RampCommands => {
                let mut events = clean_pid_commands(existing);
                let ti = self.timeindex;
                let time = |i: usize| py_get(&self.timex, ti[i]).ok_or(DesignerError::IndexOutOfRange(ti[i]));
                let temp = |i: usize| py_get(&self.temp1, ti[i]).ok_or(DesignerError::IndexOutOfRange(ti[i]));
                let (t0, t1, t2, t6) = (time(0)?, time(1)?, time(2)?, time(6)?);
                let mins = |a: f64, b: f64| ((a - b).abs() / 60.0).trunc() as i64;
                let segments = [mins(t0, t1), mins(t1, t2), mins(t2, t6)];
                let temps = [temp(1)?, temp(2)?, temp(6)?];
                let mut command = String::new();
                for i in 0..3 {
                    command.push_str(&format!("SETRS::{:.1}::{}::0::", temps[i], segments[i]));
                }
                command.push_str(&format!("SETRS::{:.1}::0::0", temps[2]));
                events.push(SpecialEvent { index: 0, event_type: 0, description: command, value: 0.0 });
                Ok(events)
            }
        }
    }

    fn rate_events(&self, temps: &[f64], label: &str) -> Result<Vec<SpecialEvent>, DesignerError> {
        let ti = self.timeindex;
        let mut events = Vec::new();
        let mut last = 0usize;
        for i in 1..NUM_LANDMARKS {
            if ti[i] == 0 {
                continue;
            }
            let a = py_index(&self.timex, ti[last])?;
            let b = py_index(&self.timex, ti[i])?;
            let difftemp = py_get(temps, ti[i]).ok_or(DesignerError::IndexOutOfRange(ti[i]))?
                - py_get(temps, ti[last]).ok_or(DesignerError::IndexOutOfRange(ti[last]))?;
            let difftime = (self.timex[b] - self.timex[a]) / 60.0;
            if difftime != 0.0 {
                let description = format!(
                    "{label} {:.1} {}/min for {}",
                    difftemp / difftime,
                    self.mode,
                    string_from_seconds(self.timex[b] - self.timex[a], true)
                );
                events.push(SpecialEvent { index: ti[last], event_type: 0, description, value: 0.0 });
                last = i;
            }
        }
        Ok(events)
    }

    fn splines(&self) -> Result<(Spline, Spline), DesignerError> {
        let (ke, kb) = self.effective_degrees();
        let et = univariate_spline(&self.timex, &self.temp1, ke)?;
        let bt = univariate_spline(&self.timex, &self.temp2, kb)?;
        Ok((et, bt))
    }
}

/// Validates the order of the seven relative landmark times (`validatetimeorder` in
/// designer.py). `enabled[i]` says whether landmark `i` is in use; `enabled[0]` (CHARGE)
/// is ignored. Returns the index `i` of the first enabled landmark whose time is not
/// after the one before it.
pub fn landmark_order_violation(times: &[f64; 7], enabled: &[bool; 7]) -> Option<usize> {
    (0..6).find(|&i| times[i + 1] <= times[i] && enabled[i + 1])
}

/// Spline degree the config dialog keeps for a requested value and a point count
/// (`redrawcurviness`): the requested degree within 1 to 5 if there are more points than
/// the degree, otherwise `min(5, max(1, points - 1))`.
pub fn clamp_degree(requested: usize, points: usize) -> usize {
    if points as i64 - requested as i64 >= 1 {
        5.min(1.max(requested))
    } else {
        5.min(1.max(points.saturating_sub(1)))
    }
}

/// Fits ET and BT from CHARGE to DROP with `splrep` and samples them at `num_nodes` evenly
/// spaced times (`fit_spline_to_profile`). If a fit is not possible (degree below 1, too
/// few points, or an error), points are taken at evenly spaced indices of the segment
/// instead, as Python does. Returns `None` only for an empty profile.
fn fit_spline_to_profile(d: &Designer, num_nodes: usize) -> Option<(Vec<f64>, Vec<f64>, Vec<f64>)> {
    if d.timex.is_empty() || d.temp1.is_empty() || d.temp2.is_empty() {
        return None;
    }
    let mut start = d.timeindex[0];
    let mut end = d.timeindex[6];
    if start == -1 || end == 0 {
        start = 0;
        end = d.timex.len() as i64 - 1;
    }
    let start = start.max(0) as usize;
    let end = (end.max(0) as usize).min(d.timex.len() - 1);
    let time_data = d.timex.get(start..=end)?.to_vec();
    let temp1_data = d.temp1.get(start..=end)?.to_vec();
    let temp2_data = d.temp2.get(start..=end)?.to_vec();
    let s = time_data.len() as f64 * 0.5;
    let k = 3.min(num_nodes.checked_sub(1)?);
    let fitted = if k >= 1 && time_data.len() > k {
        match (splrep(&time_data, &temp1_data, k, s), splrep(&time_data, &temp2_data, k, s)) {
            (Ok(et), Ok(bt)) => {
                let times = linspace(time_data[0], *time_data.last()?, num_nodes);
                let f1 = et.eval_many(&times);
                let f2 = bt.eval_many(&times);
                Some((times, f1, f2))
            }
            _ => None,
        }
    } else {
        None
    };
    fitted.or_else(|| {
        let last = (time_data.len() - 1) as f64;
        let idx: Vec<usize> = linspace(0.0, last, num_nodes).into_iter().map(|v| v as usize).collect();
        Some((
            idx.iter().map(|&i| time_data[i]).collect(),
            idx.iter().map(|&i| temp1_data[i]).collect(),
            idx.iter().map(|&i| temp2_data[i]).collect(),
        ))
    })
}

/// Landmark indices for the given landmark times (`timeindexupdate`). A zero time means
/// unset (index 0), and a time with no match in `timex` also gives 0.
fn time_index_update(timex: &[f64], times: &[f64]) -> [i64; NUM_LANDMARKS] {
    let mut out = [0i64; NUM_LANDMARKS];
    for (i, &tms) in times.iter().enumerate().take(NUM_LANDMARKS) {
        if tms != 0.0 {
            out[i] = timearray2index(timex, tms, true).map_or(0, |v| v as i64);
        }
    }
    out
}

/// Python `values[index]` as a `usize` position.
fn py_index<T>(values: &[T], index: i64) -> Result<usize, DesignerError> {
    py_index_opt(values.len(), index).ok_or(DesignerError::IndexOutOfRange(index))
}

fn py_index_opt(len: usize, index: i64) -> Option<usize> {
    let n = len as i64;
    let real = if index < 0 { index + n } else { index };
    (0..n).contains(&real).then_some(real as usize)
}

fn clean_pid_commands(events: Vec<SpecialEvent>) -> Vec<SpecialEvent> {
    events.into_iter().filter(|e| !e.description.contains("::")).collect()
}

fn per_minute(spl: &Spline, times: &[f64]) -> Vec<f64> {
    spl.derivative().eval_many(times).into_iter().map(|v| v * 60.0).collect()
}

fn float_list(values: &[f64]) -> Value {
    Value::List(values.iter().map(|&v| Value::Float(v)).collect())
}

fn read_special_events(profile: &Profile) -> Vec<SpecialEvent> {
    let indices = profile.get("specialevents").and_then(Value::as_i64_vec).unwrap_or_default();
    let types = profile.get("specialeventstype").and_then(Value::as_i64_vec).unwrap_or_default();
    let values = profile.get("specialeventsvalue").and_then(Value::as_f64_vec).unwrap_or_default();
    let strings = profile.get("specialeventsStrings").and_then(Value::as_str_vec).unwrap_or_default();
    indices
        .into_iter()
        .enumerate()
        .map(|(i, index)| SpecialEvent {
            index,
            event_type: types.get(i).copied().unwrap_or(0),
            description: strings.get(i).cloned().unwrap_or_default(),
            value: values.get(i).copied().unwrap_or(0.0),
        })
        .collect()
}

fn write_special_events(profile: &mut Profile, events: &[SpecialEvent]) {
    profile.set("specialevents", Value::List(events.iter().map(|e| Value::Int(e.index)).collect()));
    profile.set("specialeventstype", Value::List(events.iter().map(|e| Value::Int(e.event_type)).collect()));
    profile.set(
        "specialeventsStrings",
        Value::List(events.iter().map(|e| Value::Str(e.description.clone())).collect()),
    );
    profile.set("specialeventsvalue", Value::List(events.iter().map(|e| Value::Float(e.value)).collect()));
}

/// numpy `linspace(start, stop, num)` with the endpoint included.
fn linspace(start: f64, stop: f64, num: usize) -> Vec<f64> {
    match num {
        0 => Vec::new(),
        1 => vec![start],
        _ => {
            let step = (stop - start) / (num - 1) as f64;
            let mut y: Vec<f64> = (0..num).map(|i| i as f64 * step + start).collect();
            y[num - 1] = stop;
            y
        }
    }
}

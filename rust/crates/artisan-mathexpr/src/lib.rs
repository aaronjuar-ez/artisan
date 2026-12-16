//! Safe evaluator for Artisan's symbolic math expressions.
//!
//! Artisan evaluates user formulas (virtual devices, symbolic ET/BT/RoR
//! adjustments, alarms, event actions) with Python's eval() over a restricted
//! namespace. This crate reproduces that behavior without executing any code:
//!
//! * [`Expr::parse`] rewrites the series references (`Y1[-2]`, `Y1{CHARGE}`,
//!   `R2[+5]`, `t[-3]`, `B1[+1]`, `E2`, `P1`, `F1`, `T1`) exactly like the
//!   Python preprocessor and parses the result with a Python-subset parser.
//!   It is done once per formula.
//! * [`Expr::eval`] binds the namespace from a [`Context`] and evaluates the
//!   parsed tree. Any Python-level error yields `-1.0`, as in Artisan.

mod parse;
mod scan;
mod value;

use std::collections::HashMap;

use parse::{Node, PH_END, PH_START};
pub use parse::ParseError;
use scan::{Piece, ScanOp, Src};
use value::{arith, call, compare, negate, positive, round_half_even, Cmp, Fail, Func, R, V};

/// Maximum number of characters of the rewritten formula handed to eval()
/// (Artisan's eval_limit).
const EVAL_LIMIT: usize = 300;

/// Option-typed reading (None is a missing sample in Artisan).
pub type Reading = Option<f64>;

/// Sample arrays of the active curve (timex, temp and delta arrays), i.e. the
/// arrays Artisan passes as sample_* (self.timex or self.on_timex).
#[derive(Debug, Clone, Default)]
pub struct Samples {
    pub timex: Vec<f64>,
    pub temp1: Vec<Reading>,
    pub temp2: Vec<Reading>,
    pub delta1: Vec<Reading>,
    pub delta2: Vec<Reading>,
    /// Time arrays of the extra devices (one per device).
    pub extratimex: Vec<Vec<f64>>,
    pub extratemp1: Vec<Vec<Reading>>,
    pub extratemp2: Vec<Vec<Reading>>,
}

/// Realtime (sampling) variables, used when a formula is evaluated with a
/// realtime name (Artisan's eval_math_expression_RT).
#[derive(Debug, Clone, Default)]
pub struct RealTime {
    /// RTsname: the name the realtime value is bound to, e.g. "Y1" or "R2".
    pub name: String,
    /// RTsval: the realtime value bound to `name` and to `x`.
    pub value: Option<f64>,
    /// RTtemp1 / RTtemp2 (ET, BT).
    pub temp1: f64,
    pub temp2: f64,
    /// rateofchange1 / rateofchange2 (ET RoR, BT RoR).
    pub ror1: f64,
    pub ror2: f64,
    /// RTextratemp1 / RTextratemp2: per extra device.
    pub extra_temp1: Vec<f64>,
    pub extra_temp2: Vec<f64>,
}

/// Everything a formula can refer to. Fill what the canvas has; defaults
/// correspond to an empty profile.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// Time argument `t` (seconds).
    pub t: f64,
    /// t_offset (subtracted from `t` and from time-shifted `t[..]`).
    pub t_offset: f64,
    /// Foreground time array used to map `t` to an index (self.timex).
    pub timex: Vec<f64>,
    /// Active sample arrays.
    pub sample: Samples,
    /// Realtime variables, if any.
    pub realtime: Option<RealTime>,
    /// CHARGE, DRY, FCs, FCe, SCs, SCe, DROP, COOL indices (self.timeindex).
    pub timeindex: [i64; 8],
    /// Same for the background profile (self.timeindexB).
    pub timeindex_b: [i64; 8],
    /// self.background: background events are exposed as bCHARGE, ...
    pub background: bool,
    /// self.backgroundprofile is not None.
    pub background_profile: bool,
    /// Background time (self.timeB) and absolute background time (self.abs_timeB).
    pub time_b: Vec<f64>,
    pub abs_time_b: Vec<f64>,
    /// Background readings: ET (temp1B), BT (temp2B), delta1B, delta2B.
    pub temp1_b: Vec<Reading>,
    pub temp2_b: Vec<Reading>,
    pub delta1_b: Vec<Reading>,
    pub delta2_b: Vec<Reading>,
    /// Special events: type, time index and value (specialeventstype, ...).
    pub special_events: Vec<i64>,
    pub special_events_type: Vec<i64>,
    pub special_events_value: Vec<f64>,
    /// Plotter stack (last 10 results, oldest first) for `F1..F9`.
    pub plotter_stack: Vec<f64>,
    /// Plotter equation results for `P1..P9`.
    pub plotter_results: Vec<Vec<f64>>,
    /// Channel tare values for `T1..` (aw.channel_tare_values).
    pub channel_tare: Vec<f64>,
    /// Plot limits used for `k` and `o`.
    pub ylimit: f64,
    pub ylimit_min: f64,
    pub zlimit: f64,
    pub zlimit_min: f64,
    /// Ambient values (aTMP, aHUM, aPRE).
    pub ambient_temp: Option<f64>,
    pub ambient_humidity: Option<f64>,
    pub ambient_pressure: Option<f64>,
    /// Area-under-curve values (AUCvalue, AUCbase, AUCtarget).
    pub auc_value: f64,
    pub auc_base_flag: bool,
    pub auc_begin: i64,
    pub tp_alarm_index: i64,
    pub auc_base: f64,
    pub auc_target_flag: bool,
    pub auc_background: f64,
    pub auc_target: f64,
    /// Phase temperatures (phases[1], phases[2]) and the auto-DRY flag.
    pub phases: [i64; 4],
    pub auto_dry: bool,
    /// WEIGHTin in grams, MOISTUREin, and whether the mode is Celsius (TEMPunit).
    pub weight_in_grams: Option<f64>,
    pub moisture: Option<f64>,
    pub mode_celsius: bool,
    /// Number of configured extra devices (len(self.extradevices)).
    pub extradevices: usize,
}

/// A parsed formula. Parse once, evaluate many times.
#[derive(Debug, Clone)]
pub struct Expr {
    source: String,
    has_b: bool,
    ops: Vec<ScanOp>,
    yvals: Vec<String>,
    /// Rewritten formula, stripped of surrounding whitespace.
    pieces: Vec<Piece>,
    /// Parsed form of the first EVAL_LIMIT characters of `pieces`.
    ast: Node,
}

impl Expr {
    /// Parses a formula. Returns an error for empty text, syntax errors and
    /// constructs outside the supported subset. Artisan returns -1 for all of
    /// these, so callers can map an `Err` to `-1.0`.
    pub fn parse(source: &str) -> Result<Expr, ParseError> {
        if source.is_empty() {
            return Err(ParseError::Empty);
        }
        if source.contains(PH_START) || source.contains(PH_END) {
            return Err(ParseError::Syntax("control character".into()));
        }
        let scanned = scan::scan(source)?;
        let mut pieces = scanned.pieces;
        // strip() on the rewritten text: only literal characters can be whitespace
        while matches!(pieces.first(), Some(Piece::Lit(c)) if c.is_whitespace()) {
            pieces.remove(0);
        }
        while matches!(pieces.last(), Some(Piece::Lit(c)) if c.is_whitespace()) {
            pieces.pop();
        }
        // the parsed text is the first EVAL_LIMIT characters
        let mut trunc = String::new();
        let mut count = 0usize;
        for p in &pieces {
            if count >= EVAL_LIMIT {
                break;
            }
            match p {
                Piece::Lit(c) => {
                    trunc.push(*c);
                    count += 1;
                }
                Piece::Ts(op) => {
                    let len = match &scanned.ops[*op] {
                        ScanOp::Ts { names, .. } => names[0].chars().count(),
                        ScanOp::Set { .. } => 0,
                    };
                    if count + len > EVAL_LIMIT {
                        return Err(ParseError::Unsupported("series name crosses the 300 character limit".into()));
                    }
                    trunc.push(PH_START);
                    trunc.push_str(&op.to_string());
                    trunc.push(PH_END);
                    count += len;
                }
            }
        }
        let ast = parse::parse_expr(&trunc)?;
        Ok(Expr {
            source: source.to_string(),
            has_b: source.contains('B'),
            ops: scanned.ops,
            yvals: scanned.yvals,
            pieces,
            ast,
        })
    }

    /// The original formula text.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Evaluates the formula. Returns -1.0 wherever Artisan's eval_math_expression
    /// would return -1 (errors, unknown names, out-of-range indices, propagated -1 values).
    pub fn eval(&self, ctx: &Context) -> f64 {
        self.try_eval(ctx).unwrap_or(-1.0)
    }

    fn try_eval(&self, ctx: &Context) -> R<f64> {
        let mut it = Interp::new(ctx, self.has_b);
        it.pre_scan()?;
        it.run_ops(&self.ops)?;
        it.post_scan(&self.yvals, &self.ops)?;

        // Full rewritten text, stripped, for the -1 propagation rule.
        let mut me = String::new();
        for p in &self.pieces {
            match p {
                Piece::Lit(c) => me.push(*c),
                Piece::Ts(op) => me.push_str(it.op_name(*op)?),
            }
        }
        let paren = me.starts_with('(') && me.ends_with(')');
        if !paren {
            let skip: &[&str] = if me.contains("max") { &["Y1", "x", "t", "b"] } else { &["Y1", "t", "b"] };
            let main = ["CHARGE", "DRY", "FCs", "FCe", "SCs", "SCe", "DROP", "COOL"];
            let propagate = it.dict.iter().any(|(k, v)| {
                v.is_minus_one() && !main.contains(&k.as_str()) && !skip.contains(&k.as_str()) && me.contains(k.as_str())
            });
            if propagate {
                return Err(Fail);
            }
        }
        let v = it.eval_node(&self.ast)?;
        v.to_f64()
    }
}

fn events_internal_to_external(v: f64) -> i64 {
    if (-1.0..=1.0).contains(&v) {
        0
    } else if v < -1.0 {
        -(round_half_even(v.abs() * 10.0) as i64 - 10)
    } else {
        round_half_even(v * 10.0) as i64 - 10
    }
}

/// bisect_right based nearest index, as Artisan's timearray2index.
fn timearray2index(arr: &[f64], time: f64) -> i64 {
    let i = arr.partition_point(|&x| x <= time);
    if i != 0 {
        if i > 0 && (i == arr.len() || (time - arr[i]).abs() > (time - arr[i - 1]).abs()) {
            return i as i64 - 1;
        }
        return i as i64;
    }
    -1
}

fn rd_value(r: Reading) -> V {
    match r {
        Some(x) => V::Float(x),
        None => V::None,
    }
}

/// Artisan's shiftValueEvalsign over a list of readings.
fn shift_core(len: usize, get: impl Fn(usize) -> V, index: i64, minus: bool, shiftval: i64) -> V {
    let mut shifted = if minus { index - shiftval } else { index + shiftval };
    if len > 0 {
        if shifted >= len as i64 {
            shifted = len as i64 - 1;
        }
        if shifted < 0 {
            return V::Int(-1);
        }
        return get(shifted as usize);
    }
    V::Int(-1)
}

/// Artisan's shiftValueEvalsignBackground: index is interpreted w.r.t. the foreground time.
fn shift_bg_core(timex: &[f64], timeb: &[f64], rlen: usize, get: impl Fn(usize) -> V, index: i64, minus: bool, shiftval: i64) -> V {
    if timex.is_empty() || timeb.is_empty() {
        return V::Int(-1);
    }
    let tlen = timex.len() as i64;
    let shifted = if minus { index - shiftval } else { index + shiftval };
    if shifted < 0 {
        return V::Int(-1);
    }
    let tx = if shifted >= tlen {
        if tlen > 2 {
            let last = timex[timex.len() - 1];
            last + ((1 + shifted - tlen) as f64) * (last - timex[timex.len() - 2])
        } else {
            timex[timex.len() - 1]
        }
    } else {
        timex[shifted as usize]
    };
    if timeb[0] <= tx && tx <= timeb[timeb.len() - 1] {
        let idx = timearray2index(timeb, tx);
        if -1 < idx && idx < rlen as i64 {
            return get(idx as usize);
        }
    }
    V::Int(-1)
}

const MAIN_EVENTS: [&str; 8] = ["CHARGE", "DRY", "FCs", "FCe", "SCs", "SCe", "DROP", "COOL"];

struct Interp<'a> {
    c: &'a Context,
    dict: HashMap<String, V>,
    index: i64,
    /// time argument as passed by the caller (used for index lookups)
    t_raw: f64,
    has_b: bool,
    /// realtime name is set and non-empty
    rt: bool,
    /// realtime name is set (even if empty)
    rt_some: bool,
    t: f64,
    bindex: Option<i64>,
    /// resolved identifier of each rewritten series op
    op_names: Vec<Option<String>>,
    /// values of rewritten series ops (inserted after the scan)
    op_values: Vec<Option<V>>,
}

impl<'a> Interp<'a> {
    fn new(c: &'a Context, has_b: bool) -> Self {
        Interp {
            c,
            dict: HashMap::new(),
            index: 0,
            t_raw: c.t,
            has_b,
            rt: false,
            rt_some: false,
            t: c.t - c.t_offset,
            bindex: None,
            op_names: Vec::new(),
            op_values: Vec::new(),
        }
    }

    fn op_name(&self, op: usize) -> R<&str> {
        self.op_names.get(op).and_then(|n| n.as_deref()).ok_or(Fail)
    }

    /// The part of eval_math_expression that runs before the rewriting pass.
    fn pre_scan(&mut self) -> R<()> {
        let c = self.c;
        for (name, f) in [
            ("min", Func::Min),
            ("max", Func::Max),
            ("sin", Func::Sin),
            ("cos", Func::Cos),
            ("tan", Func::Tan),
            ("pow", Func::Pow),
            ("exp", Func::Exp),
            ("abs", Func::Abs),
            ("acos", Func::Acos),
            ("asin", Func::Asin),
            ("atan", Func::Atan),
            ("log", Func::Log),
            ("radians", Func::Radians),
            ("sqrt", Func::Sqrt),
            ("degrees", Func::Degrees),
            ("bit", Func::Bit),
        ] {
            self.dict.insert(name.into(), V::Func(f));
        }
        self.dict.insert("pi".into(), V::Float(std::f64::consts::PI));
        self.dict.insert("e".into(), V::Float(std::f64::consts::E));

        let rt = c.realtime.as_ref().filter(|r| !r.name.is_empty());
        self.rt = rt.is_some();
        self.rt_some = c.realtime.is_some();
        if let Some(r) = &c.realtime {
            if self.rt {
                self.dict.insert("Y1".into(), V::Float(r.temp1));
                self.dict.insert("Y2".into(), V::Float(r.temp2));
                self.dict.insert("R1".into(), V::Float(r.ror1));
                self.dict.insert("R2".into(), V::Float(r.ror2));
                for d in 0..r.extra_temp1.len() {
                    let t2 = *r.extra_temp2.get(d).ok_or(Fail)?;
                    self.dict.insert(format!("Y{}", d * 2 + 3), V::Float(r.extra_temp1[d]));
                    self.dict.insert(format!("Y{}", d * 2 + 4), V::Float(t2));
                }
                if !self.dict.contains_key(&r.name) {
                    if let Some(v) = r.value {
                        self.dict.insert(r.name.clone(), V::Float(v));
                    }
                }
            }
        }

        let sample_timex = &c.sample.timex;
        self.index = if self.rt {
            if !sample_timex.is_empty() { sample_timex.len() as i64 - 1 } else { 0 }
        } else if !sample_timex.is_empty() {
            timearray2index(&c.timex, self.t_raw)
        } else {
            0
        };
        self.bindex = if c.background_profile && self.has_b {
            Some(timearray2index(&c.time_b, self.t_raw))
        } else {
            None
        };

        for (i, name) in MAIN_EVENTS.iter().enumerate() {
            let ti = c.timeindex[i];
            let v = if (i == 0 && ti > -1) || ti > 0 { ti } else { -1 };
            self.dict.insert((*name).into(), V::Int(v));
        }
        if c.background {
            for (i, name) in MAIN_EVENTS.iter().enumerate() {
                let ti = c.timeindex_b[i];
                let v = if (i == 0 && ti > -1) || ti > 0 { ti } else { -1 };
                self.dict.insert(format!("b{name}"), V::Int(v));
            }
        }

        // time in seconds after each event; 0 before the event
        let len = sample_timex.len();
        for (i, name) in MAIN_EVENTS.iter().enumerate() {
            let ti = c.timeindex[i];
            let cond = (len > 0 && i == 0 && ti > -1) || (ti > 0 && len as i64 > ti);
            let v = if cond {
                if ti as usize >= len || ti < 0 {
                    break;
                }
                V::Float(sample_timex[len - 1] - sample_timex[ti as usize])
            } else {
                V::Int(0)
            };
            self.dict.insert(format!("d{name}"), v);
        }

        for (k, v) in [("aTMP", c.ambient_temp), ("aHUM", c.ambient_humidity), ("aPRE", c.ambient_pressure)] {
            if let Some(x) = v {
                self.dict.insert(k.into(), V::Float(x));
            }
        }

        self.predictions();
        self.auc();
        if let Some(w) = c.weight_in_grams {
            self.dict.insert("WEIGHTin".into(), V::Int(round_half_even(w) as i64));
            if let Some(m) = c.moisture {
                self.dict.insert("MOISTUREin".into(), V::Float(m));
            }
            self.dict.insert("TEMPunit".into(), V::Int(if c.mode_celsius { 0 } else { 1 }));
        }
        Ok(())
    }

    /// pDRY / pFCs: predicted minutes to DRY and FCs.
    fn predictions(&mut self) {
        let c = self.c;
        let d2 = &c.sample.delta2;
        let t2 = &c.sample.temp2;
        for v in ["pDRY", "pFCs"] {
            let last_delta = d2.last().copied().flatten();
            let ok = !d2.is_empty() && last_delta.is_some_and(|d| d != 0.0 && d > 0.0);
            if !ok {
                self.dict.insert(v.into(), V::Int(-1));
                continue;
            }
            self.dict.insert(v.into(), V::Int(0));
            let (target, cur) = if v == "pDRY" {
                let target = if c.background_profile && c.timeindex_b[1] != 0 && !c.auto_dry {
                    c.temp2_b.get(c.timeindex_b[1] as usize).copied().flatten()
                } else {
                    Some(c.phases[1] as f64)
                };
                (target, t2.last().copied().flatten())
            } else {
                let target = if c.background_profile && c.timeindex_b[2] != 0 {
                    c.temp2_b.get(c.timeindex_b[2] as usize).copied().flatten()
                } else {
                    Some(c.phases[2] as f64)
                };
                (target, t2.last().copied().flatten())
            };
            let (Some(target), Some(cur_t), Some(dl)) = (target, cur, last_delta) else {
                break;
            };
            if target > cur_t {
                self.dict.insert(v.into(), V::Float((target - cur_t) / (dl / 60.0)));
            }
        }
    }

    /// AUCvalue, AUCbase and AUCtarget.
    fn auc(&mut self) {
        let c = self.c;
        self.dict.insert("AUCvalue".into(), V::Float(c.auc_value));
        if c.auc_base_flag {
            let ti = c.timeindex;
            let idx = if c.auc_begin == 0 && ti[0] > -1 {
                ti[0]
            } else if c.auc_begin == 1 && c.tp_alarm_index != 0 {
                c.tp_alarm_index
            } else if c.auc_begin == 2 && ti[1] > 0 {
                ti[1]
            } else if c.auc_begin == 3 && ti[2] > 0 {
                ti[2]
            } else {
                -1
            };
            if idx > -1 {
                // an out-of-range index aborts the AUC block (AUCtarget stays unset)
                let Some(reading) = c.sample.temp2.get(idx as usize).copied() else {
                    return;
                };
                self.dict.insert("AUCbase".into(), rd_value(reading));
            } else {
                self.dict.insert("AUCbase".into(), V::None);
            }
        } else {
            self.dict.insert("AUCbase".into(), V::Float(c.auc_base));
        }
        self.auc_target();
    }

    fn auc_target(&mut self) {
        let c = self.c;
        let v = if c.auc_target_flag && c.background_profile && c.auc_background > 0.0 {
            c.auc_background
        } else {
            c.auc_target
        };
        self.dict.insert("AUCtarget".into(), V::Float(v));
    }

    fn run_ops(&mut self, ops: &[ScanOp]) -> R<()> {
        self.op_names = vec![None; ops.len()];
        self.op_values = vec![None; ops.len()];
        for (id, op) in ops.iter().enumerate() {
            match op {
                ScanOp::Set { key, src, if_absent, skip } => {
                    if *if_absent && self.dict.contains_key(key) {
                        continue;
                    }
                    match self.src_value(src) {
                        Ok(v) => {
                            self.dict.insert(key.clone(), v);
                        }
                        Err(e) => {
                            if !*skip {
                                return Err(e);
                            }
                        }
                    }
                }
                ScanOp::Ts { names, src } => {
                    let v = self.src_value(src)?;
                    let name = if self.c.time_b.is_empty() { names[1].clone() } else { names[0].clone() };
                    self.op_names[id] = Some(name);
                    self.op_values[id] = Some(v);
                }
            }
        }
        Ok(())
    }

    /// Y-values and the rewritten series identifiers (inserted after the scan).
    fn post_scan(&mut self, yvals: &[String], ops: &[ScanOp]) -> R<()> {
        let c = self.c;
        let block = self.ys_block();
        if let Ok(ys) = block {
            for yv in yvals {
                let idx: i64 = yv.parse::<i64>().map_err(|_| Fail)? - 1;
                if ys.len() as i64 > idx && idx > -1 {
                    self.dict.entry(format!("Y{yv}")).or_insert(rd_value_v(ys[idx as usize]));
                }
            }
            self.insert_ts(ops);
        }
        if !c.time_b.is_empty() {
            self.insert_ts(ops);
        }
        Ok(())
    }

    fn insert_ts(&mut self, ops: &[ScanOp]) {
        for (id, op) in ops.iter().enumerate() {
            if let (ScanOp::Ts { .. }, Some(name), Some(v)) = (op, &self.op_names[id], self.op_values[id]) {
                if !self.dict.contains_key(name) {
                    self.dict.insert(name.clone(), v);
                }
            }
        }
    }

    fn ys_block(&self) -> R<Vec<Option<f64>>> {
        let c = self.c;
        let s = &c.sample;
        if s.timex.is_empty() {
            return Ok(Vec::new());
        }
        let last = |v: &[Reading]| -> R<Reading> { Ok(v[V::Int(-1).as_index(v.len())?]) };
        let at = |v: &[Reading], i: i64| -> R<Reading> { Ok(v[V::Int(i).as_index(v.len())?]) };
        let mut ys: Vec<Reading> = Vec::new();
        if self.rt {
            ys.push(last(&s.temp1)?);
            ys.push(last(&s.temp2)?);
        } else {
            ys.push(at(&s.temp1, self.index)?);
            ys.push(at(&s.temp2, self.index)?);
        }
        if !s.extratimex.is_empty() {
            for i in 0..c.extradevices {
                let et = s.extratimex.get(i).ok_or(Fail)?;
                if !et.is_empty() {
                    let (t1, t2) = (s.extratemp1.get(i).ok_or(Fail)?, s.extratemp2.get(i).ok_or(Fail)?);
                    if self.rt {
                        ys.push(last(t1)?);
                        ys.push(last(t2)?);
                    } else {
                        ys.push(at(t1, self.index)?);
                        ys.push(at(t2, self.index)?);
                    }
                }
            }
        }
        Ok(ys)
    }

    fn y_readings(&self, nint: i64) -> R<&'a [Reading]> {
        let s = &self.c.sample;
        if nint == 1 {
            return Ok(&s.temp1);
        }
        if nint == 2 {
            return Ok(&s.temp2);
        }
        let ed = (nint - 1).div_euclid(2) - 1;
        let list = if nint % 2 != 0 { &s.extratemp1 } else { &s.extratemp2 };
        let j = V::Int(ed).as_index(list.len())?;
        Ok(&list[j])
    }

    /// Absolute index from a bracket body, if Artisan would use it (no error and > -1).
    fn abs_index(&self, body: &Option<Node>, len: usize) -> Option<usize> {
        let node = body.as_ref()?;
        let v = self.eval_node_ref(node).ok()?;
        if !compare(Cmp::Gt, v, V::Int(-1)).ok()? {
            return None;
        }
        v.as_index(len).ok()
    }

    fn src_value(&self, src: &Src) -> R<V> {
        let c = self.c;
        let s = &c.sample;
        Ok(match src {
            Src::X => c.realtime.as_ref().and_then(|r| r.value).map(V::Float).unwrap_or(V::Int(-1)),
            Src::K => {
                let den = c.zlimit - c.zlimit_min;
                if den == 0.0 { V::Int(1) } else { V::Float((c.ylimit - c.ylimit_min) / den) }
            }
            Src::O => {
                let den = c.zlimit - c.zlimit_min;
                if den == 0.0 {
                    V::Int(0)
                } else {
                    V::Float(c.ylimit_min - (c.zlimit_min * (c.ylimit - c.ylimit_min) / den))
                }
            }
            Src::Const(v) => *v,
            Src::E(n) => {
                if c.special_events_type.contains(n) && *n < 4 {
                    let types = &c.special_events_type;
                    let mut found = 0usize;
                    for iii in (0..types.len()).rev() {
                        let ev = *c.special_events.get(iii).ok_or(Fail)?;
                        if types[iii] == *n && self.index >= ev {
                            found = iii;
                            break;
                        }
                    }
                    let v = *c.special_events_value.get(found).ok_or(Fail)?;
                    V::Int(events_internal_to_external(v))
                } else {
                    V::Int(0)
                }
            }
            Src::F(n) => {
                let l = c.plotter_stack.len();
                let pos = if *n == 0 {
                    0
                } else if *n <= l {
                    l - n
                } else {
                    return Err(Fail);
                };
                V::Float(c.plotter_stack[pos])
            }
            Src::Tare(n) => V::Float(c.channel_tare.get(*n).copied().unwrap_or(0.0)),
            Src::PPlain(nint) => {
                let j = V::Int(nint - 1).as_index(c.plotter_results.len())?;
                let list = &c.plotter_results[j];
                if self.index < list.len() as i64 {
                    // Python indexing: a negative index counts from the end
                    V::Float(list[V::Int(self.index).as_index(list.len())?])
                } else {
                    V::Int(-1000)
                }
            }
            Src::TPlain => V::Float(self.t),
            Src::TShift { bg, minus, n } => {
                // canvas.py binds time-shifted names (Y/R/t/b with [+-k]) only when
                // `len(sample_timex) > 0`; before the first sample they are unbound -> -1.
                if s.timex.is_empty() {
                    return Err(Fail);
                }
                let timex = if *bg { &c.abs_time_b } else { &s.timex };
                let get = |i: usize| V::Float(timex[i]);
                let v = shift_core(timex.len(), get, self.index, *minus, *n);
                V::Float(v.to_f64()? - c.t_offset)
            }
            Src::TAbs { bg, body } => {
                let timex = if *bg { &c.abs_time_b } else { &s.timex };
                match self.abs_index(body, timex.len()) {
                    Some(i) => V::Float(timex[i]),
                    None => V::Int(-1),
                }
            }
            Src::YShift { nint, minus, first, second } => {
                // canvas.py binds time-shifted names (Y/R/t/b with [+-k]) only when
                // `len(sample_timex) > 0`; before the first sample they are unbound -> -1.
                if s.timex.is_empty() {
                    return Err(Fail);
                }
                // Artisan adjusts the first digit for realtime left shifts, then appends the second digit
                let first = if self.rt_some && *minus { first - 1 } else { *first };
                let n = match second {
                    Some(s) => 10 * first + s,
                    None => first,
                };
                let rd = self.y_readings(*nint)?;
                shift_core(rd.len(), |i| rd_value(rd[i]), self.index, *minus, n)
            }
            Src::YAbs { nint, body } => {
                if *nint < 1 {
                    V::Int(-1)
                } else {
                    let rd = self.y_readings(*nint)?;
                    match self.abs_index(body, rd.len()) {
                        Some(i) => rd_value(rd[i]),
                        None => V::Int(-1),
                    }
                }
            }
            Src::RPlain { bg, nint } => {
                let (rd, rd_b) = if *nint == 1 { (&s.delta1, &c.delta1_b) } else { (&s.delta2, &c.delta2_b) };
                if !*bg {
                    rd_value(rd[V::Int(self.index).as_index(rd.len())?])
                } else if s.timex.is_empty() {
                    let idx = if self.rt { self.index + 1 } else { self.index };
                    rd_value(rd_b[V::Int(idx).as_index(rd_b.len())?])
                } else {
                    let tx = self.realtime_tx()?;
                    let idx = timearray2index(&c.time_b, tx);
                    if -1 < idx && idx < rd_b.len() as i64 { rd_value(rd_b[idx as usize]) } else { V::Int(-1) }
                }
            }
            Src::RShift { bg, nint, minus, n } => {
                // canvas.py binds time-shifted names (Y/R/t/b with [+-k]) only when
                // `len(sample_timex) > 0`; before the first sample they are unbound -> -1.
                if s.timex.is_empty() {
                    return Err(Fail);
                }
                let rd = match (bg, nint) {
                    (false, 1) => &s.delta1,
                    (false, _) => &s.delta2,
                    (true, 1) => &c.delta1_b,
                    (true, _) => &c.delta2_b,
                };
                if !*bg {
                    shift_core(rd.len(), |i| rd_value(rd[i]), self.index, *minus, *n)
                } else {
                    let idx = if self.rt { self.index + 1 } else { self.index };
                    shift_bg_core(&s.timex, &c.time_b, rd.len(), |i| rd_value(rd[i]), idx, *minus, *n)
                }
            }
            Src::RAbs { bg, nint, body } => {
                let rd = match (bg, nint) {
                    (false, 1) => &s.delta1,
                    (false, _) => &s.delta2,
                    (true, 1) => &c.delta1_b,
                    (true, _) => &c.delta2_b,
                };
                match self.abs_index(body, rd.len()) {
                    Some(i) => match rd[i] {
                        Some(x) => V::Float(x),
                        None => V::Int(-1),
                    },
                    None => V::Int(-1),
                }
            }
            Src::BPlain { nint } => {
                if c.time_b.is_empty() {
                    V::Int(0)
                } else {
                    let rd = if *nint == 1 { &c.temp1_b } else { &c.temp2_b };
                    if !s.timex.is_empty() {
                        let tx = self.realtime_tx()?;
                        let idx = timearray2index(&c.time_b, tx);
                        if -1 < idx && idx < rd.len() as i64 { rd_value(rd[idx as usize]) } else { V::Int(-1) }
                    } else if let Some(bi) = self.bindex {
                        rd_value(rd[V::Int(bi).as_index(rd.len())?])
                    } else {
                        V::Int(-1)
                    }
                }
            }
            Src::BShift { nint, minus, n } => {
                if c.time_b.is_empty() {
                    V::Int(0)
                } else {
                    let rd = if *nint == 1 { &c.temp1_b } else { &c.temp2_b };
                    let idx = if self.rt { self.index + 1 } else { self.index };
                    shift_bg_core(&s.timex, &c.time_b, rd.len(), |i| rd_value(rd[i]), idx, *minus, *n)
                }
            }
            Src::BAbs { nint, body } => {
                let rd = if *nint == 1 { &c.temp1_b } else { &c.temp2_b };
                match self.abs_index(body, rd.len()) {
                    Some(i) => rd_value(rd[i]),
                    None => V::Int(-1),
                }
            }
        })
    }

    /// Time of the foreground sample used for background lookups (RT adds one interval).
    fn realtime_tx(&self) -> R<f64> {
        let timex = &self.c.sample.timex;
        let at = |i: i64| -> R<f64> { Ok(timex[V::Int(i).as_index(timex.len())?]) };
        if self.rt && timex.len() > 2 {
            let interval = at(-1)? - at(-2)?;
            Ok(at(self.index)? + interval)
        } else {
            at(self.index)
        }
    }

    fn eval_node(&mut self, node: &Node) -> R<V> {
        self.eval_node_ref(node)
    }

    fn eval_node_ref(&self, node: &Node) -> R<V> {
        Ok(match node {
            Node::Const(v) => *v,
            Node::Name(name) => *self.dict.get(name.as_str()).ok_or(Fail)?,
            Node::OpRef(op) => {
                let name = self.op_name(*op)?;
                *self.dict.get(name).ok_or(Fail)?
            }
            Node::Neg(a) => negate(self.eval_node_ref(a)?)?,
            Node::Pos(a) => positive(self.eval_node_ref(a)?)?,
            Node::Not(a) => V::Int(!self.eval_node_ref(a)?.truthy()? as i64),
            Node::Bin(op, a, b) => {
                let l = self.eval_node_ref(a)?;
                let r = self.eval_node_ref(b)?;
                arith(*op, l, r)?
            }
            Node::Cmp(first, rest) => {
                let mut left = self.eval_node_ref(first)?;
                let mut result = true;
                for (i, (op, rnode)) in rest.iter().enumerate() {
                    let right = self.eval_node_ref(rnode)?;
                    let ok = compare(*op, left, right)?;
                    if i + 1 == rest.len() {
                        result = ok;
                    } else if !ok {
                        result = false;
                        break;
                    }
                    left = right;
                }
                V::Int(result as i64)
            }
            Node::And(a, b) => {
                let l = self.eval_node_ref(a)?;
                if !l.truthy()? { l } else { self.eval_node_ref(b)? }
            }
            Node::Or(a, b) => {
                let l = self.eval_node_ref(a)?;
                if l.truthy()? { l } else { self.eval_node_ref(b)? }
            }
            Node::IfElse(cond, a, b) => {
                if self.eval_node_ref(cond)?.truthy()? {
                    self.eval_node_ref(a)?
                } else {
                    self.eval_node_ref(b)?
                }
            }
            Node::Call(name, args) => {
                let f = match self.dict.get(name.as_str()) {
                    Some(V::Func(f)) => *f,
                    _ => return Err(Fail),
                };
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.eval_node_ref(a)?);
                }
                call(f, &vals)?
            }
        })
    }
}

fn rd_value_v(v: Option<f64>) -> V {
    rd_value(v)
}

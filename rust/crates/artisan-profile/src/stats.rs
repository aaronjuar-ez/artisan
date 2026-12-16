//! Text of the roast statistics Artisan draws: the phase bar under the chart and the summary box.
//!
//! Ported from `tgraphcanvas.writestatistics` and `statsSummary` in `canvas.py`, using the phase
//! times and rates of [`analysis`](crate::analysis) (`calcStatistics`, `RoR`). Only the text and
//! the numbers behind it are built here. Placement and drawing belong to the GUI.
//!
//! Checked against the Python code run on `src/test/data/profile1.alog` and modified copies
//! (`tests/gen_stats_reference.py`, `tests/stats_reference.rs`; `tests/gen_statistics_line_reference.py`,
//! `tests/statistics_line_reference.rs` for the statistics line).
//!
//! The statistics line that `writecharacteristics` writes under the chart is ported for
//! `statisticsmode` 0 and 1 ([`statistics_line`]). Modes 2 and 3 (energy and CO2) need the energy
//! calculation and are in artisan-roast-properties (`energy_statistics_line`). Not ported: the
//! other summary types (title, date, weights, roaster, cupping, BBP), the right-to-left
//! layout, and the phase fills (`statisticsflags[1]`), which are geometry.

use crate::analysis::AucParams;
use crate::computed::{default_auc_base, AucBegin, ComputedInfo, ComputedOptions, RoastData};
use crate::similarity::{curve_similarity, SimilarityCurves};
use crate::util::{at, float2float, round_even, volume_increase, weight_loss, weight_unit_index};
use crate::Profile;
use artisan_units::{abbrev_string, render_weight, string_from_seconds};
use artisan_pyliteral::Value;
use chrono::{DateTime, Datelike, FixedOffset, Timelike};

/// The statistics settings that change the text (Artisan's `statisticsflags` and
/// `LCDdecimalplaces`, `percent_decimals`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatsOptions {
    /// Time and share of each phase (`statisticsflags[0]`).
    pub phase_labels: bool,
    /// Rate of rise of each phase, degrees per minute (`statisticsflags[4]`).
    pub ror: bool,
    /// Temperature rise of each phase (`statisticsflags[6]`).
    pub delta: bool,
    /// Decimals for the shares. Artisan shows one decimal when this is above zero, none otherwise.
    pub percent_decimals: usize,
    /// Decimals for the rates and rises (`LCDdecimalplaces`).
    pub lcd_decimals: usize,
}

impl Default for StatsOptions {
    /// Artisan's defaults: `statisticsflags = [1,1,0,1,0,0,1]`, one decimal everywhere.
    fn default() -> Self {
        Self {
            phase_labels: true,
            ror: false,
            delta: true,
            percent_decimals: 1,
            lcd_decimals: 1,
        }
    }
}

/// Which row of the phase bar a label belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Phase time and share, above the bar (`statisticsupper`).
    Times,
    /// Phase rate or rise, below it (`statisticslower`).
    Rates,
}

/// A phase of the bar. Artisan calls the last one FINISH in the phase bar and "Finishing Phase"
/// in the summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Dry,
    Mid,
    Finish,
    Cool,
}

/// One text the phase bar draws. `x` is the centre in seconds, on the `timex` axis.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseLabel {
    pub row: Row,
    pub phase: Phase,
    pub x: f64,
    pub text: String,
}

/// The phase bar of a roast: the labels, and the unrounded numbers behind them.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseBar {
    /// Turning point the statistics use (`TP_index`).
    pub tp_index: i64,
    /// Index into `timex` where the dry phase ends.
    pub dry_end: i64,
    /// Seconds: total (CHARGE to DROP), dry, maillard, development (FCs to DROP), cool.
    pub times: [f64; 5],
    /// `RoR()`: rise in degrees per minute for dry, mid and finish, then the temperature rise of
    /// each (-1 where it cannot be determined). `None` where Python's `RoR` raises.
    pub ror: Option<[f64; 6]>,
    /// Labels in draw order: all time labels, then all rate labels.
    pub labels: Vec<PhaseLabel>,
}

/// Builds the phase bar for `profile`. `None` when the roast has no DROP or no FCs, or lasts no
/// time, which is when Artisan draws no bar (`writestatistics`).
pub fn phase_bar(profile: &Profile, opts: &StatsOptions) -> Option<PhaseBar> {
    let data = profile.roast_data();
    // The phase statistics do not read the AUC settings, so the defaults are used.
    let roast = data.roast(AucParams {
        begin: AucBegin::Tp,
        base_from_bt: false,
        base: 0.0,
    });
    let tp = roast.find_tp();
    let (dry_end, times) = roast.calc_statistics(tp);
    if times[0] == 0.0 {
        return None;
    }
    let ti = data.ti;
    let n = data.timex.len() as i64;
    let start = if -1 < ti[0] && ti[0] < n {
        data.timex[ti[0] as usize]
    } else {
        0.0
    };
    let has_charge = ti[0] > -1;
    let [total, dry, mid, fin, cool] = times;
    let ror = roast.ror(tp, dry_end, mid, fin);

    let share = |part: f64| format!("{:.*}", usize::from(opts.percent_decimals > 0), part * 100.0 / total);
    let time = |s: f64| string_from_seconds(s, false);
    let mut labels = Vec::new();

    // Times row (`statisticsflags[0]`)
    if opts.phase_labels {
        if has_charge {
            let st1 = time(dry);
            labels.push(PhaseLabel {
                row: Row::Times,
                phase: Phase::Dry,
                x: start + dry / 2.0,
                text: format!("{st1}  {}%", share(dry)),
            });
        }
        if ti[2] != 0 {
            // Python only labels the maillard phase when it is over 1% of the roast.
            if mid * 100.0 / total > 1.0 {
                let st2 = time(mid);
                let text = if has_charge {
                    format!("{st2}  {}%", share(mid))
                } else {
                    st2
                };
                labels.push(PhaseLabel {
                    row: Row::Times,
                    phase: Phase::Mid,
                    x: start + dry + mid / 2.0,
                    text,
                });
            }
            let st3 = time(fin);
            let text = if has_charge {
                format!("{st3}  {}%", share(fin))
            } else {
                st3
            };
            labels.push(PhaseLabel {
                row: Row::Times,
                phase: Phase::Finish,
                x: start + dry + mid + fin / 2.0,
                text,
            });
        }
        if ti[7] != 0 {
            // Python leaves the text empty when the cool phase lasts 0 s.
            let st4 = if cool != 0.0 { time(cool) } else { String::new() };
            labels.push(PhaseLabel {
                row: Row::Times,
                phase: Phase::Cool,
                x: start + dry + mid + fin + cool / 2.0,
                text: st4,
            });
        }
    }

    // Rates row (`statisticsflags[4]` and `[6]`)
    if let (true, Some(rates)) = (opts.ror || opts.delta, ror) {
        let d = opts.lcd_decimals;
        let mode = roast.mode;
        // `rates[i]` is the rise in degrees per minute, `rates[i + 3]` the temperature rise.
        let one = |i: usize| -> String {
            if rates[i + 3] == -1.0 {
                return String::new();
            }
            let rise = rates[i + 3];
            let rate = rates[i];
            match (opts.delta, opts.ror) {
                (true, true) => format!("{rise:.d$}{mode}  {rate:.d$}{mode}/min"),
                (true, false) => format!("{rise:.d$}{mode}"),
                _ => format!("{rate:.d$}{mode}/min"),
            }
        };
        if has_charge {
            labels.push(PhaseLabel {
                row: Row::Rates,
                phase: Phase::Dry,
                x: start + dry / 2.0,
                text: one(0),
            });
        }
        if ti[2] != 0 {
            if mid * 100.0 / total > 1.0 {
                labels.push(PhaseLabel {
                    row: Row::Rates,
                    phase: Phase::Mid,
                    x: start + dry + mid / 2.0,
                    text: one(1),
                });
            }
            labels.push(PhaseLabel {
                row: Row::Rates,
                phase: Phase::Finish,
                x: start + dry + mid + fin / 2.0,
                text: one(2),
            });
        }
        if ti[7] != 0 {
            // Python never assigns the cool rate text, so this label is always empty.
            labels.push(PhaseLabel {
                row: Row::Rates,
                phase: Phase::Cool,
                x: start + dry + mid + fin + (cool / 2.0).max(cool / 3.0),
                text: String::new(),
            });
        }
    }

    Some(PhaseBar {
        tp_index: tp,
        dry_end,
        times,
        ror,
        labels,
    })
}

/// One entry of the summary box, by Artisan's `summarystatstypes` code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryStat {
    /// A blank line (code 0).
    Blank,
    /// AUC and its base (code 16).
    Auc,
    /// Finishing phase: temperature rise, time and share (code 28).
    FinishPhase,
    /// Maillard phase (code 29).
    MaillardPhase,
    /// Drying phase (code 30).
    DryingPhase,
}

impl SummaryStat {
    /// The entry for an Artisan code, or `None` for the codes this port does not build.
    pub fn from_code(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::Blank),
            16 => Some(Self::Auc),
            28 => Some(Self::FinishPhase),
            29 => Some(Self::MaillardPhase),
            30 => Some(Self::DryingPhase),
            _ => None,
        }
    }
}

/// The summary box text (`statsSummary`): the entries in order, each line cut to `max_chars`
/// characters with `..` added when it was longer. The leading newline is removed.
///
/// `mode` is the temperature unit (`C` or `F`). Artisan's AUC label always says `C*min`, even
/// in Fahrenheit (see PORTING_NOTES.md).
pub fn summary_text(info: &ComputedInfo, mode: char, stats: &[SummaryStat], max_chars: usize) -> String {
    let mut out = String::new();
    for stat in stats {
        let raw = match stat {
            SummaryStat::Blank => "\n".to_owned(),
            SummaryStat::Auc => match (info.auc, info.auc_base) {
                // Artisan stores the base as float2float(x, 0), an int.
                (Some(auc), Some(base)) if auc != 0 => format!(
                    "\nAUC: {auc}\u{00b0}C*min [{}\u{00b0}{mode}]",
                    round_even(base) as i64
                ),
                _ => String::new(),
            },
            SummaryStat::FinishPhase => phase_line(
                "Finishing Phase",
                mode,
                info.finish_phase_delta_temp,
                info.finishphasetime,
                info.totaltime,
            ),
            SummaryStat::MaillardPhase => phase_line(
                "Maillard Phase",
                mode,
                info.mid_phase_delta_temp,
                info.midphasetime,
                info.totaltime,
            ),
            SummaryStat::DryingPhase => phase_line(
                "Drying Phase",
                mode,
                info.dry_phase_delta_temp,
                info.dryphasetime,
                info.totaltime,
            ),
        };
        out.push_str(&trim_lines(&raw, max_chars));
    }
    if out.chars().count() > 1 && out.starts_with('\n') {
        out.remove(0);
    }
    out
}

/// `\nLabel: 35°C, 04:12, 42%`. Empty unless the temperature rise, the phase time and the total
/// time are all known.
fn phase_line(label: &str, mode: char, delta: Option<f64>, time: Option<f64>, total: Option<f64>) -> String {
    let (Some(delta), Some(time), Some(total)) = (delta, time, total) else {
        return String::new();
    };
    format!(
        "\n{label}: {}\u{00b0}{mode}, {}, {}%",
        delta.trunc() as i64,
        string_from_seconds(time, true),
        round_even(time * 100.0 / total) as i64
    )
}

/// Cuts each line to `max_chars` characters and adds `..` to a line that was longer.
fn trim_lines(text: &str, max_chars: usize) -> String {
    text.split('\n')
        .map(|line| {
            if line.chars().count() > max_chars {
                let cut: String = line.chars().take(max_chars).collect();
                format!("{cut}..")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- the statistics line (`writecharacteristics`, statisticsmode 0 and 1)

/// Which statistics line to write (`statisticsmode`). Modes 2 and 3 (energy and CO2) are not
/// ported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineMode {
    /// Mode 0: `MET=`, `RoR=`, `AUC=`, `CM=` (only with a background) and `FC=`.
    Standard,
    /// Mode 1: roast date and time, beans, total time, weight, weight loss, volume increase and
    /// colours. Artisan's default.
    #[default]
    RoastProperties,
}

/// The settings that change the statistics line.
#[derive(Debug, Clone, PartialEq)]
pub struct StatsLineOptions {
    /// Whether the line is written at all (`statisticsflags[3]`).
    pub show: bool,
    pub mode: LineMode,
    /// `LCDdecimalplaces` as a switch: MET has one decimal when true, none when false.
    pub lcd_decimals: bool,
    /// The AUC settings (`AUCbegin`, `AUCbaseFlag`, `AUCbase`), and `percent_decimals` for the
    /// percentages of mode 1.
    pub computed: ComputedOptions,
    /// Offset of the zone the roast date is shown in, in seconds east of UTC. Artisan shows the
    /// local time at `roastepoch` (`QDateTime.fromSecsSinceEpoch`), so the caller supplies the
    /// viewer's offset at that instant.
    pub utc_offset_seconds: i32,
}

impl Default for StatsLineOptions {
    /// Artisan's defaults: statistics on, mode 1, one decimal for MET, UTC.
    fn default() -> Self {
        Self {
            show: true,
            mode: LineMode::RoastProperties,
            lcd_decimals: true,
            computed: ComputedOptions::default(),
            utc_offset_seconds: 0,
        }
    }
}

/// The statistics line under the chart (`writecharacteristics`), or `None` where Python writes
/// no line: statistics off, no CHARGE, a value that cannot be computed (Python's exception
/// stops the label), or no roast date for mode 1.
///
/// `background` is the background profile. It is only used for CM in mode 0.
pub fn statistics_line(
    profile: &Profile,
    background: Option<&Profile>,
    opts: &StatsLineOptions,
) -> Option<String> {
    if !opts.show {
        return None;
    }
    let data = profile.roast_data();
    // The statistics are written only after CHARGE (`timeindex[0] > -1`).
    if data.ti[0] <= -1 {
        return None;
    }
    match opts.mode {
        LineMode::Standard => standard_line(&data, background, opts),
        LineMode::RoastProperties => roast_properties_line(profile, &data, opts),
    }
}

fn auc_params(data: &RoastData, opts: &StatsLineOptions) -> AucParams {
    AucParams {
        begin: opts.computed.auc_begin,
        base_from_bt: opts.computed.auc_base_from_bt,
        base: opts.computed.auc_base.unwrap_or_else(|| default_auc_base(data.mode)),
    }
}

/// Mode 0: `MET=213.6C   RoR=12.6C/min   AUC=541C*min   CM=4.0/2.0C   FC=1:39min`.
fn standard_line(
    data: &RoastData,
    background: Option<&Profile>,
    opts: &StatsLineOptions,
) -> Option<String> {
    let roast = data.roast(auc_params(data, opts));
    let ti = data.ti;
    let mode = data.mode;
    let tp = roast.find_tp();
    // LP is BT at TP (1000 when there is no TP index). `temp2[TP]` raises when out of range.
    let lp = if tp >= 0 { at(&data.bt, tp)? } else { 1000.0 };

    // MET: highest ET from TP to DROP, or to the end without a DROP. Python's max() raises on an
    // empty slice, which leaves out the MET part.
    let et_range = if ti[6] > 0 && tp < ti[6] {
        py_slice(&data.et, tp, Some(ti[6]))
    } else {
        py_slice(&data.et, tp, None)
    };
    let met = et_range
        .iter()
        .copied()
        .reduce(|best, v| if v > best { v } else { best })
        .filter(|&m| m > 0.0)
        .map(|m| {
            let text = if opts.lcd_decimals {
                format!("{m:.1}")
            } else {
                format!("{m:.0}")
            };
            format!("MET={text}{mode}   ")
        });

    // RoR: BT rise from TP to DROP, per minute. The DROP index is used even when it is 0.
    let ror = {
        let bt_drop = at(&data.bt, ti[6])?;
        let span = at(&data.timex, ti[6])? - at(&data.timex, ti[0])?;
        if span == 0.0 {
            return None;
        }
        format!("{:.1}", ((bt_drop - lp) / span) * 60.0)
    };

    // AUC: the BT area from the AUC begin event, which Python takes from `ts(tp=TP_index)[2]`.
    let (_, _, auc_bt, _) = roast.ts_at(None, None, Some(tp));

    // CM: curve similarity against the background (`curveSimilarity`), (ET, BT) RMSE.
    let (det, dbt) = match background {
        Some(bg) => {
            let b = bg.roast_data();
            let roast_curves = SimilarityCurves {
                timex: &data.timex,
                temp1: &data.et,
                temp2: &data.bt,
                drop: drop_index(ti[6]),
            };
            let bg_curves = SimilarityCurves {
                timex: &b.timex,
                temp1: &b.et,
                temp2: &b.bt,
                drop: drop_index(b.ti[6]),
            };
            curve_similarity(&roast_curves, &bg_curves, data.dry_target)
        }
        None => (None, None),
    };

    // FC: FCs to FCe, or FCs to DROP without FCe. Python keeps the string from `[1:]`, which
    // drops the first character: the leading zero of `01:39`, so `1:39`, and the first digit of
    // `10:17`, so `0:17`.
    let span = |a: i64, b: i64| Some(at(&data.timex, a)? - at(&data.timex, b)?);
    let fc_secs = if ti[2] > 0 && ti[3] > 0 {
        span(ti[3], ti[2])
    } else if ti[2] > 0 && ti[6] > 0 {
        span(ti[6], ti[2])
    } else {
        None
    };
    let fc = fc_secs.map(|s| string_from_seconds(s, true).chars().skip(1).collect::<String>());

    let txt = |v: Option<f64>| match v {
        Some(x) if x != -1.0 && !x.is_nan() => format!("{x:.1}"),
        _ => "\u{2013}\u{2013}".to_owned(),
    };
    let mut line = met.unwrap_or_default();
    line.push_str(&format!("RoR={ror}{mode}/min   AUC={auc_bt}C*min"));
    if det.is_some() || dbt.is_some() {
        line.push_str(&format!("   CM={}/{}{mode}", txt(det), txt(dbt)));
    }
    if let Some(fc) = fc {
        line.push_str(&format!("   FC={fc}min"));
    }
    Some(line)
}

/// Mode 1: `5/30/25, 15:32   Ethiopia Guji Shakiso, f…   |   10:17   2kg   -14.1%   10.2%`.
fn roast_properties_line(profile: &Profile, data: &RoastData, opts: &StatsLineOptions) -> Option<String> {
    let sep = "   ";
    let pd = opts.computed.percent_decimals;

    // `roastdate` is the local time at roastepoch. The date uses the en_US short format
    // `M/d/yy` that Qt gives for QLocale().
    let epoch = profile.roast_epoch()?;
    let offset = FixedOffset::east_opt(opts.utc_offset_seconds)?;
    let when = DateTime::from_timestamp(epoch, 0)?.with_timezone(&offset);
    let date = format!(
        "{}/{}/{:02}",
        when.month(),
        when.day(),
        when.year().rem_euclid(100)
    );
    // `roastdate.time().toString()[:-3]`
    let time = format!("{:02}:{:02}", when.hour(), when.minute());
    let mut msg = date;
    if time != "00:00" {
        msg = format!("{msg}, {time}");
    }

    if let Some(beans) = profile.str_field("beans").filter(|b| !b.is_empty()) {
        msg.push_str(&format!("{sep}{}", abbrev_string(&beans.replace('\n', " "), 25)));
    }

    // Total time: CHARGE to DROP. Without a DROP the end is the last sample.
    let n = data.timex.len() as i64;
    let start = if data.ti[0] != -1 && data.ti[0] < n {
        at(&data.timex, data.ti[0])?
    } else {
        0.0
    };
    let end = if data.ti[6] > 0 && data.ti[6] < n {
        at(&data.timex, data.ti[6])?
    } else {
        *data.timex.last()?
    };
    let total = end - start;
    if total > 0.0 {
        msg.push_str(&format!("{sep}|{sep}{}", string_from_seconds(total, false)));
    }

    if let Some((green, roasted, unit)) = profile.triple("weight") {
        if green != 0.0 {
            let idx = weight_unit_index(&unit)? as isize;
            let amount = render_weight(green, idx, idx, false, 0, true).ok()?;
            msg.push_str(&format!("{sep}{amount}"));
            if roasted != 0.0 {
                msg.push_str(&format!("{sep}{}%", neg_percent(weight_loss(green, roasted), pd)));
            }
        }
    }

    if let Some((green, roasted, _)) = profile.triple("volume") {
        if green != 0.0 && roasted != 0.0 {
            let gain = volume_increase(green, roasted);
            msg.push_str(&format!("{sep}{}%", rounded_percent(gain, pd)));
        }
    }

    // Colours: whole and ground both set, or only ground. Whole alone shows nothing.
    let whole = profile.get("whole_color").filter(|v| is_truthy(v));
    let ground = profile.get("ground_color").filter(|v| is_truthy(v));
    match (whole, ground) {
        (Some(w), Some(g)) => msg.push_str(&format!("{sep}#{}/{}", py_float2str(w), py_float2str(g))),
        (None, Some(g)) => msg.push_str(&format!("{sep}#{}", py_float2str(g))),
        _ => {}
    }
    Some(msg)
}

/// The DROP index for curve similarity: `None` when DROP is not set (`timeindex[6]` is 0).
fn drop_index(drop: i64) -> Option<usize> {
    (drop > 0).then_some(drop as usize)
}

/// Python's `v[start:end]` (negative bounds count from the end, bounds are clamped).
fn py_slice(v: &[f64], start: i64, end: Option<i64>) -> &[f64] {
    let n = v.len() as i64;
    let norm = |i: i64| if i < 0 { (i + n).max(0) } else { i.min(n) };
    let (s, e) = (norm(start), end.map_or(n, norm));
    if s >= e {
        &[]
    } else {
        &v[s as usize..e as usize]
    }
}

/// Python truthiness of a stored value, as `if self.whole_color` sees it.
fn is_truthy(v: &Value) -> bool {
    match v {
        Value::None => false,
        Value::Bool(b) => *b,
        Value::Int(i) => *i != 0,
        Value::Float(f) => *f != 0.0,
        Value::Str(s) => !s.is_empty(),
        _ => true,
    }
}

/// Python's `float2str` on a colour: `f'{n}'` with trailing zeros and then dots removed. For an
/// int this drops the zeros of the number itself: 40 gives `4`.
fn py_float2str(v: &Value) -> String {
    let text = match v {
        Value::Int(i) => i.to_string(),
        Value::Float(f) => py_float_repr(*f),
        Value::Bool(b) => (if *b { "True" } else { "False" }).to_owned(),
        _ => String::new(),
    };
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// `float2float(x, pd)` as Python prints it: an int when `pd` is 0, else a float.
fn rounded_percent(x: f64, pd: usize) -> String {
    if pd == 0 {
        (round_even(x) as i64).to_string()
    } else {
        py_float_repr(float2float(x, pd))
    }
}

/// `-1*float2float(loss, pd)` as Python prints it, so a zero loss reads `-0.0`.
fn neg_percent(loss: f64, pd: usize) -> String {
    if pd == 0 {
        (-(round_even(loss) as i64)).to_string()
    } else {
        py_float_repr(-float2float(loss, pd))
    }
}

/// Python's `repr()` of a float: the shortest text that reads back as the same value, with an
/// exponent outside 1e-4 to 1e16 (`1e-05`).
fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    if x != 0.0 && !(1e-4..1e16).contains(&x.abs()) {
        let text = format!("{x:e}");
        let (mantissa, exp) = text.split_once('e').unwrap_or((&text, "0"));
        let exp: i32 = exp.parse().unwrap_or(0);
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exp.abs());
    }
    format!("{x:?}")
}

#[cfg(test)]
mod line_tests {
    use super::*;

    #[test]
    fn float_repr_matches_python() {
        assert_eq!(py_float_repr(14.0), "14.0");
        assert_eq!(py_float_repr(14.1), "14.1");
        assert_eq!(py_float_repr(-0.0), "-0.0");
        assert_eq!(py_float_repr(1e-5), "1e-05");
        assert_eq!(py_float_repr(1e16), "1e+16");
        assert_eq!(py_float_repr(1e15), "1000000000000000.0");
    }

    #[test]
    fn colour_text_drops_trailing_zeros_of_ints_too() {
        // Python: float2str(40) is f'{40}'.rstrip('0') = '4'; float2str(40.0) is '40'.
        assert_eq!(py_float2str(&Value::Int(40)), "4");
        assert_eq!(py_float2str(&Value::Int(45)), "45");
        assert_eq!(py_float2str(&Value::Float(40.0)), "40");
        assert_eq!(py_float2str(&Value::Float(55.5)), "55.5");
    }

    #[test]
    fn python_slices() {
        let v = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(py_slice(&v, 1, Some(3)), &[2.0, 3.0]);
        assert_eq!(py_slice(&v, 2, None), &[3.0, 4.0]);
        assert_eq!(py_slice(&v, -1, None), &[4.0]);
        assert!(py_slice(&v, 9, None).is_empty());
        assert!(py_slice(&v, 3, Some(1)).is_empty());
    }

    #[test]
    fn percent_text_follows_the_int_or_float_branch() {
        // float2float(x, 0) is an int, so -1*int of a zero loss is "0", not "-0.0".
        assert_eq!(neg_percent(0.0, 0), "0");
        assert_eq!(neg_percent(0.0, 1), "-0.0");
        assert_eq!(neg_percent(14.05, 0), "-14");
        assert_eq!(rounded_percent(10.2, 0), "10");
        assert_eq!(rounded_percent(10.24, 1), "10.2");
    }
}

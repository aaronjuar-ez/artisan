//! Text of the roast statistics Artisan draws: the phase bar under the chart and the summary box.
//!
//! Ported from `tgraphcanvas.writestatistics` and `statsSummary` in `canvas.py`, using the phase
//! times and rates of [`analysis`](crate::analysis) (`calcStatistics`, `RoR`). Only the text and
//! the numbers behind it are built here. Placement and drawing belong to the GUI.
//!
//! Checked against the Python code run on `src/test/data/profile1.alog` and modified copies
//! (`tests/gen_stats_reference.py`, `tests/stats_reference.rs`).
//!
//! Not ported: the statistics line of `writecharacteristics` (its modes 0 to 3, which need
//! curveSimilarity), the other summary types (title, date, weights, roaster, cupping, BBP), the
//! right-to-left layout, and the phase fills (`statisticsflags[1]`), which are geometry.

use crate::analysis::AucParams;
use crate::computed::{AucBegin, ComputedInfo};
use crate::util::round_even;
use crate::Profile;
use artisan_units::string_from_seconds;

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

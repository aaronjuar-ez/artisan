//! Phase LCD values (TP, DRY, FCs) as `main.py` renders them. Port of the `updatePhasesLCDs`
//! value logic, without the window-width-dependent extras and tooltips.

use crate::settings::{PhasesLcdMode, TempMode};
use artisan_units::string_from_seconds;

/// One phase LCD: a short label and a formatted value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseLcd {
    pub label: String,
    pub value: String,
}

/// The three phase LCDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhasesLcd {
    pub tp: PhaseLcd,
    pub dry: PhaseLcd,
    pub fcs: PhaseLcd,
}

/// Inputs read by [`phases_lcd`]. `tp` is the TP to display (the alarm index while
/// recording, `findTP()` otherwise). `tp_alarm` is the recorded TP alarm index.
pub(crate) struct LcdInput<'a> {
    pub timex: &'a [f64],
    pub bt: &'a [f64],
    pub timeindex: [i64; 8],
    pub tp: Option<usize>,
    pub tp_alarm: Option<usize>,
    pub delta_bt: Option<f64>,
    pub dry_target: f64,
    pub mode: TempMode,
    pub decimals: bool,
    pub lcd_mode: PhasesLcdMode,
    pub finish_all: bool,
}

fn fmt(x: f64, decimals: bool) -> String {
    if decimals {
        format!("{x:.1}")
    } else {
        format!("{x:.0}")
    }
}

/// Percentage of the total roast time. Python's `' --- '` when the total is zero, and a
/// trailing space for the integer form so the digits keep their width.
fn pct(ts: f64, total: f64, decimals: bool) -> String {
    if total != 0.0 {
        let mut s = fmt(ts * 100.0 / total, decimals);
        if !decimals {
            s.push(' ');
        }
        s
    } else {
        " --- ".to_owned()
    }
}

fn secs(ts: f64) -> String {
    string_from_seconds(ts, false)
}

fn lcd(label: &str, value: String) -> PhaseLcd {
    PhaseLcd {
        label: label.to_owned(),
        value,
    }
}

/// Computes the TP, DRY and FCs LCDs. With no recorded samples all values are placeholders.
pub(crate) fn phases_lcd(i: &LcdInput<'_>) -> PhasesLcd {
    let n = i.timex.len();
    let unit = i.mode.as_char();
    if n == 0 || i.bt.len() != n {
        return PhasesLcd {
            tp: lcd("TP»", "--:--".into()),
            dry: lcd("»DRY", "--:--".into()),
            fcs: lcd("»FCs", "--:--".into()),
        };
    }
    let ti = i.timeindex;
    let timex = |k: i64| -> f64 { i.timex.get(k as usize).copied().unwrap_or(0.0) };
    let bt = |k: i64| -> f64 { i.bt.get(k as usize).copied().unwrap_or(0.0) };
    let tx = i.timex[n - 1];
    // Python: `if self.qmc.timeindex[0]:` treats -1 as truthy, so an unset CHARGE reads timex[-1]
    let chrg = match ti[0] {
        0 => 0.0,
        -1 => tx,
        k => timex(k),
    };
    let after_drop = ti[6] != 0 && (ti[6] as usize) < n;
    let end_time = if after_drop { timex(ti[6]) } else { tx };
    let bt_end = if ti[6] != 0 { bt(ti[6]) } else { i.bt[n - 1] };
    let total = end_time - chrg;
    let d = i.decimals;
    let tp_idx = i.tp.filter(|&t| t != 0 && t < n);

    // ALL FINISHING mode: FCs shown in time, rise and development percentage
    if i.finish_all && ti[1] != 0 && ti[2] != 0 {
        let ts = end_time - timex(ti[2]);
        return PhasesLcd {
            tp: lcd("FCs»", secs(ts)),
            dry: lcd("FCs»", format!("{}{}", fmt(bt_end - bt(ti[2]), d), unit)),
            fcs: lcd("DEV%", pct(ts, total, d)),
        };
    }

    // TP
    let tp = match i.lcd_mode {
        PhasesLcdMode::Time => lcd(
            "TP»",
            match tp_idx {
                Some(t) => secs(end_time - i.timex[t]),
                None => "--:--".into(),
            },
        ),
        PhasesLcdMode::Percent => lcd(
            "DRY%",
            if ti[1] != 0 {
                pct(timex(ti[1]) - chrg, total, d)
            } else {
                " --- ".into()
            },
        ),
        PhasesLcdMode::Temp => lcd(
            "TP»",
            match i.tp.filter(|&t| t != 0) {
                Some(t) if t < n => format!("{}{}", fmt(bt_end - i.bt[t], d), unit),
                _ => " --- ".into(),
            },
        ),
    };

    // DRY
    let dry = if ti[1] != 0 {
        let mut ts = end_time - timex(ti[1]);
        match i.lcd_mode {
            PhasesLcdMode::Time => lcd("DRY»", secs(ts)),
            PhasesLcdMode::Percent => {
                if ti[2] != 0 {
                    ts = timex(ti[2]) - timex(ti[1]);
                }
                lcd("RAMP%", pct(ts, total, d))
            }
            PhasesLcdMode::Temp => lcd("DRY»", format!("{}{}", fmt(bt_end - bt(ti[1]), d), unit)),
        }
    } else {
        let label = if i.lcd_mode == PhasesLcdMode::Temp {
            "↓DRY"
        } else {
            "»DRY"
        };
        let mut value = "--:--".to_owned();
        if ti[0] > -1 && i.tp_alarm.is_some_and(|t| t != 0) {
            if let Some(delta) = i.delta_bt.filter(|&x| x > 0.0) {
                if i.dry_target > i.bt[n - 1] {
                    let expected = (i.dry_target - i.bt[n - 1]) / (delta / 60.0);
                    value = if i.lcd_mode == PhasesLcdMode::Temp {
                        secs(expected)
                    } else {
                        secs(tx - timex(ti[0]) + expected)
                    };
                }
            }
        }
        lcd(label, value)
    };

    // FCs
    let fcs = if ti[2] != 0 {
        let ts = end_time - timex(ti[2]);
        match i.lcd_mode {
            PhasesLcdMode::Time => lcd("FCs»", secs(ts)),
            PhasesLcdMode::Percent => lcd("DEV%", pct(ts, total, d)),
            PhasesLcdMode::Temp => lcd("FCs»", format!("{}{}", fmt(bt_end - bt(ti[2]), d), unit)),
        }
    } else {
        lcd("»FCs", "--:--".into())
    };

    PhasesLcd { tp, dry, fcs }
}

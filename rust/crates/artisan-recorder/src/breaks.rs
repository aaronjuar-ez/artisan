//! BT-break detection for the automatic CHARGE and DROP events. Port of
//! `Recorder`-side `BTbreak` / `checkTop` in `main.py` and the `btbreak_params` table
//! in `canvas.py`.

use crate::settings::{Sensitivity, TempMode};

/// Which automatic event is being looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BreakEvent {
    Charge,
    Drop,
}

/// Python `btbreak_params`. Rows are the sensitivity (Standard, Sensitive); columns the
/// sample-rate class: `[delay >= 1000 ms, 500 <= delay < 1000 ms, delay < 500 ms]`.
struct Params {
    delay_ms: [[f64; 3]; 2],
    d_charge: [[f64; 3]; 2],
    d_drop: [[f64; 3]; 2],
    offset_charge: [[f64; 3]; 2],
    offset_drop: [[f64; 3]; 2],
    dpre_dpost_diff: [[f64; 3]; 2],
    tight: usize,
    loose: usize,
    f: f64,
    maxdpre: f64,
    f_dtwice: f64,
}

const PARAMS: Params = Params {
    delay_ms: [[40000.0, 1000.0, 500.0], [40000.0, 1000.0, 500.0]],
    d_charge: [[-0.67, -0.34, -0.20], [0.00, 0.00, 0.00]],
    d_drop: [[-0.34, -0.20, 0.00], [0.00, 0.00, 0.00]],
    offset_charge: [[0.5, 0.2, 0.0], [0.5, 0.1, 0.0]],
    offset_drop: [[0.2, 0.1, 0.0], [0.2, 0.05, 0.0]],
    dpre_dpost_diff: [[0.78, 0.78, 20.0], [20.0, 20.0, 20.0]],
    tight: 3,
    loose: 5,
    f: 2.5,
    maxdpre: 6.4,
    f_dtwice: 1.5,
};

/// Parameters of one `checkTop` call.
struct Top {
    d: f64,
    offset: f64,
    dpre_dpost_diff: f64,
}

/// Port of `checkTop`: tests whether the readings `p0..p5` show a BT break whose
/// post-event legs are steeper than `d` and whose slope change passes the thresholds.
fn check_top(top: &Top, p: [f64; 6], twice: bool, mode: TempMode) -> bool {
    let d1 = p[0] - p[1];
    let d2 = p[1] - p[2];
    let d3 = p[4] - p[3];
    let d4 = p[5] - p[4];
    let dpre = (d1 + d2) / 2.0;
    let dpost = (d3 + d4) / 2.0;

    let mut f = PARAMS.f;
    let mut maxdpre = PARAMS.maxdpre;
    let mut d = top.d;
    let mut dpre_dpost_diff = top.dpre_dpost_diff;
    if mode == TempMode::F {
        f *= 1.8;
        d *= 1.8;
        maxdpre *= 1.8;
        dpre_dpost_diff *= 1.8;
    }
    if twice {
        d *= PARAMS.f_dtwice;
    }
    d3 < d
        && d4 < d
        && ((dpost.abs() > maxdpre.min(top.offset + f * dpre.abs()))
            || (dpost < 0.0 && dpre < 0.0 && (-dpre - dpost) > dpre_dpost_diff))
}

/// Port of `BTbreak(i, event)`. Returns the offset `o > 0` such that `i - o` is the index of
/// the BT break, or `0` when no break is found. `bt` is the raw BT series (with `-1` for
/// dropouts), `interval` the sampling interval in seconds.
pub(crate) fn bt_break(
    bt: &[f64],
    i: usize,
    event: BreakEvent,
    mode: TempMode,
    charge_mode: Sensitivity,
    drop_mode: Sensitivity,
    interval: f64,
) -> usize {
    let n = bt.len();
    // the sample-rate class uses autoDropMode for both events, as in Python
    let delay_ms = interval * 1000.0;
    let drow = drop_mode.row();
    let sample_mode = if delay_ms < PARAMS.delay_ms[drow][2] {
        2
    } else if delay_ms < PARAMS.delay_ms[drow][1] {
        1
    } else {
        0
    };
    let (d, offset, diff) = match event {
        BreakEvent::Drop => (
            PARAMS.d_drop[drow][sample_mode],
            PARAMS.offset_drop[drow][sample_mode],
            PARAMS.dpre_dpost_diff[drow][sample_mode],
        ),
        BreakEvent::Charge => {
            let crow = charge_mode.row();
            (
                PARAMS.d_charge[crow][sample_mode],
                PARAMS.offset_charge[crow][sample_mode],
                PARAMS.dpre_dpost_diff[crow][sample_mode],
            )
        }
    };
    let top = Top {
        d,
        offset,
        dpre_dpost_diff: diff,
    };
    // Python: `if len(timex)>5 and 4 < i < len(timex)`
    if n > 5 && i > 4 && i < n {
        let p = [bt[i - 5], bt[i - 4], bt[i - 3], bt[i - 2], bt[i - 1], bt[i]];
        if check_top(&top, p, false, mode) {
            return PARAMS.tight;
        }
        if n > 10 && i > 10 {
            let q = [
                bt[i - 10],
                bt[i - 8],
                bt[i - 6],
                bt[i - 4],
                bt[i - 2],
                bt[i],
            ];
            if check_top(&top, q, true, mode) {
                return PARAMS.loose;
            }
        }
    }
    0
}

/// Port of `checkTPalarmtime`'s state test. `after_tp` is the latched flag; the caller
/// keeps it. Returns the new value of the flag.
pub(crate) fn check_tp_alarm_time(
    timex: &[f64],
    bt: &[f64],
    charge_idx: i64,
    after_tp: bool,
) -> bool {
    if after_tp || charge_idx < 0 || timex.is_empty() {
        return after_tp;
    }
    let since_charge = (timex[timex.len() - 1] - timex[charge_idx as usize]) as i64; // int() truncates
    let n = bt.len();
    if since_charge > 20
        && n > 3
        && bt[n - 5] <= bt[n - 4]
        && bt[n - 5] <= bt[n - 3]
        && bt[n - 5] <= bt[n - 2]
        && bt[n - 5] <= bt[n - 1]
        && bt[n - 5] < bt[n - 1]
    {
        return true;
    }
    after_tp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compares `bt_break` with the Python `BTbreak` results in `tests/fixtures/python_reference.json`
    /// (generated by running the Python source, see the crate's test notes). Every index is
    /// checked with the series truncated to `i + 1`, as the recording has it at that time.
    #[test]
    fn bt_break_matches_python_reference() {
        let doc: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/python_reference.json")).unwrap();
        let mut checked = 0usize;
        for case in doc["cases"].as_array().unwrap() {
            if case["kind"] != "btbreak" {
                continue;
            }
            let bt: Vec<f64> = case["bt"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let mode = if case["mode"] == "F" {
                TempMode::F
            } else {
                TempMode::C
            };
            let sens = |v: &serde_json::Value| {
                if v.as_i64() == Some(1) {
                    Sensitivity::Sensitive
                } else {
                    Sensitivity::Standard
                }
            };
            let charge_mode = sens(&case["charge_mode"]);
            let drop_mode = sens(&case["drop_mode"]);
            let interval = case["delay_ms"].as_f64().unwrap() / 1000.0;
            let name = case["name"].as_str().unwrap();
            for (i, want) in case["charge"].as_array().unwrap().iter().enumerate() {
                let got = bt_break(
                    &bt[..=i],
                    i,
                    BreakEvent::Charge,
                    mode,
                    charge_mode,
                    drop_mode,
                    interval,
                );
                assert_eq!(got as i64, want.as_i64().unwrap(), "{name} CHARGE at {i}");
                checked += 1;
            }
            for (i, want) in case["drop"].as_array().unwrap().iter().enumerate() {
                let got = bt_break(
                    &bt[..=i],
                    i,
                    BreakEvent::Drop,
                    mode,
                    charge_mode,
                    drop_mode,
                    interval,
                );
                assert_eq!(got as i64, want.as_i64().unwrap(), "{name} DROP at {i}");
                checked += 1;
            }
        }
        assert!(checked > 3000, "checked {checked} indices");
    }

    #[test]
    fn check_tp_alarm_latches_after_a_rise() {
        // BT dips then rises for 20+ s after CHARGE, so the latch sets
        let timex: Vec<f64> = (0..40).map(|i| i as f64).collect();
        let mut bt: Vec<f64> = (0..40).map(|i| 100.0 + (i as f64 - 25.0).abs()).collect();
        bt[35] = 110.0;
        assert!(check_tp_alarm_time(&timex, &bt, 2, false));
        // not latched before 20 s after CHARGE
        assert!(!check_tp_alarm_time(&timex[..15], &bt[..15], 2, false));
    }
}

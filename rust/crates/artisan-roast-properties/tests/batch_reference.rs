//! Replays random batch counter scripts run through the Python `incBatchCounter`,
//! `decBatchCounter` and `batchDlg.batchChanged` (recorded by tests/reference/gen_batch_cases.py).

use artisan_roast_properties::BatchState;

#[derive(Debug, Clone, Copy)]
pub enum Op {
    Dialog { prefix: &'static str, enabled: bool, counter: i64, never: bool },
    Epoch(i64),
    Sim(bool),
    Inc,
    Dec,
}

#[derive(Debug, Clone, Copy)]
pub struct Snap {
    batchcounter: i64,
    batchprefix: &'static str,
    batchsequence: i64,
    roastbatchnr: i64,
    roastbatchpos: i64,
    roastbatchprefix: &'static str,
    lastroastepoch: i64,
    roastepoch: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct BatchStep {
    op: Op,
    expect: Snap,
}

#[derive(Debug, Clone, Copy)]
pub struct BatchScript {
    start_epoch: i64,
    steps: &'static [BatchStep],
}

include!("generated/batch_cases.rs");

#[test]
fn batch_scripts_match_python() {
    let mut failures = Vec::new();
    for (si, script) in BATCH_SCRIPTS.iter().enumerate() {
        let mut s = BatchState::new(script.start_epoch);
        for (i, step) in script.steps.iter().enumerate() {
            match step.op {
                Op::Dialog { prefix, enabled, counter, never } => s.apply_batch_dialog(prefix, enabled, counter, never),
                Op::Epoch(d) => {
                    let e = s.roastepoch + d;
                    s.set_roastepoch(e);
                }
                Op::Sim(b) => s.simulator = b,
                Op::Inc => {
                    s.inc_batch_counter();
                }
                Op::Dec => {
                    s.dec_batch_counter();
                }
            }
            let x = step.expect;
            let got = (
                s.batchcounter,
                s.batchprefix.as_str(),
                s.batchsequence,
                s.roastbatchnr,
                s.roastbatchpos,
                s.roastbatchprefix.as_str(),
                s.lastroastepoch,
                s.roastepoch,
            );
            let want = (
                x.batchcounter,
                x.batchprefix,
                x.batchsequence,
                x.roastbatchnr,
                x.roastbatchpos,
                x.roastbatchprefix,
                x.lastroastepoch,
                x.roastepoch,
            );
            if got != want {
                failures.push(format!("script {si} step {i} {:?}: got {got:?} want {want:?}", step.op));
            }
        }
    }
    assert!(failures.is_empty(), "{} mismatches, first 20:\n{}", failures.len(), failures[..failures.len().min(20)].join("\n"));
}

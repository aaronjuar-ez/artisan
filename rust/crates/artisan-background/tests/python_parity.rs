//! Parity tests against Artisan's Python code.
//!
//! `fixtures/background_parity.json` is produced by `fixtures/gen_background_fixtures.py`,
//! which runs the real Python methods from `canvas.py` and `pid_control.py` on
//! `src/test/data/profile1.alog` (as background) with synthetic foreground data.

use artisan_background::follow::{follow_setpoint, follow_setpoint_simple, FollowCurve, FollowParams, SvSmoother};
use artisan_background::playback::{Foreground, ReplayAction, ReplayConfig, ReplayState};
use artisan_background::projection::{projections, Curve, ProjectionInput};
use artisan_background::{Background, BackgroundEvent, BackgroundSettings, Direction};
use artisan_profile::Profile;
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/background_parity.json");

fn profile_path() -> String {
    format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"))
}

fn load_bg() -> Background {
    let p = Profile::load(profile_path()).expect("profile1.alog");
    Background::from_profile(&p, &BackgroundSettings::default()).expect("background")
}

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("fixture json")
}

fn section<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v[key].as_array().unwrap_or_else(|| panic!("section {key}"))
}

/// A JSON number, the string "NaN" (Rust NaN) or null (None, reported as `None`).
fn num(v: &Value) -> Option<f64> {
    match v {
        Value::String(s) if s == "NaN" => Some(f64::NAN),
        _ => v.as_f64(),
    }
}

/// A plain float from a JSON number or the string "NaN".
fn fnum(v: &Value) -> f64 {
    num(v).expect("number")
}

fn f64s(v: &Value) -> Vec<f64> {
    v.as_array().expect("array").iter().map(|x| num(x).unwrap_or(f64::NAN)).collect()
}

/// Option<f64> from a JSON value where null means None (and NaN in Rust).
fn opt_f64s(v: &Value) -> Vec<Option<f64>> {
    v.as_array().expect("array").iter().map(num).collect()
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    if a.is_nan() && b.is_nan() {
        return true;
    }
    (a - b).abs() <= tol * b.abs().max(1.0)
}

fn assert_close(got: f64, want: f64, tol: f64, what: &str) {
    assert!(close(got, want, tol), "{what}: got {got}, python {want}");
}

fn assert_opt_close(got: Option<f64>, want: Option<f64>, tol: f64, what: &str) {
    match (got, want) {
        (None, None) => {}
        (Some(g), Some(w)) => assert_close(g, w, tol, what),
        (g, w) => panic!("{what}: got {g:?}, python {w:?}"),
    }
}

fn assert_series(got: &[f64], want: &[f64], tol: f64, what: &str) {
    assert_eq!(got.len(), want.len(), "{what}: length");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        if g.is_nan() && w.is_nan() {
            continue;
        }
        assert!(close(*g, *w, tol), "{what}[{i}]: got {g}, python {w}");
    }
}

fn assert_series_opt(got: &[Option<f64>], want: &[Option<f64>], tol: f64, what: &str) {
    assert_eq!(got.len(), want.len(), "{what}: length");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert_opt_close(*g, *w, tol, &format!("{what}[{i}]"));
    }
}

#[test]
fn profile_load_matches_python_smoothing_and_deltas() {
    let fx = fixture();
    let want = &fx["profile"];
    let bg = load_bg();
    assert_eq!(bg.time.len() as u64, want["timeB_len"].as_u64().unwrap());
    let tib: Vec<i64> = want["timeindexB"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
    assert_eq!(bg.timeindex.to_vec(), tib);
    assert_eq!(bg.sampling_interval, want["samplinginterval"].as_f64());
    assert_series(&bg.stemp1, &f64s(&want["stemp1B"]), 1e-9, "stemp1B");
    assert_series(&bg.stemp2, &f64s(&want["stemp2B"]), 1e-9, "stemp2B");
    assert_series_opt(&bg.delta1, &opt_f64s(&want["delta1B"]), 1e-7, "delta1B");
    assert_series_opt(&bg.delta2, &opt_f64s(&want["delta2B"]), 1e-7, "delta2B");
    let sx1 = want["stemp1BX"].as_array().unwrap();
    assert_eq!(bg.extra_stemp1.len(), sx1.len());
    for (c, arr) in sx1.iter().enumerate() {
        assert_series(&bg.extra_stemp1[c], &f64s(arr), 1e-9, &format!("stemp1BX[{c}]"));
    }
    let sx2 = want["stemp2BX"].as_array().unwrap();
    for (c, arr) in sx2.iter().enumerate() {
        assert_series(&bg.extra_stemp2[c], &f64s(arr), 1e-9, &format!("stemp2BX[{c}]"));
    }
}

#[test]
fn lookups_match_python() {
    let fx = fixture();
    let bg = load_bg();
    for case in section(&fx, "lookups") {
        let s = case["seconds"].as_f64().unwrap();
        let rel = case["relative"].as_bool().unwrap();
        let w = |k: &str| num(&case[k]);
        assert_opt_close(bg.bt_at(s, rel), w("bt"), 1e-9, "bt");
        assert_opt_close(bg.smoothed_bt_at(s, rel), w("sbt"), 1e-9, "sbt");
        assert_opt_close(bg.et_at(s, rel), w("et"), 1e-9, "et");
        assert_opt_close(bg.smoothed_et_at(s, rel), w("set"), 1e-9, "set");
        for n in 0..6 {
            assert_opt_close(bg.xt_at(n, s, rel, false), num(&case["xt"][n]), 1e-9, "xt");
            assert_opt_close(bg.xt_at(n, s, rel, true), num(&case["sxt"][n]), 1e-9, "sxt");
        }
    }
}

fn fg_timex(fg: &Value) -> Vec<f64> {
    f64s(&fg["timex"])
}

fn fg_timeindex(fg: &Value) -> [i64; 8] {
    let v: Vec<i64> = fg["timeindex"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
    let mut out = [0i64; 8];
    out.copy_from_slice(&v);
    out
}

#[test]
fn alignment_matches_python_timealign() {
    let fx = fixture();
    for case in section(&fx, "align") {
        let mut bg = load_bg();
        let bti: Vec<i64> = case["bti"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
        let mut arr = [0i64; 8];
        arr.copy_from_slice(&bti);
        bg.timeindex = arr;
        let fg = &case["fg"];
        let shift = bg
            .align(
                &fg_timex(fg),
                fg_timeindex(fg),
                case["align_event"].as_u64().unwrap() as u8,
                fg["flagstart"].as_bool().unwrap(),
                case["show_full"].as_bool().unwrap(),
            )
            .expect("align");
        assert_eq!(shift as f64, fnum(&case["shift"]), "shift for {case}");
        assert_close(bg.time.iter().sum(), fnum(&case["time_sum"]), 1e-9, "time sum");
    }
}

#[test]
fn moves_match_python_movebackground() {
    let fx = fixture();
    for case in section(&fx, "moves") {
        let mut bg = load_bg();
        let dir = match case["direction"].as_str().unwrap() {
            "up" => Direction::Up,
            "down" => Direction::Down,
            "left" => Direction::Left,
            _ => Direction::Right,
        };
        bg.movebackground(dir, case["step"].as_i64().unwrap()).expect("move");
        let s = &case["sums"];
        let tot = |v: &Vec<Vec<f64>>| v.iter().map(|a| a.iter().sum::<f64>()).sum::<f64>();
        assert_close(bg.time.iter().sum(), fnum(&s["timeB"]), 1e-9, "timeB");
        assert_close(bg.temp1.iter().sum(), fnum(&s["temp1B"]), 1e-9, "temp1B");
        assert_close(bg.temp2.iter().sum(), fnum(&s["temp2B"]), 1e-9, "temp2B");
        assert_close(bg.stemp1.iter().sum(), fnum(&s["stemp1B"]), 1e-9, "stemp1B");
        assert_close(bg.stemp2.iter().sum(), fnum(&s["stemp2B"]), 1e-9, "stemp2B");
        assert_close(tot(&bg.extra_time), fnum(&s["extratimexB"]), 1e-9, "extratimexB");
        assert_close(tot(&bg.extra_temp1), fnum(&s["temp1BX"]), 1e-9, "temp1BX");
        assert_close(tot(&bg.extra_temp2), fnum(&s["temp2BX"]), 1e-9, "temp2BX");
        assert_close(tot(&bg.extra_stemp1), fnum(&s["stemp1BX"]), 1e-9, "stemp1BX");
        assert_close(tot(&bg.extra_stemp2), fnum(&s["stemp2BX"]), 1e-9, "stemp2BX");
        assert_close(bg.time[0], fnum(&case["first"][0]), 1e-9, "first time");
        assert_close(bg.temp2[0], fnum(&case["first"][1]), 1e-9, "first bt");
        assert_eq!(bg.moved_x, case["moved_x"].as_i64().unwrap());
        assert_eq!(bg.moved_y, case["moved_y"].as_i64().unwrap());
    }
}

fn event_list(case: &Value) -> Vec<BackgroundEvent> {
    case["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| BackgroundEvent {
            index: e["index"].as_u64().unwrap() as usize,
            etype: e["etype"].as_i64().unwrap(),
            value: e["value"].as_f64().unwrap(),
            text: e["text"].as_str().unwrap().to_owned(),
        })
        .collect()
}

fn replay_config(c: &Value) -> ReplayConfig {
    let b4 = |k: &str| {
        let v = c[k].as_array().unwrap();
        [v[0].as_bool().unwrap(), v[1].as_bool().unwrap(), v[2].as_bool().unwrap(), v[3].as_bool().unwrap()]
    };
    ReplayConfig {
        replay_type: c["replay_type"].as_u64().unwrap() as u8,
        playback_enabled: c["playback_enabled"].as_bool().unwrap(),
        playback: b4("playback"),
        playback_ramp: b4("ramp"),
        playback_aid: b4("aid"),
        reproduce: c["reproduce"].as_bool().unwrap(),
        reproduce_beep: c["reproduce_beep"].as_bool().unwrap(),
        detect_time: c["detect"].as_f64().unwrap(),
        ramp_lookahead: c["lookahead"].as_f64().unwrap(),
        fuji_device: c["fuji"].as_bool().unwrap(),
        auto_charge: c["auto_charge"].as_bool().unwrap(),
        sample_interval: c["delay"].as_f64().unwrap() / 1000.0,
        replay_drop_type: 0,
        background_playback_drop: false,
    }
}

fn set_of(v: &Value) -> Vec<usize> {
    let mut out: Vec<usize> = v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect();
    out.sort_unstable();
    out
}

/// Builds the background with the case's events and index markers.
fn case_background(case: &Value) -> Background {
    let mut bg = load_bg();
    bg.events = event_list(case);
    let bti: Vec<i64> = case["bti"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
    bg.timeindex.copy_from_slice(&bti);
    bg
}

fn foreground<'a>(fg: &Value, tp: &Value, tx: &'a [f64], t: &'a Tmp) -> Foreground<'a> {
    Foreground {
        timex: tx,
        timeindex: fg_timeindex(fg),
        flagstart: fg["flagstart"].as_bool().unwrap(),
        specialevents: &t.specialevents,
        specialeventstype: &t.specialeventstype,
        specialeventsvalue: &t.specialeventsvalue,
        temp1: &t.temp1,
        temp2: &t.temp2,
        ctemp1: &t.ctemp1,
        ctemp2: &t.ctemp2,
        tp_index: tp.as_u64().map(|x| x as usize),
    }
}

/// Owns the foreground vectors that [`Foreground`] borrows.
struct Tmp {
    specialevents: Vec<usize>,
    specialeventstype: Vec<i64>,
    specialeventsvalue: Vec<f64>,
    temp1: Vec<f64>,
    temp2: Vec<f64>,
    ctemp1: Vec<f64>,
    ctemp2: Vec<f64>,
}

fn tmp_of(fg: &Value) -> Tmp {
    Tmp {
        specialevents: fg["specialevents"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect(),
        specialeventstype: fg["specialeventstype"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect(),
        specialeventsvalue: f64s(&fg["specialeventsvalue"]),
        temp1: f64s(&fg["temp1"]),
        temp2: f64s(&fg["temp2"]),
        ctemp1: f64s(&fg["ctemp1"]),
        ctemp2: f64s(&fg["ctemp2"]),
    }
}

/// Converts Rust actions to the same shape as the fixture, dropping `clear`.
fn normalize(actions: &[ReplayAction]) -> (Vec<Value>, bool) {
    let mut out = Vec::new();
    let mut clear = false;
    for a in actions {
        match a {
            ReplayAction::Beep => out.push(serde_json::json!({"kind": "beep"})),
            ReplayAction::Message { event, timed, transparent } => out.push(serde_json::json!({
                "kind": "message", "event": event, "timed": timed, "transparent": transparent})),
            ReplayAction::PidCommand { event } => out.push(serde_json::json!({"kind": "pid", "event": event})),
            ReplayAction::SetSlider { slider, value } => out.push(serde_json::json!({
                "kind": "slider", "slider": slider, "value": value})),
            ReplayAction::Ramp { slider, value } => out.push(serde_json::json!({
                "kind": "ramp", "slider": slider, "value": value})),
            ReplayAction::ClearMessage => clear = true,
        }
    }
    (out, clear)
}

fn compare_actions(got: &[Value], want: &[Value], ctx: &str) {
    assert_eq!(got.len(), want.len(), "{ctx}: action count\n got {got:?}\n want {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert_eq!(g["kind"], w["kind"], "{ctx}: kind\n got {got:?}\n want {want:?}");
        match g["kind"].as_str().unwrap() {
            "message" => {
                assert_eq!(g["event"], w["event"], "{ctx}: event");
                assert_eq!(g["transparent"], w["transparent"], "{ctx}: transparent");
                // the fixture prints timed with three decimals
                assert!((g["timed"].as_f64().unwrap() - w["timed"].as_f64().unwrap()).abs() < 1.5e-3, "{ctx}: timed");
            }
            "ramp" => {
                assert_eq!(g["slider"], w["slider"], "{ctx}: slider");
                assert!(close(g["value"].as_f64().unwrap(), w["value"].as_f64().unwrap(), 1e-9), "{ctx}: ramp value {g} vs {w}");
            }
            _ => assert_eq!(g, w, "{ctx}"),
        }
    }
}

#[test]
fn playback_matches_python_playbackevent() {
    let fx = fixture();
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    for item in section(&fx, "playback") {
        let case = &item["case"];
        let want = &item["expected"];
        let bg = case_background(case);
        let tmp = tmp_of(&case["fg"]);
        let tx = fg_timex(&case["fg"]);
        let fg = foreground(&case["fg"], &case["tp"], &tx, &tmp);
        let cfg = replay_config(&case["cfg"]);
        let mut st = ReplayState::new();
        st.replayed = set_of(&case["replayed"]).into_iter().collect();
        st.beeped = set_of(&case["beeped"]).into_iter().collect();
        let actions = st.playback(&bg, &fg, case["now"].as_f64().unwrap(), &cfg);
        let (got, clear) = normalize(&actions);
        for g in &got {
            *kinds.entry(g["kind"].as_str().unwrap().to_owned()).or_default() += 1;
        }
        let label_showing = case["label_showing"].as_bool().unwrap();
        let want_actions: Vec<Value> = want["actions"].as_array().unwrap().iter()
            .filter(|a| a["kind"] != "clear").cloned().collect();
        let want_clear = want["actions"].as_array().unwrap().iter().any(|a| a["kind"] == "clear");
        assert!(!want["actions"].as_array().unwrap().iter().any(|a| a["kind"] == "error"));
        compare_actions(&got, &want_actions, &format!("playback case {case}"));
        assert_eq!(clear && label_showing, want_clear, "clear flag for {case}");
        let mut replayed: Vec<usize> = st.replayed.iter().copied().collect();
        replayed.sort_unstable();
        assert_eq!(replayed, set_of(&want["replayed"]), "replayed for {case}");
        let mut beeped: Vec<usize> = st.beeped.iter().copied().collect();
        beeped.sort_unstable();
        assert_eq!(beeped, set_of(&want["beeped"]), "beeped for {case}");
    }
    // the random cases must exercise every kind of side effect
    for kind in ["slider", "ramp", "message", "pid", "beep"] {
        assert!(kinds.get(kind).copied().unwrap_or(0) > 0, "no '{kind}' actions in the playback cases: {kinds:?}");
    }
}

#[test]
fn update_replayed_matches_python() {
    let fx = fixture();
    for item in section(&fx, "update_replayed") {
        let case = &item["case"];
        let bg = case_background(case);
        let tmp = tmp_of(&case["fg"]);
        let tx = fg_timex(&case["fg"]);
        let fg = foreground(&case["fg"], &case["tp"], &tx, &tmp);
        let cfg = replay_config(&case["cfg"]);
        let mut st = ReplayState::new();
        st.update_replayed(&bg, &fg, case["now"].as_f64().unwrap(), &cfg);
        let mut got: Vec<usize> = st.replayed.iter().copied().collect();
        got.sort_unstable();
        assert_eq!(got, set_of(&item["expected"]["replayed"]), "update_replayed for {case}");
    }
}

fn curve_of(v: &Value) -> Option<Curve> {
    if v.is_null() {
        return None;
    }
    Some(Curve { tx: f64s(&v["tx"]), temp: f64s(&v["temp"]) })
}

#[test]
fn projection_matches_python_updateprojection() {
    let fx = fixture();
    let mut updated = 0usize;
    for item in section(&fx, "projection") {
        let c = &item["case"];
        let timex = f64s(&c["timex"]);
        let ctemp1 = f64s(&c["ctemp1"]);
        let ctemp2 = f64s(&c["ctemp2"]);
        let delta1 = f64s(&c["delta1"]);
        let delta2 = f64s(&c["delta2"]);
        let mut ti = [0i64; 8];
        ti.copy_from_slice(&c["timeindex"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect::<Vec<_>>());
        let inp = ProjectionInput {
            timex: &timex,
            timeindex: ti,
            ctemp1: &ctemp1,
            ctemp2: &ctemp2,
            delta1: &delta1,
            delta2: &delta2,
            xlim_right: c["xlim_right"].as_f64().unwrap(),
            projection_mode: c["mode"].as_u64().unwrap() as u8,
            delta_bt_samples: c["dbt"].as_u64().unwrap() as usize,
            delta_et_samples: c["det"].as_u64().unwrap() as usize,
            sample_interval: c["delay"].as_f64().unwrap() / 1000.0,
            bt_visible: c["bt_visible"].as_bool().unwrap(),
            et_visible: c["et_visible"].as_bool().unwrap(),
        };
        let got = projections(&inp);
        let want_bt = curve_of(&item["expected"]["bt"]);
        let want_et = curve_of(&item["expected"]["et"]);
        for (g, w, name) in [(got.bt, want_bt, "bt"), (got.et, want_et, "et")] {
            match (g, w) {
                (None, None) => {}
                (Some(g), Some(w)) => {
                    updated += 1;
                    assert_eq!(g.tx.len(), w.tx.len(), "{name} tx length for {c}");
                    assert_series(&g.tx, &w.tx, 1e-9, &format!("{name} tx"));
                    assert_series(&g.temp, &w.temp, 1e-9, &format!("{name} temp"));
                }
                (g, w) => panic!("{name}: got {g:?}, python {w:?}"),
            }
        }
    }
    assert!(updated > 40, "projection cases should produce curves, got {updated}");
}

#[test]
fn follow_pid_matches_python_calcsv() {
    let fx = fixture();
    for item in section(&fx, "follow_pid") {
        let c = &item["case"];
        let mut bg = load_bg();
        let bti: Vec<i64> = c["bg_timeindex"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
        bg.timeindex.copy_from_slice(&bti);
        let src = c["pid_source"].as_i64().unwrap();
        let curve = match src {
            1 => FollowCurve::Bt,
            2 => FollowCurve::Et,
            n => FollowCurve::Extra((n - 3) as usize),
        };
        let mut fti = [0i64; 8];
        fti.copy_from_slice(&c["fg_timeindex"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect::<Vec<_>>());
        let params = FollowParams {
            curve,
            lookahead: c["lookahead"].as_f64().unwrap(),
            sv_min: c["sv_min"].as_f64().unwrap(),
            sv_max: c["sv_max"].as_f64().unwrap(),
            sv_value: c["sv_value"].as_f64().unwrap(),
            fg_timeindex: fti,
        };
        let mut smoother = SvSmoother::new(c["smoothing"].as_u64().unwrap() as usize);
        let want = opt_f64s(&item["expected"]);
        for (i, tx) in f64s(&c["seq"]).into_iter().enumerate() {
            let got = follow_setpoint(&bg, tx, &params, &mut smoother);
            assert_opt_close(got, want[i], 1e-9, &format!("pid sv at {tx} for {c}"));
        }
    }
}

#[test]
fn follow_fuji_matches_python_calcsv() {
    let fx = fixture();
    for item in section(&fx, "follow_fuji") {
        let c = &item["case"];
        let mut bg = load_bg();
        let bti: Vec<i64> = c["bg_timeindex"].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
        bg.timeindex.copy_from_slice(&bti);
        let swap = c["swap"].as_bool().unwrap();
        let look = c["lookahead"].as_f64().unwrap();
        let want = opt_f64s(&item["expected"]);
        for (i, tx) in f64s(&c["seq"]).into_iter().enumerate() {
            let got = follow_setpoint_simple(&bg, tx, look, swap);
            assert_opt_close(got, want[i], 1e-9, "fuji sv");
        }
    }
}

/// The DROP replay config. Only the DROP fields matter to `playback_drop`.
fn drop_config(c: &Value) -> ReplayConfig {
    ReplayConfig {
        replay_type: 0,
        playback_enabled: false,
        playback: [false; 4],
        playback_ramp: [false; 4],
        playback_aid: [false; 4],
        reproduce: false,
        reproduce_beep: false,
        detect_time: 0.0,
        ramp_lookahead: 0.0,
        fuji_device: false,
        auto_charge: false,
        sample_interval: 1.0,
        replay_drop_type: c["rt"].as_u64().unwrap() as u8,
        background_playback_drop: c["on"].as_bool().unwrap(),
    }
}

#[test]
fn playback_drop_matches_python_playbackdrop() {
    let fx = fixture();
    // (category, triggered) counts, and the drop types that fired and that did not fire
    let mut outcomes = std::collections::BTreeMap::<(String, bool), usize>::new();
    let mut fired = [[false; 2]; 3];
    for item in section(&fx, "playback_drop") {
        let case = &item["case"];
        let want = &item["expected"];
        let bg = case_background(case);
        let tmp = tmp_of(&case["fg"]);
        let tx = fg_timex(&case["fg"]);
        let fg = foreground(&case["fg"], &case["tp"], &tx, &tmp);
        let cfg = drop_config(case);
        // Python's autoDropIdx: 0 before the replay ran, anything else once it was set
        let mut st = ReplayState::new();
        st.drop_done = case["auto_drop_idx"].as_i64().unwrap() != 0;
        let got = st.playback_drop(&bg, &fg, case["now"].as_f64().unwrap(), &cfg);
        let want_index = want["index"].as_u64().map(|x| x as usize);
        assert_eq!(got.map(|d| d.index), want_index, "playback DROP for {case}");
        let triggered = want["triggered"].as_bool().unwrap();
        // a DROP set before the call stays set; a trigger sets it
        let prior_done = case["auto_drop_idx"].as_i64().unwrap() != 0;
        assert_eq!(st.drop_done, triggered || prior_done, "drop_done for {case}");
        let cat = case["category"].as_str().unwrap().to_owned();
        *outcomes.entry((cat, triggered)).or_default() += 1;
        if triggered {
            fired[cfg.replay_drop_type as usize][1] = true;
        } else {
            fired[cfg.replay_drop_type as usize][0] = true;
        }
    }
    // every category is covered, and each drop type both fires and waits
    for cat in ["time", "bt", "et", "off", "no_bg_drop", "no_charge", "drop_set", "auto_drop_done",
        "not_recording", "early", "tp_missing"]
    {
        assert!(outcomes.keys().any(|(c, _)| c == cat), "no '{cat}' cases");
    }
    for (rt, seen) in fired.iter().enumerate() {
        assert!(seen[0] && seen[1], "replay DROP type {rt} must both fire and wait: {seen:?}");
    }
    assert!(outcomes.get(&("time".to_owned(), true)).copied().unwrap_or(0) > 5);
}

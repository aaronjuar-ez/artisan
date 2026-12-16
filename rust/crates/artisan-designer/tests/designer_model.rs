//! Designer model behaviour, with expectations worked out by hand from canvas.py and
//! designer.py.

use artisan_designer::{clamp_degree, landmark_order_violation, Designer, DesignerOptions, Reproduce};
use artisan_profile::Profile;
use artisan_pyliteral::Value;

fn fl(v: &[f64]) -> Value {
    Value::List(v.iter().map(|&x| Value::Float(x)).collect())
}

fn opts(deg: usize) -> DesignerOptions {
    DesignerOptions { et_degree: deg, bt_degree: deg, time_step: 2.0 }
}

fn assert_close(a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len(), "{a:?} vs {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!((x - y).abs() < 1e-9, "{a:?} vs {b:?}");
    }
}

#[test]
fn default_celsius_all_landmarks() {
    let d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    assert_eq!(d.timex, vec![0.0, 90.0, 240.0, 360.0, 540.0, 660.0, 720.0, 750.0, 780.0, 1020.0]);
    assert_eq!(d.timeindex, [0, 2, 4, 5, 6, 7, 8, 9]);
    assert_eq!(d.temp1, vec![230.0, 230.0, 230.0, 230.0, 230.0, 230.0, 225.0, 220.0, 215.0, 150.0]);
    assert_eq!(d.temp2, vec![210.0, 110.0, 150.0, 174.0, 198.0, 207.0, 212.0, 213.0, 215.0, 150.0]);
}

#[test]
fn default_fahrenheit_without_sce_and_cool() {
    let d = Designer::new_default('F', false, false, DesignerOptions::default()).unwrap();
    assert_eq!(d.timex, vec![0.0, 90.0, 240.0, 360.0, 540.0, 660.0, 720.0, 780.0]);
    // SC END (5) and COOL (7) are unset (0); CHARGE is 0 and DROP is last
    assert_eq!(d.timeindex, [0, 2, 4, 5, 6, 0, 7, 0]);
    assert_eq!(d.temp1[7], 419.0);
    assert_eq!(d.temp2[7], 419.0);
    assert_eq!(d.temp2[3], 345.0);
}

#[test]
fn unsupported_mode_is_an_error() {
    assert!(Designer::new_default('K', true, true, DesignerOptions::default()).is_err());
}

#[test]
fn add_point_inside_picks_nearer_curve_and_shifts_landmarks() {
    let mut d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    // between DRY (240, BT 150) and the intermediate point at 360; y=170 is nearer BT(174)
    let before = d.timex.len();
    let i = d.add_point(300.0, 170.0).unwrap();
    assert_eq!(i, 3);
    assert_eq!(d.timex.len(), before + 1);
    assert_eq!(d.temp2[3], 170.0);
    // DRY END (index 2) is before the insert and stays; FCs, FCe and later move one step
    assert_eq!(d.timeindex[1], 2);
    assert_eq!(d.timeindex[2], 5);
    assert_eq!(d.timeindex[3], 6);
}

#[test]
fn add_point_beyond_either_end() {
    let mut d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    d.add_point(1200.0, 100.0).unwrap();
    assert_eq!(*d.timex.last().unwrap(), 1200.0);
    let mut e = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    e.add_point(-10.0, 200.0).unwrap();
    assert_eq!(e.timex[0], -10.0);
    // CHARGE moves to index 1 and every landmark moves with it
    assert_eq!(e.timeindex[0], 1);
    assert_eq!(e.timeindex[1], 3);
}

#[test]
fn remove_point_keeps_charge_and_drop() {
    let mut d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    // CHARGE is at 0 s and DROP at 780 s: removing them does nothing
    assert!(!d.remove_point(0.0));
    assert!(!d.remove_point(780.0));
    assert_eq!(d.timex.len(), 10);
    // removing the DRY END point unsets it and shifts the later landmarks
    assert!(d.remove_point(240.0));
    assert_eq!(d.timeindex[1], 0);
    assert_eq!(d.timex.len(), 9);
    assert_eq!(d.timeindex[2], 3);
    assert_eq!(d.timeindex[7], 8);
}

#[test]
fn move_point_spreads_close_neighbours() {
    let mut d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    // move the point at 90 s to 5 s after CHARGE (less than 10 s away)
    let spread = d.move_point(1, 5.0, 200.0, true);
    assert!(spread);
    assert_eq!(d.timex[1], 20.0);
    assert_eq!(d.temp1[1], 200.0);
}

#[test]
fn clamp_degree_follows_redrawcurviness() {
    assert_eq!(clamp_degree(3, 2), 1);
    assert_eq!(clamp_degree(3, 3), 2);
    assert_eq!(clamp_degree(3, 4), 3);
    assert_eq!(clamp_degree(9, 20), 5);
    assert_eq!(clamp_degree(0, 20), 1);
}

#[test]
fn order_check_returns_first_violation() {
    let enabled = [false, true, true, true, true, true, true];
    assert_eq!(landmark_order_violation(&[0.0, 240.0, 540.0, 660.0, 720.0, 750.0, 780.0], &enabled), None);
    assert_eq!(landmark_order_violation(&[0.0, 240.0, 200.0, 660.0, 720.0, 750.0, 780.0], &enabled), Some(1));
    // a disabled landmark is not checked
    let mut off = enabled;
    off[2] = false;
    assert_eq!(landmark_order_violation(&[0.0, 240.0, 200.0, 660.0, 720.0, 750.0, 780.0], &off), None);
}

#[test]
fn linear_points_give_exact_curves_and_ror() {
    // ET and BT both on a straight line: degree 1 reproduces it exactly
    let mut d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    d.timex = vec![0.0, 100.0, 200.0, 300.0];
    d.temp1 = vec![100.0, 110.0, 120.0, 130.0];
    d.temp2 = vec![50.0, 60.0, 70.0, 80.0];
    d.timeindex = [0, 1, 2, 3, 0, 0, 3, 0];
    d.options = opts(1);
    let c = d.curves().unwrap();
    assert_eq!(c.times.len(), 150);
    assert_eq!(c.times[0], 0.0);
    assert_eq!(c.times[1], 2.0);
    let expect_et: Vec<f64> = c.times.iter().map(|t| 100.0 + 0.1 * t).collect();
    assert_close(&c.et, &expect_et);
    // slope 0.1 per second is 6 degrees per minute
    assert_close(&c.et_ror, &vec![6.0; c.times.len()]);
    assert_close(&c.bt_ror, &vec![6.0; c.times.len()]);
}

#[test]
fn convert_remaps_landmarks_to_one_second_grid() {
    let mut d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    d.options = opts(1);
    let conv = d.convert(&[]).unwrap();
    assert_eq!(conv.timex.len(), 1021); // 0..=1020 s
    assert_eq!(conv.timeindex[0], 0);
    assert_eq!(conv.timeindex[1], 240);
    assert_eq!(conv.timeindex[6], 780);
    assert_eq!(conv.timeindex[7], 1020);
}

#[test]
fn bt_rate_events_match_segment_arithmetic() {
    let d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    let ev = d.reproduce_events(Reproduce::BtRateOfChange, Vec::new()).unwrap();
    let descr: Vec<&str> = ev.iter().map(|e| e.description.as_str()).collect();
    assert_eq!(ev.len(), 7);
    assert_eq!(descr[0], "BT -15.0 C/min for 04:00");
    assert_eq!(descr[1], "BT 9.6 C/min for 05:00");
    assert_eq!(descr[2], "BT 4.5 C/min for 02:00");
    assert_eq!(descr[3], "BT 5.0 C/min for 01:00");
    assert_eq!(descr[4], "BT 2.0 C/min for 00:30");
    assert_eq!(descr[5], "BT 4.0 C/min for 00:30");
    assert_eq!(descr[6], "BT -16.2 C/min for 04:00");
    assert_eq!(ev.iter().map(|e| e.index).collect::<Vec<_>>(), vec![0, 2, 4, 5, 6, 7, 8]);
}

#[test]
fn ramp_command_text() {
    let d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    let ev = d.reproduce_events(Reproduce::RampCommands, Vec::new()).unwrap();
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].index, 0);
    assert_eq!(
        ev[0].description,
        "SETRS::230.0::4::0::SETRS::230.0::5::0::SETRS::215.0::4::0::SETRS::215.0::0::0"
    );
}

#[test]
fn sv_commands_keep_the_python_literal_template() {
    let d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    let ev = d.reproduce_events(Reproduce::SvCommands, Vec::new()).unwrap();
    assert_eq!(ev.iter().map(|e| e.index).collect::<Vec<_>>(), vec![2, 4, 5, 6, 7, 8]);
    assert!(ev.iter().all(|e| e.description == "SETSV::{self.temp1[self.timeindex[i+1]]:.1f}"));
}

#[test]
fn commands_replace_earlier_commands_only() {
    let d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    use artisan_designer::SpecialEvent;
    let old = vec![
        SpecialEvent { index: 3, event_type: 0, description: "SETSV::1.0".into(), value: 0.0 },
        SpecialEvent { index: 5, event_type: 0, description: "note".into(), value: 0.0 },
    ];
    let ev = d.reproduce_events(Reproduce::RampCommands, old).unwrap();
    assert_eq!(ev.len(), 2);
    assert_eq!(ev[0].description, "note");
}

#[test]
fn from_profile_fit_gives_nodes_between_charge_and_drop() {
    // 101 samples every 2 s, a smooth roast; CHARGE at sample 10 and DROP at sample 90
    let timex: Vec<f64> = (0..101).map(|i| i as f64 * 2.0).collect();
    let temp2: Vec<f64> = timex.iter().map(|t| 200.0 - 0.1 * t + 0.0005 * t * t).collect();
    let temp1: Vec<f64> = timex.iter().map(|t| 220.0 - 0.2 * t).collect();
    let mut p = Profile::default();
    p.set("mode", Value::Str("C".into()));
    p.set("timex", fl(&timex));
    p.set("temp1", fl(&temp1));
    p.set("temp2", fl(&temp2));
    let mut tia = [0i64; 8];
    tia[0] = 10;
    tia[6] = 90;
    p.set("timeindex", Value::List(tia.iter().map(|&i| Value::Int(i)).collect()));
    let d = Designer::from_profile(&p, 10, opts(3)).unwrap();
    assert_eq!(d.timex.len(), 10);
    assert_eq!(d.timex[0], 20.0);
    assert!((d.timex[9] - 180.0).abs() < 1e-9);
    assert_eq!(d.timeindex[0], 0);
    assert_eq!(d.timeindex[6], 9);
}

#[test]
fn from_profile_requires_charge_and_drop() {
    let mut p = Profile::default();
    p.set("timex", fl(&[0.0, 10.0, 20.0]));
    p.set("temp1", fl(&[1.0, 2.0, 3.0]));
    p.set("temp2", fl(&[1.0, 2.0, 3.0]));
    p.set("timeindex", Value::List(vec![Value::Int(-1); 8]));
    assert!(Designer::from_profile(&p, 5, opts(3)).is_err());
}

#[test]
fn to_profile_writes_grid_and_keeps_other_keys() {
    let mut p = Profile::default();
    p.set("title", Value::Str("keep me".into()));
    let d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    let out = d.to_profile(&p, Reproduce::None).unwrap();
    assert_eq!(out.title(), "keep me");
    assert_eq!(out.timex().len(), 1021);
    assert_eq!(out.timeindex()[6], 780);
    assert_eq!(out.mode(), 'C'); // not set on the base, defaults to C
}

#[test]
fn bt_minimum_finds_the_dip() {
    let mut d = Designer::new_default('C', true, true, DesignerOptions::default()).unwrap();
    d.timex = vec![0.0, 100.0, 200.0, 300.0, 400.0];
    d.temp1 = vec![200.0; 5];
    d.temp2 = vec![200.0, 150.0, 120.0, 160.0, 210.0];
    d.timeindex = [0, 0, 0, 0, 0, 0, 4, 0];
    d.options = opts(2);
    let (min_bt, at) = d.bt_minimum().unwrap();
    // reference: UnivariateSpline(x, y, k=2) on arange(0, 401, 1) gives min 121.40927940024204 at 193 s
    assert!((min_bt - 121.409_279_400_240_24).abs() < 1e-9, "{min_bt}");
    assert_eq!(at, 193.0);
}

fn roast_profile(temp2: &[f64], timeindex: [i64; 8]) -> Profile {
    let timex: Vec<f64> = (0..temp2.len()).map(|i| i as f64 * 10.0).collect();
    let mut p = Profile::default();
    p.set("mode", Value::Str("C".into()));
    p.set("timex", fl(&timex));
    p.set("temp1", fl(&vec![200.0; temp2.len()]));
    p.set("temp2", fl(temp2));
    p.set("timeindex", Value::List(timeindex.iter().map(|&i| Value::Int(i)).collect()));
    p
}

#[test]
fn landmark_method_adds_the_turning_point() {
    // CHARGE at 20 s (BT 290), DRY at 50 s, FCs at 80 s, DROP at 120 s.
    // The lowest BT between CHARGE and FCs is 250 at 40 s, which is 40 below CHARGE (>= 20).
    let mut temp2 = vec![300.0, 295.0, 290.0, 270.0, 250.0];
    temp2.extend((5..20).map(|i| 250.0 + 4.0 * (i - 4) as f64));
    let p = roast_profile(&temp2, [2, 5, 8, 0, 0, 0, 12, 0]);
    let d = Designer::from_profile(&p, 0, opts(3)).unwrap();
    assert_eq!(d.timex, vec![20.0, 40.0, 50.0, 80.0, 120.0]);
    assert_eq!(d.timeindex, [0, 2, 3, 0, 0, 0, 4, 0]);
    assert_eq!(d.temp2[1], 250.0);
}

#[test]
fn landmark_method_skips_a_turning_point_that_is_not_low_enough() {
    // lowest BT 280 is only 10 below CHARGE 290, so no point is added
    let mut temp2 = vec![300.0, 295.0, 290.0, 285.0, 280.0];
    temp2.extend((5..20).map(|i| 280.0 + 4.0 * (i - 4) as f64));
    let p = roast_profile(&temp2, [2, 5, 8, 0, 0, 0, 12, 0]);
    let d = Designer::from_profile(&p, 0, opts(3)).unwrap();
    assert_eq!(d.timex, vec![20.0, 50.0, 80.0, 120.0]);
}

#[test]
fn one_node_fit_falls_back_to_indices() {
    // splrep needs degree >= 1, so one node uses the first point of the CHARGE..DROP segment
    let temp2: Vec<f64> = (0..20).map(|i| 200.0 + i as f64).collect();
    let p = roast_profile(&temp2, [2, 5, 8, 0, 0, 0, 12, 0]);
    let d = Designer::from_profile(&p, 1, opts(3)).unwrap();
    assert_eq!(d.timex, vec![20.0]);
    assert_eq!(d.timeindex[0], 0);
}

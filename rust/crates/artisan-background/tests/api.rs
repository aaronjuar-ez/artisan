//! Edge-case tests for the public API that the Python fixtures do not reach directly.

use artisan_background::follow::{follow_setpoint, FollowCurve, FollowParams, SvSmoother};
use artisan_background::{timetemparray2temp, Background, BackgroundError, BackgroundSettings, Direction};
use artisan_profile::Profile;

fn load_bg() -> Background {
    let path = format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"));
    let p = Profile::load(path).expect("profile1.alog");
    Background::from_profile(&p, &BackgroundSettings::default()).expect("background")
}

#[test]
fn interpolation_is_linear_and_bounded() {
    let t = [0.0, 1.0, 2.0];
    let v = [10.0, 20.0, 30.0];
    assert_eq!(timetemparray2temp(&t, &v, 0.5), Some(15.0));
    // Python interpolates only up to the last segment: for i == len-1 it returns the
    // sample at the right-hand neighbour unchanged (`if i < len(timearray) - 1`).
    assert_eq!(timetemparray2temp(&t, &v, 1.5), Some(30.0), "last segment is not interpolated");
    assert_eq!(timetemparray2temp(&t, &v, 0.0), Some(10.0));
    assert_eq!(timetemparray2temp(&t, &v, 2.0), Some(30.0));
    assert_eq!(timetemparray2temp(&t, &v, -0.1), None, "before the first sample");
    assert_eq!(timetemparray2temp(&t, &v, 2.1), None, "after the last sample");
    // a missing right-hand reading gives None; a missing left-hand one is only read in interior segments
    assert_eq!(timetemparray2temp(&t, &[10.0, 20.0, f64::NAN], 1.5), None, "missing right-hand reading");
    assert_eq!(timetemparray2temp(&t, &[f64::NAN, 20.0, 30.0], 0.5), None, "missing left-hand reading");
    assert_eq!(timetemparray2temp(&t, &[10.0, f64::NAN, 30.0], 1.5), Some(30.0), "last segment skips the left reading");
    assert_eq!(timetemparray2temp(&[], &[], 0.0), None);
}

#[test]
fn smoother_weights_recent_values_linearly() {
    let mut s = SvSmoother::new(3);
    assert_eq!(s.apply(1.0), 1.0, "raw value until the window is full");
    assert_eq!(s.apply(2.0), 2.0);
    let third = s.apply(3.0);
    assert!((third - 14.0 / 6.0).abs() < 1e-12, "weights 1,2,3: got {third}");
    assert_eq!(SvSmoother::new(0).apply(7.5), 7.5, "factor 0 disables smoothing");
}

#[test]
fn background_loads_events_sorted_by_time() {
    let bg = load_bg();
    assert_eq!(bg.events.len(), 10);
    assert!(bg.events.windows(2).all(|w| w[0].index <= w[1].index));
    assert_eq!(bg.timeindex[0], 834);
    assert_eq!(bg.timeindex[6], 1451);
    assert_eq!(bg.title, "Guji Shakiso");
}

#[test]
fn move_refuses_mismatched_curves() {
    let mut bg = load_bg();
    bg.temp2.pop();
    assert_eq!(bg.movebackground(Direction::Right, 5), Err(BackgroundError::UnableToMove));
    assert_eq!(bg.moved_x, 0, "nothing moved");
}

#[test]
fn manual_setpoint_is_clamped_after_drop() {
    let mut bg = load_bg();
    bg.timeindex = [834, 1092, 1352, 0, 0, 0, 1451, 0];
    let params = FollowParams {
        curve: FollowCurve::Bt,
        lookahead: 0.0,
        sv_min: 20.0,
        sv_max: 250.0,
        sv_value: 300.0,
        fg_timeindex: [0, 0, 0, 0, 0, 0, 500, 0],
    };
    let mut s = SvSmoother::new(0);
    assert_eq!(follow_setpoint(&bg, 1000.0, &params, &mut s), Some(250.0));
}

#[test]
fn alignment_on_drop_moves_by_the_difference() {
    let mut bg = load_bg();
    let fg_timex: Vec<f64> = (0..2000).map(|i| i as f64).collect();
    let mut fg_ti = [0i64; 8];
    fg_ti[0] = 100;
    fg_ti[6] = 900;
    // align_event 6 is DROP; background DROP is at index 1451 (time 1451 s)
    let background_drop = bg.time[1451];
    let shift = bg.align(&fg_timex, fg_ti, 6, true, false).expect("align");
    // the shift is the rounded difference (profile timestamps are not integers)
    assert_eq!(shift, (900.0 - background_drop).round_ties_even() as i64);
    assert!((bg.time[1451] - 900.0).abs() <= 0.5, "background DROP lands on the foreground DROP");
}

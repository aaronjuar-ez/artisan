//! Integration tests on `src/test/data/profile1.alog` and synthetic variants of it.

use artisan_comparator::{CompareSettings, Comparison, RoastProfile};
use artisan_pyliteral::Value;
use artisan_profile::Profile;
use artisan_units::{from_c_to_f_strict, from_f_to_c_strict};

const EPS: f64 = 1e-9;

fn fixture() -> Profile {
    let path = format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"));
    Profile::load(path).expect("profile1.alog loads")
}

fn floats(v: &[f64]) -> Value {
    Value::List(v.iter().map(|&x| Value::Float(x)).collect())
}

fn set_floats(p: &mut Profile, key: &str, f: impl Fn(f64) -> f64) {
    let v: Vec<f64> = p.f64_vec(key).into_iter().map(f).collect();
    p.set(key, floats(&v));
}

/// Shifts every time stamp by `dt` seconds.
fn time_shifted(p: &Profile, dt: f64) -> Profile {
    let mut q = p.clone();
    set_floats(&mut q, "timex", |t| t + dt);
    q
}

/// Converts a Celsius profile to Fahrenheit, as Artisan stores it with `mode` = 'F'.
fn fahrenheit_copy(p: &Profile) -> Profile {
    let mut q = p.clone();
    set_floats(&mut q, "temp1", from_c_to_f_strict);
    set_floats(&mut q, "temp2", from_c_to_f_strict);
    let amb = q.f64_field("ambientTemp").unwrap_or(20.0);
    q.set("ambientTemp", Value::Float(from_c_to_f_strict(amb)));
    q.set("mode", Value::Str("F".to_string()));
    q
}

/// Raw CHARGE-to-DROP span of profile1 (617.0000065 s; `computed()` rounds it to 617.0).
fn span(p: &Profile) -> f64 {
    let t = p.timex();
    t[1451] - t[834]
}

fn comparison(settings: CompareSettings) -> Comparison {
    Comparison::new(settings)
}

fn add(c: &mut Comparison, p: &Profile, name: &str) -> usize {
    c.add_profile(p, name, false).expect("profile added")
}

// ---- loading, labels and colours

#[test]
fn loads_profile_with_batch_label_and_first_colour() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    let i = add(&mut c, &p, "/x/profile1.alog");
    let rp = &c.profiles[i];
    assert_eq!(rp.label, "P336");
    assert_eq!(rp.title, "Guji Shakiso");
    assert_eq!(rp.timeindex, [834, 1092, 1352, 0, 0, 0, 1451, 0]);
    assert!(rp.active && rp.visible && rp.aligned);
    assert_eq!(c.available_colors.len(), 9);
    assert_eq!(artisan_comparator::color_hex(rp.color), "#1f77b4");
}

#[test]
fn labels_count_up_without_batch_number_and_colours_recycle() {
    let mut p = fixture();
    p.set("roastbatchnr", Value::Int(0));
    let mut c = comparison(CompareSettings::default());
    add(&mut c, &p, "a.alog");
    add(&mut c, &p, "b.alog");
    add(&mut c, &p, "c.alog");
    assert_eq!(c.profiles.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["1", "2", "3"]);
    let second_colour = c.profiles[1].color;
    // Deleting the middle profile returns its colour to the back of the cycle.
    c.delete_profiles(&[1]);
    assert_eq!(c.available_colors.last().copied(), Some(second_colour));
    add(&mut c, &p, "d.alog");
    assert_eq!(c.profiles[2].label, "4", "label counter is not reused after a delete");
    // The cycle moves on to the next unused colour (tab10 index 3).
    assert_eq!(artisan_comparator::color_hex(c.profiles[2].color), "#d62728");
}

#[test]
fn rejects_duplicates_and_full_comparison() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    add(&mut c, &p, "same.alog");
    assert!(c.add_profile(&p, "same.alog", false).is_err());
    for i in 0..9 {
        add(&mut c, &p, &format!("f{i}.alog"));
    }
    assert!(c.add_profile(&p, "extra.alog", false).is_err());
}

#[test]
fn new_profile_is_inactive_when_something_is_selected() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    let i = c.add_profile(&p, "s.alog", true).unwrap();
    assert!(!c.profiles[i].active);
}

// ---- unit conversion

#[test]
fn fahrenheit_profile_loads_in_celsius_mode_unchanged() {
    let c_profile = fixture();
    let f_profile = fahrenheit_copy(&c_profile);
    let mut c = comparison(CompareSettings::default());
    let a = add(&mut c, &c_profile, "c.alog");
    let b = add(&mut c, &f_profile, "f.alog");
    let (ca, fb) = (&c.profiles[a], &c.profiles[b]);
    assert_eq!(ca.temp2.len(), fb.temp2.len());
    for (x, y) in ca.temp2.iter().zip(&fb.temp2) {
        assert!((x - y).abs() < EPS, "{x} vs {y}");
    }
    assert!((ca.ambient_temp - fb.ambient_temp).abs() < EPS);
}

#[test]
fn celsius_profile_loads_in_fahrenheit_mode_as_fahrenheit() {
    let p = fixture();
    let settings = CompareSettings { mode: 'F', ..CompareSettings::default() };
    let mut c = comparison(settings);
    let i = add(&mut c, &p, "c.alog");
    let rp = &c.profiles[i];
    let expected: Vec<f64> = fixture().temp2().iter().map(|&t| from_c_to_f_strict(t)).collect();
    // Gap filling is applied before conversion; profile1 has no short dropouts to change.
    for (x, y) in rp.temp2.iter().zip(&expected) {
        assert!((x - y).abs() < 1e-9, "{x} vs {y}");
    }
    // The conversion helper keeps the -1 dropout sentinel.
    assert_eq!(from_f_to_c_strict(-1.0), -1.0);
}

// ---- alignment

#[test]
fn single_profile_aligns_to_charge_and_limits_follow() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    add(&mut c, &p, "p.alog");
    c.realign();
    let rp = &c.profiles[0];
    let charge = rp.timex[834];
    let drop = rp.timex[1451];
    assert!((rp.timeoffset - charge).abs() < EPS);
    assert!((rp.min_time - 0.0).abs() < EPS);
    assert!((rp.max_time - (drop - charge)).abs() < EPS);
    assert_eq!(c.align_line, Some(0.0));
    // Range is padded by 1/16 before and 1/10 after the 617 s span.
    let span = span(&p);
    let (lo, hi) = c.auto_time_limits().expect("auto time on by default");
    assert!((lo + span / 16.0).abs() < 1e-9);
    assert!((hi - span * 1.1).abs() < 1e-9);
}

#[test]
fn time_shifted_copy_aligns_to_charge() {
    let p = fixture();
    let shifted = time_shifted(&p, 100.0);
    let mut c = comparison(CompareSettings::default());
    add(&mut c, &p, "a.alog");
    add(&mut c, &shifted, "b.alog");
    c.realign();
    let (top, other) = (&c.profiles[0], &c.profiles[1]);
    assert!(other.aligned);
    // Its CHARGE sits 100 s later on the raw axis, so the offset is 100 s larger.
    assert!((other.timeoffset - (top.timeoffset + 100.0)).abs() < EPS);
    assert!((other.min_time - 0.0).abs() < EPS);
    assert!((other.max_time - span(&p)).abs() < EPS);
}

#[test]
fn time_shifted_copy_aligns_to_drop_and_tp() {
    let p = fixture();
    let shifted = time_shifted(&p, 100.0);
    let mut c = comparison(CompareSettings { align_event: 7, ..CompareSettings::default() });
    add(&mut c, &p, "a.alog");
    add(&mut c, &shifted, "b.alog");
    c.realign();
    // Top's DROP lands at 617 s on the aligned axis; the shifted copy's DROP must too.
    assert!((c.align_line.unwrap() - span(&p)).abs() < EPS);
    let other = &c.profiles[1];
    assert!((other.timeoffset - (shifted.timex()[1451] - span(&p))).abs() < EPS);

    let mut c = comparison(CompareSettings { align_event: 1, ..CompareSettings::default() });
    add(&mut c, &p, "a.alog");
    add(&mut c, &shifted, "b.alog");
    c.realign();
    assert!((c.align_line.unwrap() - 50.0).abs() < EPS, "TP reference is 50 s");
    // The shifted TP sits at its CHARGE + 50 s, so its offset is its CHARGE time.
    assert!((c.profiles[1].timeoffset - shifted.timex()[834]).abs() < EPS);
}

#[test]
fn unreachable_reference_hides_line_and_keeps_others() {
    let p = fixture();
    let mut c = comparison(CompareSettings { align_event: 3, ..CompareSettings::default() });
    add(&mut c, &p, "a.alog");
    c.realign();
    assert!(c.align_line.is_some(), "FCs is set, so the line is visible");
    // Without FCs on the top profile, the reference is missing and the line is hidden.
    let mut no_fcs = fixture();
    no_fcs.set("timeindex", Value::List(vec![Value::Int(834), Value::Int(1092), Value::Int(0), Value::Int(0), Value::Int(0), Value::Int(0), Value::Int(1451), Value::Int(0)]));
    let mut c = comparison(CompareSettings { align_event: 3, ..CompareSettings::default() });
    add(&mut c, &no_fcs, "n.alog");
    c.realign();
    assert_eq!(c.align_line, None);
}

// ---- events, phases and RoR

#[test]
fn main_events_follow_timeindex_order() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    let i = add(&mut c, &p, "p.alog");
    let rp = &c.profiles[i];
    let times: Vec<Option<f64>> = rp.events.iter().map(|e| e.time).collect();
    let timex = &rp.timex;
    assert_eq!(
        times,
        vec![Some(timex[834]), Some(timex[1092]), Some(timex[1352]), None, None, None, Some(timex[1451])]
    );
    assert!(rp.events[3].et.is_none());
}

#[test]
fn special_event_values_are_mapped_to_the_temperature_scale() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    let i = add(&mut c, &p, "p.alog");
    let rp = &c.profiles[i];
    // Event at index 836, type 1, raw value 7.0: external value 60, scaled by (150 - 0) / 100 = 1.5.
    let (t, v) = rp.special_events[1][0];
    assert!((t - rp.timex[836]).abs() < EPS);
    assert!((v - 90.0).abs() < EPS);
    // Each lane ends at DROP with its last value.
    let lane = &rp.special_events[1];
    assert_eq!(lane.last().unwrap().0, rp.timex[1451]);
}

#[test]
fn phase_rows_match_the_profile_phases() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    add(&mut c, &p, "p.alog");
    let rows = c.phase_rows();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    let computed = p.computed();
    // Raw timestamps, as getPhasesData uses them; computed() rounds to whole seconds.
    assert!((row.total - span(&p)).abs() < EPS);
    assert!((row.total - computed.totaltime.unwrap()).abs() < 1e-3);
    assert!((row.phases[0] - computed.dryphasetime.unwrap()).abs() < 1e-3);
    assert!((row.phases[1] - computed.midphasetime.unwrap()).abs() < 1e-3);
    assert!((row.phases[2] - computed.finishphasetime.unwrap()).abs() < 1e-3);
    assert_eq!(row.color, "#1f77b4");
    assert!(row.active && row.aligned);
    assert!((row.bt[2] - p.temp2()[1451]).abs() < EPS);
}

#[test]
fn hidden_profiles_drop_out_of_phase_rows_and_axis_limits() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    add(&mut c, &p, "a.alog");
    add(&mut c, &time_shifted(&p, 300.0), "b.alog");
    c.realign();
    c.profiles[0].visible = false;
    assert_eq!(c.phase_rows().len(), 1);
    c.profiles[1].visible = false;
    assert_eq!(c.auto_time_limits(), None);
}

#[test]
fn delta_axis_top_is_truncated_max_plus_one() {
    let p = fixture();
    let settings = CompareSettings { auto_delta_et: true, ..CompareSettings::default() };
    let mut c = comparison(settings);
    add(&mut c, &p, "p.alog");
    c.realign();
    c.curve_visibility[2] = true;
    let top = c.delta_axis_top().expect("RoR maximum is positive");
    let expected = c.profiles[0].max_delta_et as i64 + 1;
    assert_eq!(top, expected);
    assert!(c.profiles[0].max_delta_et > 0.0);
    // With both RoR curves hidden, no maximum is used.
    c.curve_visibility[2] = false;
    c.curve_visibility[3] = false;
    assert_eq!(c.delta_axis_top(), None);
}

#[test]
fn bbp_only_mode_has_no_delta_curve() {
    let p = fixture();
    let settings = CompareSettings { compare_roast: false, compare_bbp: true, ..CompareSettings::default() };
    let mut c = comparison(settings);
    let i = add(&mut c, &p, "p.alog");
    let rp: &RoastProfile = &c.profiles[i];
    assert!(rp.delta1.iter().all(Option::is_none));
    assert!(rp.delta2.iter().all(Option::is_none));
    assert!(rp.stemp2[..834].iter().all(Option::is_some), "BBP keeps the pre-charge part");
}

// ---- tooltip

#[test]
fn tooltip_lists_file_and_metadata() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    let i = add(&mut c, &p, "/data/profile1.alog");
    let text = c.tooltip(&c.profiles[i]);
    assert!(text.starts_with("profile1.alog\n-\n"), "{text}");
    assert!(text.contains("2025-05-30, 17:32"), "{text}");
    assert!(text.contains("2000g"), "{text}");
    assert!(text.contains("-14.1%"), "{text}");
    assert!(text.contains("192C*min"), "{text}");
}

#[test]
fn recompute_after_settings_change_keeps_profile_count() {
    let p = fixture();
    let mut c = comparison(CompareSettings::default());
    add(&mut c, &p, "p.alog");
    c.settings.curve_filter = 15;
    c.recompute();
    assert_eq!(c.profiles.len(), 1);
    assert_eq!(c.profiles[0].stemp2.len(), c.profiles[0].timex.len());
}

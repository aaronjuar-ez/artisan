use artisan_devices::simulator::{SimulatorDevice, SimulatorProfile};
use artisan_devices::{ChannelPair, ManualClock};
use artisan_profile::Profile;
use artisan_recorder::{ExtraDeviceMath, MathFormula, Recorder, RecorderSettings, TempMode};
use serde_json::Value;
#[test]
fn maxdiff() {
    let p = Profile::load(format!("{}/../../../src/test/data/profile1.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let fx: Value = serde_json::from_str(include_str!("fixtures/math_reference.json")).unwrap();
    let mut worst = 0.0f64;
    for sc in fx["scenarios"].as_array().unwrap() {
        let st = &sc["settings"];
        let mut s = RecorderSettings::new(TempMode::C, 1.0);
        s.auto_charge = false; s.auto_drop = false; s.auto_dry = false; s.auto_fcs = false;
        s.drop_duplicates = st["drop_duplicates"].as_bool().unwrap();
        s.drop_spikes = st["drop_spikes"].as_bool().unwrap();
        s.et_function = MathFormula::new(st["et_function"].as_str().unwrap());
        s.bt_function = MathFormula::new(st["bt_function"].as_str().unwrap());
        s.delta_et_function = MathFormula::new(st["delta_et_function"].as_str().unwrap());
        s.delta_bt_function = MathFormula::new(st["delta_bt_function"].as_str().unwrap());
        let kinds: Vec<String> = sc["extra_devices"].as_array().unwrap().iter().map(|d| d["readings"].as_str().unwrap().to_string()).collect();
        s.extra_math = sc["extra_devices"].as_array().unwrap().iter().map(|d| ExtraDeviceMath {
            virtual_device: d["readings"] == "virtual",
            expression1: MathFormula::new(d["expression1"].as_str().unwrap()),
            expression2: MathFormula::new(d["expression2"].as_str().unwrap()),
        }).collect();
        let sim = SimulatorProfile { timex: p.timex(), temp1: p.temp1(), temp2: p.temp2(), ..Default::default() };
        let clock = ManualClock::new();
        let dev = SimulatorDevice::new(&sim, Box::new(clock.clone()), 1.0).unwrap();
        let mut rec = Recorder::new(Box::new(dev), Box::new(clock.clone()), s);
        rec.start_recording().unwrap();
        let (tx, t1, t2) = (p.timex(), p.temp1(), p.temp2());
        for k in 0..tx.len() {
            let ex: Vec<ChannelPair> = kinds.iter().map(|kd| if kd == "virtual" { ChannelPair{first:Some(1.0),second:Some(1.0)} } else { ChannelPair{first:Some(50.0+0.02*k as f64), second:Some(80.0-0.01*k as f64)} }).collect();
            rec.push_sample(tx[k], Some(t1[k]), Some(t2[k]), &ex);
        }
        let e = &sc["expect"];
        let mut d = |got: &[f64], want: &Value| { for (g, w) in got.iter().zip(want.as_array().unwrap()) { worst = worst.max((g - w.as_f64().unwrap()).abs()); } };
        d(rec.et_readings(), &e["et"]);
        d(rec.bt_readings(), &e["bt"]);
        for j in 0..kinds.len() { let (a, b) = rec.extra_readings(j).unwrap(); d(a, &e["extra1"][j]); d(b, &e["extra2"][j]); }
        println!("{}: running worst {:e}", sc["name"], worst);
    }
    println!("WORST {worst:e}");
}

use artisan_ffi::*;
#[test]
fn print_numbers() {
    let p = RoastProfile::from_file(format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let a = p.analyze(default_analysis_settings());
    println!("STATS {:?}", a.statistics);
    for ph in &a.phases { println!("PHASE {:?}", ph); }
    for e in &a.events { println!("EVENT {:?}", e); }
    let s = p.summary(); println!("SUM {:?}", s);
    let rec = RoastRecorder::new("x".into(), TempUnit::Celsius);
    let sim = SimulatorDevice::new(TempUnit::Celsius, 1);
    for t in 0..=700u32 { let x = sim.sample(t as f64); rec.push_sample(t as f64, x.et, x.bt, default_analysis_settings()); }
    for (t,k) in [(30.0,EventKind::Charge),(330.0,EventKind::DryEnd),(570.0,EventKind::FcStart),(690.0,EventKind::Drop)] { let _=t; let _=k; }
    let s2 = sim.sample(330.0); println!("SIM330 {:?}", s2);
    let s3 = sim.sample(240.0); println!("SIM240 {:?}", s3);
}

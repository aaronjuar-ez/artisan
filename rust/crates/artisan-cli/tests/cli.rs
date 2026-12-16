use std::process::Command;

fn sample() -> String {
    format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn info_prints_title_and_events() {
    let out = Command::new(env!("CARGO_BIN_EXE_artisan")).args(["info", &sample()]).output().unwrap();
    assert!(out.status.success());
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("Guji Shakiso"));
    assert!(s.contains("CHARGE"));
    assert!(s.contains("DROP"));
}

#[test]
fn convert_alog_json_alog_round_trips_data() {
    let dir = std::env::temp_dir().join(format!("artisan-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let json = dir.join("p.json");
    let bin = env!("CARGO_BIN_EXE_artisan");
    assert!(Command::new(bin).args(["convert", &sample(), json.to_str().unwrap()]).status().unwrap().success());
    let a = artisan_profile::Profile::load(sample()).unwrap();
    let b = artisan_profile::Profile::load(&json).unwrap();
    assert_eq!(a.timex(), b.timex());
    assert_eq!(a.temp2(), b.temp2());
    assert_eq!(a.title(), b.title());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn csv_matches_python_export_except_issue_2233_rows() {
    let out = Command::new(env!("CARGO_BIN_EXE_artisan")).args(["csv", &sample()]).output().unwrap();
    assert!(out.status.success());
    let ours = String::from_utf8(out.stdout).unwrap();
    let path = format!("{}/../../../src/test/data/profile1.csv", env!("CARGO_MANIFEST_DIR"));
    let reference = std::fs::read_to_string(path).unwrap();
    let differing = ours.lines().zip(reference.lines()).filter(|(a, b)| a != b).count();
    assert_eq!(ours.lines().count(), reference.lines().count());
    assert_eq!(differing, 6, "only the six pre-fix MM:60 rows may differ");
}

#[test]
fn info_shows_phases() {
    let out = Command::new(env!("CARGO_BIN_EXE_artisan")).args(["info", &sample()]).output().unwrap();
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("Development"));
}

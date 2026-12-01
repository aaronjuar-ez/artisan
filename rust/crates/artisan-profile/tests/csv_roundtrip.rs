//! CSV export and import checked against the files the Python app writes.

use artisan_profile::{Profile, ProfileError};

fn data(name: &str) -> String {
    format!(
        "{}/../../../src/test/data/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn read(name: &str) -> String {
    std::fs::read_to_string(data(name)).unwrap()
}

/// Compares CSV text with the reference, allowing exactly the documented difference.
///
/// `profile1.csv` was committed before Artisan commit 98fac1d (Issue #2233), which
/// changed the `Time2` column from `divmod(tx - CHARGE, 60)` to
/// `divmod(floor(tx - CHARGE + 0.5), 60)`. Where the old code printed `MM:60`
/// (within half a second of a whole minute), the current code prints `(MM+1):00`.
/// Every other line must match exactly. Returns the number of tolerated lines.
fn assert_matches_reference(csv: &str, expected: &str) -> usize {
    let got: Vec<&str> = csv.split_inclusive('\n').collect();
    let want: Vec<&str> = expected.split_inclusive('\n').collect();
    assert_eq!(got.len(), want.len(), "line count differs");
    let mut tolerated = 0;
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        if g == w {
            continue;
        }
        let gf: Vec<&str> = g.split('\t').collect();
        let wf: Vec<&str> = w.split('\t').collect();
        let only_time2 = gf.len() == wf.len()
            && gf
                .iter()
                .zip(&wf)
                .enumerate()
                .all(|(c, (a, b))| c == 1 || a == b);
        let time2_rolls = match (gf.get(1), wf.get(1)) {
            (Some(a), Some(b)) => {
                let (mm, ss) = b.split_once(':').unwrap_or(("", ""));
                ss == "60"
                    && a.split_once(':').is_some_and(|(am, as_)| {
                        as_ == "00"
                            && am.parse::<u32>().ok() == mm.parse::<u32>().ok().map(|m| m + 1)
                    })
            }
            _ => false,
        };
        assert!(
            only_time2 && time2_rolls,
            "line {}: unexpected difference\n  rust:   {:?}\n  python: {:?}",
            i + 1,
            g,
            w
        );
        tolerated += 1;
    }
    tolerated
}

#[test]
fn export_matches_python_csv_line_for_line() {
    let p = Profile::load(data("profile1.alog")).unwrap();
    let csv = p.to_artisan_csv().unwrap();
    let tolerated = assert_matches_reference(&csv, &read("profile1.csv"));
    assert_eq!(
        tolerated, 6,
        "expected exactly the six Issue #2233 rows to differ"
    );
}

/// 2025-05-30 17:32:00 read as UTC.
const EPOCH: f64 = 1_748_626_320.0;

#[test]
fn import_python_csv() {
    let p = Profile::from_artisan_csv(&read("profile1.csv")).unwrap();
    assert_eq!(p.timex().len(), 1735);
    assert_eq!(p.timeindex(), [834, 1092, 1352, 0, 0, 0, 1451, 0]);
    assert_eq!(p.mode(), 'C');
    assert_eq!(p.str_field("roastdate"), Some("Fri May 30 2025"));
    assert_eq!(p.str_field("roasttime"), Some("17:32:00"));
    // 2025-05-30 17:32:00 with the local time read as UTC.
    assert_eq!(p.f64_field("roastepoch"), Some(EPOCH));
    assert_eq!(p.timex()[0], 0.0);
    assert_eq!(p.temp2()[834], 185.17943322);
    let names: Vec<_> = p.get("extraname1").unwrap().as_str_vec().unwrap();
    assert_eq!(names, ["DRUM", "DeltaBTET", "Damper", "BT2", "HT", "SV"]);
    let names2: Vec<_> = p.get("extraname2").unwrap().as_str_vec().unwrap();
    assert_eq!(names2, ["COOL", "mapping", "AT", "", "ET", "Duty"]);
}

#[test]
fn csv_import_then_export_is_identical() {
    let src = read("profile1.csv");
    let p = Profile::from_artisan_csv(&src).unwrap();
    let out = p.to_artisan_csv().unwrap();
    assert_eq!(assert_matches_reference(&out, &src), 6);
}

#[test]
fn export_rejects_profile_without_roast_data() {
    let p = Profile::default();
    assert!(matches!(p.to_artisan_csv(), Err(ProfileError::Format(_))));
}

#[test]
fn import_rejects_bad_date() {
    let err = Profile::from_artisan_csv("Date:xx\tUnit:C\n").unwrap_err();
    assert!(matches!(err, ProfileError::Format(_)));
}

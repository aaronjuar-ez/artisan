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

#[test]
fn repeated_column_names_do_not_overwrite_readings() {
    // Main ET/BT, then two extra devices: one with names repeating "ET"/"BT",
    // one pair sharing "Extra 1"/"Extra 2" with a third device.
    let csv = "Date:30.05.2025\tUnit:C\tCHARGE:\tTP:\tDRYe:\tFCs:\tFCe:\tSCs:\tSCe:\tDROP:\tCOOL:\tTime:17:32\r\n\
Time1\tTime2\tET\tBT\tEvent\tET\tBT\tExtra 1\tExtra 2\tExtra 1\tExtra 2\r\n\
00:00\t\t200.0\t100.0\t\t1.0\t2.0\t3.0\t4.0\t5.0\t6.0\r\n\
00:01\t\t201.0\t101.0\t\t1.5\t2.5\t3.5\t4.5\t5.5\t6.5\r\n";
    let p = Profile::from_artisan_csv(csv).unwrap();
    assert_eq!(p.temp1(), vec![200.0, 201.0], "main ET must not be replaced by the extra 'ET'");
    assert_eq!(p.temp2(), vec![100.0, 101.0]);
    let t1 = p.get("extratemp1").unwrap().as_seq().unwrap();
    let t2 = p.get("extratemp2").unwrap().as_seq().unwrap();
    let col = |v: &artisan_pyliteral::Value| v.as_f64_vec().unwrap();
    assert_eq!(col(&t1[0]), vec![1.0, 1.5]);
    assert_eq!(col(&t2[0]), vec![2.0, 2.5]);
    assert_eq!(col(&t1[1]), vec![3.0, 3.5]);
    assert_eq!(col(&t2[1]), vec![4.0, 4.5]);
    assert_eq!(col(&t1[2]), vec![5.0, 5.5], "third device keeps its own readings");
    assert_eq!(col(&t2[2]), vec![6.0, 6.5]);
}

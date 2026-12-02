//! The `ExtraDev` group of the shipped `.aset` machine files, read and written back by
//! [`ExtraDevices`]. Every key of the group must come back with the value Python wrote.

use artisan_settings::{ExtraDevices, Settings};
use std::path::{Path, PathBuf};

const KEYS: [&str; 16] = [
    "extradevices",
    "extraname1",
    "extraname2",
    "extramathexpression1",
    "extramathexpression2",
    "extradevicecolor1",
    "extradevicecolor2",
    "extraLCDvisibility1",
    "extraLCDvisibility2",
    "extraCurveVisibility1",
    "extraCurveVisibility2",
    "extraDelta1",
    "extraDelta2",
    "extraFill1",
    "extraFill2",
    "devicetablecolumnwidths",
];

fn machine_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            machine_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "aset") {
            out.push(path);
        }
    }
}

fn shipped_files_with_extra_devices() -> Vec<(PathBuf, Settings)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/includes");
    let mut files = Vec::new();
    machine_files(Path::new(root), &mut files);
    files.sort();
    files
        .into_iter()
        .filter_map(|p| {
            let s = Settings::load(&p).ok()?;
            s.contains("ExtraDev/extradevices").then_some((p, s))
        })
        .collect()
}

#[test]
fn shipped_machine_files_have_extra_devices() {
    // Guards the test itself: the shipped tree has many files with an ExtraDev group.
    assert!(shipped_files_with_extra_devices().len() > 50);
}

#[test]
fn extra_device_keys_survive_a_read_and_write_back() {
    // Keys the file has must come back with the same value. Keys it lacks are written with their
    // defaults (the Python default for a missing list is the empty or padded list), so they are
    // checked against those defaults instead.
    let mut mismatches = Vec::new();
    let mut absent = 0;
    for (path, original) in shipped_files_with_extra_devices() {
        let devices = ExtraDevices::from_settings(&original);
        let mut written = original.clone();
        devices.write_settings(&mut written);
        for key in KEYS {
            let full = format!("ExtraDev/{key}");
            if original.contains(&full) {
                if original.value(&full) != written.value(&full) {
                    // Python pads a label list that is shorter than the device list with the default
                    // on load, and writes the padded list back. RM_20_Playone.aset has four devices
                    // and three `extraname2` labels: the fourth is written as "Extra 2".
                    let padded = key == "extraname2"
                        && original.get_str_list(&full, &[]).len() < devices.len()
                        && written.get_str_list(&full, &[]).len() == devices.len()
                        && written.get_str_list(&full, &[])[..original.get_str_list(&full, &[]).len()]
                            == original.get_str_list(&full, &[])[..];
                    if !padded {
                        mismatches.push(format!("{}: {key}", path.display()));
                    }
                }
            } else {
                absent += 1;
                let defaults_ok = match key {
                    "extraDelta1" | "extraDelta2" => written.get_bool_list(&full, &[]).iter().all(|b| !b),
                    "extraFill1" | "extraFill2" => written.get_i64_list(&full, &[]).iter().all(|&v| v == 0),
                    _ => written.get_str_list(&full, &[]).is_empty() && written.get_i64_list(&full, &[]).is_empty(),
                };
                if !defaults_ok {
                    mismatches.push(format!("{}: {key} (absent in file, not a default)", path.display()));
                }
            }
        }
    }
    assert!(mismatches.is_empty(), "{} mismatches:\n{}", mismatches.len(), mismatches.join("\n"));
    assert!(absent > 0);
}

#[test]
fn the_model_round_trips_through_settings_text() {
    for (path, original) in shipped_files_with_extra_devices() {
        let devices = ExtraDevices::from_settings(&original);
        let mut written = Settings::new();
        devices.write_settings(&mut written);
        let again = ExtraDevices::from_settings(&written);
        assert_eq!(devices, again, "{}", path.display());
    }
}

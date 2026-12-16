//! Rubasse CSV importer (port of `artisanlib/rubasse.py`).
//!
//! The Rubasse export has no header names of its own: columns are read by
//! position against a fixed list, and the raw first line is only used for the
//! first-crack and second-crack indexes.

use std::collections::HashMap;
use std::path::Path;

use crate::events::{track, Channel, Label, SpecialEvents, FAN, POWER};
use crate::profile::{bools, flt, floats, int, ints, list, s, strs, Profile};
use crate::util::{encode_local_strict, py_float, py_int};
use crate::{csvio, read_text, ImportError, ImportOptions};

const COLUMNS: [&str; 20] = [
    "time", "BT", "Fan", "Heater", "RoR", "Drum", "Humidity", "ET", "Pressure", "DT", "timeB", "BTB", "FanB",
    "HeaterB", "RoRB", "DrumB", "HumidityB", "ETB", "PressureB", "DTB",
];

/// Reads a Rubasse CSV file. The title is the file name, extension included.
pub fn import_file(path: &Path, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let text = read_text(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    parse(&text, &name, opts)
}

/// Parses the text of a Rubasse CSV file. `file_name` is the base name of the file.
pub fn parse(text: &str, file_name: &str, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let records = csvio::read_rows(text, b',')?;
    let mut rows = records.into_iter();
    let header_row = rows.next().ok_or(ImportError::NoHeader)?;

    let mut fan = Channel::default();
    let mut heater = Channel::default();
    let mut ev = SpecialEvents::default();
    let mut timex: Vec<i64> = Vec::new();
    let (mut temp1, mut temp2) = (Vec::new(), Vec::new());
    let mut extra: [Vec<f64>; 6] = Default::default();
    let mut timeindex: [i64; 8] = [-1, 0, 0, 0, 0, 0, 0, 0];

    for (i, row) in rows.enumerate() {
        let i = i as i64;
        // zip(..., strict=False): pairs stop at the shorter side
        let item: HashMap<&str, &str> =
            COLUMNS.iter().copied().zip(row.iter().map(|v| v.trim())).collect();
        timex.push(i);

        temp1.push(num_or_default(&item, "ET"));
        temp2.push(num_or_default(&item, "BT"));
        extra[0].push(num_or_default(&item, "Heater"));
        extra[1].push(num_or_default(&item, "Fan"));
        extra[2].push(num_or_default(&item, "Humidity"));
        extra[3].push(num_or_default(&item, "Pressure"));
        extra[4].push(num_or_default(&item, "Drum"));
        extra[5].push(num_or_default(&item, "DT"));

        // event errors are logged and skipped in the Python code
        if let Some(vf) = item.get("Fan").filter(|v| !v.is_empty()) {
            if let Ok(v) = py_float(vf) {
                let _ = track(&mut fan, &mut ev, FAN, v, i, opts.event_value, Label::Repr);
            }
        }
        if let Some(vh) = item.get("Heater").filter(|v| !v.is_empty()) {
            if let Ok(v) = py_float(vh) {
                let _ = track(&mut heater, &mut ev, POWER, v, i, opts.event_value, Label::Dec0);
            }
        }
    }

    // CHARGE defaults to the first row
    if timeindex[0] == -1 {
        timeindex[0] = 0;
    }
    // FCs and SCs come from the raw header line, columns 19 and 21
    if let Some(v) = header_row.get(19).and_then(|h| py_int(h).ok()) {
        timeindex[2] = v.max(0);
    }
    if let Some(v) = header_row.get(21).and_then(|h| py_int(h).ok()) {
        timeindex[4] = v.max(0);
    }
    // DROP defaults to the last row
    if timeindex[6] == 0 {
        timeindex[6] = (timex.len() as i64 - 1).max(0);
    }

    let mut p = Profile::new();
    p.insert("samplinginterval".into(), flt(1.0));
    p.insert("title".into(), s(encode_local_strict(file_name)));
    p.insert("roastertype".into(), s("Rubase"));
    p.insert("roasterheating".into(), int(3)); // electric
    p.insert("mode".into(), s("C"));
    p.insert("timex".into(), ints(&timex));
    p.insert("temp1".into(), floats(&temp1));
    p.insert("temp2".into(), floats(&temp2));
    p.insert("timeindex".into(), ints(&timeindex));
    p.insert("extradevices".into(), ints(&[25, 25, 25]));
    p.insert("extratimex".into(), list(vec![ints(&timex), ints(&timex), ints(&timex)]));
    p.insert("extraname1".into(), strs(&["{3}", "Moisture", "{1}"]));
    p.insert("extratemp1".into(), list(vec![floats(&extra[0]), floats(&extra[2]), floats(&extra[4])]));
    p.insert("extramathexpression1".into(), strs(&["", "", ""]));
    p.insert("extraname2".into(), strs(&["{0}", "Pressure", "DT"]));
    p.insert("extratemp2".into(), list(vec![floats(&extra[1]), floats(&extra[3]), floats(&extra[5])]));
    p.insert("extramathexpression2".into(), strs(&["", "", ""]));
    p.insert(
        "extraCurveVisibility1".into(),
        bools(&[false, false, false, false, true, true, true, true, true, true]),
    );
    p.insert(
        "extraCurveVisibility2".into(),
        bools(&[false, true, true, false, true, true, true, true, true, true]),
    );
    p.insert("extraDelta1".into(), bools(&[false; 10]));
    p.insert("extraDelta2".into(), bools(&[false; 10]));
    p.insert("extraNoneTempHint1".into(), bools(&[true, true, true]));
    p.insert("extraNoneTempHint2".into(), bools(&[true, true, true]));
    if !ev.is_empty() {
        ev.write_to(&mut p);
        if heater.event_seen || fan.event_seen {
            let etypes: Vec<String> = opts.alt_etypes_default.iter().map(|e| encode_local_strict(e)).collect();
            p.insert("etypes".into(), strs(&etypes));
        }
    }
    Ok(p)
}

/// `float(item[key])`, or -1 when the column is absent or not a number.
fn num_or_default(item: &HashMap<&str, &str>, key: &str) -> f64 {
    item.get(key).and_then(|v| py_float(v).ok()).unwrap_or(-1.0)
}

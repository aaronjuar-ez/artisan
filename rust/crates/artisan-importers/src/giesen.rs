//! Giesen CSV importer (port of `artisanlib/giesen.py`).

use std::collections::HashMap;
use std::path::Path;

use crate::events::{track, Channel, Label, SpecialEvents, DRUM, POWER};
use crate::profile::{floats, flt, ints, list, s, strs, Profile};
use crate::util::{encode_local_strict, py_float, replace_duplicates, PyResult};
use crate::{csvio, file_stem, read_text, ImportError, ImportOptions};

/// Reads a Giesen CSV file. The title is the file stem.
pub fn import_file(path: &Path, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let text = read_text(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    parse(&text, &name, opts)
}

/// Parses the text of a Giesen CSV file. `file_name` supplies the title.
pub fn parse(text: &str, file_name: &str, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let mut rows = csvio::read_rows(text, b',')?.into_iter();
    let header = rows.next().ok_or(ImportError::NoHeader)?;

    let mut speed = Channel::default();
    let mut power = Channel::default();
    let mut ev = SpecialEvents::default();
    let mut timex: Vec<i64> = Vec::new();
    let (mut temp1, mut temp2) = (Vec::new(), Vec::new());
    let (mut extra1, mut extra2, mut extra3, mut extra4) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut timeindex: [i64; 8] = [-1, 0, 0, 0, 0, 0, 0, 0];

    for (n, row) in rows.enumerate() {
        let i = n as i64 + 1;
        if row.len() != header.len() {
            // Python's zip(..., strict=True) raises here and aborts the import
            return Err(ImportError::Value(format!("row {i}: zip() arguments have different lengths")));
        }
        let item: HashMap<&str, &str> = header.iter().map(String::as_str).zip(row.iter().map(|v| v.trim())).collect();

        timex.push(i);
        temp1.push(opt_float(&item, "air")?);
        temp2.push(opt_float(&item, "beans")?);
        if timeindex[0] <= -1 {
            timeindex[0] = i; // CHARGE
        }
        extra1.push(opt_float(&item, "ror")?);
        extra2.push(opt_float(&item, "power")?);
        extra3.push(opt_float(&item, "speed")?);
        extra4.push(opt_float(&item, "pressure")?);

        // event errors are logged and skipped in the Python code
        if let Some(v) = item.get("speed").and_then(|x| py_float(x).ok()) {
            let _ = track(&mut speed, &mut ev, DRUM, v, i, opts.event_value, Label::Dec1);
        }
        if let Some(v) = item.get("power").and_then(|x| py_float(x).ok()) {
            let _ = track(&mut power, &mut ev, POWER, v, i, opts.event_value, Label::Dec0);
        }
    }

    let mut p = Profile::new();
    p.insert("samplinginterval".into(), flt(1.0));
    p.insert("timex".into(), ints(&timex));
    p.insert("temp1".into(), floats(&replace_duplicates(&temp1)));
    p.insert("temp2".into(), floats(&replace_duplicates(&temp2)));
    p.insert("timeindex".into(), ints(&timeindex));
    p.insert("extradevices".into(), ints(&[25, 25]));
    p.insert("extratimex".into(), list(vec![ints(&timex), ints(&timex)]));
    p.insert("extraname1".into(), strs(&["ror", "speed"]));
    p.insert("extratemp1".into(), list(vec![floats(&extra1), floats(&extra3)]));
    p.insert("extramathexpression1".into(), strs(&["", ""]));
    p.insert("extraname2".into(), strs(&["power", "pressure"]));
    p.insert("extratemp2".into(), list(vec![floats(&extra2), floats(&extra4)]));
    p.insert("extramathexpression2".into(), strs(&["", ""]));
    if !ev.is_empty() {
        ev.write_to(&mut p);
        if speed.event_seen || power.event_seen {
            let etypes: Vec<String> = opts.etypes_default.iter().map(|e| encode_local_strict(e)).collect();
            p.insert("etypes".into(), strs(&etypes));
        }
    }
    p.insert("title".into(), s(encode_local_strict(&file_stem(file_name))));
    Ok(p)
}

/// A float column that is optional: missing columns give -1, empty or
/// non-numeric values raise (the Python `float()` is not guarded here).
fn opt_float(item: &HashMap<&str, &str>, key: &str) -> PyResult<f64> {
    match item.get(key) {
        Some(v) => py_float(v),
        None => Ok(-1.0),
    }
}

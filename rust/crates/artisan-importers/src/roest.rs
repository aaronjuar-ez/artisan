//! ROEST CSV importer (port of `extractProfileRoestCSV` in `artisanlib/roest.py`).
//!
//! The network functions of that module (`getRequestToken`, `getMachines`,
//! `selectROESTmachine`) are not ported.

use std::collections::HashMap;
use std::path::Path;

use artisan_pyliteral::{float_repr, Value};

use crate::events::{SpecialEvents, DRUM, FAN, POWER};
use crate::profile::{bools, flt, floats, int, ints, list, s, strs, Profile};
use crate::util::{encode_local_strict, py_float, py_round, PyResult};
use crate::{csvio, read_text, ImportError, ImportOptions};

/// Reads a ROEST CSV file. The title and batch number come from the file name.
pub fn import_file(path: &Path, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let text = read_text(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    parse(&text, &name, opts)
}

/// Parses the text of a ROEST CSV file. `file_name` is the base name of the file.
pub fn parse(text: &str, file_name: &str, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    // Python opens the file with utf-8-sig, which drops a leading byte order mark
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = csvio::read_rows(text, b',')?.into_iter();
    let header: Vec<String> = rows.next().ok_or(ImportError::NoHeader)?.iter().map(|h| h.trim().to_owned()).collect();
    let total_cracks = header.iter().find(|h| h.starts_with("Total cracks")).cloned();

    let mut p = Profile::new();
    p.insert("samplinginterval".into(), flt(1.0));
    p.insert("roastertype".into(), s("ROEST Sample Roaster"));
    p.insert("roastersize".into(), flt(0.1));
    p.insert("roasterheating".into(), int(3)); // electric
    if let Some((title, batch)) = batch_from_file_name(file_name) {
        p.insert("title".into(), s(encode_local_strict(&title)));
        p.insert("roastbatchnr".into(), int(batch));
    }

    let mut ev = SpecialEvents::default();
    let mut fan = Ctl::default();
    let mut drum = Ctl::default();
    let mut heater = Ctl::default();
    let mut timex: Vec<Value> = Vec::new();
    let (mut temp1, mut temp2): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    // extra[k] is Python's extra(k+1); the drum temperature and inlet temperature
    // lists are not kept apart (see the note at Drum temp below)
    let mut extra: [Vec<f64>; 12] = Default::default();
    // CHARGE is -1 until the first row; FCs and DRY are 0 until seen
    let mut timeindex: [i64; 8] = [-1, 0, 0, 0, 0, 0, 0, 0];
    let mut nrows: i64 = 0;

    for (n, row) in rows.enumerate() {
        let i = n as i64;
        nrows = i + 1;
        // zip(header, row, strict=True): a row of another width fails the import
        if row.len() != header.len() {
            return Err(ImportError::Value(format!("row {i}: zip() arguments have different lengths")));
        }
        let item: HashMap<&str, &str> =
            header.iter().map(String::as_str).zip(row.iter().map(|v| v.trim())).collect();

        // time in seconds from milliseconds; the row index when Time is not a number
        timex.push(match item.get("Time").and_then(|t| py_float(t).ok()) {
            Some(t) => flt(t / 1000.0),
            None => int(i),
        });

        temp1.push(opt_float(&item, "Air temp (°C)")?);
        temp2.push(opt_float(&item, "Bean temp (°C)")?);

        // mark CHARGE
        if timeindex[0] < 0 {
            timeindex[0] = i.max(0);
        }
        // mark DRY and FCs. A missing Event column raises KeyError in Python.
        let event = item.get("Event").ok_or_else(|| ImportError::Value("KeyError: 'Event'".into()))?.trim();
        if event == "Yellowing" && timeindex[1] == 0 {
            timeindex[1] = i;
        }
        if event == "Firstcrack" && timeindex[2] == 0 {
            timeindex[2] = i;
        }

        // Drum temp. A missing column appends to extra2, not extra1 (roest.py:271).
        if let Some(raw) = item.get("Drum temp (°C)") {
            extra[0].push(py_float(raw)?);
        } else {
            extra[1].push(-1.0);
        }
        // Inlet temp
        extra[1].push(opt_float(&item, "Inlet temp (°C)")?);
        extra[2].push(opt_float(&item, "Power (%)")?);
        extra[3].push(opt_float(&item, "Fan (%)")?);
        extra[4].push(opt_float(&item, "RPM (RPM)")?);
        extra[5].push(-1.0); // unused (events)
        extra[6].push(-1.0); // unused (cracks)
        extra[7].push(-1.0); // unused (pressure)
        extra[8].push(opt_float(&item, "Exhaust Temp (°C)")?);
        extra[9].push(opt_float(&item, "Target (°C)")?);
        extra[10].push(match &total_cracks {
            Some(name) => match item.get(name.as_str()) {
                Some(raw) => py_float(raw)?,
                None => -1.0,
            },
            None => -1.0,
        });
        extra[11].push(-1.0); // unused

        // control events. Each is guarded by its own try in Python: a bad number or a
        // failed fluctuation drops that row's event only.
        if let Some(v) = item.get("Fan (%)").and_then(|raw| py_float(raw).ok()) {
            let _ = fan_step(&mut fan, &mut ev, i, v);
        }
        if let Some(v) = item.get("RPM (RPM)").and_then(|raw| py_float(raw).ok()) {
            let _ = drum_step(&mut drum, &mut heater, &mut ev, i, v);
        }
        if let Some(v) = item.get("Power (%)").and_then(|raw| py_float(raw).ok()) {
            let _ = heater_step(&mut heater, &mut ev, i, v, opts.event_value);
        }
    }

    // mark DROP: the last row, or 0 when there are none
    timeindex[6] = (nrows - 1).max(0);

    p.insert("mode".into(), s("C"));
    p.insert("timex".into(), list(timex.clone()));
    p.insert("temp1".into(), floats(&temp1));
    p.insert("temp2".into(), floats(&temp2));
    p.insert("timeindex".into(), ints(&timeindex));
    p.insert("extradevices".into(), ints(&[202, 203, 204, 205, 206, 50]));
    p.insert("extratimex".into(), list((0..6).map(|_| list(timex.clone())).collect()));
    p.insert("extraname1".into(), strs(&["DT", "{3}", "{1}", "cracks", "XT", "total cracks"]));
    p.insert(
        "extratemp1".into(),
        list(vec![floats(&extra[0]), floats(&extra[2]), floats(&extra[4]), floats(&extra[6]), floats(&extra[8]), floats(&extra[10])]),
    );
    p.insert("extramathexpression1".into(), strs(&[""; 6]));
    p.insert("extraname2".into(), strs(&["IT", "{0}", "event", "pressure", "target", "Extra 2"]));
    p.insert(
        "extratemp2".into(),
        list(vec![floats(&extra[1]), floats(&extra[3]), floats(&extra[5]), floats(&extra[7]), floats(&extra[9]), floats(&extra[11])]),
    );
    p.insert("extramathexpression2".into(), strs(&[""; 6]));
    p.insert(
        "extraCurveVisibility1".into(),
        bools(&[false, true, false, false, false, true, true, true, true, true]),
    );
    p.insert(
        "extraCurveVisibility2".into(),
        bools(&[true, true, false, false, false, false, true, true, true, true]),
    );
    p.insert("extraDelta1".into(), bools(&[false; 10]));
    p.insert("extraDelta2".into(), bools(&[false; 10]));
    p.insert("extraNoneTempHint1".into(), bools(&[false, true, true, true, false, true]));
    p.insert("extraNoneTempHint2".into(), bools(&[false, true, true, true, false, true]));
    ev.write_to(&mut p); // only when there are events
    let etypes: Vec<String> = opts.alt_etypes_default.iter().map(|e| encode_local_strict(e)).collect();
    p.insert("etypes".into(), strs(&etypes));
    Ok(p)
}

/// The control value state of one channel: Python's `x` and `x_last`.
#[derive(Default)]
struct Ctl {
    cur: Option<f64>,
    last: Option<f64>,
}

/// One fan sample (roest.py:323-348). A flip back removes the last fan event.
fn fan_step(fan: &mut Ctl, ev: &mut SpecialEvents, i: i64, v: f64) -> PyResult<()> {
    if fan.cur != Some(v) {
        if fan.last == Some(v) {
            // just a fluctuation: remove the last added fan event again
            ev.remove_last(FAN)?;
            fan.cur = fan.last;
            fan.last = None;
        } else {
            fan.last = fan.cur;
            fan.cur = Some(v);
            ev.push(i, FAN, flt(v / 10.0 + 1.0), format!("{}%", float_repr(v)));
        }
    } else {
        fan.last = None;
    }
    Ok(())
}

/// One RPM sample, which drives the drum event (roest.py:350-372).
///
/// Python bugs, mirrored: a flip back resets the heater state (`heater = heater_last`,
/// roest.py:362-363), not the drum state, and then appends a new drum event anyway.
fn drum_step(drum: &mut Ctl, heater: &mut Ctl, ev: &mut SpecialEvents, i: i64, v: f64) -> PyResult<()> {
    if drum.cur != Some(v) {
        if drum.last == Some(v) {
            ev.remove_last(DRUM)?;
            heater.cur = heater.last;
            heater.last = None;
        }
        drum.last = drum.cur;
        drum.cur = Some(v);
        ev.push(i, DRUM, flt(v / 10.0 + 1.0), format!("{}%", float_repr(v)));
    } else {
        drum.last = None;
    }
    Ok(())
}

/// One power sample, which drives the heater event (roest.py:369-395). The value goes
/// through the external-to-internal mapping, unlike the fan and drum values.
fn heater_step(
    heater: &mut Ctl,
    ev: &mut SpecialEvents,
    i: i64,
    v: f64,
    event_value: &dyn Fn(i64) -> f64,
) -> PyResult<()> {
    if heater.cur != Some(v) {
        if heater.last == Some(v) {
            ev.remove_last(POWER)?;
            heater.cur = heater.last;
            heater.last = None;
        }
        heater.last = heater.cur;
        heater.cur = Some(v);
        let value = event_value(py_round(v)?);
        ev.push(i, POWER, flt(value), format!("{}%", float_repr(v)));
    } else {
        heater.last = None;
    }
    Ok(())
}

/// `float(item[key])`, or -1 when the column is absent. A bad value raises.
fn opt_float(item: &HashMap<&str, &str>, key: &str) -> PyResult<f64> {
    match item.get(key) {
        Some(v) => py_float(v),
        None => Ok(-1.0),
    }
}

/// Python `re.match(r'([^-]*) - Batch (\d{1,6}).csv', name)`, returning the group
/// texts. The match is anchored at the start only, so text may follow `.csv`.
///
/// The group cannot contain `-`, so the literal `" - Batch "` must start right before
/// the first `-`. `\d` is ASCII here; Python also matches other Unicode digits.
fn batch_from_file_name(name: &str) -> Option<(String, i64)> {
    const LITERAL: [char; 9] = [' ', '-', ' ', 'B', 'a', 't', 'c', 'h', ' '];
    let chars: Vec<char> = name.chars().collect();
    let dash = chars.iter().position(|&c| c == '-')?;
    let start = dash.checked_sub(1)?; // the space before the dash
    if chars.get(start..start + LITERAL.len())? != LITERAL {
        return None;
    }
    let digits_at = start + LITERAL.len();
    let run = chars[digits_at..].iter().take_while(|c| c.is_ascii_digit()).count();
    // \d{1,6} is greedy: try the longest run first, then ".csv" must follow (. is any char)
    for n in (1..=run.min(6)).rev() {
        let after = digits_at + n;
        if chars.get(after + 1..after + 4).is_some_and(|t| t == ['c', 's', 'v']) && after < chars.len() {
            let group: String = chars[..start].iter().collect();
            let digits: String = chars[digits_at..after].iter().collect();
            return Some((group, digits.parse().ok()?));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::batch_from_file_name;

    #[test]
    fn batch_name_and_number() {
        assert_eq!(
            batch_from_file_name("Batch for Glosli - Batch 995.csv"),
            Some(("Batch for Glosli".to_owned(), 995))
        );
        assert_eq!(batch_from_file_name("X - Batch 000012.csv"), Some(("X".to_owned(), 12)));
        // group can be empty
        assert_eq!(batch_from_file_name(" - Batch 1.csv"), Some((String::new(), 1)));
    }

    #[test]
    fn no_title_when_the_name_does_not_match() {
        assert_eq!(batch_from_file_name("roast.csv"), None);
        assert_eq!(batch_from_file_name("A-B - Batch 1.csv"), None); // dash in the name
        assert_eq!(batch_from_file_name("X - Batch 1234567.csv"), None); // more than 6 digits
        assert_eq!(batch_from_file_name("X - Batch .csv"), None);
        assert_eq!(batch_from_file_name("X - Batch 1.txt"), None);
    }

    #[test]
    fn trailing_text_after_csv_is_allowed() {
        assert_eq!(batch_from_file_name("X - Batch 7.csv.bak"), Some(("X".to_owned(), 7)));
    }
}

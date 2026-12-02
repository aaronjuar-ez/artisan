//! Stronghold XLSX importer (port of `extractProfileStrongholdXLSX` in
//! `artisanlib/stronghold.py`).
//!
//! The first sheet is read with the Cropster workbook reader (`calamine`). Python
//! keeps integer cells as ints; here they are floats, which the lib docs allow.
//! Stronghold has no flavor labels, so there is no `*_with_flavors` variant.

use std::collections::HashMap;
use std::path::Path;

use artisan_pyliteral::Value;

use crate::cropster::{self, Cell, Sheet, Workbook};
use crate::profile::{bools, flt, floats, int, ints, list, s, strs, Profile};
use crate::util::{encode_local_strict, py_float, py_round, raise, string_to_seconds, PyResult};
use crate::{file_stem, ImportError, ImportOptions};

/// Control columns that become special events, with their Artisan event type.
const EVENT_COLUMNS: [(&str, i64); 5] =
    [("DrumHeater", 0), ("DrumSpeed", 1), ("Halogen", 2), ("Air", 3), ("Blower", 4)];

/// Machine layout chosen by the header width.
struct Layout {
    machine: &'static str,
    /// `None` keeps Python's initial `0` (int) for the size (S8X/S9X).
    machine_size: Option<f64>,
    /// Data key of each column; `""` marks a column whose data is ignored.
    keys: &'static [&'static str],
}

fn layout(ncols: usize) -> Option<Layout> {
    Some(match ncols {
        9 => Layout {
            machine: "S7 Pro",
            machine_size: Some(0.85),
            keys: &["Time", "ET", "BT", "IT", "", "Air", "Halogen", "DrumSpeed", "Note"],
        },
        10 => Layout {
            machine: "S2",
            machine_size: Some(0.25),
            keys: &["Time", "ET", "BT", "IT", "", "", "Air", "Halogen", "DrumSpeed", "Note"],
        },
        12 => Layout {
            machine: "S7 ProX",
            machine_size: Some(0.85),
            keys: &["Time", "ET", "BT", "DT", "IT", "", "", "Air", "Halogen", "DrumHeater", "DrumSpeed", "Note"],
        },
        13 => Layout {
            machine: "S8X/S9X",
            machine_size: None,
            keys: &[
                "Time", "ET", "BT", "DT", "IT", "", "", "Air", "Halogen", "DrumHeater", "DrumSpeed", "Blower", "Note",
            ],
        },
        _ => return None,
    })
}

/// Reads a Stronghold XLSX file. The title is the file stem.
pub fn import_file(path: &Path, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let book = cropster::read_workbook(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    parse_workbook(&book, &name, opts)
}

/// Parses a Stronghold workbook. The first sheet is used. `file_name` supplies the title.
pub fn parse_workbook(book: &Workbook, file_name: &str, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let sheet = book
        .sheets()
        .first()
        .ok_or_else(|| ImportError::Value("IndexError: list index out of range".into()))?;
    parse_sheet(sheet, file_name, opts)
}

fn parse_sheet(sheet: &Sheet, file_name: &str, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let mut res = Profile::new();
    res.insert("roastertype".into(), s("Stronghold"));
    res.insert("roasterheating".into(), int(3)); // electric

    let rows = sheet.rows();
    // the machine is told by the width of the header row; an unknown width leaves the defaults
    let Some(layout) = rows.first().and_then(|header| layout(header.len())) else {
        return Ok(res);
    };

    // extract data: a row whose Time cannot be parsed is skipped as a whole
    let mut timex: Vec<i64> = Vec::new();
    let mut cols: HashMap<&str, Vec<&Cell>> = HashMap::new();
    // every key exists in Python even with no rows, so each gets a (possibly empty) list
    for key in layout.keys.iter().skip(1).filter(|k| !k.is_empty()) {
        cols.entry(*key).or_default();
    }
    for row in &rows[1..] {
        let Ok(seconds) = time_seconds(&row[0]) else {
            continue;
        };
        timex.push(seconds);
        for (i, key) in layout.keys.iter().enumerate().skip(1) {
            if !key.is_empty() {
                cols.entry(*key).or_default().push(&row[i]);
            }
        }
    }

    // convert data
    let tx_len = timex.len();
    res.insert("title".into(), s(encode_local_strict(&file_stem(file_name))));
    res.insert("roastertype".into(), s(layout.machine));
    res.insert("roastersize".into(), layout.machine_size.map_or_else(|| int(0), flt));
    res.insert("timex".into(), ints(&timex));
    res.insert("mode".into(), s("C"));

    // CHARGE is 0, DROP is the last row, FC is the first "1st" in the Note column
    let mut timeindex = [0, 0, 0, 0, 0, 0, (tx_len as i64 - 1).max(0), 0];
    if let Some(note) = column(&cols, "Note", tx_len) {
        if let Some(pos) = note.iter().position(|c| matches!(c, Cell::Text(t) if t == "1st")) {
            timeindex[2] = pos as i64;
        }
    }
    res.insert("timeindex".into(), ints(&timeindex));

    // ET/BT. A missing ET writes -1 to temp2 instead of temp1 (stronghold.py:119). Every
    // layout has an ET column, so the branch never runs on real files.
    match column(&cols, "ET", tx_len) {
        Some(et) => res.insert("temp1".into(), list(et.iter().map(|c| raw_value(c)).collect())),
        None => res.insert("temp2".into(), floats(&vec![-1.0; tx_len])),
    };
    match column(&cols, "BT", tx_len) {
        Some(bt) => res.insert("temp2".into(), list(bt.iter().map(|c| raw_value(c)).collect())),
        None => res.insert("temp2".into(), floats(&vec![-1.0; tx_len])),
    };

    res.insert("extradevices".into(), ints(&[25])); // one extra virtual device
    res.insert("extraname1".into(), strs(&["IT"]));
    res.insert("extraname2".into(), strs(&["DT"]));
    res.insert("extratimex".into(), list(vec![ints(&timex)]));
    let it = match column(&cols, "IT", tx_len) {
        Some(c) => floats(&c.iter().map(|x| float_cell(x)).collect::<PyResult<Vec<f64>>>()?),
        None => floats(&vec![-1.0; tx_len]),
    };
    res.insert("extratemp1".into(), list(vec![it]));
    let dt = match column(&cols, "DT", tx_len) {
        Some(c) => floats(&c.iter().map(|x| float_cell(x)).collect::<PyResult<Vec<f64>>>()?),
        None => floats(&vec![-1.0; tx_len]),
    };
    res.insert("extratemp2".into(), list(vec![dt]));
    res.insert("extramathexpression1".into(), strs(&[""]));
    res.insert("extramathexpression2".into(), strs(&[""]));
    res.insert("extraNoneTempHint1".into(), bools(&[false])); // apply temperature conversion
    res.insert("extraNoneTempHint2".into(), bools(&[false]));
    res.insert("extraLCDvisibility1".into(), bools(&[true]));
    res.insert("extraLCDvisibility2".into(), bools(&[true]));
    res.insert("extraCurveVisibility1".into(), bools(&[true]));
    res.insert("extraCurveVisibility2".into(), bools(&[true]));
    res.insert("extraDelta1".into(), bools(&[false]));
    res.insert("extraDelta2".into(), bools(&[false]));

    // events: (tx index, event type, value * 10). Python sorts them by index, stably.
    let mut events: Vec<(usize, i64, f64)> = Vec::new();
    for (name, nr) in EVENT_COLUMNS {
        if let Some(col) = column(&cols, name, tx_len) {
            let mut last_value = -1.0; // Python's initial -1: a first sample of -1 is no event
            for (i, c) in col.iter().enumerate() {
                if let Some(v) = numeric(c) {
                    if v != last_value {
                        events.push((i, nr, v * 10.0));
                    }
                    last_value = v;
                }
            }
        }
    }
    events.sort_by_key(|e| e.0);

    let mut values = Vec::with_capacity(events.len());
    for (_, _, v) in &events {
        values.push(flt((opts.event_value)(py_round(*v)?)));
    }
    res.insert("specialevents".into(), ints(&events.iter().map(|e| e.0 as i64).collect::<Vec<_>>()));
    res.insert("specialeventstype".into(), ints(&events.iter().map(|e| e.1).collect::<Vec<_>>()));
    res.insert("specialeventsvalue".into(), list(values));
    res.insert("specialeventsStrings".into(), strs(&vec![""; events.len()]));

    // etypes: the first entry becomes "<second>HS" (stronghold.py:166-167). Python raises
    // with fewer than two entries, after the list is set, so the list is then left alone.
    let mut etypes: Vec<String> = opts.alt_etypes_default.iter().map(|e| encode_local_strict(e)).collect();
    if etypes.len() >= 2 {
        etypes[0] = format!("{}HS", etypes[1]);
    }
    res.insert("etypes".into(), strs(&etypes));

    Ok(res)
}

/// The data of a key, when it has one value per kept row (Python's `len(...) == tx_len`).
fn column<'a>(cols: &'a HashMap<&str, Vec<&'a Cell>>, key: &str, tx_len: usize) -> Option<&'a Vec<&'a Cell>> {
    cols.get(key).filter(|c| c.len() == tx_len)
}

/// `stringtoseconds(str(value))`. Only text can parse: Python's `str()` of a number,
/// a bool, a date or an empty cell has no `:` or `h` separator.
fn time_seconds(c: &Cell) -> PyResult<i64> {
    match c {
        Cell::Text(t) => string_to_seconds(t),
        _ => raise("not a properly formatted time string"),
    }
}

/// The cell value as Python's openpyxl gives it: empty is `None`, error codes are
/// their text (`#DIV/0!`), and a date keeps its serial number (Python gives a datetime).
fn raw_value(c: &Cell) -> Value {
    match c {
        Cell::Empty => Value::None,
        Cell::Text(t) => Value::Str(t.clone()),
        Cell::Number(f) => Value::Float(*f),
        Cell::Bool(b) => Value::Bool(*b),
        Cell::Date { serial, .. } => Value::Float(*serial),
        Cell::Error(code) => Value::Str(error_text(*code).to_owned()),
    }
}

/// A numeric cell for event tracking: Python's `isinstance(v, (int, float))`, which
/// also takes bools.
fn numeric(c: &Cell) -> Option<f64> {
    match c {
        Cell::Number(f) => Some(*f),
        Cell::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Python `float(cell)` for the IT and DT columns. Empty and error cells raise, and the
/// import fails (stronghold.py:127-135 is outside the per-row try).
fn float_cell(c: &Cell) -> PyResult<f64> {
    match c {
        Cell::Number(f) => Ok(*f),
        Cell::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Cell::Text(t) => py_float(t),
        _ => raise("float() argument must be a string or a real number"),
    }
}

/// The text openpyxl returns for an error cell, from its xlrd code.
fn error_text(code: i64) -> &'static str {
    match code {
        0x07 => "#DIV/0!",
        0x0F => "#VALUE!",
        0x17 => "#REF!",
        0x1D => "#NAME?",
        0x24 => "#NUM!",
        0x2A => "#N/A",
        _ => "#NULL!",
    }
}

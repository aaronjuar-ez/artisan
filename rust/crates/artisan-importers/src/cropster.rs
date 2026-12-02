//! Cropster XLS/XLSX roast export importer (port of `artisanlib/cropster.py`).
//!
//! The workbook is read with `calamine`, so both `.xls` and `.xlsx` files are
//! accepted. The Python importer uses xlrd 2.0.2, which reads `.xls` only; the
//! `.xlsx` path has no Python counterpart and is checked against the `.xls` output
//! of the same content.
//!
//! The Python function is followed statement by statement, including its partial
//! results: each `try` block in Python keeps what it wrote before it failed, and
//! an exception outside any `try` ends the import with an error. Translation
//! tables are generated from the Python source into `cropster/tables.rs`.
//!
//! # Differences from the Python importer
//!
//! - The sheet names of the workbook are compared as in Python, but a `Workbook`
//!   is read eagerly from the file. Cell and sheet access that raises `IndexError`
//!   in xlrd raises here too, through the same code paths.
//! - Sheet shape: xlrd sizes a sheet from its used cells. calamine's used range is
//!   used here, starting at A1 (as xlrd does). Cells with only formatting may
//!   differ.
//! - Dates: calamine converts serial numbers in the 1904 system itself. For a
//!   numeric (not date-formatted) cell read as a date through the fallback
//!   `row1[7]`, the 1900 system is assumed, because calamine does not expose the
//!   workbook's date system. xlrd would use the file's `datemode`.
//! - Error cells (`#DIV/0!` and friends) carry the xlrd error code, so `float()`
//!   and `str()` give the same values as xlrd.
//! - The importer does not set `title`: the Python extractor does not set it either.
//! - Flavor labels are a parameter (`parse_workbook_with_flavors`,
//!   `import_file_with_flavors`); the default is the English Artisan label set
//!   (`DEFAULT_FLAVOR_LABELS`), which the Python caller passes from the user's settings.
//! - The Python code writes `log` messages on errors it catches. This port has no
//!   logger and skips such errors silently.
//! - The "Comments" sheet is always the sheet at index 1, as in Python. The
//!   `Comments` name lookup in Python is a no-op and is not ported.
//! - Python's `dict` for `res` keeps insertion order; the `Profile` keeps it too,
//!   but key order is not significant to Artisan.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use artisan_pyliteral::{float_repr, Value};
use calamine::{open_workbook_auto, CellErrorType, Data, Range, Reader};
use chrono::{Days, NaiveDate, NaiveDateTime, TimeDelta, Timelike};

use crate::datetime::local_from_naive;
use crate::profile::{floats, flt, int, ints, list, s, set_roast_date, strs, Profile};
use crate::util::{encode_local_strict, py_float, py_int, py_round, PyResult, Raise};
use crate::{ImportError, ImportOptions};

mod tables;

use tables::*;

/// The English default flavor labels (the `artisanflavordefaultlabels` of Artisan).
pub const DEFAULT_FLAVOR_LABELS: &[&str] = &[
    "Acidity",
    "Aftertaste",
    "Clean Cup",
    "Head",
    "Fragrance",
    "Sweetness",
    "Aroma",
    "Balance",
    "Body",
];

/// An xlrd-style cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// Empty cell: `xlrd` value `''`.
    Empty,
    Text(String),
    /// Plain number (xlrd `XL_CELL_NUMBER`).
    Number(f64),
    Bool(bool),
    /// A date-formatted number (xlrd `XL_CELL_DATE`). `serial` is the raw Excel
    /// serial; `naive` is its local date-time rounded to whole seconds, or `None` when
    /// xlrd would raise for it.
    Date { serial: f64, naive: Option<NaiveDateTime> },
    /// An error value, with xlrd's error code.
    Error(i64),
}

impl Cell {
    /// A date cell from an Excel serial in the 1900 (`date_1904 = false`) or 1904 system.
    pub fn date(serial: f64, date_1904: bool) -> Cell {
        Cell::Date { serial, naive: xl_serial_to_naive(serial, date_1904) }
    }
}

/// `xlrd.xldate_as_tuple`, as a naive date-time. Zero and negative serials give `None`.
pub fn xl_serial_to_naive(xldate: f64, date_1904: bool) -> Option<NaiveDateTime> {
    if xldate <= 0.0 || !xldate.is_finite() {
        return None;
    }
    let mut xldays = xldate.floor() as i64;
    let frac = xldate - xldays as f64;
    let mut seconds = py_round(frac * 86400.0).ok()?;
    if seconds == 86400 {
        seconds = 0;
        xldays += 1;
    }
    let base = if date_1904 {
        NaiveDate::from_ymd_opt(1904, 1, 1)?
    } else if xldays < 61 {
        NaiveDate::from_ymd_opt(1899, 12, 31)?
    } else {
        NaiveDate::from_ymd_opt(1899, 12, 30)?
    };
    let day = base.checked_add_days(Days::new(u64::try_from(xldays).ok()?))?;
    day.and_hms_opt(0, 0, 0)?.checked_add_signed(TimeDelta::seconds(seconds))
}

/// A sheet with xlrd's layout: rows padded to `ncols`, the first row is row 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    name: String,
    rows: Vec<Vec<Cell>>,
    ncols: usize,
}

impl Sheet {
    /// Builds a sheet. Ragged rows are padded with empty cells to the widest row.
    pub fn new(name: impl Into<String>, mut rows: Vec<Vec<Cell>>) -> Sheet {
        let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
        for row in &mut rows {
            row.resize(ncols, Cell::Empty);
        }
        Sheet { name: name.into(), rows, ncols }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The rows, each padded to the sheet width; row 0 is the first row.
    pub(crate) fn rows(&self) -> &[Vec<Cell>] {
        &self.rows
    }

    fn nrows(&self) -> usize {
        self.rows.len()
    }

    fn ncols(&self) -> usize {
        self.ncols
    }

    fn row(&self, rowx: usize) -> PyResult<&[Cell]> {
        self.rows.get(rowx).map(Vec::as_slice).ok_or_else(|| index_error(rowx))
    }

    fn cell(&self, rowx: usize, colx: usize) -> PyResult<&Cell> {
        self.rows
            .get(rowx)
            .and_then(|r| r.get(colx))
            .ok_or_else(|| index_error((rowx, colx)))
    }

    /// `sheet.col(colx)`: a column, or an `IndexError` when `colx` is out of range.
    fn col(&self, colx: usize) -> PyResult<Vec<&Cell>> {
        if self.nrows() == 0 {
            return Ok(Vec::new());
        }
        if colx >= self.ncols {
            return Err(index_error(colx));
        }
        Ok(self.rows.iter().map(|r| &r[colx]).collect())
    }
}

/// A workbook: its sheets in file order.
#[derive(Debug, Clone, PartialEq)]
pub struct Workbook {
    sheets: Vec<Sheet>,
}

impl Workbook {
    pub fn new(sheets: Vec<Sheet>) -> Workbook {
        Workbook { sheets }
    }

    pub fn sheets(&self) -> &[Sheet] {
        &self.sheets
    }

    fn sheet(&self, idx: usize) -> PyResult<&Sheet> {
        self.sheets.get(idx).ok_or_else(|| index_error(idx))
    }
}

fn index_error(what: impl std::fmt::Debug) -> Raise {
    Raise(format!("IndexError: {what:?}"))
}

/// Reads a `.xls` or `.xlsx` workbook into xlrd-style sheets.
pub fn read_workbook(path: &Path) -> Result<Workbook, ImportError> {
    // open the file first, so that a missing file is an I/O error and not a format error
    std::fs::File::open(path).map_err(|source| ImportError::Io { path: path.to_path_buf(), source })?;
    let mut book = open_workbook_auto(path).map_err(|e| match e {
        calamine::Error::Io(source) => ImportError::Io { path: path.to_path_buf(), source },
        other => ImportError::Value(format!("cannot read {}: {other}", path.display())),
    })?;
    let names = book.sheet_names();
    let mut sheets = Vec::with_capacity(names.len());
    for name in names {
        let range = book
            .worksheet_range(&name)
            .map_err(|e| ImportError::Value(format!("cannot read sheet {name:?}: {e}")))?;
        sheets.push(sheet_from_range(name, &range));
    }
    Ok(Workbook::new(sheets))
}

fn sheet_from_range(name: String, range: &Range<Data>) -> Sheet {
    let Some((r0, c0)) = range.start() else {
        return Sheet::new(name, Vec::new());
    };
    let Some((r1, c1)) = range.end() else {
        return Sheet::new(name, Vec::new());
    };
    let (nrows, ncols) = (r1 as usize + 1, c1 as usize + 1);
    let mut rows = vec![vec![Cell::Empty; ncols]; nrows];
    for (r, c, data) in range.cells() {
        let (ar, ac) = (r + r0 as usize, c + c0 as usize);
        rows[ar][ac] = cell_from_data(data);
    }
    Sheet::new(name, rows)
}

fn cell_from_data(data: &Data) -> Cell {
    match data {
        Data::Empty => Cell::Empty,
        Data::String(t) | Data::DateTimeIso(t) | Data::DurationIso(t) => Cell::Text(t.clone()),
        Data::Float(f) => Cell::Number(*f),
        Data::Int(i) => Cell::Number(*i as f64),
        Data::Bool(b) => Cell::Bool(*b),
        Data::DateTime(d) => {
            let naive = d.as_datetime().and_then(round_to_second);
            Cell::Date { serial: d.as_f64(), naive }
        }
        Data::Error(e) => Cell::Error(error_code(e)),
    }
}

/// xlrd's error codes for the error values calamine knows.
fn error_code(e: &CellErrorType) -> i64 {
    match e {
        CellErrorType::Null => 0x00,
        CellErrorType::Div0 => 0x07,
        CellErrorType::Value => 0x0F,
        CellErrorType::Ref => 0x17,
        CellErrorType::Name => 0x1D,
        CellErrorType::Num => 0x24,
        CellErrorType::NA => 0x2A,
        _ => 0x00,
    }
}

/// Rounds to the nearest whole second, half to even, as `xldate_as_tuple` does.
fn round_to_second(n: NaiveDateTime) -> Option<NaiveDateTime> {
    let nanos = f64::from(n.time().nanosecond());
    let whole = f64::from(n.time().num_seconds_from_midnight()) + nanos / 1e9;
    let secs = whole.round_ties_even() as i64;
    n.date().and_hms_opt(0, 0, 0)?.checked_add_signed(TimeDelta::seconds(secs))
}

// ---- Python value semantics on cells -------------------------------------------

/// `float(cell.value)`.
fn py_float_cell(c: &Cell) -> PyResult<f64> {
    match c {
        Cell::Empty => Err(Raise("could not convert string to float: ''".into())),
        Cell::Text(t) => py_float(t),
        Cell::Number(f) | Cell::Date { serial: f, .. } => Ok(*f),
        Cell::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Cell::Error(code) => Ok(*code as f64),
    }
}

/// `str(cell.value)`, the xlrd value rendered as Python does.
fn py_str_cell(c: &Cell) -> String {
    match c {
        Cell::Empty => String::new(),
        Cell::Text(t) => t.clone(),
        Cell::Number(f) | Cell::Date { serial: f, .. } => float_repr(*f),
        Cell::Bool(b) => if *b { "1" } else { "0" }.to_owned(),
        Cell::Error(code) => code.to_string(),
    }
}

/// `encodeLocalStrict(cell.value)`.
fn encode_cell(c: &Cell) -> String {
    encode_local_strict(&py_str_cell(c))
}

// ---- profile helpers -----------------------------------------------------------

fn list_len(p: &Profile, key: &str) -> usize {
    match p.get(key) {
        Some(Value::List(xs)) => xs.len(),
        _ => 0,
    }
}

fn push(p: &mut Profile, key: &str, v: Value) -> PyResult<()> {
    match p.get_mut(key) {
        Some(Value::List(xs)) => {
            xs.push(v);
            Ok(())
        }
        _ => Err(Raise(format!("KeyError: {key}"))),
    }
}

/// `len(res[key][-1])`: raises when the list is empty or its last item is not a list.
fn last_inner_len(p: &Profile, key: &str) -> PyResult<usize> {
    match p.get(key) {
        Some(Value::List(xs)) => match xs.last() {
            Some(Value::List(inner)) => Ok(inner.len()),
            _ => Err(index_error(key)),
        },
        _ => Err(Raise(format!("KeyError: {key}"))),
    }
}

/// `[float(t.value) for t in col[1:]]`.
fn float_column(col: &[&Cell]) -> PyResult<Vec<f64>> {
    col.iter().skip(1).map(|c| py_float_cell(c)).collect()
}

/// `str(temp[0].value)` contains `FAHRENHEIT`: the mode of the curve.
fn mode_of(temp: &[&Cell]) -> &'static str {
    if py_str_cell(temp[0]).contains("FAHRENHEIT") {
        "F"
    } else {
        "C"
    }
}

/// `takeClosest(num, collection)`: the first element with the smallest distance.
fn take_closest(num: f64, collection: &[f64]) -> PyResult<f64> {
    let mut best: Option<(f64, f64)> = None;
    for &x in collection {
        let d = (x - num).abs();
        match best {
            Some((bd, _)) if d >= bd => {}
            _ => best = Some((d, x)),
        }
    }
    best.map(|(_, x)| x)
        .ok_or_else(|| Raise("ValueError: min() arg is an empty sequence".into()))
}

/// `collection.index(value)`.
fn index_of(collection: &[f64], value: f64) -> PyResult<usize> {
    collection
        .iter()
        .position(|&x| x == value)
        .ok_or_else(|| Raise("ValueError: value is not in list".into()))
}

/// Maps the General sheet's headers to the column of their last occurrence (Python's `dict(zip(...))`).
fn header_map(row0: &[Cell]) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for (col, c) in row0.iter().enumerate() {
        if let Cell::Text(t) = c {
            map.insert(t.clone(), col);
        }
    }
    map
}

/// The value of the first translation of a tag found in the header map.
fn find<'a>(headers: &HashMap<String, usize>, row1: &'a [Cell], tags: &[&str]) -> Option<&'a Cell> {
    tags.iter().find_map(|t| headers.get(*t)).map(|&col| &row1[col])
}

// ---- the sections of extractProfileCropsterXLS ----------------------------------

/// The General sheet (sheet 0): the first block of the Python function.
fn general_section(res: &mut Profile, book: &Workbook, flavors: &[String]) -> PyResult<()> {
    let general = book.sheet(0)?;
    if general.nrows() < 1 {
        return Ok(());
    }
    // row(1) raises IndexError when the sheet has only the header row
    let row1 = general.row(1)?;
    let headers = header_map(general.row(0)?);
    res.insert("samplinginterval".into(), flt(1.0));

    let _ = id_block(res, &headers, row1);
    for (tag, pos, trans) in FLOAT_TAG_LABELS_TRANS {
        let _ = float_tag(res, &headers, row1, tag, *pos, trans);
    }
    for (tag, pos, trans) in STRING_TAG_LABELS_TRANS {
        let _ = string_tag(res, &headers, row1, tag, *pos, trans);
    }
    let _ = date_block(res, &headers, row1);
    let _ = ambient_block(res, &headers, row1);
    let _ = sensory_block(res, &headers, row1, flavors);
    let _ = weight_block(res, &headers, row1);
    Ok(())
}

fn id_block(res: &mut Profile, headers: &HashMap<String, usize>, row1: &[Cell]) -> PyResult<()> {
    let id = match find(headers, row1, ID_TAG_TRANS) {
        Some(c) => Some(py_str_cell(c)),
        None => row1.first().map(py_str_cell),
    };
    if let Some(id) = id {
        let prefix = id.trim_end_matches(|c: char| c.is_ascii_digit());
        let number = py_int(&id[prefix.len()..])?;
        res.insert("roastbatchprefix".into(), s(prefix));
        res.insert("roastbatchnr".into(), int(number));
    }
    Ok(())
}

fn float_tag(
    res: &mut Profile,
    headers: &HashMap<String, usize>,
    row1: &[Cell],
    tag: &str,
    pos: usize,
    trans: &[&str],
) -> PyResult<()> {
    let value = find(headers, row1, trans).or_else(|| row1.get(pos));
    if let Some(v) = value {
        res.insert(tag.into(), flt(py_float_cell(v)?));
    }
    Ok(())
}

fn string_tag(
    res: &mut Profile,
    headers: &HashMap<String, usize>,
    row1: &[Cell],
    tag: &str,
    pos: Option<usize>,
    trans: &[&str],
) -> PyResult<()> {
    let value = find(headers, row1, trans).or_else(|| pos.and_then(|p| row1.get(p)));
    if let Some(v) = value {
        res.insert(tag.into(), s(encode_cell(v)));
    }
    Ok(())
}

fn date_block(res: &mut Profile, headers: &HashMap<String, usize>, row1: &[Cell]) -> PyResult<()> {
    // the first translation whose cell is date-formatted, else row1[7] as a float
    let date_cell = DATE_TRANS.iter().find_map(|t| {
        let cell = find(headers, row1, &[t])?;
        matches!(cell, Cell::Date { .. }).then_some(cell)
    });
    let (serial, naive) = match date_cell {
        Some(Cell::Date { serial, naive }) => (*serial, *naive),
        _ => {
            let cell = row1.get(7).ok_or_else(|| index_error(7))?;
            let serial = py_float_cell(cell)?;
            (serial, xl_serial_to_naive(serial, false))
        }
    };
    if serial < 0.0 {
        return Err(Raise("xldate is negative".into()));
    }
    if serial == 0.0 {
        return Ok(()); // xldate 0 gives an invalid QDateTime, nothing is written
    }
    let naive = naive.ok_or_else(|| Raise("xldate out of range".into()))?;
    if let Some(when) = local_from_naive(naive) {
        set_roast_date(res, &when);
    }
    Ok(())
}

fn ambient_block(res: &mut Profile, headers: &HashMap<String, usize>, row1: &[Cell]) -> PyResult<()> {
    if let Some(c) = find(headers, row1, AMBIENT_TEMP_TRANS) {
        res.insert("ambientTemp".into(), flt(py_float_cell(c)?));
    }
    Ok(())
}

fn sensory_block(res: &mut Profile, headers: &HashMap<String, usize>, row1: &[Cell], flavors: &[String]) -> PyResult<()> {
    let Some(c) = find(headers, row1, SENSORY_SCORE_TAG_TRANS) else {
        return Ok(());
    };
    let score = py_float_cell(c)?;
    // scores above 0 are capped at 100 with the excess as correction; the Python
    // else-branch (score <= 0) sets the correction to the int 0 and keeps the score
    let (correction, valid) = if score > 0.0 { (flt(score - 100.0), 100.0) } else { (int(0), score) };
    res.insert("flavorlabels".into(), strs(flavors));
    res.insert("flavors_total_correction".into(), correction);
    res.insert("flavors".into(), floats(&vec![valid / 10.0; flavors.len()]));
    Ok(())
}

fn weight_block(res: &mut Profile, headers: &HashMap<String, usize>, row1: &[Cell]) -> PyResult<()> {
    let start = match find(headers, row1, START_WEIGHT_TRANS) {
        Some(c) => Some(py_float_cell(c)?),
        None => None,
    };
    let start_unit = find(headers, row1, START_WEIGHT_UNIT_TRANS).map(py_str_cell);
    let end = match find(headers, row1, END_WEIGHT_TRANS) {
        Some(c) => Some(py_float_cell(c)?),
        None => None,
    };
    let end_unit = find(headers, row1, END_WEIGHT_UNIT_TRANS).map(py_str_cell);
    if let (Some(start), Some(end)) = (start, end) {
        const CROPSTER: [&str; 4] = ["G", "KG", "LBS", "OZ"];
        const ARTISAN: [&str; 4] = ["g", "Kg", "lb", "oz"];
        let unit_of = |u: &str| CROPSTER.iter().position(|c| *c == u).map(|i| ARTISAN[i]);
        let mut unit = "g";
        if let Some(u) = end_unit.as_deref().and_then(unit_of) {
            unit = u;
        }
        // the start unit wins over the end unit, but only when it is not empty
        if let Some(u) = start_unit.as_deref().filter(|u| !u.is_empty()).and_then(unit_of) {
            unit = u;
        }
        res.insert("weight".into(), list(vec![flt(start), flt(end), s(unit)]));
    }
    Ok(())
}

/// The Bean temperature curve: the first sheet whose name is a BT translation.
fn bt_block(res: &mut Profile, book: &Workbook) -> PyResult<()> {
    for sh in book.sheets() {
        if CURVE_BT_TRANS.contains(&sh.name()) {
            if sh.ncols() >= 1 {
                let time = sh.col(0)?;
                let temp = sh.col(1)?;
                if !time.is_empty() && !temp.is_empty() && time.len() == temp.len() {
                    res.insert("mode".into(), s(mode_of(&temp)));
                    let timex = float_column(&time)?;
                    res.insert("timex".into(), floats(&timex));
                    let temp2 = float_column(&temp)?;
                    res.insert("temp2".into(), floats(&temp2));
                    res.insert("temp1".into(), floats(&vec![-1.0; timex.len()]));
                    let charge = timex.iter().position(|&x| x == 0.0).unwrap_or(0);
                    res.insert("timeindex".into(), timeindex(charge, timex.len()));
                }
            }
            return Ok(());
        }
    }
    Ok(())
}

fn timeindex(charge: usize, timex_len: usize) -> Value {
    ints(&[charge as i64, 0, 0, 0, 0, 0, timex_len.saturating_sub(1) as i64, 0])
}

/// The exhaust/environment temperature curve: the first sheet of the first list (in
/// priority order) with a match. It replaces the timex when the lengths differ.
fn et_block(res: &mut Profile, book: &Workbook) -> PyResult<()> {
    let lists: [&[&str]; 5] = [
        CURVE_ENV_TEMP_TRANS,
        CURVE_ET_TRANS,
        CURVE_RETURN_TEMP_TRANS,
        CURVE_INLET_TEMP_TRANS,
        CURVE_BURNER_TEMP_TRANS,
    ];
    for trans in lists {
        let Some(sh) = book.sheets().iter().find(|sh| trans.contains(&sh.name())) else {
            continue;
        };
        if sh.ncols() >= 1 {
            let time = sh.col(0)?;
            let temp = sh.col(1)?;
            if !time.is_empty() && !temp.is_empty() && time.len() == temp.len() {
                res.insert("mode".into(), s(mode_of(&temp)));
                let temp1 = float_column(&temp)?;
                res.insert("temp1".into(), floats(&temp1));
                if list_len(res, "timex") != temp1.len() {
                    let timex = float_column(&time)?;
                    res.insert("timex".into(), floats(&timex));
                }
                if list_len(res, "temp2") != list_len(res, "timex") {
                    res.insert("temp2".into(), floats(&vec![-1.0; list_len(res, "timex")]));
                }
                let timex = profile_floats(res, "timex");
                let charge = timex.iter().position(|&x| x == 0.0).unwrap_or(0);
                res.insert("timeindex".into(), timeindex(charge, timex.len()));
            }
        }
        return Ok(());
    }
    Ok(())
}

fn profile_floats(p: &Profile, key: &str) -> Vec<f64> {
    match p.get(key) {
        Some(Value::List(xs)) => xs
            .iter()
            .filter_map(|v| match v {
                Value::Float(f) => Some(*f),
                Value::Int(i) => Some(*i as f64),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn set_timeindex(res: &mut Profile, idx: usize, value: usize) -> PyResult<()> {
    match res.get_mut("timeindex") {
        Some(Value::List(xs)) => {
            let slot = xs.get_mut(idx).ok_or_else(|| index_error(idx))?;
            *slot = int(value as i64);
            Ok(())
        }
        _ => Err(Raise("KeyError: 'timeindex'".into())),
    }
}

/// Special events from the Comments sheet (sheet 1), and from the control curves.
/// The lists are written only when the whole block succeeds, as in Python.
#[derive(Default)]
struct Events {
    index: Vec<i64>,
    kind: Vec<i64>,
    value: Vec<Value>,
    text: Vec<String>,
}

fn events_block(
    res: &mut Profile,
    book: &Workbook,
    opts: &ImportOptions<'_>,
    control_curve_events: &mut HashSet<usize>,
    sheet_idx: &HashMap<String, usize>,
) -> PyResult<()> {
    let comments = book.sheet(1)?;
    let mut gas_event = false;
    let mut airflow_event = false;
    let mut ev = Events::default();
    let timex = profile_floats(res, "timex");
    if comments.ncols() >= 4 {
        for r in 1..comments.nrows() {
            // each row has its own try in Python: a failing row is skipped
            let _ = comment_row(res, comments, r, &timex, opts, &mut ev, &mut gas_event, &mut airflow_event);
        }
    }

    // control curves: value changes become events of the matching type
    let control_curves: [(&[&str], i64); 4] = [
        (CURVE_AIRFLOW_CONTROL_TRANS, 0),
        (CURVE_DRUM_SPEED_CONTROL_TRANS, 1),
        (CURVE_DRUM_PRESSURE_CONTROL_TRANS, 2),
        (CURVE_GAS_CONTROL_TRANS, 3),
    ];
    for (tags, event_type) in control_curves {
        let mut event_value: Option<i64> = None;
        for sh in book.sheets() {
            let snn = sh.name().trim();
            if !tags.contains(&snn) {
                continue;
            }
            let ct_idx = *sheet_idx.get(snn).ok_or_else(|| Raise(format!("KeyError: {snn:?}")))?;
            let ct = book.sheet(ct_idx)?;
            if ct.ncols() < 1 {
                continue;
            }
            let time = ct.col(0)?;
            let value_col = ct.col(1)?;
            for (tcell, vcell) in time.iter().zip(value_col.iter()) {
                // "first row contains title and will thus fail to convert"
                let Ok(time_epoc) = py_float_cell(tcell) else { continue };
                let Ok(c) = take_closest(time_epoc, &timex) else { continue };
                let Ok(timex_idx) = index_of(&timex, c) else { continue };
                let Ok(value) = py_float_cell(vcell).and_then(py_round) else { continue };
                if event_value != Some(value) {
                    event_value = Some(value);
                    control_curve_events.insert(ct_idx);
                    ev.value.push(flt((opts.event_value)(value)));
                    ev.index.push(timex_idx as i64);
                    ev.kind.push(event_type);
                    ev.text.push(value.to_string());
                }
            }
        }
    }

    if !ev.index.is_empty() {
        res.insert("specialevents".into(), ints(&ev.index));
        res.insert("specialeventstype".into(), ints(&ev.kind));
        res.insert("specialeventsvalue".into(), list(ev.value));
        res.insert("specialeventsStrings".into(), strs(&ev.text));
        if gas_event || airflow_event || control_curve_events.is_empty() {
            let etypes: Vec<String> = opts.etypes_default.iter().map(|e| encode_local_strict(e)).collect();
            res.insert("etypes".into(), strs(&etypes));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn comment_row(
    res: &mut Profile,
    comments: &Sheet,
    r: usize,
    timex: &[f64],
    opts: &ImportOptions<'_>,
    ev: &mut Events,
    gas_event: &mut bool,
    airflow_event: &mut bool,
) -> PyResult<()> {
    let time_epoc = py_float_cell(comments.cell(r, 0)?)?;
    let comment_type = py_str_cell(comments.cell(r, 2)?).trim().to_owned();
    if TURNING_POINT_TRANS.contains(&comment_type.as_str()) {
        return Ok(()); // TP is ignored as it is assigned automatically
    }
    let comment_value = comments.cell(r, 3)?;
    let c = take_closest(time_epoc, timex)?;
    let timex_idx = index_of(timex, c)?;
    let t = comment_type.as_str();
    if COLOR_CHANGE_TRANS.contains(&t) {
        set_timeindex(res, 1, timex_idx)?;
    } else if FIRST_CRACK_TRANS.contains(&t) {
        set_timeindex(res, 2, timex_idx)?;
    } else if t == "First crack end" {
        set_timeindex(res, 3, timex_idx)?;
    } else if SECOND_CRACK_TRANS.contains(&t) {
        set_timeindex(res, 4, timex_idx)?;
    } else if t == "Second crack end" {
        set_timeindex(res, 5, timex_idx)?;
    } else if t == "Duration" {
        set_timeindex(res, 6, timex_idx)?;
    } else {
        ev.index.push(timex_idx as i64);
        let ae = AIRFLOW_TRANS.contains(&t);
        let ge = !ae && GAS_TRANS.contains(&t);
        if ae {
            *airflow_event = true;
            ev.kind.push(0);
        } else if ge {
            *gas_event = true;
            ev.kind.push(3);
        } else {
            ev.kind.push(4);
        }
        let value = match py_float_cell(comment_value).and_then(py_round) {
            Ok(v) => flt((opts.event_value)(v)),
            Err(_) => int(0),
        };
        ev.value.push(value);
        let text = if !ae && !ge && !COMMENT_TRANS.contains(&t) {
            encode_local_strict(&comment_type)
        } else {
            encode_cell(comment_value)
        };
        ev.text.push(text);
    }
    Ok(())
}

/// The sheets with a name of the extra curves, as extra devices.
fn extras_block(res: &mut Profile, book: &Workbook, sheet_idx: &HashMap<String, usize>, control_curve_events: &HashSet<usize>) -> PyResult<()> {
    let mut channel = 1u8;
    for sh in book.sheets() {
        let snn = sh.name().trim();
        let temp_curve = if EXTRA_TEMP_CURVE_TRANS.contains(&snn) {
            true
        } else if EXTRA_NONTEMP_CURVE_TRANS.contains(&snn) {
            false
        } else {
            continue;
        };
        // a sheet that fails is skipped, keeping what it has written
        let _ = extra_sheet(res, book, sheet_idx, snn, temp_curve, &mut channel, control_curve_events);
    }

    // another Extra 2 data set when the two channels have different numbers of curves
    let has = |k: &str| res.contains_key(k);
    if ["extratemp1", "extratemp2", "extraNoneTempHint2", "extramathexpression2", "extraCurveVisibility2", "extraname1", "extraname2"]
        .iter()
        .all(|k| has(k))
        && list_len(res, "extraname1") != list_len(res, "extraname2")
    {
        push(res, "extraname2", s("Extra 2"))?;
        let n = last_inner_len(res, "extratemp1")?;
        push(res, "extratemp2", floats(&vec![-1.0; n]))?;
        push(res, "extraNoneTempHint2", Value::Bool(true))?;
        push(res, "extramathexpression2", s(""))?;
        push(res, "extraCurveVisibility2", Value::Bool(false))?;
    }
    Ok(())
}

const EXTRA_KEYS: [&str; 12] = [
    "extradevices",
    "extraname1",
    "extraname2",
    "extratimex",
    "extratemp1",
    "extratemp2",
    "extraCurveVisibility1",
    "extraCurveVisibility2",
    "extramathexpression1",
    "extramathexpression2",
    "extraNoneTempHint1",
    "extraNoneTempHint2",
];

#[allow(clippy::too_many_arguments)]
fn extra_sheet(
    res: &mut Profile,
    book: &Workbook,
    sheet_idx: &HashMap<String, usize>,
    snn: &str,
    temp_curve: bool,
    channel: &mut u8,
    control_curve_events: &HashSet<usize>,
) -> PyResult<()> {
    for key in EXTRA_KEYS {
        res.entry(key.to_owned()).or_insert_with(|| list(Vec::new()));
    }
    let ct_idx = *sheet_idx.get(snn).ok_or_else(|| Raise(format!("KeyError: {snn:?}")))?;
    let ct = book.sheet(ct_idx)?;
    if ct.ncols() < 1 {
        return Ok(());
    }
    let time = ct.col(0)?;
    let temp = ct.col(1)?;
    if time.is_empty() || temp.is_empty() || time.len() != temp.len() {
        return Ok(());
    }
    let name = extra_curve_name(snn);
    let curve_visible = !control_curve_events.contains(&ct_idx);
    if *channel == 1 {
        *channel = 2;
        push(res, "extraNoneTempHint1", Value::Bool(!temp_curve))?;
        push(res, "extradevices", int(25))?; // Virtual Device
        push(res, "extraname1", s(encode_local_strict(&name)))?;
        push(res, "extratimex", floats(&float_column(&time)?))?;
        push(res, "extratemp1", floats(&float_column(&temp)?))?;
        push(res, "extramathexpression1", s(""))?;
        push(res, "extraCurveVisibility1", Value::Bool(curve_visible))?;
    } else if time.len() - 1 == last_inner_len(res, "extratimex")? {
        // only when the time length is the same as the first channel's
        *channel = 1;
        push(res, "extraNoneTempHint2", Value::Bool(!temp_curve))?;
        push(res, "extraname2", s(encode_local_strict(&name)))?;
        push(res, "extratemp2", floats(&float_column(&temp)?))?;
        push(res, "extramathexpression2", s(""))?;
        push(res, "extraCurveVisibility2", Value::Bool(curve_visible))?;
    }
    Ok(())
}

/// The curve name without its "Curve -" prefix and "temp." postfix.
fn extra_curve_name(snn: &str) -> String {
    let mut name = snn.to_owned();
    for px in CURVE_PREFIXA {
        if name.starts_with(px) {
            let parts: Vec<&str> = name.split(px).collect();
            name = parts.get(1).copied().unwrap_or(parts[0]).trim().to_owned();
            break;
        }
    }
    for px in CURVE_POSTFIXA {
        if name.ends_with(px) {
            name = name.split(px).next().unwrap_or_default().trim().to_owned();
            break;
        }
    }
    name
}

/// Pads the extra devices to the length of the main curve, and truncates them to it.
fn pad_extras(res: &mut Profile) -> PyResult<()> {
    if !(res.contains_key("timex") && res.contains_key("extradevices") && res.contains_key("samplinginterval")) {
        return Ok(());
    }
    let main_len = list_len(res, "timex");
    let sampling_interval = match res.get("samplinginterval") {
        Some(Value::Float(f)) => py_round(*f)?,
        Some(Value::Int(i)) => *i,
        _ => 1,
    };
    let devices = list_len(res, "extradevices");
    for i in 0..devices {
        if res.contains_key("extratimex") && list_len(res, "extratimex") > i {
            let cur = inner_list(res, "extratimex", i)?;
            let last = *cur.last().ok_or_else(|| index_error(i))?;
            let base = py_round(last)?;
            let missing = (main_len as i64 - cur.len() as i64).max(0);
            let start = base + sampling_interval;
            let stop = base + missing + sampling_interval;
            let mut extra: Vec<f64> = Vec::new();
            let mut x = start;
            while (sampling_interval > 0 && x < stop) || (sampling_interval < 0 && x > stop) {
                extra.push(x as f64);
                x += sampling_interval;
            }
            let timex_list = inner_list_mut(res, "extratimex", i)?;
            timex_list.extend(extra.into_iter().map(flt));
            timex_list.truncate(main_len);
        }
        for key in ["extratemp1", "extratemp2"] {
            if list_len(res, key) > i {
                let curve = inner_list_mut(res, key, i)?;
                let missing = main_len.saturating_sub(curve.len());
                curve.extend((0..missing).map(|_| Value::Int(-1)));
                curve.truncate(main_len);
            }
        }
    }
    Ok(())
}

fn inner_list(p: &Profile, key: &str, i: usize) -> PyResult<Vec<f64>> {
    match p.get(key) {
        Some(Value::List(xs)) => match xs.get(i) {
            Some(Value::List(inner)) => inner
                .iter()
                .map(|v| match v {
                    Value::Float(f) => Ok(*f),
                    Value::Int(n) => Ok(*n as f64),
                    _ => Err(Raise("not a number".into())),
                })
                .collect(),
            _ => Err(index_error(i)),
        },
        _ => Err(Raise(format!("KeyError: {key}"))),
    }
}

fn inner_list_mut<'a>(p: &'a mut Profile, key: &str, i: usize) -> PyResult<&'a mut Vec<Value>> {
    match p.get_mut(key) {
        Some(Value::List(xs)) => match xs.get_mut(i) {
            Some(Value::List(inner)) => Ok(inner),
            _ => Err(index_error(i)),
        },
        _ => Err(Raise(format!("KeyError: {key}"))),
    }
}

/// Parses a Cropster workbook with the default English flavor labels.
pub fn parse_workbook(book: &Workbook, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let flavors: Vec<String> = DEFAULT_FLAVOR_LABELS.iter().map(|f| (*f).to_owned()).collect();
    parse_workbook_with_flavors(book, opts, &flavors)
}

/// Parses a Cropster workbook. `flavors` are the flavor labels Artisan uses.
pub fn parse_workbook_with_flavors(book: &Workbook, opts: &ImportOptions<'_>, flavors: &[String]) -> Result<Profile, ImportError> {
    let mut res = Profile::new();
    general_section(&mut res, book, flavors)?;
    res.insert("timex".into(), list(Vec::new()));
    res.insert("temp1".into(), list(Vec::new()));
    res.insert("temp2".into(), list(Vec::new()));
    let _ = bt_block(&mut res, book);
    let _ = et_block(&mut res, book);

    let mut sheet_idx: HashMap<String, usize> = HashMap::new();
    for (i, sh) in book.sheets().iter().enumerate() {
        sheet_idx.insert(sh.name().to_owned(), i);
    }
    if list_len(&res, "timex") > 0 {
        let mut control_curve_events: HashSet<usize> = HashSet::new();
        let _ = events_block(&mut res, book, opts, &mut control_curve_events, &sheet_idx);
        extras_block(&mut res, book, &sheet_idx, &control_curve_events)?;
    }
    pad_extras(&mut res)?;
    Ok(res)
}

/// Reads a `.xls` or `.xlsx` Cropster export with the default flavor labels.
pub fn import_file(path: &Path, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let book = read_workbook(path)?;
    parse_workbook(&book, opts)
}

/// Reads a Cropster export with the given flavor labels.
pub fn import_file_with_flavors(path: &Path, opts: &ImportOptions<'_>, flavors: &[String]) -> Result<Profile, ImportError> {
    let book = read_workbook(path)?;
    parse_workbook_with_flavors(&book, opts, flavors)
}

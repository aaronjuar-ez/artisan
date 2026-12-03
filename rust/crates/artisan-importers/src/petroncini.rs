//! Petroncini CSV importer (port of `artisanlib/petroncini.py`).

use std::collections::HashMap;
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

use crate::datetime::{local_from_naive, parse_qt_underscored};
use crate::events::{track, Channel, Label, SpecialEvents, POWER};
use crate::profile::{flt, floats, ints, list, s, set_roast_date, strs, Profile};
use crate::util::{encode_local_strict, py_float, py_int, replace_duplicates, PyResult};
use crate::{csvio, file_stem, read_text, ImportError, ImportOptions};

/// Reads a Petroncini CSV file. The date comes from the file name when it has
/// the form `yyyy_mm_dd_hh_mm_ss.csv`, and the title is the file stem.
pub fn import_file(path: &Path, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let text = read_text(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    parse(&text, &name, opts)
}

/// Parses the text of a Petroncini CSV file. `file_name` is the base name of the file.
pub fn parse(text: &str, file_name: &str, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let mut p = Profile::new();
    p.insert("samplinginterval".into(), flt(1.0));
    p.insert("roastertype".into(), s("Petroncini"));
    // date from the file name, if it matches yyyy_mm_dd_hh_mm_ss.csv
    if let Some(dt) = name_stamp(file_name).and_then(local_from_naive) {
        set_roast_date(&mut p, &dt);
    }

    let records = csvio::read_rows(text, b';')?;
    if records.len() < 3 {
        return Err(ImportError::NoHeader);
    }
    // the first two lines are "Export path" and the path itself
    let header: Vec<String> = records[2].iter().map(|h| h.trim().to_owned()).collect();

    let mut st = State { timeindex: [-1, 0, 0, 0, 0, 0, 0, 0], ..State::default() };
    for row in records.iter().skip(3) {
        if row.is_empty() {
            continue;
        }
        st.i += 1;
        if row.len() != header.len() {
            return Err(ImportError::Value(format!("row {}: zip() arguments have different lengths", st.i)));
        }
        let item: HashMap<&str, &str> =
            header.iter().map(String::as_str).zip(row.iter().map(|v| v.trim())).collect();
        st.process_row(&item, opts)?;
    }

    let mut out = p;
    out.insert("timex".into(), ints(&st.timex));
    out.insert("temp1".into(), floats(&replace_duplicates(&st.temp1)));
    out.insert("temp2".into(), floats(&replace_duplicates(&st.temp2)));
    out.insert("timeindex".into(), ints(&st.timeindex));
    out.insert("extradevices".into(), ints(&[33]));
    out.insert("extratimex".into(), list(vec![ints(&st.timex)]));
    out.insert("extraname1".into(), strs(&["Burner"]));
    out.insert("extratemp1".into(), list(vec![floats(&st.extra2)]));
    out.insert("extramathexpression1".into(), strs(&[""]));
    out.insert("extraname2".into(), strs(&["IT"]));
    out.insert("extratemp2".into(), list(vec![floats(&replace_duplicates(&st.extra1))]));
    out.insert("extramathexpression2".into(), strs(&[""]));
    // the date inside the CSV overrides the file name date when valid
    if let Some(Some(dt)) = st.roast_date.map(|d| d.and_then(local_from_naive)) {
        set_roast_date(&mut out, &dt);
    }
    if !st.ev.is_empty() {
        st.ev.write_to(&mut out);
        if st.power.event_seen {
            let etypes: Vec<String> = opts.etypes_default.iter().map(|e| encode_local_strict(e)).collect();
            out.insert("etypes".into(), strs(&etypes));
        }
    }
    out.insert("title".into(), s(encode_local_strict(&file_stem(file_name))));
    Ok(out)
}

/// Parses `yyyy_mm_dd_hh_mm_ss.csv` the way `re.match(r"\d{4}_\d{1,2}_..._\d{1,2}.csv")`
/// followed by `QDateTime.fromString(name[:-4], 'yyyy_MM_dd_HH_mm_ss')` does.
fn name_stamp(file_name: &str) -> Option<NaiveDateTime> {
    let parts: Vec<&str> = file_name.splitn(6, '_').collect();
    if parts.len() != 6 {
        return None;
    }
    let is_digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if parts[0].len() != 4 || !is_digits(parts[0]) {
        return None;
    }
    if !parts[1..5].iter().all(|x| (1..=2).contains(&x.len()) && is_digits(x)) {
        return None;
    }
    // the last group is 1-2 digits, then any character, then "csv"
    let last = parts[5];
    let tail_ok = [2usize, 1].iter().any(|&d| {
        last.len() > d
            && is_digits(last.get(..d).unwrap_or(""))
            && last.get(d + 1..).is_some_and(|rest| rest.starts_with("csv"))
    });
    if !tail_ok {
        return None;
    }
    let stem: String = file_name.chars().take(file_name.chars().count().saturating_sub(4)).collect();
    parse_qt_underscored(&stem)
}

#[derive(Default)]
struct State {
    i: i64,
    timex: Vec<i64>,
    temp1: Vec<f64>,
    temp2: Vec<f64>,
    extra1: Vec<f64>,
    extra2: Vec<f64>,
    timeindex: [i64; 8],
    /// `None`: not yet attempted; `Some(None)`: attempted, invalid date/time
    roast_date: Option<Option<NaiveDateTime>>,
    power: Channel,
    ev: SpecialEvents,
}

fn present_float(item: &HashMap<&str, &str>, key: &str) -> PyResult<f64> {
    match item.get(key) {
        Some(v) => py_float(v),
        None => Ok(-1.0),
    }
}

impl State {
    fn process_row(&mut self, item: &HashMap<&str, &str>, opts: &ImportOptions<'_>) -> PyResult<()> {
        let i = self.i;
        self.timex.push(i);

        // the first row that carries a complete date-time sets the roast date
        if self.roast_date.is_none() && ["Year", "Month", "Day", "Hour", "Minute", "Second"].iter().all(|k| item.contains_key(k)) {
            let fields: PyResult<Vec<i64>> = ["Year", "Month", "Day", "Hour", "Minute", "Second"]
                .iter()
                .map(|k| py_int(item[k]))
                .collect();
            if let Ok(f) = fields {
                self.roast_date = Some(qt_datetime(f[0], f[1], f[2], f[3], f[4], f[5]));
            }
        }

        let t1 = match item.get("Outlet Temperature") {
            Some(v) => py_float(v)?,
            None => -1.0,
        };
        self.temp1.push(t1);

        let t2 = match item.get("Beans Temperature") {
            Some(v) => py_float(&v.replace(',', "."))?,
            None => -1.0,
        };
        self.temp2.push(t2);

        if self.timeindex[0] <= -1 {
            self.timeindex[0] = i; // CHARGE
        }
        if self.timeindex[0] > -1 && i > 0 {
            self.timeindex[6] = i - 1; // DROP follows the last row
        }

        let x1 = present_float(item, "Inlet Temperature")?;
        self.extra1.push(x1);
        let x2 = present_float(item, "Burner Percentage")?;
        self.extra2.push(x2);

        if item.contains_key("Burner Percentage") {
            if let Ok(v) = py_float(item["Burner Percentage"]) {
                let _ = track(&mut self.power, &mut self.ev, POWER, v, i, opts.event_value, Label::Dec0);
            }
        }
        Ok(())
    }
}

/// `QDate(y, m, d)` combined with `QTime(h, mi, s)`. `None` means Qt would hold an invalid value.
fn qt_datetime(y: i64, mo: i64, d: i64, h: i64, mi: i64, sec: i64) -> Option<NaiveDateTime> {
    let date = NaiveDate::from_ymd_opt(i32::try_from(y).ok()?, u32::try_from(mo).ok()?, u32::try_from(d).ok()?)?;
    let time = NaiveTime::from_hms_opt(u32::try_from(h).ok()?, u32::try_from(mi).ok()?, u32::try_from(sec).ok()?)?;
    Some(NaiveDateTime::new(date, time))
}

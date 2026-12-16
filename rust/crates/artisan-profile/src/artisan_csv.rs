//! Artisan's tab-separated CSV export and import, ported from `csv_load` and
//! `exportProfile2CSV` in `artisanlib/util.py`.
//!
//! Differences from the Python code, all deliberate:
//! - Qt's `QDate`/`QTime` text is parsed and written by hand; the Qt TextDate
//!   forms (`Fri May 30 2025`, `HH:mm:ss`) are the ones the profile stores.
//! - The import computes `roastepoch` treating the recorded local time as UTC,
//!   which is what `roasttzoffset = 0` (also written by the Python importer) says.
//! - Rows with unparsable values are skipped whole. Python could leave a partial row behind.
//! - Columns are read by position. Python keys each row by column name, so a
//!   repeated name (two extra devices both named `Extra 1`, or an extra channel
//!   named `ET`) overwrote the earlier column's readings.

/// Index of the first extra-device column (after Time1, Time2, ET, BT, Event).
const EXTRA_START: usize = 5;

use crate::analysis::{AucParams, Roast};
use crate::computed::{default_auc_base, AucBegin};
use crate::util::{
    at, eventtime2string, minutes_seconds, round_even, stringtoseconds, timearray2index,
};
use crate::{Profile, ProfileError};
use artisan_pyliteral::{float_repr, Value};
use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};
use indexmap::IndexMap;
use std::borrow::Cow;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn format_err(msg: impl Into<String>) -> ProfileError {
    ProfileError::Format(msg.into())
}

/// Qt `QDate::toString()` (TextDate), e.g. `Fri May 3 2025`.
fn qt_date_text(d: NaiveDate) -> String {
    format!(
        "{} {} {} {}",
        d.format("%a"),
        d.format("%b"),
        d.day(),
        d.year()
    )
}

/// Qt `QDate::fromString()` (TextDate), e.g. `Fri May 30 2025`.
fn parse_qt_date(s: &str) -> Option<NaiveDate> {
    let mut it = s.split_whitespace();
    let _weekday = it.next()?;
    let month_name = it.next()?;
    let month = MONTHS.iter().position(|m| *m == month_name)? as u32 + 1;
    let day: u32 = it.next()?.parse().ok()?;
    let year: i32 = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, day)
}

/// Qt `QTime::fromString()` for `HH:mm:ss`, also accepting `HH:mm`.
fn parse_qt_time(s: &str) -> Option<NaiveTime> {
    let s = s.trim();
    NaiveTime::parse_from_str(s, "%H:%M:%S")
        .or_else(|_| NaiveTime::parse_from_str(s, "%H:%M"))
        .ok()
}

/// Python `str()` of a stored value, as the CSV writer uses it.
fn py_str(v: &Value) -> String {
    match v {
        Value::Float(f) => float_repr(*f),
        Value::Int(i) => i.to_string(),
        Value::BigInt(s) => s.clone(),
        Value::Str(s) => s.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::None => "None".into(),
        other => other.to_repr(),
    }
}

/// csv module, QUOTE_MINIMAL with a tab delimiter.
fn csv_field(f: &str) -> Cow<'_, str> {
    if f.contains(['\t', '"', '\r', '\n']) {
        Cow::Owned(format!("\"{}\"", f.replace('"', "\"\"")))
    } else {
        Cow::Borrowed(f)
    }
}

fn floats(v: &[f64]) -> Value {
    Value::List(v.iter().map(|x| Value::Float(*x)).collect())
}

fn strings(v: &[String]) -> Value {
    Value::List(v.iter().map(|s| Value::Str(s.clone())).collect())
}

impl Profile {
    /// Loads Artisan's CSV export (`csv_load`). The result holds the series,
    /// extra device columns and the event indices; it has no other profile fields.
    pub fn from_artisan_csv(src: &str) -> Result<Profile, ProfileError> {
        let mut lines: Vec<&str> = src
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        let header: Vec<&str> = lines
            .first()
            .ok_or_else(|| format_err("empty CSV file"))?
            .split('\t')
            .collect();
        let header_field = |idx: usize, marker: &str| -> Result<&str, ProfileError> {
            header
                .get(idx)
                .and_then(|h| h.split(marker).nth(1))
                .ok_or_else(|| format_err(format!("CSV header column {idx} has no '{marker}'")))
        };

        let date = NaiveDate::parse_from_str(header_field(0, "Date:")?, "%d.%m.%Y")
            .map_err(|_| format_err("invalid date in CSV header"))?;
        let mode = match header_field(1, "Unit:")? {
            u @ ("F" | "C") => Some(u.to_owned()),
            _ => None,
        };

        let mut roast_time: Option<String> = None;
        let mut epoch = 0_i64;
        if header.len() > 11 {
            if let Some(t) = header[11].split("Time:").nth(1) {
                match parse_qt_time(t) {
                    Some(tm) => {
                        roast_time = Some(format!(
                            "{:02}:{:02}:{:02}",
                            tm.hour(),
                            tm.minute(),
                            tm.second()
                        ));
                        epoch = date.and_time(tm).and_utc().timestamp();
                    }
                    None => roast_time = Some(String::new()),
                }
            }
        }

        let fields: Vec<&str> = lines
            .get(1)
            .ok_or_else(|| format_err("CSV file has no column header row"))?
            .split('\t')
            .collect();
        let extra_fields: &[&str] = fields.get(EXTRA_START..).unwrap_or(&[]);
        let n_dev = 10.min(extra_fields.len() / 2);
        let mut extraname1 = vec![String::new(); n_dev];
        let mut extraname2 = vec![String::new(); n_dev];
        for (i, ef) in extra_fields.iter().enumerate() {
            let slot = i / 2;
            if slot < n_dev {
                if i % 2 == 1 {
                    extraname2[slot] = (*ef).to_owned();
                } else {
                    extraname1[slot] = (*ef).to_owned();
                }
            }
        }

        let mut timex = Vec::new();
        let mut temp1 = Vec::new();
        let mut temp2 = Vec::new();
        let mut extratimex = vec![Vec::new(); n_dev];
        let mut extratemp1 = vec![Vec::new(); n_dev];
        let mut extratemp2 = vec![Vec::new(); n_dev];
        // The standard columns are the first five; look them up there only, so a
        // later extra channel with the same name cannot replace them.
        let lead = &fields[..fields.len().min(EXTRA_START)];
        let pos = |name: &str, default: usize| lead.iter().position(|f| *f == name).unwrap_or(default);
        let (col_time1, col_et, col_bt) = (pos("Time1", 0), pos("ET", 2), pos("BT", 3));
        let mut last_time: Option<f64> = None;
        for line in lines.iter().skip(2) {
            let row: Vec<&str> = line.split('\t').collect();
            if row.len() != fields.len() {
                continue;
            }
            let cell = |i: usize| row.get(i).map(|v| v.trim());
            let Some(secs) = cell(col_time1).and_then(stringtoseconds) else {
                continue;
            };
            let timez = secs as f64;
            let add = match last_time {
                None => true,
                Some(l) => l == 0.0 || l < timez,
            };
            let mut values: Option<(f64, f64, Vec<f64>)> = None;
            if add {
                let parse = |i: usize| cell(i).and_then(|s| s.parse::<f64>().ok());
                let (Some(et), Some(bt)) = (parse(col_et), parse(col_bt)) else {
                    continue;
                };
                // Extra columns are read by position: their names repeat
                // (e.g. an extra device named "ET") and must not shadow each other.
                let Some(extra) = (0..extra_fields.len())
                    .map(|j| parse(EXTRA_START + j))
                    .collect::<Option<Vec<f64>>>()
                else {
                    continue;
                };
                values = Some((et, bt, extra));
            }
            last_time = Some(timez);
            if let Some((et, bt, extra)) = values {
                timex.push(timez);
                temp1.push(et);
                temp2.push(bt);
                for (j, v) in extra.into_iter().enumerate() {
                    let slot = j / 2;
                    if slot >= n_dev {
                        continue;
                    }
                    if j % 2 == 1 {
                        extratemp2[slot].push(v);
                    } else {
                        extratimex[slot].push(timez);
                        extratemp1[slot].push(v);
                    }
                }
            }
        }

        let mut ti: [i64; 8] = [-1, 0, 0, 0, 0, 0, 0, 0];
        let charge_entry = header
            .get(2)
            .ok_or_else(|| format_err("CSV header has no CHARGE column"))?
            .split("CHARGE:")
            .nth(1);
        if let Some(ch) = charge_entry.and_then(stringtoseconds) {
            if ch >= 0 {
                ti[0] = timearray2index(&timex, ch as f64).max(-1);
            }
        }
        for (i, label) in ["DRYe:", "FCs:", "FCe:", "SCs:", "SCe:", "DROP:", "COOL:"]
            .iter()
            .enumerate()
        {
            let value = header
                .get(i + 4)
                .and_then(|h| h.split(label).nth(1))
                .and_then(stringtoseconds);
            if let Some(v) = value {
                if v > 0 {
                    ti[i + 1] = timearray2index(&timex, v as f64).max(0);
                }
            }
        }

        let mut data: IndexMap<String, Value> = IndexMap::new();
        if let Some(t) = roast_time {
            data.insert("roasttime".into(), Value::Str(t));
        }
        data.insert("roastdate".into(), Value::Str(qt_date_text(date)));
        data.insert("roastepoch".into(), Value::Int(epoch));
        data.insert("roasttzoffset".into(), Value::Int(0));
        if let Some(m) = mode {
            data.insert("mode".into(), Value::Str(m));
        }
        data.insert("timex".into(), floats(&timex));
        data.insert("temp1".into(), floats(&temp1));
        data.insert("temp2".into(), floats(&temp2));
        data.insert(
            "extradevices".into(),
            Value::List(vec![Value::Int(50); n_dev]),
        );
        data.insert("extraname1".into(), strings(&extraname1));
        data.insert("extraname2".into(), strings(&extraname2));
        data.insert(
            "extratimex".into(),
            Value::List(extratimex.iter().map(|v| floats(v)).collect()),
        );
        data.insert(
            "extratemp1".into(),
            Value::List(extratemp1.iter().map(|v| floats(v)).collect()),
        );
        data.insert(
            "extratemp2".into(),
            Value::List(extratemp2.iter().map(|v| floats(v)).collect()),
        );
        data.insert(
            "extramathexpression1".into(),
            strings(&vec![String::new(); n_dev]),
        );
        data.insert(
            "extramathexpression2".into(),
            strings(&vec![String::new(); n_dev]),
        );
        data.insert(
            "timeindex".into(),
            Value::List(ti.iter().map(|i| Value::Int(*i)).collect()),
        );
        Ok(Profile { data })
    }

    /// Writes Artisan's CSV export (`exportProfile2CSV`) as text, with CRLF line
    /// endings as Python's `csv` module writes them. Fails where the Python
    /// function returns `False` or raises (no roast data, missing columns).
    pub fn to_artisan_csv(&self) -> Result<String, ProfileError> {
        let required = [
            "mode",
            "timex",
            "timeindex",
            "temp1",
            "temp2",
            "roastdate",
            "roasttime",
            "extratimex",
        ];
        if required.iter().any(|k| self.get(k).is_none()) || self.timex().is_empty() {
            return Err(format_err("profile has no roast data to export as CSV"));
        }
        let timex = self.timex();
        let temp1 = self.temp1();
        let temp2 = self.temp2();
        let ti = self.timeindex();
        let mode = self.str_field("mode").unwrap_or("C").to_owned();
        let et_values = self
            .get("temp1")
            .and_then(Value::as_seq)
            .ok_or_else(|| format_err("temp1 is not a list"))?;
        let bt_values = self
            .get("temp2")
            .and_then(Value::as_seq)
            .ok_or_else(|| format_err("temp2 is not a list"))?;

        let zero: Vec<f64> = timex.iter().map(|t| t - timex[0]).collect();
        let short = || format_err("CSV export: series are shorter than the time index");
        let event_time = |idx: i64| -> Result<f64, ProfileError> {
            if idx != 0 && idx < zero.len() as i64 {
                at(&zero, idx).ok_or_else(short)
            } else {
                Ok(0.0)
            }
        };
        let charge = if ti[0] > -1 {
            at(&zero, ti[0]).ok_or_else(short)?
        } else {
            -1.0
        };

        let roast = Roast {
            timex: &timex,
            et: &temp1,
            bt: &temp2,
            ti,
            mode: mode.chars().next().unwrap_or('C'),
            dry_target: self
                .get("phases")
                .and_then(Value::as_f64_vec)
                .and_then(|p| p.get(1).copied())
                .unwrap_or(150.0),
            greens_temp: self.f64_field("greens_temp").unwrap_or(0.0),
            auc: AucParams {
                begin: AucBegin::Tp,
                base_from_bt: false,
                base: default_auc_base(mode.chars().next().unwrap_or('C')),
            },
        };
        let tp_index = roast.find_tp();
        let tp = if tp_index != 0 && tp_index < zero.len() as i64 {
            at(&zero, tp_index).ok_or_else(short)?
        } else {
            0.0
        };
        let dry_end = event_time(ti[1])?;
        let fcs = event_time(ti[2])?;
        let fce = event_time(ti[3])?;
        let scs = event_time(ti[4])?;
        let sce = event_time(ti[5])?;
        let drop = event_time(ti[6])?;
        let cool = event_time(ti[7])?;
        let events: [(f64, &str); 9] = [
            (charge, "CHARGE"),
            (tp, "TP"),
            (dry_end, "DRY End"),
            (fcs, "FCs"),
            (fce, "FCe"),
            (scs, "SCs"),
            (sce, "SCe"),
            (drop, "DROP"),
            (cool, "COOL"),
        ];

        let date_text = self
            .str_field("roastdate")
            .and_then(parse_qt_date)
            .map(|d| format!("{:02}.{:02}.{:04}", d.day(), d.month(), d.year()))
            .unwrap_or_default();
        let time_text = self
            .str_field("roasttime")
            .and_then(parse_qt_time)
            .map(|t| format!("{:02}:{:02}", t.hour(), t.minute()))
            .unwrap_or_default();
        let charge_text = if charge > 0.0 {
            eventtime2string(charge)
        } else if charge < 0.0 {
            String::new()
        } else {
            "00:00".to_owned()
        };
        let mut out = String::new();
        let mut push_row = |fields: &[String]| {
            let line: Vec<Cow<str>> = fields.iter().map(|f| csv_field(f)).collect();
            out.push_str(&line.join("\t"));
            out.push_str("\r\n");
        };
        push_row(&[
            format!("Date:{date_text}"),
            format!("Unit:{mode}"),
            format!("CHARGE:{charge_text}"),
            format!("TP:{}", eventtime2string(tp)),
            format!("DRYe:{}", eventtime2string(dry_end)),
            format!("FCs:{}", eventtime2string(fcs)),
            format!("FCe:{}", eventtime2string(fce)),
            format!("SCs:{}", eventtime2string(scs)),
            format!("SCe:{}", eventtime2string(sce)),
            format!("DROP:{}", eventtime2string(drop)),
            format!("COOL:{}", eventtime2string(cool)),
            format!("Time:{time_text}"),
        ]);

        let extradevices = self
            .get("extratimex")
            .and_then(Value::as_seq)
            .map_or(0, <[Value]>::len);
        let mut headrow: Vec<String> = ["Time1", "Time2", "ET", "BT", "Event"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        if let (Some(n1), Some(n2)) = (
            self.get("extraname1").and_then(Value::as_seq),
            self.get("extraname2").and_then(Value::as_seq),
        ) {
            let a = &n1[..extradevices.min(n1.len())];
            let b = &n2[..extradevices.min(n2.len())];
            if a.len() != b.len() {
                return Err(format_err("extraname1 and extraname2 differ in length"));
            }
            for (x, y) in a.iter().zip(b) {
                headrow.push(py_str(x));
                headrow.push(py_str(y));
            }
        }
        push_row(&headrow);

        let has_extra = self.get("extratemp1").is_some() && self.get("extratemp2").is_some();
        let ex1 = self
            .get("extratemp1")
            .and_then(Value::as_seq)
            .unwrap_or(&[]);
        let ex2 = self
            .get("extratemp2")
            .and_then(Value::as_seq)
            .unwrap_or(&[]);
        let mut last_time: Option<String> = None;
        let mut events_set: Vec<&str> = Vec::new();
        for (i, &tx) in zero.iter().enumerate() {
            let time2 = if tx >= charge && charge >= 0.0 {
                let v = (tx - charge + 0.5).floor() as i64;
                format!("{:02}:{:02}", v.div_euclid(60), v.rem_euclid(60))
            } else {
                String::new()
            };
            let mut event = "";
            for (value, label) in events.iter() {
                if !events_set.contains(label)
                    && (*value != 0.0 || (*label == "CHARGE" && *value != -1.0))
                    && round_even(tx) as i64 == round_even(*value) as i64
                {
                    event = label;
                    events_set.push(label);
                    break;
                }
            }
            let time1 = minutes_seconds(tx, 0.5);
            if last_time.as_deref() != Some(time1.as_str()) {
                let mut row = vec![
                    time1.clone(),
                    time2,
                    py_str(et_values.get(i).ok_or_else(short)?),
                    py_str(bt_values.get(i).ok_or_else(short)?),
                    event.to_owned(),
                ];
                if extradevices > 0 && has_extra {
                    for j in 0..extradevices {
                        let sample = |series: &[Value]| {
                            series
                                .get(j)
                                .and_then(Value::as_seq)
                                .and_then(|d| d.get(i))
                                .map_or_else(|| "-1".to_owned(), py_str)
                        };
                        row.push(sample(ex1));
                        row.push(sample(ex2));
                    }
                }
                push_row(&row);
            }
            last_time = Some(time1);
        }
        Ok(out)
    }
}

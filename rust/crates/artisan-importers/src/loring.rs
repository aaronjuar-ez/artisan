//! Loring CSV importer (port of `artisanlib/loring.py`).

use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, Local};

use crate::datetime::{local_from_naive, parse_qt_mdy_hms_ampm};
use crate::events::{track, Channel, Label, SpecialEvents, POWER};
use crate::profile::{flt, floats, int, ints, list, s, set_roast_date, strs, Profile};
use crate::util::{
    encode_local_strict, from_f_to_c_strict, py_float, py_int, py_round, replace_duplicates, PyResult, Raise,
};
use crate::{csvio, file_stem, read_text, ImportError, ImportOptions};

/// Reads a Loring CSV file. The title is the file stem.
pub fn import_file(path: &Path, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let text = read_text(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    parse(&text, &name, opts)
}

/// Parses the text of a Loring CSV file. `file_name` supplies the title.
pub fn parse(text: &str, file_name: &str, opts: &ImportOptions<'_>) -> Result<Profile, ImportError> {
    let mut rows = csvio::read_rows(text, b',')?.into_iter();
    let header = rows.next().ok_or(ImportError::NoHeader)?;

    let mut st = State {
        sampling_interval: 6.0,
        timeindex: [-1, 0, 0, 0, 0, 0, 0, 0],
        ..State::default()
    };
    for (n, row) in rows.enumerate() {
        let i = n as i64;
        if row.len() != header.len() {
            // zip(..., strict=True) sits outside the Python try block: the import fails
            return Err(ImportError::Value(format!("row {i}: zip() arguments have different lengths")));
        }
        let item: HashMap<&str, &str> = header.iter().map(String::as_str).zip(row.iter().map(|v| v.trim())).collect();
        // Python catches and logs per-row errors, keeping whatever was already appended
        let _ = st.process_row(&item, i, opts);
    }
    Ok(st.into_profile(file_name, opts.etypes_default))
}

/// State carried across rows, mirroring the locals of `extractProfileLoringCSV`.
#[derive(Default)]
struct State {
    start: Option<DateTime<Local>>,
    last_sampling: Option<f64>,
    sampling_interval: f64,
    fahrenheit: bool,
    roasting: i64,
    timex: Vec<artisan_pyliteral::Value>,
    temp1: Vec<f64>,
    temp2: Vec<f64>,
    extra1: Vec<f64>,
    extra2: Vec<f64>,
    extra3: Vec<f64>,
    extra4: Vec<f64>,
    timeindex: [i64; 8],
    power: Channel,
    ev: SpecialEvents,
}

fn int_of(item: &HashMap<&str, &str>, key: &str) -> Option<i64> {
    item.get(key).and_then(|v| py_int(v).ok())
}

/// A value present and non-empty, parsed as a float.
fn present_float(item: &HashMap<&str, &str>, key: &str) -> PyResult<Option<f64>> {
    match item.get(key) {
        Some(v) if !v.is_empty() => py_float(v).map(Some),
        _ => Ok(None),
    }
}

impl State {
    fn process_row(&mut self, item: &HashMap<&str, &str>, i: i64, opts: &ImportOptions<'_>) -> PyResult<()> {
        if !(item.contains_key("Time")
            && item.contains_key("RoastTimeSeconds")
            && item.contains_key("RoastingOnOff")
            && item.get("RoastingOnOff").is_some_and(|v| !v.is_empty()))
        {
            return Ok(());
        }
        let when = parse_qt_mdy_hms_ampm(item["Time"])
            .and_then(local_from_naive)
            .ok_or_else(|| Raise(format!("invalid Time {:?}", item["Time"])))?;

        // the first row is the CHARGE reference: time 0 (an int in Python)
        let (time_val, t) = match self.start {
            None => {
                self.start = Some(when);
                (int(0), 0.0)
            }
            Some(start) => {
                let t = (when.timestamp_millis() - start.timestamp_millis()) as f64 / 1000.0;
                (flt(t), t)
            }
        };
        self.timex.push(time_val);

        match self.last_sampling {
            None => self.last_sampling = Some(t),
            Some(last) => {
                // Python: ((si * i) + (t - last)) / i + 1  (the "+ 1" binds after the division)
                let fi = i as f64;
                self.sampling_interval = ((self.sampling_interval * fi) + (t - last)) / fi + 1.0;
                self.last_sampling = Some(t);
            }
        }

        // RoastingOnOff: 1 = on, 0 = off
        if let Some(on) = int_of(item, "RoastingOnOff") {
            if self.roasting == 0 && on == 1 {
                self.timeindex[0] = i; // CHARGE
            } else if self.roasting == 1 && on == 0 {
                self.timeindex[6] = i; // DROP
            }
            self.roasting = on;
        }

        if self.timeindex[1] == 0 && int_of(item, "ColorChangeOnOff") == Some(1) {
            self.timeindex[1] = i; // DRY END
        }
        if self.timeindex[2] == 0 && int_of(item, "FirstCrackOnOff") == Some(1) {
            self.timeindex[2] = i; // FCs
        }
        if self.timeindex[2] != 0 && self.timeindex[3] == 0 && int_of(item, "FirstCrackOnOff") == Some(0) {
            self.timeindex[3] = i; // FCe
        }
        if self.timeindex[4] == 0 && int_of(item, "SecondCrackOnOff") == Some(1) {
            self.timeindex[4] = i; // SCs
        }
        if self.timeindex[4] != 0 && self.timeindex[5] == 0 && int_of(item, "SecondCrackOnOff") == Some(0) {
            self.timeindex[5] = i; // SCe
        }

        if let Some(v) = item.get("DegreesCelciusOnOff") {
            self.fahrenheit = *v == "0";
        }

        let et = match present_float(item, "ReturnAirTemperature")? {
            Some(v) => self.to_celsius(v / 10.0),
            None => -1.0,
        };
        self.temp1.push(et);

        let bt = match present_float(item, "BeanTemperature")? {
            Some(v) => self.to_celsius(v / 10.0),
            None => -1.0,
        };
        self.temp2.push(bt);

        let x1 = match present_float(item, "BurnerPercentage")? {
            Some(v) => {
                let x = v / 100.0;
                // the power bookkeeping sits in its own try block in Python
                let _ = track(&mut self.power, &mut self.ev, POWER, x, i, opts.event_value, Label::Dec1);
                x
            }
            None => -1.0,
        };
        self.extra1.push(x1);

        let x2 = match present_float(item, "InletAirTemperature")? {
            Some(v) => self.to_celsius(v / 10.0),
            None => -1.0,
        };
        self.extra2.push(x2);

        let x3 = match present_float(item, "StackTemperature")? {
            Some(v) => self.to_celsius(v / 10.0),
            None => -1.0,
        };
        self.extra3.push(x3);

        let x4 = match present_float(item, "BeanTemperatureRateOfRise")? {
            Some(v) => {
                if self.fahrenheit {
                    crate::util::ror_from_f_to_c_strict(v / 10.0)
                } else {
                    v / 10.0
                }
            }
            None => -1.0,
        };
        self.extra4.push(x4);
        Ok(())
    }

    fn to_celsius(&self, v: f64) -> f64 {
        if self.fahrenheit {
            from_f_to_c_strict(v)
        } else {
            v
        }
    }

    fn into_profile(self, file_name: &str, etypes_default: &[String]) -> Profile {
        let mut p = Profile::new();
        p.insert("roastertype".into(), s("Loring"));
        p.insert("roasterheating".into(), int(2)); // NG
        if let Some(start) = self.start {
            set_roast_date(&mut p, &start);
        }
        p.insert("samplinginterval".into(), int(py_round(self.sampling_interval).unwrap_or(6)));
        p.insert("timex".into(), list(self.timex.clone()));
        p.insert("temp1".into(), floats(&replace_duplicates(&self.temp1)));
        p.insert("temp2".into(), floats(&replace_duplicates(&self.temp2)));
        p.insert("timeindex".into(), ints(&self.timeindex));
        p.insert("extradevices".into(), ints(&[33, 55]));
        p.insert("extratimex".into(), list(vec![list(self.timex.clone()), list(self.timex.clone())]));
        p.insert("extraname1".into(), strs(&["{3}", "Stack"]));
        p.insert(
            "extratemp1".into(),
            list(vec![floats(&replace_duplicates(&self.extra1)), floats(&replace_duplicates(&self.extra3))]),
        );
        p.insert("extramathexpression1".into(), strs(&["", ""]));
        p.insert("extraname2".into(), strs(&["Inlet", "RoR"]));
        p.insert(
            "extratemp2".into(),
            list(vec![floats(&replace_duplicates(&self.extra2)), floats(&replace_duplicates(&self.extra4))]),
        );
        p.insert("extramathexpression2".into(), strs(&["", ""]));
        if !self.ev.is_empty() {
            self.ev.write_to(&mut p);
            if self.power.event_seen {
                let etypes: Vec<String> = etypes_default.iter().map(|e| encode_local_strict(e)).collect();
                p.insert("etypes".into(), strs(&etypes));
            }
        }
        p.insert("title".into(), s(encode_local_strict(&file_stem(file_name))));
        p
    }
}

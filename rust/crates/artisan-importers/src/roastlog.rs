//! RoastLog importer (port of `artisanlib/roastlog.py`).
//!
//! The Python code downloads the RoastLog roast page, then a JSON document for
//! the roast's `rid`. This module does no I/O. Call [`data_url`] on the page to
//! get the JSON address to fetch, then call [`parse`] with the page text and the
//! JSON text (or `None` when the fetch was not made or failed).

use std::collections::HashMap;

use chrono::{DateTime, Local, TimeZone};
use serde_json::Value as Json;

use crate::datetime::parse_stamp;
use crate::events::SpecialEvents;
use crate::html::{normalize_space, Dom};
use crate::profile::{bools, floats, flt, int, ints, list, s, set_roast_date, strs, Profile};
use crate::util::{py_float, py_round, string_to_seconds, PyResult, Raise};
use artisan_pyliteral::Value;

const TAGS: [&str; 8] = [
    "Roastable:",
    "Starting mass:",
    "Ending mass:",
    "Roasted on:",
    "Roasted by:",
    "Roaster:",
    "Roast level:",
    "Roast Notes:",
];

/// Table events (`label -> timeindex slot`). Other labels become special events of type 4.
const TIMEINDEX_LABELS: [(&str, usize); 13] = [
    ("Intro temperature", 0),
    ("yellowing", 1),
    ("Yellow", 1),
    ("DRY", 1),
    ("Dry", 1),
    ("dry", 1),
    ("Dry End", 1),
    ("Start 1st crack", 2),
    ("START 1st", 2),
    ("End 1st crack", 3),
    ("Start 2nd crack", 4),
    ("End 2nd crack", 5),
    ("Drop temperature", 6),
];

/// The JSON address for the roast's data, found in the page's `source` script
/// (`"rid=<digits>"`). `None` when the page carries no roast id.
pub fn data_url(page: &str) -> Option<String> {
    data_url_in(&Dom::parse(page))
}

fn data_url_in(dom: &Dom) -> Option<String> {
    let source = dom
        .elements("script")
        .into_iter()
        .filter(|&i| dom.id_contains(i, "source"))
        .find_map(|i| dom.texts(i).first().map(|t| t.trim().to_owned()))?;
    let rid = find_rid(&source)?;
    Some(format!("https://roastlog.com/roasts/profiles/?rid={rid}"))
}

/// First `"rid=<digits>"` in `text`, like `re.findall(r'"rid=(\d+)"', text)[0]`.
fn find_rid(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(pos) = rest.find("\"rid=") {
        let after = &rest[pos + 5..];
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() && after[digits.len()..].starts_with('"') {
            return Some(digits);
        }
        rest = after;
    }
    None
}

/// Parses a RoastLog roast. `page` is the HTML of the roast page; `data_json` is the
/// JSON returned by [`data_url`], if it was fetched.
///
/// Errors inside the Python code stop the import at that point, and whatever was
/// already read is returned, so this function returns a profile rather than a Result.
pub fn parse(page: &str, data_json: Option<&str>) -> Profile {
    let dom = Dom::parse(page);
    let mut p = Profile::new();
    if metadata(&dom, &mut p).is_err() {
        return p;
    }
    let (Some(_), Some(text)) = (data_url_in(&dom), data_json) else {
        return p;
    };
    if let Ok(json) = serde_json::from_str::<Json>(text) {
        let _ = apply_data(&mut p, &json);
    }
    p
}

/// Title, date, weight and other header fields from the page.
fn metadata(dom: &Dom, p: &mut Profile) -> PyResult<()> {
    let page_title = dom
        .elements("h2")
        .into_iter()
        .filter(|&i| dom.id_contains(i, "page-title"))
        .find_map(|i| dom.texts(i).first().map(|t| t.trim().to_owned()))
        .unwrap_or_default();

    let mut tag_values: HashMap<&str, String> = HashMap::new();
    for tag in TAGS {
        let mut parts: Vec<String> = Vec::new();
        for td in dom.elements("td") {
            if dom.class_contains(td, "text-rt") && dom.first_text_norm(td) == tag {
                if let Some(next) = dom.following_element(td, "td") {
                    parts.extend(dom.texts(next).into_iter().map(|t| t.trim().to_owned()));
                }
            }
        }
        if !parts.is_empty() {
            tag_values.insert(tag, parts.join("\n"));
        }
    }

    if let Some(roasted_on) = tag_values.get("Roasted on:") {
        // the date block is in its own try in Python: failures leave the date unset
        if let Ok(dt) = roasted_on_local(roasted_on) {
            set_roast_date(p, &dt);
        }
    }

    let mut w_in = "0".to_owned();
    let mut w_out = "0".to_owned();
    let mut unit = "lb".to_owned();
    if let Some(v) = tag_values.get("Starting mass:") {
        let (a, u) = split_mass(v)?;
        w_in = a;
        unit = u;
    }
    if let Some(v) = tag_values.get("Ending mass:") {
        let (a, u) = split_mass(v)?;
        w_out = a;
        unit = u;
    }
    let kg = if unit.trim() == "kg" { "Kg" } else { "lb" };
    p.insert(
        "weight".into(),
        list(vec![flt(py_float(&w_in)?), flt(py_float(&w_out)?), s(kg)]),
    );

    if let Some(v) = tag_values.get("Roasted by:") {
        p.insert("operator".into(), s(v.clone()));
    }
    if let Some(v) = tag_values.get("Roaster:") {
        p.insert("roastertype".into(), s(v.clone()));
    }
    if let Some(v) = tag_values.get("Roast level:") {
        if let Ok(c) = py_float(v).and_then(py_round) {
            p.insert("ground_color".into(), int(c));
        }
    }
    if let Some(v) = tag_values.get("Roast Notes:") {
        p.insert("roastingnotes".into(), s(v.clone()));
    }

    let mut title = page_title;
    if title.is_empty() {
        if let Some(r) = tag_values.get("Roastable:") {
            title = r.clone();
        }
    }
    if !title.is_empty() {
        p.insert("title".into(), s(title));
    }
    Ok(())
}

fn roasted_on_local(text: &str) -> PyResult<DateTime<Local>> {
    let secs = py_round(parse_stamp(text)?.epoch()?)?;
    Local
        .timestamp_opt(secs, 0)
        .single()
        .ok_or_else(|| Raise("timestamp out of range".into()))
}

/// `w, u = mass.strip().split(' ')`: exactly two fields, separated by one space.
fn split_mass(v: &str) -> PyResult<(String, String)> {
    let parts: Vec<&str> = v.trim().split(' ').collect();
    match parts.as_slice() {
        [w, u] => Ok(((*w).to_owned(), (*u).to_owned())),
        _ => Err(Raise("not enough values to unpack".into())),
    }
}

/// A number from a JSON array item, as `float()` would read it.
fn num(v: &Json) -> PyResult<f64> {
    v.as_f64().ok_or_else(|| Raise(format!("not a number: {v}")))
}

/// `d[idx]` on a JSON array, as a number.
fn pair_num(d: &Json, idx: usize) -> PyResult<f64> {
    let arr = d.as_array().ok_or_else(|| Raise("not indexable".into()))?;
    arr.get(idx).ok_or_else(|| Raise("index out of range".into())).and_then(num)
}

fn series<'a>(v: &'a Json) -> PyResult<&'a Vec<Json>> {
    v.as_array().ok_or_else(|| Raise("not iterable".into()))
}

/// The time series, events and mode from the RoastLog JSON.
fn apply_data(p: &mut Profile, data: &Json) -> PyResult<()> {
    let mut timeindex: [i64; 8] = [-1, 0, 0, 0, 0, 0, 0, 0];
    let mut ev = SpecialEvents::default();
    let mut timex: Vec<f64> = Vec::new();
    let mut bt: Vec<f64> = Vec::new();
    let mut et: Vec<f64> = Vec::new();
    let mut temp3: Vec<f64> = Vec::new();
    let mut temp4: Vec<f64> = Vec::new();
    let mut temp3_label = "TC3".to_owned();
    let mut temp4_label = "TC4".to_owned();

    if let Some(plots) = data.get("line_plots").and_then(Json::as_array) {
        for lp in plots {
            let (Some(channel), Some(values)) = (lp.get("channel"), lp.get("data")) else {
                continue;
            };
            match channel.as_f64() {
                Some(c) if c == 0.0 => {
                    // BT, with time in milliseconds
                    timex = series(values)?.iter().map(|d| pair_num(d, 0).map(|t| t / 1000.0)).collect::<PyResult<_>>()?;
                    bt = series(values)?.iter().map(|d| pair_num(d, 1)).collect::<PyResult<_>>()?;
                }
                Some(c) if c == 1.0 => {
                    et = series(values)?.iter().map(|d| pair_num(d, 1)).collect::<PyResult<_>>()?;
                }
                Some(c) if c == 2.0 => {
                    temp3 = series(values)?.iter().map(|d| pair_num(d, 1)).collect::<PyResult<_>>()?;
                    if let Some(l) = lp.get("label").and_then(Json::as_str) {
                        temp3_label = l.to_owned();
                    }
                }
                Some(c) if c == 3.0 => {
                    temp4 = series(values)?.iter().map(|d| pair_num(d, 1)).collect::<PyResult<_>>()?;
                    if let Some(l) = lp.get("label").and_then(Json::as_str) {
                        temp4_label = l.to_owned();
                    }
                }
                _ => {}
            }
        }
        let n = timex.len();
        p.insert("timex".into(), floats(&timex));
        // BT is stored as temp2 and ET as temp1 (the RoastLog channel order is the other way round)
        p.insert("temp2".into(), floats(&if bt.len() == n { bt.clone() } else { vec![-1.0; n] }));
        p.insert("temp1".into(), floats(&if et.len() == n { et.clone() } else { vec![-1.0; n] }));

        if temp3.len() == n || temp4.len() == n {
            let (v3, v4) = (temp3.len() == n, temp4.len() == n);
            let x3 = if v3 { temp3.clone() } else { vec![-1.0; n] };
            let x4 = if v4 { temp4.clone() } else { vec![-1.0; n] };
            p.insert("extradevices".into(), ints(&[25]));
            p.insert("extratimex".into(), list(vec![floats(&timex)]));
            p.insert("extratemp1".into(), list(vec![floats(&x3)]));
            p.insert("extratemp2".into(), list(vec![floats(&x4)]));
            p.insert("extraname1".into(), strs(&[temp3_label]));
            p.insert("extraname2".into(), strs(&[temp4_label]));
            p.insert("extramathexpression1".into(), strs(&[""]));
            p.insert("extramathexpression2".into(), strs(&[""]));
            p.insert("extraLCDvisibility1".into(), bools(&[v3]));
            p.insert("extraLCDvisibility2".into(), bools(&[v4]));
            p.insert("extraCurveVisibility1".into(), bools(&[v3]));
            p.insert("extraCurveVisibility2".into(), bools(&[v4]));
            p.insert("extraDelta1".into(), bools(&[false]));
            p.insert("extraDelta2".into(), bools(&[false]));
            p.insert("extraFill1".into(), bools(&[false]));
            p.insert("extraFill2".into(), bools(&[false]));
            p.insert("extradevicecolor1".into(), strs(&["black"]));
            p.insert("extradevicecolor2".into(), strs(&["black"]));
            p.insert("extramarkersizes1".into(), floats(&[6.0]));
            p.insert("extramarkersizes2".into(), floats(&[6.0]));
            p.insert("extramarkers1".into(), strs(&["None"]));
            p.insert("extramarkers2".into(), strs(&["None"]));
            p.insert("extralinewidths1".into(), floats(&[1.0]));
            p.insert("extralinewidths2".into(), floats(&[1.0]));
            p.insert("extralinestyles1".into(), strs(&["-"]));
            p.insert("extralinestyles2".into(), strs(&["-"]));
            p.insert("extradrawstyles1".into(), strs(&["default"]));
            p.insert("extradrawstyles2".into(), strs(&["default"]));
        }
    }

    if let Some(events) = data.get("table_events").and_then(Json::as_array) {
        for te in events {
            let (Some(label), Some(time)) = (te.get("label").and_then(Json::as_str), te.get("time")) else {
                continue;
            };
            // any failure here is caught and skipped in Python
            let found = time
                .as_str()
                .and_then(|t| string_to_seconds(t).ok())
                .and_then(|secs| timex.iter().position(|&x| x == secs as f64));
            let Some(idx) = found else { continue };
            if let Some((_, slot)) = TIMEINDEX_LABELS.iter().find(|(l, _)| *l == label) {
                timeindex[*slot] = idx as i64;
            } else {
                ev.push(idx as i64, 4, Value::Int(0), label.to_owned());
            }
        }
    }
    p.insert("timeindex".into(), ints(&timeindex));

    // Fahrenheit unless the temperatures at CHARGE or DROP look like Celsius
    let mut mode = "F";
    let len = bt.len() as i64;
    if timeindex[6] != 0 && len > timeindex[6] && bt[timeindex[6] as usize] < 250.0 {
        mode = "C";
    }
    if timeindex[0] > -1 && len > timeindex[0] && bt[timeindex[0] as usize] < 250.0 {
        mode = "C";
    }
    p.insert("mode".into(), s(mode));

    ev.write_to(p);
    Ok(())
}

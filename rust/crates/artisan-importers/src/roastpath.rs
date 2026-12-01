//! RoastPATH importer (port of `artisanlib/roastpath.py`).
//!
//! RoastPATH pages carry the roast header as HTML and the time series as
//! `var <name> = JSON.parse('...')` blocks, so the whole profile comes from the
//! page text. [`parse`] takes that text; fetching the page is up to the caller.

use std::collections::HashMap;

use serde_json::Value as Json;

use crate::datetime::{local_from_naive, parse_roastpath_joined, parse_stamp};
use crate::html::Dom;
use crate::profile::{bools, floats, flt, int, ints, list, s, set_roast_date, strs, Profile};
use crate::util::{json_items, json_number, py_float, PyResult, Raise};

const DATA_ELEMENTS: [&str; 9] =
    ["btData", "etData", "atData", "eventData", "rorData", "noteData", "fuelData", "fanData", "drumData"];

/// Parses the HTML of a RoastPATH roast page.
///
/// Errors inside the Python code stop the import at that point and return what
/// was read so far, so this returns a profile rather than a Result.
pub fn parse(page: &str) -> Profile {
    let dom = Dom::parse(page);
    let mut p = Profile::new();
    let _ = run(&dom, page, &mut p);
    p
}

fn run(dom: &Dom, page: &str, p: &mut Profile) -> PyResult<()> {
    let mut title = header_date(dom, p);
    let mut coffee = String::new();
    metadata(dom, &title, p, &mut coffee);

    let mut beans = String::new();
    for m in ["Nickname", "Country", "Region", "Farm", "Varietal", "Process"] {
        if let Some(meta) = greens_value(dom, m).filter(|m| !m.is_empty()) {
            if beans.is_empty() {
                beans = meta;
            } else {
                beans = format!("{beans}, {meta}");
            }
        }
    }
    // Python tests `title in res` (membership in the dict keys); kept as written
    if !coffee.is_empty() && p.contains_key(title.as_str()) {
        beans = if beans.is_empty() { coffee.clone() } else { format!("{coffee}\n{beans}") };
    }
    if !beans.is_empty() {
        p.insert("beans".into(), s(beans));
    }
    if !title.is_empty() && !p.contains_key("title") {
        p.insert("title".into(), s(std::mem::take(&mut title)));
    }

    let data = embedded_data(page)?;
    timeseries(&data, p)
}

/// The roast date from the header line, and the title that precedes it.
fn header_date(dom: &Dom, p: &mut Profile) -> String {
    let mut title = String::new();
    let header = dom
        .elements("div")
        .into_iter()
        .filter(|&d| dom.class_contains(d, "roast-top"))
        .flat_map(|d| dom.any_child_elements(d))
        .flat_map(|c| dom.child_elements(c, "h5"))
        .find_map(|h| dom.texts(h).first().map(|t| (*t).to_owned()));
    let Some(text) = header else {
        return title;
    };
    let tokens: Vec<&str> = text.trim().split_whitespace().collect();
    let n = tokens.len();
    if n > 2 {
        if let Some(dt) = parse_roastpath_joined(&format!("{}{}", tokens[n - 2], tokens[n - 1])).and_then(local_from_naive) {
            set_roast_date(p, &dt);
        }
        title = tokens[..n - 2].concat().trim().to_owned();
        if title.ends_with('-') {
            title.pop();
            title = title.trim().to_owned();
        }
    } else if n > 0 {
        title = tokens.concat();
    }
    title
}

/// Operator, weight, notes and coffee. The per-field errors are caught in Python.
fn metadata(dom: &Dom, title: &str, p: &mut Profile, coffee: &mut String) {
    for m in ["Roasted By", "Coffee", "Batch Size", "Notes", "Organization"] {
        let Some(meta) = details_value(dom, m) else {
            continue;
        };
        match m {
            "Roasted By" => {
                p.insert("operator".into(), s(meta));
            }
            "Coffee" => {
                *coffee = meta.clone();
                if title.is_empty() || title == "Roast" {
                    p.insert("title".into(), s(meta));
                }
            }
            "Notes" => {
                p.insert("roastingnotes".into(), s(meta));
            }
            "Batch Size" => {
                let parts: Vec<&str> = meta.split_whitespace().collect();
                if let [v, u] = parts.as_slice() {
                    if let Ok(x) = py_float(v) {
                        let unit = if u.trim() == "kg" { "Kg" } else { "lb" };
                        p.insert("weight".into(), list(vec![flt(x), int(0), s(unit)]));
                    }
                }
            }
            "Organization" => {
                p.insert("organization".into(), s(meta));
            }
            _ => {}
        }
    }
}

/// `//*[@class="ml-2" and normalize-space(text())="Details"]/following::table[1]/tbody/tr/td/*[normalize-space(text())=m]/following::td[1]/text()`,
/// first match, stripped.
fn details_value(dom: &Dom, m: &str) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for anchor in dom.all_elements() {
        if !(dom.has_class_exact(anchor, "ml-2") && dom.first_text_norm(anchor) == "Details") {
            continue;
        }
        let Some(table) = dom.following_element(anchor, "table") else {
            continue;
        };
        for tbody in dom.child_elements(table, "tbody") {
            for tr in dom.child_elements(tbody, "tr") {
                for td in dom.child_elements(tr, "td") {
                    for label in dom.any_child_elements(td) {
                        if dom.first_text_norm(label) != m {
                            continue;
                        }
                        let Some(next) = dom.following_element(label, "td") else {
                            continue;
                        };
                        if let Some(t) = dom.texts(next).first() {
                            keep_first_in_document_order(&mut best, next, t);
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, v)| v.trim().to_owned())
}

/// `//*[@class="ml-2" and normalize-space(text())="Greens"]/following::table[1]/tbody/tr/td[K]/text()`
/// where K is one more than the number of `th` cells before the column header `m`.
fn greens_value(dom: &Dom, m: &str) -> Option<String> {
    let mut before = 0;
    for th in dom.elements("th") {
        if dom.first_text_norm(th) != m {
            continue;
        }
        let in_header = dom
            .parent(th)
            .filter(|&tr| dom.name_of(tr) == Some("tr"))
            .and_then(|tr| dom.parent(tr))
            .filter(|&thead| dom.name_of(thead) == Some("thead"))
            .and_then(|thead| dom.parent(thead))
            .is_some_and(|table| dom.name_of(table) == Some("table"));
        if in_header {
            before += dom.preceding_siblings(th, "th");
        }
    }
    let column = before; // 0-based index of the td
    let mut best: Option<(usize, String)> = None;
    for anchor in dom.all_elements() {
        if !(dom.has_class_exact(anchor, "ml-2") && dom.first_text_norm(anchor) == "Greens") {
            continue;
        }
        let Some(table) = dom.following_element(anchor, "table") else {
            continue;
        };
        for tbody in dom.child_elements(table, "tbody") {
            for tr in dom.child_elements(tbody, "tr") {
                let Some(&td) = dom.child_elements(tr, "td").get(column) else {
                    continue;
                };
                if let Some(t) = dom.texts(td).first() {
                    keep_first_in_document_order(&mut best, td, t);
                }
            }
        }
    }
    best.map(|(_, v)| v.trim().to_owned())
}

/// Keeps the candidate whose node comes first in document order.
fn keep_first_in_document_order(best: &mut Option<(usize, String)>, node: usize, text: &str) {
    match best {
        Some((idx, _)) if *idx <= node => {}
        _ => *best = Some((node, text.to_owned())),
    }
}

/// Each `var <name> = JSON.parse('...');` block, parsed as JSON.
fn embedded_data(page: &str) -> PyResult<HashMap<&'static str, Json>> {
    let mut data = HashMap::new();
    for elem in DATA_ELEMENTS {
        if let Some(text) = js_string_literal(page, elem) {
            let value: Json = serde_json::from_str(text).map_err(|e| Raise(e.to_string()))?;
            data.insert(elem, value);
        }
    }
    Ok(data)
}

/// The text between `var <elem> = JSON.parse('` and the next `');`, like the
/// regex `var elem = JSON\.parse\('(.+?)'\);` with DOTALL.
fn js_string_literal<'a>(page: &'a str, elem: &str) -> Option<&'a str> {
    let prefix = format!("var {elem} = JSON.parse('");
    let mut from = 0;
    while let Some(pos) = page[from..].find(&prefix) {
        let start = from + pos + prefix.len();
        // `.+?` needs at least one character
        let first_len = page[start..].chars().next()?.len_utf8();
        let search = start + first_len;
        if let Some(rel) = page[search..].find("');") {
            return Some(&page[start..search + rel]);
        }
        from = start;
    }
    None
}

fn stamp_epoch(v: &Json) -> PyResult<f64> {
    let text = v.as_str().ok_or_else(|| Raise("timestamp is not a string".into()))?;
    parse_stamp(text)?.epoch()
}

/// `d['StandardValue'] if 'StandardValue' in d and d['StandardValue'] != 0 else -1`
fn standard_value_or_minus_one(d: &Json) -> PyResult<f64> {
    match d.get("StandardValue") {
        None => Ok(-1.0),
        Some(v) => {
            let x = json_number(v)?;
            Ok(if x != 0.0 { x } else { -1.0 })
        }
    }
}

const MARKS: [(&str, usize); 5] =
    [("Charge", 0), ("Green > Yellow", 1), ("First Crack", 2), ("Second Crack", 4), ("Drop", 6)];

/// Temperature series, events and the optional AT and RoR devices.
fn timeseries(data: &HashMap<&'static str, Json>, p: &mut Profile) -> PyResult<()> {
    let Some(bt_value) = data.get("btData") else {
        return Ok(());
    };
    let bt = json_items(bt_value)?;
    let Some(first) = bt.first() else {
        return Ok(());
    };
    if first.get("Timestamp").is_none() {
        return Ok(());
    }
    let base = stamp_epoch(&first["Timestamp"])?;

    p.insert("mode".into(), s("C"));
    let timex: Vec<f64> = bt
        .iter()
        .map(|d| match d.get("Timestamp") {
            Some(ts) => Ok(stamp_epoch(ts)? - base),
            None => Ok(-1.0),
        })
        .collect::<PyResult<_>>()?;
    p.insert("timex".into(), floats(&timex));

    let temp2: Vec<f64> = bt.iter().map(standard_value_or_minus_one).collect::<PyResult<_>>()?;
    p.insert("temp2".into(), floats(&temp2));

    let temp1: Vec<f64> = match data.get("etData") {
        Some(et) => {
            let mut t: Vec<f64> = json_items(et)?.iter().map(standard_value_or_minus_one).collect::<PyResult<_>>()?;
            // pad with -1 or truncate so that ET has as many samples as BT
            t.resize(temp2.len(), -1.0);
            t
        }
        None => vec![-1.0; temp2.len()],
    };
    p.insert("temp1".into(), floats(&temp1));

    let mut timeindex: [i64; 8] = [-1, 0, 0, 0, 0, 0, 0, 0];
    if let Some(events) = data.get("eventData") {
        for dd in json_items(events)? {
            let slot = dd
                .get("EventName")
                .and_then(Json::as_str)
                .and_then(|name| MARKS.iter().find(|(m, _)| *m == name).map(|(_, slot)| *slot));
            let (Some(slot), Some(ts)) = (slot, dd.get("Timestamp")) else {
                continue;
            };
            let tx = stamp_epoch(ts)? - base;
            if let Some(idx) = timex.iter().position(|&t| t >= tx) {
                timeindex[slot] = idx as i64;
            }
        }
    }
    p.insert("timeindex".into(), ints(&timeindex));

    // The Python note loop appends each whole note list to `noteData` and then
    // tests `'Timestamp' in <list>`, which never matches, so no note events are
    // produced. That behavior is kept on purpose; see the crate notes.

    if data.contains_key("atData") || data.contains_key("rorData") {
        let mut devices: Vec<Device> = Vec::new();
        if let Some(at) = data.get("atData") {
            let at = json_items(at)?;
            let timex = at
                .iter()
                .map(|d| match d.get("Timestamp") {
                    Some(ts) => Ok(stamp_epoch(ts)? - base),
                    None => Ok(0.0),
                })
                .collect::<PyResult<Vec<f64>>>()?;
            devices.push(Device::new("AT", (true, false), (true, false), (false, false), timex, at)?);
        }
        if let Some(ror) = data.get("rorData") {
            let ror = json_items(ror)?;
            let timex = ror
                .iter()
                .map(|d| match d.get("Timestamp") {
                    Some(ts) => Ok(stamp_epoch(ts)? - base),
                    None => Ok(0.0),
                })
                .collect::<PyResult<Vec<f64>>>()?;
            devices.push(Device::new("RoR", (true, false), (false, false), (true, false), timex, ror)?);
        }
        write_devices(p, &devices);
    }
    Ok(())
}

/// One extra curve (AT or RoR) with the fixed style choices from roastpath.py.
struct Device {
    name: &'static str,
    lcd: (bool, bool),
    curve: (bool, bool),
    delta: (bool, bool),
    timex: Vec<f64>,
    t1: Vec<f64>,
    t2: Vec<f64>,
}

impl Device {
    /// `values` are the device samples: `StandardValue`, or -1 when missing.
    fn new(
        name: &'static str,
        lcd: (bool, bool),
        curve: (bool, bool),
        delta: (bool, bool),
        timex: Vec<f64>,
        values: &[Json],
    ) -> PyResult<Device> {
        let t1 = values
            .iter()
            .map(|d| match d.get("StandardValue") {
                Some(v) => json_number(v),
                None => Ok(-1.0),
            })
            .collect::<PyResult<Vec<f64>>>()?;
        let t2 = vec![-1.0; timex.len()];
        Ok(Device { name, lcd, curve, delta, timex, t1, t2 })
    }
}

/// Writes the extra-device keys in the order the Python code creates them.
fn write_devices(p: &mut Profile, devs: &[Device]) {
    let n = devs.len();
    let names: Vec<&str> = devs.iter().map(|d| d.name).collect();
    let empty: Vec<&str> = vec![""; n];
    let black: Vec<&str> = vec!["black"; n];
    let none: Vec<&str> = vec!["None"; n];
    let dash: Vec<&str> = vec!["-"; n];
    let default: Vec<&str> = vec!["default"; n];
    let six = vec![6.0; n];
    let one = vec![1.0; n];
    let no = vec![false; n];

    p.insert("extradevices".into(), ints(&vec![25; n]));
    p.insert("extratimex".into(), list(devs.iter().map(|d| floats(&d.timex)).collect()));
    p.insert("extratemp1".into(), list(devs.iter().map(|d| floats(&d.t1)).collect()));
    p.insert("extratemp2".into(), list(devs.iter().map(|d| floats(&d.t2)).collect()));
    p.insert("extraname1".into(), strs(&names));
    p.insert("extraname2".into(), strs(&empty));
    p.insert("extramathexpression1".into(), strs(&empty));
    p.insert("extramathexpression2".into(), strs(&empty));
    p.insert("extraLCDvisibility1".into(), bools(&devs.iter().map(|d| d.lcd.0).collect::<Vec<_>>()));
    p.insert("extraLCDvisibility2".into(), bools(&devs.iter().map(|d| d.lcd.1).collect::<Vec<_>>()));
    p.insert("extraCurveVisibility1".into(), bools(&devs.iter().map(|d| d.curve.0).collect::<Vec<_>>()));
    p.insert("extraCurveVisibility2".into(), bools(&devs.iter().map(|d| d.curve.1).collect::<Vec<_>>()));
    p.insert("extraDelta1".into(), bools(&devs.iter().map(|d| d.delta.0).collect::<Vec<_>>()));
    p.insert("extraDelta2".into(), bools(&devs.iter().map(|d| d.delta.1).collect::<Vec<_>>()));
    p.insert("extraFill1".into(), bools(&no));
    p.insert("extraFill2".into(), bools(&no));
    p.insert("extradevicecolor1".into(), strs(&black));
    p.insert("extradevicecolor2".into(), strs(&black));
    p.insert("extramarkersizes1".into(), floats(&six));
    p.insert("extramarkersizes2".into(), floats(&six));
    p.insert("extramarkers1".into(), strs(&none));
    p.insert("extramarkers2".into(), strs(&none));
    p.insert("extralinewidths1".into(), floats(&one));
    p.insert("extralinewidths2".into(), floats(&one));
    p.insert("extralinestyles1".into(), strs(&dash));
    p.insert("extralinestyles2".into(), strs(&dash));
    p.insert("extradrawstyles1".into(), strs(&default));
    p.insert("extradrawstyles2".into(), strs(&default));
}

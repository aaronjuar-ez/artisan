//! Flavour wheel graphs (`.wg` files): the data model, loading and saving.
//!
//! A `.wg` file is a Python `repr()` of a dict (written by `util.serialize`, read with
//! `ast.literal_eval`). Ported from `ApplicationWindow.getWheelGraph` and `loadWheel` in `main.py`
//! and from the `Wheel` typed dict in `atypes.py`.

use artisan_pyliteral::{parse, ParseError, Value};
use indexmap::IndexMap;

/// Keys of a wheel graph, in the order `getWheelGraph` writes them.
pub const WHEEL_KEYS: [&str; 14] = [
    "wheelnames", "segmentlengths", "segmentsalpha", "wradii", "startangle", "projection", "wheeltextsize",
    "wheelcolor", "wheelparent", "wheeledge", "wheellinewidth", "wheellinecolor", "wheeltextcolor", "wheelaspect",
];

/// Errors from reading a wheel graph.
#[derive(Debug, Clone, PartialEq)]
pub enum WheelError {
    /// The file does not start with `{`, as `loadWheel` requires.
    InvalidFormat,
    /// The file is not a valid Python literal.
    Parse(ParseError),
    /// A key holds a value of the wrong shape.
    Field(&'static str),
}

impl std::fmt::Display for WheelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WheelError::InvalidFormat => write!(f, "Invalid Wheel graph format"),
            WheelError::Parse(e) => write!(f, "{e}"),
            WheelError::Field(k) => write!(f, "wheel key {k:?} has an unexpected value"),
        }
    }
}

impl std::error::Error for WheelError {}

/// A flavour wheel graph: concentric rings of labelled segments.
#[derive(Debug, Clone, PartialEq)]
pub struct Wheel {
    /// Segment labels, one list per ring.
    pub wheelnames: Vec<Vec<String>>,
    pub segmentlengths: Vec<Vec<f64>>,
    pub segmentsalpha: Vec<Vec<f64>>,
    /// Outer radius of each ring in percent.
    pub wradii: Vec<f64>,
    pub startangle: Vec<f64>,
    pub projection: Vec<i64>,
    pub wheeltextsize: Vec<i64>,
    /// Segment colours as `#rrggbb`, one list per ring.
    pub wheelcolor: Vec<Vec<String>>,
    /// Parent segment index of each label, one list per ring.
    pub wheelparent: Vec<Vec<i64>>,
    pub wheeledge: f64,
    pub wheellinewidth: f64,
    pub wheellinecolor: String,
    pub wheeltextcolor: String,
    pub wheelaspect: f64,
}

impl Default for Wheel {
    /// The defaults of `tgraphcanvas` (`canvas.py`) that `loadWheel` falls back to.
    fn default() -> Self {
        Wheel {
            wheelnames: Vec::new(),
            segmentlengths: Vec::new(),
            segmentsalpha: Vec::new(),
            wradii: Vec::new(),
            startangle: Vec::new(),
            projection: Vec::new(),
            wheeltextsize: Vec::new(),
            wheelcolor: Vec::new(),
            wheelparent: Vec::new(),
            wheeledge: 0.01,
            wheellinewidth: 2.0,
            wheellinecolor: "#ffffff".into(),
            wheeltextcolor: "#ffffff".into(),
            wheelaspect: 1.0,
        }
    }
}

fn list_of<T>(v: &Value, f: impl Fn(&Value) -> Option<T>, key: &'static str) -> Result<Vec<T>, WheelError> {
    v.as_seq().ok_or(WheelError::Field(key))?.iter().map(|x| f(x).ok_or(WheelError::Field(key))).collect()
}

fn list_of_lists<T>(v: &Value, f: impl Fn(&Value) -> Option<T> + Copy, key: &'static str) -> Result<Vec<Vec<T>>, WheelError> {
    list_of(v, |row| list_of(row, f, key).ok(), key)
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Float(f) if f.fract() == 0.0 && f.is_finite() => Some(*f as i64),
        _ => None,
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

impl Wheel {
    /// Parses the text of a `.wg` file. See `ApplicationWindow.loadWheel`.
    pub fn parse(src: &str) -> Result<Wheel, WheelError> {
        if !src.starts_with('{') {
            return Err(WheelError::InvalidFormat);
        }
        let value = parse(src).map_err(WheelError::Parse)?;
        Wheel::from_value(&value)
    }

    /// Reads a wheel graph from a parsed dict. Missing keys take the `loadWheel` defaults.
    pub fn from_value(v: &Value) -> Result<Wheel, WheelError> {
        let d: IndexMap<String, Value> = v.clone().into_str_map().ok_or(WheelError::InvalidFormat)?;
        let mut w = Wheel::default();
        if let Some(x) = d.get("wheelnames") {
            w.wheelnames = list_of_lists(x, text, "wheelnames")?;
        }
        if let Some(x) = d.get("segmentlengths") {
            w.segmentlengths = list_of_lists(x, num, "segmentlengths")?;
        }
        if let Some(x) = d.get("segmentsalpha") {
            w.segmentsalpha = list_of_lists(x, num, "segmentsalpha")?;
        }
        if let Some(x) = d.get("wradii") {
            w.wradii = list_of(x, num, "wradii")?;
        }
        if let Some(x) = d.get("startangle") {
            w.startangle = list_of(x, num, "startangle")?;
        }
        if let Some(x) = d.get("projection") {
            w.projection = list_of(x, int, "projection")?;
        }
        if let Some(x) = d.get("wheeltextsize") {
            w.wheeltextsize = list_of(x, int, "wheeltextsize")?;
        }
        if let Some(x) = d.get("wheelcolor") {
            w.wheelcolor = list_of_lists(x, text, "wheelcolor")?;
        }
        if let Some(x) = d.get("wheelparent") {
            w.wheelparent = list_of_lists(x, int, "wheelparent")?;
        }
        if let Some(x) = d.get("wheeledge") {
            w.wheeledge = num(x).ok_or(WheelError::Field("wheeledge"))?;
        }
        if let Some(x) = d.get("wheellinewidth") {
            w.wheellinewidth = num(x).ok_or(WheelError::Field("wheellinewidth"))?;
        }
        if let Some(x) = d.get("wheellinecolor") {
            w.wheellinecolor = text(x).ok_or(WheelError::Field("wheellinecolor"))?;
        }
        if let Some(x) = d.get("wheeltextcolor") {
            w.wheeltextcolor = text(x).ok_or(WheelError::Field("wheeltextcolor"))?;
        }
        if let Some(x) = d.get("wheelaspect") {
            w.wheelaspect = num(x).ok_or(WheelError::Field("wheelaspect"))?;
        }
        Ok(w)
    }

    /// The graph as a dict in `getWheelGraph` key order, with all fourteen keys.
    pub fn to_value(&self) -> Value {
        let f2 = |rows: &Vec<Vec<f64>>| Value::List(rows.iter().map(|r| Value::List(r.iter().map(|x| Value::Float(*x)).collect())).collect());
        let i2 = |rows: &Vec<Vec<i64>>| Value::List(rows.iter().map(|r| Value::List(r.iter().map(|x| Value::Int(*x)).collect())).collect());
        let s2 = |rows: &Vec<Vec<String>>| Value::List(rows.iter().map(|r| Value::List(r.iter().map(|x| Value::Str(x.clone())).collect())).collect());
        let f1 = |xs: &Vec<f64>| Value::List(xs.iter().map(|x| Value::Float(*x)).collect());
        let i1 = |xs: &Vec<i64>| Value::List(xs.iter().map(|x| Value::Int(*x)).collect());
        let items = vec![
            (WHEEL_KEYS[0], s2(&self.wheelnames)),
            (WHEEL_KEYS[1], f2(&self.segmentlengths)),
            (WHEEL_KEYS[2], f2(&self.segmentsalpha)),
            (WHEEL_KEYS[3], f1(&self.wradii)),
            (WHEEL_KEYS[4], f1(&self.startangle)),
            (WHEEL_KEYS[5], i1(&self.projection)),
            (WHEEL_KEYS[6], i1(&self.wheeltextsize)),
            (WHEEL_KEYS[7], s2(&self.wheelcolor)),
            (WHEEL_KEYS[8], i2(&self.wheelparent)),
            (WHEEL_KEYS[9], Value::Float(self.wheeledge)),
            (WHEEL_KEYS[10], Value::Float(self.wheellinewidth)),
            (WHEEL_KEYS[11], Value::Str(self.wheellinecolor.clone())),
            (WHEEL_KEYS[12], Value::Str(self.wheeltextcolor.clone())),
            (WHEEL_KEYS[13], Value::Float(self.wheelaspect)),
        ];
        Value::Dict(items.into_iter().map(|(k, v)| (Value::Str(k.to_string()), v)).collect())
    }

    /// The text written to a `.wg` file (Python `repr` of the dict).
    pub fn to_repr(&self) -> String {
        self.to_value().to_repr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_dict_files() {
        assert_eq!(Wheel::parse("[1, 2]"), Err(WheelError::InvalidFormat));
    }

    #[test]
    fn missing_keys_take_defaults() {
        let w = Wheel::parse("{'wradii': [100.0]}").unwrap();
        assert_eq!(w.wradii, vec![100.0]);
        assert_eq!(w.wheeledge, 0.01);
        assert_eq!(w.wheellinewidth, 2.0);
        assert_eq!(w.wheellinecolor, "#ffffff");
        assert_eq!(w.wheelaspect, 1.0);
    }

    #[test]
    fn writes_all_keys_in_order() {
        let r = Wheel::default().to_repr();
        let mut last = 0;
        for k in WHEEL_KEYS {
            let p = r.find(&format!("'{k}'")).expect("key present");
            assert!(p >= last, "{k} out of order");
            last = p;
        }
    }
}

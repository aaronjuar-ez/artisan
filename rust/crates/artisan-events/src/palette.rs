//! A palette: one set of extra buttons, sliders and their quantifiers (`Palette` in `atypes.py`).
//!
//! Python stores a palette as a 28-item tuple of parallel columns. [`Palette`]
//! holds the same data as one record per button and per slider, and
//! [`Palette::from_value`] and [`Palette::to_value`] convert to and from the
//! column layout, so the `.apal` format round-trips.

use artisan_pyliteral::Value;

use crate::button::EventButton;
use crate::event::EVENT_SLIDERS;
use crate::quantifier::QuantifierConfig;
use crate::slider::{EventSlider, SliderRange};

/// Number of items in a palette tuple (`palette_entries` in `main.py`).
pub const PALETTE_ENTRIES: usize = 28;

/// Errors reading a palette tuple.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PaletteError {
    /// The palette is not a list or tuple.
    #[error("palette is not a list")]
    NotAList,
    /// Fewer than the nine button columns are present.
    #[error("palette has {0} columns, at least 9 are needed")]
    TooShort(usize),
    /// Two columns that must have the same length do not.
    #[error("column {column} has {got} items, expected {expected}")]
    ColumnLength {
        /// Index of the offending column in the palette tuple.
        column: usize,
        /// Expected length, the length of the button type column.
        expected: usize,
        /// Actual length.
        got: usize,
    },
    /// A column item has the wrong type.
    #[error("column {0} has an item of the wrong type")]
    WrongType(usize),
}

/// One palette: its extra buttons, its event sliders and the palette label.
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    /// The extra buttons, in order.
    pub buttons: Vec<EventButton>,
    /// The event sliders, normally [`EVENT_SLIDERS`] of them.
    pub sliders: Vec<EventSlider>,
    /// Name shown for the palette.
    pub label: String,
}

impl Default for Palette {
    /// The empty palette: no buttons, four default sliders, no label.
    fn default() -> Self {
        Self {
            buttons: Vec::new(),
            sliders: vec![EventSlider::default(); EVENT_SLIDERS],
            label: String::new(),
        }
    }
}

impl Palette {
    /// True if the palette has the expected number of sliders.
    pub fn is_valid(&self) -> bool {
        self.sliders.len() == EVENT_SLIDERS
    }

    /// True if the palette equals the empty palette (`makePalette(empty=True)`).
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Builds a palette from a tuple or list in the column layout.
    ///
    /// Strings must already be decoded. The nine button columns are required
    /// and must have equal lengths. Slider columns may be missing, in which
    /// case defaults are used, but a present column must have
    /// [`EVENT_SLIDERS`] items. Python takes the missing columns from the
    /// palette currently loaded instead.
    pub fn from_value(value: &Value) -> Result<Self, PaletteError> {
        let items = value.as_seq().ok_or(PaletteError::NotAList)?;
        if items.len() < 9 {
            return Err(PaletteError::TooShort(items.len()));
        }
        let types = int_col(items, 0)?;
        let values = float_col(items, 1)?;
        let actions = int_col(items, 2)?;
        let visibility = int_col(items, 3)?;
        let action_strings = str_col(items, 4)?;
        let labels = str_col(items, 5)?;
        let descriptions = str_col(items, 6)?;
        let colors = str_col(items, 7)?;
        let text_colors = str_col(items, 8)?;
        let n = types.len();
        for (column, len) in [
            (1, values.len()),
            (2, actions.len()),
            (3, visibility.len()),
            (4, action_strings.len()),
            (5, labels.len()),
            (6, descriptions.len()),
            (7, colors.len()),
            (8, text_colors.len()),
        ] {
            if len != n {
                return Err(PaletteError::ColumnLength {
                    column,
                    expected: n,
                    got: len,
                });
            }
        }
        let buttons = (0..n)
            .map(|i| EventButton {
                event_type: types[i],
                value: values[i],
                action: actions[i],
                visibility: visibility[i],
                action_string: action_strings[i].clone(),
                label: labels[i].clone(),
                description: descriptions[i].clone(),
                color: colors[i].clone(),
                text_color: text_colors[i].clone(),
            })
            .collect();

        let s = EVENT_SLIDERS;
        let sl_vis = int_col_or(items, 9, s, 0)?;
        let sl_act = int_col_or(items, 10, s, 0)?;
        let sl_cmd = str_col_or(items, 11, s, "")?;
        let sl_off = float_col_or(items, 12, s, 0.0)?;
        let sl_fac = float_col_or(items, 13, s, 1.0)?;
        let q_active = int_col_or(items, 14, s, 0)?;
        let q_source = int_col_or(items, 15, s, 0)?;
        let q_min = int_col_or(items, 16, s, 0)?;
        let q_max = int_col_or(items, 17, s, 100)?;
        let q_coarse = int_col_or(items, 18, s, 0)?;
        let sl_min = int_col_or(items, 19, s, 0)?;
        let sl_max = int_col_or(items, 20, s, 100)?;
        let sl_coarse = int_col_or(items, 21, s, 0)?;
        let sl_temp = int_col_or(items, 22, s, 0)?;
        let sl_units = str_col_or(items, 23, s, "")?;
        let sl_bern = int_col_or(items, 24, s, 0)?;
        let label = match items.get(25) {
            None => String::new(),
            Some(v) => v
                .as_str()
                .map(str::to_owned)
                .ok_or(PaletteError::WrongType(25))?,
        };
        let q_action = int_col_or(items, 26, s, 0)?;
        let q_sv = int_col_or(items, 27, s, 0)?;

        let sliders = (0..s)
            .map(|i| EventSlider {
                visibility: sl_vis[i],
                action: sl_act[i],
                command: sl_cmd[i].clone(),
                offset: sl_off[i],
                factor: sl_fac[i],
                range: SliderRange {
                    min: sl_min[i],
                    max: sl_max[i],
                    coarse: sl_coarse[i],
                },
                temp: sl_temp[i] != 0,
                units: sl_units[i].clone(),
                bernoulli: sl_bern[i] != 0,
                quantifier: QuantifierConfig {
                    active: q_active[i] != 0,
                    source: q_source[i],
                    sv_mode: q_sv[i] != 0,
                    min: q_min[i],
                    max: q_max[i],
                    coarse: q_coarse[i],
                    action: q_action[i] != 0,
                },
            })
            .collect();

        Ok(Self {
            buttons,
            sliders,
            label,
        })
    }

    /// The palette as a 28-item list in the column layout (`makePalette`).
    ///
    /// Strings are returned as text. Escaping for the file is done by the caller.
    pub fn to_value(&self) -> Value {
        let b = &self.buttons;
        let s = &self.sliders;
        let ints = |f: &dyn Fn(&EventSlider) -> i64| {
            Value::List(s.iter().map(|x| Value::Int(f(x))).collect())
        };
        let flags = |f: &dyn Fn(&EventSlider) -> bool| {
            Value::List(s.iter().map(|x| Value::Int(f(x) as i64)).collect())
        };
        let floats = |f: &dyn Fn(&EventSlider) -> f64| {
            Value::List(s.iter().map(|x| Value::Float(f(x))).collect())
        };
        let strs = |f: &dyn Fn(&EventSlider) -> String| {
            Value::List(s.iter().map(|x| Value::Str(f(x))).collect())
        };
        let bint = |f: &dyn Fn(&EventButton) -> i64| {
            Value::List(b.iter().map(|x| Value::Int(f(x))).collect())
        };
        let bstr = |f: &dyn Fn(&EventButton) -> String| {
            Value::List(b.iter().map(|x| Value::Str(f(x))).collect())
        };
        Value::List(vec![
            bint(&|x| x.event_type),
            Value::List(b.iter().map(|x| Value::Float(x.value)).collect()),
            bint(&|x| x.action),
            bint(&|x| x.visibility),
            bstr(&|x| x.action_string.clone()),
            bstr(&|x| x.label.clone()),
            bstr(&|x| x.description.clone()),
            bstr(&|x| x.color.clone()),
            bstr(&|x| x.text_color.clone()),
            ints(&|x| x.visibility),
            ints(&|x| x.action),
            strs(&|x| x.command.clone()),
            floats(&|x| x.offset),
            floats(&|x| x.factor),
            flags(&|x| x.quantifier.active),
            ints(&|x| x.quantifier.source),
            ints(&|x| x.quantifier.min),
            ints(&|x| x.quantifier.max),
            ints(&|x| x.quantifier.coarse),
            ints(&|x| x.range.min),
            ints(&|x| x.range.max),
            ints(&|x| x.range.coarse),
            flags(&|x| x.temp),
            strs(&|x| x.units.clone()),
            flags(&|x| x.bernoulli),
            Value::Str(self.label.clone()),
            flags(&|x| x.quantifier.action),
            flags(&|x| x.quantifier.sv_mode),
        ])
    }
}

fn int_col(items: &[Value], column: usize) -> Result<Vec<i64>, PaletteError> {
    let seq = items[column]
        .as_seq()
        .ok_or(PaletteError::WrongType(column))?;
    seq.iter()
        .map(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().map(|f| f.trunc() as i64))
                .ok_or(PaletteError::WrongType(column))
        })
        .collect()
}

fn float_col(items: &[Value], column: usize) -> Result<Vec<f64>, PaletteError> {
    let seq = items[column]
        .as_seq()
        .ok_or(PaletteError::WrongType(column))?;
    seq.iter()
        .map(|v| v.as_f64().ok_or(PaletteError::WrongType(column)))
        .collect()
}

fn str_col(items: &[Value], column: usize) -> Result<Vec<String>, PaletteError> {
    let seq = items[column]
        .as_seq()
        .ok_or(PaletteError::WrongType(column))?;
    seq.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or(PaletteError::WrongType(column))
        })
        .collect()
}

/// An optional slider column: `default` repeated `n` times if absent, else the column (which must have `n` items).
fn slider_col<T: Clone>(
    items: &[Value],
    column: usize,
    n: usize,
    default: T,
    read: fn(&[Value], usize) -> Result<Vec<T>, PaletteError>,
) -> Result<Vec<T>, PaletteError> {
    if items.len() <= column {
        return Ok(vec![default; n]);
    }
    let col = read(items, column)?;
    if col.len() != n {
        return Err(PaletteError::ColumnLength {
            column,
            expected: n,
            got: col.len(),
        });
    }
    Ok(col)
}

fn int_col_or(
    items: &[Value],
    column: usize,
    n: usize,
    default: i64,
) -> Result<Vec<i64>, PaletteError> {
    slider_col(items, column, n, default, int_col)
}

fn float_col_or(
    items: &[Value],
    column: usize,
    n: usize,
    default: f64,
) -> Result<Vec<f64>, PaletteError> {
    slider_col(items, column, n, default, float_col)
}

fn str_col_or(
    items: &[Value],
    column: usize,
    n: usize,
    default: &str,
) -> Result<Vec<String>, PaletteError> {
    slider_col(items, column, n, default.to_owned(), str_col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_empty_and_valid() {
        let p = Palette::default();
        assert!(p.is_empty());
        assert!(p.is_valid());
        let v = p.to_value();
        let items = v.as_seq().unwrap();
        assert_eq!(items.len(), PALETTE_ENTRIES);
    }

    #[test]
    fn round_trips_through_columns() {
        let p = Palette {
            buttons: vec![EventButton {
                event_type: 5,
                value: 1.1,
                action: 1,
                visibility: 1,
                action_string: "x{}".into(),
                label: "+1".into(),
                description: "d".into(),
                color: "#fff".into(),
                text_color: "#000".into(),
            }],
            sliders: vec![
                EventSlider {
                    action: 2,
                    command: "w {}".into(),
                    offset: 1.5,
                    factor: 0.5,
                    range: SliderRange {
                        min: 10,
                        max: 90,
                        coarse: 1,
                    },
                    temp: true,
                    units: "C".into(),
                    bernoulli: true,
                    quantifier: QuantifierConfig {
                        active: true,
                        source: 1,
                        sv_mode: true,
                        min: 20,
                        max: 80,
                        coarse: 2,
                        action: true,
                    },
                    ..EventSlider::default()
                },
                EventSlider::default(),
                EventSlider::default(),
                EventSlider::default(),
            ],
            label: "Roast A".into(),
        };
        let back = Palette::from_value(&p.to_value()).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn missing_slider_columns_take_defaults() {
        let mut items = match Palette::default().to_value() {
            Value::List(v) => v,
            _ => unreachable!(),
        };
        items.truncate(9);
        let p = Palette::from_value(&Value::List(items)).unwrap();
        assert_eq!(p.sliders, vec![EventSlider::default(); 4]);
    }

    #[test]
    fn rejects_mismatched_button_columns() {
        let items = vec![
            Value::List(vec![Value::Int(0), Value::Int(1)]),
            Value::List(vec![Value::Float(0.0)]),
            Value::List(vec![]),
            Value::List(vec![]),
            Value::List(vec![]),
            Value::List(vec![]),
            Value::List(vec![]),
            Value::List(vec![]),
            Value::List(vec![]),
        ];
        assert_eq!(
            Palette::from_value(&Value::List(items)),
            Err(PaletteError::ColumnLength {
                column: 1,
                expected: 2,
                got: 1
            })
        );
    }
}

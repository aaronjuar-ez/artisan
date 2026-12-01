//! The `.apal` palette file: a Python `repr()` of a dict.
//!
//! The dict maps `"0"` to `"9"` to palettes, and `"maxlen"` to a list of
//! integers. Each palette is a list in the column layout of [`Palette`], with
//! every string written with the `unicode_escape` codec. Artisan saves it
//! with `serialize` (`repr`) and loads it with `ast.literal_eval`.

use artisan_pyliteral::Value;

use crate::escape::{decode_local_or, encode_local};
use crate::palette::{Palette, PaletteError};

/// Number of palettes in a file (`max_palettes` in `main.py`).
pub const MAX_PALETTES: usize = 10;

/// Errors reading a `.apal` file.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ApalError {
    /// The text is not a valid Python literal.
    #[error("palette file is not a Python literal: {0}")]
    Syntax(String),
    /// The literal is not a dictionary.
    #[error("palette file is not a dictionary")]
    NotADict,
    /// A palette key is missing.
    #[error("palette {0} is missing")]
    MissingPalette(usize),
    /// A palette has an invalid layout.
    #[error("palette {0}: {1}")]
    Palette(usize, PaletteError),
    /// `maxlen` is missing or is not a list of integers.
    #[error("'maxlen' must be a list of integers")]
    MaxLen,
}

/// The contents of a `.apal` file.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteBook {
    /// The palettes, indexed by palette number (`0..MAX_PALETTES`).
    pub palettes: Vec<Palette>,
    /// `maxlen`: the maximum number of buttons per palette, one entry per palette.
    pub max_lengths: Vec<i64>,
}

impl Default for PaletteBook {
    fn default() -> Self {
        Self {
            palettes: vec![Palette::default(); MAX_PALETTES],
            max_lengths: vec![0; MAX_PALETTES],
        }
    }
}

/// Parses the text of a `.apal` file.
///
/// Palette entries that are `None` keep the empty default. Python keeps the
/// palette that is already loaded instead. Undecodable strings become empty.
///
/// ```
/// use artisan_events::apal::{parse_apal, write_apal, PaletteBook};
/// let book = PaletteBook::default();
/// let text = write_apal(&book);
/// assert_eq!(parse_apal(&text).unwrap(), book);
/// ```
pub fn parse_apal(src: &str) -> Result<PaletteBook, ApalError> {
    let root = artisan_pyliteral::parse(src).map_err(|e| ApalError::Syntax(e.to_string()))?;
    if !matches!(root, Value::Dict(_)) {
        return Err(ApalError::NotADict);
    }
    let max_lengths = root
        .get("maxlen")
        .and_then(Value::as_seq)
        .and_then(|items| {
            items
                .iter()
                .map(Value::as_i64)
                .collect::<Option<Vec<i64>>>()
        })
        .ok_or(ApalError::MaxLen)?;

    let mut palettes = vec![Palette::default(); MAX_PALETTES];
    for (i, slot) in palettes.iter_mut().enumerate() {
        let entry = root
            .get(&i.to_string())
            .ok_or(ApalError::MissingPalette(i))?;
        if matches!(entry, Value::None) {
            continue;
        }
        let decoded = decode_tree(entry);
        *slot = Palette::from_value(&decoded).map_err(|e| ApalError::Palette(i, e))?;
    }
    Ok(PaletteBook {
        palettes,
        max_lengths,
    })
}

/// Writes a `.apal` file's text, as Python's `repr` of the palette dict.
pub fn write_apal(book: &PaletteBook) -> String {
    let mut pairs: Vec<(Value, Value)> = book
        .palettes
        .iter()
        .enumerate()
        .map(|(i, p)| (Value::Str(i.to_string()), encode_tree(&p.to_value())))
        .collect();
    pairs.push((
        Value::Str("maxlen".to_owned()),
        Value::List(book.max_lengths.iter().map(|&m| Value::Int(m)).collect()),
    ));
    Value::Dict(pairs).to_repr()
}

/// Escapes every string in a value tree with the `unicode_escape` codec.
fn encode_tree(v: &Value) -> Value {
    map_strings(v, &|s| encode_local(s))
}

/// Decodes every string in a value tree, substituting `""` for undecodable ones.
fn decode_tree(v: &Value) -> Value {
    map_strings(v, &|s| decode_local_or(s, ""))
}

fn map_strings(v: &Value, f: &dyn Fn(&str) -> String) -> Value {
    match v {
        Value::Str(s) => Value::Str(f(s)),
        Value::List(items) => Value::List(items.iter().map(|x| map_strings(x, f)).collect()),
        Value::Tuple(items) => Value::List(items.iter().map(|x| map_strings(x, f)).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::button::EventButton;

    #[test]
    fn writes_python_style_repr() {
        let mut book = PaletteBook::default();
        book.palettes[0].label = "Ä".into();
        book.max_lengths = vec![8; MAX_PALETTES];
        let text = write_apal(&book);
        assert!(text.starts_with("{'0': [[], [], [], [], [], [], [], [], [], [0, 0, 0, 0], "));
        assert!(text.contains("'\\xc4'") || text.contains("\\xc4"));
        assert!(text.ends_with("'maxlen': [8, 8, 8, 8, 8, 8, 8, 8, 8, 8]}"));
    }

    #[test]
    fn round_trips_a_populated_book() {
        let mut book = PaletteBook::default();
        book.palettes[3] = Palette {
            buttons: vec![EventButton {
                event_type: 9,
                value: 0.0,
                action: 4,
                visibility: 1,
                action_string: "writem(1,2,[3])".into(),
                label: "Burner\u{2013}up".into(),
                description: "tab\there".into(),
                color: "#00ff00".into(),
                text_color: "#000000".into(),
            }],
            label: "Fan \u{1F525}".into(),
            ..Palette::default()
        };
        book.max_lengths = vec![6, 6, 6, 6, 6, 6, 6, 6, 6, 6];
        let text = write_apal(&book);
        assert_eq!(parse_apal(&text).unwrap(), book);
    }

    #[test]
    fn reads_hand_written_file() {
        let text = "{'0': [[5], [1.1], [1], [1], ['x\\u00e4'], ['Lab'], ['d'], ['#fff'], ['#000'], [0,0,0,0], [0,0,0,0], ['','','',''], [0.0,0.0,0.0,0.0], [1.0,1.0,1.0,1.0], [0,0,0,0], [0,0,0,0], [0,0,0,0], [100,100,100,100], [0,0,0,0], [0,0,0,0], [100,100,100,100], [0,0,0,0], [0,0,0,0], ['','','',''], [0,0,0,0], 'Shown', [0,0,0,0], [0,0,0,0]], '1': None, '2': None, '3': None, '4': None, '5': None, '6': None, '7': None, '8': None, '9': None, 'maxlen': [3, 3, 3, 3, 3, 3, 3, 3, 3, 3]}";
        let book = parse_apal(text).unwrap();
        assert_eq!(book.palettes[0].buttons[0].action_string, "xä");
        assert_eq!(book.palettes[0].label, "Shown");
        assert_eq!(book.max_lengths, vec![3; 10]);
    }

    #[test]
    fn rejects_bad_files() {
        assert!(matches!(parse_apal("[1, 2]"), Err(ApalError::NotADict)));
        assert!(matches!(
            parse_apal("{'maxlen': []}"),
            Err(ApalError::MissingPalette(0))
        ));
        assert!(matches!(parse_apal("{'0': 1"), Err(ApalError::Syntax(_))));
    }
}

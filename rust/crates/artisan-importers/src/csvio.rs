//! CSV reading that behaves like Python's `csv.reader` for the importers.

use crate::ImportError;

/// Reads all records of `text` with the given delimiter. Ragged rows are allowed;
/// callers check the lengths themselves, as the Python code does.
pub(crate) fn read_rows(text: &str, delimiter: u8) -> Result<Vec<Vec<String>>, ImportError> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record?;
        rows.push(record.iter().map(str::to_owned).collect());
    }
    Ok(rows)
}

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

#[cfg(test)]
mod tests {
    use super::read_rows;

    #[test]
    fn blank_lines_are_skipped_and_ragged_rows_kept() {
        // Python's csv.reader yields [] for a blank line; this reader skips it.
        let rows = read_rows("a,b\n\n1,2,3\n4\n", b',').unwrap();
        assert_eq!(rows, vec![vec!["a", "b"], vec!["1", "2", "3"], vec!["4"]]);
    }

    #[test]
    fn quoted_fields_and_semicolons() {
        let rows = read_rows("x;\"y;z\"\n", b';').unwrap();
        assert_eq!(rows, vec![vec!["x", "y;z"]]);
    }
}

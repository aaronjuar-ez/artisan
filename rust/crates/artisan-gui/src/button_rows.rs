//! Rows of the palette's event buttons, as Python's `realignbuttons` (main.py) lays them out.
//!
//! - Buttons before the first visible one are not placed: they are for actions only and do not
//!   take a place in the first row. With no visible button at all, placing starts at the first.
//! - From there, buttons fill rows of `per_row` (`buttonlistmaxlen`) in order. A hidden button
//!   still takes its place in the row; it is just not shown.
//! - There are at most [`ROWS`] rows (`NUMBER_OF_EXTRABUTTON_ROWS`); buttons past them are not
//!   placed.
//!
//! Python centres each bar (a stretch on both sides); the strip does the same.

/// Python `NUMBER_OF_EXTRABUTTON_ROWS`.
pub const ROWS: usize = 10;

/// The indices of the shown buttons, row by row. `visible[i]` is button `i`'s visibility.
/// Empty rows are left out.
pub fn button_rows(visible: &[bool], per_row: usize) -> Vec<Vec<usize>> {
    let per_row = per_row.max(1);
    let first = visible.iter().position(|&v| v).unwrap_or(0);
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for (slot, i) in (first..visible.len()).enumerate() {
        let row = slot / per_row;
        if row >= ROWS {
            break;
        }
        if rows.len() <= row {
            rows.push(Vec::new());
        }
        if visible[i] {
            rows[row].push(i);
        }
    }
    rows.retain(|r| !r.is_empty());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fill_in_order() {
        assert_eq!(button_rows(&[true; 5], 2), vec![vec![0, 1], vec![2, 3], vec![4]]);
        assert_eq!(button_rows(&[true; 3], 14), vec![vec![0, 1, 2]]);
        assert!(button_rows(&[], 14).is_empty());
    }

    #[test]
    fn leading_hidden_buttons_take_no_place() {
        // buttons 0 and 1 are hidden action buttons; the first row starts at 2
        let visible = [false, false, true, true, true];
        assert_eq!(button_rows(&visible, 2), vec![vec![2, 3], vec![4]]);
    }

    #[test]
    fn hidden_buttons_later_keep_their_place() {
        let visible = [true, false, true, true];
        assert_eq!(button_rows(&visible, 2), vec![vec![0], vec![2, 3]]);
    }

    #[test]
    fn all_hidden_shows_nothing() {
        assert!(button_rows(&[false, false], 1).is_empty());
    }

    #[test]
    fn rows_stop_at_ten() {
        let rows = button_rows(&[true; 25], 2);
        assert_eq!(rows.len(), ROWS);
        assert_eq!(rows.last(), Some(&vec![18, 19]));
    }
}

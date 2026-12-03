//! Register sequence computation for the S7 read optimizer (artisan `util.min_blocks` / `max_blocks`).

/// Connected blocks of minimal count from an unsorted register list, as inclusive (start, end) pairs.
/// Mirrors `artisanlib.util.min_blocks`: consecutive or duplicate registers merge, gaps split.
pub fn min_blocks(registers: &[u32]) -> Vec<(u32, u32)> {
    let mut sorted = registers.to_vec();
    sorted.sort_unstable();
    let (Some(&first), Some(&last)) = (sorted.first(), sorted.last()) else {
        return Vec::new();
    };
    let mut blocks = Vec::new();
    let mut start = first;
    for pair in sorted.windows(2) {
        let (s, e) = (pair[0], pair[1]);
        if s + 1 < e {
            blocks.push((start, s));
            start = e;
        }
    }
    blocks.push((start, last));
    blocks
}

/// Blocks of at most `max_register_segment` registers, from a sorted list, as inclusive pairs.
/// Mirrors `artisanlib.util.max_blocks`, ignoring gaps inside a segment.
pub fn max_blocks(registers: &[u32], max_register_segment: u32) -> Vec<(u32, u32)> {
    let mut sorted = registers.to_vec();
    sorted.sort_unstable();
    let mut res = Vec::new();
    let mut start: Option<u32> = None;
    let mut last: Option<u32> = None;
    for &register in &sorted {
        match start {
            None => start = Some(register),
            Some(s) => {
                let limit = i64::from(s) + i64::from(max_register_segment) - 1;
                if last.is_some() && i64::from(register) > limit {
                    if let (Some(st), Some(l)) = (start, last) {
                        res.push((st, l));
                    }
                    start = Some(register);
                }
            }
        }
        last = Some(register);
    }
    if let (Some(st), Some(l)) = (start, last) {
        res.push((st, l));
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_blocks_docstring_example() {
        let regs = [12392, 12393, 12394, 12462, 12463, 12465];
        assert_eq!(min_blocks(&regs), vec![(12392, 12394), (12462, 12463), (12465, 12465)]);
    }

    #[test]
    fn min_blocks_merges_consecutive_and_duplicates() {
        assert_eq!(min_blocks(&[10, 11]), vec![(10, 11)]);
        assert_eq!(min_blocks(&[10, 10, 11]), vec![(10, 11)]);
        assert_eq!(min_blocks(&[10, 11, 12, 13]), vec![(10, 13)]);
        assert_eq!(min_blocks(&[13, 10, 12, 11]), vec![(10, 13)], "input order does not matter");
    }

    #[test]
    fn min_blocks_single_and_empty() {
        assert_eq!(min_blocks(&[7]), vec![(7, 7)]);
        assert_eq!(min_blocks(&[]), Vec::<(u32, u32)>::new());
    }

    #[test]
    fn max_blocks_splits_on_segment_length() {
        assert_eq!(max_blocks(&[0, 1, 2, 3], 100), vec![(0, 3)]);
        assert_eq!(max_blocks(&[0, 50, 99, 100, 150], 100), vec![(0, 99), (100, 150)]);
        assert_eq!(max_blocks(&[0, 200], 100), vec![(0, 0), (200, 200)]);
        assert_eq!(max_blocks(&[], 100), Vec::<(u32, u32)>::new());
    }
}

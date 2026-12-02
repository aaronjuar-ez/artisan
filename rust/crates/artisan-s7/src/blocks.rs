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

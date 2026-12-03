//! Register block optimisation. Private copies of Artisan's `max_blocks` and
//! `min_blocks` (`artisanlib/util.py`). Both return inclusive `(start, end)` pairs.

/// Splits sorted registers into blocks of at most `max_register_segment` registers,
/// starting each block at its first register. Gaps are ignored.
pub(crate) fn max_blocks(registers: &[u16], max_register_segment: u32) -> Vec<(u16, u16)> {
    let mut sorted = registers.to_vec();
    sorted.sort_unstable();
    let mut res = Vec::new();
    let mut start: Option<u16> = None;
    let mut last: Option<u16> = None;
    for &register in &sorted {
        match start {
            None => start = Some(register),
            Some(s)
                if u32::from(register) > u32::from(s) + max_register_segment.saturating_sub(1) =>
            {
                if let Some(l) = last {
                    res.push((s, l));
                }
                start = Some(register);
            }
            Some(_) => {}
        }
        last = Some(register);
    }
    if let (Some(s), Some(l)) = (start, last) {
        res.push((s, l));
    }
    res
}

/// Joins registers into the fewest blocks that contain no gaps. Blocks are split
/// wherever two successive registers are more than one apart.
pub(crate) fn min_blocks(registers: &[u16]) -> Vec<(u16, u16)> {
    let mut sorted = registers.to_vec();
    sorted.sort_unstable();
    let (Some(&first), Some(&last)) = (sorted.first(), sorted.last()) else {
        return Vec::new();
    };
    // edges: first, then (end of block, start of next block) pairs at each gap, then last
    let mut edges = vec![first];
    for pair in sorted.windows(2) {
        let (s, e) = (pair[0], pair[1]);
        if u32::from(s) + 1 < u32::from(e) {
            edges.push(s);
            edges.push(e);
        }
    }
    edges.push(last);
    edges.chunks_exact(2).map(|c| (c[0], c[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_blocks_matches_python_cases() {
        type Case<'a> = (&'a [u16], u32, &'a [(u16, u16)]);
        let cases: &[Case] = &[
            (
                &[0, 2, 20, 1040, 1105, 1215],
                100,
                &[(0, 20), (1040, 1105), (1215, 1215)],
            ),
            (&[0, 10], 100, &[(0, 10)]),
            (&[0, 99], 100, &[(0, 99)]),
            (&[0, 100], 100, &[(0, 0), (100, 100)]),
            (&[1, 5, 112, 120], 100, &[(1, 5), (112, 120)]),
            (
                &[0, 99, 100, 199, 200, 299, 300, 320, 350],
                100,
                &[(0, 99), (100, 199), (200, 299), (300, 350)],
            ),
            (&[], 100, &[]),
            (&[42], 100, &[(42, 42)]),
            (&[100, 50, 200, 75], 100, &[(50, 100), (200, 200)]),
            (
                &[0, 1, 1000, 1001, 2000],
                100,
                &[(0, 1), (1000, 1001), (2000, 2000)],
            ),
        ];
        for (regs, seg, expected) in cases {
            assert_eq!(max_blocks(regs, *seg), *expected, "registers {regs:?}");
        }
    }

    #[test]
    fn max_blocks_splits_long_runs() {
        let regs: Vec<u16> = (0..250).collect();
        assert_eq!(
            max_blocks(&regs, 100),
            vec![(0, 99), (100, 199), (200, 249)]
        );
    }

    #[test]
    fn min_blocks_matches_python_case() {
        let regs = [12392, 12393, 12394, 12462, 12463, 12465];
        assert_eq!(
            min_blocks(&regs),
            vec![(12392, 12394), (12462, 12463), (12465, 12465)]
        );
    }

    #[test]
    fn min_blocks_edge_cases() {
        assert_eq!(min_blocks(&[]), Vec::<(u16, u16)>::new());
        assert_eq!(min_blocks(&[42]), vec![(42, 42)]);
        assert_eq!(min_blocks(&[5, 5]), vec![(5, 5)]);
        assert_eq!(min_blocks(&[5, 5, 6]), vec![(5, 6)]);
        assert_eq!(min_blocks(&[10, 12]), vec![(10, 10), (12, 12)]);
        assert_eq!(min_blocks(&[12, 10, 11]), vec![(10, 12)]);
    }

    #[test]
    fn min_blocks_does_not_overflow_at_top_of_range() {
        assert_eq!(min_blocks(&[65534, 65535]), vec![(65534, 65535)]);
    }
}

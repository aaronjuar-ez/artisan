//! Array helpers for roast profile data, ported from `artisanlib/util.py`.
//!
//! The sentinel `-1` marks a missing reading throughout Artisan's profile arrays.
//! Several functions below depend on that convention.

/// Interpolates gaps marked by `-1` in a series of readings.
///
/// Rules, from the Python original:
///
/// * A gap of `-1` values is filled by linear interpolation between the readings on
///   either side, provided the gap is at most `interpolate_max` values long.
/// * A leading run of `-1` (within the first five values) takes the first valid
///   reading.
/// * Trailing `-1` values, with no valid reading after them, are kept as they are.
/// * Gaps longer than `interpolate_max` are kept as `-1`.
///
/// The result always has the same length as the input.
///
/// ```
/// use artisan_units::fill_gaps;
/// assert_eq!(fill_gaps(&[10.0, -1.0, 20.0], 3), vec![10.0, 15.0, 20.0]);
/// assert_eq!(fill_gaps(&[1.0, 2.0, -1.0], 3), vec![1.0, 2.0, -1.0]);
/// ```
pub fn fill_gaps(ll: &[f64], interpolate_max: usize) -> Vec<f64> {
    let mut res: Vec<f64> = Vec::with_capacity(ll.len());
    let mut last_val: f64 = -1.0;
    let mut skip: usize = 0;
    for (i, &e) in ll.iter().enumerate() {
        if i < skip {
            continue;
        }
        if i == 0 && e == -1.0 && last_val == -1.0 {
            // a prefix of -1 is replaced by the first non -1 value within the first five entries
            let s = ll
                .iter()
                .take(5)
                .find(|&&ee| ee != -1.0)
                .copied()
                .unwrap_or(-1.0);
            res.push(s);
            last_val = s;
        } else if e == -1.0 && last_val != -1.0 {
            let next = ll
                .iter()
                .enumerate()
                .skip(i + 1)
                .find(|&(_, &v)| v != -1.0);
            match next {
                None => {
                    // no further valid values: keep the tail as it is
                    res.extend_from_slice(&ll[i..]);
                    return res;
                }
                Some((next_idx, &next_val)) => {
                    let gap = next_idx - i;
                    if interpolate_max < gap {
                        // gap too big: keep the -1 values
                        res.extend_from_slice(&ll[i..next_idx]);
                    } else {
                        let step = (next_val - last_val) / (gap as f64 + 1.0);
                        for _ in 0..gap {
                            last_val += step;
                            res.push(last_val);
                        }
                    }
                    skip = next_idx;
                }
            }
        } else {
            res.push(e);
            last_val = e;
        }
    }
    res
}

/// Removes runs of repeated readings, then interpolates the removed values back.
///
/// A repeat of the previous value is replaced by `-1`, unless the previous 20 entries
/// were already all `-1`. The first and last readings are always restored from the
/// input. The result is passed through [`fill_gaps`] with `interpolate_max = 100`, so
/// flat stretches are reconstructed by interpolation.
///
/// ```
/// use artisan_units::replace_duplicates;
/// assert_eq!(replace_duplicates(&[5.0, 5.0, 5.0, 5.0]), vec![5.0, 5.0, 5.0, 5.0]);
/// ```
pub fn replace_duplicates(data: &[f64]) -> Vec<f64> {
    const MAX_ELIMINATIONS: usize = 20;
    let mut lv: f64 = -1.0;
    let mut data_core: Vec<f64> = Vec::with_capacity(data.len());
    for &v in data {
        let window_start = data_core.len() - MAX_ELIMINATIONS.min(data_core.len());
        let window_all_gaps = data_core[window_start..].iter().all(|&x| x == -1.0);
        if v == lv && !window_all_gaps {
            data_core.push(-1.0);
        } else {
            data_core.push(v);
            lv = v;
        }
    }
    // restore the first and last reading
    if let (Some(&last), Some(core_last)) = (data.last(), data_core.last_mut()) {
        *core_last = last;
    }
    fill_gaps(&data_core, 100)
}

/// Returns the index of the entry of sorted `timearray` closest to `time`.
///
/// With `nearest` set, the closer of the two neighbours is returned (ties go to the
/// later entry). Without it, the index of the last entry `<= time` is returned.
///
/// Returns `None` for an empty array or a time before the first entry (Python returns
/// `-1`). A time after the last entry returns the last index when `nearest` is set.
///
/// ```
/// use artisan_units::timearray2index;
/// let t = [0.0, 1.0, 2.0, 3.0, 4.0];
/// assert_eq!(timearray2index(&t, 1.3, true), Some(1));
/// assert_eq!(timearray2index(&t, 1.8, false), Some(2));
/// assert_eq!(timearray2index(&[], 1.0, true), None);
/// ```
pub fn timearray2index(timearray: &[f64], time: f64, nearest: bool) -> Option<usize> {
    // bisect_right: first index whose value is strictly greater than `time`
    let i = timearray.partition_point(|&x| x <= time);
    if i == 0 {
        return None;
    }
    let use_previous = nearest
        && (i == timearray.len() || (time - timearray[i]).abs() > (time - timearray[i - 1]).abs());
    if use_previous {
        Some(i - 1)
    } else {
        Some(i)
    }
}

/// Finds the index of the turning point (minimum positive temperature) of a roast.
///
/// `timeindex` holds the eight profile markers `[CHARGE, TP, DRYe, FCs, FCe, SCs, SCe,
/// DROP]`. `-1` (for `timeindex[0]`) or `0` (for the others) means "not set". The search
/// covers the range from the start of roast to the end of roast or first crack. It
/// returns the index with the lowest positive temperature found there, or `0` if there
/// is none.
///
/// If `temp` is shorter than `timex`, the missing entries are skipped (Python raises
/// `IndexError`).
///
/// ```
/// use artisan_units::find_tp_index;
/// let timeindex = [0_i64; 8];
/// assert_eq!(find_tp_index(&timeindex, &[0.0, 1.0, 2.0, 3.0, 4.0], &[200.0, 180.0, 160.0, 170.0, 190.0]), 2);
/// ```
pub fn find_tp_index(timeindex: &[i64; 8], timex: &[f64], temp: &[f64]) -> usize {
    let mut tp: f64 = 1000.0;
    let mut idx: usize = 0;
    let mut start: i64 = 0;
    let mut end: i64 = timex.len() as i64;
    // only consider indices until the end of roast and not beyond
    let eor_index = if timeindex[6] != 0 { timeindex[6] } else { end };
    if start < eor_index && eor_index < end {
        end = eor_index;
    }
    // only consider indices until first crack and not beyond
    let fcs_index = if timeindex[2] != 0 { timeindex[2] } else { end };
    if start < fcs_index && fcs_index < end {
        end = fcs_index;
    }
    // only consider indices from start of roast on and not before
    let sor_index = if timeindex[0] != -1 { timeindex[0] } else { start };
    if start < sor_index && sor_index < end {
        start = sor_index;
    }
    for i in (start..end).rev() {
        let Some(&t) = temp.get(i as usize) else {
            continue;
        };
        if t > 0.0 && t < tp {
            tp = t;
            idx = i as usize;
        }
    }
    idx
}

/// Python-style lookup: negative indices count from the end, out of range gives `None`.
fn py_index(values: &[f64], index: i64) -> Option<f64> {
    let len = values.len() as i64;
    let real = if index < 0 { index + len } else { index };
    if (0..len).contains(&real) {
        Some(values[real as usize])
    } else {
        None
    }
}

/// Returns the total roast time in seconds from `timeindex` and `timex`.
///
/// The start is `timex[timeindex[0]]` (or `0` if unset) and the end is
/// `timex[timeindex[6]]` (or the last reading if unset). Returns `None` if `timex` is
/// empty, `timeindex` has fewer than seven entries, or a start index is out of range.
///
/// ```
/// use artisan_units::roast_time;
/// let timeindex = [0_i64, 0, 0, 0, 0, 0, 3, 0];
/// assert_eq!(roast_time(&timeindex, &[0.0, 60.0, 120.0, 240.0]), Some(240.0));
/// ```
pub fn roast_time(timeindex: &[i64], timex: &[f64]) -> Option<f64> {
    if timex.is_empty() || timeindex.len() < 7 {
        return None;
    }
    let len = timex.len() as i64;
    let starttime = if timeindex[0] != -1 && timeindex[0] < len {
        py_index(timex, timeindex[0])?
    } else {
        0.0
    };
    let endtime = if timeindex[6] > 0 && timeindex[6] < len {
        timex[timeindex[6] as usize]
    } else {
        timex[timex.len() - 1]
    };
    Some(endtime - starttime)
}

/// Splits sorted register addresses into segments of at most `max_register_segment` registers.
///
/// Input is sorted first. A segment is a `(first, last)` pair of register addresses and
/// starts a new segment when a register is more than `max_register_segment - 1` above
/// the segment start.
///
/// ```
/// use artisan_units::max_blocks;
/// assert_eq!(max_blocks(&[0, 100], 100), vec![(0, 0), (100, 100)]);
/// ```
pub fn max_blocks(registers: &[i64], max_register_segment: i64) -> Vec<(i64, i64)> {
    let mut sorted = registers.to_vec();
    sorted.sort_unstable();
    let mut res = Vec::new();
    let mut current: Option<(i64, i64)> = None;
    for &register in &sorted {
        current = Some(match current {
            None => (register, register),
            Some((start, last)) if register > start + max_register_segment - 1 => {
                res.push((start, last));
                (register, register)
            }
            Some((start, _)) => (start, register),
        });
    }
    if let Some(block) = current {
        res.push(block);
    }
    res
}

/// Groups register addresses into the minimum number of contiguous `(start, end)` blocks.
///
/// Input is sorted first. Consecutive registers join one block. A gap of one or more
/// missing registers starts a new block.
///
/// ```
/// use artisan_units::min_blocks;
/// assert_eq!(min_blocks(&[1, 2, 5]), vec![(1, 2), (5, 5)]);
/// ```
pub fn min_blocks(registers: &[i64]) -> Vec<(i64, i64)> {
    let mut sorted = registers.to_vec();
    sorted.sort_unstable();
    // edges: first register, then both ends of every gap, then the last register
    let mut edges: Vec<i64> = Vec::new();
    if let Some(&first) = sorted.first() {
        edges.push(first);
    }
    for pair in sorted.windows(2) {
        let (s, e) = (pair[0], pair[1]);
        if s + 1 < e {
            edges.push(s);
            edges.push(e);
        }
    }
    if let Some(&last) = sorted.last() {
        edges.push(last);
    }
    edges.chunks_exact(2).map(|c| (c[0], c[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn fill_gaps_cases() {
        assert_eq!(fill_gaps(&[1.0, -1.0, 3.0], 3), vec![1.0, 2.0, 3.0]);
        assert_eq!(fill_gaps(&[1.0, -1.0, -1.0, 4.0], 3), vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(fill_gaps(&[1.0, 2.0, 3.0], 3), vec![1.0, 2.0, 3.0]);
        assert_eq!(fill_gaps(&[-1.0, -1.0, -1.0], 3), vec![-1.0, -1.0, -1.0]);
        let r = fill_gaps(&[-1.0, 2.0, 3.0, -1.0], 3);
        assert_eq!(&r[1..3], &[2.0, 3.0]);
        let data = [1.0, -1.0, -1.0, -1.0, -1.0, 6.0];
        assert_eq!(&fill_gaps(&data, 3)[1..5], &[-1.0, -1.0, -1.0, -1.0]);
        let r5 = fill_gaps(&data, 5);
        assert_eq!(r5[0], 1.0);
        assert_eq!(r5[5], 6.0);
        assert_eq!(fill_gaps(&[10.0, -1.0, 20.0], 3), vec![10.0, 15.0, 20.0]);
        assert_eq!(fill_gaps(&[], 3), Vec::<f64>::new());
        assert_eq!(fill_gaps(&[5.0], 3), vec![5.0]);
        assert_eq!(fill_gaps(&[-1.0], 3), vec![-1.0]);
    }

    #[test]
    fn fill_gaps_interpolates_values() {
        let r = fill_gaps(&[1.0, 2.0, 3.0, -1.0, -1.0, -1.0, 10.0, 11.0], 3);
        let expected = [1.0, 2.0, 3.0, 4.75, 6.5, 8.25, 10.0, 11.0];
        for (a, b) in r.iter().zip(expected.iter()) {
            assert!(close(*a, *b, 1e-9), "{r:?}");
        }
        assert_eq!(r.len(), 8);
    }

    #[test]
    fn fill_gaps_keeps_length_invariant() {
        let input = [-1.0, -1.0, 2.0, -1.0, 4.0, 5.0, -1.0];
        assert_eq!(fill_gaps(&input, 3).len(), input.len());
    }

    #[test]
    fn replace_duplicates_cases() {
        let data = [1.0, 1.0, 2.0, 2.0, 2.0, 3.0];
        let result = replace_duplicates(&data);
        assert_eq!(result.len(), data.len());
        assert_eq!(result[0], 1.0);
        assert_eq!(result[2], 2.0);
        assert_eq!(result[5], 3.0);

        assert_eq!(replace_duplicates(&[1.0, 2.0, 3.0, 4.0]), vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(replace_duplicates(&[5.0, 5.0, 5.0, 5.0])[0], 5.0);
        assert_eq!(replace_duplicates(&[]), Vec::<f64>::new());
        assert_eq!(replace_duplicates(&[5.0]), vec![5.0]);
        assert_eq!(replace_duplicates(&[5.0, 5.0]), vec![5.0, 5.0]);
        assert_eq!(
            replace_duplicates(&[5.0, 5.0, 5.0, 5.0]),
            vec![5.0, 5.0, 5.0, 5.0]
        );
    }

    #[test]
    fn timearray2index_cases() {
        let t = [0.0, 1.0, 2.0, 3.0, 4.0];
        assert_eq!(timearray2index(&t, 2.0, true), Some(2));
        assert_eq!(timearray2index(&t, 1.3, true), Some(1));
        assert_eq!(timearray2index(&t, 1.8, false), Some(2));
        let oob = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(timearray2index(&oob, 0.5, true), None);
        assert_eq!(timearray2index(&oob, 5.0, true), Some(oob.len() - 1));
        assert_eq!(timearray2index(&[], 1.0, true), None);
    }

    #[test]
    fn find_tp_index_cases() {
        let timeindex = [0_i64; 8];
        let timex = [0.0, 1.0, 2.0, 3.0, 4.0];
        let temp = [200.0, 180.0, 160.0, 170.0, 190.0];
        assert_eq!(find_tp_index(&timeindex, &timex, &temp), 2);

        assert_eq!(find_tp_index(&timeindex, &[], &[]), 0);

        let monotonic_t = [0.0, 1.0, 2.0, 3.0];
        let monotonic_temp = [100.0, 110.0, 120.0, 130.0];
        assert_eq!(find_tp_index(&timeindex, &monotonic_t, &monotonic_temp), 0);
    }

    #[test]
    fn roast_time_cases() {
        let timeindex = [0_i64, 0, 0, 0, 0, 0, 3, 0];
        assert_eq!(roast_time(&timeindex, &[0.0, 60.0, 120.0, 240.0]), Some(240.0));
        // start index set, end index unset -> last reading
        let timeindex = [1_i64, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(roast_time(&timeindex, &[0.0, 60.0, 120.0, 240.0]), Some(180.0));
        // too few timeindex entries or no readings
        assert_eq!(roast_time(&[0_i64; 6], &[1.0]), None);
        assert_eq!(roast_time(&[0_i64; 8], &[]), None);
        // unset start (-1) counts as 0, so the end reading is the duration
        let timeindex = [-1_i64, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(roast_time(&timeindex, &[5.0, 60.0]), Some(60.0));
    }

    #[test]
    fn max_blocks_table() {
        type Case<'a> = (&'a [i64], i64, &'a [(i64, i64)]);
        let cases: &[Case] = &[
            (&[0, 2, 20, 1040, 1105, 1215], 100, &[(0, 20), (1040, 1105), (1215, 1215)]),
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
            (&[0, 1, 1000, 1001, 2000], 100, &[(0, 1), (1000, 1001), (2000, 2000)]),
        ];
        for &(registers, seg, expected) in cases {
            assert_eq!(max_blocks(registers, seg), expected.to_vec(), "registers={registers:?}");
        }
        let consecutive: Vec<i64> = (0..250).collect();
        assert_eq!(
            max_blocks(&consecutive, 100),
            vec![(0, 99), (100, 199), (200, 249)]
        );
    }

    #[test]
    fn min_blocks_table() {
        assert_eq!(
            min_blocks(&[12392, 12393, 12394, 12462, 12463, 12465]),
            vec![(12392, 12394), (12462, 12463), (12465, 12465)]
        );
        assert_eq!(min_blocks(&[]), Vec::<(i64, i64)>::new());
        assert_eq!(min_blocks(&[7]), vec![(7, 7)]);
        assert_eq!(min_blocks(&[3, 1]), vec![(1, 1), (3, 3)]);
    }

    #[test]
    fn py_index_wraps_negatives() {
        let v = [1.0, 2.0, 3.0];
        assert_eq!(py_index(&v, -1), Some(3.0));
        assert_eq!(py_index(&v, -3), Some(1.0));
        assert_eq!(py_index(&v, -4), None);
        assert_eq!(py_index(&v, 3), None);
    }
}

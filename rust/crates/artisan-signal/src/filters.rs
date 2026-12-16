//! Live (sample-by-sample) digital filters, ported from `artisanlib/filters.py`.
//!
//! Each filter consumes one sample at a time through [`LiveFilter::process`].
//! A NaN input is returned unchanged and does not modify the filter state, as in
//! the Python `LiveFilter.process` base-class method.

use std::cmp::Ordering;
use std::collections::VecDeque;

/// A causal filter that processes one sample at a time.
pub trait LiveFilter {
    /// Feeds one sample and returns the filtered value.
    ///
    /// NaN input is returned unchanged and leaves the filter state untouched.
    fn process(&mut self, x: f64) -> f64;
}

/// Pushes `value` to the front of `buf` and keeps at most `cap` elements (oldest dropped).
fn push_bounded(buf: &mut VecDeque<f64>, value: f64, cap: usize) {
    buf.push_front(value);
    buf.truncate(cap);
}

/// Direct-form (difference-equation) IIR filter, the counterpart of `LiveLFilter`.
///
/// Matches `scipy.signal.lfilter(b, a, xs)` when fed one sample at a time.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveLFilter {
    b: Vec<f64>,
    a: Vec<f64>,
    /// Most recent input first; holds `b.len()` values.
    xs: VecDeque<f64>,
    /// Most recent output first; holds `a.len() - 1` values.
    ys: VecDeque<f64>,
}

impl LiveLFilter {
    /// Creates a filter from numerator `b` and denominator `a` coefficients.
    ///
    /// # Panics
    ///
    /// Panics if `a` is empty, because the output is normalised by `a[0]`.
    pub fn new(b: &[f64], a: &[f64]) -> Self {
        assert!(!a.is_empty(), "denominator coefficients must not be empty");
        Self {
            b: b.to_vec(),
            a: a.to_vec(),
            xs: vec![0.0; b.len()].into(),
            ys: vec![0.0; a.len() - 1].into(),
        }
    }
}

impl LiveFilter for LiveLFilter {
    fn process(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return x;
        }
        push_bounded(&mut self.xs, x, self.b.len());
        let numerator: f64 = self.b.iter().zip(&self.xs).map(|(b, v)| b * v).sum();
        let feedback: f64 = self.a[1..].iter().zip(&self.ys).map(|(a, v)| a * v).sum();
        let y = (numerator - feedback) / self.a[0];
        push_bounded(&mut self.ys, y, self.a.len() - 1);
        y
    }
}

/// Cascade of second-order sections, the counterpart of `LiveSosFilter`.
///
/// Matches `scipy.signal.sosfilt(sos, xs)` when fed one sample at a time. Each section
/// is `[b0, b1, b2, a0, a1, a2]`; `a0` is ignored, as in the Python version.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveSosFilter {
    sections: Vec<[f64; 6]>,
    /// Transposed direct-form II state, two values per section.
    state: Vec<[f64; 2]>,
}

impl LiveSosFilter {
    /// Creates a cascade from second-order sections.
    ///
    /// An empty slice gives a filter whose output is always `0.0`, as in Python.
    pub fn new(sos: &[[f64; 6]]) -> Self {
        Self {
            sections: sos.to_vec(),
            state: vec![[0.0; 2]; sos.len()],
        }
    }
}

impl LiveFilter for LiveSosFilter {
    fn process(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return x;
        }
        let mut input = x;
        let mut y = 0.0;
        for (section, st) in self.sections.iter().zip(self.state.iter_mut()) {
            let [b0, b1, b2, _a0, a1, a2] = *section;
            // transposed direct form II
            y = b0 * input + st[0];
            st[0] = b1 * input - a1 * y + st[1];
            st[1] = b2 * input - a2 * y;
            input = y;
        }
        y
    }
}

/// Window state of a [`LiveMedian`] once it has been initialised.
#[derive(Debug, Clone, PartialEq)]
struct MedianWindow {
    /// Samples in arrival order, oldest first.
    q: VecDeque<f64>,
    /// The same samples, sorted ascending.
    sorted: Vec<f64>,
    /// Index of the median in `sorted`.
    mididx: usize,
}

/// Running median low-pass filter, the counterpart of `LiveMedian`.
///
/// While fewer than `k` samples have arrived, the output is the running mean. From
/// the `(k+1)`-th sample on, the output is the median of the last `k` samples.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveMedian {
    k: usize,
    init: Vec<f64>,
    total: f64,
    window: Option<MedianWindow>,
}

impl LiveMedian {
    /// Creates a median filter over a window of `k` samples.
    ///
    /// # Panics
    ///
    /// Panics if `k` is even, as the Python version asserts.
    pub fn new(k: usize) -> Self {
        assert!(k % 2 == 1, "Median filter length must be odd.");
        Self {
            k,
            init: Vec::with_capacity(k),
            total: 0.0,
            window: None,
        }
    }
}

impl LiveFilter for LiveMedian {
    fn process(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return x;
        }
        if self.window.is_none() {
            if self.init.len() < self.k {
                self.init.push(x);
                self.total += x;
                return self.total / self.init.len() as f64;
            }
            let q: VecDeque<f64> = self.init.drain(..).collect();
            let mut sorted: Vec<f64> = q.iter().copied().collect();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
            self.window = Some(MedianWindow {
                q,
                sorted,
                mididx: (self.k - 1) / 2,
            });
        }
        let Some(w) = self.window.as_mut() else {
            return x;
        };
        let old = w.q.pop_front().unwrap_or(x);
        w.q.push_back(x);
        // bisect_left: remove an element equal to `old`
        let del = w.sorted.partition_point(|v| *v < old);
        if del < w.sorted.len() {
            w.sorted.remove(del);
        }
        // insort (bisect_right): insert `x` after any equal elements
        let ins = w.sorted.partition_point(|v| *v <= x);
        w.sorted.insert(ins, x);
        w.sorted[w.mididx]
    }
}

/// Running mean low-pass filter, the counterpart of `LiveMean`.
///
/// While fewer than `k` samples have arrived, the output is the running mean. From
/// the `(k+1)`-th sample on, it is the mean of the last `k` samples.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveMean {
    k: usize,
    init: Vec<f64>,
    total: f64,
    window: Option<VecDeque<f64>>,
}

impl LiveMean {
    /// Creates a mean filter over a window of `k` samples.
    ///
    /// # Panics
    ///
    /// Panics if `k` is zero.
    pub fn new(k: usize) -> Self {
        assert!(k >= 1, "window size must be at least 1");
        Self {
            k,
            init: Vec::with_capacity(k),
            total: 0.0,
            window: None,
        }
    }
}

impl LiveFilter for LiveMean {
    fn process(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return x;
        }
        if self.window.is_none() {
            if self.init.len() < self.k {
                self.init.push(x);
                self.total += x;
                return self.total / self.init.len() as f64;
            }
            self.window = Some(self.init.drain(..).collect());
        }
        let Some(window) = self.window.as_mut() else {
            return x;
        };
        self.total -= window.pop_front().unwrap_or(0.0);
        self.total += x;
        window.push_back(x);
        self.total / self.k as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(f: &mut dyn LiveFilter, xs: &[f64]) -> Vec<f64> {
        xs.iter().map(|&x| f.process(x)).collect()
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() <= 1e-10, "{actual} != {expected}");
    }

    // --- LiveFilter trait and NaN pass-through ----------------------------

    #[test]
    fn nan_passes_through_every_filter_without_state_change() {
        let mut f: Vec<Box<dyn LiveFilter>> = vec![
            Box::new(LiveLFilter::new(&[1.0, 0.5], &[1.0, -0.3])),
            Box::new(LiveSosFilter::new(&[[0.5, 0.0, 0.0, 1.0, 0.0, 0.0]])),
            Box::new(LiveMedian::new(3)),
            Box::new(LiveMean::new(3)),
        ];
        for filter in &mut f {
            filter.process(1.0);
            assert!(filter.process(f64::NAN).is_nan());
        }
    }

    #[test]
    fn nan_leaves_lfilter_buffers_unchanged() {
        let mut lf = LiveLFilter::new(&[1.0, 0.5], &[1.0, -0.3]);
        lf.process(2.0);
        let before = lf.clone();
        assert!(lf.process(f64::NAN).is_nan());
        assert_eq!(lf, before);
    }

    #[test]
    fn trait_object_process_matches_concrete_call() {
        let mut concrete = LiveMean::new(2);
        let mut boxed: Box<dyn LiveFilter> = Box::new(LiveMean::new(2));
        for x in [1.0, 4.0, 7.0] {
            assert_eq!(concrete.process(x), boxed.process(x));
        }
    }

    // --- LiveLFilter ------------------------------------------------------

    #[test]
    fn lfilter_buffers_start_at_zero_with_expected_sizes() {
        let lf = LiveLFilter::new(&[1.0, 0.5, 0.2], &[1.0, -0.3, 0.1]);
        assert_eq!(lf.xs.len(), 3);
        assert_eq!(lf.ys.len(), 2);
        assert!(lf.xs.iter().all(|&v| v == 0.0));
        assert!(lf.ys.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn lfilter_simple_moving_average() {
        let mut lf = LiveLFilter::new(&[0.5, 0.5], &[1.0]);
        assert_close(lf.process(2.0), 1.0);
        assert_close(lf.process(4.0), 3.0);
    }

    #[test]
    fn lfilter_with_feedback() {
        let mut lf = LiveLFilter::new(&[1.0], &[1.0, -0.5]);
        assert_close(lf.process(1.0), 1.0);
        assert_close(lf.process(0.0), 0.5);
    }

    #[test]
    fn lfilter_various_filter_types_return_finite_values() {
        let cases: [(&[f64], &[f64]); 4] = [
            (&[1.0], &[1.0]),
            (&[0.0], &[1.0]),
            (&[1.0, -1.0], &[1.0]),
            (&[0.5, 0.5], &[1.0]),
        ];
        for (b, a) in cases {
            assert!(LiveLFilter::new(b, a).process(1.0).is_finite());
        }
    }

    #[test]
    fn lfilter_very_small_and_large_coefficients() {
        assert_close(LiveLFilter::new(&[1e-10, 1e-10], &[1.0]).process(1e10), 1.0);
        assert_close(LiveLFilter::new(&[1e6], &[1.0]).process(1e-6), 1.0);
    }

    #[test]
    fn lfilter_buffers_keep_maxlen_on_overflow() {
        let mut lf = LiveLFilter::new(&[1.0, 1.0], &[1.0, 0.0]);
        for i in 0..5 {
            lf.process(f64::from(i));
        }
        assert_eq!(lf.xs.len(), 2);
        assert_eq!(lf.ys.len(), 1);
    }

    #[test]
    fn lfilter_integer_like_input_returns_exact_value() {
        assert_eq!(LiveLFilter::new(&[1.0], &[1.0]).process(5.0), 5.0);
    }

    #[test]
    #[should_panic(expected = "denominator coefficients must not be empty")]
    fn lfilter_rejects_empty_denominator() {
        let _ = LiveLFilter::new(&[1.0], &[]);
    }

    // --- LiveSosFilter ----------------------------------------------------

    const PASS: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

    #[test]
    fn sos_state_starts_at_zero_per_section() {
        let sf = LiveSosFilter::new(&[PASS, PASS]);
        assert_eq!(sf.state, vec![[0.0, 0.0]; 2]);
    }

    #[test]
    fn sos_single_and_multiple_passthrough_sections() {
        assert_close(LiveSosFilter::new(&[PASS]).process(5.0), 5.0);
        assert_close(LiveSosFilter::new(&[PASS, PASS]).process(3.0), 3.0);
    }

    #[test]
    fn sos_updates_state() {
        let mut sf = LiveSosFilter::new(&[[1.0, 1.0, 0.0, 1.0, 0.0, 0.0]]);
        sf.process(1.0);
        assert!(sf.state.iter().flatten().any(|&v| v != 0.0));
    }

    #[test]
    fn sos_gain_filter_stays_finite() {
        let mut sf = LiveSosFilter::new(&[[0.5, 0.0, 0.0, 1.0, 0.0, 0.0]]);
        for x in [1.0, 2.0, 3.0, -1.0, -2.0, -3.0, 1e-10, 1e10, -1e10] {
            assert!(sf.process(x).is_finite());
        }
    }

    #[test]
    fn sos_empty_cascade_returns_zero() {
        assert_eq!(LiveSosFilter::new(&[]).process(5.0), 0.0);
    }

    #[test]
    fn sos_matches_direct_biquad_recurrence() {
        // y[n] = x[n] + x[n-1] / 2 (b1 = 0.5), no feedback
        let mut sf = LiveSosFilter::new(&[[1.0, 0.5, 0.0, 1.0, 0.0, 0.0]]);
        let ys = run(&mut sf, &[2.0, 4.0, 6.0]);
        assert_close(ys[0], 2.0);
        assert_close(ys[1], 5.0);
        assert_close(ys[2], 8.0);
    }

    // --- LiveMedian -------------------------------------------------------

    #[test]
    fn median_rejects_even_window() {
        for k in [2, 4] {
            let result = std::panic::catch_unwind(|| LiveMedian::new(k));
            assert!(result.is_err(), "k = {k} should be rejected");
        }
        for k in [1, 3, 5, 7] {
            let _ = LiveMedian::new(k);
        }
    }

    #[test]
    fn median_returns_running_mean_during_initialisation() {
        let mut m = LiveMedian::new(3);
        assert_eq!(m.process(10.0), 10.0);
        assert_eq!(m.process(20.0), 15.0);
    }

    #[test]
    fn median_initialises_on_kplus1th_sample() {
        let mut m = LiveMedian::new(3);
        m.process(1.0);
        m.process(2.0);
        m.process(3.0);
        assert!(m.window.is_none());
        assert_eq!(m.process(4.0), 3.0);
        assert!(m.window.is_some());
    }

    #[test]
    fn median_slides_after_initialisation() {
        let mut m = LiveMedian::new(3);
        for x in [1.0, 2.0, 3.0] {
            m.process(x);
        }
        // window becomes [2, 3, 5]
        assert_eq!(m.process(5.0), 3.0);
    }

    #[test]
    fn median_keeps_sorted_copy() {
        let mut m = LiveMedian::new(3);
        for x in [3.0, 1.0, 4.0, 2.0] {
            m.process(x);
        }
        assert_eq!(
            m.window.as_ref().map(|w| w.sorted.clone()),
            Some(vec![1.0, 2.0, 4.0])
        );
    }

    #[test]
    fn median_various_sequences() {
        let cases: [(usize, &[f64], &[f64]); 3] = [
            (3, &[1.0, 2.0, 3.0, 4.0, 5.0], &[3.0, 4.0]),
            (5, &[5.0, 4.0, 3.0, 2.0, 1.0, 0.0], &[2.0]),
            (3, &[1.0, 1.0, 1.0, 2.0, 2.0], &[1.0, 2.0]),
        ];
        for (k, input, expected) in cases {
            let mut m = LiveMedian::new(k);
            let out = run(&mut m, input);
            let after = &out[k..];
            assert_eq!(after.len(), expected.len());
            for (a, e) in after.iter().zip(expected) {
                assert_close(*a, *e);
            }
        }
    }

    #[test]
    fn median_extreme_values_stay_finite() {
        let mut m = LiveMedian::new(3);
        for x in [1e10, -1e10, 0.0] {
            m.process(x);
        }
        assert!(m.process(1e5).is_finite());
    }

    #[test]
    fn median_mididx_is_middle_of_window() {
        for k in [1usize, 3, 5, 7, 9] {
            let mut m = LiveMedian::new(k);
            for i in 0..=k {
                m.process(i as f64);
            }
            assert_eq!(m.window.as_ref().map(|w| w.mididx), Some((k - 1) / 2));
        }
    }

    #[test]
    fn median_window_size_one_follows_input() {
        let mut m = LiveMedian::new(1);
        assert_eq!(m.process(5.0), 5.0);
        assert_eq!(m.process(10.0), 10.0);
    }

    // --- LiveMean ---------------------------------------------------------

    #[test]
    fn mean_running_mean_during_initialisation() {
        let mut m = LiveMean::new(3);
        assert_eq!(m.process(6.0), 6.0);
        assert_eq!(m.process(9.0), 7.5);
        assert_eq!(m.process(12.0), 9.0);
    }

    #[test]
    fn mean_initialises_on_kplus1th_sample() {
        let mut m = LiveMean::new(3);
        m.process(1.0);
        m.process(2.0);
        m.process(3.0);
        assert_close(m.process(4.0), 3.0);
    }

    #[test]
    fn mean_sliding_window() {
        let mut m = LiveMean::new(3);
        for x in [1.0, 2.0, 3.0] {
            m.process(x);
        }
        assert_close(m.process(6.0), 11.0 / 3.0);
    }

    #[test]
    fn mean_running_total_is_maintained() {
        let mut m = LiveMean::new(3);
        for x in [2.0, 4.0, 6.0] {
            m.process(x);
        }
        assert_eq!(m.total, 12.0);
        m.process(8.0);
        assert_close(m.total, 18.0);
    }

    #[test]
    fn mean_various_sequences() {
        let cases: [(usize, &[f64], f64); 3] = [
            (3, &[1.0, 2.0, 3.0, 4.0, 5.0], 4.0),
            (2, &[10.0, 20.0, 30.0], 25.0),
            (4, &[1.0, 1.0, 1.0, 1.0, 2.0], 1.25),
        ];
        for (k, input, expected) in cases {
            let mut m = LiveMean::new(k);
            let last = run(&mut m, input).pop().unwrap_or(f64::NAN);
            assert_close(last, expected);
        }
    }

    #[test]
    fn mean_zero_and_negative_values() {
        let mut m = LiveMean::new(3);
        for _ in 0..3 {
            assert_eq!(m.process(0.0), 0.0);
        }
        let mut n = LiveMean::new(2);
        n.process(-5.0);
        n.process(-10.0);
        assert_close(n.process(5.0), -2.5);
    }

    #[test]
    fn mean_window_size_one_follows_input() {
        assert_eq!(LiveMean::new(1).process(7.0), 7.0);
    }

    #[test]
    #[should_panic(expected = "window size must be at least 1")]
    fn mean_rejects_zero_window() {
        let _ = LiveMean::new(0);
    }
}

//! First-order digital low-pass filters used for PID smoothing.
//!
//! The original code designs its filters with
//! `scipy.signal.iirfilter(1, Wn, fs=fs, btype='low', ftype='butter', output='sos')`
//! and runs them through `LiveSosFilter`, a cascade of second-order sections in
//! transposed direct form II. For a single first-order section the bilinear
//! transform has a closed form, so the design step is written out directly. The
//! coefficients match scipy to floating point rounding.

use crate::num::{py_max, py_min};

/// One second-order section `b0 + b1 z^-1 + b2 z^-2` over `1 + a1 z^-1 + a2 z^-2`.
///
/// The leading denominator coefficient is always 1 and is not stored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Biquad {
    /// Numerator coefficient for `z^0`.
    pub b0: f64,
    /// Numerator coefficient for `z^-1`.
    pub b1: f64,
    /// Numerator coefficient for `z^-2`.
    pub b2: f64,
    /// Denominator coefficient for `z^-1`.
    pub a1: f64,
    /// Denominator coefficient for `z^-2`.
    pub a2: f64,
}

/// Live IIR filter built from a cascade of second-order sections.
///
/// Feed samples one at a time with [`LiveSosFilter::process`]. The filter state
/// starts at zero.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveSosFilter {
    sections: Vec<Biquad>,
    state: Vec<[f64; 2]>,
}

impl LiveSosFilter {
    /// Creates a filter from its sections, with zeroed state.
    pub fn new(sections: Vec<Biquad>) -> Self {
        let state = vec![[0.0; 2]; sections.len()];
        Self { sections, state }
    }

    /// Filters one sample and returns the output.
    ///
    /// A NaN sample is returned unchanged and does not modify the filter state,
    /// matching `LiveFilter.process` in the original.
    pub fn process(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return x;
        }
        let mut input = x;
        let mut output = 0.0;
        for (section, state) in self.sections.iter().zip(self.state.iter_mut()) {
            output = section.b0 * input + state[0];
            state[0] = section.b1 * input - section.a1 * output + state[1];
            state[1] = section.b2 * input - section.a2 * output;
            input = output;
        }
        output
    }
}

/// Designs a first-order Butterworth low-pass filter.
///
/// `cutoff` is clamped to `[0, sampling_rate / 2 - 0.001]` exactly as the original
/// `PID.irrFilter` does, so the bilinear transform never sees a frequency at or
/// above Nyquist.
///
/// `sampling_rate` must be positive. A cutoff of zero (only reachable for sampling
/// rates of about 0.002 s or less) produces a filter with zero gain, where scipy
/// would raise an error.
pub fn lowpass_first_order(sampling_rate: f64, cutoff: f64) -> LiveSosFilter {
    let wn = py_max(0.0, py_min(cutoff, sampling_rate / 2.0 - 0.001));
    // Bilinear transform with frequency pre-warping, as in scipy's zpk design.
    let warped = 2.0 * sampling_rate * (std::f64::consts::PI * wn / sampling_rate).tan();
    let k = warped / (2.0 * sampling_rate + warped);
    let a1 = (warped - 2.0 * sampling_rate) / (warped + 2.0 * sampling_rate);
    LiveSosFilter::new(vec![Biquad {
        b0: k,
        b1: k,
        b2: 0.0,
        a1,
        a2: 0.0,
    }])
}

/// Output smoothing filter of the PID (cutoff 0.35 Hz at the given sampling rate).
pub fn output_filter(sampling_rate: f64) -> LiveSosFilter {
    lowpass_first_order(sampling_rate, 0.35)
}

/// Derivative smoothing filter of the PID (cutoff 0.1 Hz at the given sampling rate).
pub fn derivative_filter(sampling_rate: f64) -> LiveSosFilter {
    lowpass_first_order(sampling_rate, 0.1)
}

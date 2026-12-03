//! Signal processing for Artisan's temperature curves, ported from Python.
//!
//! This crate covers the numerical core of `artisanlib/filters.py` and the
//! smoothing and rate-of-rise (RoR) helpers in `artisanlib/util.py`:
//!
//! * [`filters`]: sample-by-sample filters behind the [`LiveFilter`] trait.
//! * [`mod@smooth`]: window smoothing, median filtering and the dropout-aware
//!   list smoother.
//! * [`ror`]: RoR (delta) computation, including the Savitzky-Golay path.
//!
//! Python `None` in a float list is represented by `Option<f64>`, and `numpy.nan`
//! by [`f64::NAN`]. Numerical results follow numpy and scipy closely enough for
//! a relative tolerance of 1e-9.

pub mod filters;
pub mod ror;
pub mod smooth;

mod numeric;

pub use filters::{LiveFilter, LiveLFilter, LiveMean, LiveMedian, LiveSosFilter};
pub use ror::{array_ror, compute_deltas, poly_ror, DeltaParams};
pub use smooth::{medfilt, smooth, smooth_list, smooth_slice, SmoothParams, Window};

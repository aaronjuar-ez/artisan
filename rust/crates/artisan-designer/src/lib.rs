//! Profile Designer: control points for BT and ET, smoothing splines through them, and
//! conversion of the designed curves into a [`artisan_profile::Profile`].
//!
//! Ports the designer logic of Artisan (`canvas.py`, `designer.py`). The spline fit is a
//! port of FITPACK's `curfit` as shipped in SciPy: `UnivariateSpline(x, y, k)` with its
//! default smoothing `s = len(x)` and the same knot selection. See `fitpack`.
//!
//! ```
//! use artisan_designer::{Designer, DesignerOptions};
//! let d = Designer::new_default('C', false, false, DesignerOptions::default()).unwrap();
//! let curves = d.curves().unwrap();
//! assert_eq!(curves.times.len(), curves.et.len());
//! ```

pub mod bspline;
pub mod designer;
pub mod fitpack;
mod lists;

pub use bspline::Spline;
pub use designer::{
    clamp_degree, landmark_order_violation, Converted, Curves, Designer, DesignerError, DesignerOptions,
    Reproduce, SpecialEvent, DEFAULT_SPLINE_DEGREE, NUM_LANDMARKS, TIME_STEP_SIZE,
};
pub use fitpack::{curfit, splrep, univariate_spline, CurfitOutput, FitError};

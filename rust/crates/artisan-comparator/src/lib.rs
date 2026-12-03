//! Roast comparator logic, ported from `artisanlib/comparator.py` without Qt or matplotlib.
//!
//! * [`RoastProfile`]: one loaded profile (label-independent data, unit conversion,
//!   smoothing, RoR, cut ranges, main and special events, tooltip metadata).
//! * [`Comparison`]: the profile list with colour cycle, labels, realignment, axis
//!   limits, the phase summary and tooltips.
//! * [`CompareSettings`]: the application settings the comparator reads.

mod colors;
mod comparison;
mod format;
mod profile;
mod settings;

pub use colors::{color_hex, gray_of, tab10_colors};
pub use comparison::{CompareError, Comparison, PhaseRow, MAX_PROFILES};
pub use format::{fmt_g, py_at};
pub use profile::{MainEvent, Metadata, RoastProfile};
pub use settings::CompareSettings;

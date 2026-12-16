//! Roast comparator screen: the Rust counterpart of the Roast Comparator dialog in
//! `artisanlib/comparator.py`.
//!
//! * [`ComparatorView`]: the egui widget (profile list, alignment and curve
//!   toggles, overlaid chart, phases table).
//! * The model types and helpers in [`model`] hold all logic that does not need a
//!   window, so they are unit tested on their own.
//!
//! Colours follow `rust/DESIGN.md`: monochrome chrome from `artisan-ui`, and data
//! colours only for the profile curves.

mod model;
mod view;

#[cfg(test)]
mod test_support;

pub use model::{
    build_chart, display_title, event_marks, load_profile_file, parse_hex, phase_lines,
    profile_lines, to_color32, AlignChoice, ChartModel, Curve, EventMark, PhaseLine,
    ProfileLine, Trace,
};
pub use view::ComparatorView;

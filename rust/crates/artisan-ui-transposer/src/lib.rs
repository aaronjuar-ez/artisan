//! Profile transposer screen: the Rust counterpart of the Profile Transformator dialog in
//! `artisanlib/transposer.py`.
//!
//! * [`TransposerView`]: the egui widget (mapping mode, target fields, preview chart).
//! * [`TransposerModel`] and the helpers in [`model`] hold the logic that does not need a
//!   window, so they are unit tested on their own.
//!
//! Colours follow `rust/DESIGN.md`: monochrome chrome from `artisan-ui`, and data colours only
//! for the curves. The profile as loaded is dashed, the result is solid.

mod model;
mod view;

pub use model::{
    cell, mode_label, Curves, Outcome, Preview, SourceCells, TransposerModel, MODES, PHASES,
    TEMP_EVENTS, TIME_EVENTS,
};
pub use view::TransposerView;

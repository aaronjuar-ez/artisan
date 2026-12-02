//! Profile Designer widget: control points for ET and BT on a chart, the fitted splines and
//! the designed BT rate of rise, with editing rules that keep the model's invariants.
//!
//! Ports the designer mode of Artisan (`canvas.py`, `designer.py`). The pure rules live in
//! [`geometry`] and [`editor`]; [`DesignerView`] is the egui widget on top of them.
//!
//! ```
//! use artisan_designer::{Designer, DesignerOptions};
//! let d = Designer::new_default('C', false, false, DesignerOptions::default()).unwrap();
//! assert!(d.curves().is_ok());
//! ```

pub mod editor;
pub mod geometry;
pub mod view;

pub use editor::{EditError, Editor, Hit};
pub use geometry::{clamp_time, parse_mmss, ViewMap, MIN_POINT_GAP};
pub use view::DesignerView;

//! Roast Properties dialog as an egui widget: the counterpart of
//! `src/artisanlib/roast_properties.py` (Roast and Notes tabs) and the Cupping tab from
//! `cup_profile.py`.
//!
//! [`RoastPropertiesView`] draws a single scrolling form with hairline section dividers.
//! Its state lives in [`RoastForm`], which has no widgets: edits run through
//! `RoastEdits::apply`, and Apply writes the result into a [`artisan_profile::Profile`].
//!
//! ```no_run
//! # fn host(ui: &mut egui::Ui, profile: &artisan_profile::Profile) {
//! use artisan_ui_properties::{DialogContext, DialogResult, RoastPropertiesView};
//! let mut view = RoastPropertiesView::new(profile, DialogContext::default()).unwrap();
//! view.ui(ui);
//! if let Some(DialogResult::Apply(updated)) = view.take_result() {
//!     // replace the profile with `updated`
//! }
//! # }
//! ```

pub mod model;
pub mod radar;
pub mod view;

pub use model::{DialogContext, Flag, RoastForm};
pub use view::{DialogResult, RoastPropertiesView};

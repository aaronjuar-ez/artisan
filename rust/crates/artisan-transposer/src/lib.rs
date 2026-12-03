//! Profile Transposer: maps a roast profile's time and temperature axes onto
//! target event times and temperatures.
//!
//! Port of the non-UI logic of `artisanlib/transposer.py`. The dialog's widgets,
//! its table layout and the background-copy shortcuts are not ported.
//!
//! # Usage
//!
//! ```no_run
//! use artisan_profile::Profile;
//! use artisan_transposer::{MappingMode, RoastStamp, TargetInputs, Transposer};
//!
//! # fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let profile = Profile::load("roast.alog")?;
//! let mut targets = TargetInputs::default();
//! targets.time = ["03:30".into(), "06:30".into(), String::new(), "09:30".into()];
//! let transposer = Transposer::new(&profile, MappingMode::Quadratic, targets);
//! let preview = transposer.preview_time()?;
//! let stamp = RoastStamp {
//!     epoch: 1_767_225_600,
//!     tz_offset: 0,
//!     roastdate: "Thu Jan 01 2026".into(),
//!     roastisodate: "2026-01-01".into(),
//!     roasttime: "00:00:00".into(),
//! };
//! let transposed = transposer.apply(&stamp)?;
//! transposed.profile.save_alog("roast-transposed.alog")?;
//! # let _ = preview;
//! # Ok(())
//! # }
//! ```
//!
//! # Behaviour
//!
//! * **Modes.** [`MappingMode::Discrete`] maps each segment between events
//!   linearly. [`MappingMode::Linear`] and [`MappingMode::Quadratic`] fit a
//!   polynomial through `(0, 0)` and each event pair (time), or through the
//!   event temperatures (temperature). Fits use the same algorithm as
//!   `numpy.polyfit`, including its minimum-norm answer for rank-deficient input.
//! * **Time targets** are `mm:ss` (or `hhhmm`). Text that does not parse counts
//!   as unset. Phase targets (DRYING, MAILLARD, FINISHING) are used when no time
//!   target is set. The preview prefers phases and Apply prefers times, as the
//!   Python code does.
//! * **Temperature targets** must be numbers, or the calculation fails with
//!   [`TransposeError::InvalidNumber`].
//! * **Applied fields.** `timex`, `temp2` and `extratimex` are transformed.
//!   `temp1`, `specialevents`, `timeindex` and the extra temperature curves are
//!   not touched, as in the Python code.
//!
//! # Deliberate differences from Python
//!
//! * Event indices that are out of range count as unset. Python raises
//!   `IndexError` in some of these cases.
//! * A non-finite fit coefficient prints as `NaN` where Python prints `nan`.
//!   Otherwise the formula text is the same.
//! * `fit_to_string` mirrors Python's trailing-zero stripping, which runs over
//!   the whole text after each term. A constant of `10` therefore prints as `1`,
//!   e.g. `-0.2500*x^2 + 1`. Kept on purpose to match the formula shown.
//! * Python's `updateTempResults` keeps the old text in a result cell that has
//!   no value. Here the result is `None`, and the caller should clear that cell.
//! * Python's `applyTimeTransformation` keeps whatever `timex` the application
//!   holds if the time fit is rank-deficient. Here the samples are returned
//!   unchanged, from the source profile.

mod apply;
mod error;
mod fit;
mod polyfit;
mod preview;
mod targets;
mod transposer;
mod validate;

pub use apply::{RoastStamp, Transposed};
pub use error::TransposeError;
pub use fit::{discrete_fits, fit_to_string};
pub use polyfit::{poly_eval, polyfit, PolyFit};
pub use preview::{PhaseStat, TempPreview, TimePreview, TimeResults};
pub use targets::TargetInputs;
pub use transposer::{MappingMode, Transposer};
pub use validate::{
    fixup_time_input, is_valid_percent_input, is_valid_temp_input, is_valid_time_input,
};

//! Background profile support for Artisan, ported without UI from
//! `artisanlib/background.py` and the background code in `canvas.py` and `main.py`.
//!
//! * [`Background`] holds a reference roast loaded from an artisan-profile
//!   [`Profile`](artisan_profile::Profile): ET and BT, smoothed curves, extra
//!   device curves, RoR (delta) curves and special events.
//! * [`Background::align`], [`Background::movebackground`]: alignment to the
//!   foreground and manual moves by seconds (left/right) or degrees (up/down).
//! * [`Background::bt_at`] and friends: value lookup at a time, with Python's
//!   interpolation.
//! * [`projection`]: linear and quadratic projections of the live ET/BT.
//! * [`playback`]: which background events, slider moves and ramps fire at a
//!   given time, for the three replay modes, with Python's look-ahead rules.
//! * [`follow`]: the follow-background setpoint used by the PID.
//!
//! Python `None` in a temperature list is `NaN`. Python's `-1` return value for
//! "no value" is `None` here. Functions that take or return times use seconds.
//!
//! Not ported: the dialog and drawing code, RoR projections (`projectDeltaFlag`),
//! the loader's unit conversion between C and F, and the `timeindex` upgrade from
//! old profiles that have `startend`/`cracks` but no `timeindex`.

mod background;
mod numeric;
pub mod playback;
pub mod follow;
pub mod projection;
pub mod settings;

pub use background::{
    timetemparray2temp, AlignPoints, Background, BackgroundError, BackgroundEvent, Direction,
    TIMEINDEX_LEN,
};
pub use settings::BackgroundSettings;

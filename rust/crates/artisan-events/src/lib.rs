//! Special events, event buttons and sliders, quantifiers and palettes, ported from Artisan.
//!
//! Source files:
//!
//! * `events.py`: the event button, slider and quantifier configuration. The data model and palette format are ported here, without the dialog.
//! * `canvas.py` and `main.py`: event recording, quantification, clustering, slider values and action dispatch.
//! * `atypes.py`: the `Palette` tuple layout.
//!
//! Nothing here runs an action or touches a device. Actions are described as
//! data ([`action::EventAction`]) and their arguments are formatted
//! ([`action::format_positional`], [`slider::EventSlider::command_for`]).
//!
//! Modules:
//!
//! * [`event`]: [`SpecialEvent`] and [`EventList`].
//! * [`profile`]: reading and writing the `specialevents*` profile keys.
//! * [`cluster`]: merging close events of one type.
//! * [`quantifier`]: quantifier grids, binning and change detection.
//! * [`slider`]: [`EventSlider`] and its value and command mapping.
//! * [`button`]: [`EventButton`] and what a press computes.
//! * [`action`]: [`action::EventAction`] codes and argument formatting.
//! * [`palette`] and [`apal`]: palettes and the `.apal` file.
//! * [`escape`]: the `unicode_escape` codec used for profile strings.

pub mod action;
pub mod apal;
pub mod button;
pub mod cluster;
pub mod escape;
pub mod event;
pub mod palette;
pub mod profile;
pub mod quantifier;
pub mod slider;

pub use action::{ActionArgument, EventAction};
pub use apal::{parse_apal, write_apal, PaletteBook};
pub use button::{ButtonKind, ButtonPress, EventButton};
pub use event::{EventList, SpecialEvent};
pub use palette::Palette;
pub use profile::EventProfile;
pub use quantifier::{QuantifierConfig, QuantifierState, QuantifierThresholds};
pub use slider::{EventSlider, SliderRange};

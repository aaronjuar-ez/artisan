//! Non-UI data model and calculations behind Artisan's Roast Properties dialog, plus the
//! batch counter, cupping and flavour wheel helpers.
//!
//! Ported from `src/artisanlib/roast_properties.py`, `batches.py`, `cup_profile.py` and
//! `wheels.py` (and the matching `canvas.py`/`main.py` functions named in each module).
//! Nothing here depends on a GUI toolkit.

pub mod batches;
pub mod calc;
pub mod cupping;
pub mod cupping_presets;
pub mod edit;
pub mod energy;
pub mod energy_line;
pub mod py;
pub mod roast_properties;
pub mod wheels;

pub use energy_line::{energy_statistics_line, EnergyLineLabels, EnergyLineMode, EnergyLineOptions};
pub use calc::{
    calc_unit_volume, calc_volume, computed_weight_volume, volume_increase, weight_loss,
    CalcError, ComputedWeightVolume, WeightVolumeState,
};
pub use edit::{EditError, EditEvent, Labels, Marks, RoastEdits};
pub use roast_properties::{clamp_beansize, CommitContext, Density, RoastProperties, COLOR_SYSTEMS};
pub use batches::{BatchSettings, BatchState};
pub use energy::{calc_energy_use, measure_from_profile, convert_heat, EnergyError, EnergyMetrics, EnergyProfile, EnergySettings, EnergyUse, BtuEntry, Kind, MeasuredEnergy};
pub use wheels::{Wheel, WheelError, WHEEL_KEYS as WHEEL_KEYS_PUB};

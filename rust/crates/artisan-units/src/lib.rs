//! Pure (non-Qt) unit, time and array helpers ported from Artisan's Python code.
//!
//! The modules mirror the Python sources:
//!
//! * [`time`]: clock strings (`string_from_seconds`, `string_to_seconds`,
//!   `event_time_to_string`) and [`ArtisanTime`], the elapsed-time clock.
//! * [`temp`]: temperature and rate-of-rise conversions, and [`TempUnit`].
//! * [`weight`]: weight and volume conversion, rounding and rendering.
//! * [`strings`]: lenient number parsing, formatting and natural sort keys.
//! * [`arrays`]: gap filling, duplicate removal, index lookups and register blocks.
//! * [`events`]: internal and external special-event value mapping.
//!
//! Everything is re-exported at the crate root.

pub mod arrays;
pub mod events;
pub mod strings;
pub mod temp;
pub mod time;
pub mod weight;

pub use arrays::{
    find_tp_index, fill_gaps, max_blocks, min_blocks, replace_duplicates, roast_time,
    timearray2index,
};
pub use events::{events_external_to_internal_value, events_internal_to_external_value};
pub use strings::{
    abbrev_string, comma2dot, hex2int, natsort, right_to_left, scale_float2string, to_bool,
    to_float, to_int, NatKey, NatPart, Natural,
};
pub use temp::{
    convert_ror, convert_ror_strict, convert_temp, from_c_to_f, from_c_to_f_strict, from_f_to_c,
    from_f_to_c_strict, is_proper_temp, ror_from_c_to_f, ror_from_c_to_f_strict, ror_from_f_to_c,
    ror_from_f_to_c_strict, TempUnit,
};
pub use time::{
    event_time_to_string, string_from_seconds, string_to_seconds, ArtisanTime, TimeParseError,
};
pub use weight::{
    convert_volume, convert_weight, float2float, float2float_none, float2float_weight_volume,
    float2str, render_weight, round_base, weight_volume_digits, UnitIndexError, VOLUME_UNITS,
    WEIGHT_UNITS, WEIGHT_UNITS_LOWER,
};

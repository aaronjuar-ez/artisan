//! Profile keys for the software PID, as in `artisanlib/main.py`
//! (`loadPIDFromProfile`, `loadRampSoakFromProfile` and the profile writer).
//!
//! Loading follows the Python loader: a key that is absent leaves the current value
//! in place, and `pidKp1`..`pidKd2` fall back to the base gains. Two deliberate
//! differences: the setpoint weights are loaded (Python writes them but does not read
//! them back), and every table row is kept, not padded to eight.

use crate::controller::{PidController, PidSettings, RampSoakRow, MAX_SEGMENTS};
use artisan_asm_placeholder::Unused as _;

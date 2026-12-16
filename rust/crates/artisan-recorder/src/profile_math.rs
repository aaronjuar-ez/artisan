//! Formulas evaluated over a stored profile, as Artisan does when it redraws.
//!
//! `computeDeltas` applies `DeltaETfunction` / `DeltaBTfunction` to each raw delta through
//! `eval_math_expression_RT(formula, timex[i], 'R1'|'R2', delta)`. The formula sees the profile's
//! curves, events and extra devices, and the raw delta under the realtime name and `x`.

use crate::settings::MathFormula;
use crate::virtual_devices::{list_of_f64, list_of_readings, profile_context};
use crate::VirtualDeviceSettings;
use artisan_mathexpr::{Context, RealTime};
use artisan_profile::Profile;
use std::cell::RefCell;

/// The evaluation context of one stored profile.
/// The context sits in a `RefCell` so `eval_rt` can take `&self` (the delta pipeline wants a
/// `Fn`) without copying the profile's arrays for every sample.
#[derive(Debug, Clone)]
pub struct ProfileMath {
    ctx: RefCell<Context>,
}

impl ProfileMath {
    /// Builds the context. The delta arrays stay empty: the redraw is computing them, so a
    /// shifted `R1[-1]` reads as missing and the formula gives -1.
    pub fn new(profile: &Profile, settings: &VirtualDeviceSettings) -> Self {
        let extratimex = list_of_f64(profile, "extratimex");
        let mut ctx = profile_context(profile, settings, extratimex.len());
        ctx.sample.extratimex = extratimex;
        ctx.sample.extratemp1 = list_of_readings(profile, "extratemp1");
        ctx.sample.extratemp2 = list_of_readings(profile, "extratemp2");
        Self { ctx: RefCell::new(ctx) }
    }

    /// `eval_math_expression_RT(formula, t, name, value)`: -1 when the formula fails.
    pub fn eval_rt(&self, formula: &MathFormula, t: f64, name: &str, value: f64) -> f64 {
        let mut ctx = self.ctx.borrow_mut();
        ctx.t = t;
        ctx.realtime = Some(RealTime { name: name.to_owned(), value: Some(value), ..RealTime::default() });
        formula.eval(&ctx)
    }
}

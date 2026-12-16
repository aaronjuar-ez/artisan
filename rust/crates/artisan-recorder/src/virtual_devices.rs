//! Offline recomputation of the virtual extra devices of a loaded profile.
//!
//! Port of `ApplicationWindow.calcVirtualdevices(update=True)` in `main.py`. `setProfile`
//! runs it after loading a profile whose temperature mode differs from the app's, and it
//! re-evaluates the `extramathexpression1` and `extramathexpression2` formulas of every
//! virtual device (code 25) and dummy device (code 50) over the whole stored time axis.
//!
//! The formulas are evaluated like Python's `eval_math_expression` on the offline path
//! (no realtime name): `t` is the profile time, the series are the profile's curves, and
//! the arrays of extra devices are the state the loop has reached so far.

use artisan_mathexpr::{Context, Reading, Samples};
use artisan_profile::Profile;
use artisan_pyliteral::Value;

use crate::settings::MathFormula;

/// Device codes that the Python loop computes from formulas (`xd in {25, 50}`).
const VIRTUAL_CODES: [i64; 2] = [25, 50];

/// Canvas values that a profile does not store and that the recompute reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VirtualDeviceSettings {
    /// Phase targets (Python `qmc.phases`, indices 1 and 2 are used by `pDRY` and `pFCs`).
    /// They come from the current settings, not from the profile.
    pub phases: [i64; 4],
    /// `qmc.autoDRYflag`.
    pub auto_dry: bool,
}

/// One virtual device after the recompute.
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualDeviceCurves {
    /// Position in the profile's `extradevices` list.
    pub index: usize,
    /// Python `extratimex[index]` after the call.
    pub timex: Vec<f64>,
    /// Python `extratemp1[index]` after the call. `None` where Python holds `None`.
    pub temp1: Vec<Reading>,
    /// Python `extratemp2[index]` after the call.
    pub temp2: Vec<Reading>,
}

/// Result of [`recompute_virtual_devices`].
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualDeviceRecompute {
    /// Every virtual or dummy device whose stored arrays exist, in device order. Devices the
    /// loop did not change keep their stored curves, so the caller can replace all of them.
    pub devices: Vec<VirtualDeviceCurves>,
    /// Python's return value: a formula ran and no exception stopped the loop.
    pub changed: bool,
    /// The device index at which Python's exception handler stopped the loop. The loop
    /// keeps the changes it already made, so later devices keep their stored curves.
    pub aborted_at: Option<usize>,
}

/// Re-evaluates the virtual-device formulas of `profile`. Pure: the profile is not modified.
///
/// Mirrors `calcVirtualdevices(update=True)`:
///
/// * Devices are visited in order. A device whose stored time array is empty gets the profile
///   time, and both curves start at -1.
/// * A non-blank formula replaces its curve. Expression 1 runs first, so expression 2 of the
///   same device sees the new curve. Each device also sees the curves of earlier devices
///   after their update, and the stored curves of later ones.
/// * A formula that fails to parse, or fails at a sample, gives -1 at that point.
/// * A missing list entry (no `extratimex[j]`, no expression, or no curve array) is Python's
///   `IndexError`: the loop stops there and `aborted_at` is set.
///
/// Known differences from the live canvas:
///
/// * The caller passes a profile whose temperatures are already in the target mode. Python
///   converts the stored curves before the call, and this function does not.
/// * The delta arrays are empty (after a reset, Python's `delta1`/`delta2` are too), so `R1`
///   and `R2` evaluate to -1.
/// * The AUC values, the background profile, the plotter results and the channel tare are
///   not profile data. They take their defaults.
pub fn recompute_virtual_devices(profile: &Profile, settings: &VirtualDeviceSettings) -> VirtualDeviceRecompute {
    let codes = profile.get("extradevices").and_then(Value::as_i64_vec).unwrap_or_default();
    let mut run = Run::new(profile, settings, codes.len());
    let mut aborted_at = None;
    for (j, &code) in codes.iter().enumerate() {
        if !VIRTUAL_CODES.contains(&code) {
            continue;
        }
        if run.device(j).is_none() {
            aborted_at = Some(j);
            break;
        }
    }
    let devices = codes
        .iter()
        .enumerate()
        .filter_map(|(j, &code)| {
            if !VIRTUAL_CODES.contains(&code) {
                return None;
            }
            Some(VirtualDeviceCurves {
                index: j,
                timex: run.state.timex.get(j)?.clone(),
                temp1: run.state.temp1.get(j)?.clone(),
                temp2: run.state.temp2.get(j)?.clone(),
            })
        })
        .collect();
    VirtualDeviceRecompute { devices, changed: run.dirty && aborted_at.is_none(), aborted_at }
}

/// The per-device arrays the loop reads and writes (Python `extratimex`, `extratemp1`,
/// `extratemp2`).
#[derive(Debug, Clone)]
struct Curves {
    timex: Vec<Vec<f64>>,
    temp1: Vec<Vec<Reading>>,
    temp2: Vec<Vec<Reading>>,
}

struct Run {
    /// The profile time axis (Python `qmc.timex`).
    timex: Vec<f64>,
    /// Everything the formulas see except the extra-device arrays, which change as the loop runs.
    template: Context,
    expr1: Vec<String>,
    expr2: Vec<String>,
    state: Curves,
    dirty: bool,
}

impl Run {
    fn new(profile: &Profile, settings: &VirtualDeviceSettings, n_devices: usize) -> Self {
        let timex = profile.timex();
        let template = profile_context(profile, settings, n_devices);
        let state = Curves {
            timex: list_of_f64(profile, "extratimex"),
            temp1: list_of_readings(profile, "extratemp1"),
            temp2: list_of_readings(profile, "extratemp2"),
        };
        Run {
            timex,
            template,
            expr1: str_list(profile, "extramathexpression1"),
            expr2: str_list(profile, "extramathexpression2"),
            state,
            dirty: false,
        }
    }

    /// One iteration of the Python loop for device `j`. `None` is Python's `IndexError`.
    fn device(&mut self, j: usize) -> Option<()> {
        let n = self.timex.len();
        // `len(extratimex[j])` is read first, so the time array must exist
        if self.state.timex.get(j)?.is_empty() {
            self.state.timex[j] = self.timex.clone();
            *self.state.temp1.get_mut(j)? = vec![Some(-1.0); n];
            *self.state.temp2.get_mut(j)? = vec![Some(-1.0); n];
        }
        // both formulas are looked up before either one runs
        let ne1 = !self.expr1.get(j)?.trim().is_empty();
        let ne2 = !self.expr2.get(j)?.trim().is_empty();
        if ne1 || ne2 {
            self.state.timex[j] = self.timex.clone();
            if ne1 {
                self.dirty = true;
                *self.state.temp1.get_mut(j)? = vec![Some(-1.0); n];
                let formula = MathFormula::new(self.expr1[j].clone());
                let curve = self.evaluate(&formula);
                self.state.temp1[j] = curve;
            }
            if ne2 {
                self.dirty = true;
                *self.state.temp2.get_mut(j)? = vec![Some(-1.0); n];
                let formula = MathFormula::new(self.expr2[j].clone());
                let curve = self.evaluate(&formula);
                self.state.temp2[j] = curve;
            }
        }
        Some(())
    }

    /// Evaluates `formula` at every profile time with the arrays the loop has reached. The
    /// result is assigned only after the whole curve is computed, as in Python.
    fn evaluate(&self, formula: &MathFormula) -> Vec<Reading> {
        let mut ctx = self.template.clone();
        ctx.sample.extratimex = self.state.timex.clone();
        ctx.sample.extratemp1 = self.state.temp1.clone();
        ctx.sample.extratemp2 = self.state.temp2.clone();
        self.timex
            .iter()
            .map(|&t| {
                ctx.t = t;
                Some(formula.eval(&ctx))
            })
            .collect()
    }
}

/// Everything Artisan's formulas see of a stored profile, without the extra-device curves
/// (`timex`, `temp1`, `temp2`, `timeindex`, the ambient data and the default plot limits).
pub(crate) fn profile_context(profile: &Profile, settings: &VirtualDeviceSettings, n_devices: usize) -> Context {
    let timex = profile.timex();
    let temp1: Vec<Reading> = profile.temp1().into_iter().map(Some).collect();
    let temp2: Vec<Reading> = profile.temp2().into_iter().map(Some).collect();
    Context {
        t: 0.0,
        timex: timex.clone(),
        sample: Samples {
            timex: timex.clone(),
            temp1,
            temp2,
            ..Samples::default()
        },
        realtime: None,
        timeindex: profile.timeindex(),
        phases: settings.phases,
        auto_dry: settings.auto_dry,
        mode_celsius: profile.mode() == 'C',
        extradevices: n_devices,
        // the default plot limits, so that `k` is 1 and `o` is 0
        ylimit: 100.0,
        ylimit_min: 0.0,
        zlimit: 100.0,
        zlimit_min: 0.0,
        ambient_temp: profile.f64_field("ambientTemp"),
        ambient_humidity: profile.f64_field("ambient_humidity"),
        ambient_pressure: profile.f64_field("ambient_pressure"),
        weight_in_grams: weight_in_grams(profile),
        moisture: profile.f64_field("moisture_greens"),
        plotter_stack: vec![0.0; 10],
        plotter_results: vec![Vec::new(); 10],
        ..Context::default()
    }
}

/// Python `convertWeight(w, unit, 0)`: the weight in grams, with the same conversion factors.
fn weight_in_grams(profile: &Profile) -> Option<f64> {
    let w = profile.get("weight")?.as_seq()?;
    let value = w.first()?.as_f64()?;
    let factor = match w.get(2)?.as_str()? {
        "g" => 1.0,
        "Kg" => 1000.0,
        "lb" => 1. / (2.20462262185 / 1000.),
        "oz" => 1000. / (2.20462262185 * 16.),
        _ => return None,
    };
    Some(value * factor)
}

fn str_list(profile: &Profile, key: &str) -> Vec<String> {
    profile.get(key).and_then(Value::as_str_vec).unwrap_or_default()
}

pub(crate) fn list_of_f64(profile: &Profile, key: &str) -> Vec<Vec<f64>> {
    profile
        .get(key)
        .and_then(Value::as_seq)
        .map(|seq| seq.iter().map(|v| v.as_f64_vec().unwrap_or_default()).collect())
        .unwrap_or_default()
}

pub(crate) fn list_of_readings(profile: &Profile, key: &str) -> Vec<Vec<Reading>> {
    profile
        .get(key)
        .and_then(Value::as_seq)
        .map(|seq| {
            seq.iter()
                .map(|v| v.as_seq().map(|s| s.iter().map(Value::as_f64).collect()).unwrap_or_default())
                .collect()
        })
        .unwrap_or_default()
}

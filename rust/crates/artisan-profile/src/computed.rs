//! Derived roast information, ported from `ComputedProfileInformation` and
//! `computedProfileInformation` in `artisanlib/atypes.py` and `main.py`.
//!
//! Only values that can be derived from the profile file are produced. Fields
//! that need data the file does not hold are left `None`; see [`ComputedInfo`].

use crate::analysis::{AucParams, Roast};
use crate::util::{
    at, float2float, volume_increase, volume_to_litres, volume_unit_index, weight_loss,
    weight_to_grams, weight_unit_index,
};
use crate::Profile;
use artisan_pyliteral::Value;

/// Which event the AUC integration starts from (`AUCbegin`). Matches the Artisan
/// setting order: CHARGE, TP, DRY END, FC START.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AucBegin {
    Charge,
    #[default]
    Tp,
    DryEnd,
    FcStart,
}

/// App-side settings that are not stored in a profile file.
#[derive(Debug, Clone, PartialEq)]
pub struct ComputedOptions {
    /// Start of the AUC integration. Artisan's default is TP.
    pub auc_begin: AucBegin,
    /// Take the AUC base temperature from BT at the begin event (`AUCbaseFlag`).
    pub auc_base_from_bt: bool,
    /// Constant AUC base in the profile's temperature unit (`AUCbase`).
    /// `None` uses Artisan's default for the unit: 212 for F, 100 for C. canvas.py stores
    /// 212 F and converts it with `fromFtoCstrict` (its comment saying "110C" is wrong).
    pub auc_base: Option<f64>,
    /// Decimals for percentage values such as weight loss (`percent_decimals`). Artisan's default is 1.
    pub percent_decimals: usize,
}

impl Default for ComputedOptions {
    fn default() -> Self {
        Self {
            auc_begin: AucBegin::Tp,
            auc_base_from_bt: false,
            auc_base: None,
            percent_decimals: 1,
        }
    }
}

impl ComputedOptions {
    /// The AUC settings the profile was saved with, read from its stored
    /// `computed` dict (`AUCbegin`, `AUCbase`, `AUCfromeventflag`). Falls back
    /// to the defaults for anything missing.
    pub fn from_stored(profile: &Profile) -> Self {
        let mut opts = Self::default();
        let Some(c) = profile.get("computed") else { return opts };
        match c.get("AUCbegin").and_then(Value::as_str) {
            Some("CHARGE") => opts.auc_begin = AucBegin::Charge,
            Some("TP") => opts.auc_begin = AucBegin::Tp,
            Some("DE") => opts.auc_begin = AucBegin::DryEnd,
            Some("FCs") => opts.auc_begin = AucBegin::FcStart,
            _ => {}
        }
        if let Some(flag) = c.get("AUCfromeventflag").and_then(Value::as_i64) {
            opts.auc_base_from_bt = flag != 0;
        }
        if !opts.auc_base_from_bt {
            opts.auc_base = c.get("AUCbase").and_then(Value::as_f64);
        }
        opts
    }
}

/// Derived values of a roast. Field names follow the `ComputedProfileInformation`
/// keys in Python (`CHARGE_time` becomes `charge_time`, `AUC` becomes `auc`).
///
/// Times marked "since CHARGE" are relative to the CHARGE event, as in Artisan.
/// Temperatures are in the profile's unit, weights in grams, volumes in litres.
///
/// Not produced by [`Profile::computed`]:
/// - `fcs_ror`: needs the live BT rate-of-change series (`delta2`), which the file does not store.
/// - `auc_begin` as text: it is an input, see [`ComputedOptions::auc_begin`].
/// - Energy, CO2 and similarity values (`BTU_*`, `CO2_*`, `det`, `dbt`, `bbp_*`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComputedInfo {
    /// Seconds from the start of the recording to CHARGE.
    pub charge_time: Option<f64>,
    pub charge_et: Option<f64>,
    pub charge_bt: Option<f64>,
    /// Index into `timex` of the turning point (TP).
    pub tp_idx: Option<i64>,
    pub tp_time: Option<f64>,
    pub tp_et: Option<f64>,
    pub tp_bt: Option<f64>,
    /// Maximum ET between TP and DROP (MET).
    pub met: Option<f64>,
    pub dry_time: Option<f64>,
    pub dry_et: Option<f64>,
    pub dry_bt: Option<f64>,
    pub fcs_time: Option<f64>,
    pub fcs_et: Option<f64>,
    pub fcs_bt: Option<f64>,
    pub fce_time: Option<f64>,
    pub fce_et: Option<f64>,
    pub fce_bt: Option<f64>,
    pub scs_time: Option<f64>,
    pub scs_et: Option<f64>,
    pub scs_bt: Option<f64>,
    pub sce_time: Option<f64>,
    pub sce_et: Option<f64>,
    pub sce_bt: Option<f64>,
    pub drop_time: Option<f64>,
    pub drop_et: Option<f64>,
    pub drop_bt: Option<f64>,
    pub cool_time: Option<f64>,
    pub cool_et: Option<f64>,
    pub cool_bt: Option<f64>,
    /// Total roast time, CHARGE to DROP (seconds).
    pub totaltime: Option<f64>,
    /// Drying phase, CHARGE to DRY END (seconds).
    pub dryphasetime: Option<f64>,
    /// Maillard phase, DRY END to FCs (seconds).
    pub midphasetime: Option<f64>,
    /// Development phase, FCs to DROP (seconds).
    pub finishphasetime: Option<f64>,
    /// Cooling phase, DROP to COOL (seconds).
    pub coolphasetime: Option<f64>,
    pub dry_phase_ror: Option<f64>,
    pub mid_phase_ror: Option<f64>,
    pub finish_phase_ror: Option<f64>,
    /// Average BT rise from TP to DROP, degrees per minute.
    pub total_ror: Option<f64>,
    /// BT rate of change at FCs. Not derivable from the file, always `None` from [`Profile::computed`].
    pub fcs_ror: Option<f64>,
    pub dry_phase_delta_temp: Option<f64>,
    pub mid_phase_delta_temp: Option<f64>,
    pub finish_phase_delta_temp: Option<f64>,
    /// Area between ET and BT (degree-minutes) from CHARGE to DROP.
    pub total_ts: Option<i64>,
    pub total_ts_et: Option<i64>,
    pub total_ts_bt: Option<i64>,
    /// BT area under the AUC base (degree-minutes), from the AUC begin event.
    pub auc: Option<i64>,
    pub auc_base: Option<f64>,
    /// 1 if the AUC base came from BT at the begin event, else 0.
    pub auc_from_event_flag: Option<i64>,
    pub dry_phase_auc: Option<i64>,
    pub mid_phase_auc: Option<i64>,
    pub finish_phase_auc: Option<i64>,
    /// Weight loss from green to roasted, percent.
    pub weight_loss: Option<f64>,
    /// Loss of defects (chaff/defects removed after roasting), percent.
    pub roast_defects_loss: Option<f64>,
    /// Loss including defects, percent.
    pub total_loss: Option<f64>,
    /// Volume increase, percent.
    pub volume_gain: Option<f64>,
    /// Moisture loss, percent (needs both green and roasted moisture).
    pub moisture_loss: Option<f64>,
    /// Weight loss minus moisture loss, percent.
    pub organic_loss: Option<f64>,
    /// Green volume in litres.
    pub volume_in: Option<f64>,
    /// Roasted volume in litres.
    pub volume_out: Option<f64>,
    /// Green weight in grams.
    pub weight_in: Option<f64>,
    /// Roasted weight in grams.
    pub weight_out: Option<f64>,
    /// Defects weight in grams.
    pub roast_defects_weight: Option<f64>,
    /// Yield after removing defects, grams.
    pub total_yield: Option<f64>,
    /// Green density, g/l.
    pub green_density: Option<f64>,
    /// Roasted density, g/l.
    pub roasted_density: Option<f64>,
    /// Set density from the profile's density entry, g/l.
    pub set_density: Option<f64>,
    pub moisture_greens: Option<f64>,
    pub moisture_roasted: Option<f64>,
    pub ambient_humidity: Option<f64>,
    pub ambient_pressure: Option<f64>,
    pub ambient_temperature: Option<f64>,
}

/// Artisan's AUC base default in the given temperature unit.
pub(crate) fn default_auc_base(mode: char) -> f64 {
    if mode == 'F' {
        212.0
    } else {
        100.0
    }
}

fn nonzero(x: f64) -> bool {
    x != 0.0
}

/// The series and event indices of a profile, owned, so that a [`Roast`] can borrow them.
pub(crate) struct RoastData {
    pub timex: Vec<f64>,
    pub et: Vec<f64>,
    pub bt: Vec<f64>,
    pub ti: [i64; 8],
    pub mode: char,
    pub dry_target: f64,
    pub greens_temp: f64,
}

impl RoastData {
    /// A [`Roast`] over this data with the given AUC settings.
    pub(crate) fn roast(&self, auc: AucParams) -> Roast<'_> {
        Roast {
            timex: &self.timex,
            et: &self.et,
            bt: &self.bt,
            ti: self.ti,
            mode: self.mode,
            dry_target: self.dry_target,
            greens_temp: self.greens_temp,
            auc,
        }
    }
}

impl Profile {
    /// Reads the roast series, event indices and phase targets (`phases[1]`, the dry end
    /// target, defaults to 150 C or 300 F) that the analysis needs.
    pub(crate) fn roast_data(&self) -> RoastData {
        let mode = self.mode();
        let phases = self.get("phases").and_then(Value::as_f64_vec);
        let dry_target = match phases.as_deref() {
            Some(p) if p.len() >= 2 => p[1],
            _ => {
                if mode == 'F' {
                    300.0
                } else {
                    150.0
                }
            }
        };
        RoastData {
            timex: self.timex(),
            et: self.temp1(),
            bt: self.temp2(),
            ti: self.timeindex(),
            mode,
            dry_target,
            greens_temp: self.f64_field("greens_temp").unwrap_or(0.0),
        }
    }
}

impl Profile {
    /// Derived roast information with Artisan's default settings.
    /// Uses the AUC settings stored in the profile when present
    /// ([`ComputedOptions::from_stored`]), otherwise Artisan's defaults.
    pub fn computed(&self) -> ComputedInfo {
        self.computed_with(&ComputedOptions::from_stored(self))
    }

    /// Derived roast information with the given app settings.
    pub fn computed_with(&self, opts: &ComputedOptions) -> ComputedInfo {
        let data = self.roast_data();
        let timex = &data.timex;
        let et = &data.et;
        let bt = &data.bt;
        let mode = data.mode;
        let auc_base = opts.auc_base.unwrap_or_else(|| default_auc_base(mode));
        let r = data.roast(AucParams {
            begin: opts.auc_begin,
            base_from_bt: opts.auc_base_from_bt,
            base: auc_base,
        });
        let mut c = ComputedInfo::default();
        let ti = r.ti;
        let n = timex.len();

        // ---- CHARGE and the event temperatures
        let start = if ti[0] != -1 { at(timex, ti[0]) } else { None };
        if let Some(s) = start {
            c.charge_time = Some(float2float(s, 1));
            c.charge_et = at(et, ti[0]).map(|v| float2float(v, 1));
            c.charge_bt = at(bt, ti[0]).map(|v| float2float(v, 1));
        }
        let start = start.unwrap_or(0.0);
        let event = |idx: i64| -> Option<(f64, f64, f64)> {
            Some((
                float2float(at(timex, idx)? - start, 1),
                float2float(at(et, idx)?, 1),
                float2float(at(bt, idx)?, 1),
            ))
        };

        // ---- TP
        let tp_index = r.find_tp();
        let tp_time_idx = if tp_index > 0 && n > 0 {
            Some(tp_index)
        } else if n > 0 {
            Some(0)
        } else {
            None
        };
        if let Some(tpi) = tp_time_idx.filter(|x| *x != 0) {
            c.tp_idx = Some(tpi);
            if let Some((t, e, b)) = event(tpi) {
                c.tp_time = Some(t);
                c.tp_et = Some(e);
                c.tp_bt = Some(b);
            }
            if ti[6] != 0 {
                let lo = tpi.max(0) as usize;
                let hi = (ti[6].max(0) as usize).min(et.len());
                if lo < hi {
                    let mut best = et[lo];
                    for v in &et[lo..hi] {
                        if *v > best {
                            best = *v;
                        }
                    }
                    c.met = Some(float2float(best, 1));
                }
            }
        }

        // ---- DRY, FC, SC, DROP, COOL
        let dry_idx = if ti[1] != 0 { Some(ti[1]) } else { None };
        if ti[1] != 0 {
            if let Some((t, e, b)) = event(ti[1]) {
                (c.dry_time, c.dry_et, c.dry_bt) = (Some(t), Some(e), Some(b));
            }
        }
        if ti[2] != 0 {
            if let Some((t, e, b)) = event(ti[2]) {
                (c.fcs_time, c.fcs_et, c.fcs_bt) = (Some(t), Some(e), Some(b));
            }
        }
        if ti[3] != 0 {
            if let Some((t, e, b)) = event(ti[3]) {
                (c.fce_time, c.fce_et, c.fce_bt) = (Some(t), Some(e), Some(b));
            }
        }
        if ti[4] != 0 {
            if let Some((t, e, b)) = event(ti[4]) {
                (c.scs_time, c.scs_et, c.scs_bt) = (Some(t), Some(e), Some(b));
            }
        }
        if ti[5] != 0 {
            if let Some((t, e, b)) = event(ti[5]) {
                (c.sce_time, c.sce_et, c.sce_bt) = (Some(t), Some(e), Some(b));
            }
        }
        if ti[6] != 0 {
            if let Some((t, e, b)) = event(ti[6]) {
                (c.drop_time, c.drop_et, c.drop_bt) = (Some(t), Some(e), Some(b));
            }
        }
        if ti[7] != 0 {
            if let Some((t, e, b)) = event(ti[7]) {
                (c.cool_time, c.cool_et, c.cool_bt) = (Some(t), Some(e), Some(b));
            }
        }

        // ---- phase durations
        let (_, stats) = r.calc_statistics(tp_index);
        if nonzero(stats[0]) {
            c.totaltime = Some(float2float(stats[0], 3));
        }
        if nonzero(stats[1]) {
            c.dryphasetime = Some(float2float(stats[1], 3));
        }
        if nonzero(stats[2]) {
            c.midphasetime = Some(float2float(stats[2], 3));
        }
        if nonzero(stats[3]) {
            c.finishphasetime = Some(float2float(stats[3], 3));
        }
        if nonzero(stats[4]) {
            c.coolphasetime = Some(float2float(stats[4], 3));
        }

        // ---- rates of rise and temperature deltas
        if let (Some(tpt), Some(dry)) = (tp_time_idx.filter(|x| *x != 0), dry_idx) {
            if let Some(ror) = r.ror(tpt, dry, stats[2], stats[3]) {
                c.dry_phase_ror = Some(float2float(ror[0], 1));
                c.mid_phase_ror = Some(float2float(ror[1], 1));
                c.finish_phase_ror = Some(float2float(ror[2], 1));
                if let (Some(tpb), Some(tpt_s), Some(drb), Some(drt)) =
                    (c.tp_bt, c.tp_time, c.drop_bt, c.drop_time)
                {
                    if drt - tpt_s != 0.0 {
                        c.total_ror = Some(float2float(((drb - tpb) / (drt - tpt_s)) * 60.0, 1));
                    }
                }
                if ror[3] != -1.0 {
                    c.dry_phase_delta_temp = Some(float2float(ror[3], 1));
                }
                if ror[4] != -1.0 {
                    c.mid_phase_delta_temp = Some(float2float(ror[4], 1));
                }
                if ror[5] != -1.0 {
                    c.finish_phase_delta_temp = Some(float2float(ror[5], 1));
                }
            }
        }

        // ---- ET/BT areas
        let (ts_all, tse, tsb, _) = r.ts(Some(ti[0]), Some(ti[6]));
        c.total_ts = Some(ts_all);
        c.total_ts_et = Some(tse);
        c.total_ts_bt = Some(tsb);

        let (_, _, auc_bt, _) = r.ts(None, None);
        c.auc = Some(auc_bt);
        let mut auc_base_out = float2float(auc_base, 0);
        let begin_bt = match opts.auc_begin {
            AucBegin::Charge => c.charge_bt,
            AucBegin::Tp => c.tp_bt,
            AucBegin::DryEnd => c.dry_bt,
            AucBegin::FcStart => c.fcs_bt,
        };
        if opts.auc_base_from_bt {
            if let Some(b) = begin_bt {
                auc_base_out = b;
            }
        }
        c.auc_base = Some(auc_base_out);
        c.auc_from_event_flag = Some(i64::from(opts.auc_base_from_bt));

        let dry_opt = if ti[1] != 0 { Some(ti[1]) } else { None };
        c.dry_phase_auc = Some(r.ts(Some(ti[0]), dry_opt).2);
        c.mid_phase_auc = Some(r.ts(dry_opt, Some(ti[2])).2);
        c.finish_phase_auc = Some(r.ts(Some(ti[2]), Some(ti[6])).2);

        self.fill_mass_volume_fields(opts, &mut c);
        self.fill_moisture_and_ambient(&mut c);
        c
    }

    /// A `[value, value, unit]` field such as `weight` or `volume`, `None` if it is not that shape.
    pub(crate) fn triple(&self, key: &str) -> Option<(f64, f64, String)> {
        let seq = self.get(key)?.as_seq()?;
        if seq.len() < 3 {
            return None;
        }
        Some((
            seq[0].as_f64()?,
            seq[1].as_f64()?,
            seq[2].as_str()?.to_owned(),
        ))
    }

    fn fill_mass_volume_fields(&self, opts: &ComputedOptions, c: &mut ComputedInfo) {
        let pd = opts.percent_decimals;
        let Some((mut volumein, mut volumeout, vunit)) = self.triple("volume") else {
            return;
        };
        let Some((mut weightin, mut weightout, wunit)) = self.triple("weight") else {
            return;
        };
        let wl = weight_loss(weightin, weightout);
        // Loaded defects are clamped to the roasted weight, as on profile load.
        let defects = match self.f64_field("defects_weight") {
            Some(d) => d.max(0.0).min(weightout),
            None => 0.0,
        };
        let roast_defects_loss = weight_loss(weightout, weightout - defects);
        let volume_gain = volume_increase(volumein, volumeout);
        if nonzero(wl) {
            c.weight_loss = Some(float2float(wl, pd));
        }
        if nonzero(roast_defects_loss) {
            c.roast_defects_loss = Some(float2float(roast_defects_loss, pd));
        }
        if nonzero(volume_gain) {
            c.volume_gain = Some(float2float(volume_gain, pd));
        }
        let mg = self.f64_field("moisture_greens").unwrap_or(0.0);
        let mr = self.f64_field("moisture_roasted").unwrap_or(0.0);
        if nonzero(mg) && nonzero(mr) {
            let ml = mg - mr;
            c.moisture_loss = Some(float2float(ml, pd));
            if nonzero(wl) {
                c.organic_loss = Some(float2float(wl - ml, pd));
            }
        }

        let (Some(vu), Some(wu)) = (volume_unit_index(&vunit), weight_unit_index(&wunit)) else {
            return;
        };
        if nonzero(volumein) {
            volumein = float2float(volume_to_litres(volumein, vu), 4);
        }
        if nonzero(volumeout) {
            volumeout = float2float(volume_to_litres(volumeout, vu), 4);
        }
        c.volume_in = Some(volumein);
        c.volume_out = Some(volumeout);
        if nonzero(weightin) {
            weightin = float2float(weight_to_grams(weightin, wu), 1);
        }
        if nonzero(weightout) {
            weightout = float2float(weight_to_grams(weightout, wu), 1);
        }
        c.weight_in = Some(weightin);
        c.weight_out = Some(weightout);

        let defects_g = if nonzero(defects) {
            float2float(weight_to_grams(defects, wu), 1)
        } else {
            defects
        };
        c.roast_defects_weight = Some(defects_g);
        if nonzero(weightin) {
            let res = if weightout == 0.0 {
                weightin - defects
            } else {
                weightout - defects
            };
            c.total_yield = Some(float2float(weight_to_grams(res, wu), 1));
            let tl = weight_loss(weightin, res);
            if nonzero(tl) {
                c.total_loss = Some(float2float(tl, pd));
            }
        }
        if nonzero(volumein) && nonzero(volumeout) && nonzero(weightin) && nonzero(weightout) {
            let din = weightin / volumein;
            let dout = weightout / volumeout;
            if din > 0.0 {
                c.green_density = Some(float2float(din, 1));
            }
            if dout > 0.0 {
                c.roasted_density = Some(float2float(dout, 1));
            }
        }

        if let Some(d) = self.get("density").and_then(Value::as_seq) {
            if d.len() >= 4 {
                if let (Some(d0), Some(d2), Some(u1), Some(u3)) = (
                    d[0].as_f64(),
                    d[2].as_f64(),
                    d[1].as_str().and_then(weight_unit_index),
                    d[3].as_str().and_then(volume_unit_index),
                ) {
                    if nonzero(d0) && nonzero(d2) {
                        let w = weight_to_grams(d0, u1);
                        let v = volume_to_litres(d2, u3);
                        c.set_density = Some(float2float(w / v, 1));
                    }
                }
            }
        }
    }

    fn fill_moisture_and_ambient(&self, c: &mut ComputedInfo) {
        let set = |key: &str| -> Option<f64> {
            let v = self.f64_field(key)?;
            (nonzero(v) && !v.is_nan()).then(|| float2float(v, 1))
        };
        c.moisture_greens = set("moisture_greens");
        c.moisture_roasted = set("moisture_roasted");
        c.ambient_humidity = set("ambient_humidity");
        c.ambient_pressure = set("ambient_pressure");
        c.ambient_temperature = set("ambientTemp");
    }
}

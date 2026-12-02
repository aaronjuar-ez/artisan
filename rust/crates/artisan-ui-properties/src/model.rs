//! State of the Roast Properties form, without any widgets.
//!
//! [`RoastForm`] holds everything the dialog edits. Its numeric fields are kept as the text the
//! user typed, so the edit flows of [`RoastEdits`] run on the same strings as in Python. The egui
//! view in `view.rs` only draws this state and forwards events to the methods here.

use artisan_profile::Profile;
use artisan_roast_properties::calc::{density_text, volume_unit_index, weight_unit_index, weight_volume_text, CalcError};
use artisan_roast_properties::cupping::CuppingProfile;
use artisan_roast_properties::py::{format_g, py_float};
use artisan_roast_properties::roast_properties::{clamp_beansize, py_int, RoastProperties};
use artisan_roast_properties::{CommitContext, EditError, EditEvent, Labels, Marks, RoastEdits};
use artisan_units::{comma2dot, convert_volume, convert_weight, VOLUME_UNITS, WEIGHT_UNITS};

/// The application state the dialog reads when it opens and writes when it closes.
#[derive(Debug, Clone, PartialEq)]
pub struct DialogContext {
    /// `qmc.weight[2]`: one of `g`, `Kg`, `lb`, `oz` (capitalised as in `WEIGHT_UNITS`).
    pub weight_unit: String,
    /// `qmc.volume[2]`: one of `l`, `gal`, `qt`, `pt`, `cup`, `ml`.
    pub volume_unit: String,
    /// `qmc.last_batchsize` in grams.
    pub last_batchsize: f64,
    /// `qmc.roastersize_setup` in kg.
    pub roastersize_setup: f64,
    /// `aw.percent_decimals`.
    pub percent_decimals: i64,
}

impl Default for DialogContext {
    fn default() -> Self {
        DialogContext {
            weight_unit: "g".into(),
            volume_unit: "l".into(),
            last_batchsize: 0.0,
            roastersize_setup: 0.0,
            percent_decimals: 1,
        }
    }
}

/// The ten roast flags shown as toggles, in the order of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    HeavyFc,
    LowFc,
    LightCut,
    DarkCut,
    Drops,
    Oily,
    Uneven,
    Tipping,
    Scorching,
    Divots,
}

impl Flag {
    pub const ALL: [Flag; 10] = [
        Flag::HeavyFc,
        Flag::LowFc,
        Flag::LightCut,
        Flag::DarkCut,
        Flag::Drops,
        Flag::Oily,
        Flag::Uneven,
        Flag::Tipping,
        Flag::Scorching,
        Flag::Divots,
    ];

    /// Caption of the toggle, as in the Python checkboxes.
    pub fn label(self) -> &'static str {
        match self {
            Flag::HeavyFc => "Heavy FC",
            Flag::LowFc => "Low FC",
            Flag::LightCut => "Light Cut",
            Flag::DarkCut => "Dark Cut",
            Flag::Drops => "Drops",
            Flag::Oily => "Oily",
            Flag::Uneven => "Uneven",
            Flag::Tipping => "Tipping",
            Flag::Scorching => "Scorching",
            Flag::Divots => "Divots",
        }
    }

    fn slot(self, p: &mut RoastProperties) -> &mut bool {
        match self {
            Flag::HeavyFc => &mut p.heavy_fc,
            Flag::LowFc => &mut p.low_fc,
            Flag::LightCut => &mut p.light_cut,
            Flag::DarkCut => &mut p.dark_cut,
            Flag::Drops => &mut p.drops,
            Flag::Oily => &mut p.oily,
            Flag::Uneven => &mut p.uneven,
            Flag::Tipping => &mut p.tipping,
            Flag::Scorching => &mut p.scorching,
            Flag::Divots => &mut p.divots,
        }
    }
}

/// Everything the Roast Properties dialog edits.
#[derive(Debug, Clone, PartialEq)]
pub struct RoastForm {
    /// Model fields. Text fields (title, beans, notes, ...) are edited here directly.
    pub props: RoastProperties,
    /// Weight, volume, density and moisture text state with the derived labels.
    pub edits: RoastEdits,
    pub cupping: CuppingProfile,
    /// Roast date from the profile, shown read-only.
    pub date: String,
    /// Typed text of the batch number, the batch position, the screen sizes and the roaster size.
    /// Parsed on commit; unparsable text keeps the stored value (or 0 for sizes).
    pub batch_number: String,
    pub batch_position: String,
    pub screen_min: String,
    pub screen_max: String,
    pub roaster_size: String,
    ctx: DialogContext,
    org_weight_out: f64,
}

/// A value shown as an edit field: empty for zero, as the dialog leaves such fields blank.
fn shown(v: f64, fmt: fn(f64) -> String) -> String {
    if v == 0.0 {
        String::new()
    } else {
        fmt(v)
    }
}

fn int_text(v: i64) -> String {
    v.to_string()
}

impl RoastForm {
    /// Loads the dialog state from a profile, as `ApplicationWindow.loadProfile` followed by
    /// `editGraphDlg.__init__` does, and computes the derived labels once.
    pub fn from_profile(profile: &Profile, ctx: DialogContext) -> Result<Self, CalcError> {
        let mut props = RoastProperties::default();
        props.apply_profile(&profile.data, &ctx.weight_unit, &ctx.volume_unit)?;
        let weight_idx = weight_unit_index(&ctx.weight_unit)?;
        let volume_idx = volume_unit_index(&ctx.volume_unit)?;
        let density_in = shown(props.density.value, density_text);
        let mut edits = RoastEdits {
            weight_in: shown(props.weight.0, weight_volume_text),
            weight_out: shown(props.weight.1, weight_volume_text),
            weight_out_placeholder: String::new(),
            defects: shown(props.roasted_defects_weight, weight_volume_text),
            defects_placeholder: String::new(),
            volume_in: shown(props.volume.0, weight_volume_text),
            volume_out: shown(props.volume.1, weight_volume_text),
            modified_density_in: density_in.clone(),
            density_in,
            density_out: shown(props.density_roasted.value, density_text),
            moisture_greens: shown(props.moisture_greens, format_g),
            moisture_roasted: shown(props.moisture_roasted, format_g),
            labels: Labels::default(),
            marks: Marks::default(),
            weight_unit: weight_idx,
            volume_unit: volume_idx,
            qmc_weight_unit: weight_idx,
            roasted_defects_mode: false,
            percent_decimals: ctx.percent_decimals,
            end_weight_est: props.end_weight_est,
        };
        // Labels and marks only: the field texts loaded above are not rewritten.
        edits.percent();
        edits.defect_percent();
        edits.density_percent();
        edits.calculated_organic_loss();
        edits.check_weight_out();
        edits.check_volume_out();
        edits.check_density_out();
        edits.check_moisture_out();

        let cupping = CuppingProfile::from_profile(&profile.data);
        let date = profile
            .str_field("roastdate")
            .map(|s| artisan_roast_properties::roast_properties::decode_unicode_escape(s).unwrap_or_default())
            .unwrap_or_default();
        Ok(RoastForm {
            batch_number: int_text(props.roastbatchnr),
            batch_position: int_text(props.roastbatchpos),
            screen_min: int_text(props.beansize_min),
            screen_max: int_text(props.beansize_max),
            roaster_size: shown(props.roastersize, format_g),
            org_weight_out: props.weight.1,
            props,
            edits,
            cupping,
            date,
            ctx,
        })
    }

    /// Runs one edit event through the crate's handlers (`RoastEdits::apply`).
    pub fn apply_edit(&mut self, event: EditEvent) -> Result<(), EditError> {
        self.edits.apply(event)
    }

    /// Changes the roasted weight unit (`changeWeightUnit`): converts the typed weights, the
    /// placeholder of the roasted weight, then recalculates the densities.
    pub fn set_weight_unit(&mut self, idx: usize) -> Result<(), EditError> {
        let from = self.edits.weight_unit;
        let name = *WEIGHT_UNITS.get(idx).ok_or(EditError)?;
        if from == idx {
            return Ok(());
        }
        let convert = |text: &str| -> Option<String> {
            let v = py_float(&comma2dot(text))?;
            if v == 0.0 {
                return None;
            }
            let converted = convert_weight(v, from as isize, idx as isize).ok()?;
            Some(weight_volume_text(converted))
        };
        for field in [&mut self.edits.weight_in, &mut self.edits.weight_out, &mut self.edits.defects] {
            if let Some(t) = convert(field) {
                *field = t;
            }
        }
        if let Some(t) = convert(&self.edits.weight_out_placeholder) {
            self.edits.weight_out_placeholder = t;
        }
        self.edits.weight_unit = idx;
        self.edits.qmc_weight_unit = idx;
        self.props.weight.2 = name.to_string();
        self.edits.apply(EditEvent::CalcDensity)
    }

    /// Changes the volume unit (`changeVolumeUnit`): converts the typed volumes only, as the
    /// dialog does (the density is fixed in g/l and does not change).
    pub fn set_volume_unit(&mut self, idx: usize) -> Result<(), EditError> {
        let from = self.edits.volume_unit;
        let name = *VOLUME_UNITS.get(idx).ok_or(EditError)?;
        if from == idx {
            return Ok(());
        }
        let convert = |text: &str| -> Option<String> {
            let v = py_float(&comma2dot(text))?;
            if v == 0.0 {
                return None;
            }
            let converted = convert_volume(v, from as isize, idx as isize).ok()?;
            Some(weight_volume_text(converted))
        };
        for field in [&mut self.edits.volume_in, &mut self.edits.volume_out] {
            if let Some(t) = convert(field) {
                *field = t;
            }
        }
        self.edits.volume_unit = idx;
        self.props.volume.2 = name.to_string();
        Ok(())
    }

    pub fn flag(&self, flag: Flag) -> bool {
        let mut props = self.props.clone();
        *flag.slot(&mut props)
    }

    pub fn toggle_flag(&mut self, flag: Flag) {
        let slot = flag.slot(&mut self.props);
        *slot = !*slot;
    }

    /// Sets flavour `i` to `value`, limited to the `0..=10` range of the chart. Ignores
    /// out-of-range indexes and non-finite values.
    pub fn set_flavor(&mut self, i: usize, value: f64) {
        if !value.is_finite() {
            return;
        }
        if let Some(slot) = self.cupping.flavors.get_mut(i) {
            *slot = value.clamp(0.0, 10.0);
        }
    }

    /// Total score of the cupping profile, including the correction.
    pub fn cupping_total(&self) -> f64 {
        self.cupping.total_score()
    }

    /// Sets the total score by scaling every flavour (`setFlavorChartScore`).
    pub fn set_cupping_total(&mut self, value: f64) {
        artisan_roast_properties::cupping::set_total_score(&mut self.cupping.flavors, value);
    }

    /// Writes the dialog into `profile` (`close_OK`): weights, volumes, densities, moisture,
    /// batch, screen, roaster size, the flags and notes, and the cupping keys.
    ///
    /// On error nothing is written to `profile`, and the form keeps the edits made so far.
    pub fn commit_into(&mut self, profile: &mut Profile) -> Result<(), EditError> {
        let mut p = self.props.clone();
        p.end_weight_est = self.edits.end_weight_est;
        let mut cctx = CommitContext {
            current_weight_unit: p.weight.2.clone(),
            last_batchsize: self.ctx.last_batchsize,
            roastersize_setup: self.ctx.roastersize_setup,
            org_weight_out: self.org_weight_out,
        };
        self.edits.commit(&mut p, &mut cctx)?;
        self.ctx.last_batchsize = cctx.last_batchsize;

        p.roastbatchnr = py_int(&self.batch_number).unwrap_or(p.roastbatchnr);
        p.roastbatchpos = py_int(&self.batch_position).map(|v| v.max(0)).unwrap_or(p.roastbatchpos);
        p.beansize_min = clamp_beansize(&self.screen_min);
        p.beansize_max = clamp_beansize(&self.screen_max);
        p.roastersize = py_float(&comma2dot(&self.roaster_size)).map(|v| v.max(0.0)).unwrap_or(0.0);

        self.org_weight_out = p.weight.1;
        p.write_profile(&mut profile.data);
        self.cupping.write_profile(&mut profile.data);
        self.props = p;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_pyliteral::Value;
    use indexmap::IndexMap;

    fn empty_profile() -> Profile {
        Profile { data: IndexMap::new() }
    }

    fn form() -> RoastForm {
        RoastForm::from_profile(&empty_profile(), DialogContext::default()).unwrap()
    }

    fn type_into(f: &mut RoastForm, field: fn(&mut RoastEdits) -> &mut String, text: &str) {
        *field(&mut f.edits) = text.to_string();
    }

    #[test]
    fn weight_out_edit_updates_weight_loss_label() {
        let mut f = form();
        type_into(&mut f, |e| &mut e.weight_in, "100");
        f.apply_edit(EditEvent::WeightIn).unwrap();
        type_into(&mut f, |e| &mut e.weight_out, "85");
        f.apply_edit(EditEvent::WeightOut).unwrap();
        assert_eq!(f.edits.labels.weight_percent, "-15.0%");
        assert!(!f.edits.marks.weight_out);
    }

    #[test]
    fn roasted_weight_above_green_is_marked() {
        let mut f = form();
        type_into(&mut f, |e| &mut e.weight_in, "100");
        f.apply_edit(EditEvent::WeightIn).unwrap();
        type_into(&mut f, |e| &mut e.weight_out, "120");
        f.apply_edit(EditEvent::WeightOut).unwrap();
        assert!(f.edits.marks.weight_out);
    }

    #[test]
    fn green_volume_and_weight_give_density() {
        let mut f = form();
        type_into(&mut f, |e| &mut e.weight_in, "100");
        type_into(&mut f, |e| &mut e.volume_in, "0.5");
        f.apply_edit(EditEvent::VolumeIn).unwrap();
        // 100 g over 0.5 l is 200 g/l
        assert_eq!(f.edits.density_in, "200");
    }

    #[test]
    fn density_in_edit_derives_volume() {
        let mut f = form();
        type_into(&mut f, |e| &mut e.weight_in, "200");
        type_into(&mut f, |e| &mut e.density_in, "400");
        f.apply_edit(EditEvent::DensityIn).unwrap();
        // 200 g at 400 g/l is 0.5 l
        assert_eq!(f.edits.volume_in, "0.5");
    }

    #[test]
    fn invalid_number_is_an_error_and_keeps_the_text() {
        let mut f = form();
        type_into(&mut f, |e| &mut e.volume_in, "abc");
        assert!(f.apply_edit(EditEvent::VolumeIn).is_err());
        assert_eq!(f.edits.volume_in, "abc");
    }

    #[test]
    fn weight_unit_change_converts_typed_weights() {
        let mut f = form();
        type_into(&mut f, |e| &mut e.weight_in, "1000");
        f.set_weight_unit(1).unwrap(); // g -> Kg
        assert_eq!(f.edits.weight_in, "1");
        assert_eq!(f.edits.weight_unit, 1);
        assert_eq!(f.props.weight.2, "Kg");
    }

    #[test]
    fn flag_toggles_flip_and_read_back() {
        let mut f = form();
        assert!(!f.flag(Flag::Drops));
        f.toggle_flag(Flag::Drops);
        assert!(f.flag(Flag::Drops));
        assert!(!f.flag(Flag::Oily));
        f.toggle_flag(Flag::Drops);
        assert!(!f.flag(Flag::Drops));
        assert_eq!(Flag::ALL.len(), 10);
    }

    #[test]
    fn cupping_total_is_mean_scaled_plus_correction() {
        let mut f = form();
        // the default artisan set has nine flavours at 5.0: 50 with no correction
        assert_eq!(f.cupping_total(), 50.0);
        f.cupping.flavors_total_correction = 2.0;
        assert_eq!(f.cupping_total(), 52.0);
        f.set_flavor(0, 8.0);
        // flavours 8 + 8 * 5 = 48 over 9 flavours, scaled to 100, plus the correction of 2
        assert!((f.cupping_total() - (480.0 / 9.0 + 2.0)).abs() < 1e-9);
    }

    #[test]
    fn set_flavor_clamps_and_ignores_bad_input() {
        let mut f = form();
        f.set_flavor(0, 14.0);
        assert_eq!(f.cupping.flavors[0], 10.0);
        f.set_flavor(1, -3.0);
        assert_eq!(f.cupping.flavors[1], 0.0);
        f.set_flavor(2, f64::NAN);
        assert_eq!(f.cupping.flavors[2], 5.0);
        f.set_flavor(99, 1.0);
    }

    #[test]
    fn setting_total_scales_flavours_and_recovers_it() {
        let mut f = form();
        f.set_cupping_total(80.0);
        assert!(f.cupping.flavors.iter().all(|v| (*v - 8.0).abs() < 1e-9));
        assert!((f.cupping_total() - 80.0).abs() < 1e-9);
        f.set_cupping_total(120.0); // out of range is treated as 50
        assert!(f.cupping.flavors.iter().all(|v| (*v - 5.0).abs() < 1e-9));
    }

    #[test]
    fn commit_round_trips_through_a_profile() {
        let mut f = form();
        f.props.title = "Ethiopia".into();
        f.props.beans = "Yirgacheffe".into();
        f.props.roastingnotes = "first crack at 196".into();
        f.props.drops = true;
        f.props.roasterheating = 2;
        f.batch_number = "42".into();
        f.batch_position = "3".into();
        f.screen_min = "14".into();
        f.screen_max = "18".into();
        f.roaster_size = "15".into();
        type_into(&mut f, |e| &mut e.weight_in, "200");
        type_into(&mut f, |e| &mut e.weight_out, "170");
        type_into(&mut f, |e| &mut e.volume_in, "1");
        type_into(&mut f, |e| &mut e.moisture_greens, "11");
        type_into(&mut f, |e| &mut e.moisture_roasted, "1");
        f.apply_edit(EditEvent::WeightIn).unwrap();
        f.apply_edit(EditEvent::WeightOut).unwrap();
        f.apply_edit(EditEvent::VolumeIn).unwrap();

        let mut profile = empty_profile();
        f.commit_into(&mut profile).unwrap();

        let back = RoastForm::from_profile(&profile, DialogContext::default()).unwrap();
        assert_eq!(back.props.title, "Ethiopia");
        assert_eq!(back.props.beans, "Yirgacheffe");
        assert_eq!(back.props.roastingnotes, "first crack at 196");
        assert!(back.props.drops);
        assert_eq!(back.props.roasterheating, 2);
        assert_eq!(back.props.roastbatchnr, 42);
        assert_eq!(back.props.roastbatchpos, 3);
        assert_eq!((back.props.beansize_min, back.props.beansize_max), (14, 18));
        assert_eq!(back.props.roastersize, 15.0);
        assert_eq!(back.props.weight.0, 200.0);
        assert_eq!(back.props.weight.1, 170.0);
        assert_eq!(back.props.weight.2, "g");
        assert_eq!(back.props.moisture_greens, 11.0);
        assert_eq!(back.props.moisture_roasted, 1.0);
        assert_eq!(back.edits.labels.weight_percent, "-15.0%");
        assert_eq!(back.edits.density_in, "200");
    }

    #[test]
    fn failed_commit_writes_nothing() {
        let mut f = form();
        f.props.title = "Keep me".into();
        type_into(&mut f, |e| &mut e.volume_out, "xyz");
        let mut profile = empty_profile();
        profile.data.insert("title".into(), Value::Str("old".into()));
        // an invalid weight unit index makes the commit fail before anything is written
        f.edits.weight_unit = 99;
        assert!(f.commit_into(&mut profile).is_err());
        assert_eq!(profile.data.get("title"), Some(&Value::Str("old".into())));
    }

    #[test]
    fn screen_sizes_are_clamped_on_commit() {
        let mut f = form();
        f.screen_min = "45".into();
        f.screen_max = "bad".into();
        let mut profile = empty_profile();
        f.commit_into(&mut profile).unwrap();
        assert_eq!(f.props.beansize_min, 30);
        assert_eq!(f.props.beansize_max, 0);
    }
}

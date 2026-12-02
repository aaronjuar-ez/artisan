//! The extra-device formulas as the live recorder reads them (`artisan_recorder::RecorderSettings::extra_math`).
//!
//! Python's `+Virtual` devices (id 25) take their curves from the formulas, so the recorder skips the
//! input filters on them (`ExtraDeviceMath::virtual_device`). Every other device reads its channels
//! from the device and only evaluates the formulas on top.

use artisan_recorder::{ExtraDeviceMath, MathFormula, RecorderSettings};
use artisan_settings::{ExtraDevices, VIRTUAL_ID};

/// One [`ExtraDeviceMath`] per device, in row order. Blank formulas mean none, as in Python.
pub fn extra_math(devices: &ExtraDevices) -> Vec<ExtraDeviceMath> {
    devices
        .devices
        .iter()
        .map(|d| ExtraDeviceMath {
            virtual_device: d.device == VIRTUAL_ID,
            expression1: MathFormula::new(d.expr1.clone()),
            expression2: MathFormula::new(d.expr2.clone()),
        })
        .collect()
}

/// Sets `settings.extra_math` from the devices. The other recorder settings are left alone.
pub fn apply_to(devices: &ExtraDevices, settings: &mut RecorderSettings) {
    settings.extra_math = extra_math(devices);
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_settings::ExtraDeviceLists;

    #[test]
    fn virtual_devices_are_flagged_and_formulas_are_parsed() {
        let lists = ExtraDeviceLists {
            devices: vec![58, VIRTUAL_ID],
            exprs1: vec![String::new(), "Y12 - Y2".into()],
            exprs2: vec![String::new(), "0.5365*Y5 - 3.101".into()],
            ..ExtraDeviceLists::default()
        };
        let devices = ExtraDevices::from_lists(&lists);
        let math = extra_math(&devices);
        assert_eq!(math.len(), 2);
        assert!(!math[0].virtual_device);
        assert!(math[1].virtual_device);
        assert!(math[0].expression1.is_blank());
        assert_eq!(math[1].expression1.source(), "Y12 - Y2");
        assert!(math[1].expression1.error().is_none());
        assert!(math[1].expression2.expr().is_some());
    }

    #[test]
    fn a_bad_formula_keeps_its_error_for_the_caller() {
        let lists = ExtraDeviceLists {
            devices: vec![VIRTUAL_ID],
            exprs1: vec!["Y2 +* 3".into()],
            ..ExtraDeviceLists::default()
        };
        let math = extra_math(&ExtraDevices::from_lists(&lists));
        assert!(math[0].expression1.error().is_some());
    }

    #[test]
    fn apply_replaces_only_the_extra_math() {
        let mut settings = RecorderSettings::new(artisan_recorder::TempMode::C, 1.0);
        let before = settings.clone();
        let devices = ExtraDevices::from_lists(&ExtraDeviceLists {
            devices: vec![VIRTUAL_ID],
            ..ExtraDeviceLists::default()
        });
        apply_to(&devices, &mut settings);
        assert_eq!(settings.extra_math.len(), 1);
        assert_eq!(settings.swap_et_bt, before.swap_et_bt);
        assert_eq!(settings.interval, before.interval);
    }
}

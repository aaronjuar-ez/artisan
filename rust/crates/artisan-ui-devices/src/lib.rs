//! The Extra Devices table of Artisan's Devices dialog as an egui panel, with the model behind it.
//!
//! Python's "Extra Devices" tab (`src/artisanlib/devices.py`, `DeviceAssignmentDlg`) edits up to ten
//! extra devices: their device, labels, formulas, colours, LCD, curve, delta-axis and fill settings.
//!
//! * [`ExtraDevicesView`] is the panel. [`ExtraDevicesView::ui`] shows it and returns
//!   [`ExtraDevicesOutcome::Apply`] with the edited [`ExtraDevices`].
//! * The model is `artisan_settings::ExtraDevices`, which reads and writes the `ExtraDev` settings
//!   group. This crate adds the conversions that the model does not own: [`profile`] for the `.alog`
//!   profile keys, and [`recorder`] for the formulas the live recorder evaluates.
//! * [`labels`] and [`colour`] are the small helpers the table needs (label placeholders, colour text).
//!
//! The crate does not touch the application. Apply hands back the devices, and the app decides what
//! they change.

pub mod colour;
pub mod labels;
pub mod profile;
pub mod recorder;
mod view;

pub use artisan_settings::{device_choices, DeviceChoice, ExtraDevice, ExtraDeviceLists, ExtraDevices};
pub use labels::LabelContext;
pub use view::{ExtraDevicesOutcome, ExtraDevicesView};

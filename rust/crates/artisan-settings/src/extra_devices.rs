//! The extra devices of Artisan's Devices dialog, "Extra Devices" tab (`src/artisanlib/devices.py`,
//! `DeviceAssignmentDlg`), and the `ExtraDev` settings group that keeps them (`main.py`,
//! `getExtraDeviceSettings` and `setExtraDeviceSettings`).
//!
//! Python keeps one list per field. The device, name, formula and colour lists have one entry per
//! extra device, but the visibility, delta and fill lists are always `nLCDS` long, whatever the
//! device count. A row here holds one device's fields. The flags of the positions past the last row
//! are kept as [`Slot`]s, so a save writes the same lists Python would, and a delete shifts them as
//! Python's `pop` does.
//!
//! [`ExtraDeviceLists`] is the list form that both the settings file and the `.alog` profile use.
//! [`ExtraDevices::from_lists`] and [`ExtraDevices::to_lists`] convert between it and the rows.

use artisan_devices::registry::{
    device_id, device_name, DEVICE_ID_MAX, DEVICE_ID_MIN, DEVICE_ID_NONE, DEVICE_ID_VIRTUAL,
    DEVICE_NAMES,
};

use crate::settings::Settings;

/// Python `ApplicationWindow.nLCDS`: the number of extra-device LCDs. The flag lists have this length.
pub const N_LCDS: usize = 10;
/// The first label of a new device (`addDevice`).
pub const DEFAULT_NAME1: &str = "Extra 1";
/// The second label of a new device (`addDevice`).
pub const DEFAULT_NAME2: &str = "Extra 2";
/// The colour of a new device, and the padding of colour lists (`addDevice`, `ensureCorrectExtraDeviceListLength`).
pub const DEFAULT_COLOR: &str = "#000000";

/// The `+Virtual` device id that `addDevice` gives every new row, as an `i64`.
pub const VIRTUAL_ID: i64 = DEVICE_ID_VIRTUAL as i64;
/// The `NONE` device id (manual BT/ET input), which an extra device cannot have.
pub const NONE_ID: i64 = DEVICE_ID_NONE as i64;

/// The flags of one position: visibility, delta axis and fill. Python keeps each in an `nLCDS` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub lcd1: bool,
    pub lcd2: bool,
    pub curve1: bool,
    pub curve2: bool,
    pub delta1: bool,
    pub delta2: bool,
    /// Fill alpha in percent (Python `extraFill1[i]`).
    pub fill1: i64,
    pub fill2: i64,
}

impl Slot {
    /// The values that `delextradevice`, `ensureCorrectExtraDeviceListLength` and
    /// `resetExtraDevices` use: LCDs hidden, curves shown, no delta, no fill.
    pub const PADDING: Slot = Slot {
        lcd1: false,
        lcd2: false,
        curve1: true,
        curve2: true,
        delta1: false,
        delta2: false,
        fill1: 0,
        fill2: 0,
    };

    /// The values that `addDevice` gives a new device: its LCDs are shown, the rest as [`Slot::PADDING`].
    pub const ADDED: Slot = Slot { lcd1: true, lcd2: true, ..Slot::PADDING };
}

impl Default for Slot {
    fn default() -> Self {
        Slot::PADDING
    }
}

/// One extra device: one row of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtraDevice {
    /// Device id (Python `extradevices[i]`), 1-based into the device registry.
    pub device: i64,
    /// First label (Python `extraname1[i]`). Labels may hold `{0}`-style placeholders.
    pub name1: String,
    /// Second label (Python `extraname2[i]`).
    pub name2: String,
    /// Formula of the first curve (Python `extramathexpression1[i]`). Blank means none.
    pub expr1: String,
    /// Formula of the second curve (Python `extramathexpression2[i]`). Blank means none.
    pub expr2: String,
    /// Colour of the first curve as stored (Python `extradevicecolor1[i]`), e.g. `#ff5d00`.
    pub color1: String,
    /// Colour of the second curve (Python `extradevicecolor2[i]`).
    pub color2: String,
    /// The first LCD is shown (Python `extraLCDvisibility1[i]`).
    pub lcd1: bool,
    /// The second LCD is shown (Python `extraLCDvisibility2[i]`).
    pub lcd2: bool,
    /// The first curve is drawn (Python `extraCurveVisibility1[i]`).
    pub curve1: bool,
    /// The second curve is drawn (Python `extraCurveVisibility2[i]`).
    pub curve2: bool,
    /// The first curve is drawn on the RoR axis (Python `extraDelta1[i]`).
    pub delta1: bool,
    /// The second curve is drawn on the RoR axis (Python `extraDelta2[i]`).
    pub delta2: bool,
    /// Fill of the first curve, alpha in percent (Python `extraFill1[i]`).
    pub fill1: i64,
    /// Fill of the second curve, alpha in percent (Python `extraFill2[i]`).
    pub fill2: i64,
}

impl ExtraDevice {
    /// A new device as `addDevice` makes it: `+Virtual`, labels "Extra 1" and "Extra 2", black
    /// colours, no formulas, and the flags of [`Slot::ADDED`].
    pub fn added() -> Self {
        let mut row = ExtraDevice {
            device: VIRTUAL_ID,
            name1: DEFAULT_NAME1.to_owned(),
            name2: DEFAULT_NAME2.to_owned(),
            expr1: String::new(),
            expr2: String::new(),
            color1: DEFAULT_COLOR.to_owned(),
            color2: DEFAULT_COLOR.to_owned(),
            lcd1: false,
            lcd2: false,
            curve1: false,
            curve2: false,
            delta1: false,
            delta2: false,
            fill1: 0,
            fill2: 0,
        };
        row.set_slot(Slot::ADDED);
        row
    }

    fn slot(&self) -> Slot {
        Slot {
            lcd1: self.lcd1,
            lcd2: self.lcd2,
            curve1: self.curve1,
            curve2: self.curve2,
            delta1: self.delta1,
            delta2: self.delta2,
            fill1: self.fill1,
            fill2: self.fill2,
        }
    }

    fn set_slot(&mut self, s: Slot) {
        self.lcd1 = s.lcd1;
        self.lcd2 = s.lcd2;
        self.curve1 = s.curve1;
        self.curve2 = s.curve2;
        self.delta1 = s.delta1;
        self.delta2 = s.delta2;
        self.fill1 = s.fill1;
        self.fill2 = s.fill2;
    }
}

/// The extra devices and the table's column widths. Python keeps these as separate lists on the
/// application; here they are one value, so Apply can hand the whole thing back.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtraDevices {
    /// One row per extra device, in Python's order.
    pub devices: Vec<ExtraDevice>,
    /// The flags of the positions past the last row, in order. Together with the rows' flags they
    /// make the `nLCDS`-long lists that Python keeps.
    spare: Vec<Slot>,
    /// `devicetablecolumnwidths`. The panel does not edit it; it is kept so a save writes it back.
    pub column_widths: Vec<i64>,
}

impl Default for ExtraDevices {
    /// No devices. Every flag position holds [`Slot::PADDING`], as `resetExtraDevices` leaves them.
    fn default() -> Self {
        Self { devices: Vec::new(), spare: vec![Slot::PADDING; N_LCDS], column_widths: Vec::new() }
    }
}

impl ExtraDevices {
    /// The number of extra devices.
    pub fn len(&self) -> usize {
        self.devices.len()
    }

    /// True when there are no extra devices.
    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    /// Python `addDevice` (the Add button). Appends a `+Virtual` row and returns its index.
    /// Returns `None` when all `nLCDS` LCDs are in use, as the Add button is then disabled
    /// (`enableDisableAddDeleteButtons`).
    pub fn add(&mut self) -> Option<usize> {
        let n = self.devices.len();
        if n >= N_LCDS {
            return None;
        }
        let mut flags = self.flags();
        flags[n] = Slot::ADDED;
        self.devices.push(ExtraDevice::added());
        self.set_flags(flags);
        Some(n)
    }

    /// Python `delextradevice`. Removes row `x` and pops the flag lists at `x`, padding at the end.
    /// Returns false (and changes nothing) when `x` is out of range.
    pub fn delete(&mut self, x: usize) -> bool {
        if x >= self.devices.len() {
            return false;
        }
        let mut flags = self.flags();
        flags.remove(x);
        flags.push(Slot::PADDING);
        self.devices.remove(x);
        self.set_flags(flags);
        true
    }

    /// Python `resetExtraDevices`: removes every device and resets the flags. The column widths stay.
    pub fn reset(&mut self) {
        self.devices.clear();
        self.spare = vec![Slot::PADDING; N_LCDS];
    }

    /// The row index that Python's delete button removes: the selected row, or the last row when
    /// nothing is selected (`deldevice`). `None` when there are no rows.
    pub fn delete_target(&self, selected: Option<usize>) -> Option<usize> {
        if self.devices.is_empty() {
            return None;
        }
        Some(selected.filter(|&s| s < self.devices.len()).unwrap_or(self.devices.len() - 1))
    }

    /// The flags of every position: the rows' flags, then the spare ones. Always at least
    /// `nLCDS` long, like Python's lists.
    fn flags(&self) -> Vec<Slot> {
        let mut flags: Vec<Slot> = self.devices.iter().map(ExtraDevice::slot).collect();
        flags.extend(self.spare.iter().copied());
        flags.resize(self.devices.len().max(N_LCDS), Slot::PADDING);
        flags
    }

    /// Stores `flags` back: the first positions go to the rows, the rest stay spare.
    fn set_flags(&mut self, flags: Vec<Slot>) {
        let n = self.devices.len();
        for (row, slot) in self.devices.iter_mut().zip(&flags) {
            row.set_slot(*slot);
        }
        self.spare = flags.get(n..).unwrap_or(&[]).to_vec();
    }

    /// The list form, as Python writes it: one entry per device, and `nLCDS`-long flag lists.
    pub fn to_lists(&self) -> ExtraDeviceLists {
        let flags = self.flags();
        ExtraDeviceLists {
            devices: self.devices.iter().map(|d| d.device).collect(),
            names1: self.devices.iter().map(|d| d.name1.clone()).collect(),
            names2: self.devices.iter().map(|d| d.name2.clone()).collect(),
            exprs1: self.devices.iter().map(|d| d.expr1.clone()).collect(),
            exprs2: self.devices.iter().map(|d| d.expr2.clone()).collect(),
            colors1: self.devices.iter().map(|d| d.color1.clone()).collect(),
            colors2: self.devices.iter().map(|d| d.color2.clone()).collect(),
            lcd1: flags.iter().map(|f| f.lcd1).collect(),
            lcd2: flags.iter().map(|f| f.lcd2).collect(),
            curve1: flags.iter().map(|f| f.curve1).collect(),
            curve2: flags.iter().map(|f| f.curve2).collect(),
            delta1: flags.iter().map(|f| f.delta1).collect(),
            delta2: flags.iter().map(|f| f.delta2).collect(),
            fill1: flags.iter().map(|f| f.fill1).collect(),
            fill2: flags.iter().map(|f| f.fill2).collect(),
        }
    }

    /// Builds the rows from the list form, as Python's load does followed by
    /// `ensureCorrectExtraDeviceListLength`: name, formula and colour lists are cut to the device
    /// count and padded with the defaults; flag lists are cut to `nLCDS` and padded with
    /// [`Slot::PADDING`]. Device ids are kept as they are. Use [`ExtraDevices::from_settings`] for
    /// the range check that settings apply.
    pub fn from_lists(lists: &ExtraDeviceLists) -> Self {
        let n = lists.devices.len();
        let names1 = fixed(&lists.names1, n, DEFAULT_NAME1.to_owned());
        let names2 = fixed(&lists.names2, n, DEFAULT_NAME2.to_owned());
        let exprs1 = fixed(&lists.exprs1, n, String::new());
        let exprs2 = fixed(&lists.exprs2, n, String::new());
        let colors1 = fixed(&lists.colors1, n, DEFAULT_COLOR.to_owned());
        let colors2 = fixed(&lists.colors2, n, DEFAULT_COLOR.to_owned());
        let devices = (0..n)
            .map(|i| ExtraDevice {
                device: lists.devices[i],
                name1: names1[i].clone(),
                name2: names2[i].clone(),
                expr1: exprs1[i].clone(),
                expr2: exprs2[i].clone(),
                color1: colors1[i].clone(),
                color2: colors2[i].clone(),
                lcd1: false,
                lcd2: false,
                curve1: false,
                curve2: false,
                delta1: false,
                delta2: false,
                fill1: 0,
                fill2: 0,
            })
            .collect();
        let lcd1 = fixed(&lists.lcd1, N_LCDS, Slot::PADDING.lcd1);
        let lcd2 = fixed(&lists.lcd2, N_LCDS, Slot::PADDING.lcd2);
        let curve1 = fixed(&lists.curve1, N_LCDS, Slot::PADDING.curve1);
        let curve2 = fixed(&lists.curve2, N_LCDS, Slot::PADDING.curve2);
        let delta1 = fixed(&lists.delta1, N_LCDS, Slot::PADDING.delta1);
        let delta2 = fixed(&lists.delta2, N_LCDS, Slot::PADDING.delta2);
        let fill1 = fixed(&lists.fill1, N_LCDS, Slot::PADDING.fill1);
        let fill2 = fixed(&lists.fill2, N_LCDS, Slot::PADDING.fill2);
        let flags: Vec<Slot> = (0..n.max(N_LCDS))
            .map(|k| {
                if k < N_LCDS {
                    Slot {
                        lcd1: lcd1[k],
                        lcd2: lcd2[k],
                        curve1: curve1[k],
                        curve2: curve2[k],
                        delta1: delta1[k],
                        delta2: delta2[k],
                        fill1: fill1[k],
                        fill2: fill2[k],
                    }
                } else {
                    Slot::PADDING
                }
            })
            .collect();
        let mut out = ExtraDevices { devices, spare: Vec::new(), column_widths: Vec::new() };
        out.set_flags(flags);
        out
    }

    /// Reads the `ExtraDev` group. Device ids outside the registry, and `NONE`, become `+Virtual`
    /// (`getExtraDeviceSettings`). A missing key gives the Python default for that list.
    pub fn from_settings(settings: &Settings) -> Self {
        let mut lists = read_lists(settings);
        lists.devices = lists.devices.iter().map(|&id| clamp_device(id)).collect();
        let mut out = Self::from_lists(&lists);
        out.column_widths = settings.get_i64_list(&key("devicetablecolumnwidths"), &[]);
        out
    }

    /// Writes the `ExtraDev` group, as `setExtraDeviceSettings` does.
    pub fn write_settings(&self, settings: &mut Settings) {
        let lists = self.to_lists();
        settings.set_i64_list(&key("extradevices"), &lists.devices);
        settings.set_str_list(&key("extraname1"), &lists.names1);
        settings.set_str_list(&key("extraname2"), &lists.names2);
        settings.set_str_list(&key("extramathexpression1"), &lists.exprs1);
        settings.set_str_list(&key("extramathexpression2"), &lists.exprs2);
        settings.set_str_list(&key("extradevicecolor1"), &lists.colors1);
        settings.set_str_list(&key("extradevicecolor2"), &lists.colors2);
        settings.set_bool_list(&key("extraLCDvisibility1"), &lists.lcd1);
        settings.set_bool_list(&key("extraLCDvisibility2"), &lists.lcd2);
        settings.set_bool_list(&key("extraCurveVisibility1"), &lists.curve1);
        settings.set_bool_list(&key("extraCurveVisibility2"), &lists.curve2);
        settings.set_bool_list(&key("extraDelta1"), &lists.delta1);
        settings.set_bool_list(&key("extraDelta2"), &lists.delta2);
        settings.set_i64_list(&key("extraFill1"), &lists.fill1);
        settings.set_i64_list(&key("extraFill2"), &lists.fill2);
        settings.set_i64_list(&key("devicetablecolumnwidths"), &self.column_widths);
    }

    /// The table as tab-separated text, with a header line: what Python's "Copy Table" puts on the
    /// clipboard. Colours are the stored values (see the notes for the Python difference).
    pub fn copy_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&COLUMN_HEADERS.join("\t"));
        out.push('\n');
        for d in &self.devices {
            let fields = [
                device_display_name(d.device).to_owned(),
                d.color1.clone(),
                d.color2.clone(),
                d.name1.clone(),
                d.name2.clone(),
                d.expr1.clone(),
                d.expr2.clone(),
                d.lcd1.to_string(),
                d.lcd2.to_string(),
                d.curve1.to_string(),
                d.curve2.to_string(),
                d.delta1.to_string(),
                d.delta2.to_string(),
                d.fill1.to_string(),
                d.fill2.to_string(),
            ];
            out.push_str(&fields.join("\t"));
            out.push('\n');
        }
        out
    }
}

/// The column headers of the Extra Devices table, as `createDeviceTable` sets them (Linux labels).
pub const COLUMN_HEADERS: [&str; 15] = [
    "Device",
    "Color 1",
    "Color 2",
    "Label 1",
    "Label 2",
    "y1(x)",
    "y2(x)",
    "LCD 1",
    "LCD 2",
    "Curve 1",
    "Curve 2",
    "Delta Axis 1",
    "Delta Axis 2",
    "Fill 1",
    "Fill 2",
];

/// The `ExtraDev` lists as Python stores them: one entry per device for the first eight lists, and
/// `nLCDS`-long flag lists. Converted with [`ExtraDevices::from_lists`] and [`ExtraDevices::to_lists`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExtraDeviceLists {
    /// Device ids (`extradevices`).
    pub devices: Vec<i64>,
    /// Labels 1 (`extraname1`).
    pub names1: Vec<String>,
    /// Labels 2 (`extraname2`).
    pub names2: Vec<String>,
    /// Formulas 1 (`extramathexpression1`).
    pub exprs1: Vec<String>,
    /// Formulas 2 (`extramathexpression2`).
    pub exprs2: Vec<String>,
    /// Colours 1 (`extradevicecolor1`).
    pub colors1: Vec<String>,
    /// Colours 2 (`extradevicecolor2`).
    pub colors2: Vec<String>,
    /// `extraLCDvisibility1`.
    pub lcd1: Vec<bool>,
    /// `extraLCDvisibility2`.
    pub lcd2: Vec<bool>,
    /// `extraCurveVisibility1`.
    pub curve1: Vec<bool>,
    /// `extraCurveVisibility2`.
    pub curve2: Vec<bool>,
    /// `extraDelta1`.
    pub delta1: Vec<bool>,
    /// `extraDelta2`.
    pub delta2: Vec<bool>,
    /// `extraFill1`.
    pub fill1: Vec<i64>,
    /// `extraFill2`.
    pub fill2: Vec<i64>,
}

fn read_lists(settings: &Settings) -> ExtraDeviceLists {
    ExtraDeviceLists {
        devices: settings.get_i64_list(&key("extradevices"), &[]),
        names1: settings.get_str_list(&key("extraname1"), &[]),
        names2: settings.get_str_list(&key("extraname2"), &[]),
        exprs1: settings.get_str_list(&key("extramathexpression1"), &[]),
        exprs2: settings.get_str_list(&key("extramathexpression2"), &[]),
        colors1: settings.get_str_list(&key("extradevicecolor1"), &[]),
        colors2: settings.get_str_list(&key("extradevicecolor2"), &[]),
        lcd1: settings.get_bool_list(&key("extraLCDvisibility1"), &[]),
        lcd2: settings.get_bool_list(&key("extraLCDvisibility2"), &[]),
        curve1: settings.get_bool_list(&key("extraCurveVisibility1"), &[]),
        curve2: settings.get_bool_list(&key("extraCurveVisibility2"), &[]),
        delta1: settings.get_bool_list(&key("extraDelta1"), &[]),
        delta2: settings.get_bool_list(&key("extraDelta2"), &[]),
        fill1: settings.get_i64_list(&key("extraFill1"), &[]),
        fill2: settings.get_i64_list(&key("extraFill2"), &[]),
    }
}

fn key(name: &str) -> String {
    format!("ExtraDev/{name}")
}

/// The first `len` entries of `values`, padded with `fill` (Python `[:n]` then `+ [fill]*k`).
fn fixed<T: Clone>(values: &[T], len: usize, fill: T) -> Vec<T> {
    (0..len).map(|i| values.get(i).cloned().unwrap_or_else(|| fill.clone())).collect()
}

/// Python `getExtraDeviceSettings`: an id that is outside the registry, or `NONE`, becomes `+Virtual`.
fn clamp_device(id: i64) -> i64 {
    let max = i64::from(DEVICE_ID_MAX);
    if i64::from(DEVICE_ID_MIN) < id && id <= max && id != NONE_ID {
        id
    } else {
        VIRTUAL_ID
    }
}

/// One entry of the device combo of the Extra Devices tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceChoice {
    /// The name shown, without the `+` prefix (`createDeviceTable`).
    pub name: String,
    /// The id that the choice stores: the plain registry entry when there is one, else the `+` entry.
    pub id: i64,
}

/// The entries of the device combo, as `createDeviceTable` builds them: every registry device except
/// the hidden (`-`) ones and `NONE`, with `+` dropped, sorted by name. That is 201 entries. The
/// `Virtual` entry is `+Virtual`, id 25.
pub fn device_choices() -> Vec<DeviceChoice> {
    let mut out: Vec<DeviceChoice> = DEVICE_NAMES
        .iter()
        .filter(|&&n| !n.starts_with('-') && n != "NONE")
        .map(|&n| {
            let name = n.strip_prefix('+').unwrap_or(n);
            let id = device_id(name)
                .or_else(|| device_id(&format!("+{name}")))
                .map_or(VIRTUAL_ID, i64::from);
            DeviceChoice { name: name.to_owned(), id }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The registry name of a device id, with its prefix (`-`, `+` or none). `None` for ids outside the
/// registry.
pub fn registry_name(id: i64) -> Option<&'static str> {
    u16::try_from(id).ok().and_then(device_name)
}

/// The name a row shows for device `id` (`createDeviceTable`): the registry name without `+`, or
/// `Virtual` for `NONE` and for ids outside the registry. A hidden (`-`) device keeps its `-`.
pub fn device_display_name(id: i64) -> &'static str {
    if id == NONE_ID {
        return "Virtual";
    }
    match registry_name(id) {
        Some(name) => name.strip_prefix('+').unwrap_or(name),
        None => "Virtual",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists_of(devices: &[i64]) -> ExtraDeviceLists {
        ExtraDeviceLists { devices: devices.to_vec(), ..ExtraDeviceLists::default() }
    }

    #[test]
    fn add_gives_the_add_device_defaults_and_stops_at_n_lcds() {
        let mut d = ExtraDevices::default();
        assert_eq!(d.add(), Some(0));
        let row = &d.devices[0];
        assert_eq!(row.device, VIRTUAL_ID);
        assert_eq!((row.name1.as_str(), row.name2.as_str()), ("Extra 1", "Extra 2"));
        assert_eq!((row.color1.as_str(), row.color2.as_str()), ("#000000", "#000000"));
        assert_eq!((row.expr1.as_str(), row.expr2.as_str()), ("", ""));
        assert!(row.lcd1 && row.lcd2 && row.curve1 && row.curve2);
        assert!(!row.delta1 && !row.delta2);
        assert_eq!((row.fill1, row.fill2), (0, 0));
        for _ in 1..N_LCDS {
            assert!(d.add().is_some());
        }
        assert_eq!(d.len(), N_LCDS);
        assert_eq!(d.add(), None);
        assert_eq!(d.to_lists().lcd1.len(), N_LCDS);
    }

    #[test]
    fn delete_pads_the_flags_like_delextradevice() {
        let mut d = ExtraDevices::default();
        d.add();
        d.add();
        d.devices[0].lcd1 = false;
        d.devices[1].fill1 = 40;
        // Deleting row 0 moves row 1's flags up, and the padding goes on the end.
        assert!(d.delete(0));
        assert_eq!(d.len(), 1);
        assert_eq!(d.devices[0].fill1, 40);
        let lists = d.to_lists();
        assert_eq!(lists.lcd1.len(), N_LCDS);
        assert!(lists.lcd1[0]);
        assert_eq!(lists.lcd1[1..], [false; N_LCDS - 1]);
        assert!(!d.delete(5));
    }

    #[test]
    fn spare_flags_move_into_the_rows_on_delete() {
        // Five devices, with spare positions 5..=9 holding F,T,F,T,T. Deleting row 0 moves every
        // later position down by one, and the padding goes on the end.
        let mut lists = lists_of(&[25, 25, 25, 25, 25]);
        lists.lcd1 = vec![false, false, false, false, false, false, true, false, true, true];
        let mut d = ExtraDevices::from_lists(&lists);
        assert!(d.delete(0));
        let out = d.to_lists();
        assert_eq!(out.devices.len(), 4);
        // The rows take positions 1..=4 and the spare takes the rest, shifted down by one.
        assert_eq!(out.lcd1, [false, false, false, false, false, true, false, true, true, false]);
    }

    #[test]
    fn reset_clears_rows_and_keeps_the_widths() {
        let mut d = ExtraDevices::default();
        d.add();
        d.column_widths = vec![120, 80];
        d.reset();
        assert!(d.is_empty());
        assert_eq!(d.column_widths, [120, 80]);
        assert_eq!(d.to_lists().lcd1, [false; N_LCDS]);
        assert_eq!(d.to_lists().curve1, [true; N_LCDS]);
    }

    #[test]
    fn delete_target_is_the_selection_or_the_last_row() {
        let mut d = ExtraDevices::default();
        assert_eq!(d.delete_target(None), None);
        d.add();
        d.add();
        d.add();
        assert_eq!(d.delete_target(None), Some(2));
        assert_eq!(d.delete_target(Some(0)), Some(0));
        assert_eq!(d.delete_target(Some(9)), Some(2));
    }

    #[test]
    fn short_lists_are_padded_and_long_name_lists_are_cut() {
        let lists = ExtraDeviceLists {
            devices: vec![22, 25, 58],
            names1: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            colors1: vec!["#123456".into()],
            lcd1: vec![true],
            fill1: vec![7; 12],
            ..ExtraDeviceLists::default()
        };
        let d = ExtraDevices::from_lists(&lists);
        assert_eq!(d.devices[0].name1, "A");
        assert_eq!(d.devices[2].name1, "C");
        assert_eq!(d.devices[1].color1, "#000000");
        assert_eq!(d.devices[0].name2, DEFAULT_NAME2);
        assert!(d.devices[0].lcd1 && !d.devices[1].lcd1);
        // Flags past the devices: curve shown, LCD hidden, fill from the list cut to nLCDS.
        let out = d.to_lists();
        assert_eq!(out.curve1, [true; N_LCDS]);
        assert_eq!(out.fill1, [7; N_LCDS]);
    }

    #[test]
    fn device_choices_match_the_python_combo() {
        let choices = device_choices();
        assert_eq!(choices.len(), 201);
        assert!(choices.windows(2).all(|w| w[0].name <= w[1].name));
        assert!(choices.iter().all(|c| !c.name.starts_with('+') && !c.name.starts_with('-')));
        assert!(choices.iter().all(|c| c.name != "NONE"));
        let virt = choices.iter().find(|c| c.name == "Virtual").unwrap();
        assert_eq!(virt.id, VIRTUAL_ID);
        // "Program" is a plain entry (27), and "Program 34" is "+Program 34" (48).
        assert_eq!(choices.iter().find(|c| c.name == "Program").unwrap().id, 27);
        assert_eq!(choices.iter().find(|c| c.name == "Program 34").unwrap().id, 48);
    }

    #[test]
    fn display_names_follow_create_device_table() {
        assert_eq!(device_display_name(25), "Virtual");
        assert_eq!(device_display_name(i64::from(DEVICE_ID_NONE)), "Virtual");
        assert_eq!(device_display_name(0), "Virtual");
        assert_eq!(device_display_name(9999), "Virtual");
        assert_eq!(device_display_name(48), "Program 34");
        assert_eq!(device_display_name(19), "-ARDUINOTC4");
    }

    #[test]
    fn settings_clamp_device_ids_outside_the_registry() {
        let mut s = Settings::new();
        s.set_i64_list(&key("extradevices"), &[0, 18, 25, 209, -4, 58]);
        let d = ExtraDevices::from_settings(&s);
        let ids: Vec<i64> = d.devices.iter().map(|r| r.device).collect();
        assert_eq!(ids, [25, 25, 25, 25, 25, 58]);
    }

    #[test]
    fn missing_settings_give_no_devices() {
        let d = ExtraDevices::from_settings(&Settings::new());
        assert!(d.is_empty());
        assert_eq!(d.to_lists().lcd1, [false; N_LCDS]);
        assert!(d.column_widths.is_empty());
    }

    #[test]
    fn copy_text_has_the_header_and_one_line_per_device() {
        let mut d = ExtraDevices::default();
        d.add();
        let text = d.copy_text();
        let mut lines = text.lines();
        assert_eq!(lines.next().unwrap(), COLUMN_HEADERS.join("\t"));
        assert_eq!(
            lines.next().unwrap(),
            "Virtual\t#000000\t#000000\tExtra 1\tExtra 2\t\t\ttrue\ttrue\ttrue\ttrue\tfalse\tfalse\t0\t0"
        );
        assert_eq!(lines.next(), None);
    }
}

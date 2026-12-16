//! Device registry. Port of `artisanlib/device_registry.py`.
//!
//! The tables below are generated from `device_registry.py` (Linux build, where
//! `deltaLabelUTF8` is `"Delta"`). Ids are 1-based, as in Python: `DEVICE_NAMES[id - 1]`.
//! Id 0 is not a device; Python uses it only as a section header.
//!
//! # Mapping from Python device ids to Rust device kinds
//!
//! Only some devices are ported. [`kind_for_device_id`] returns the kind for an id, and
//! [`create_device`] builds it. Every other id is listed here but has no implementation
//! yet, and [`kind_for_device_id`] returns `None` for it.
//!
//! | Python id | Python name          | Rust                              |
//! |-----------|----------------------|-----------------------------------|
//! | 53        | `Hottop BT/ET`       | [`DeviceKind::Hottop`] (primary)  |
//! | 54        | `+Hottop Heater/Fan` | [`DeviceKind::Hottop`] (extra)    |
//! | 134       | `Santoker BT/ET`     | [`DeviceKind::Santoker`] (primary)|
//! | 135       | `+Santoker Power/Fan`| [`DeviceKind::Santoker`] (extra)  |
//! | 136       | `+Santoker Drum`     | [`DeviceKind::Santoker`] (extra)  |
//!
//! Extra ids (`+` prefix) name channels of the same physical device, so they map to the
//! primary device's kind. The Python `DEVICES` list contains no entry for the simulator.
//! Artisan's simulation mode (`main.py`, `Simulator(...)`) is selected by the application
//! rather than by a device id, so [`crate::simulator::SimulatorDevice`] is constructed directly.
//!
//! `Santoker R BT/ET` (171) and the other Santoker ids are not ported.

use std::time::Duration;

use crate::clock::Clock;
use crate::transport::Transport;
use crate::{hottop, santoker, Device};

/// Lowest valid id (Python `DEVICE_ID_MIN`). Id 0 is a section header.
pub const DEVICE_ID_MIN: u16 = 0;
/// Highest valid id (Python `DEVICE_ID_MAX`, the length of `DEVICES`).
pub const DEVICE_ID_MAX: u16 = DEVICE_COUNT as u16;
/// Python `DEVICE_ID_NONE` (manual BT/ET input).
pub const DEVICE_ID_NONE: u16 = 18;
/// Python `DEVICE_ID_VIRTUAL` (`+Virtual`).
pub const DEVICE_ID_VIRTUAL: u16 = 25;

/// Ported device families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Hottop,
    Santoker,
}

/// Name for a 1-based id, as Python `get_device_name`. Python maps id 0 to the first entry, which is
/// almost certainly unintended. This port returns `None` for out-of-range ids.
pub fn device_name(id: u16) -> Option<&'static str> {
    if (1..=DEVICE_ID_MAX).contains(&id) {
        Some(DEVICE_NAMES[usize::from(id) - 1])
    } else {
        None
    }
}

/// 1-based id for a name, as Python `get_device_id` (first match).
pub fn device_id(name: &str) -> Option<u16> {
    DEVICE_NAMES
        .iter()
        .position(|&n| n == name)
        .map(|i| (i + 1) as u16)
}

/// Python `is_non_temp_device_chan`: whether channel `chan` (0 or 1) of the extra device carries a
/// non-temperature value.
pub fn is_non_temp_device_chan(id: u16, chan: u8) -> bool {
    NON_TEMP_DEVICES
        .iter()
        .find(|(i, _, _)| *i == id)
        .is_some_and(|&(_, c1, c2)| match chan {
            0 => c1,
            1 => c2,
            _ => false,
        })
}

pub fn is_non_temp_device(id: u16) -> bool {
    NON_TEMP_DEVICES.iter().any(|(i, _, _)| *i == id)
}

pub fn is_phidget_device(id: u16) -> bool {
    PHIDGET_DEVICES.contains(&id)
}

pub fn is_non_serial_device(id: u16) -> bool {
    NON_SERIAL_DEVICES.contains(&id)
}

pub fn is_special_device(id: u16) -> bool {
    SPECIAL_DEVICES.contains(&id)
}

pub fn is_binary_device(id: u16) -> bool {
    BINARY_DEVICES.contains(&id)
}

/// The ported kind for a Python device id, or `None` if the id is not ported yet.
pub fn kind_for_device_id(id: u16) -> Option<DeviceKind> {
    match id {
        53 | 54 => Some(DeviceKind::Hottop),
        134..=136 => Some(DeviceKind::Santoker),
        _ => None,
    }
}

/// Builds a device of `kind` on `transport`. `clock` is used for timing-sensitive
/// control loops (Hottop); Santoker ignores it.
pub fn create_device(
    kind: DeviceKind,
    transport: Box<dyn Transport>,
    clock: Box<dyn Clock>,
) -> Box<dyn Device> {
    match kind {
        DeviceKind::Hottop => Box::new(hottop::HottopDevice::new(transport, clock)),
        DeviceKind::Santoker => Box::new(santoker::SantokerDevice::new(transport, false)),
    }
}

/// Hottop control loop interval, re-exported for callers that schedule UI updates.
pub const HOTTOP_SEND_INTERVAL: Duration = hottop::SEND_INTERVAL;

pub const DEVICE_COUNT: usize = 208;
/// Device names indexed by `id - 1` (Python: `DEVICES[id - 1]`).
pub const DEVICE_NAMES: [&str; DEVICE_COUNT] = [
    "Omega HH806AU",
    "Omega HH506RA",
    "CENTER 309",
    "CENTER 306",
    "CENTER 305",
    "CENTER 304",
    "CENTER 303",
    "CENTER 302",
    "CENTER 301",
    "CENTER 300",
    "VOLTCRAFT K204",
    "VOLTCRAFT K202",
    "VOLTCRAFT 300K",
    "VOLTCRAFT 302KJ",
    "EXTECH 421509",
    "Omega HH802U",
    "Omega HH309",
    "NONE",
    "-ARDUINOTC4",
    "TE VA18B",
    "+CENTER 309 34",
    "+PID SV/DUTY %",
    "Omega HHM28[6]",
    "+VOLTCRAFT K204 34",
    "+Virtual",
    "-DTAtemperature",
    "Program",
    "+ArduinoTC4 34",
    "MODBUS",
    "VOLTCRAFT K201",
    "Amprobe TMD-56",
    "+ArduinoTC4 56",
    "+MODBUS 34",
    "Phidget 1048 4xTC 01",
    "+Phidget 1048 4xTC 23",
    "+Phidget 1048 4xTC AT",
    "Phidget 1046 4xRTD 01",
    "+Phidget 1046 4xRTD 23",
    "Mastech MS6514",
    "Phidget IO 01",
    "+Phidget IO 23",
    "+Phidget IO 45",
    "+Phidget IO 67",
    "+ArduinoTC4 78",
    "Yocto Thermocouple",
    "Yocto PT100",
    "Phidget 1045 IR",
    "+Program 34",
    "+Program 56",
    "DUMMY",
    "+CENTER 304 34",
    "Phidget 1051 1xTC 01",
    "Hottop BT/ET",
    "+Hottop Heater/Fan",
    "+MODBUS 56",
    "Apollo DT301",
    "EXTECH 755",
    "Phidget TMP1101 4xTC 01",
    "+Phidget TMP1101 4xTC 23",
    "+Phidget TMP1101 4xTC AT",
    "Phidget TMP1100 1xTC",
    "Phidget 1011 IO 01",
    "Phidget HUB IO 01",
    "+Phidget HUB IO 23",
    "+Phidget HUB IO 45",
    "-Omega HH806W",
    "VOLTCRAFT PL-125-T2",
    "Phidget TMP1200 1xRTD A",
    "Phidget IO Digital 01",
    "+Phidget IO Digital 23",
    "+Phidget IO Digital 45",
    "+Phidget IO Digital 67",
    "Phidget 1011 IO Digital 01",
    "Phidget HUB IO Digital 01",
    "+Phidget HUB IO Digital 23",
    "+Phidget HUB IO Digital 45",
    "VOLTCRAFT PL-125-T4",
    "+VOLTCRAFT PL-125-T4 34",
    "S7",
    "+S7 34",
    "+S7 56",
    "+S7 78",
    "Aillio Bullet R1 BT/DT",
    "+Aillio Bullet R1 Heater/Fan",
    "+Aillio Bullet R1 BT RoR/Drum",
    "+Aillio Bullet R1 Voltage/Exhaust",
    "+Aillio Bullet R1 State/Fan RPM",
    "+Program 78",
    "+Program 910",
    "+Slider 01",
    "+Slider 23",
    "-Probat Middleware",
    "-Probat Middleware burner/drum",
    "-Probat Middleware fan/pressure",
    "Phidget DAQ1400 Current",
    "Phidget DAQ1400 Frequency",
    "Phidget DAQ1400 Digital",
    "Phidget DAQ1400 Voltage",
    "Aillio Bullet R1 IBTS/BT",
    "Yocto IR",
    "Behmor BT/CT",
    "+Behmor 34",
    "VICTOR 86B",
    "+Behmor 56",
    "+Behmor 78",
    "Phidget HUB IO 0",
    "Phidget HUB IO Digital 0",
    "Yocto 4-20mA Rx",
    "+MODBUS 78",
    "+S7 910",
    "WebSocket",
    "+WebSocket 34",
    "+WebSocket 56",
    "+Phidget TMP1200 1xRTD B",
    "HB BT/ET",
    "+HB DT/IT",
    "+HB AT",
    "+WebSocket 78",
    "+WebSocket 910",
    "Yocto 0-10V Rx",
    "Yocto milliVolt Rx",
    "Yocto Serial",
    "Phidget VCP1000",
    "Phidget VCP1001",
    "Phidget VCP1002",
    "ARC BT/ET",
    "+ARC MET/IT",
    "+ARC AT",
    "Yocto Power",
    "Yocto Energy",
    "Yocto Voltage",
    "Yocto Current",
    "Yocto Sensor",
    "Santoker BT/ET",
    "+Santoker Power/Fan",
    "+Santoker Drum",
    "Phidget DAQ1500",
    "Kaleido BT/ET",
    "+Kaleido SV/AT",
    "+Kaleido Drum/AH",
    "+Kaleido Heater/Fan",
    "IKAWA",
    "+IKAWA SET/RPM",
    "+IKAWA Heater/Fan",
    "+IKAWA State/Humidity",
    "Phidget DAQ1000 01",
    "+Phidget DAQ1000 23",
    "+Phidget DAQ1000 45",
    "+Phidget DAQ1000 67",
    "+MODBUS 910",
    "+S7 1112",
    "Phidget DAQ1200 01",
    "+Phidget DAQ1200 23",
    "Phidget DAQ1300 01",
    "+Phidget DAQ1300 23",
    "Phidget DAQ1301 01",
    "+Phidget DAQ1301 23",
    "+Phidget DAQ1301 45",
    "+Phidget DAQ1301 67",
    "+IKAWA DeltaHumidity/DeltaHumidity Dir.",
    "+Omega HH309 34",
    "Digi-Sense 20250-07",
    "Extech 42570",
    "Mugma BT/ET",
    "+Mugma Heater/Fan",
    "+Mugma Heater/Catalyzer",
    "+Mugma SV",
    "Phidget TMP1202 1xRTD A",
    "+Phidget TMP1202 1xRTD B",
    "ColorTrack Serial",
    "Santoker R BT/ET",
    "+Santoker IR/Board",
    "+Santoker DeltaBT/DeltaET",
    "ColorTrack BT",
    "Thermoworks BlueDOT",
    "Aillio Bullet R2",
    "+PID P/I",
    "+PID D/Error",
    "+Shelly 3EM Pro Energy/Return",
    "+Shelly Plug Energy/Last",
    "+Shelly 3EM Pro Power/S",
    "+Shelly Plug Power/Temp",
    "+Shelly Plug Voltage/Current",
    "TASI TA612C",
    "+TASI TA612C 34",
    "+CM ET/BT",
    "+RoastSeeNEXT Agtron/Crack",
    "+RoastSeeNEXT RoR/FoR",
    "+RoastSeeNEXT Distance/Time",
    "+RoastSeeNEXT Yellow",
    "+Phidget TMP1000",
    "+Phidget HUM1000 Hum/Temp",
    "+Phidget PRE1000",
    "+Yocto Meteo Hum/Temp",
    "+Yocto Meteo Pressure",
    "Orbiter BT/ET",
    "+Orbiter IT/DT",
    "+Orbiter Sound/Drum",
    "+Orbiter Damper/Heater",
    "+Orbiter Air/RoR",
    "MQTT",
    "+MQTT 34",
    "+MQTT 56",
    "+MQTT 78",
    "+MQTT 910",
    "+MQTT 1112",
    "+MODBUS 1112",
    "+Santoker XT/YT",
];

/// `(id, channel1_is_non_temp, channel2_is_non_temp)` from Python `NON_TEMP_DEVICES`.
pub const NON_TEMP_DEVICES: &[(u16, bool, bool)] = &[
    (22, false, true),
    (25, true, true),
    (40, true, true),
    (41, true, true),
    (42, true, true),
    (43, true, true),
    (50, true, true),
    (54, true, true),
    (57, true, true),
    (62, true, true),
    (63, true, true),
    (64, true, true),
    (65, true, true),
    (69, true, true),
    (70, true, true),
    (71, true, true),
    (72, true, true),
    (73, true, true),
    (74, true, true),
    (75, true, true),
    (76, true, true),
    (84, true, true),
    (85, true, true),
    (87, true, true),
    (90, true, true),
    (91, true, true),
    (95, true, true),
    (96, true, true),
    (97, true, true),
    (98, true, true),
    (106, true, true),
    (107, true, true),
    (108, true, true),
    (120, true, true),
    (121, true, true),
    (122, true, true),
    (123, true, true),
    (124, true, true),
    (125, true, true),
    (129, true, true),
    (130, true, true),
    (131, true, true),
    (132, true, true),
    (133, true, true),
    (135, true, true),
    (136, true, true),
    (137, true, true),
    (140, true, true),
    (141, true, true),
    (143, false, true),
    (144, true, true),
    (145, true, true),
    (146, true, true),
    (147, true, true),
    (148, true, true),
    (149, true, true),
    (152, true, true),
    (153, true, true),
    (154, true, true),
    (155, true, true),
    (156, true, true),
    (157, true, true),
    (158, true, true),
    (159, true, true),
    (160, true, true),
    (165, true, true),
    (166, true, true),
    (170, true, true),
    (173, true, true),
    (174, true, true),
    (177, true, true),
    (178, true, true),
    (179, true, true),
    (180, true, true),
    (181, true, true),
    (182, true, false),
    (183, true, true),
    (187, true, true),
    (188, true, true),
    (189, true, true),
    (190, true, true),
    (192, true, false),
    (193, true, true),
    (194, true, false),
    (195, true, true),
    (198, true, true),
    (199, true, true),
    (200, true, true),
];

/// Python `PHIDGET_DEVICES`.
pub const PHIDGET_DEVICES: &[u16] = &[
    34, 37, 40, 47, 52, 58, 61, 62, 63, 64, 65, 68, 69, 73, 74, 75, 76, 95, 96, 97, 98, 106, 107,
    123, 124, 125, 137, 146, 152, 154, 156, 168, 191, 192, 193,
];

/// Python `NON_SERIAL_DEVICES` (includes all Phidget ids).
pub const NON_SERIAL_DEVICES: &[u16] = &[
    18, 27, 34, 37, 40, 45, 46, 47, 52, 58, 61, 62, 63, 64, 65, 68, 69, 73, 74, 75, 76, 79, 83, 95,
    96, 97, 98, 99, 100, 106, 107, 108, 111, 120, 121, 122, 123, 124, 125, 129, 130, 131, 132, 133,
    134, 137, 138, 142, 146, 152, 154, 156, 164, 168, 171, 174, 175, 176, 191, 192, 193,
];

/// Python `SPECIAL_DEVICES`.
pub const SPECIAL_DEVICES: &[u16] = &[18, 25, 50, 90, 91];

/// Python `BINARY_DEVICES`.
pub const BINARY_DEVICES: &[u16] = &[69, 70, 71, 72, 73, 74, 75, 76];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;
    use crate::mock::MockTransport;

    #[test]
    fn table_sizes_match_python() {
        assert_eq!(DEVICE_COUNT, 208);
        assert_eq!(DEVICE_ID_MAX, 208);
        assert_eq!(NON_TEMP_DEVICES.len(), 88);
        assert_eq!(PHIDGET_DEVICES.len(), 35);
        assert_eq!(NON_SERIAL_DEVICES.len(), 61);
        assert_eq!(SPECIAL_DEVICES.len(), 5);
        assert_eq!(BINARY_DEVICES.len(), 8);
    }

    #[test]
    fn named_constants_match_python() {
        assert_eq!(device_name(DEVICE_ID_NONE), Some("NONE"));
        assert_eq!(device_name(DEVICE_ID_VIRTUAL), Some("+Virtual"));
        assert_eq!(device_id("NONE"), Some(DEVICE_ID_NONE));
        assert_eq!(device_id("+Virtual"), Some(DEVICE_ID_VIRTUAL));
    }

    #[test]
    fn name_id_round_trip_for_every_device() {
        for id in 1..=DEVICE_ID_MAX {
            let name = device_name(id).unwrap();
            // Names are unique, so the first match is the id itself.
            assert_eq!(device_id(name), Some(id), "{name}");
        }
    }

    #[test]
    fn out_of_range_ids_have_no_name() {
        assert_eq!(device_name(0), None);
        assert_eq!(device_name(DEVICE_ID_MAX + 1), None);
        assert_eq!(device_id("no such device"), None);
    }

    #[test]
    fn spot_check_names_against_python() {
        assert_eq!(device_name(1), Some("Omega HH806AU"));
        assert_eq!(device_name(53), Some("Hottop BT/ET"));
        assert_eq!(device_name(54), Some("+Hottop Heater/Fan"));
        assert_eq!(device_name(134), Some("Santoker BT/ET"));
        assert_eq!(device_name(208), Some("+Santoker XT/YT"));
        assert_eq!(
            device_name(160),
            Some("+IKAWA DeltaHumidity/DeltaHumidity Dir.")
        );
    }

    #[test]
    fn non_temp_channel_flags() {
        // 22 "+PID SV/DUTY %": (False, True)
        assert!(!is_non_temp_device_chan(22, 0));
        assert!(is_non_temp_device_chan(22, 1));
        // 182 "+Shelly Plug Power/Temp": (True, False)
        assert!(is_non_temp_device_chan(182, 0));
        assert!(!is_non_temp_device_chan(182, 1));
        // Out-of-table ids and channels are false.
        assert!(!is_non_temp_device_chan(53, 0));
        assert!(!is_non_temp_device_chan(22, 2));
        assert!(is_non_temp_device(22));
        assert!(!is_non_temp_device(53));
    }

    #[test]
    fn metadata_sets() {
        assert!(is_phidget_device(34));
        assert!(!is_phidget_device(53));
        // Non-serial includes every Phidget id and some explicit ones.
        assert!(PHIDGET_DEVICES.iter().all(|&id| is_non_serial_device(id)));
        assert!(is_non_serial_device(134)); // Santoker BT/ET is BLE/WiFi, not serial
        assert!(!is_non_serial_device(53)); // Hottop is serial
        assert!(is_special_device(DEVICE_ID_NONE));
        assert!(is_special_device(DEVICE_ID_VIRTUAL));
        assert!(is_binary_device(69));
        assert!(!is_binary_device(68));
    }

    #[test]
    fn ported_kinds() {
        assert_eq!(kind_for_device_id(53), Some(DeviceKind::Hottop));
        assert_eq!(kind_for_device_id(54), Some(DeviceKind::Hottop));
        assert_eq!(kind_for_device_id(134), Some(DeviceKind::Santoker));
        assert_eq!(kind_for_device_id(136), Some(DeviceKind::Santoker));
        assert_eq!(kind_for_device_id(DEVICE_ID_NONE), None);
        assert_eq!(kind_for_device_id(29), None); // MODBUS not ported
    }

    #[test]
    fn factory_builds_ported_devices() {
        let t = MockTransport::new();
        let c = ManualClock::new();
        let mut dev = create_device(DeviceKind::Hottop, Box::new(t.clone()), Box::new(c.clone()));
        dev.connect().unwrap();
        let mut dev = create_device(DeviceKind::Santoker, Box::new(t), Box::new(c));
        dev.connect().unwrap();
    }
}

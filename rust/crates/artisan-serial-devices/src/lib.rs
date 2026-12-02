//! Serial meter and PID-controller drivers, ported from `artisanlib/comm.py` and
//! `artisanlib/pid_control.py`.
//!
//! Each driver is a pure codec (request bytes and reply decoding, which can be tested without
//! hardware) plus a device struct that implements [`artisan_devices::Device`] over a
//! [`artisan_devices::Transport`]. Device structs take the same transport as the rest of the
//! layer, so tests use the in-memory transport and real hardware uses the `serial` feature of
//! `artisan-devices`.
//!
//! # Conventions
//!
//! * **Sentinel.** Python returns `-1` on failure. A [`Sample`](artisan_devices::Sample) carries
//!   `None` for that instead. A device's `read` returns `Err` only for transport failures the caller
//!   must handle (`NotOpen`, `Closed`, `Io`). A timeout or a bad reply is a sentinel, as in Python.
//! * **Open on read.** Python calls `openport()` whenever the port is closed. Devices here open the
//!   transport in `read`, and close it after a decode failure where Python calls `closeport()`.
//! * **Timing.** Python's `time.sleep` calls are dropped, except where a device takes an explicit
//!   gap (`FujiDevice::with_gap`, `DeltaDevice::with_gap`). Serial read timeouts do the rest.
//! * **Extra channels.** A device returns the readings of its `+` extra devices in
//!   [`Sample::extra`](artisan_devices::Sample), one [`ChannelPair`](artisan_devices::ChannelPair) per
//!   extra, each `(ET slot, BT slot)`, as Python's `(time, ET, BT)` tuples are. The order is given in
//!   each module.
//! * **Commands.** [`artisan_devices::Command`] is a closed enum owned by `artisan-devices`, so
//!   controller writes (`set_sv` on Fuji and Delta) are inherent methods, not `send_command`.
//!
//! # Modules
//!
//! | module       | devices (Python ids)                                                            |
//! |--------------|---------------------------------------------------------------------------------|
//! | `tc4`        | Arduino TC4 (19), `+ArduinoTC4 34/56/78` (28, 32, 44)                            |
//! | `fuji`       | Fuji PXG4, PXR, PXF PID (0) with BT from a second Fuji                          |
//! | `fuji_rampsoak` | Background `SETRS` ramp/soak segments for the Fuji PXG4, PXR and PXF (`replaysetrs`) |
//! | `delta`      | Delta DTA PID (26)                                                              |
//! | `center`     | CENTER 302/303/306/309 and the K201/K202/K204/300K/302KJ, HH309, Digi-Sense, Extech 42570 meters |
//! | `omega`      | Omega HH806AU, HH802U, Amprobe TMD-56 (1, 16, 31); HH506RA, EXTECH 421509 (2, 15) |
//! | `multimeter` | Mastech MS6514 (39), Apollo DT301 (56)                                          |
//! | `voltcraft`  | VOLTCRAFT PL-125-T2 and PL-125-T4 (67, 77)                                      |
//! | `extech755`  | EXTECH 755 (57)                                                                  |
//! | `behmor`     | Behmor BT/CT (101) and `+Behmor 34/56/78` (102, 104, 105)                       |
//! | `settings`   | serial line settings per device id                                              |
//! | `io`         | pyserial-style reads and conversion helpers                                     |
//!
//! Not ported here: Hottop and Santoker (in `artisan-devices`), Phidgets and Yocto (USB libraries),
//! MODBUS and S7 (the Modbus crate and a separate crate), the Program and external-program devices,
//! the Shelly, Kaleido, Mugma, Ikawa, ARC, WebSocket and Probat middleware drivers, the Victor 86B
//! meter, the HHM28 multimeter and the TE VA18B, and the HH806W.

pub mod behmor;
pub mod center;
pub mod delta;
pub mod extech755;
pub mod fuji;
pub mod fuji_rampsoak;
pub mod io;
pub mod multimeter;
pub mod omega;
pub mod settings;
pub mod tc4;
pub mod voltcraft;

#[cfg(test)]
pub(crate) mod testing;

pub use settings::{line_settings, LineSettings, Parity};

use artisan_devices::{Device, Transport};

/// A controller that supplies a temperature: a Fuji PID or a Delta DTA. Python keeps this as
/// `controlETpid` and `readBTpid`, a type code and a unit id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PidSource {
    /// A Fuji controller of this model and station (Python type 0, 1 or 4, and its unit id).
    Fuji(fuji::PidUnit),
    /// A Delta DTA at this station (Python type 2 or 3, and its unit id).
    Dta { station: u8 },
}

/// Controller choices for the PID devices, which need more than a transport.
///
/// [`DeviceOptions::default`] is Python's default: ET from a PXG4 at unit 1 and BT from a PXR at
/// unit 2. Device 0 (Fuji) uses a `Fuji` ET source. Device 26 (Delta) needs a `Dta` ET source, so
/// [`DeviceOptions::dta`] builds one for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceOptions {
    /// Python `controlETpid`: where ET comes from.
    pub control: PidSource,
    /// Python `readBTpid`: where BT comes from. `None` means no BT source. A Fuji device then
    /// reports no BT, and a Delta device uses SV as BT, as Python does.
    pub bt: Option<PidSource>,
}

impl Default for DeviceOptions {
    fn default() -> Self {
        Self {
            control: PidSource::Fuji(fuji::DEFAULT_CONTROL),
            bt: Some(PidSource::Fuji(fuji::DEFAULT_BT)),
        }
    }
}

impl DeviceOptions {
    /// Options for a Delta DTA at `station` for ET, with BT taken from SV.
    pub fn dta(station: u8) -> Self {
        Self {
            control: PidSource::Dta { station },
            bt: None,
        }
    }
}

/// Builds the device for a Python device id, using that device's default configuration.
///
/// Device 0 (Fuji) and 26 (Delta) need controller choices, so this returns `None` for them. Use
/// [`device_for_id_with`] for those.
///
/// Covers the primary ids of the ported meters and thermometers. Returns `None` for the ids that
/// need more than a transport, such as the Fuji (0) and Delta (26) PIDs, which need a station
/// number; for the extra ids, which are channels of their primary device; and for every id this
/// crate does not port.
pub fn device_for_id(id: u16, transport: Box<dyn Transport>) -> Option<Box<dyn Device>> {
    use center::CenterModel::{C302, C303, C306, C309};
    use voltcraft::Pl125Model;

    let device: Box<dyn Device> = match id {
        1 | 16 | 31 => Box::new(omega::Hh806auDevice::new(transport)),
        2 | 15 => Box::new(omega::Hh506raDevice::new(transport)),
        3 | 6 | 11 | 17 | 162 | 163 => Box::new(center::CenterDevice::new(transport, C309)),
        4 | 5 | 12 => Box::new(center::CenterDevice::new(transport, C306)),
        7 | 9 | 14 => Box::new(center::CenterDevice::new(transport, C303)),
        8 | 10 | 13 | 30 => Box::new(center::CenterDevice::new(transport, C302)),
        19 => Box::new(tc4::Tc4Device::new(transport, tc4::Tc4Config::default())),
        39 => Box::new(multimeter::Ms6514Device::new(transport)),
        56 => Box::new(multimeter::Dt301Device::new(transport)),
        67 => Box::new(voltcraft::Pl125Device::new(transport, Pl125Model::T2)),
        77 => Box::new(voltcraft::Pl125Device::new(transport, Pl125Model::T4)),
        57 => Box::new(extech755::Extech755Device::new(transport)),
        101 => Box::new(behmor::BehmorDevice::new(
            transport,
            behmor::BehmorConfig::default(),
        )),
        _ => return None,
    };
    Some(device)
}

/// Builds the Fuji (0) or Delta DTA (26) device from explicit controller choices, and any other id
/// as [`device_for_id`] does.
///
/// Returns `None` where the choice cannot be built: a Fuji device given a `Dta` ET or BT source, or
/// a Delta device given a `Fuji` ET or BT source. Each device reads BT from its own kind only. The
/// Python cross-type BT paths are not ported.
pub fn device_for_id_with(
    id: u16,
    transport: Box<dyn Transport>,
    options: &DeviceOptions,
) -> Option<Box<dyn Device>> {
    match id {
        fuji::DEVICE_ID => {
            let PidSource::Fuji(control) = options.control else {
                return None;
            };
            let device = fuji::FujiDevice::new(transport, control);
            let device = match options.bt {
                None => device,
                Some(PidSource::Fuji(bt)) => device.with_bt(bt),
                Some(PidSource::Dta { .. }) => return None,
            };
            Some(Box::new(device))
        }
        delta::DEVICE_ID => {
            let PidSource::Dta { station } = options.control else {
                return None;
            };
            let device = delta::DeltaDevice::new(transport, station);
            let device = match options.bt {
                None => device,
                Some(PidSource::Dta { station: bt }) => device.with_bt_station(bt),
                Some(PidSource::Fuji(_)) => return None,
            };
            Some(Box::new(device))
        }
        _ => device_for_id(id, transport),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::ScriptedPort;
    use artisan_devices::registry::device_name;

    /// Every id this crate names, checked against the registry.
    const NAMED: &[(u16, &str)] = &[
        (1, "Omega HH806AU"),
        (2, "Omega HH506RA"),
        (3, "CENTER 309"),
        (4, "CENTER 306"),
        (5, "CENTER 305"),
        (6, "CENTER 304"),
        (7, "CENTER 303"),
        (8, "CENTER 302"),
        (9, "CENTER 301"),
        (10, "CENTER 300"),
        (11, "VOLTCRAFT K204"),
        (12, "VOLTCRAFT K202"),
        (13, "VOLTCRAFT 300K"),
        (14, "VOLTCRAFT 302KJ"),
        (15, "EXTECH 421509"),
        (16, "Omega HH802U"),
        (17, "Omega HH309"),
        (19, "-ARDUINOTC4"),
        (22, "+PID SV/DUTY %"),
        (24, "+VOLTCRAFT K204 34"),
        (26, "-DTAtemperature"),
        (28, "+ArduinoTC4 34"),
        (30, "VOLTCRAFT K201"),
        (31, "Amprobe TMD-56"),
        (32, "+ArduinoTC4 56"),
        (39, "Mastech MS6514"),
        (44, "+ArduinoTC4 78"),
        (51, "+CENTER 304 34"),
        (57, "EXTECH 755"),
        (56, "Apollo DT301"),
        (67, "VOLTCRAFT PL-125-T2"),
        (77, "VOLTCRAFT PL-125-T4"),
        (78, "+VOLTCRAFT PL-125-T4 34"),
        (101, "Behmor BT/CT"),
        (102, "+Behmor 34"),
        (104, "+Behmor 56"),
        (105, "+Behmor 78"),
        (161, "+Omega HH309 34"),
        (162, "Digi-Sense 20250-07"),
        (163, "Extech 42570"),
    ];

    #[test]
    fn ids_match_registry_names() {
        for &(id, name) in NAMED {
            assert_eq!(device_name(id), Some(name), "id {id}");
        }
    }

    #[test]
    fn factory_covers_primary_ids_with_settings() {
        for id in [
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 19, 30, 31, 39, 56, 67, 77,
            57, 101, 162, 163,
        ] {
            let transport = ScriptedPort::new();
            assert!(device_for_id(id, Box::new(transport)).is_some(), "id {id}");
            assert!(line_settings(id).is_some(), "settings for id {id}");
        }
    }

    #[test]
    fn factory_rejects_unported_and_extra_ids() {
        for id in [0, 18, 22, 26, 28, 32, 44, 53, 54, 102, 134] {
            let transport = ScriptedPort::new();
            assert!(device_for_id(id, Box::new(transport)).is_none(), "id {id}");
        }
    }

    #[test]
    fn with_options_builds_fuji_and_dta_and_keeps_other_ids() {
        let fuji = device_for_id_with(0, Box::new(ScriptedPort::new()), &DeviceOptions::default());
        assert!(fuji.is_some());
        let dta = device_for_id_with(26, Box::new(ScriptedPort::new()), &DeviceOptions::dta(3));
        assert!(dta.is_some());
        assert!(device_for_id_with(19, Box::new(ScriptedPort::new()), &DeviceOptions::default()).is_some());
        assert!(device_for_id_with(53, Box::new(ScriptedPort::new()), &DeviceOptions::default()).is_none());
    }

    #[test]
    fn with_options_rejects_mismatched_controllers() {
        let port = || Box::new(ScriptedPort::new()) as Box<dyn Transport>;
        // Device 0 needs a Fuji ET source, and cannot read BT from a DTA.
        assert!(device_for_id_with(0, port(), &DeviceOptions::dta(1)).is_none());
        let fuji_with_dta_bt = DeviceOptions {
            control: PidSource::Fuji(fuji::DEFAULT_CONTROL),
            bt: Some(PidSource::Dta { station: 2 }),
        };
        assert!(device_for_id_with(0, port(), &fuji_with_dta_bt).is_none());
        // Device 26 needs a DTA ET source, and cannot read BT from a Fuji.
        assert!(device_for_id_with(26, port(), &DeviceOptions::default()).is_none());
        let dta_with_fuji_bt = DeviceOptions {
            control: PidSource::Dta { station: 1 },
            bt: Some(PidSource::Fuji(fuji::DEFAULT_BT)),
        };
        assert!(device_for_id_with(26, port(), &dta_with_fuji_bt).is_none());
    }

    #[test]
    fn dta_options_read_the_chosen_station_with_sv_as_bt() {
        // Python: controlETpid = [2, 3]. The request goes to station 3, and with no BT source the
        // SV stands in for BT.
        let port = ScriptedPort::new()
            .expect(b":030347010001B1\r\n", Some(b":03030401900067"))
            .expect(b":030347000001B2\r\n", Some(b":03030401F40067"));
        let mut dev = device_for_id_with(26, Box::new(port.clone()), &DeviceOptions::dta(3)).unwrap();
        let s = dev.read().unwrap();
        assert_eq!(s.et, Some(50.0));
        assert_eq!(s.bt, Some(40.0));
        assert_eq!(port.remaining(), 0);
    }
}

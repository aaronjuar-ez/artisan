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

/// Builds the device for a Python device id, using that device's default configuration.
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
}

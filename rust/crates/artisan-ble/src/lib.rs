//! Platform-independent Bluetooth LE device protocols ported from Artisan.
//!
//! This crate contains no Bluetooth stack. Each device is a synchronous codec:
//! the host (CoreBluetooth on iOS, bleak-like stacks elsewhere) performs discovery
//! and GATT I/O, and drives the device through [`BleDevice`]:
//!
//! 1. match advertisements against [`ServiceSpec`] tables ([`find_service`]),
//! 2. call [`BleDevice::bind_connection`] with the matched service and name,
//! 3. subscribe to the notify characteristics and perform the writes returned by
//!    [`BleDevice::on_connected`],
//! 4. feed every notification into [`BleDevice::feed`] and perform the returned
//!    [`Reading::Send`] writes in order,
//! 5. if [`BleDevice::heartbeat_interval`] is `Some`, call [`BleDevice::heartbeat`]
//!    at that interval and perform the returned writes,
//! 6. call [`BleDevice::on_disconnected`] on disconnect.
//!
//! Writes are split into MTU-safe chunks by the device itself (see [`chunked_writes`]).

#![forbid(unsafe_code)]

use std::time::Duration;

pub use uuid::{uuid, Uuid};

pub mod acaia;
pub mod bluedot;
pub mod colortrack;
pub mod ikawa;
pub mod kaleido;
pub mod lebrew;
pub mod mugma;
pub mod santoker_cube;
pub mod santoker_r;

/// A device name prefix used for discovery, with an optional required manufacturer data key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameSpec {
    pub prefix: &'static str,
    /// If set, the advertisement must carry this manufacturer data key for the match.
    pub manufacturer_key: Option<u16>,
}

/// Static GATT description of one device family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceSpec {
    /// Advertised service UUID, or `None` to match any service (e.g. BlueDOT).
    pub service: Option<Uuid>,
    /// Name prefixes accepted for this service. Empty means any name matches.
    pub names: &'static [NameSpec],
    /// Characteristics to subscribe to for notifications.
    pub notify: &'static [Uuid],
    /// Characteristics to write to. The first entry is the one used for writes.
    pub write: &'static [Uuid],
}

/// The parts of an advertisement used for matching.
#[derive(Debug, Clone, Copy)]
pub struct Advertisement<'a> {
    /// Advertised local name, or the device name if no local name is available.
    pub name: Option<&'a str>,
    pub service_uuids: &'a [Uuid],
    pub manufacturer_keys: &'a [u16],
}

impl ServiceSpec {
    /// Mirrors `BLE.description_match`/`name_match` in `ble_port.py`.
    pub fn matches(&self, ad: &Advertisement<'_>) -> bool {
        if self.names.is_empty() {
            return true;
        }
        self.names.iter().any(|n| {
            let key_ok = n
                .manufacturer_key
                .map_or(true, |k| ad.manufacturer_keys.contains(&k));
            let name_ok = ad.name.is_some_and(|name| name.starts_with(n.prefix));
            let by_service =
                ad.name.is_none() && self.service.is_some_and(|s| ad.service_uuids.contains(&s));
            (key_ok && name_ok) || by_service
        })
    }
}

/// Returns the first service spec (in table order) matching the advertisement.
pub fn find_service<'s>(
    services: &'s [ServiceSpec],
    ad: &Advertisement<'_>,
) -> Option<&'s ServiceSpec> {
    services.iter().find(|s| s.matches(ad))
}

/// A single GATT write the host must perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub characteristic: Uuid,
    pub data: Vec<u8>,
    pub with_response: bool,
}

/// Default BLE write chunk size used by `ble_port.py`.
pub const DEFAULT_WRITE_CHUNK: usize = 20;

/// Splits `data` into writes of at most `chunk` bytes, all without response.
pub fn chunked_writes(characteristic: Uuid, data: &[u8], chunk: usize) -> Vec<Write> {
    data.chunks(chunk.max(1))
        .map(|c| Write {
            characteristic,
            data: c.to_vec(),
            with_response: false,
        })
        .collect()
}

/// Something decoded from a notification, or a write the host must perform.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// Scale weight in grams. `stable` is false for transient readings.
    Weight { grams: f64, stable: bool },
    /// Battery level in percent.
    Battery(u8),
    /// The physical tare button was pressed.
    TareButton,
    /// Timer value in seconds.
    Timer { seconds: f64 },
    /// Bean temperature in degrees Celsius (already smoothed by the device where the source does).
    BeanTemperature(f64),
    /// Environment temperature in degrees Celsius.
    EnvironmentTemperature(f64),
    /// One raw ColorTrack sample, mapped to the range 0-100.
    ColorSample(f64),
    /// Lebrew RoastSee NEXT measurement set.
    Lebrew(lebrew::Snapshot),
    /// IKAWA machine status (fan, heater, state, humidity, ...). BT and ET are also sent as
    /// [`Reading::BeanTemperature`] and [`Reading::EnvironmentTemperature`].
    Ikawa(ikawa::Status),
    /// Santoker Cube value or roast milestone that has no dedicated variant.
    SantokerCube(santoker_cube::Event),
    /// A write the device needs performed (handshake, notification configuration).
    /// Must be performed in order relative to the other readings.
    Send(Write),
}

/// Actions signalled to a scale so it can give the user feedback (mirrors `scale.STATE_ACTION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateAction {
    Disconnected,
    Connected,
    Released,
    AssignedGreen,
    AssignedRoasted,
    ZoneEnter,
    ZoneExit,
    SwapEnter,
    SwapExit,
    TargetEnter,
    TargetExit,
    OkEnter,
    OkExit,
    CancelEnter,
    CancelExit,
    Interrupted,
    ComponentChanged,
    Tare,
}

/// A BLE device codec. All methods are synchronous and allocation-light; no I/O happens here.
pub trait BleDevice {
    /// Static GATT and name table used for discovery and for choosing characteristics.
    fn services(&self) -> &[ServiceSpec];

    /// Called once the host has matched and connected a service, before [`Self::on_connected`].
    /// `service` is `None` for devices that match on name only.
    fn bind_connection(&mut self, _service: Option<Uuid>, _device_name: Option<&str>) {}

    /// Called after notifications are subscribed. Returns the initial writes.
    fn on_connected(&mut self) -> Vec<Write>;

    /// Called on disconnect, so the device can drop per-connection state.
    fn on_disconnected(&mut self) {}

    /// Consumes one notification from `characteristic` and returns the decoded readings
    /// and writes, in order.
    fn feed(&mut self, characteristic: Uuid, data: &[u8]) -> Vec<Reading>;

    /// Interval at which [`Self::heartbeat`] must be called, or `None` if no heartbeat is needed.
    fn heartbeat_interval(&self) -> Option<Duration> {
        None
    }

    /// Returns the keep-alive writes. The caller schedules this at [`Self::heartbeat_interval`].
    fn heartbeat(&mut self) -> Vec<Write> {
        Vec::new()
    }
}

/// Python `float2float(f, n)` from `artisanlib.util`: round to `n` decimals; NaN becomes 0.
pub(crate) fn float2float(f: f64, n: u32) -> f64 {
    if f.is_nan() {
        return 0.0;
    }
    if n == 0 {
        return f.round_ties_even();
    }
    format!("{:.*}", n as usize, f)
        .parse::<f64>()
        .unwrap_or(0.0)
}

/// Python `round(x)` on floats (round half to even).
pub(crate) fn py_round(x: f64) -> f64 {
    x.round_ties_even()
}

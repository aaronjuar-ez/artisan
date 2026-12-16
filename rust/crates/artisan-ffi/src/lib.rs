//! UniFFI bindings of the Artisan core for the iOS app.
//!
//! This file is the **frozen API surface** shared with the Swift side
//! (`ios/ArtisanKit/Sources/ArtisanCore/Generated/artisan_ffi.swift` is
//! generated from it). Change names or shapes only together with the Swift code.
//!
//! Conventions:
//! - Temperatures crossing the boundary are in the unit given by
//!   [`AnalysisSettings::unit`] (for analysis results) or in the profile's own
//!   unit (for raw samples). Missing values are `f64::NAN`, never sentinel
//!   values like -1. Swift checks with `.isNaN`.
//! - Times are seconds. Series and event times are relative to CHARGE when
//!   CHARGE is set, otherwise relative to the first sample.
//! - Rates of rise are degrees per minute.
//!
//! Logic that belongs in the core crates (statistics, RoR, CSV, device
//! protocols) lives here in private modules until the core crates provide it;
//! see `ios/NOTES.md`.

use std::sync::{Arc, Mutex};

mod analysis;
mod csv;
mod profile;
mod protocols;
mod recorder;
mod simulator;

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------------------
// Errors

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ArtisanError {
    #[error("parse error: {message}")]
    Parse { message: String },
    #[error("unsupported format: {message}")]
    UnsupportedFormat { message: String },
    #[error("io error: {message}")]
    Io { message: String },
    #[error("invalid state: {message}")]
    InvalidState { message: String },
}

// ---------------------------------------------------------------------------
// Basic enums

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TempUnit {
    Celsius,
    Fahrenheit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum FileFormat {
    /// Artisan `.alog` (Python dict literal).
    Alog,
    /// Artisan JSON export.
    Json,
    /// Artisan CSV export (tab separated, as written by Artisan's "Export CSV").
    Csv,
}

/// The eight roast events stored in an Artisan profile's `timeindex`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum EventKind {
    Charge,
    DryEnd,
    FcStart,
    FcEnd,
    ScStart,
    ScEnd,
    Drop,
    Cool,
}

// ---------------------------------------------------------------------------
// Records

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ProfileSummary {
    pub title: String,
    /// ISO 8601 date-time of the roast if known (from `roastisodate`/`roasttime`), else "".
    pub roast_date: String,
    pub unit: TempUnit,
    /// CHARGE to DROP if both set, else the recorded duration.
    pub duration_s: f64,
    pub sample_count: u32,
    pub beans: String,
    /// Green weight in grams, NaN if unknown.
    pub weight_in_g: f64,
    /// Roasted weight in grams, NaN if unknown.
    pub weight_out_g: f64,
    /// BT at DROP in the profile's unit, NaN if unknown.
    pub drop_bt: f64,
    pub roaster: String,
}

/// User settings that influence analysis. Mirrors the Swift `SettingsStore`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AnalysisSettings {
    /// Unit for all temperatures in the analysis result.
    pub unit: TempUnit,
    /// Moving-average window (samples) applied to ET/BT before display; 1 = off.
    pub smoothing_window: u32,
    /// Window in seconds over which RoR is computed (Artisan default: 15 s).
    pub ror_window_s: f64,
    /// Extra moving-average window (samples) applied to the RoR curves; 1 = off.
    pub ror_smoothing_window: u32,
}

/// Chart-ready, equally long arrays. Missing values are NaN.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RoastSeries {
    /// Seconds relative to CHARGE (negative before CHARGE) or to the first sample.
    pub time_s: Vec<f64>,
    pub et: Vec<f64>,
    pub bt: Vec<f64>,
    /// Degrees per minute.
    pub ror_et: Vec<f64>,
    pub ror_bt: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RoastEventMark {
    pub kind: EventKind,
    /// Uppercase short label, e.g. "FC START".
    pub label: String,
    /// Same time base as [`RoastSeries::time_s`].
    pub time_s: f64,
    pub et: f64,
    pub bt: f64,
    /// Index into the series arrays.
    pub index: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Phase {
    /// "Drying", "Maillard" or "Development".
    pub name: String,
    pub start_s: f64,
    pub end_s: f64,
    pub duration_s: f64,
    /// Share of total roast time (CHARGE to DROP), 0..100.
    pub percent: f64,
    /// BT change over the phase.
    pub temp_rise: f64,
    /// Mean BT RoR over the phase.
    pub mean_ror: f64,
}

/// Computed statistics. Missing values are NaN.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RoastStatistics {
    pub total_time_s: f64,
    pub charge_bt: f64,
    pub charge_et: f64,
    pub turning_point_time_s: f64,
    pub turning_point_bt: f64,
    pub dry_end_time_s: f64,
    pub fc_start_time_s: f64,
    pub drop_time_s: f64,
    pub drop_bt: f64,
    pub drop_et: f64,
    /// Development time ratio: development time / total time * 100.
    pub dtr_percent: f64,
    /// Mean BT RoR from TP (or CHARGE) to DROP.
    pub mean_ror_bt: f64,
    /// Area under the BT curve above the AUC base (Artisan default 100 °C / 212 °F),
    /// in degree-minutes, from CHARGE (or TP) to DROP.
    pub auc: f64,
    /// (in - out) / in * 100.
    pub weight_loss_percent: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RoastAnalysis {
    pub series: RoastSeries,
    pub events: Vec<RoastEventMark>,
    /// Empty unless at least CHARGE and DROP are set; Drying needs DRY END,
    /// Maillard needs DRY END and FC START.
    pub phases: Vec<Phase>,
    pub statistics: RoastStatistics,
    /// Unit of every temperature in this struct (= settings.unit).
    pub unit: TempUnit,
}

/// Large numbers for the live readout strip. Missing values are NaN.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LiveReadout {
    /// Seconds since CHARGE if charged, else since the first sample.
    pub elapsed_s: f64,
    pub et: f64,
    pub bt: f64,
    pub ror_et: f64,
    pub ror_bt: f64,
    pub charged: bool,
    pub dropped: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DeviceSample {
    /// Seconds since the device started.
    pub time_s: f64,
    pub et: f64,
    pub bt: f64,
}

// ---------------------------------------------------------------------------
// Free functions

/// Version of the Rust core, e.g. "0.1.0".
#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Picks a format from the file name's extension, falling back to sniffing the content.
#[uniffi::export]
pub fn detect_format(file_name: String, data: Vec<u8>) -> Option<FileFormat> {
    profile::detect_format(&file_name, &data)
}

#[uniffi::export]
pub fn convert_temperature(value: f64, from: TempUnit, to: TempUnit) -> f64 {
    match (from, to) {
        (TempUnit::Celsius, TempUnit::Fahrenheit) => value * 9.0 / 5.0 + 32.0,
        (TempUnit::Fahrenheit, TempUnit::Celsius) => (value - 32.0) * 5.0 / 9.0,
        _ => value,
    }
}

/// "m:ss", with a leading "-" for negative times; "--:--" for NaN.
#[uniffi::export]
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() {
        return "--:--".to_string();
    }
    let neg = seconds < 0.0;
    let total = seconds.abs().round() as u64;
    format!("{}{}:{:02}", if neg { "-" } else { "" }, total / 60, total % 60)
}

/// Uppercase label used in the chart and lists, e.g. "FC START".
#[uniffi::export]
pub fn event_label(kind: EventKind) -> String {
    profile::to_core_event(kind).label().to_string()
}

#[uniffi::export]
pub fn default_analysis_settings() -> AnalysisSettings {
    AnalysisSettings {
        unit: TempUnit::Celsius,
        smoothing_window: 3,
        ror_window_s: 15.0,
        ror_smoothing_window: 3,
    }
}

// ---------------------------------------------------------------------------
// Profiles

/// A loaded roast profile. Thread-safe; all methods take `&self`.
#[derive(uniffi::Object)]
pub struct RoastProfile {
    pub(crate) inner: Mutex<artisan_profile::Profile>,
}

#[uniffi::export]
impl RoastProfile {
    /// Parses bytes in the given format.
    #[uniffi::constructor]
    pub fn from_bytes(data: Vec<u8>, format: FileFormat) -> Result<Arc<Self>, ArtisanError> {
        profile::from_bytes(&data, format).map(Self::wrap)
    }

    /// Reads a file, detecting the format by extension/content.
    #[uniffi::constructor]
    pub fn from_file(path: String) -> Result<Arc<Self>, ArtisanError> {
        let data = std::fs::read(&path).map_err(|e| ArtisanError::Io { message: e.to_string() })?;
        let format = profile::detect_format(&path, &data).ok_or_else(|| ArtisanError::UnsupportedFormat {
            message: path.clone(),
        })?;
        Self::from_bytes(data, format)
    }

    pub fn summary(&self) -> ProfileSummary {
        profile::summary(&self.inner.lock().unwrap())
    }

    pub fn analyze(&self, settings: AnalysisSettings) -> RoastAnalysis {
        analysis::analyze(&self.inner.lock().unwrap(), &settings)
    }

    pub fn title(&self) -> String {
        self.inner.lock().unwrap().title().to_string()
    }

    pub fn set_title(&self, title: String) {
        self.inner.lock().unwrap().set("title", artisan_pyliteral::Value::Str(title));
    }

    /// Serializes in the given format (`.alog` text, JSON, or CSV).
    pub fn export(&self, format: FileFormat) -> Result<Vec<u8>, ArtisanError> {
        profile::export(&self.inner.lock().unwrap(), format)
    }
}

impl RoastProfile {
    pub(crate) fn wrap(p: artisan_profile::Profile) -> Arc<Self> {
        Arc::new(RoastProfile { inner: Mutex::new(p) })
    }
}

// ---------------------------------------------------------------------------
// Live recording

/// Collects live samples and events and produces a profile at the end.
#[derive(uniffi::Object)]
pub struct RoastRecorder {
    pub(crate) inner: Mutex<recorder::Recorder>,
}

#[uniffi::export]
impl RoastRecorder {
    /// `unit` is the unit of the samples that will be pushed.
    #[uniffi::constructor]
    pub fn new(title: String, unit: TempUnit) -> Arc<Self> {
        Arc::new(RoastRecorder { inner: Mutex::new(recorder::Recorder::new(title, unit)) })
    }

    /// Appends a sample (time in seconds since recording start, temperatures in
    /// the recorder's unit; NaN allowed) and returns the updated readout.
    pub fn push_sample(&self, time_s: f64, et: f64, bt: f64, settings: AnalysisSettings) -> LiveReadout {
        let mut r = self.inner.lock().unwrap();
        r.push(time_s, et, bt, &settings);
        r.readout(&settings)
    }

    /// Nominal sampling interval in seconds (default 1). The live engine sizes its
    /// RoR windows from it; set it before the first sample.
    pub fn set_sample_interval(&self, seconds: f64) {
        self.inner.lock().unwrap().set_interval(seconds)
    }

    /// Marks an event at the latest sample. Returns `None` if there is no sample
    /// yet or the event order is invalid (e.g. DROP before CHARGE).
    pub fn mark_event(&self, kind: EventKind) -> Option<RoastEventMark> {
        self.inner.lock().unwrap().mark(kind)
    }

    /// Removes a previously marked event.
    pub fn clear_event(&self, kind: EventKind) {
        self.inner.lock().unwrap().clear(kind)
    }

    pub fn readout(&self, settings: AnalysisSettings) -> LiveReadout {
        self.inner.lock().unwrap().readout(&settings)
    }

    pub fn analysis(&self, settings: AnalysisSettings) -> RoastAnalysis {
        let r = self.inner.lock().unwrap();
        analysis::analyze(&r.to_profile(), &settings)
    }

    pub fn sample_count(&self) -> u32 {
        self.inner.lock().unwrap().len() as u32
    }

    /// Builds a profile from everything recorded so far (does not reset).
    pub fn to_profile(&self) -> Arc<RoastProfile> {
        RoastProfile::wrap(self.inner.lock().unwrap().to_profile())
    }

    pub fn reset(&self) {
        self.inner.lock().unwrap().reset()
    }
}

// ---------------------------------------------------------------------------
// Simulator device

/// Deterministic roast simulator: produces a plausible ET/BT curve over ~12 min.
#[derive(uniffi::Object)]
pub struct SimulatorDevice {
    pub(crate) inner: Mutex<simulator::Simulator>,
}

#[uniffi::export]
impl SimulatorDevice {
    /// `unit` of the produced temperatures; `seed` adds reproducible noise.
    #[uniffi::constructor]
    pub fn new(unit: TempUnit, seed: u64) -> Arc<Self> {
        Arc::new(SimulatorDevice { inner: Mutex::new(simulator::Simulator::new(unit, seed)) })
    }

    /// Sample at the given time since start (seconds).
    pub fn sample(&self, time_s: f64) -> DeviceSample {
        self.inner.lock().unwrap().sample(time_s)
    }

    /// Simulated time (s) at which the simulator's own charge happens, for demos.
    pub fn charge_time_s(&self) -> f64 {
        self.inner.lock().unwrap().charge_time_s()
    }
}

// ---------------------------------------------------------------------------
// Bluetooth LE devices (codecs from artisan-ble; CoreBluetooth lives in Swift)
//
// UUIDs cross the boundary as uppercase, hyphenated 128-bit strings
// ("49535343-FE7D-4AE5-8FA9-9FAFD205E455"). 16- and 32-bit short forms passed in
// from Swift are expanded with the Bluetooth base UUID.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum DeviceProtocolKind {
    /// Acaia scales (all variants, legacy, modern and relay protocols).
    AcaiaScale,
    /// Thermoworks BlueDOT thermometer.
    BlueDot,
    /// ColorTrack bean colour meter.
    ColorTrack,
    /// Santoker R roaster.
    SantokerR,
    /// Lebrew RoastSee NEXT colour meter.
    Lebrew,
}

/// One GATT service a device can be reached through.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct BleServiceSpec {
    /// Advertised service UUID, `None` if the device matches by name only (BlueDOT).
    pub service_uuid: Option<String>,
    /// Advertised name prefixes (case-sensitive, as in Artisan).
    pub name_prefixes: Vec<String>,
    /// Characteristics to subscribe to.
    pub notify_characteristics: Vec<String>,
    /// Characteristics the codec may write to (writes name their characteristic).
    pub write_characteristics: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct DeviceDescriptor {
    pub kind: DeviceProtocolKind,
    /// Display name, e.g. "Acaia scale".
    pub name: String,
    pub services: Vec<BleServiceSpec>,
    /// Produces bean and/or environment temperatures usable for logging.
    pub provides_temperature: bool,
    pub provides_weight: bool,
}

/// Result of matching an advertisement: the device kind and the service to use.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct BleMatch {
    pub kind: DeviceProtocolKind,
    pub service: BleServiceSpec,
}

/// A GATT write the host must perform, in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct BleWrite {
    pub characteristic: String,
    pub data: Vec<u8>,
    pub with_response: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum DeviceReading {
    /// Bean temperature (BT) in °C.
    BeanTemperature { celsius: f64 },
    /// Environment temperature (ET) in °C.
    EnvironmentTemperature { celsius: f64 },
    Weight { grams: f64, stable: bool },
    Battery { percent: u8 },
    Timer { seconds: f64 },
    /// Bean colour, 0-100 (ColorTrack) or Agtron (Lebrew).
    Color { value: f64 },
    TareButton,
    /// A write the host must perform before handling later readings.
    Send { write: BleWrite },
}

#[uniffi::export]
pub fn supported_devices() -> Vec<DeviceDescriptor> {
    protocols::supported_devices()
}

/// Matches an advertisement (local name or device name, advertised service UUIDs,
/// manufacturer data keys) against all supported devices, in table order.
#[uniffi::export]
pub fn match_ble_device(
    advertised_name: Option<String>,
    service_uuids: Vec<String>,
    manufacturer_keys: Vec<u16>,
) -> Option<BleMatch> {
    protocols::match_ble_device(advertised_name.as_deref(), &service_uuids, &manufacturer_keys)
}

/// Stateful codec for one connected device. Drive it as documented in artisan-ble:
/// `bind_connection` after matching, subscribe to the notify characteristics, perform
/// the writes from `on_connected`, then `feed` every notification (performing `Send`
/// readings in order) and call `heartbeat` every `heartbeat_interval_s` seconds.
#[derive(uniffi::Object)]
pub struct DeviceProtocol {
    pub(crate) inner: Mutex<protocols::Codec>,
}

#[uniffi::export]
impl DeviceProtocol {
    #[uniffi::constructor]
    pub fn new(kind: DeviceProtocolKind) -> Arc<Self> {
        Arc::new(DeviceProtocol { inner: Mutex::new(protocols::Codec::new(kind)) })
    }

    pub fn kind(&self) -> DeviceProtocolKind {
        self.inner.lock().unwrap().kind
    }

    /// Call once connected, before `on_connected`. `service_uuid` is the matched
    /// service (`None` for name-only matches), `device_name` the advertised name.
    pub fn bind_connection(&self, service_uuid: Option<String>, device_name: Option<String>) {
        self.inner.lock().unwrap().bind_connection(service_uuid.as_deref(), device_name.as_deref())
    }

    /// Initial writes, after notifications are subscribed. Call it even for name-only matches.
    pub fn on_connected(&self) -> Vec<BleWrite> {
        self.inner.lock().unwrap().on_connected()
    }

    pub fn on_disconnected(&self) {
        self.inner.lock().unwrap().on_disconnected()
    }

    /// Decodes one notification from `characteristic`.
    pub fn feed(&self, characteristic: String, data: Vec<u8>) -> Vec<DeviceReading> {
        self.inner.lock().unwrap().feed(&characteristic, &data)
    }

    /// Seconds between `heartbeat` calls, 0 if none is needed.
    pub fn heartbeat_interval_s(&self) -> f64 {
        self.inner.lock().unwrap().heartbeat_interval_s()
    }

    pub fn heartbeat(&self) -> Vec<BleWrite> {
        self.inner.lock().unwrap().heartbeat()
    }
}

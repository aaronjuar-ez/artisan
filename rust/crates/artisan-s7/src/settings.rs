//! S7 configuration, mirroring the attributes set up from artisan's S7 device settings.

use crate::codec::{Divider, TempUnit};

/// Number of S7 input channels (two per device mode, six modes).
pub const CHANNELS: usize = 12;

/// S7 memory areas, in the order artisan's `s7port.areas` list uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S7Area {
    /// Process inputs (0x81).
    Pe,
    /// Process outputs (0x82).
    Pa,
    /// Markers (0x83).
    Mk,
    /// Counters (0x1C).
    Ct,
    /// Timers (0x1D).
    Tm,
    /// Data blocks (0x84).
    Db,
}

impl S7Area {
    /// All areas in artisan's index order (index 0 = `Pe`, index 5 = `Db`).
    pub const ALL: [S7Area; 6] = [S7Area::Pe, S7Area::Pa, S7Area::Mk, S7Area::Ct, S7Area::Tm, S7Area::Db];

    /// Area by artisan's 0-based index, `None` when out of range.
    pub fn from_index(index: usize) -> Option<S7Area> {
        Self::ALL.get(index).copied()
    }

    /// The S7comm area code placed in the request item.
    pub fn code(self) -> u8 {
        match self {
            S7Area::Pe => 0x81,
            S7Area::Pa => 0x82,
            S7Area::Mk => 0x83,
            S7Area::Ct => 0x1C,
            S7Area::Tm => 0x1D,
            S7Area::Db => 0x84,
        }
    }
}

/// How a channel's raw register(s) are interpreted (artisan `type`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValueType {
    /// Signed 16-bit integer (type 0).
    #[default]
    Int,
    /// 32-bit IEEE float (type 1).
    Float,
    /// 32-bit float displayed without decimals (type 2).
    IntFloat,
    /// Single bit `n` of the register byte (types 3..=10 select bits 0..=7).
    Bit(u8),
}

impl ValueType {
    /// Maps artisan's type code; `None` for codes outside 0..=10.
    pub fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(ValueType::Int),
            1 => Some(ValueType::Float),
            2 => Some(ValueType::IntFloat),
            3..=10 => Some(ValueType::Bit((code - 3) as u8)),
            _ => None,
        }
    }
}

/// Configuration of one input channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelSettings {
    /// Artisan area selector: 0 = channel disabled, 1..=6 = `S7Area` index + 1.
    pub area: u8,
    /// Data block number (used for `S7Area::Db`).
    pub db_nr: u16,
    /// Start register (byte address).
    pub start: u32,
    pub value_type: ValueType,
    pub divider: Divider,
    pub unit: TempUnit,
}

impl ChannelSettings {
    /// The `S7Area` this channel reads from, `None` when disabled or the selector is out of range.
    pub fn area(&self) -> Option<S7Area> {
        if self.area == 0 {
            return None;
        }
        S7Area::from_index(usize::from(self.area) - 1)
    }
}

/// External PID and setpoint registers (artisan `PID_*` / `SV*` attributes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PidSettings {
    /// Artisan area selector like `ChannelSettings::area`; 0 disables PID writes.
    pub area: u8,
    pub db_nr: u16,
    pub sv_register: u32,
    pub p_register: u32,
    pub i_register: u32,
    pub d_register: u32,
    pub on_action: String,
    pub off_action: String,
    /// 0: x1, 1: x10, 2: x100 scaling for P/I/D.
    pub pid_multiplier: u8,
    /// 1: SV is written as float, otherwise as integer.
    pub sv_type: u8,
    /// 0: x1, 1: x10, 2: x100 scaling for SV.
    pub sv_multiplier: u8,
}

/// Full S7 device configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct S7Settings {
    pub host: String,
    pub port: u16,
    pub rack: u8,
    pub slot: u8,
    pub channels: [ChannelSettings; CHANNELS],
    /// Batch register reads through the optimizer cache.
    pub optimizer: bool,
    /// Fetch one sequence per area from min to max register, ignoring gaps.
    pub fetch_max_blocks: bool,
    /// With the optimizer on, return None instead of issuing individual reads on a cache miss.
    pub fail_on_cache_miss: bool,
    /// Additional read attempts after a failed read.
    pub read_retries: u32,
    pub pid: PidSettings,
}

/// Host used when none is configured (artisan `default_host`).
pub const DEFAULT_HOST: &str = "127.0.0.1";

impl Default for S7Settings {
    fn default() -> Self {
        S7Settings {
            host: DEFAULT_HOST.to_string(),
            port: 102,
            rack: 0,
            slot: 0,
            channels: [ChannelSettings { db_nr: 1, ..ChannelSettings::default() }; CHANNELS],
            optimizer: true,
            fetch_max_blocks: false,
            fail_on_cache_miss: true,
            read_retries: 1,
            pid: PidSettings::default(),
        }
    }
}

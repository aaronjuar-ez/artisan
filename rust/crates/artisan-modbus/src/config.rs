//! Configuration types mirroring the settings of Artisan's `modbusport`.
//!
//! Integer codes used by Artisan's settings file (comm type, divider, function
//! code, mode) are mapped to enums here, with `from_code` constructors that
//! reject unknown values.

use std::time::Duration;

/// Number of input channels (Python `modbusport.channels`).
pub const CHANNELS: usize = 12;

/// Maximum number of registers per read request (Python `maxCount`, MODBUS spec).
pub const MAX_REGISTERS_PER_REQUEST: u32 = 125;

/// Maximum length of a register segment fetched at once when `fetch_max_blocks` is set
/// (Python `MAX_REGISTER_SEGMENT`).
pub const MAX_REGISTER_SEGMENT: u32 = 100;

/// Communication type (Python `modbusport.type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommType {
    /// Python type 0.
    SerialRtu,
    /// Python type 1. Not supported by the tokio-modbus backend.
    SerialAscii,
    /// Python type 2. Not supported (pymodbus dropped it too).
    SerialBinary,
    /// Python type 3.
    Tcp,
    /// Python type 4. Not supported by the tokio-modbus backend.
    Udp,
}

impl CommType {
    /// Maps Artisan's integer code (0..=4) to a communication type.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::SerialRtu),
            1 => Some(Self::SerialAscii),
            2 => Some(Self::SerialBinary),
            3 => Some(Self::Tcp),
            4 => Some(Self::Udp),
            _ => None,
        }
    }

    /// Artisan's integer code for this communication type.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::SerialRtu => 0,
            Self::SerialAscii => 1,
            Self::SerialBinary => 2,
            Self::Tcp => 3,
            Self::Udp => 4,
        }
    }

    /// True for the serial variants (Python `type < 3`).
    #[must_use]
    pub fn is_serial(self) -> bool {
        matches!(
            self,
            Self::SerialRtu | Self::SerialAscii | Self::SerialBinary
        )
    }
}

/// Serial parity (Python `parity`, one of 'O', 'E', 'N').
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Parity {
    Odd,
    Even,
    #[default]
    None,
}

impl Parity {
    /// Parses Artisan's one-letter parity code.
    #[must_use]
    pub fn from_char(c: char) -> Option<Self> {
        match c {
            'O' => Some(Self::Odd),
            'E' => Some(Self::Even),
            'N' => Some(Self::None),
            _ => None,
        }
    }

    /// Artisan's one-letter parity code.
    #[must_use]
    pub fn as_char(self) -> char {
        match self {
            Self::Odd => 'O',
            Self::Even => 'E',
            Self::None => 'N',
        }
    }
}

/// MODBUS function used to read an input channel (Python `inputCodes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadFunction {
    /// Function 1 (Read Coils).
    Coils,
    /// Function 2 (Read Discrete Inputs).
    DiscreteInputs,
    /// Function 3 (Read Holding Registers). Artisan's default.
    HoldingRegisters,
    /// Function 4 (Read Input Registers).
    InputRegisters,
}

impl ReadFunction {
    /// Maps Artisan's function code (1..=4).
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Coils),
            2 => Some(Self::DiscreteInputs),
            3 => Some(Self::HoldingRegisters),
            4 => Some(Self::InputRegisters),
            _ => None,
        }
    }

    /// The MODBUS function code.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Coils => 1,
            Self::DiscreteInputs => 2,
            Self::HoldingRegisters => 3,
            Self::InputRegisters => 4,
        }
    }

    /// Functions 1 and 2 address bits, not registers. They are never optimized.
    #[must_use]
    pub fn is_bit(self) -> bool {
        matches!(self, Self::Coils | Self::DiscreteInputs)
    }
}

/// Divider applied to the decoded value (Python `inputDivs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Divider {
    #[default]
    NoDivider,
    /// Python 1: value / 10.
    Tenth,
    /// Python 2: value / 100.
    Hundredth,
}

impl Divider {
    /// Maps Artisan's divider code (0..=2).
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::NoDivider),
            1 => Some(Self::Tenth),
            2 => Some(Self::Hundredth),
            _ => None,
        }
    }

    /// The divisor (1, 10 or 100).
    #[must_use]
    pub fn divisor(self) -> f64 {
        match self {
            Self::NoDivider => 1.0,
            Self::Tenth => 10.0,
            Self::Hundredth => 100.0,
        }
    }
}

/// Temperature scale a channel delivers (Python `inputModes`: 'C', 'F' or '').
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ChannelMode {
    /// Python '': no scale conversion.
    Unset,
    /// Python 'C'. Default.
    #[default]
    Celsius,
    /// Python 'F'.
    Fahrenheit,
}

impl ChannelMode {
    /// Parses Artisan's mode string ('C', 'F' or empty).
    #[must_use]
    pub fn from_str_code(s: &str) -> Option<Self> {
        match s {
            "" => Some(Self::Unset),
            "C" => Some(Self::Celsius),
            "F" => Some(Self::Fahrenheit),
            _ => None,
        }
    }
}

/// Temperature scale the application displays (Python `qmc.mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DisplayScale {
    #[default]
    Celsius,
    Fahrenheit,
}

/// Order of the two 16-bit registers that make up a 32-bit value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WordOrder {
    /// First register holds the most significant word.
    Big,
    /// First register holds the least significant word. Artisan's default
    /// (Python `wordorderLittle = True`).
    #[default]
    Little,
}

/// Byte order within each 16-bit register.
///
/// Artisan's Python code has no byte-order setting; it always uses big-endian
/// bytes within a register (the MODBUS norm). `Big` is therefore the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ByteOrder {
    #[default]
    Big,
    /// Bytes of each register are swapped.
    Little,
}

/// Word and byte order used to assemble multi-register values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Order {
    pub word: WordOrder,
    pub byte: ByteOrder,
}

/// How the raw register data of a channel is interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataFormat {
    /// 16-bit unsigned integer (one register).
    UInt16,
    /// 16-bit signed integer (one register).
    Int16,
    /// 32-bit unsigned integer (two registers).
    UInt32,
    /// 32-bit signed integer (two registers).
    Int32,
    /// IEEE 754 single precision float (two registers).
    Float32,
    /// 4-digit BCD packed into one register.
    Bcd16,
    /// 8-digit BCD packed into two registers.
    Bcd32,
}

impl DataFormat {
    /// Number of registers that the format occupies.
    #[must_use]
    pub fn register_count(self) -> u16 {
        match self {
            Self::UInt16 | Self::Int16 | Self::Bcd16 => 1,
            Self::UInt32 | Self::Int32 | Self::Float32 | Self::Bcd32 => 2,
        }
    }
}

/// Configuration of one input channel (one entry of Python's `input*` lists).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Channel {
    /// MODBUS slave id (Python `inputDeviceIds`). 0 disables the channel.
    pub slave: u8,
    /// Zero-based register address (Python `inputRegisters`).
    pub register: u16,
    /// Read function (Python `inputCodes`).
    pub function: ReadFunction,
    /// Decode as 32-bit IEEE float (Python `inputFloats`).
    pub float32: bool,
    /// Decode as 32-bit integer (Python `inputFloatsAsInt`).
    pub int32: bool,
    /// Decode as 8-digit BCD (Python `inputBCDs`).
    pub bcd32: bool,
    /// Decode as 4-digit BCD (Python `inputBCDsAsInt`).
    pub bcd16: bool,
    /// Interpret integers as signed (Python `inputSigned`).
    pub signed: bool,
    /// Divider (Python `inputDivs`).
    pub divider: Divider,
    /// Temperature scale of the input (Python `inputModes`).
    pub mode: ChannelMode,
}

impl Default for Channel {
    /// A disabled channel with Artisan's defaults.
    fn default() -> Self {
        Self {
            slave: 0,
            register: 0,
            function: ReadFunction::HoldingRegisters,
            float32: false,
            int32: false,
            bcd32: false,
            bcd16: false,
            signed: false,
            divider: Divider::NoDivider,
            mode: ChannelMode::Celsius,
        }
    }
}

impl Channel {
    /// The data format, resolving the flags with the same precedence as Artisan's
    /// `comm.py`: float, then 32-bit int, then 8-digit BCD, then 4-digit BCD, then 16-bit.
    #[must_use]
    pub fn data_format(&self) -> DataFormat {
        if self.float32 {
            DataFormat::Float32
        } else if self.int32 {
            if self.signed {
                DataFormat::Int32
            } else {
                DataFormat::UInt32
            }
        } else if self.bcd32 {
            DataFormat::Bcd32
        } else if self.bcd16 {
            DataFormat::Bcd16
        } else if self.signed {
            DataFormat::Int16
        } else {
            DataFormat::UInt16
        }
    }
}

/// Multiplier applied to set-point and PID values (Python `SVmultiplier`, `PIDmultiplier`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Multiplier {
    #[default]
    X1,
    X10,
    X100,
}

impl Multiplier {
    /// Maps Artisan's code (0 = none, 1 = 10x, 2 = 100x).
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::X1),
            1 => Some(Self::X10),
            2 => Some(Self::X100),
            _ => None,
        }
    }

    /// The numeric factor.
    #[must_use]
    pub fn factor(self) -> f64 {
        match self {
            Self::X1 => 1.0,
            Self::X10 => 10.0,
            Self::X100 => 100.0,
        }
    }
}

/// How the PID set-point is written (Python `SVwriteFloat` / `SVwriteLong`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SvWrite {
    /// Python: neither flag set. Write one 16-bit register.
    #[default]
    Single,
    /// Python `SVwriteLong`: write a 32-bit integer (two registers).
    Long,
    /// Python `SVwriteFloat` (takes precedence over `Long`): write a 32-bit float.
    Float,
}

/// PID control settings (Python `PID_*` attributes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PidSettings {
    pub device_id: u8,
    pub sv_register: u16,
    pub p_register: u16,
    pub i_register: u16,
    pub d_register: u16,
    pub sv_multiplier: Multiplier,
    pub pid_multiplier: Multiplier,
    pub sv_write: SvWrite,
}

/// Serial (RTU/ASCII) connection settings.
#[derive(Debug, Clone, PartialEq)]
pub struct SerialSettings {
    /// Serial port name (Python `comport`).
    pub port: String,
    /// Baud rate.
    pub baudrate: u32,
    /// Data bits, 5..=8.
    pub bytesize: u8,
    pub parity: Parity,
    /// Stop bits, 1 or 2.
    pub stopbits: u8,
    /// Nominal timeout (Python `timeout`). Bounded by half the sampling interval.
    pub timeout: Duration,
    /// Extra transport-level attempts for a read that got no response
    /// (Python `serial_readRetries`, pymodbus-level).
    pub retries: u32,
    /// Pause after connecting (Python `modbus_serial_connect_delay`).
    pub connect_delay: Duration,
}

impl Default for SerialSettings {
    fn default() -> Self {
        Self {
            port: "COM5".to_owned(),
            baudrate: 115_200,
            bytesize: 8,
            parity: Parity::None,
            stopbits: 1,
            timeout: Duration::from_millis(400),
            retries: 1,
            connect_delay: Duration::from_millis(500),
        }
    }
}

/// TCP connection settings (Python `host`, `port`, `IP_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcpSettings {
    pub host: String,
    pub port: u16,
    /// Nominal timeout (Python `IP_timeout`). Bounded by half the sampling interval.
    pub timeout: Duration,
    /// Extra transport-level attempts (Python `IP_retries`).
    pub retries: u32,
    /// Pause after connecting (Python hard-coded 0.3 s).
    pub connect_delay: Duration,
}

impl Default for TcpSettings {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_owned(),
            port: 502,
            timeout: Duration::from_millis(300),
            retries: 1,
            connect_delay: Duration::from_millis(300),
        }
    }
}

/// Complete configuration of a [`crate::ModbusPort`].
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Communication type (Python `type`).
    pub comm: CommType,
    pub serial: SerialSettings,
    pub tcp: TcpSettings,
    /// The input channels (Python `inputDeviceIds`, `inputRegisters`, ...). Always [`CHANNELS`] long.
    pub channels: Vec<Channel>,
    /// Display scale (Python `qmc.mode`).
    pub display_scale: DisplayScale,
    /// Sampling interval in milliseconds (Python `qmc.delay`). Only used to bound timeouts.
    pub sampling_interval_ms: u32,
    /// Word and byte order (Python `wordorderLittle`; `byte` is an extension).
    pub order: Order,
    /// Read all configured channels with block requests (Python `optimizer`).
    pub optimizer: bool,
    /// Merge gaps between registers into one block up to [`MAX_REGISTER_SEGMENT`] (Python `fetch_max_blocks`).
    pub fetch_max_blocks: bool,
    /// When the optimizer is on, do not send individual reads for cache misses (Python `fail_on_cache_miss`).
    pub fail_on_cache_miss: bool,
    /// Drop the connection after errors (Python `disconnect_on_error`).
    pub disconnect_on_error: bool,
    /// Link errors tolerated before a disconnect (Python `acceptable_errors`).
    pub acceptable_errors: u32,
    pub pid: PidSettings,
}

impl Default for Settings {
    /// Artisan's defaults: serial RTU, 12 disabled channels, little-endian words, optimizer on.
    fn default() -> Self {
        Self {
            comm: CommType::SerialRtu,
            serial: SerialSettings::default(),
            tcp: TcpSettings::default(),
            channels: vec![Channel::default(); CHANNELS],
            display_scale: DisplayScale::Celsius,
            sampling_interval_ms: 3000,
            order: Order::default(),
            optimizer: true,
            fetch_max_blocks: false,
            fail_on_cache_miss: true,
            disconnect_on_error: true,
            acceptable_errors: 3,
            pid: PidSettings::default(),
        }
    }
}

/// Timeout actually used for a connection (Python: `min(qmc.delay/2000, timeout)`).
///
/// The timeout never exceeds half the sampling interval. It is floored at 1 ms so that a
/// zero sampling interval does not produce an instantly expiring timeout.
#[must_use]
pub fn effective_timeout(configured: Duration, sampling_interval_ms: u32) -> Duration {
    // delay/2000 seconds == delay * 0.5 ms == delay * 500 microseconds
    let half_interval = Duration::from_micros(u64::from(sampling_interval_ms) * 500);
    configured.min(half_interval).max(Duration::from_millis(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_is_bounded_by_half_the_sampling_interval() {
        // Python: min(qmc.delay / 2000, timeout)
        assert_eq!(
            effective_timeout(Duration::from_millis(400), 2000),
            Duration::from_millis(400)
        );
        assert_eq!(
            effective_timeout(Duration::from_millis(400), 200),
            Duration::from_millis(100)
        );
        assert_eq!(
            effective_timeout(Duration::from_millis(300), 3000),
            Duration::from_millis(300)
        );
        assert_eq!(
            effective_timeout(Duration::from_millis(300), 1000),
            Duration::from_millis(300)
        );
        assert_eq!(
            effective_timeout(Duration::from_millis(300), 500),
            Duration::from_millis(250)
        );
        // a zero sampling interval would give a zero timeout; it is floored at 1 ms
        assert_eq!(
            effective_timeout(Duration::from_millis(300), 0),
            Duration::from_millis(1)
        );
    }

    #[test]
    fn comm_type_codes() {
        for code in 0..=4 {
            assert_eq!(CommType::from_code(code).unwrap().code(), code);
        }
        assert_eq!(CommType::from_code(5), None);
        assert!(CommType::SerialRtu.is_serial());
        assert!(!CommType::Tcp.is_serial());
        assert!(!CommType::Udp.is_serial());
    }

    #[test]
    fn parity_letters() {
        assert_eq!(Parity::from_char('O'), Some(Parity::Odd));
        assert_eq!(Parity::from_char('E'), Some(Parity::Even));
        assert_eq!(Parity::from_char('N'), Some(Parity::None));
        assert_eq!(Parity::from_char('X'), None);
        assert_eq!(Parity::Even.as_char(), 'E');
    }

    #[test]
    fn read_function_codes() {
        for code in 1..=4 {
            assert_eq!(ReadFunction::from_code(code).unwrap().code(), code);
        }
        assert_eq!(ReadFunction::from_code(0), None);
        assert_eq!(ReadFunction::from_code(5), None);
        assert!(ReadFunction::Coils.is_bit());
        assert!(ReadFunction::DiscreteInputs.is_bit());
        assert!(!ReadFunction::InputRegisters.is_bit());
    }

    #[test]
    fn divider_and_mode_codes() {
        assert_eq!(Divider::from_code(1).unwrap().divisor(), 10.0);
        assert_eq!(Divider::from_code(2).unwrap().divisor(), 100.0);
        assert_eq!(Divider::from_code(3), None);
        assert_eq!(ChannelMode::from_str_code(""), Some(ChannelMode::Unset));
        assert_eq!(ChannelMode::from_str_code("C"), Some(ChannelMode::Celsius));
        assert_eq!(
            ChannelMode::from_str_code("F"),
            Some(ChannelMode::Fahrenheit)
        );
        assert_eq!(ChannelMode::from_str_code("K"), None);
        assert_eq!(Multiplier::from_code(2).unwrap().factor(), 100.0);
    }

    #[test]
    fn data_format_precedence_matches_comm_py() {
        let base = Channel::default();
        assert_eq!(base.data_format(), DataFormat::UInt16);
        assert_eq!(
            Channel {
                signed: true,
                ..base
            }
            .data_format(),
            DataFormat::Int16
        );
        assert_eq!(
            Channel {
                int32: true,
                ..base
            }
            .data_format(),
            DataFormat::UInt32
        );
        assert_eq!(
            Channel {
                int32: true,
                signed: true,
                ..base
            }
            .data_format(),
            DataFormat::Int32
        );
        assert_eq!(
            Channel {
                bcd16: true,
                ..base
            }
            .data_format(),
            DataFormat::Bcd16
        );
        assert_eq!(
            Channel {
                bcd32: true,
                bcd16: true,
                ..base
            }
            .data_format(),
            DataFormat::Bcd32
        );
        // float beats everything else
        let all = Channel {
            float32: true,
            int32: true,
            bcd32: true,
            bcd16: true,
            ..base
        };
        assert_eq!(all.data_format(), DataFormat::Float32);
        assert_eq!(all.data_format().register_count(), 2);
        assert_eq!(DataFormat::Bcd16.register_count(), 1);
    }

    #[test]
    fn defaults_match_artisan() {
        let s = Settings::default();
        assert_eq!(s.comm, CommType::SerialRtu);
        assert_eq!(s.channels.len(), CHANNELS);
        assert_eq!(s.serial.baudrate, 115_200);
        assert_eq!(s.serial.timeout, Duration::from_millis(400));
        assert_eq!(s.tcp.host, "127.0.0.1");
        assert_eq!(s.tcp.port, 502);
        assert_eq!(s.tcp.timeout, Duration::from_millis(300));
        assert_eq!(s.order.word, WordOrder::Little);
        assert_eq!(s.order.byte, ByteOrder::Big);
        assert!(s.optimizer && s.fail_on_cache_miss && s.disconnect_on_error);
        assert!(!s.fetch_max_blocks);
        assert_eq!(s.channels[0].function, ReadFunction::HoldingRegisters);
        assert_eq!(s.channels[0].mode, ChannelMode::Celsius);
    }
}

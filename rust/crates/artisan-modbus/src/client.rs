//! Blocking MODBUS client, the Rust counterpart of Artisan's `modbusport` class.
//!
//! The connection is a `tokio-modbus` synchronous context, which owns its runtime and
//! applies a timeout to every request. Reads follow Artisan's optimizer: when it is on,
//! `read_inputs` first fetches the registers of all channels in block requests and
//! then decodes each channel from that cache.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::net::ToSocketAddrs;
use std::thread;

use tokio_modbus::client::sync::{self, Context, Reader, Writer};
use tokio_modbus::slave::SlaveContext;
use tokio_modbus::Slave;

use crate::blocks::{max_blocks, min_blocks};
use crate::config::{
    effective_timeout, Channel, CommType, DataFormat, ReadFunction, Settings, SvWrite,
    MAX_REGISTERS_PER_REQUEST, MAX_REGISTER_SEGMENT,
};
use crate::decode::{
    decimal_to_bcd, decode_bit, decode_registers, f32_to_registers, i32_to_registers,
    process_reading, round_to_integer, to_u16, u16_to_registers,
};
use crate::error::Error;
use crate::Result;

/// Block requests per (function, slave), in the order the channels introduced them.
type Sequences = Vec<((ReadFunction, u8), Vec<(u16, u16)>)>;

/// Result of a read request: register words, or bits for functions 1 and 2.
#[derive(Debug)]
enum Data {
    Words(Vec<u16>),
    Bits(Vec<bool>),
}

/// Blocking MODBUS port with Artisan's read optimizer and write commands.
///
/// Writes to slave 0 are no-ops, as in Artisan. Unlike Artisan's fire-and-forget
/// writes, every write waits for the device and returns its result.
pub struct ModbusPort {
    settings: Settings,
    link: Option<Context>,
    /// Link errors since the last successful read (Python `commError`).
    comm_error: u32,
    /// Register values fetched by the last optimizer pass, per (function, slave).
    readings_cache: HashMap<(ReadFunction, u8), HashMap<u16, u16>>,
    /// Block requests per (function, slave), recomputed on connect (Python `activeRegisterSequences`).
    sequences: Sequences,
}

impl fmt::Debug for ModbusPort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModbusPort")
            .field("comm", &self.settings.comm)
            .field("connected", &self.is_connected())
            .field("comm_error", &self.comm_error)
            .finish()
    }
}

/// Unwraps a `tokio-modbus` result: transport failures become link errors, device
/// exceptions become [`Error::Exception`].
fn settle<T>(result: tokio_modbus::Result<T>) -> Result<T> {
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(code)) => Err(Error::Exception(code)),
        Err(e) => Err(e.into()),
    }
}

fn check_len(actual: usize, expected: u16) -> Result<()> {
    if actual == usize::from(expected) {
        Ok(())
    } else {
        Err(Error::ShortResponse {
            expected: usize::from(expected),
            actual,
        })
    }
}

/// Computes the block requests for every (function, slave) pair from the enabled channels.
/// Float, 32-bit integer and 8-digit BCD channels also need the register after their first one.
fn compute_sequences(settings: &Settings) -> Sequences {
    let mut groups: Vec<((ReadFunction, u8), Vec<u16>)> = Vec::new();
    for channel in settings
        .channels
        .iter()
        .filter(|c| c.slave != 0 && !c.function.is_bit())
    {
        let key = (channel.function, channel.slave);
        let mut registers = vec![channel.register];
        if channel.data_format().register_count() == 2 {
            if let Some(next) = channel.register.checked_add(1) {
                registers.push(next);
            }
        }
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.extend(registers),
            None => groups.push((key, registers)),
        }
    }
    groups
        .into_iter()
        .map(|(key, registers)| {
            let blocks = if settings.fetch_max_blocks {
                max_blocks(&registers, MAX_REGISTER_SEGMENT)
            } else {
                min_blocks(&registers)
            };
            (key, blocks)
        })
        .collect()
}

#[cfg(feature = "rtu")]
fn data_bits(bytesize: u8) -> Result<tokio_serial::DataBits> {
    use tokio_serial::DataBits;
    match bytesize {
        5 => Ok(DataBits::Five),
        6 => Ok(DataBits::Six),
        7 => Ok(DataBits::Seven),
        8 => Ok(DataBits::Eight),
        _ => Err(Error::InvalidSettings("bytesize must be 5..=8")),
    }
}

#[cfg(feature = "rtu")]
fn stop_bits(stopbits: u8) -> Result<tokio_serial::StopBits> {
    use tokio_serial::StopBits;
    match stopbits {
        1 => Ok(StopBits::One),
        2 => Ok(StopBits::Two),
        _ => Err(Error::InvalidSettings("stopbits must be 1 or 2")),
    }
}

#[cfg(feature = "rtu")]
fn serial_parity(parity: crate::config::Parity) -> tokio_serial::Parity {
    use crate::config::Parity;
    match parity {
        Parity::Odd => tokio_serial::Parity::Odd,
        Parity::Even => tokio_serial::Parity::Even,
        Parity::None => tokio_serial::Parity::None,
    }
}

impl ModbusPort {
    /// Creates a disconnected port with the given settings.
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            link: None,
            comm_error: 0,
            readings_cache: HashMap::new(),
            sequences: Vec::new(),
        }
    }

    /// The current settings.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Replaces the settings. Disconnects, so the next call reconnects with the new settings.
    pub fn set_settings(&mut self, settings: Settings) {
        self.disconnect();
        self.settings = settings;
    }

    /// True while a link is open (Python `isConnected`).
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.link.is_some()
    }

    /// Link errors since the last successful read (Python `commError`).
    #[must_use]
    pub fn comm_error(&self) -> u32 {
        self.comm_error
    }

    /// Opens the link if it is not open, recomputes the block requests and waits for the
    /// configured connect delay (Python `connect`).
    pub fn connect(&mut self) -> Result<()> {
        if self.is_connected() {
            return Ok(());
        }
        self.comm_error = 0;
        let (link, delay) = match self.settings.comm {
            CommType::Tcp => (self.open_tcp()?, self.settings.tcp.connect_delay),
            CommType::SerialRtu => (self.open_rtu()?, self.settings.serial.connect_delay),
            CommType::SerialAscii => return Err(Error::Unsupported("serial ASCII")),
            CommType::SerialBinary => return Err(Error::Unsupported("serial binary")),
            CommType::Udp => return Err(Error::Unsupported("UDP")),
        };
        self.link = Some(link);
        self.readings_cache.clear();
        self.sequences = compute_sequences(&self.settings);
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        Ok(())
    }

    /// Closes the link and drops cached readings (Python `disconnect`).
    pub fn disconnect(&mut self) {
        self.link = None;
        self.readings_cache.clear();
    }

    fn open_tcp(&self) -> Result<Context> {
        let tcp = &self.settings.tcp;
        let addr = (tcp.host.as_str(), tcp.port)
            .to_socket_addrs()
            .map_err(Error::Connect)?
            .next()
            .ok_or_else(|| {
                Error::Connect(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no address for host {}", tcp.host),
                ))
            })?;
        let timeout = effective_timeout(tcp.timeout, self.settings.sampling_interval_ms);
        sync::tcp::connect_slave_with_timeout(addr, Slave::tcp_device(), Some(timeout))
            .map_err(Error::Connect)
    }

    #[cfg(feature = "rtu")]
    fn open_rtu(&self) -> Result<Context> {
        let serial = &self.settings.serial;
        let builder = tokio_serial::new(&serial.port, serial.baudrate)
            .data_bits(data_bits(serial.bytesize)?)
            .parity(serial_parity(serial.parity))
            .stop_bits(stop_bits(serial.stopbits)?)
            .flow_control(tokio_serial::FlowControl::None);
        let timeout = effective_timeout(serial.timeout, self.settings.sampling_interval_ms);
        sync::rtu::connect_slave_with_timeout(&builder, Slave::min_device(), Some(timeout))
            .map_err(Error::Connect)
    }

    #[cfg(not(feature = "rtu"))]
    fn open_rtu(&self) -> Result<Context> {
        Err(Error::Unsupported(
            "serial RTU (build with the `rtu` feature)",
        ))
    }

    /// Reads all enabled input channels. Returns one entry per channel: `None` where the
    /// channel is disabled, the read failed, or the device sent Artisan's "no reading" value.
    ///
    /// With the optimizer on, the registers are first fetched in block requests. Channels
    /// whose registers are missing from that cache are `None` unless `fail_on_cache_miss`
    /// is off.
    pub fn read_inputs(&mut self) -> Vec<Option<f64>> {
        let mut results = vec![None; self.settings.channels.len()];
        if self.settings.optimizer {
            if let Err(e) = self.read_active_registers() {
                self.handle_error(&e);
            }
        }
        let channels = self.settings.channels.clone();
        for (slot, channel) in results.iter_mut().zip(channels) {
            if channel.slave == 0 {
                continue;
            }
            let raw = match self.read_channel(&channel) {
                Ok(raw) => raw,
                Err(e) => {
                    self.handle_error(&e);
                    None
                }
            };
            *slot = process_reading(
                raw,
                channel.divider,
                channel.mode,
                self.settings.display_scale,
            );
        }
        results
    }

    /// Fetches the block requests into the readings cache (Python `read_active_registers_async`).
    /// Stops at the first failing block, as Artisan does.
    fn read_active_registers(&mut self) -> Result<()> {
        self.connect()?;
        self.readings_cache.clear();
        let sequences = self.sequences.clone();
        for ((function, slave), blocks) in sequences {
            for (start, end) in blocks {
                let count = u32::from(end) - u32::from(start) + 1;
                if count == 0 || count > MAX_REGISTERS_PER_REQUEST {
                    continue;
                }
                let words = match self.request(slave, start, count as u16, function)? {
                    Data::Words(words) => words,
                    Data::Bits(_) => continue, // unreachable: bit functions are never optimized
                };
                self.on_success();
                self.cache_readings(function, slave, start, &words);
            }
        }
        Ok(())
    }

    fn cache_readings(&mut self, function: ReadFunction, slave: u8, start: u16, words: &[u16]) {
        let entry = self.readings_cache.entry((function, slave)).or_default();
        for (i, word) in words.iter().enumerate() {
            if let Some(address) = start.checked_add(i as u16) {
                entry.insert(address, *word);
            }
        }
    }

    /// Cached words for `register..register+count`, if all of them are cached.
    fn cached(
        &self,
        function: ReadFunction,
        slave: u8,
        register: u16,
        count: u16,
    ) -> Option<Vec<u16>> {
        let map = self.readings_cache.get(&(function, slave))?;
        (0..count)
            .map(|i| map.get(&register.checked_add(i)?).copied())
            .collect()
    }

    /// Reads and decodes one channel without the divider or temperature scale.
    fn read_channel(&mut self, channel: &Channel) -> Result<Option<f64>> {
        let format = channel.data_format();
        if channel.function.is_bit() {
            // functions 1 and 2 carry one bit per address; only a plain 16-bit channel reads one
            if !matches!(format, DataFormat::UInt16 | DataFormat::Int16) {
                return Ok(None);
            }
        }
        let count = format.register_count();
        let Some(data) =
            self.read_registers(channel.slave, channel.register, count, channel.function)?
        else {
            return Ok(None);
        };
        self.on_success();
        Ok(match data {
            Data::Words(words) => decode_registers(format, &words, self.settings.order),
            Data::Bits(bits) => decode_bit(&bits),
        })
    }

    /// Returns cached words when the optimizer is on and the cache holds them. Otherwise it
    /// sends a request. `Ok(None)` means a cache miss that is not allowed to go to the device.
    fn read_registers(
        &mut self,
        slave: u8,
        register: u16,
        count: u16,
        function: ReadFunction,
    ) -> Result<Option<Data>> {
        if self.settings.optimizer && !function.is_bit() {
            if let Some(words) = self.cached(function, slave, register, count) {
                return Ok(Some(Data::Words(words)));
            }
            if self.settings.fail_on_cache_miss {
                return Ok(None);
            }
        }
        self.connect()?;
        self.request(slave, register, count, function).map(Some)
    }

    /// Transport-level attempts for a request (Python `IP_retries` / `serial_readRetries`).
    fn transport_retries(&self) -> u32 {
        match self.settings.comm {
            CommType::Tcp => self.settings.tcp.retries,
            comm if comm.is_serial() => self.settings.serial.retries,
            _ => 0,
        }
    }

    /// Sends a read request, retrying only on link errors.
    fn request(
        &mut self,
        slave: u8,
        register: u16,
        count: u16,
        function: ReadFunction,
    ) -> Result<Data> {
        let mut retries_left = self.transport_retries();
        loop {
            match self.request_once(slave, register, count, function) {
                Ok(data) => return Ok(data),
                Err(e) if e.is_link_error() && retries_left > 0 => retries_left -= 1,
                Err(e) => return Err(e),
            }
        }
    }

    fn request_once(
        &mut self,
        slave: u8,
        register: u16,
        count: u16,
        function: ReadFunction,
    ) -> Result<Data> {
        let link = self.link.as_mut().ok_or(Error::NotConnected)?;
        link.set_slave(Slave(slave));
        match function {
            ReadFunction::Coils => {
                let bits = settle(link.read_coils(register, count))?;
                check_len(bits.len(), count)?;
                Ok(Data::Bits(bits))
            }
            ReadFunction::DiscreteInputs => {
                let bits = settle(link.read_discrete_inputs(register, count))?;
                check_len(bits.len(), count)?;
                Ok(Data::Bits(bits))
            }
            ReadFunction::HoldingRegisters => {
                let words = settle(link.read_holding_registers(register, count))?;
                check_len(words.len(), count)?;
                Ok(Data::Words(words))
            }
            ReadFunction::InputRegisters => {
                let words = settle(link.read_input_registers(register, count))?;
                check_len(words.len(), count)?;
                Ok(Data::Words(words))
            }
        }
    }

    fn on_success(&mut self) {
        self.comm_error = 0;
    }

    /// Records a failed operation (Python `disconnectOnError`).
    fn handle_error(&mut self, error: &Error) {
        if error.is_link_error() {
            self.comm_error = self.comm_error.saturating_add(1);
        }
        if self.settings.disconnect_on_error
            && (self.comm_error > self.settings.acceptable_errors || !self.is_connected())
        {
            self.disconnect();
        }
    }

    /// Runs a write on the link for `slave`. Slave 0 is a no-op.
    fn write<T>(
        &mut self,
        slave: u8,
        op: impl FnOnce(&mut Context) -> tokio_modbus::Result<T>,
    ) -> Result<()> {
        if slave == 0 {
            return Ok(());
        }
        let result = self.connect().and_then(|()| {
            let link = self.link.as_mut().ok_or(Error::NotConnected)?;
            link.set_slave(Slave(slave));
            settle(op(link)).map(|_| ())
        });
        if let Err(e) = &result {
            self.handle_error(e);
        }
        result
    }

    /// Function 6: writes one 16-bit register. Values are rounded half to even (Python `writeSingleRegister`).
    pub fn write_single_register(&mut self, slave: u8, register: u16, value: f64) -> Result<()> {
        if slave == 0 {
            return Ok(());
        }
        let word = to_u16(round_to_integer(value)?)?;
        self.write(slave, move |link| {
            link.write_single_register(register, word)
        })
    }

    /// Deprecated in Artisan, which forwards to [`Self::write_single_register`]. Kept for parity.
    pub fn write_register(&mut self, slave: u8, register: u16, value: f64) -> Result<()> {
        self.write_single_register(slave, register, value)
    }

    /// Function 16: writes consecutive 16-bit registers (Python `writeRegisters`).
    pub fn write_registers(&mut self, slave: u8, register: u16, values: &[f64]) -> Result<()> {
        if slave == 0 {
            return Ok(());
        }
        let words = values
            .iter()
            .map(|v| round_to_integer(*v).and_then(to_u16))
            .collect::<Result<Vec<u16>>>()?;
        self.write(slave, move |link| {
            link.write_multiple_registers(register, &words)
        })
    }

    /// Function 5: writes one coil (Python `writeCoil`).
    pub fn write_coil(&mut self, slave: u8, register: u16, value: bool) -> Result<()> {
        self.write(slave, move |link| link.write_single_coil(register, value))
    }

    /// Function 15: writes consecutive coils (Python `writeCoils`).
    pub fn write_coils(&mut self, slave: u8, register: u16, values: &[bool]) -> Result<()> {
        let values = values.to_vec();
        self.write(slave, move |link| {
            link.write_multiple_coils(register, &values)
        })
    }

    /// Function 16: writes a 32-bit IEEE float into two registers (Python `writeWord`).
    pub fn write_word(&mut self, slave: u8, register: u16, value: f64) -> Result<()> {
        let words = f32_to_registers(value, self.settings.order);
        self.write(slave, move |link| {
            link.write_multiple_registers(register, &words)
        })
    }

    /// Function 16: writes a 32-bit integer into two registers (Python `writeLong`).
    pub fn write_long(&mut self, slave: u8, register: u16, value: f64) -> Result<()> {
        if slave == 0 {
            return Ok(());
        }
        let number = round_to_integer(value)?;
        let number = i32::try_from(number).map_err(|_| Error::OutOfRange { value })?;
        let words = i32_to_registers(number, self.settings.order);
        self.write(slave, move |link| {
            link.write_multiple_registers(register, &words)
        })
    }

    /// Function 16: writes a BCD-packed value (up to 4 digits) into one register (Python `writeBCD`).
    /// Negative values write 0.
    pub fn write_bcd(&mut self, slave: u8, register: u16, value: f64) -> Result<()> {
        if slave == 0 {
            return Ok(());
        }
        let number = round_to_integer(value)?;
        let bcd = decimal_to_bcd(number)
            .and_then(|b| u16::try_from(b).ok())
            .ok_or(Error::OutOfRange { value })?;
        let words = u16_to_registers(bcd, self.settings.order);
        self.write(slave, move |link| {
            link.write_multiple_registers(register, &words)
        })
    }

    /// Function 22: masked write (Python `maskWriteRegister`). Bits cleared in `and_mask`
    /// are replaced by the bits set in `or_mask`.
    pub fn mask_write_register(
        &mut self,
        slave: u8,
        register: u16,
        and_mask: u16,
        or_mask: u16,
    ) -> Result<()> {
        self.write(slave, move |link| {
            link.masked_write_register(register, and_mask, or_mask)
        })
    }

    /// Masked write computed locally and sent with function 6 (Python `localMaskWriteRegister`).
    pub fn local_mask_write_register(
        &mut self,
        slave: u8,
        register: u16,
        and_mask: u16,
        or_mask: u16,
        value: f64,
    ) -> Result<()> {
        if slave == 0 {
            return Ok(());
        }
        let number = round_to_integer(value)?;
        let and = i64::from(and_mask);
        let or = i64::from(or_mask);
        let new_value = (number & and) | (or & (and ^ 0xFFFF));
        let word = to_u16(new_value)?;
        self.write(slave, move |link| {
            link.write_single_register(register, word)
        })
    }

    /// Writes the PID set-point using the configured multiplier and write mode (Python `setTarget`).
    pub fn set_target(&mut self, sv: f64) -> Result<()> {
        let pid = self.settings.pid;
        if pid.device_id == 0 {
            return Ok(());
        }
        let value = sv * pid.sv_multiplier.factor();
        match pid.sv_write {
            SvWrite::Float => self.write_word(pid.device_id, pid.sv_register, value),
            SvWrite::Long => self.write_long(pid.device_id, pid.sv_register, value),
            SvWrite::Single => self.write_single_register(pid.device_id, pid.sv_register, value),
        }
    }

    /// Writes the P, I and D terms with the configured multiplier (Python `setPID`).
    /// Does nothing if all three registers are 0. All three writes are attempted; the first error is returned.
    pub fn set_pid(&mut self, p: f64, i: f64, d: f64) -> Result<()> {
        let pid = self.settings.pid;
        if pid.device_id == 0 || (pid.p_register == 0 && pid.i_register == 0 && pid.d_register == 0)
        {
            return Ok(());
        }
        let multiplier = pid.pid_multiplier.factor();
        let write_p = self.write_single_register(pid.device_id, pid.p_register, p * multiplier);
        let write_i = self.write_single_register(pid.device_id, pid.i_register, i * multiplier);
        let write_d = self.write_single_register(pid.device_id, pid.d_register, d * multiplier);
        write_p.and(write_i).and(write_d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Channel;

    #[test]
    fn sequences_group_by_function_and_slave() {
        let mut settings = Settings::default();
        settings.channels[0] = Channel {
            slave: 1,
            register: 10,
            ..Channel::default()
        };
        settings.channels[1] = Channel {
            slave: 1,
            register: 11,
            ..Channel::default()
        };
        settings.channels[2] = Channel {
            slave: 2,
            register: 10,
            ..Channel::default()
        };
        settings.channels[3] = Channel {
            slave: 1,
            register: 20,
            function: ReadFunction::InputRegisters,
            ..Channel::default()
        };
        settings.channels[4] = Channel {
            slave: 0,
            register: 30,
            ..Channel::default()
        };
        settings.channels[5] = Channel {
            slave: 1,
            register: 40,
            function: ReadFunction::Coils,
            ..Channel::default()
        };
        let seqs = compute_sequences(&settings);
        assert_eq!(
            seqs,
            vec![
                ((ReadFunction::HoldingRegisters, 1), vec![(10, 11)]),
                ((ReadFunction::HoldingRegisters, 2), vec![(10, 10)]),
                ((ReadFunction::InputRegisters, 1), vec![(20, 20)]),
            ]
        );
    }

    #[test]
    fn sequences_include_second_register_for_32_bit_formats() {
        let mut settings = Settings::default();
        settings.channels[0] = Channel {
            slave: 1,
            register: 10,
            float32: true,
            ..Channel::default()
        };
        settings.channels[1] = Channel {
            slave: 1,
            register: 20,
            bcd16: true,
            ..Channel::default()
        };
        let seqs = compute_sequences(&settings);
        assert_eq!(
            seqs,
            vec![(
                (ReadFunction::HoldingRegisters, 1),
                vec![(10, 11), (20, 20)]
            )]
        );
    }

    #[test]
    fn sequences_use_max_blocks_when_requested() {
        let mut settings = Settings::default();
        settings.channels[0] = Channel {
            slave: 1,
            register: 0,
            ..Channel::default()
        };
        settings.channels[1] = Channel {
            slave: 1,
            register: 50,
            ..Channel::default()
        };
        settings.channels[2] = Channel {
            slave: 1,
            register: 150,
            ..Channel::default()
        };
        settings.fetch_max_blocks = false;
        assert_eq!(
            compute_sequences(&settings)[0].1,
            vec![(0, 0), (50, 50), (150, 150)]
        );
        settings.fetch_max_blocks = true;
        assert_eq!(compute_sequences(&settings)[0].1, vec![(0, 50), (150, 150)]);
    }

    #[test]
    fn cached_requires_all_registers() {
        let mut port = ModbusPort::new(Settings::default());
        port.cache_readings(ReadFunction::HoldingRegisters, 1, 10, &[7, 8, 9]);
        assert_eq!(
            port.cached(ReadFunction::HoldingRegisters, 1, 10, 3),
            Some(vec![7, 8, 9])
        );
        assert_eq!(
            port.cached(ReadFunction::HoldingRegisters, 1, 11, 2),
            Some(vec![8, 9])
        );
        assert_eq!(port.cached(ReadFunction::HoldingRegisters, 1, 12, 2), None);
        assert_eq!(port.cached(ReadFunction::InputRegisters, 1, 10, 1), None);
        assert_eq!(port.cached(ReadFunction::HoldingRegisters, 2, 10, 1), None);
    }

    #[test]
    fn disconnected_port_reports_no_values_for_unconnectable_serial() {
        // Without the `rtu` feature (default build) connect() reports Unsupported; with it,
        // a missing device is a connect error. Either way no value is produced and no panic.
        let mut port = ModbusPort::new(Settings::default());
        port.settings.channels[0] = Channel {
            slave: 1,
            register: 0,
            ..Channel::default()
        };
        port.settings.serial.connect_delay = std::time::Duration::ZERO;
        let values = port.read_inputs();
        assert!(values.iter().all(Option::is_none));
        assert!(!port.is_connected());
    }

    #[test]
    fn writes_to_slave_zero_are_noops() {
        let mut port = ModbusPort::new(Settings::default());
        assert!(port.write_single_register(0, 1, 5.0).is_ok());
        assert!(port.write_bcd(0, 1, 5.0).is_ok());
        assert!(port.write_long(0, 1, 1e30).is_ok());
        assert!(port.set_target(1.0).is_ok());
        assert!(!port.is_connected());
    }

    #[test]
    fn writes_reject_out_of_range_values_before_connecting() {
        let mut port = ModbusPort::new(Settings::default());
        assert!(matches!(
            port.write_single_register(1, 1, 70_000.0),
            Err(Error::OutOfRange { .. })
        ));
        assert!(matches!(
            port.write_single_register(1, 1, -1.0),
            Err(Error::OutOfRange { .. })
        ));
        assert!(matches!(
            port.write_single_register(1, 1, f64::NAN),
            Err(Error::NonFiniteValue)
        ));
        assert!(matches!(
            port.write_bcd(1, 1, 10_000.0),
            Err(Error::OutOfRange { .. })
        ));
        assert!(matches!(
            port.write_long(1, 1, 3e9),
            Err(Error::OutOfRange { .. })
        ));
        assert!(!port.is_connected());
    }

    #[test]
    fn set_pid_and_set_target_skip_when_unconfigured() {
        let mut port = ModbusPort::new(Settings::default());
        assert!(port.set_pid(1.0, 2.0, 3.0).is_ok());
        assert!(port.set_target(100.0).is_ok());
        assert!(!port.is_connected());
    }

    #[test]
    fn unsupported_comm_types_fail_to_connect() {
        for comm in [CommType::SerialAscii, CommType::SerialBinary, CommType::Udp] {
            let settings = Settings {
                comm,
                ..Settings::default()
            };
            let mut port = ModbusPort::new(settings);
            assert!(
                matches!(port.connect(), Err(Error::Unsupported(_))),
                "{comm:?}"
            );
        }
    }

    #[test]
    fn handle_error_counts_only_link_errors_and_disconnects_after_threshold() {
        let settings = Settings {
            acceptable_errors: 1,
            ..Settings::default()
        };
        let mut port = ModbusPort::new(settings);
        port.comm_error = 0;
        port.handle_error(&Error::Exception(
            tokio_modbus::ExceptionCode::IllegalDataAddress,
        ));
        assert_eq!(port.comm_error(), 0);
        port.handle_error(&Error::Transport(io::Error::from(io::ErrorKind::TimedOut)));
        assert_eq!(port.comm_error(), 1);
        port.on_success();
        assert_eq!(port.comm_error(), 0);
    }
}

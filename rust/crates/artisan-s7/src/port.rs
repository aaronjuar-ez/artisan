//! Synchronous S7 port facade, ported from artisan's `s7port.py`.
//!
//! Qt semaphores, UI messages and the `aw` application handle are not ported: the port
//! is driven through `&mut self` and reports failures via `Option` / `Result` return values.

use std::collections::BTreeMap;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::blocks::{max_blocks, min_blocks};
use crate::client::S7Client;
use crate::codec::{self, TempUnit};
use crate::error::S7Error;
use crate::settings::{S7Area, S7Settings, ValueType, CHANNELS};

/// Maximal register count fetched in one segment when `fetch_max_blocks` is set.
pub const MAX_REGISTER_SEGMENT: u32 = 100;

/// area index => db number => inclusive (start, end) byte ranges to fetch.
type ActiveSequences = BTreeMap<usize, BTreeMap<u16, Vec<(u32, u32)>>>;
/// area index => db number => byte address => cached byte.
type ReadingsCache = BTreeMap<usize, BTreeMap<u16, BTreeMap<u32, u8>>>;

/// S7 port: connection state, read optimizer cache and typed reads/writes.
#[derive(Debug)]
pub struct S7Port {
    settings: S7Settings,
    client: Option<S7Client>,
    is_connected: bool,
    comm_error: bool,
    last_read_result: f64,
    active_register_sequences: ActiveSequences,
    readings_cache: ReadingsCache,
    last_request: Instant,
    min_time_between_requests: Duration,
}

impl S7Port {
    /// Creates a disconnected port with the given settings.
    pub fn new(settings: S7Settings) -> Self {
        let mut port = S7Port {
            settings,
            client: None,
            is_connected: false,
            comm_error: false,
            last_read_result: 0.0,
            active_register_sequences: BTreeMap::new(),
            readings_cache: BTreeMap::new(),
            last_request: Instant::now(),
            min_time_between_requests: Duration::from_millis(40),
        };
        port.update_active_registers();
        port
    }

    pub fn settings(&self) -> &S7Settings {
        &self.settings
    }

    /// Mutable settings. Call `update_active_registers` after changing channel definitions.
    pub fn settings_mut(&mut self) -> &mut S7Settings {
        &mut self.settings
    }

    /// Result of the last "read" custom action (artisan `lastReadResult`).
    pub fn last_read_result(&self) -> f64 {
        self.last_read_result
    }

    pub fn set_last_read_result(&mut self, value: f64) {
        self.last_read_result = value;
    }

    /// Minimal pause between two requests (artisan `min_time_between_requests`, default 40 ms).
    pub fn set_min_time_between_requests(&mut self, duration: Duration) {
        self.min_time_between_requests = duration;
    }

    /// True after a communication error until the next successful read.
    pub fn comm_error(&self) -> bool {
        self.comm_error
    }

    /// Connected and free of a pending communication error.
    pub fn is_connected(&self) -> bool {
        self.client.is_some() && self.is_connected && !self.comm_error
    }

    /// Connects if not connected, trying twice like artisan. Also recomputes the optimizer sequences.
    pub fn connect(&mut self) -> Result<(), S7Error> {
        if self.is_connected() {
            return Ok(());
        }
        self.disconnect();
        let mut last_err = S7Error::NotConnected;
        for _attempt in 0..2 {
            let host = self.settings.host.clone();
            match S7Client::connect(&host, self.settings.port, self.settings.rack, self.settings.slot) {
                Ok(client) => {
                    self.client = Some(client);
                    self.is_connected = true;
                    self.comm_error = false;
                    self.clear_readings_cache();
                    self.update_active_registers();
                    return Ok(());
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    /// Drops the connection and clears the readings cache.
    pub fn disconnect(&mut self) {
        self.client = None;
        self.is_connected = false;
        self.clear_readings_cache();
    }

    /// Recomputes the register sequences to fetch from the channel settings (artisan `updateActiveRegisters`).
    pub fn update_active_registers(&mut self) {
        let mut active: BTreeMap<usize, BTreeMap<u16, Vec<u32>>> = BTreeMap::new();
        for ch in &self.settings.channels {
            if ch.area == 0 {
                continue;
            }
            let area = usize::from(ch.area) - 1;
            let register = ch.start;
            let mut registers = vec![register];
            match ch.value_type {
                ValueType::Float | ValueType::IntFloat => {
                    registers.push(register.saturating_add(1));
                    registers.push(register.saturating_add(2));
                    registers.push(register.saturating_add(3));
                }
                ValueType::Int => registers.push(register.saturating_add(1)),
                ValueType::Bit(_) => {}
            }
            active.entry(area).or_default().entry(ch.db_nr).or_default().extend(registers);
        }
        self.active_register_sequences = active
            .into_iter()
            .map(|(area, dbs)| {
                let dbs = dbs
                    .into_iter()
                    .map(|(db, registers)| {
                        let seqs = if self.settings.fetch_max_blocks {
                            max_blocks(&registers, MAX_REGISTER_SEGMENT)
                        } else {
                            min_blocks(&registers)
                        };
                        (db, seqs)
                    })
                    .collect();
                (area, dbs)
            })
            .collect();
    }

    pub fn clear_readings_cache(&mut self) {
        self.readings_cache.clear();
    }

    /// Stores bytes read at `register` into the optimizer cache.
    pub fn cache_readings(&mut self, area: usize, db_nr: u16, register: u32, results: &[u8]) {
        let entry = self.readings_cache.entry(area).or_default().entry(db_nr).or_default();
        for (i, &v) in results.iter().enumerate() {
            entry.insert(register.saturating_add(i as u32), v);
        }
    }

    /// Fills the optimizer cache by reading all active register sequences (artisan `readActiveRegisters`).
    /// Returns Ok without reading when the optimizer is off or the PLC cannot be connected.
    pub fn read_active_registers(&mut self) -> Result<(), S7Error> {
        if !self.settings.optimizer {
            return Ok(());
        }
        self.clear_readings_cache();
        if self.connect().is_err() || !self.is_connected() {
            return Ok(());
        }
        let sequences = self.active_register_sequences.clone();
        for (area_idx, dbs) in sequences {
            for (db_nr, seqs) in dbs {
                for (start, end) in seqs {
                    let count = (end - start + 1) as usize;
                    let res = match self.read_area_by_index(area_idx, db_nr, start, count) {
                        Ok(v) => v,
                        Err(e) => {
                            self.comm_error = true;
                            return Err(e);
                        }
                    };
                    if self.comm_error {
                        self.comm_error = false;
                    }
                    self.cache_readings(area_idx, db_nr, start, &res);
                }
            }
        }
        Ok(())
    }

    /// Reads an int16 (artisan `readInt`). `area` is artisan's 0-based area index; index 0 is treated as disabled.
    pub fn read_int(&mut self, area: usize, db_nr: u16, start: u32, force: bool) -> Option<i16> {
        let bytes = self.read_channel_bytes(area, db_nr, start, 2, force)?;
        codec::get_int(&bytes, 0).ok()
    }

    /// Reads a float32 widened to f64 (artisan `readFloat`).
    pub fn read_float(&mut self, area: usize, db_nr: u16, start: u32, force: bool) -> Option<f64> {
        let bytes = self.read_channel_bytes(area, db_nr, start, 4, force)?;
        codec::get_real(&bytes, 0).ok()
    }

    /// Reads one bit (artisan `readBool`).
    pub fn read_bool(&mut self, area: usize, db_nr: u16, start: u32, index: u8, force: bool) -> Option<bool> {
        let bytes = self.read_channel_bytes(area, db_nr, start, 1, force)?;
        codec::get_bool(&bytes, 0, index).ok()
    }

    /// Single int16 read without retries, cache or error flags (artisan `peekInt`).
    pub fn peek_int(&mut self, area: usize, db_nr: u16, start: u32) -> Option<i16> {
        let bytes = self.peek_bytes(area, db_nr, start, 2)?;
        codec::get_int(&bytes, 0).ok()
    }

    /// Single float32 read without retries, cache or error flags (artisan `peekFloat`).
    pub fn peek_float(&mut self, area: usize, db_nr: u16, start: u32) -> Option<f64> {
        let bytes = self.peek_bytes(area, db_nr, start, 4)?;
        codec::get_real(&bytes, 0).ok()
    }

    /// Writes an int16 after rounding half to even (artisan `writeInt`).
    pub fn write_int(&mut self, area: usize, db_nr: u16, start: u32, value: f64) -> Result<(), S7Error> {
        self.read_modify_write(area, db_nr, start, 2, |ba| {
            codec::set_int(ba, 0, codec::py_round(value)?)
        })
    }

    /// Writes a float32 (artisan `writeFloat`).
    pub fn write_float(&mut self, area: usize, db_nr: u16, start: u32, value: f64) -> Result<(), S7Error> {
        self.read_modify_write(area, db_nr, start, 4, |ba| codec::set_real(ba, 0, value))
    }

    /// Masked int16 write: `(v & and_mask) | (or_mask & (and_mask ^ 0xFFFF))` (artisan `maskWriteInt`).
    pub fn mask_write_int(
        &mut self,
        area: usize,
        db_nr: u16,
        start: u32,
        and_mask: i64,
        or_mask: i64,
        value: f64,
    ) -> Result<(), S7Error> {
        self.read_modify_write(area, db_nr, start, 2, |ba| {
            let v = codec::py_round(value)?;
            let new_val = (v & and_mask) | (or_mask & (and_mask ^ 0xFFFF));
            codec::set_int(ba, 0, new_val)
        })
    }

    /// Writes one bit (artisan `writeBool`).
    pub fn write_bool(&mut self, area: usize, db_nr: u16, start: u32, index: u8, value: bool) -> Result<(), S7Error> {
        self.read_modify_write(area, db_nr, start, 1, |ba| codec::set_bool(ba, 0, index, value))
    }

    /// Writes P, I and D registers scaled by the multiplier code 0/1/2 = x1/x10/x100 (artisan `setPID`).
    /// All three writes are attempted; the first error is returned.
    pub fn set_pid(&mut self, p: f64, i: f64, d: f64, pid_multiplier: u8) -> Result<(), S7Error> {
        let pid = self.settings.pid.clone();
        if pid.area == 0 || (pid.p_register == 0 && pid.i_register == 0 && pid.d_register == 0) {
            return Ok(());
        }
        let multiplier = multiplier_for(pid_multiplier);
        let area = usize::from(pid.area) - 1;
        let results = [
            self.write_int(area, pid.db_nr, pid.p_register, p * multiplier),
            self.write_int(area, pid.db_nr, pid.i_register, i * multiplier),
            self.write_int(area, pid.db_nr, pid.d_register, d * multiplier),
        ];
        results.into_iter().collect()
    }

    /// Writes the setpoint, as float when `sv_type == 1` and as rounded int otherwise (artisan `setTarget`).
    pub fn set_target(&mut self, sv: f64, sv_multiplier: u8) -> Result<(), S7Error> {
        let pid = self.settings.pid.clone();
        if pid.area == 0 {
            return Ok(());
        }
        let multiplier = multiplier_for(sv_multiplier);
        let area = usize::from(pid.area) - 1;
        if pid.sv_type == 1 {
            self.write_float(area, pid.db_nr, pid.sv_register, sv * multiplier)
        } else {
            self.write_int(area, pid.db_nr, pid.sv_register, sv * multiplier)
        }
    }

    /// Reads all configured channels and applies divider and temperature conversion to `display_unit`
    /// (artisan `S7read` over all modes). Disabled channels yield `None`. Like artisan, a failed bit
    /// read yields `Some(0.0)`.
    pub fn read_inputs(&mut self, force: bool, display_unit: TempUnit) -> Vec<Option<f64>> {
        if !force {
            // Errors are recorded in comm_error; artisan ignores them here too.
            let _ = self.read_active_registers();
        }
        let channels = self.settings.channels;
        let mut out = Vec::with_capacity(CHANNELS);
        for ch in channels.iter() {
            if ch.area == 0 {
                out.push(None);
                continue;
            }
            let area = usize::from(ch.area) - 1;
            let raw: Option<f64> = match ch.value_type {
                ValueType::Int => self.read_int(area, ch.db_nr, ch.start, force).map(f64::from),
                ValueType::Float | ValueType::IntFloat => self.read_float(area, ch.db_nr, ch.start, force),
                ValueType::Bit(index) => {
                    let bit = self.read_bool(area, ch.db_nr, ch.start, index, force).unwrap_or(false);
                    Some(if bit { 1.0 } else { 0.0 })
                }
            };
            out.push(raw.map(|r| codec::process_channel_value(r, ch.divider, ch.unit, display_unit)));
        }
        out
    }

    fn read_area_by_index(&mut self, area_idx: usize, db_nr: u16, start: u32, size: usize) -> Result<Vec<u8>, S7Error> {
        let area = area_from_index(area_idx)?;
        self.read_with_retries(area, db_nr, start, size)
    }

    /// Reads with `read_retries` extra attempts, pacing requests (artisan `readX` retry loops).
    fn read_with_retries(&mut self, area: S7Area, db_nr: u16, start: u32, size: usize) -> Result<Vec<u8>, S7Error> {
        let attempts = self.settings.read_retries.saturating_add(1);
        let mut last_err = S7Error::NotConnected;
        for _ in 0..attempts {
            self.wait_to_ensure_min_time_between_requests();
            let client = self.client.as_mut().ok_or(S7Error::NotConnected)?;
            match client.read_area(area, db_nr, start, size) {
                Ok(v) if v.len() == size => return Ok(v),
                Ok(v) => last_err = S7Error::ShortRead { expected: size, got: v.len() },
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    /// Shared body of readInt/readFloat/readBool: optimizer cache first, then a direct read.
    fn read_channel_bytes(&mut self, area: usize, db_nr: u16, start: u32, size: usize, force: bool) -> Option<Vec<u8>> {
        if area == 0 {
            return None;
        }
        if self.settings.optimizer && !force {
            if let Some(bytes) = self.cached_bytes(area, db_nr, start, size) {
                return Some(bytes);
            }
            if self.settings.fail_on_cache_miss {
                return None;
            }
        }
        if self.connect().is_err() || !self.is_connected() {
            self.comm_error = true;
            return None;
        }
        let area_enum = area_from_index(area).ok()?;
        match self.read_with_retries(area_enum, db_nr, start, size) {
            Ok(v) => {
                self.comm_error = false;
                Some(v)
            }
            Err(_) => {
                self.comm_error = true;
                None
            }
        }
    }

    fn cached_bytes(&self, area: usize, db_nr: u16, start: u32, size: usize) -> Option<Vec<u8>> {
        let entry = self.readings_cache.get(&area)?.get(&db_nr)?;
        (0..size)
            .map(|i| entry.get(&start.checked_add(i as u32)?).copied())
            .collect()
    }

    fn peek_bytes(&mut self, area: usize, db_nr: u16, start: u32, size: usize) -> Option<Vec<u8>> {
        if area == 0 {
            return None;
        }
        self.connect().ok()?;
        if !self.is_connected() {
            return None;
        }
        let area_enum = area_from_index(area).ok()?;
        self.wait_to_ensure_min_time_between_requests();
        let client = self.client.as_mut()?;
        let v = client.read_area(area_enum, db_nr, start, size).ok()?;
        (v.len() == size).then_some(v)
    }

    /// Read-modify-write of `size` bytes. Writes are allowed for every area index, as in artisan.
    fn read_modify_write<F>(&mut self, area: usize, db_nr: u16, start: u32, size: usize, modify: F) -> Result<(), S7Error>
    where
        F: FnOnce(&mut [u8]) -> Result<(), S7Error>,
    {
        let area_enum = area_from_index(area)?;
        if self.connect().is_err() || !self.is_connected() {
            self.comm_error = true;
            return Err(S7Error::NotConnected);
        }
        self.wait_to_ensure_min_time_between_requests();
        let client = self.client.as_mut().ok_or(S7Error::NotConnected)?;
        let mut ba = client.read_area(area_enum, db_nr, start, size)?;
        if ba.len() != size {
            return Err(S7Error::ShortRead { expected: size, got: ba.len() });
        }
        modify(&mut ba)?;
        self.wait_to_ensure_min_time_between_requests();
        let client = self.client.as_mut().ok_or(S7Error::NotConnected)?;
        client.write_area(area_enum, db_nr, start, &ba)
    }

    /// Enforces `min_time_between_requests` before the next request (artisan `waitToEnsureMinTimeBetweenRequests`).
    fn wait_to_ensure_min_time_between_requests(&mut self) {
        let elapsed = self.last_request.elapsed();
        if elapsed < self.min_time_between_requests {
            sleep(self.min_time_between_requests - elapsed);
        }
        self.last_request = Instant::now();
    }
}

fn area_from_index(index: usize) -> Result<S7Area, S7Error> {
    S7Area::from_index(index)
        .ok_or_else(|| S7Error::InvalidArgument(format!("area index {index} out of range")))
}

/// Multiplier code 1 => x10, 2 => x100, anything else => x1.
fn multiplier_for(code: u8) -> f64 {
    match code {
        1 => 10.0,
        2 => 100.0,
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ChannelSettings;

    fn port_with(channels: &[ChannelSettings]) -> S7Port {
        let mut settings = S7Settings::default();
        for (i, ch) in channels.iter().enumerate() {
            settings.channels[i] = *ch;
        }
        S7Port::new(settings)
    }

    fn ch(area: u8, db: u16, start: u32, value_type: ValueType) -> ChannelSettings {
        ChannelSettings { area, db_nr: db, start, value_type, ..ChannelSettings::default() }
    }

    #[test]
    fn active_registers_int_type() {
        let port = port_with(&[ch(1, 5, 10, ValueType::Int)]);
        assert_eq!(port.active_register_sequences[&0][&5], vec![(10, 11)]);
    }

    #[test]
    fn active_registers_float_type() {
        let port = port_with(&[ch(1, 5, 10, ValueType::Float)]);
        assert_eq!(port.active_register_sequences[&0][&5], vec![(10, 13)]);
    }

    #[test]
    fn active_registers_bool_type() {
        let port = port_with(&[ch(1, 5, 10, ValueType::Bit(0))]);
        assert_eq!(port.active_register_sequences[&0][&5], vec![(10, 10)]);
    }

    #[test]
    fn active_registers_combine_channels_on_same_db() {
        let port = port_with(&[ch(1, 5, 10, ValueType::Int), ch(1, 5, 12, ValueType::Int)]);
        assert_eq!(port.active_register_sequences[&0][&5], vec![(10, 13)]);
    }

    #[test]
    fn disabled_channels_are_not_active() {
        let port = port_with(&[ch(0, 5, 10, ValueType::Int)]);
        assert!(port.active_register_sequences.is_empty());
    }

    #[test]
    fn cache_readings_stores_bytes_per_register() {
        let mut port = port_with(&[]);
        port.cache_readings(1, 2, 10, &[0x12, 0x34]);
        assert_eq!(port.readings_cache[&1][&2][&10], 0x12);
        assert_eq!(port.readings_cache[&1][&2][&11], 0x34);
    }

    #[test]
    fn min_time_wait_pauses_only_when_needed() {
        let mut port = port_with(&[]);
        port.set_min_time_between_requests(Duration::from_millis(50));
        port.last_request = Instant::now() - Duration::from_secs(1);
        let start = Instant::now();
        port.wait_to_ensure_min_time_between_requests();
        assert!(start.elapsed() < Duration::from_millis(20));
        let before = port.last_request;
        port.wait_to_ensure_min_time_between_requests();
        assert!(port.last_request > before);
    }

    #[test]
    fn multiplier_codes() {
        assert_eq!(multiplier_for(0), 1.0);
        assert_eq!(multiplier_for(1), 10.0);
        assert_eq!(multiplier_for(2), 100.0);
    }

    #[test]
    fn new_port_defaults_match_python() {
        let port = S7Port::new(S7Settings::default());
        assert!(!port.is_connected());
        assert!(!port.comm_error());
        assert_eq!(port.last_read_result(), 0.0);
        assert_eq!(port.settings().port, 102);
        assert_eq!(port.settings().host, "127.0.0.1");
        assert!(port.settings().optimizer && port.settings().fail_on_cache_miss);
        assert_eq!(port.settings().channels[0].db_nr, 1);
    }
}

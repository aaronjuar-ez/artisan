//! Facade tests: optimizer, cache, typed reads/writes, PID, channel pipeline and error recovery,
//! run against the in-process mock PLC. Scenarios follow artisan's test_s7port.py.

mod support;

use std::time::{Duration, Instant};

use artisan_s7::{ChannelSettings, Divider, S7Port, S7Settings, TempUnit, ValueType};
use support::{MockS7, AREA_DB};

/// Settings pointing at the mock, with the given channel list applied to the first channels.
fn settings_for(plc: &MockS7, channels: &[ChannelSettings]) -> S7Settings {
    let mut s = S7Settings { host: "127.0.0.1".into(), port: plc.port(), ..S7Settings::default() };
    for (i, ch) in channels.iter().enumerate() {
        s.channels[i] = *ch;
    }
    s
}

fn db_channel(db: u16, start: u32, value_type: ValueType) -> ChannelSettings {
    // artisan area selector 6 => index 5 => DB
    ChannelSettings { area: 6, db_nr: db, start, value_type, ..ChannelSettings::default() }
}

fn port_for(plc: &MockS7, channels: &[ChannelSettings]) -> S7Port {
    let mut port = S7Port::new(settings_for(plc, channels));
    port.set_min_time_between_requests(Duration::ZERO);
    port
}

#[test]
fn read_int_float_bool_without_optimizer() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0x16, 0x2E]); // 5678
    plc.set_bytes(AREA_DB, 1, 2, &[0x44, 0x29, 0x73, 0x33]); // ~677.8
    plc.set_bytes(AREA_DB, 1, 6, &[0b0000_0101]);
    let mut port = port_for(&plc, &[]);
    port.settings_mut().optimizer = false;
    assert_eq!(port.read_int(5, 1, 0, false), Some(5678));
    assert_eq!(port.read_float(5, 1, 2, false), Some(f64::from(f32::from_bits(0x4429_7333))));
    assert_eq!(port.read_bool(5, 1, 6, 0, false), Some(true));
    assert_eq!(port.read_bool(5, 1, 6, 1, false), Some(false));
    assert_eq!(port.read_bool(5, 1, 6, 2, false), Some(true));
}

#[test]
fn area_zero_reads_are_none_without_io() {
    let plc = MockS7::start();
    let mut port = port_for(&plc, &[]);
    assert_eq!(port.read_int(0, 1, 0, true), None);
    assert_eq!(port.read_float(0, 1, 0, true), None);
    assert_eq!(port.read_bool(0, 1, 0, 0, true), None);
    assert_eq!(port.peek_int(0, 1, 0), None);
    assert_eq!(port.peek_float(0, 1, 0), None);
    assert_eq!(plc.connections(), 0);
}

#[test]
fn optimizer_batches_registers_into_one_request() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 5, 10, &[0x00, 0x01, 0x00, 0x02]);
    plc.set_bytes(AREA_DB, 5, 12, &[0x00, 0x03, 0x00, 0x04]);
    let channels = [db_channel(5, 10, ValueType::Int), db_channel(5, 12, ValueType::Int)];
    let mut port = port_for(&plc, &channels);
    port.read_active_registers().expect("prefetch");
    assert_eq!(plc.reads().len(), 1, "adjacent registers are fetched in a single request");
    assert_eq!((plc.reads()[0].start_byte, plc.reads()[0].len), (10, 4));

    plc.clear_log();
    assert_eq!(port.read_int(5, 5, 10, false), Some(1));
    assert_eq!(port.read_int(5, 5, 12, false), Some(3));
    assert!(plc.reads().is_empty(), "values come from the cache");
}

#[test]
fn fail_on_cache_miss_returns_none_without_io() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0x00, 0x07]);
    let mut port = port_for(&plc, &[]);
    assert_eq!(port.read_int(5, 1, 0, false), None);
    assert_eq!(plc.connections(), 0);
    // force bypasses the cache and reads directly
    assert_eq!(port.read_int(5, 1, 0, true), Some(7));
}

#[test]
fn cache_miss_reads_directly_when_not_failing() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0x00, 0x09]);
    let mut port = port_for(&plc, &[]);
    port.settings_mut().fail_on_cache_miss = false;
    assert_eq!(port.read_int(5, 1, 0, false), Some(9));
}

#[test]
fn cache_hit_for_partially_cached_registers_is_a_miss() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0x00, 0x09]);
    let mut port = port_for(&plc, &[]);
    port.cache_readings(5, 1, 0, &[0x00]); // only the high byte cached
    assert_eq!(port.read_int(5, 1, 0, false), None);
}

#[test]
fn peek_reads_without_cache_or_retry() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0x26, 0x94]); // 9876
    let mut port = port_for(&plc, &[]);
    assert_eq!(port.peek_int(5, 1, 0), Some(9876));
    plc.set_fail_reads(true);
    assert_eq!(port.peek_int(5, 1, 0), None);
    assert!(!port.comm_error(), "peek does not set the error flag");
}

#[test]
fn read_failure_sets_and_recovery_clears_comm_error() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0x00, 0x01]);
    let mut port = port_for(&plc, &[]);
    port.settings_mut().optimizer = false;
    plc.set_fail_reads(true);
    assert_eq!(port.read_int(5, 1, 0, false), None);
    assert!(port.comm_error());
    assert!(!port.is_connected());
    plc.set_fail_reads(false);
    assert_eq!(port.read_int(5, 1, 0, false), Some(1));
    assert!(!port.comm_error());
}

#[test]
fn write_int_rounds_half_to_even_like_python() {
    let plc = MockS7::start();
    let mut port = port_for(&plc, &[]);
    port.write_int(5, 1, 0, 2.5).unwrap();
    assert_eq!(plc.get_bytes(AREA_DB, 1, 0, 2), vec![0x00, 0x02]);
    port.write_int(5, 1, 0, 3.5).unwrap();
    assert_eq!(plc.get_bytes(AREA_DB, 1, 0, 2), vec![0x00, 0x04]);
    port.write_int(5, 1, 0, -1234.4).unwrap();
    assert_eq!(plc.get_bytes(AREA_DB, 1, 0, 2), (-1234i16).to_be_bytes().to_vec());
}

#[test]
fn write_float_roundtrips_and_write_bool_keeps_other_bits() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 8, &[0b1010_0000]);
    let mut port = port_for(&plc, &[]);
    port.write_float(5, 1, 0, 123.45).unwrap();
    port.settings_mut().optimizer = false;
    assert!((port.read_float(5, 1, 0, false).unwrap() - 123.45).abs() < 1e-3);
    port.write_bool(5, 1, 8, 0, true).unwrap();
    port.write_bool(5, 1, 8, 5, false).unwrap();
    assert_eq!(plc.get_bytes(AREA_DB, 1, 8, 1), vec![0b1000_0001]);
}

#[test]
fn mask_write_int_applies_and_or_masks() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0x00, 0x00]);
    let mut port = port_for(&plc, &[]);
    // (0x1234 & 0xFF00) | (0x00FF & (0xFF00 ^ 0xFFFF)) = 0x1200 | 0x00FF = 0x12FF
    port.mask_write_int(5, 1, 0, 0xFF00, 0x00FF, 0x1234 as f64).unwrap();
    assert_eq!(plc.get_bytes(AREA_DB, 1, 0, 2), vec![0x12, 0xFF]);
}

#[test]
fn write_to_disconnected_port_reports_not_connected() {
    let port_number = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut settings = S7Settings { port: port_number, ..S7Settings::default() };
    settings.host = "127.0.0.1".into();
    let mut port = S7Port::new(settings);
    assert!(port.write_int(5, 1, 0, 1.0).is_err());
    assert!(port.comm_error());
}

#[test]
fn set_pid_scales_and_writes_all_registers() {
    let plc = MockS7::start();
    let mut port = port_for(&plc, &[]);
    {
        let pid = &mut port.settings_mut().pid;
        pid.area = 6;
        pid.db_nr = 5;
        pid.p_register = 0;
        pid.i_register = 2;
        pid.d_register = 4;
    }
    port.set_pid(1.5, 2.25, 3.0, 1).unwrap(); // x10
    assert_eq!(plc.get_bytes(AREA_DB, 5, 0, 2), 15i16.to_be_bytes().to_vec());
    // 2.25 * 10 = 22.5 is rounded half to even, as Python's round() does => 22
    assert_eq!(plc.get_bytes(AREA_DB, 5, 2, 2), 22i16.to_be_bytes().to_vec());
    assert_eq!(plc.get_bytes(AREA_DB, 5, 4, 2), 30i16.to_be_bytes().to_vec());
}

#[test]
fn set_pid_is_noop_without_pid_area_or_registers() {
    let plc = MockS7::start();
    let mut port = port_for(&plc, &[]);
    port.set_pid(1.0, 1.0, 1.0, 0).unwrap();
    assert!(plc.writes().is_empty());
}

#[test]
fn set_target_writes_float_or_scaled_int() {
    let plc = MockS7::start();
    let mut port = port_for(&plc, &[]);
    {
        let pid = &mut port.settings_mut().pid;
        pid.area = 6;
        pid.db_nr = 5;
        pid.sv_register = 0;
        pid.sv_type = 1;
    }
    port.set_target(180.5, 0).unwrap();
    assert_eq!(plc.get_bytes(AREA_DB, 5, 0, 4), 180.5f32.to_be_bytes().to_vec());
    port.settings_mut().pid.sv_type = 0;
    port.settings_mut().pid.sv_register = 4;
    port.set_target(180.5, 1).unwrap(); // x10 => 1805
    assert_eq!(plc.get_bytes(AREA_DB, 5, 4, 2), 1805i16.to_be_bytes().to_vec());
}

#[test]
fn read_inputs_applies_divider_unit_and_bit_types() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &1234i16.to_be_bytes());
    plc.set_bytes(AREA_DB, 1, 4, &100.0f32.to_be_bytes());
    plc.set_bytes(AREA_DB, 1, 8, &[0b0000_0100]);
    let mut ch0 = db_channel(1, 0, ValueType::Int);
    ch0.divider = Divider::Tenth;
    ch0.unit = TempUnit::Celsius;
    let ch1 = db_channel(1, 4, ValueType::Float);
    let ch2 = db_channel(1, 8, ValueType::Bit(2));
    let mut port = port_for(&plc, &[ch0, ch1, ch2]);
    let values = port.read_inputs(true, TempUnit::Fahrenheit);
    assert_eq!(values.len(), 12);
    let v0 = values[0].expect("channel 0");
    assert!((v0 - (123.4 * 9.0 / 5.0 + 32.0)).abs() < 1e-9, "got {v0}");
    assert_eq!(values[1], Some(100.0));
    assert_eq!(values[2], Some(1.0));
    assert_eq!(values[3], None, "disabled channel");
}

#[test]
fn read_inputs_failed_bit_read_yields_zero_like_artisan() {
    let plc = MockS7::start();
    plc.set_fail_reads(true);
    let mut port = port_for(&plc, &[db_channel(1, 0, ValueType::Bit(0))]);
    let values = port.read_inputs(true, TempUnit::None);
    assert_eq!(values[0], Some(0.0));
}

#[test]
fn read_inputs_failed_int_read_yields_none() {
    let plc = MockS7::start();
    plc.set_fail_reads(true);
    let mut port = port_for(&plc, &[db_channel(1, 0, ValueType::Int)]);
    let values = port.read_inputs(true, TempUnit::None);
    assert_eq!(values[0], None);
}

#[test]
fn read_inputs_uses_optimizer_when_not_forced() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &7i16.to_be_bytes());
    let mut port = port_for(&plc, &[db_channel(1, 0, ValueType::Int)]);
    let values = port.read_inputs(false, TempUnit::None);
    assert_eq!(values[0], Some(7.0));
    assert_eq!(plc.reads().len(), 1, "one prefetch request, value served from cache");
}

#[test]
fn connect_fails_for_unreachable_host() {
    let port_number = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut settings = S7Settings { port: port_number, ..S7Settings::default() };
    settings.host = "127.0.0.1".into();
    let mut port = S7Port::new(settings);
    assert!(port.connect().is_err());
    assert!(!port.is_connected());
}

#[test]
fn disconnect_clears_cache_and_state() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0, 1]);
    let mut port = port_for(&plc, &[db_channel(1, 0, ValueType::Int)]);
    port.read_active_registers().unwrap();
    assert!(port.is_connected());
    port.disconnect();
    assert!(!port.is_connected());
    assert_eq!(port.read_int(5, 1, 0, false), None, "cache cleared on disconnect");
}

#[test]
fn reconnects_after_comm_error() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0, 3]);
    let mut port = port_for(&plc, &[]);
    port.settings_mut().optimizer = false;
    assert_eq!(port.read_int(5, 1, 0, false), Some(3));
    let before = plc.connections();
    plc.set_fail_reads(true);
    assert_eq!(port.read_int(5, 1, 0, false), None);
    plc.set_fail_reads(false);
    assert_eq!(port.read_int(5, 1, 0, false), Some(3));
    assert!(plc.connections() > before, "a fresh connection is opened after an error");
}

#[test]
fn min_time_between_requests_is_enforced() {
    let plc = MockS7::start();
    plc.set_bytes(AREA_DB, 1, 0, &[0, 1]);
    let mut port = S7Port::new(settings_for(&plc, &[]));
    port.set_min_time_between_requests(Duration::from_millis(60));
    port.settings_mut().optimizer = false;
    assert_eq!(port.read_int(5, 1, 0, false), Some(1)); // connects and reads
    let start = Instant::now();
    assert_eq!(port.read_int(5, 1, 0, false), Some(1));
    assert!(start.elapsed() >= Duration::from_millis(40), "requests are paced");
}

#[test]
fn optimizer_fetches_max_blocks_when_enabled() {
    let plc = MockS7::start();
    let channels = [db_channel(2, 0, ValueType::Int), db_channel(2, 50, ValueType::Int)];
    let mut settings = settings_for(&plc, &channels);
    settings.fetch_max_blocks = true;
    let mut port = S7Port::new(settings);
    port.set_min_time_between_requests(Duration::ZERO);
    port.read_active_registers().unwrap();
    // max_blocks merges registers within one 100-byte segment into a single request covering 0..=51
    assert_eq!(plc.reads().len(), 1);
    assert_eq!((plc.reads()[0].start_byte, plc.reads()[0].len), (0, 52));
}

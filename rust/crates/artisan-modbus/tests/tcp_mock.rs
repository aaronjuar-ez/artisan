//! End-to-end tests of [`ModbusPort`] over TCP against an in-process `tokio-modbus`
//! server. The server is started on 127.0.0.1 with an ephemeral port and keeps a
//! register bank per slave and a log of every request it received.

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use artisan_modbus::config::{
    Channel, Multiplier, PidSettings, ReadFunction, Settings, SvWrite, TcpSettings,
};
use artisan_modbus::{
    ByteOrder, ChannelMode, CommType, DisplayScale, Divider, Error, ModbusPort, Order, WordOrder,
};
use tokio::net::{TcpListener, TcpStream};
use tokio_modbus::server::tcp::{accept_tcp_connection, Server};
use tokio_modbus::server::Service;
use tokio_modbus::{ExceptionCode, Request, Response, SlaveRequest};

const SIZE: usize = 65_536;

/// Register banks of one slave.
struct Bank {
    holding: Vec<u16>,
    input: Vec<u16>,
    coils: Vec<bool>,
    discrete: Vec<bool>,
}

impl Bank {
    fn new() -> Self {
        Self {
            holding: vec![0; SIZE],
            input: vec![0; SIZE],
            coils: vec![false; SIZE],
            discrete: vec![false; SIZE],
        }
    }
}

#[derive(Default)]
struct State {
    banks: HashMap<u8, Bank>,
    /// One entry per request: `"<slave> <request>"`, e.g. `"1 ReadHoldingRegisters(100, 3)"`.
    log: Vec<String>,
}

/// Handle to a running mock server.
#[derive(Clone)]
struct Mock {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
}

impl Mock {
    fn start() -> Self {
        let std_listener = StdTcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = std_listener.local_addr().expect("addr");
        std_listener.set_nonblocking(true).expect("nonblocking");
        let mut initial = State::default();
        initial.banks.insert(1, Bank::new());
        initial.banks.insert(2, Bank::new());
        let state = Arc::new(Mutex::new(initial));
        let service = Service_ {
            state: state.clone(),
        };
        thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            runtime.block_on(async move {
                let listener = TcpListener::from_std(std_listener).expect("listener");
                let server = Server::new(listener);
                let on_connected = move |stream: TcpStream, _peer: SocketAddr| {
                    let service = service.clone();
                    async move { accept_tcp_connection(stream, _peer, |_| Ok(Some(service.clone()))) }
                };
                let _ = server.serve(&on_connected, |_err| {}).await;
            });
        });
        Self { addr, state }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("state lock")
    }

    /// Fills registers of `slave` with `(address, value)` pairs.
    fn set_holding(&self, slave: u8, values: &[(u16, u16)]) {
        let mut state = self.state();
        let bank = state.banks.entry(slave).or_insert_with(Bank::new);
        for &(addr, value) in values {
            bank.holding[usize::from(addr)] = value;
        }
    }

    fn set_input(&self, slave: u8, values: &[(u16, u16)]) {
        let mut state = self.state();
        let bank = state.banks.entry(slave).or_insert_with(Bank::new);
        for &(addr, value) in values {
            bank.input[usize::from(addr)] = value;
        }
    }

    fn holding(&self, slave: u8, addr: u16) -> u16 {
        self.state().banks[&slave].holding[usize::from(addr)]
    }

    fn coil(&self, slave: u8, addr: u16) -> bool {
        self.state().banks[&slave].coils[usize::from(addr)]
    }

    fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }

    fn clear_log(&self) {
        self.state().log.clear();
    }

    fn read_requests(&self) -> Vec<String> {
        self.log()
            .into_iter()
            .filter(|l| l.contains("Read"))
            .collect()
    }
}

/// The MODBUS service: answers from the register banks and logs each request.
#[derive(Clone)]
struct Service_ {
    state: Arc<Mutex<State>>,
}

impl Service for Service_ {
    type Request = SlaveRequest<'static>;
    type Response = Response;
    type Exception = ExceptionCode;
    type Future = std::future::Ready<Result<Response, ExceptionCode>>;

    fn call(&self, req: SlaveRequest<'static>) -> Self::Future {
        std::future::ready(self.handle(req))
    }
}

fn slice_read<T: Clone>(data: &[T], addr: u16, count: u16) -> Result<Vec<T>, ExceptionCode> {
    let start = usize::from(addr);
    let end = start + usize::from(count);
    if count == 0 || end > data.len() {
        return Err(ExceptionCode::IllegalDataAddress);
    }
    Ok(data[start..end].to_vec())
}

impl Service_ {
    fn handle(&self, req: SlaveRequest<'static>) -> Result<Response, ExceptionCode> {
        let mut state = self.state.lock().expect("state lock");
        state.log.push(format!("{} {:?}", req.slave, req.request));
        let bank = state
            .banks
            .get_mut(&req.slave)
            .ok_or(ExceptionCode::GatewayTargetDevice)?;
        match req.request {
            Request::ReadHoldingRegisters(addr, count) => Ok(Response::ReadHoldingRegisters(
                slice_read(&bank.holding, addr, count)?,
            )),
            Request::ReadInputRegisters(addr, count) => Ok(Response::ReadInputRegisters(
                slice_read(&bank.input, addr, count)?,
            )),
            Request::ReadCoils(addr, count) => {
                Ok(Response::ReadCoils(slice_read(&bank.coils, addr, count)?))
            }
            Request::ReadDiscreteInputs(addr, count) => Ok(Response::ReadDiscreteInputs(
                slice_read(&bank.discrete, addr, count)?,
            )),
            Request::WriteSingleRegister(addr, word) => {
                bank.holding[usize::from(addr)] = word;
                Ok(Response::WriteSingleRegister(addr, word))
            }
            Request::WriteMultipleRegisters(addr, words) => {
                let start = usize::from(addr);
                bank.holding[start..start + words.len()].copy_from_slice(&words);
                Ok(Response::WriteMultipleRegisters(addr, words.len() as u16))
            }
            Request::WriteSingleCoil(addr, coil) => {
                bank.coils[usize::from(addr)] = coil;
                Ok(Response::WriteSingleCoil(addr, coil))
            }
            Request::WriteMultipleCoils(addr, coils) => {
                let start = usize::from(addr);
                bank.coils[start..start + coils.len()].copy_from_slice(&coils);
                Ok(Response::WriteMultipleCoils(addr, coils.len() as u16))
            }
            Request::MaskWriteRegister(addr, and_mask, or_mask) => {
                let current = bank.holding[usize::from(addr)];
                bank.holding[usize::from(addr)] = (current & and_mask) | (or_mask & !and_mask);
                Ok(Response::MaskWriteRegister(addr, and_mask, or_mask))
            }
            _ => Err(ExceptionCode::IllegalFunction),
        }
    }
}

/// A TCP port aimed at `mock` with the given settings tweaks. Connect delay and
/// retries are zeroed so tests are fast and request counts are deterministic.
fn port(mock: &Mock, configure: impl FnOnce(&mut Settings)) -> ModbusPort {
    let mut settings = Settings {
        comm: CommType::Tcp,
        tcp: TcpSettings {
            host: mock.addr.ip().to_string(),
            port: mock.addr.port(),
            connect_delay: Duration::ZERO,
            retries: 0,
            ..TcpSettings::default()
        },
        ..Settings::default()
    };
    configure(&mut settings);
    ModbusPort::new(settings)
}

fn set_channel(settings: &mut Settings, index: usize, channel: Channel) {
    settings.channels[index] = channel;
}

fn holding_channel(slave: u8, register: u16) -> Channel {
    Channel {
        slave,
        register,
        function: ReadFunction::HoldingRegisters,
        ..Channel::default()
    }
}

fn assert_close(actual: Option<f64>, expected: f64) {
    let actual = actual.unwrap_or_else(|| panic!("expected {expected}, got None"));
    assert!(
        (actual - expected).abs() < 1e-3,
        "expected {expected}, got {actual}"
    );
}

// ---------- reading and decoding ----------

#[test]
fn reads_unsigned_and_signed_16_bit_channels() {
    let mock = Mock::start();
    mock.set_holding(1, &[(10, 0xFFFE), (11, 500)]);
    let mut port = port(&mock, |s| {
        set_channel(s, 0, holding_channel(1, 10));
        set_channel(
            s,
            1,
            Channel {
                signed: true,
                ..holding_channel(1, 10)
            },
        );
        set_channel(s, 2, holding_channel(1, 11));
    });
    let values = port.read_inputs();
    assert_eq!(values[0], Some(65534.0));
    assert_eq!(values[1], Some(-2.0));
    assert_eq!(values[2], Some(500.0));
    assert_eq!(values[3], None, "disabled channel");
}

#[test]
fn register_value_of_minus_one_is_no_reading() {
    let mock = Mock::start();
    mock.set_holding(1, &[(10, 0xFFFF)]);
    let mut port = port(&mock, |s| {
        set_channel(
            s,
            0,
            Channel {
                signed: true,
                ..holding_channel(1, 10)
            },
        );
    });
    // signed 0xFFFF is -1, Artisan's "no reading" sentinel
    assert_eq!(port.read_inputs()[0], None);
}

#[test]
fn float_channel_uses_little_word_order_by_default() {
    let mock = Mock::start();
    mock.set_holding(1, &[(20, 13107), (21, 16707)]); // 12.2 with little word order
    let mut port = port(&mock, |s| {
        set_channel(
            s,
            0,
            Channel {
                float32: true,
                ..holding_channel(1, 20)
            },
        );
    });
    assert_close(port.read_inputs()[0], 12.2);
}

#[test]
fn float_channel_with_big_word_order() {
    let mock = Mock::start();
    mock.set_holding(1, &[(20, 16707), (21, 13107)]);
    let mut port = port(&mock, |s| {
        s.order = Order {
            word: WordOrder::Big,
            byte: ByteOrder::Big,
        };
        set_channel(
            s,
            0,
            Channel {
                float32: true,
                ..holding_channel(1, 20)
            },
        );
    });
    assert_close(port.read_inputs()[0], 12.2);
}

#[test]
fn int32_channel_signed_and_unsigned() {
    let mock = Mock::start();
    mock.set_holding(1, &[(30, 62085), (31, 65535)]); // -3451 little word order
    let mut port = port(&mock, |s| {
        set_channel(
            s,
            0,
            Channel {
                int32: true,
                signed: true,
                ..holding_channel(1, 30)
            },
        );
        set_channel(
            s,
            1,
            Channel {
                int32: true,
                signed: false,
                ..holding_channel(1, 30)
            },
        );
    });
    let values = port.read_inputs();
    assert_eq!(values[0], Some(-3451.0));
    assert_eq!(values[1], Some(4_294_963_845.0));
}

#[test]
fn bcd_channels() {
    let mock = Mock::start();
    mock.set_holding(1, &[(40, 0x0234), (41, 0x5678), (42, 0x1234)]);
    let mut port = port(&mock, |s| {
        set_channel(
            s,
            0,
            Channel {
                bcd16: true,
                ..holding_channel(1, 40)
            },
        );
        set_channel(
            s,
            1,
            Channel {
                bcd32: true,
                ..holding_channel(1, 41)
            },
        );
    });
    let values = port.read_inputs();
    assert_eq!(values[0], Some(234.0));
    assert_eq!(values[1], Some(12_345_678.0));
}

#[test]
fn divider_and_fahrenheit_conversion() {
    let mock = Mock::start();
    mock.set_holding(1, &[(50, 2000), (51, 1000)]);
    let mut port = port(&mock, |s| {
        s.display_scale = DisplayScale::Fahrenheit;
        set_channel(
            s,
            0,
            Channel {
                divider: Divider::Tenth,
                mode: ChannelMode::Celsius,
                ..holding_channel(1, 50)
            },
        );
        set_channel(
            s,
            1,
            Channel {
                mode: ChannelMode::Unset,
                ..holding_channel(1, 51)
            },
        );
    });
    let values = port.read_inputs();
    assert_close(values[0], 392.0); // 200.0 C
    assert_eq!(values[1], Some(1000.0), "unset mode is not converted");
}

#[test]
fn fahrenheit_channel_shown_in_celsius() {
    let mock = Mock::start();
    mock.set_holding(1, &[(55, 212)]);
    let mut port = port(&mock, |s| {
        set_channel(
            s,
            0,
            Channel {
                mode: ChannelMode::Fahrenheit,
                ..holding_channel(1, 55)
            },
        );
    });
    assert_close(port.read_inputs()[0], 100.0);
}

#[test]
fn unknown_slave_gives_none_without_comm_error() {
    let mock = Mock::start();
    mock.set_holding(1, &[(10, 1)]);
    let mut port = port(&mock, |s| {
        set_channel(s, 0, holding_channel(1, 10));
        set_channel(s, 1, holding_channel(9, 10)); // slave 9 is not on the bus
    });
    let values = port.read_inputs();
    assert_eq!(values[0], Some(1.0));
    assert_eq!(values[1], None);
    assert_eq!(
        port.comm_error(),
        0,
        "device exceptions are not link errors"
    );
}

#[test]
fn failing_block_aborts_the_rest_of_the_optimizer_pass_like_python() {
    // Artisan's read_active_registers_async raises on the first failed block and stops,
    // so channels whose blocks come later are not cached and read as None.
    let mock = Mock::start();
    mock.set_holding(1, &[(10, 1)]);
    let mut port = port(&mock, |s| {
        set_channel(s, 0, holding_channel(9, 10)); // fails first
        set_channel(s, 1, holding_channel(1, 10));
    });
    let values = port.read_inputs();
    assert_eq!(values[0], None);
    assert_eq!(values[1], None);
}

#[test]
fn input_register_and_coil_functions() {
    let mock = Mock::start();
    mock.set_input(1, &[(5, 77)]);
    {
        let mut state = mock.state();
        state.banks.entry(1).or_insert_with(Bank::new).coils[3] = true;
    }
    let mut port = port(&mock, |s| {
        set_channel(
            s,
            0,
            Channel {
                function: ReadFunction::InputRegisters,
                ..holding_channel(1, 5)
            },
        );
        set_channel(
            s,
            1,
            Channel {
                function: ReadFunction::Coils,
                ..holding_channel(1, 3)
            },
        );
        set_channel(
            s,
            2,
            Channel {
                function: ReadFunction::DiscreteInputs,
                ..holding_channel(1, 3)
            },
        );
    });
    let values = port.read_inputs();
    assert_eq!(values[0], Some(77.0));
    assert_eq!(values[1], Some(1.0));
    assert_eq!(values[2], Some(0.0));
}

// ---------- block optimizer ----------

#[test]
fn optimizer_combines_nearby_registers_into_one_request() {
    let mock = Mock::start();
    mock.set_holding(1, &[(100, 1), (101, 2), (102, 3)]);
    let mut port = port(&mock, |s| {
        set_channel(s, 0, holding_channel(1, 100));
        set_channel(s, 1, holding_channel(1, 101));
        set_channel(s, 2, holding_channel(1, 102));
    });
    mock.clear_log();
    let values = port.read_inputs();
    assert_eq!(&values[..3], &[Some(1.0), Some(2.0), Some(3.0)]);
    assert_eq!(
        mock.read_requests(),
        vec!["1 ReadHoldingRegisters(100, 3)".to_owned()]
    );
}

#[test]
fn optimizer_splits_at_gaps() {
    let mock = Mock::start();
    mock.set_holding(1, &[(100, 1), (200, 2)]);
    let mut port = port(&mock, |s| {
        set_channel(s, 0, holding_channel(1, 100));
        set_channel(s, 1, holding_channel(1, 200));
    });
    mock.clear_log();
    assert_eq!(&port.read_inputs()[..2], &[Some(1.0), Some(2.0)]);
    assert_eq!(
        mock.read_requests(),
        vec![
            "1 ReadHoldingRegisters(100, 1)".to_owned(),
            "1 ReadHoldingRegisters(200, 1)".to_owned()
        ]
    );
}

#[test]
fn float_channel_requests_both_registers_in_one_block() {
    let mock = Mock::start();
    mock.set_holding(1, &[(20, 13107), (21, 16707), (22, 7)]);
    let mut port = port(&mock, |s| {
        set_channel(
            s,
            0,
            Channel {
                float32: true,
                ..holding_channel(1, 20)
            },
        );
        set_channel(s, 1, holding_channel(1, 22));
    });
    mock.clear_log();
    let values = port.read_inputs();
    assert_close(values[0], 12.2);
    assert_eq!(values[1], Some(7.0));
    assert_eq!(
        mock.read_requests(),
        vec!["1 ReadHoldingRegisters(20, 3)".to_owned()]
    );
}

#[test]
fn fetch_max_blocks_merges_up_to_segment_length() {
    let mock = Mock::start();
    mock.set_holding(1, &[(0, 1), (50, 2), (150, 3)]);
    let make = |max: bool| {
        port(&mock, |s| {
            s.fetch_max_blocks = max;
            set_channel(s, 0, holding_channel(1, 0));
            set_channel(s, 1, holding_channel(1, 50));
            set_channel(s, 2, holding_channel(1, 150));
        })
    };
    mock.clear_log();
    let mut min_port = make(false);
    assert_eq!(
        &min_port.read_inputs()[..3],
        &[Some(1.0), Some(2.0), Some(3.0)]
    );
    // min_blocks: gaps between 0, 50 and 150 give three single-register requests
    assert_eq!(mock.read_requests().len(), 3);

    mock.clear_log();
    let mut max_port = make(true);
    assert_eq!(
        &max_port.read_inputs()[..3],
        &[Some(1.0), Some(2.0), Some(3.0)]
    );
    // max_blocks: 0..=99 spans 0 and 50 in one request, 150 needs its own
    assert_eq!(
        mock.read_requests(),
        vec![
            "1 ReadHoldingRegisters(0, 51)".to_owned(),
            "1 ReadHoldingRegisters(150, 1)".to_owned()
        ]
    );
}

#[test]
fn optimizer_off_reads_every_channel_individually() {
    let mock = Mock::start();
    mock.set_holding(1, &[(100, 1), (101, 2)]);
    let mut port = port(&mock, |s| {
        s.optimizer = false;
        set_channel(s, 0, holding_channel(1, 100));
        set_channel(s, 1, holding_channel(1, 101));
    });
    mock.clear_log();
    assert_eq!(&port.read_inputs()[..2], &[Some(1.0), Some(2.0)]);
    assert_eq!(mock.read_requests().len(), 2);
}

#[test]
fn device_exception_on_block_is_not_a_comm_error() {
    let mock = Mock::start();
    mock.set_holding(1, &[(10, 4)]);
    let mut port = port(&mock, |s| {
        set_channel(s, 0, holding_channel(1, 10));
        set_channel(s, 1, holding_channel(9, 10)); // slave 9 answers with an exception
    });
    let values = port.read_inputs();
    assert_eq!(values[0], Some(4.0));
    assert_eq!(values[1], None);
    assert_eq!(port.comm_error(), 0);
}

// ---------- writes ----------

#[test]
fn write_single_register_rounds_half_to_even() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    port.write_single_register(1, 60, 2.5).unwrap();
    assert_eq!(mock.holding(1, 60), 2);
    port.write_single_register(1, 61, 3.5).unwrap();
    assert_eq!(mock.holding(1, 61), 4);
    port.write_register(1, 62, 7.4).unwrap();
    assert_eq!(mock.holding(1, 62), 7);
}

#[test]
fn write_single_register_out_of_range_is_an_error() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    assert!(matches!(
        port.write_single_register(1, 60, 70_000.0),
        Err(Error::OutOfRange { .. })
    ));
}

#[test]
fn write_slave_zero_does_not_touch_the_bus() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    mock.clear_log();
    port.write_single_register(0, 60, 9.0).unwrap();
    port.write_word(0, 60, 9.0).unwrap();
    assert!(mock.log().is_empty());
}

#[test]
fn write_registers_writes_consecutive_words() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    port.write_registers(1, 70, &[1.0, 2.5, 65535.0]).unwrap();
    assert_eq!(mock.holding(1, 70), 1);
    assert_eq!(mock.holding(1, 71), 2);
    assert_eq!(mock.holding(1, 72), 65535);
}

#[test]
fn write_word_uses_word_order() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    port.write_word(1, 50, 12.2).unwrap();
    assert_eq!((mock.holding(1, 50), mock.holding(1, 51)), (13107, 16707));

    let mut big = port_with_order(&mock, WordOrder::Big);
    big.write_word(1, 52, 12.2).unwrap();
    assert_eq!((mock.holding(1, 52), mock.holding(1, 53)), (16707, 13107));
}

fn port_with_order(mock: &Mock, word: WordOrder) -> ModbusPort {
    port(mock, |s| {
        s.order = Order {
            word,
            byte: ByteOrder::Big,
        }
    })
}

#[test]
fn write_long_writes_signed_32_bit() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    port.write_long(1, 60, -3451.0).unwrap();
    assert_eq!((mock.holding(1, 60), mock.holding(1, 61)), (62085, 65535));
}

#[test]
fn write_bcd_packs_digits_and_clamps_negatives_to_zero() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    port.write_bcd(1, 70, 1234.0).unwrap();
    assert_eq!(mock.holding(1, 70), 0x1234);
    port.write_bcd(1, 70, -5.0).unwrap();
    assert_eq!(mock.holding(1, 70), 0);
    assert!(matches!(
        port.write_bcd(1, 70, 10_000.0),
        Err(Error::OutOfRange { .. })
    ));
}

#[test]
fn write_coil_and_coils() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    port.write_coil(1, 7, true).unwrap();
    assert!(mock.coil(1, 7));
    port.write_coils(1, 10, &[true, false, true]).unwrap();
    assert!(mock.coil(1, 10) && !mock.coil(1, 11) && mock.coil(1, 12));
}

#[test]
fn mask_write_and_local_mask_write() {
    let mock = Mock::start();
    mock.set_holding(1, &[(80, 0x00F0), (81, 0x00F0)]);
    let mut port = port(&mock, |_| {});
    port.mask_write_register(1, 80, 0xFF0F, 0x0030).unwrap();
    assert_eq!(mock.holding(1, 80), 0x0030);
    port.local_mask_write_register(1, 81, 0xFF0F, 0x0030, 240.0)
        .unwrap();
    assert_eq!(mock.holding(1, 81), 0x0030);
}

#[test]
fn set_target_respects_multiplier_and_write_mode() {
    let mock = Mock::start();
    let mut port = port(&mock, |s| {
        s.pid = PidSettings {
            device_id: 1,
            sv_register: 90,
            sv_multiplier: Multiplier::X10,
            ..PidSettings::default()
        };
    });
    port.set_target(25.5).unwrap();
    assert_eq!(mock.holding(1, 90), 255);

    let mut long = port_with_pid(&mock, SvWrite::Long, Multiplier::X100, 91);
    long.set_target(25.5).unwrap();
    assert_eq!((mock.holding(1, 91), mock.holding(1, 92)), (2550, 0));

    let mut float = port_with_pid(&mock, SvWrite::Float, Multiplier::X1, 93);
    float.set_target(1.5).unwrap();
    // little word order: register 93 holds the low word, 94 the high word
    let bits = (u32::from(mock.holding(1, 94)) << 16) | u32::from(mock.holding(1, 93));
    assert_eq!(bits, 1.5f32.to_bits());
}

fn port_with_pid(
    mock: &Mock,
    sv_write: SvWrite,
    multiplier: Multiplier,
    sv_register: u16,
) -> ModbusPort {
    port(mock, |s| {
        s.pid = PidSettings {
            device_id: 1,
            sv_register,
            sv_multiplier: multiplier,
            sv_write,
            ..PidSettings::default()
        };
    })
}

#[test]
fn set_pid_writes_terms_and_skips_when_unset() {
    let mock = Mock::start();
    let mut pid_port = port(&mock, |s| {
        s.pid = PidSettings {
            device_id: 1,
            p_register: 100,
            i_register: 101,
            d_register: 102,
            pid_multiplier: Multiplier::X10,
            ..PidSettings::default()
        };
    });
    pid_port.set_pid(1.25, 2.0, 0.5).unwrap();
    // 1.25 * 10 = 12.5 rounds half to even to 12, as Python's round() does
    assert_eq!(
        (
            mock.holding(1, 100),
            mock.holding(1, 101),
            mock.holding(1, 102)
        ),
        (12, 20, 5)
    );

    mock.clear_log();
    let mut unset = port(&mock, |s| s.pid.device_id = 1);
    unset.set_pid(1.0, 1.0, 1.0).unwrap();
    assert!(mock.log().is_empty());
}

// ---------- connection handling ----------

#[test]
fn reconnects_after_disconnect() {
    let mock = Mock::start();
    mock.set_holding(1, &[(10, 42)]);
    let mut port = port(&mock, |s| set_channel(s, 0, holding_channel(1, 10)));
    assert_eq!(port.read_inputs()[0], Some(42.0));
    assert!(port.is_connected());
    port.disconnect();
    assert!(!port.is_connected());
    assert_eq!(port.read_inputs()[0], Some(42.0));
    assert!(port.is_connected());
}

#[test]
fn connect_failure_is_reported_and_not_a_comm_error() {
    // a port that was just released by the OS: nothing listens there
    let closed = StdTcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut settings = Settings {
        comm: CommType::Tcp,
        tcp: TcpSettings {
            host: closed.ip().to_string(),
            port: closed.port(),
            connect_delay: Duration::ZERO,
            ..TcpSettings::default()
        },
        ..Settings::default()
    };
    settings.channels[0] = holding_channel(1, 10);
    let mut port = ModbusPort::new(settings);
    assert!(matches!(port.connect(), Err(Error::Connect(_))));
    assert_eq!(port.read_inputs()[0], None);
    assert_eq!(port.comm_error(), 0);
    assert!(!port.is_connected());
}

#[test]
fn link_errors_accumulate_then_disconnect() {
    // a listener that accepts and immediately closes every connection
    let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            drop(stream);
        }
    });
    let mut settings = Settings {
        comm: CommType::Tcp,
        tcp: TcpSettings {
            host: addr.ip().to_string(),
            port: addr.port(),
            connect_delay: Duration::ZERO,
            retries: 0,
            ..TcpSettings::default()
        },
        acceptable_errors: 3,
        ..Settings::default()
    };
    settings.channels[0] = holding_channel(1, 10);
    let mut port = ModbusPort::new(settings);

    for _ in 0..3 {
        assert_eq!(port.read_inputs()[0], None);
        assert!(
            port.is_connected(),
            "errors within the tolerance keep the link"
        );
    }
    assert_eq!(port.read_inputs()[0], None);
    assert_eq!(port.comm_error(), 4);
    assert!(
        !port.is_connected(),
        "more errors than acceptable_errors drop the link"
    );
}

#[test]
fn ascii_comm_type_is_unsupported() {
    let mut settings = Settings {
        comm: CommType::SerialAscii,
        ..Settings::default()
    };
    settings.channels[0] = holding_channel(1, 10);
    let mut port = ModbusPort::new(settings);
    assert!(matches!(port.connect(), Err(Error::Unsupported(_))));
    assert_eq!(port.read_inputs()[0], None);
}

#[test]
fn io_error_type_is_preserved_for_link_errors() {
    let err = Error::Transport(io::Error::from(io::ErrorKind::TimedOut));
    assert!(err.is_link_error());
    assert!(!Error::Exception(ExceptionCode::IllegalDataAddress).is_link_error());
}

#[cfg(feature = "rtu")]
#[test]
fn rtu_without_device_is_a_connect_error() {
    let mut settings = Settings {
        comm: CommType::SerialRtu,
        serial: artisan_modbus::SerialSettings {
            port: "/nonexistent/artisan-test-port".to_owned(),
            connect_delay: Duration::ZERO,
            ..artisan_modbus::SerialSettings::default()
        },
        ..Settings::default()
    };
    settings.channels[0] = holding_channel(1, 10);
    let mut port = ModbusPort::new(settings);
    assert!(matches!(port.connect(), Err(Error::Connect(_))));
    assert_eq!(port.read_inputs()[0], None);
}

#[test]
fn settings_round_trip_through_accessors() {
    let mock = Mock::start();
    let mut port = port(&mock, |_| {});
    assert_eq!(port.settings().comm, CommType::Tcp);
    let mut next = port.settings().clone();
    next.optimizer = false;
    port.set_settings(next);
    assert!(!port.settings().optimizer);
}

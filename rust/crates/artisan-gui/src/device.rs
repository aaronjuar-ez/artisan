//! Where readings come from. A simulator replays a profile file in the calling thread. A
//! serial meter runs on a worker thread, because its reads block for up to the transport timeout.
//! The worker hands samples to the recorder through [`ChannelDevice`], so the UI thread only
//! ever waits on a channel.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use artisan_devices::clock::Clock;
use artisan_devices::hottop::{HottopDevice, HottopSettings};
use artisan_devices::serial::{SerialSettings, SerialTransport};
use artisan_devices::simulator::{SimulatorDevice, SimulatorProfile};
use artisan_devices::transport::TransportError;
use artisan_devices::{Device, DeviceError, Sample};
use artisan_profile::Profile;
use artisan_serial_devices::fuji::{PidModel, PidUnit};
use artisan_serial_devices::fuji_rampsoak::SetRs;
use artisan_serial_devices::{delta, device_for_id_with, fuji, line_settings, DeviceOptions, PidSource};

/// How long the worker waits for a command while disconnected.
const IDLE_POLL: Duration = Duration::from_millis(50);

/// The configured reading source.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Replays a `.alog` or `.json` profile at `speed` times real time (1, 2, 4 or 8).
    Simulator { profile: PathBuf, speed: f64 },
    /// A serial meter by registry id on a port path. `station` is the unit number of a Fuji or
    /// Delta PID, and is ignored by other meters.
    Serial { id: u16, port: String, station: u8 },
}

/// A device ready for a recorder, with the time between readings in wall-clock seconds.
pub struct Built {
    pub device: Box<dyn Device>,
    pub period: Duration,
    /// Sampling interval for the recorder's settings, in seconds.
    pub interval: f64,
    /// Where the software PID's output goes for this source.
    pub output: Output,
}

/// A value the software PID sends to hardware. The worker thread that owns the device applies it.
#[derive(Debug, Clone, PartialEq)]
pub enum Write {
    /// Heater duty in percent.
    Duty(f64),
    /// Setpoint for a controller that runs its own PID.
    Sv(f64),
    /// A background `SETRS` command: the Fuji's ramp/soak segments, then ramp/soak on. Parsed on
    /// the UI thread; the Fuji worker plans it against its own segment cache.
    RampSoak(SetRs),
}

/// What a device takes from the PID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    Duty,
    Sv,
}

/// Writes queued by the UI thread for the worker, and errors the worker reports back. Both sides
/// lock only briefly, so the UI never waits on a serial read.
#[derive(Debug, Default)]
pub struct Outbox {
    writes: Mutex<Vec<Write>>,
    errors: Mutex<Vec<String>>,
}

impl Outbox {
    /// Queues a write for the next device read.
    pub fn push(&self, write: Write) {
        lock(&self.writes).push(write);
    }

    /// Errors reported since the last call, oldest first.
    pub fn take_errors(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.errors))
    }

    /// Writes queued since the last call, oldest first. The device takes them on its next read.
    pub fn take_writes(&self) -> Vec<Write> {
        std::mem::take(&mut *lock(&self.writes))
    }

    fn report(&self, error: String) {
        lock(&self.errors).push(error);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the software PID's output goes.
#[derive(Debug, Clone)]
pub enum Output {
    /// A device that takes the PID output through `outbox` on its worker thread.
    Device { outbox: Arc<Outbox>, takes: Takes },
    /// A device with no PID output: the simulator (its readings are replayed and do not respond to
    /// the heater) and meters that are not PIDs. The duty is still shown, and the PID says so once
    /// when it is switched on.
    Unsupported,
}

/// A device that can take PID output on its own thread.
pub trait Actuator: Device {
    /// Applies one write. An error is reported to the UI and does not stop the reads.
    fn actuate(&mut self, write: Write) -> Result<(), String>;
}

impl Actuator for HottopDevice {
    /// Sets the heater to the duty. Control must be taken first, which needs BT below the Hottop's
    /// cutoff; a zero duty is accepted without control, since the heater is already off then.
    fn actuate(&mut self, write: Write) -> Result<(), String> {
        let Write::Duty(duty) = write else {
            return Err("Hottop takes a heater duty, not an SV".to_owned());
        };
        let heater = duty.round().clamp(0.0, 100.0) as i32;
        if !self.has_control() && !self.take_control() {
            return if heater == 0 {
                Ok(())
            } else {
                Err("Hottop heater control needs BT below its cutoff".to_owned())
            };
        }
        self.set_hottop(&HottopSettings { heater: Some(heater), ..HottopSettings::default() });
        Ok(())
    }
}

impl Actuator for fuji::FujiDevice {
    /// Writes the setpoint to the controller and checks its echo, or runs a background SETRS
    /// (segments and ramp/soak on).
    fn actuate(&mut self, write: Write) -> Result<(), String> {
        match write {
            Write::Sv(sv) => match self.set_sv(sv) {
                Ok(true) => Ok(()),
                Ok(false) => Err(format!("Fuji did not confirm SV {sv:.1}")),
                Err(e) => Err(e.to_string()),
            },
            Write::RampSoak(command) => self.replay_setrs(&command),
            Write::Duty(_) => Err("Fuji takes an SV, not a duty".to_owned()),
        }
    }
}

/// A device whose PID writes are applied in its reads, so they run on the thread that owns it.
pub struct Actuated<D: Actuator> {
    device: D,
    outbox: Arc<Outbox>,
}

impl<D: Actuator> Actuated<D> {
    pub fn new(device: D, outbox: Arc<Outbox>) -> Self {
        Self { device, outbox }
    }
}

impl<D: Actuator> Device for Actuated<D> {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.device.connect()
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        for write in self.outbox.take_writes() {
            if let Err(e) = self.device.actuate(write) {
                self.outbox.report(e);
            }
        }
        self.device.read()
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.device.disconnect()
    }

    fn send_command(&mut self, command: artisan_devices::Command) -> Result<(), DeviceError> {
        self.device.send_command(command)
    }
}

/// Builds the device for `source`. `clock` drives the simulator; serial devices use the system
/// time through the recorder.
pub fn build(source: &Source, clock: Box<dyn Clock>) -> Result<Built, String> {
    match source {
        Source::Simulator { profile, speed } => {
            let profile_data = Profile::load(profile)
                .map_err(|e| format!("Could not open {}: {e}", profile.display()))?;
            let sim = simulator_profile(&profile_data);
            if sim.temp2.is_empty() {
                return Err(format!("{} has no bean temperature readings", profile.display()));
            }
            let interval = profile_data.f64_field("samplinginterval").filter(|v| *v > 0.0).unwrap_or(1.0);
            let device = SimulatorDevice::new(&sim, clock, *speed).map_err(|e| e.to_string())?;
            Ok(Built {
                device: Box::new(device),
                period: Duration::from_secs_f64(interval / speed),
                interval,
                output: Output::Unsupported,
            })
        }
        Source::Serial { id, port, station } => {
            let (inner, output) = serial_device(*id, port, *station, clock)?;
            let interval = 1.0;
            Ok(Built {
                device: Box::new(ChannelDevice::spawn(inner, Duration::from_secs_f64(interval))),
                period: Duration::from_secs_f64(interval),
                interval,
                output,
            })
        }
    }
}

/// Hottop BT/ET (device 53). The Hottop registry entry has no line settings in the serial crate;
/// Artisan's Hottop uses 9600 8N1 (`hottop.py`).
pub const HOTTOP_ID: u16 = 53;
const HOTTOP_BAUD: u32 = 9600;

/// The device for a serial meter id, with where its PID output goes.
fn serial_device(id: u16, port: &str, station: u8, clock: Box<dyn Clock>) -> Result<(Box<dyn Device>, Output), String> {
    match id {
        HOTTOP_ID => {
            let settings = SerialSettings::new(port, HOTTOP_BAUD);
            let outbox = Arc::new(Outbox::default());
            let device = HottopDevice::new(Box::new(SerialTransport::new(settings)), clock);
            let output = Output::Device { outbox: Arc::clone(&outbox), takes: Takes::Duty };
            Ok((Box::new(Actuated::new(device, outbox)), output))
        }
        fuji::DEVICE_ID => {
            let line = line_settings(id).ok_or_else(|| format!("No serial settings for device {id}"))?;
            let settings = line
                .serial_settings(port.to_owned())
                .ok_or_else(|| format!("Bad serial settings for device {id}"))?;
            let options = serial_options(id, station);
            let PidSource::Fuji(control) = options.control else {
                return Err(format!("No driver for device {id}"));
            };
            let mut device = fuji::FujiDevice::new(Box::new(SerialTransport::new(settings)), control);
            if let Some(PidSource::Fuji(bt)) = options.bt {
                device = device.with_bt(bt);
            }
            let outbox = Arc::new(Outbox::default());
            let output = Output::Device { outbox: Arc::clone(&outbox), takes: Takes::Sv };
            Ok((Box::new(Actuated::new(device, outbox)), output))
        }
        _ => {
            let line = line_settings(id).ok_or_else(|| format!("No serial settings for device {id}"))?;
            // The line's own data bits, parity and stop bits, as Python sets them for the device.
            let settings = line
                .serial_settings(port.to_owned())
                .ok_or_else(|| format!("Bad serial settings for device {id}"))?;
            let inner = device_for_id_with(id, Box::new(SerialTransport::new(settings)), &serial_options(id, station))
                .ok_or_else(|| format!("No driver for device {id}"))?;
            Ok((inner, Output::Unsupported))
        }
    }
}

/// Controller choices for a serial device. Fuji (0) and Delta DTA (26) read their temperature from
/// the unit at `station`. Other meters ignore the options.
pub fn serial_options(id: u16, station: u8) -> DeviceOptions {
    match id {
        delta::DEVICE_ID => DeviceOptions::dta(station),
        fuji::DEVICE_ID => DeviceOptions {
            control: PidSource::Fuji(PidUnit { model: PidModel::Pxg4, station }),
            ..DeviceOptions::default()
        },
        _ => DeviceOptions::default(),
    }
}

/// Whether a device id needs a station number (a Fuji or Delta PID).
pub fn needs_station(id: u16) -> bool {
    matches!(id, fuji::DEVICE_ID | delta::DEVICE_ID)
}

/// Converts a loaded profile into the simulator's input. Extra channels are not replayed.
pub fn simulator_profile(p: &Profile) -> SimulatorProfile {
    SimulatorProfile {
        timex: p.timex(),
        temp1: p.temp1(),
        temp2: p.temp2(),
        extra_timex: Vec::new(),
        extra_temp1: Vec::new(),
        extra_temp2: Vec::new(),
    }
}

/// Speeds offered for the simulator.
pub const SPEEDS: [f64; 4] = [1.0, 2.0, 4.0, 8.0];

enum Cmd {
    Connect,
    Disconnect,
}

/// A [`Device`] whose readings are produced by a worker thread. `connect` and `disconnect`
/// return at once; a failed connect shows up as an error from the next `read`.
pub struct ChannelDevice {
    cmd: Sender<Cmd>,
    out: Receiver<Result<Sample, DeviceError>>,
}

impl ChannelDevice {
    /// Starts the worker. It reads `inner` once every `pace` while connected.
    pub fn spawn(inner: Box<dyn Device>, pace: Duration) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel();
        thread::Builder::new()
            .name("artisan-device".into())
            .spawn(move || run_worker(inner, pace, &cmd_rx, &out_tx))
            .expect("spawning the device thread");
        Self { cmd: cmd_tx, out: out_rx }
    }
}

fn run_worker(
    mut device: Box<dyn Device>,
    pace: Duration,
    cmds: &Receiver<Cmd>,
    out: &Sender<Result<Sample, DeviceError>>,
) {
    let mut connected = false;
    let mut due = Instant::now();
    loop {
        let wait = if connected { due.saturating_duration_since(Instant::now()) } else { IDLE_POLL };
        match cmds.recv_timeout(wait) {
            Ok(Cmd::Connect) => {
                connected = match device.connect() {
                    Ok(()) => true,
                    Err(e) => {
                        let _ = out.send(Err(e));
                        false
                    }
                };
                due = Instant::now();
            }
            Ok(Cmd::Disconnect) => {
                let _ = device.disconnect();
                connected = false;
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = device.disconnect();
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if connected && Instant::now() >= due {
            due = Instant::now() + pace;
            if out.send(device.read()).is_err() {
                return;
            }
        }
    }
}

impl Device for ChannelDevice {
    fn connect(&mut self) -> Result<(), DeviceError> {
        self.cmd.send(Cmd::Connect).map_err(|_| DeviceError::NotConnected)
    }

    fn read(&mut self) -> Result<Sample, DeviceError> {
        match self.out.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => Err(DeviceError::Transport(TransportError::Timeout)),
            Err(TryRecvError::Disconnected) => Err(DeviceError::Transport(TransportError::Closed)),
        }
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        let _ = self.cmd.send(Cmd::Disconnect);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns one numbered sample per read.
    struct Counter {
        n: f64,
        connected: bool,
    }

    impl Device for Counter {
        fn connect(&mut self) -> Result<(), DeviceError> {
            self.connected = true;
            Ok(())
        }
        fn read(&mut self) -> Result<Sample, DeviceError> {
            if !self.connected {
                return Err(DeviceError::NotConnected);
            }
            self.n += 1.0;
            Ok(Sample { time: Some(self.n), et: Some(200.0), bt: Some(100.0), extra: vec![] })
        }
        fn disconnect(&mut self) -> Result<(), DeviceError> {
            self.connected = false;
            Ok(())
        }
    }

    #[test]
    fn read_before_connect_times_out() {
        let mut dev = ChannelDevice::spawn(Box::new(Counter { n: 0.0, connected: false }), Duration::from_millis(5));
        assert!(matches!(dev.read(), Err(DeviceError::Transport(TransportError::Timeout))));
    }

    #[test]
    fn worker_delivers_paced_samples_after_connect() {
        let mut dev = ChannelDevice::spawn(Box::new(Counter { n: 0.0, connected: false }), Duration::from_millis(5));
        dev.connect().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let first = loop {
            match dev.read() {
                Ok(sample) => break sample,
                Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(2)),
                Err(e) => panic!("no sample: {e}"),
            }
        };
        assert_eq!(first.bt, Some(100.0));
        dev.disconnect().unwrap();
    }

}

#[cfg(test)]
mod serial_tests {
    use super::*;
    use artisan_devices::clock::ManualClock;
    use artisan_devices::serial::{DataBits, Parity};

    #[test]
    fn each_meter_opens_with_its_own_line_settings() {
        // Fuji (0) is 8O1 at 9600 baud, and a 7-bit meter (2) is 7E1. Neither is 8N1.
        let fuji = line_settings(0).unwrap().serial_settings("/dev/ttyUSB0").unwrap();
        assert_eq!((fuji.baud_rate, fuji.parity), (9600, Parity::Odd));
        assert_eq!(fuji.data_bits, DataBits::from_count(8).unwrap());
        let seven = line_settings(2).unwrap().serial_settings("/dev/ttyUSB0").unwrap();
        assert_eq!(seven.parity, Parity::Even);
        assert_eq!(seven.data_bits, DataBits::from_count(7).unwrap());
        assert_eq!(seven.port, "/dev/ttyUSB0");
    }

    #[test]
    fn fuji_and_delta_take_their_station() {
        let fuji = serial_options(fuji::DEVICE_ID, 5);
        assert_eq!(fuji.control, PidSource::Fuji(PidUnit { model: PidModel::Pxg4, station: 5 }));
        assert_eq!(fuji.bt, DeviceOptions::default().bt);
        assert_eq!(serial_options(delta::DEVICE_ID, 5), DeviceOptions::dta(5));
        assert_eq!(serial_options(19, 5), DeviceOptions::default());
    }

    #[test]
    fn only_fuji_and_delta_need_a_station() {
        assert!(needs_station(0));
        assert!(needs_station(26));
        assert!(!needs_station(19));
    }

    #[test]
    fn fuji_and_delta_sources_build_without_a_port_open() {
        for id in [0, 26] {
            let source = Source::Serial { id, port: "/nonexistent/tty".into(), station: 1 };
            assert!(build(&source, Box::new(ManualClock::new())).is_ok(), "device {id}");
        }
    }

    #[test]
    fn hottop_and_fuji_take_pid_output_and_other_meters_do_not() {
        let output = |id| {
            build(&Source::Serial { id, port: "/nonexistent/tty".into(), station: 1 }, Box::new(ManualClock::new()))
                .unwrap()
                .output
        };
        assert!(matches!(output(53), Output::Device { takes: Takes::Duty, .. }));
        assert!(matches!(output(0), Output::Device { takes: Takes::Sv, .. }));
        assert!(matches!(output(26), Output::Unsupported), "Delta has no SV write");
        assert!(matches!(output(19), Output::Unsupported));
    }

    /// Records every write it applies, and rejects an SV of zero.
    struct Actuator {
        applied: Arc<Mutex<Vec<Write>>>,
    }

    impl Device for Actuator {
        fn connect(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
        fn read(&mut self) -> Result<Sample, DeviceError> {
            Ok(Sample::default())
        }
        fn disconnect(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
    }

    impl super::Actuator for Actuator {
        fn actuate(&mut self, write: Write) -> Result<(), String> {
            if write == Write::Sv(0.0) {
                return Err("zero SV".to_owned());
            }
            self.applied.lock().unwrap().push(write);
            Ok(())
        }
    }

    #[test]
    fn queued_writes_are_applied_on_the_next_read_and_errors_come_back() {
        let applied = Arc::new(Mutex::new(Vec::new()));
        let outbox = Arc::new(Outbox::default());
        let mut device = Actuated::new(Actuator { applied: Arc::clone(&applied) }, Arc::clone(&outbox));
        outbox.push(Write::Sv(0.0));
        outbox.push(Write::Duty(12.0));
        assert!(applied.lock().unwrap().is_empty(), "nothing is written until the device reads");
        device.read().unwrap();
        assert_eq!(*applied.lock().unwrap(), vec![Write::Duty(12.0)]);
        assert_eq!(outbox.take_errors(), vec!["zero SV".to_owned()]);
        assert!(outbox.take_errors().is_empty());
    }

    #[test]
    fn fuji_worker_sends_a_background_setrs_as_segments_then_switch_on() {
        use artisan_devices::mock::MockTransport;
        use artisan_serial_devices::fuji_rampsoak::parse;
        use artisan_serial_devices::fuji::message2send;
        let transport = MockTransport::new();
        let pxg4 = PidUnit { model: PidModel::Pxg4, station: 1 };
        let mut fuji = fuji::FujiDevice::new(Box::new(transport.clone()), pxg4)
            .with_gap(Duration::ZERO)
            .with_write_pause(Duration::ZERO);
        // Nothing answers, so the writes are reported, but every frame is still sent in order.
        let command = parse("SETRS::280.0::3::0").unwrap();
        assert!(super::Actuator::actuate(&mut fuji, Write::RampSoak(command)).is_err());
        let expected: Vec<u8> = [
            message2send(1, 6, 41_581, 2_800).unwrap(),
            message2send(1, 6, 41_582, 3).unwrap(),
            message2send(1, 6, 41_583, 0).unwrap(),
            message2send(1, 6, 41_082, 1).unwrap(),
        ]
        .concat();
        assert_eq!(transport.written(), expected);
    }

    #[test]
    fn hottop_heater_needs_control_and_fuji_takes_no_duty() {
        use artisan_devices::mock::MockTransport;
        let mut hottop = HottopDevice::new(Box::new(MockTransport::new()), Box::new(ManualClock::new()));
        assert_eq!(super::Actuator::actuate(&mut hottop, Write::Duty(0.0)), Ok(()));
        assert!(super::Actuator::actuate(&mut hottop, Write::Duty(40.0)).is_err(), "no BT, no control");
        assert!(super::Actuator::actuate(&mut hottop, Write::Sv(150.0)).is_err());
        let mut fuji = fuji::FujiDevice::new(Box::new(MockTransport::new()), PidUnit { model: PidModel::Pxg4, station: 1 });
        assert!(super::Actuator::actuate(&mut fuji, Write::Duty(10.0)).is_err());
    }
}

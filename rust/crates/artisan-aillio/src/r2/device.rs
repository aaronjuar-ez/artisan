//! Aillio Bullet R2 driver: the I/O half. Generic over a [`UsbLink`], so tests run
//! against [`crate::link::mock::MockLink`].

use std::collections::VecDeque;

use artisan_devices::{Device, DeviceError, Sample};

use super::protocol::{
    self as p, cmd, prepare_command, state, FanFrame, Frame, PowerFrame, Request,
    TemperatureFrame, FRAME_SIZE,
};
use crate::clamp_truncated;
use crate::link::UsbLink;
use crate::CommandError;

/// The last frames received, plus the setpoints the driver has changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    /// Latest `0xA0` frame. Its `heater`, `fan` and `drum` are the setpoints.
    pub temperature: TemperatureFrame,
    /// Latest `0xA1` frame.
    pub fan: FanFrame,
    /// Latest `0xA2` frame.
    pub power: PowerFrame,
    /// Label for the state in the latest temperature frame.
    pub state_str: String,
}

/// An Aillio Bullet R2 on a [`UsbLink`].
///
/// Call [`Device::connect`] once the link is open (it finds the bulk endpoints), then
/// [`Device::read`] or [`R2::poll`] regularly. The roaster streams frames, so each poll
/// reads one frame. Control methods queue CRC-framed packets, and the next poll sends
/// one of them.
pub struct R2<L: UsbLink> {
    link: L,
    connected: bool,
    /// Bulk `(out, in)` endpoints, set by `connect`.
    endpoints: (u8, u8),
    snapshot: Snapshot,
    /// True once a temperature frame has been seen.
    temperature_seen: bool,
    pending: VecDeque<Vec<u8>>,
}

impl<L: UsbLink> R2<L> {
    /// Wraps an open link. Nothing is read or sent until [`Device::connect`].
    pub fn new(link: L) -> Self {
        Self {
            link,
            connected: false,
            endpoints: (0, 0),
            snapshot: Snapshot::default(),
            temperature_seen: false,
            pending: VecDeque::new(),
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    /// Current roaster state code (see [`state`]).
    pub fn state(&self) -> u8 {
        self.snapshot.temperature.state
    }

    /// One worker cycle: read one frame and apply it, then send one queued command.
    /// As in the Python worker, a failed read skips the command for this cycle.
    pub fn poll(&mut self) -> Result<(), DeviceError> {
        if !self.connected {
            return Err(DeviceError::NotConnected);
        }
        let frame = self.link.read(self.endpoints.1, FRAME_SIZE)?;
        if let Some(decoded) = p::parse_frame(&frame) {
            self.apply(decoded);
        }
        if let Some(command) = self.pending.pop_front() {
            self.link.write(self.endpoints.0, &command)?;
        }
        Ok(())
    }

    /// Moves the heater setpoint (0..=14). At most nine steps are queued per call,
    /// as in the Python driver.
    pub fn set_heater(&mut self, value: f64) {
        let target = clamp_truncated(value, 0, 14);
        let current = i64::from(self.snapshot.temperature.heater);
        let steps = (current - target).abs().min(9);
        if steps == 0 {
            return;
        }
        let command = if current > target {
            cmd::HEATER_DECR
        } else {
            cmd::HEATER_INCR
        };
        self.queue_repeated(&prepare_command(&command), steps);
        self.snapshot.temperature.heater = target as u8;
    }

    /// Moves the fan setpoint (1..=12). At most eleven steps are queued per call.
    pub fn set_fan(&mut self, value: f64) {
        let target = clamp_truncated(value, 1, 12);
        let current = i64::from(self.snapshot.temperature.fan);
        let steps = (current - target).abs().min(11);
        if steps == 0 {
            return;
        }
        let command = if current > target {
            cmd::FAN_DECR
        } else {
            cmd::FAN_INCR
        };
        self.queue_repeated(&prepare_command(&command), steps);
        self.snapshot.temperature.fan = target as u8;
    }

    /// Moves the drum setpoint (1..=9). At most nine steps are queued per call.
    pub fn set_drum(&mut self, value: f64) {
        let target = clamp_truncated(value, 1, 9);
        let current = i64::from(self.snapshot.temperature.drum);
        let steps = (current - target).abs().min(9);
        if steps == 0 {
            return;
        }
        let command = if current > target {
            cmd::DRUM_DECR
        } else {
            cmd::DRUM_INCR
        };
        self.queue_repeated(&prepare_command(&command), steps);
        self.snapshot.temperature.drum = target as u8;
    }

    /// Sets the preheat temperature in degrees C. The range check is the caller's
    /// job here; [`R2::send_json`] applies it.
    pub fn set_preheat(&mut self, temp: u16) {
        self.queue(prepare_command(&cmd::preheat(temp)));
    }

    /// Presses PRS, the button that steps the roaster through its states.
    pub fn prs(&mut self) {
        self.queue(prepare_command(&cmd::PRS));
    }

    /// Presses PRS as many times as the state sequence needs to reach `target`.
    pub fn set_state(&mut self, target: u8) {
        let presses = p::prs_presses(self.state(), target);
        for _ in 0..presses {
            self.prs();
        }
    }

    /// Starts roasting from preheat or ready: sets drum 5, fan 2, heater 2, presses to
    /// roasting, then sets the same values again.
    pub fn start(&mut self) -> Result<(), CommandError> {
        if !matches!(self.state(), state::PH | state::CHARGE) {
            return Err(CommandError::WrongState(
                "machine must be in PH or ready state to start preheat",
            ));
        }
        self.set_drum(5.0);
        self.set_fan(2.0);
        self.set_heater(2.0);
        self.set_state(state::ROASTING);
        self.set_drum(5.0);
        self.set_fan(2.0);
        self.set_heater(2.0);
        Ok(())
    }

    /// Starts preheat from OFF.
    pub fn do_preheat(&mut self) -> Result<(), CommandError> {
        if self.state() != state::OFF {
            return Err(CommandError::WrongState(
                "machine must be in OFF state to start preheat",
            ));
        }
        self.set_state(state::PH);
        Ok(())
    }

    /// Ends the roast (drop) from ROASTING into cooldown.
    pub fn drop_roast(&mut self) -> Result<(), CommandError> {
        if self.state() != state::ROASTING {
            return Err(CommandError::WrongState(
                "machine must be in ROASTING state to drop",
            ));
        }
        self.set_state(state::COOLDOWN);
        Ok(())
    }

    /// Stops cooling and returns to OFF. From states outside the PRS sequence (such as
    /// COOLING) no button press is queued, as in Python.
    pub fn cool_end(&mut self) -> Result<(), CommandError> {
        if !matches!(self.state(), state::COOLING | state::COOLDOWN) {
            return Err(CommandError::WrongState(
                "machine must be in COOLING or COOLDOWN state to stop",
            ));
        }
        self.set_state(state::OFF);
        Ok(())
    }

    /// Runs one JSON text command (see [`p::parse_command`]), checking the ranges the
    /// Python driver checks: preheat 20..=350, fan 1..=12, heater 0..=14, drum 1..=9.
    pub fn send_json(&mut self, text: &str) -> Result<(), CommandError> {
        match p::parse_command(text)? {
            Request::Prs => {
                self.prs();
                Ok(())
            }
            Request::Start => self.start(),
            Request::DoPreheat => self.do_preheat(),
            Request::Drop => self.drop_roast(),
            Request::CoolEnd => self.cool_end(),
            Request::Preheat(temp) => {
                let temp = in_range("preheat", temp, 20, 350)?;
                self.set_preheat(temp as u16);
                Ok(())
            }
            Request::Fan(value) => {
                self.set_fan(in_range("fan", value, 1, 12)? as f64);
                Ok(())
            }
            Request::Heater(value) => {
                self.set_heater(in_range("heater", value, 0, 14)? as f64);
                Ok(())
            }
            Request::Drum(value) => {
                self.set_drum(in_range("drum", value, 1, 9)? as f64);
                Ok(())
            }
            Request::Ignored => Ok(()),
            Request::Unknown(name) => Err(CommandError::Unknown(name)),
        }
    }

    fn queue(&mut self, packet: Vec<u8>) {
        if self.connected {
            self.pending.push_back(packet);
        }
    }

    fn queue_repeated(&mut self, packet: &[u8], times: i64) {
        for _ in 0..times {
            self.queue(packet.to_vec());
        }
    }

    fn apply(&mut self, frame: Frame) {
        match frame {
            Frame::Temperature(temperature) => {
                self.snapshot.state_str = p::state_label(temperature.state);
                self.snapshot.temperature = temperature;
                self.temperature_seen = true;
            }
            Frame::Fan(fan) => self.snapshot.fan = fan,
            Frame::Power(power) => self.snapshot.power = power,
            Frame::Other(_) => {}
        }
    }

    fn sample(&self) -> Sample {
        if !self.temperature_seen {
            return Sample::default();
        }
        Sample {
            time: None,
            // Python maps device 176 to (DT, BT): bean probe in the ET slot.
            et: Some(self.snapshot.temperature.bean_probe_temp),
            bt: Some(self.snapshot.temperature.ibts_bean_temp),
            extra: Vec::new(),
        }
    }
}

/// Returns `value` if it is in `min..=max`, else the out-of-range error for `command`.
fn in_range(command: &'static str, value: i64, min: i64, max: i64) -> Result<i64, CommandError> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(CommandError::OutOfRange {
            command,
            value,
            min,
            max,
        })
    }
}

impl<L: UsbLink> Device for R2<L> {
    /// Finds the bulk endpoints on the claimed interface. The link must already be open.
    fn connect(&mut self) -> Result<(), DeviceError> {
        if self.connected {
            return Ok(());
        }
        let (out, input) = self
            .link
            .bulk_endpoints()
            .ok_or(DeviceError::Config("bulk endpoints not found on Aillio R2"))?;
        self.endpoints = (out, input);
        self.connected = true;
        Ok(())
    }

    /// Polls once, then returns the latest reading. `None` for BT and ET until the
    /// first temperature frame.
    fn read(&mut self) -> Result<Sample, DeviceError> {
        self.poll()?;
        Ok(self.sample())
    }

    fn disconnect(&mut self) -> Result<(), DeviceError> {
        self.connected = false;
        self.pending.clear();
        self.link.close().map_err(DeviceError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::mock::MockLink;
    use crate::link::UsbError;
    use crate::r2::protocol::tests::{frame, put};
    use crate::r2::protocol::FRAME_FAN;
    use artisan_devices::TransportError;

    const OUT: u8 = 0x02;
    const IN: u8 = 0x82;

    /// A connected driver with its writes cleared.
    fn connected() -> (R2<MockLink>, MockLink) {
        let link = MockLink::with_endpoints(OUT, IN);
        let mut r2 = R2::new(link.clone());
        r2.connect().expect("connect");
        link.take_writes();
        (r2, link)
    }

    /// A temperature frame (0xA0) with the given state and setpoints.
    fn temperature(state_code: u8, heater: u8, fan: u8, drum: u8) -> Vec<u8> {
        let mut f = frame(p::FRAME_TEMPERATURE);
        put(&mut f, 4, &200.46f32.to_le_bytes()); // ibts_bean_temp
        put(&mut f, 16, &195.04f32.to_le_bytes()); // bean_probe_temp
        f[50] = heater;
        f[51] = fan;
        f[53] = drum;
        f[59] = state_code;
        f
    }

    /// Scripts one inbound frame.
    fn push(link: &MockLink, bytes: &[u8]) {
        link.push_read(IN, bytes);
    }

    /// Polls `times` times with an ignored frame, and returns the packets written.
    fn drain(r2: &mut R2<MockLink>, link: &MockLink, times: usize) -> Vec<Vec<u8>> {
        for _ in 0..times {
            push(link, &frame(0xA3));
            r2.poll().expect("poll");
        }
        link.take_writes().into_iter().map(|(_, bytes)| bytes).collect()
    }

    fn packet(command: &[u8]) -> Vec<u8> {
        prepare_command(command)
    }

    #[test]
    fn connect_uses_the_discovered_endpoints() {
        let (mut r2, link) = connected();
        r2.send_json(r#"{"command": "prs"}"#).expect("prs");
        push(&link, &frame(0xA3));
        r2.poll().expect("poll");
        assert_eq!(link.writes(), vec![(OUT, packet(&cmd::PRS))]);
    }

    #[test]
    fn connect_fails_without_bulk_endpoints() {
        let link = MockLink::new();
        let mut r2 = R2::new(link);
        assert!(matches!(r2.connect(), Err(DeviceError::Config(_))));
        assert!(!r2.is_connected());
    }

    #[test]
    fn poll_before_connect_is_rejected() {
        let mut r2 = R2::new(MockLink::with_endpoints(OUT, IN));
        assert!(matches!(r2.poll(), Err(DeviceError::NotConnected)));
    }

    #[test]
    fn default_snapshot_before_any_frame() {
        let r2 = R2::new(MockLink::new());
        assert_eq!(r2.snapshot(), &Snapshot::default());
        assert!(r2.snapshot().state_str.is_empty());
    }

    #[test]
    fn temperature_frame_updates_snapshot_and_state_label() {
        let (mut r2, link) = connected();
        push(&link, &temperature(state::ROASTING, 7, 5, 6));
        r2.poll().expect("poll");
        let t = &r2.snapshot().temperature;
        assert_eq!(t.ibts_bean_temp, 200.5);
        assert_eq!(t.bean_probe_temp, 195.0);
        assert_eq!((t.heater, t.fan, t.drum), (7, 5, 6));
        assert_eq!(r2.state(), state::ROASTING);
        assert_eq!(r2.snapshot().state_str, "roasting");
    }

    #[test]
    fn fan_and_power_frames_update_their_slots() {
        let (mut r2, link) = connected();
        let mut fan = frame(FRAME_FAN);
        put(&mut fan, 34, &3450u16.to_le_bytes());
        push(&link, &fan);
        r2.poll().expect("poll");
        assert_eq!(r2.snapshot().fan.coil_fan, 3450);

        let mut power = frame(p::FRAME_POWER);
        put(&mut power, 28, &2400u16.to_le_bytes());
        push(&link, &power);
        r2.poll().expect("poll");
        assert_eq!(r2.snapshot().power.voltage_rms, 240.0);
    }

    #[test]
    fn other_and_short_frames_leave_the_snapshot_alone() {
        let (mut r2, link) = connected();
        push(&link, &temperature(state::PH, 1, 1, 1));
        r2.poll().expect("poll");
        let before = r2.snapshot().clone();
        push(&link, &frame(0xA4));
        r2.poll().expect("poll");
        push(&link, &[0xA0; 40]); // short frame
        r2.poll().expect("poll");
        assert_eq!(r2.snapshot(), &before);
    }

    #[test]
    fn read_reports_no_temperatures_until_the_first_temperature_frame() {
        let (mut r2, link) = connected();
        push(&link, &frame(FRAME_FAN));
        assert_eq!(r2.read().expect("read"), Sample::default());

        push(&link, &temperature(state::ROASTING, 0, 0, 0));
        let sample = r2.read().expect("read");
        assert_eq!(sample.time, None);
        assert_eq!(sample.et, Some(195.0), "ET is the bean probe");
        assert_eq!(sample.bt, Some(200.5), "BT is the IBTS bean temperature");
    }

    #[test]
    fn read_propagates_a_timeout() {
        let (mut r2, _link) = connected();
        assert!(matches!(
            r2.read(),
            Err(DeviceError::Transport(TransportError::Timeout))
        ));
    }

    #[test]
    fn a_failed_command_write_is_reported_by_poll() {
        let (mut r2, link) = connected();
        r2.prs();
        push(&link, &frame(0xA3));
        link.set_write_error(Some(UsbError::Disconnected));
        assert!(matches!(
            r2.poll(),
            Err(DeviceError::Transport(TransportError::Closed))
        ));
    }

    #[test]
    fn a_failed_read_skips_the_queued_command_for_that_cycle() {
        let (mut r2, link) = connected();
        r2.prs();
        link.push_read_error(IN, UsbError::Timeout);
        assert!(r2.poll().is_err());
        assert!(link.writes().is_empty(), "command is kept, not sent");
        push(&link, &frame(0xA3));
        r2.poll().expect("poll");
        assert_eq!(link.writes(), vec![(OUT, packet(&cmd::PRS))]);
    }

    #[test]
    fn set_heater_queues_crc_framed_steps_sent_one_per_poll() {
        let (mut r2, link) = connected();
        r2.set_heater(3.0);
        let sent = drain(&mut r2, &link, 3);
        assert_eq!(sent, vec![packet(&cmd::HEATER_INCR); 3]);
        assert_eq!(sent[0], hex("3401aaaa90e5e4f1"), "Python known answer");
    }

    #[test]
    fn set_heater_decrements_and_caps_steps_at_nine() {
        let (mut r2, link) = connected();
        r2.set_heater(14.0); // from 0: caps at nine steps
        assert_eq!(r2.snapshot().temperature.heater, 14);
        let sent = drain(&mut r2, &link, 9);
        assert_eq!(sent, vec![packet(&cmd::HEATER_INCR); 9]);

        r2.set_heater(-2.0); // clamps to 0 from 14: nine decrements
        let sent = drain(&mut r2, &link, 9);
        assert_eq!(sent, vec![packet(&cmd::HEATER_DECR); 9]);
        assert_eq!(r2.snapshot().temperature.heater, 0);
    }

    #[test]
    fn set_fan_clamps_and_steps() {
        let (mut r2, link) = connected();
        r2.set_fan(0.0); // clamps to 1 from 0: one increment
        assert_eq!(drain(&mut r2, &link, 1), vec![packet(&cmd::FAN_INCR)]);
        r2.set_fan(40.0); // clamps to 12 from 1: eleven increments
        assert_eq!(drain(&mut r2, &link, 11), vec![packet(&cmd::FAN_INCR); 11]);
    }

    #[test]
    fn set_drum_clamps_and_caps_at_nine_steps() {
        let (mut r2, link) = connected();
        r2.set_drum(20.0); // clamps to 9
        assert_eq!(r2.snapshot().temperature.drum, 9);
        assert_eq!(drain(&mut r2, &link, 9), vec![packet(&cmd::DRUM_INCR); 9]);
    }

    #[test]
    fn set_preheat_queues_the_framed_setpoint() {
        let (mut r2, link) = connected();
        r2.set_preheat(250);
        assert_eq!(
            drain(&mut r2, &link, 1),
            vec![hex("350000fa444b53dc")]
        );
    }

    #[test]
    fn set_state_presses_prs_along_the_sequence() {
        let (mut r2, link) = connected();
        push(&link, &temperature(state::ROASTING, 0, 0, 0));
        r2.poll().expect("poll");
        link.take_writes();
        r2.set_state(state::OFF); // ROASTING -> COOLDOWN -> OFF
        assert_eq!(drain(&mut r2, &link, 2), vec![packet(&cmd::PRS); 2]);
    }

    #[test]
    fn control_while_disconnected_updates_setpoints_but_sends_nothing() {
        let link = MockLink::with_endpoints(OUT, IN);
        let mut r2 = R2::new(link.clone());
        r2.set_heater(5.0);
        r2.set_fan(3.0);
        r2.set_drum(4.0);
        r2.set_preheat(200);
        r2.prs();
        assert_eq!(r2.snapshot().temperature.heater, 5);
        assert_eq!(r2.snapshot().temperature.fan, 3);
        assert_eq!(r2.snapshot().temperature.drum, 4);
        assert!(link.writes().is_empty());
    }

    #[test]
    fn json_prs_and_setpoint_commands() {
        let (mut r2, link) = connected();
        r2.send_json(r#"send({"command": "heater", "value": 2})"#)
            .expect("heater");
        r2.send_json(r#"{"command": "fan", "value": 3}"#).expect("fan");
        r2.send_json(r#"{"command": "drum", "value": 4}"#).expect("drum");
        assert_eq!(r2.snapshot().temperature.heater, 2);
        assert_eq!(r2.snapshot().temperature.fan, 3);
        assert_eq!(r2.snapshot().temperature.drum, 4);
        let sent = drain(&mut r2, &link, 2 + 3 + 4);
        assert_eq!(sent.len(), 9);
        assert_eq!(&sent[..2], &[packet(&cmd::HEATER_INCR), packet(&cmd::HEATER_INCR)][..]);
    }

    #[test]
    fn json_preheat_range_is_20_to_350() {
        let (mut r2, link) = connected();
        r2.send_json(r#"{"command": "preheat", "value": 250}"#)
            .expect("in range");
        assert_eq!(drain(&mut r2, &link, 1), vec![hex("350000fa444b53dc")]);
        for value in [19, 351, 400] {
            let text = format!(r#"{{"command": "preheat", "value": {value}}}"#);
            assert!(matches!(
                r2.send_json(&text),
                Err(CommandError::OutOfRange {
                    command: "preheat",
                    ..
                })
            ));
        }
    }

    #[test]
    fn json_range_errors_queue_nothing() {
        let (mut r2, link) = connected();
        for text in [
            r#"{"command": "heater", "value": 20}"#,
            r#"{"command": "fan", "value": 0}"#,
            r#"{"command": "fan", "value": 13}"#,
            r#"{"command": "drum", "value": 15}"#,
            r#"{"command": "drum", "value": 0}"#,
        ] {
            assert!(matches!(
                r2.send_json(text),
                Err(CommandError::OutOfRange { .. })
            ));
        }
        assert!(drain(&mut r2, &link, 3).is_empty());
    }

    #[test]
    fn json_unknown_and_malformed_commands_are_errors() {
        let (mut r2, _link) = connected();
        assert!(matches!(
            r2.send_json(r#"{"command": "launch"}"#),
            Err(CommandError::Unknown(name)) if name == "launch"
        ));
        assert!(matches!(
            r2.send_json("not json"),
            Err(CommandError::Malformed(_))
        ));
    }

    #[test]
    fn json_ignored_names_do_nothing() {
        let (mut r2, link) = connected();
        for name in ["reset", "on", "off", "charge", "sync", "scend"] {
            r2.send_json(&format!(r#"{{"command": "{name}"}}"#)).expect(name);
        }
        assert!(drain(&mut r2, &link, 1).is_empty());
    }

    #[test]
    fn start_is_refused_outside_preheat_or_ready() {
        let (mut r2, _link) = connected();
        assert!(matches!(
            r2.start(),
            Err(CommandError::WrongState(_))
        ));
    }

    #[test]
    fn start_from_preheat_sets_the_machine_and_presses_to_roasting() {
        let (mut r2, link) = connected();
        push(&link, &temperature(state::PH, 0, 0, 0));
        r2.poll().expect("poll");
        link.take_writes();

        r2.start().expect("start");
        let sent = drain(&mut r2, &link, 5 + 2 + 2 + 2);
        let mut expected = vec![packet(&cmd::DRUM_INCR); 5];
        expected.extend(vec![packet(&cmd::FAN_INCR); 2]);
        expected.extend(vec![packet(&cmd::HEATER_INCR); 2]);
        expected.extend(vec![packet(&cmd::PRS); 2]);
        assert_eq!(sent, expected, "second batch is a no-op, as in Python");
    }

    #[test]
    fn json_start_from_ready_state_presses_once_to_roasting() {
        let (mut r2, link) = connected();
        push(&link, &temperature(state::CHARGE, 0, 0, 0));
        r2.poll().expect("poll");
        link.take_writes();
        r2.send_json(r#"{"command": "start"}"#).expect("start");
        // CHARGE to ROASTING is a single PRS press in the sequence.
        let sent = drain(&mut r2, &link, 5 + 2 + 2 + 1);
        let mut expected = vec![packet(&cmd::DRUM_INCR); 5];
        expected.extend(vec![packet(&cmd::FAN_INCR); 2]);
        expected.extend(vec![packet(&cmd::HEATER_INCR); 2]);
        expected.push(packet(&cmd::PRS));
        assert_eq!(sent, expected);
    }

    #[test]
    fn dopreheat_needs_off_and_presses_once() {
        let (mut r2, link) = connected();
        r2.do_preheat().expect("from OFF");
        assert_eq!(drain(&mut r2, &link, 1), vec![packet(&cmd::PRS)]);

        push(&link, &temperature(state::PH, 0, 0, 0));
        r2.poll().expect("poll");
        assert!(matches!(
            r2.do_preheat(),
            Err(CommandError::WrongState(_))
        ));
    }

    #[test]
    fn drop_needs_roasting_and_presses_once_to_cooldown() {
        let (mut r2, link) = connected();
        assert!(matches!(r2.drop_roast(), Err(CommandError::WrongState(_))));

        push(&link, &temperature(state::ROASTING, 0, 0, 0));
        r2.poll().expect("poll");
        link.take_writes();
        r2.drop_roast().expect("drop");
        assert_eq!(drain(&mut r2, &link, 1), vec![packet(&cmd::PRS)]);
    }

    #[test]
    fn coolend_from_cooldown_presses_to_off() {
        let (mut r2, link) = connected();
        push(&link, &temperature(state::COOLDOWN, 0, 0, 0));
        r2.poll().expect("poll");
        link.take_writes();
        r2.cool_end().expect("coolend");
        assert_eq!(drain(&mut r2, &link, 1), vec![packet(&cmd::PRS)]);
    }

    #[test]
    fn coolend_from_cooling_queues_nothing_as_python() {
        let (mut r2, link) = connected();
        push(&link, &temperature(state::COOLING, 0, 0, 0));
        r2.poll().expect("poll");
        link.take_writes();
        r2.cool_end().expect("accepted");
        assert!(drain(&mut r2, &link, 1).is_empty());
    }

    #[test]
    fn disconnect_closes_the_link_and_drops_queued_packets() {
        let (mut r2, link) = connected();
        r2.set_heater(5.0);
        r2.disconnect().expect("disconnect");
        assert!(link.is_closed());
        assert!(!r2.is_connected());
        assert!(matches!(r2.poll(), Err(DeviceError::NotConnected)));
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
            .collect()
    }
}

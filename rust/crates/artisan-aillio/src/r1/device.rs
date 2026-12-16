//! Aillio Bullet R1 driver: the I/O half. Generic over a [`UsbLink`], so tests run
//! against [`crate::link::mock::MockLink`].

use std::collections::VecDeque;

use artisan_devices::{Device, DeviceError, Sample};

use super::protocol::{
    self as p, cmd, DeviceInfo, StatusFrame, ENDPOINT_RD, ENDPOINT_WR, INFO1_REPLY_LEN,
    INFO2_REPLY_LEN, STATUS_REPLY_LEN,
};
use crate::clamp_truncated;
use crate::link::{UsbError, UsbLink};

/// The last values the roaster reported (plus any setpoints the driver has changed).
/// Python's `get_*` getters read these fields.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub bt: f64,
    pub bt_ror: f64,
    /// Drum temperature (`dt`, Python `get_dt`).
    pub dt: f64,
    pub exit_temp: f64,
    pub minutes: u8,
    pub seconds: u8,
    pub fan: u8,
    pub heater: u8,
    pub drum: u8,
    /// Raw state code; see [`p::state`].
    pub state: u8,
    pub irt: f64,
    pub pcbt: f64,
    pub fan_rpm: i16,
    pub voltage: i16,
    pub coil_fan: i32,
    pub coil_fan2: i32,
    pub preheat_temp: u16,
    /// Label for the current state, e.g. `"roasting"`. Empty until the first status frame.
    pub state_str: String,
}

/// An Aillio Bullet R1 on a [`UsbLink`].
///
/// Call [`Device::connect`] once the link is open (it runs the identity handshake),
/// then [`Device::read`] or [`R1::poll`] regularly. Control methods queue packets that
/// the next poll sends.
pub struct R1<L: UsbLink> {
    link: L,
    connected: bool,
    info: Option<DeviceInfo>,
    snapshot: Snapshot,
    /// True once a valid status frame has been seen.
    has_reading: bool,
    pending: VecDeque<Vec<u8>>,
}

impl<L: UsbLink> R1<L> {
    /// Wraps an open link. Nothing is sent until [`Device::connect`].
    pub fn new(link: L) -> Self {
        Self {
            link,
            connected: false,
            info: None,
            snapshot: Snapshot::default(),
            has_reading: false,
            pending: VecDeque::new(),
        }
    }

    /// Identity read at connect time, if connected.
    pub fn info(&self) -> Option<DeviceInfo> {
        self.info
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    /// One worker cycle: request both status replies, apply the frame, then send one
    /// queued command. A failed status read is returned, but a queued command is still
    /// attempted, as in the Python worker.
    pub fn poll(&mut self) -> Result<(), DeviceError> {
        if !self.connected {
            return Err(DeviceError::NotConnected);
        }
        let mut first_error: Option<UsbError> = None;
        match read_status(&mut self.link) {
            Ok(frame) => {
                if let Some(status) = p::parse_status(&frame) {
                    self.apply(status);
                }
            }
            Err(error) => first_error = Some(error),
        }
        if let Some(command) = self.pending.pop_front() {
            if let Err(error) = self.link.write(ENDPOINT_WR, &command) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error.into()),
            None => Ok(()),
        }
    }

    /// Moves the heater setpoint (0..=9) by sending one increment or decrement per step.
    pub fn set_heater(&mut self, value: f64) {
        let target = clamp_truncated(value, 0, 9);
        let current = i64::from(self.snapshot.heater);
        let steps = (current - target).abs().min(9);
        if steps == 0 {
            return;
        }
        let command = if current > target {
            cmd::HEATER_DECR
        } else {
            cmd::HEATER_INCR
        };
        self.queue_repeated(command, steps);
        self.snapshot.heater = target as u8;
    }

    /// Moves the fan setpoint (1..=12) by one increment or decrement per step.
    pub fn set_fan(&mut self, value: f64) {
        let target = clamp_truncated(value, 1, 12);
        let current = i64::from(self.snapshot.fan);
        let steps = (current - target).abs().min(11);
        if steps == 0 {
            return;
        }
        let command = if current > target {
            cmd::FAN_DECR
        } else {
            cmd::FAN_INCR
        };
        self.queue_repeated(command, steps);
        self.snapshot.fan = target as u8;
    }

    /// Sets the drum speed (1..=9). One absolute command, not steps.
    pub fn set_drum(&mut self, value: f64) {
        let target = clamp_truncated(value, 1, 9);
        self.queue(&cmd::drum_set(target as u8));
        self.snapshot.drum = target as u8;
    }

    /// Presses PRS, the roaster's start/stop button.
    pub fn prs(&mut self) {
        self.queue(&cmd::PRS);
    }

    /// Text interface kept from the Python `send_command`: only `prs` (case and
    /// surrounding whitespace ignored) does anything; other text is ignored.
    pub fn send_text(&mut self, text: &str) {
        if text.trim().eq_ignore_ascii_case("prs") {
            self.prs();
        }
    }

    fn queue(&mut self, command: &[u8]) {
        if self.connected {
            self.pending.push_back(command.to_vec());
        }
    }

    fn queue_repeated(&mut self, command: [u8; 4], times: i64) {
        for _ in 0..times {
            self.queue(&command);
        }
    }

    /// Applies one decoded frame with the Python rules: the readings change only for a
    /// valid frame, while the second reply's fields and the state label always update.
    fn apply(&mut self, frame: StatusFrame) {
        let snap = &mut self.snapshot;
        if frame.valid {
            snap.bt = frame.bt;
            snap.bt_ror = frame.bt_ror;
            snap.dt = frame.dt;
            snap.exit_temp = frame.exit_temp;
            snap.minutes = frame.minutes;
            snap.seconds = frame.seconds;
            snap.fan = frame.fan;
            snap.heater = frame.heater;
            snap.drum = frame.drum;
            snap.state = frame.state;
            snap.irt = frame.irt;
            snap.pcbt = frame.pcbt;
            snap.fan_rpm = frame.fan_rpm;
            snap.voltage = frame.voltage;
            snap.coil_fan = frame.coil_fan;
            self.has_reading = true;
        }
        let snap = &mut self.snapshot;
        snap.coil_fan2 = frame.coil_fan2;
        snap.preheat_temp = frame.preheat_temp;
        if let Some(label) = p::state_label(snap.state, snap.preheat_temp) {
            snap.state_str = label;
        }
    }

    fn sample(&self) -> Sample {
        if !self.has_reading {
            return Sample::default();
        }
        Sample {
            time: None,
            // Python maps device 83 to (DT, BT): drum temperature in the ET slot.
            et: Some(self.snapshot.dt),
            bt: Some(self.snapshot.bt),
            extra: Vec::new(),
        }
    }
}

/// Sends a command and reads its reply.
fn exchange<L: UsbLink>(link: &mut L, command: &[u8], reply_len: usize) -> Result<Vec<u8>, UsbError> {
    link.write(ENDPOINT_WR, command)?;
    link.read(ENDPOINT_RD, reply_len)
}

/// Requests `STATUS1` and `STATUS2` and returns both replies as one 128-byte frame.
fn read_status<L: UsbLink>(link: &mut L) -> Result<Vec<u8>, UsbError> {
    let mut frame = exchange(link, &cmd::STATUS1, STATUS_REPLY_LEN)?;
    frame.extend(exchange(link, &cmd::STATUS2, STATUS_REPLY_LEN)?);
    Ok(frame)
}

impl<L: UsbLink> Device for R1<L> {
    /// Runs the identity handshake (`INFO1`, then `INFO2`). The link must already be open.
    fn connect(&mut self) -> Result<(), DeviceError> {
        if self.connected {
            return Ok(());
        }
        let reply = exchange(&mut self.link, &cmd::INFO1, INFO1_REPLY_LEN)?;
        let (serial, firmware) = p::parse_info1(&reply)
            .ok_or(DeviceError::Config("short INFO1 reply from Aillio R1"))?;
        let reply = exchange(&mut self.link, &cmd::INFO2, INFO2_REPLY_LEN)?;
        let roast_count = p::parse_info2(&reply)
            .ok_or(DeviceError::Config("short INFO2 reply from Aillio R1"))?;
        self.info = Some(DeviceInfo {
            serial,
            firmware,
            roast_count,
        });
        self.connected = true;
        Ok(())
    }

    /// Polls once, then returns the latest reading. `None` for BT and ET until the
    /// first valid frame.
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
    use crate::r1::protocol::{state, tests::status_frame, ENDPOINT_RD, ENDPOINT_WR};
    use artisan_devices::TransportError;

    /// Scripts the two identity replies.
    fn script_info(link: &MockLink) {
        let mut info1 = vec![0u8; INFO1_REPLY_LEN];
        info1[0..2].copy_from_slice(&1234i16.to_le_bytes());
        info1[24..26].copy_from_slice(&7i16.to_le_bytes());
        let mut info2 = vec![0u8; INFO2_REPLY_LEN];
        info2[27..31].copy_from_slice(&42u32.to_be_bytes());
        link.push_read(ENDPOINT_RD, info1);
        link.push_read(ENDPOINT_RD, info2);
    }

    /// Scripts the two 64-byte replies of one status frame.
    fn script_status(link: &MockLink, frame: &[u8]) {
        link.push_read(ENDPOINT_RD, &frame[..STATUS_REPLY_LEN]);
        link.push_read(ENDPOINT_RD, &frame[STATUS_REPLY_LEN..]);
    }

    /// A connected driver with its writes cleared.
    fn connected() -> (R1<MockLink>, MockLink) {
        let link = MockLink::new();
        script_info(&link);
        let mut r1 = R1::new(link.clone());
        r1.connect().expect("handshake");
        link.take_writes();
        (r1, link)
    }

    /// Commands written to the bulk OUT endpoint, without status requests.
    fn commands(writes: &[(u8, Vec<u8>)]) -> Vec<Vec<u8>> {
        writes
            .iter()
            .filter(|(endpoint, bytes)| {
                *endpoint == ENDPOINT_WR && bytes != &cmd::STATUS1 && bytes != &cmd::STATUS2
            })
            .map(|(_, bytes)| bytes.clone())
            .collect()
    }

    /// Polls once with a valid frame of the given state (heater reads 7, fan 10, drum 5).
    fn poll_with_valid(r1: &mut R1<MockLink>, link: &MockLink, state_code: u8) {
        script_status(link, &status_frame(true, state_code, 180));
        r1.poll().expect("poll");
    }

    #[test]
    fn connect_sends_info_commands_and_records_identity() {
        let link = MockLink::new();
        script_info(&link);
        let mut r1 = R1::new(link.clone());
        r1.connect().expect("connect");
        assert!(r1.is_connected());
        assert_eq!(
            link.writes(),
            vec![
                (ENDPOINT_WR, cmd::INFO1.to_vec()),
                (ENDPOINT_WR, cmd::INFO2.to_vec())
            ]
        );
        assert_eq!(
            r1.info(),
            Some(DeviceInfo {
                serial: 1234,
                firmware: 7,
                roast_count: 42
            })
        );
    }

    #[test]
    fn connect_is_a_no_op_when_already_connected() {
        let (mut r1, link) = connected();
        r1.connect().expect("second connect");
        assert!(link.writes().is_empty());
    }

    #[test]
    fn connect_reports_a_timeout_and_stays_disconnected() {
        let link = MockLink::new(); // nothing scripted: the first read times out
        let mut r1 = R1::new(link);
        let error = r1.connect().expect_err("no reply");
        assert!(matches!(
            error,
            DeviceError::Transport(TransportError::Timeout)
        ));
        assert!(!r1.is_connected());
    }

    #[test]
    fn connect_rejects_a_short_identity_reply() {
        let link = MockLink::new();
        link.push_read(ENDPOINT_RD, vec![0u8; 10]);
        let mut r1 = R1::new(link);
        assert!(matches!(r1.connect(), Err(DeviceError::Config(_))));
    }

    #[test]
    fn poll_before_connect_is_rejected() {
        let mut r1 = R1::new(MockLink::new());
        assert!(matches!(r1.poll(), Err(DeviceError::NotConnected)));
    }

    #[test]
    fn default_snapshot_before_any_frame() {
        let r1 = R1::new(MockLink::new());
        assert_eq!(r1.snapshot(), &Snapshot::default());
        assert!(r1.snapshot().state_str.is_empty());
    }

    #[test]
    fn poll_requests_both_status_replies_and_applies_a_valid_frame() {
        let (mut r1, link) = connected();
        script_status(&link, &status_frame(true, state::ROASTING, 180));
        r1.poll().expect("poll");
        assert_eq!(
            link.take_writes(),
            vec![
                (ENDPOINT_WR, cmd::STATUS1.to_vec()),
                (ENDPOINT_WR, cmd::STATUS2.to_vec())
            ]
        );
        let s = r1.snapshot();
        assert_eq!(s.bt, 200.5);
        assert_eq!(s.dt, 180.0);
        assert_eq!(s.exit_temp, 150.0);
        assert_eq!((s.fan, s.heater, s.drum), (10, 7, 5));
        assert_eq!(s.state, state::ROASTING);
        assert_eq!(s.state_str, "roasting");
        assert_eq!(s.coil_fan2, 9);
    }

    #[test]
    fn invalid_frame_keeps_readings_and_state_but_updates_preheat() {
        let (mut r1, link) = connected();
        poll_with_valid(&mut r1, &link, state::ROASTING);

        // Invalid frame (byte 41 is not 10) that claims pre-heat at 150 C.
        let mut invalid = status_frame(false, state::PH, 150);
        invalid[41] = 0;
        script_status(&link, &invalid);
        r1.poll().expect("poll");

        let s = r1.snapshot();
        assert_eq!(s.bt, 200.5, "readings are gated on the valid marker");
        assert_eq!(s.state, state::ROASTING, "state is gated too");
        assert_eq!(s.state_str, "roasting");
        assert_eq!(s.preheat_temp, 150, "the second reply always updates");
    }

    #[test]
    fn preheat_state_label_includes_the_temperature() {
        let (mut r1, link) = connected();
        script_status(&link, &status_frame(true, state::PH, 180));
        r1.poll().expect("poll");
        assert_eq!(r1.snapshot().state_str, "pre-heating to 180C");
    }

    #[test]
    fn unlabelled_state_keeps_the_previous_label() {
        let (mut r1, link) = connected();
        poll_with_valid(&mut r1, &link, state::CHARGE);
        assert_eq!(r1.snapshot().state_str, "charge");
        poll_with_valid(&mut r1, &link, 0x01);
        assert_eq!(r1.snapshot().state, 0x01);
        assert_eq!(r1.snapshot().state_str, "charge");
    }

    #[test]
    fn read_reports_no_temperatures_until_the_first_valid_frame() {
        let (mut r1, link) = connected();
        let mut invalid = status_frame(false, 0, 0);
        invalid[41] = 0;
        script_status(&link, &invalid);
        let sample = r1.read().expect("read");
        assert_eq!(sample, Sample::default());

        script_status(&link, &status_frame(true, state::ROASTING, 0));
        let sample = r1.read().expect("read");
        assert_eq!(sample.time, None);
        assert_eq!(sample.et, Some(180.0), "ET is the drum temperature");
        assert_eq!(sample.bt, Some(200.5));
        assert!(sample.extra.is_empty());
    }

    #[test]
    fn read_propagates_a_timeout() {
        let (mut r1, _link) = connected();
        assert!(matches!(
            r1.read(),
            Err(DeviceError::Transport(TransportError::Timeout))
        ));
    }

    #[test]
    fn set_heater_sends_one_increment_per_step_one_per_poll() {
        let (mut r1, link) = connected();
        poll_with_valid(&mut r1, &link, state::OFF); // heater reads 7 from the frame
        link.take_writes();
        // Two steps up from 7 to 9. Each poll sends one command.
        r1.set_heater(9.0);
        for _ in 0..2 {
            script_status(&link, &status_frame(true, state::OFF, 0));
            r1.poll().expect("poll");
        }
        let cmds = commands(&link.take_writes());
        assert_eq!(cmds, vec![cmd::HEATER_INCR.to_vec(), cmd::HEATER_INCR.to_vec()]);
    }

    #[test]
    fn set_heater_steps_down_and_clamps_to_range() {
        let (mut r1, link) = connected();
        poll_with_valid(&mut r1, &link, state::OFF); // heater 7
        link.take_writes();
        r1.set_heater(-4.0); // clamps to 0: seven decrements
        assert_eq!(r1.snapshot().heater, 0);
        for _ in 0..7 {
            script_status(&link, &status_frame(true, state::OFF, 0));
            r1.poll().expect("poll");
        }
        let cmds = commands(&link.take_writes());
        assert_eq!(cmds.len(), 7);
        assert!(cmds.iter().all(|c| c == &cmd::HEATER_DECR.to_vec()));
    }

    #[test]
    fn set_fan_clamps_to_one_through_twelve() {
        let (mut r1, link) = connected();
        poll_with_valid(&mut r1, &link, state::OFF); // fan 10
        link.take_writes();
        r1.set_fan(0.0); // clamps to 1: nine decrements (10 -> 1)
        assert_eq!(r1.snapshot().fan, 1);
        r1.set_fan(40.0); // clamps to 12 from 1: eleven increments, capped at 11
        assert_eq!(r1.snapshot().fan, 12);
        for _ in 0..20 {
            script_status(&link, &status_frame(true, state::OFF, 0));
            r1.poll().expect("poll");
        }
        let cmds = commands(&link.take_writes());
        let decr = cmds.iter().filter(|c| **c == cmd::FAN_DECR.to_vec()).count();
        let incr = cmds.iter().filter(|c| **c == cmd::FAN_INCR.to_vec()).count();
        assert_eq!((decr, incr), (9, 11));
    }

    #[test]
    fn set_drum_sends_one_absolute_command_clamped_to_nine() {
        let (mut r1, link) = connected();
        r1.set_drum(12.0);
        assert_eq!(r1.snapshot().drum, 9);
        script_status(&link, &status_frame(true, state::OFF, 0));
        r1.poll().expect("poll");
        let cmds = commands(&link.take_writes());
        assert_eq!(cmds, vec![vec![0x32, 0x01, 9, 0x00]]);
    }

    #[test]
    fn control_while_disconnected_updates_setpoints_but_sends_nothing() {
        let link = MockLink::new();
        let mut r1 = R1::new(link.clone());
        r1.set_heater(5.0);
        r1.set_fan(3.0);
        r1.set_drum(4.0);
        r1.prs();
        assert_eq!(r1.snapshot().heater, 5);
        assert_eq!(r1.snapshot().fan, 3);
        assert_eq!(r1.snapshot().drum, 4);
        assert!(link.writes().is_empty());
    }

    #[test]
    fn prs_is_sent_by_text_command_ignoring_case_and_space() {
        let (mut r1, link) = connected();
        r1.send_text("  PRS ");
        r1.send_text("heater");
        script_status(&link, &status_frame(true, state::OFF, 0));
        r1.poll().expect("poll");
        assert_eq!(commands(&link.take_writes()), vec![cmd::PRS.to_vec()]);
    }

    #[test]
    fn a_failed_status_read_is_reported_but_the_queued_command_is_still_sent() {
        let (mut r1, link) = connected();
        r1.prs();
        // No status reply scripted: the read times out, then the PRS still goes out.
        assert!(matches!(
            r1.poll(),
            Err(DeviceError::Transport(TransportError::Timeout))
        ));
        assert_eq!(commands(&link.take_writes()), vec![cmd::PRS.to_vec()]);
    }

    #[test]
    fn a_failed_command_write_is_reported() {
        let (mut r1, link) = connected();
        r1.prs();
        script_status(&link, &status_frame(true, state::OFF, 0));
        link.set_write_error(Some(UsbError::Disconnected));
        assert!(matches!(
            r1.poll(),
            Err(DeviceError::Transport(TransportError::Closed))
        ));
    }

    #[test]
    fn disconnect_closes_the_link_and_drops_queued_commands() {
        let (mut r1, link) = connected();
        r1.set_heater(5.0);
        r1.disconnect().expect("disconnect");
        assert!(link.is_closed());
        assert!(!r1.is_connected());
        assert!(matches!(r1.poll(), Err(DeviceError::NotConnected)));
    }
}

//! WebLCDs in the GUI: the server that serves the live LCD page, and the values each sample pushes
//! to it. The server runs on its own small Tokio runtime, so the frame loop only pushes values and
//! never waits for a client.

use std::net::SocketAddr;

use artisan_recorder::Readout;
use artisan_units::string_from_seconds;
use artisan_weblcds::{Alert, LcdStyle, LcdValues, WebLcdServer, update_web_lcds};
use tokio::runtime::{Builder, Runtime};

/// Port the server listens on when none is set (Artisan's `WebLCDsPort`).
pub const DEFAULT_PORT: u16 = 8080;

/// Decimal places of the LCD readings (Artisan's default `LCDdecimalplaces`).
const LCD_DECIMALS: usize = 1;

/// Seconds an alarm popup stays up on the clients (Artisan's default `alarm_popup_timout`). The
/// GUI has no setting for it yet, so this is fixed.
pub const ALARM_POPUP_TIMEOUT: i64 = 10;

/// A running WebLCDs server.
pub struct WebLcdHost {
    runtime: Runtime,
    server: WebLcdServer,
}

impl WebLcdHost {
    /// Starts the server on `port` on all interfaces. Fails when the port is busy.
    pub fn start(port: u16) -> Result<Self, String> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| format!("Could not start WebLCDs: {e}"))?;
        let mut server = WebLcdServer::new(LcdStyle::default()).map_err(|e| e.to_string())?;
        runtime
            .block_on(server.start(port))
            .map_err(|e| format!("Could not start WebLCDs on port {port}: {e}"))?;
        Ok(Self { runtime, server })
    }

    /// The address the server listens on.
    pub fn addr(&self) -> Option<SocketAddr> {
        self.server.local_addr()
    }

    /// Sends `values` to every connected page and keeps them for clients that connect later.
    pub fn push(&self, values: &LcdValues) {
        self.server.push(values);
    }

    /// Stops the server and disconnects its clients.
    pub fn stop(mut self) {
        self.runtime.block_on(self.server.stop());
    }
}

/// The values one sample pushes: BT and ET as the LCDs show them, and the timer once CHARGE is set.
/// While only monitoring (not recording) the timer is left out, as `updateWebLCDs` does.
pub fn sample_values(readout: &Readout) -> LcdValues {
    update_web_lcds(
        Some(lcd_text(readout.bt)),
        Some(lcd_text(readout.et)),
        readout.elapsed_since_charge.map(timer_text),
        !readout.recording,
        None,
    )
}

/// The readings reset to dashes when monitoring stops (OffMonitor, canvas.py:13210-13213). The
/// timer is left as it is.
pub fn off_values() -> LcdValues {
    update_web_lcds(Some(dashes()), Some(dashes()), None, false, None)
}

/// The timer reset to `00:00` by `reset()` (canvas.py:7713), which ON runs before monitoring.
pub fn reset_values() -> LcdValues {
    update_web_lcds(None, None, Some("00:00".to_owned()), false, None)
}

/// A popup for the clients, as `showAlarmPopup` sends it: the text with no title, and the
/// timeout in seconds (an alarm's is [`ALARM_POPUP_TIMEOUT`]). For an alarm `text` is the whole alarm
/// string, `#` parts included, as Python sends it.
pub fn alarm_popup_values(text: &str, timeout: i64) -> LcdValues {
    // `if alertTimeout:` (canvas.py:4150): no timeout key for 0
    let alert = Alert { text: text.to_owned(), title: None, timeout: (timeout != 0).then_some(timeout) };
    update_web_lcds(None, None, None, false, Some(alert))
}

/// A reading as the LCDs show it: fixed decimals, or dashes when it is missing, not finite, or
/// outside the range the LCDs display (-100 to 1000 degrees, as in Python).
pub fn lcd_text(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() && v > -100.0 && v < 1000.0 => {
            format!("{v:.prec$}", prec = LCD_DECIMALS)
        }
        _ => dashes(),
    }
}

fn dashes() -> String {
    if LCD_DECIMALS > 0 { "-.-".into() } else { "--".into() }
}

/// The timer as the LCD shows it: `mm:ss`, or `hhhmm` past an hour. Zero or less shows `00:00`.
pub fn timer_text(seconds: f64) -> String {
    if seconds > 0.0 {
        string_from_seconds(seconds, true)
    } else {
        "00:00".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artisan_recorder::Phase;

    fn readout(bt: Option<f64>, et: Option<f64>, elapsed: Option<f64>) -> Readout {
        Readout {
            time: None,
            et,
            bt,
            delta_et: None,
            delta_bt: None,
            elapsed_since_charge: elapsed,
            phase: Phase::Idle,
            recording: false,
        }
    }

    #[test]
    fn readings_show_one_decimal() {
        assert_eq!(lcd_text(Some(213.456)), "213.5");
        assert_eq!(lcd_text(Some(7.0)), "7.0");
        assert_eq!(lcd_text(Some(-99.9)), "-99.9");
    }

    #[test]
    fn missing_or_out_of_range_readings_show_dashes() {
        for value in [None, Some(f64::NAN), Some(1000.0), Some(-100.0), Some(f64::INFINITY)] {
            assert_eq!(lcd_text(value), "-.-", "{value:?}");
        }
    }

    #[test]
    fn timer_follows_the_lcd_format() {
        assert_eq!(timer_text(0.0), "00:00");
        assert_eq!(timer_text(-5.0), "00:00");
        assert_eq!(timer_text(65.4), "01:05");
        assert_eq!(timer_text(3900.0), "01h05");
    }

    #[test]
    fn sample_carries_bt_et_and_the_timer_after_charge() {
        let before = sample_values(&readout(Some(185.24), Some(210.0), None));
        assert_eq!(before.bt.as_deref(), Some("185.2"));
        assert_eq!(before.et.as_deref(), Some("210.0"));
        assert_eq!(before.time, None);
        let mut recording = readout(None, Some(211.0), Some(65.0));
        recording.recording = true;
        let after = sample_values(&recording);
        assert_eq!(after.bt.as_deref(), Some("-.-"));
        assert_eq!(after.time.as_deref(), Some("01:05"));
        assert!(after.alert.is_none());
    }

    #[test]
    fn monitoring_only_sample_leaves_out_the_timer() {
        // Before START the timer may come from PID RS, so a reading does not carry it.
        let monitoring = sample_values(&readout(Some(150.0), Some(160.0), Some(30.0)));
        assert_eq!(monitoring.time, None);
        assert_eq!(monitoring.bt.as_deref(), Some("150.0"));
        assert_eq!(monitoring.to_json(), r#"{"data":{"bt":"150.0","et":"160.0"}}"#);
    }

    #[test]
    fn off_resets_the_readings_and_reset_the_timer() {
        assert_eq!(off_values().to_json(), r#"{"data":{"bt":"-.-","et":"-.-"}}"#);
        assert_eq!(reset_values().to_json(), r#"{"data":{"time":"00:00"}}"#);
    }

    #[test]
    fn alarm_popup_is_text_with_the_alarm_timeout() {
        let v = alarm_popup_values("Charge now#comment", ALARM_POPUP_TIMEOUT);
        assert_eq!(v.to_json(), r#"{"data":{},"alert":{"text":"Charge now#comment","timeout":10}}"#);
        let v = alarm_popup_values("Hi", 0);
        assert_eq!(v.to_json(), r#"{"data":{},"alert":{"text":"Hi"}}"#);
    }

    #[test]
    fn server_starts_on_a_free_port_and_stops() {
        let host = WebLcdHost::start(0).expect("port 0 always binds");
        assert!(host.addr().is_some());
        host.push(&sample_values(&readout(Some(100.0), Some(120.0), Some(10.0))));
        host.stop();
    }

    #[test]
    fn a_busy_port_is_reported() {
        let busy = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let port = busy.local_addr().unwrap().port();
        let err = WebLcdHost::start(port).err().expect("busy port fails");
        assert!(err.contains(&port.to_string()), "{err}");
    }
}

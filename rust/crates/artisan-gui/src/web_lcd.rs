//! WebLCDs in the GUI: the server that serves the live LCD page, and the values each sample pushes
//! to it. The server runs on its own small Tokio runtime, so the frame loop only pushes values and
//! never waits for a client.

use std::net::SocketAddr;

use artisan_recorder::Readout;
use artisan_units::string_from_seconds;
use artisan_weblcds::{LcdStyle, LcdValues, WebLcdServer};
use tokio::runtime::{Builder, Runtime};

/// Port the server listens on when none is set (Artisan's `WebLCDsPort`).
pub const DEFAULT_PORT: u16 = 8080;

/// Decimal places of the LCD readings (Artisan's default `LCDdecimalplaces`).
const LCD_DECIMALS: usize = 1;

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
pub fn sample_values(readout: &Readout) -> LcdValues {
    LcdValues {
        bt: Some(lcd_text(readout.bt)),
        et: Some(lcd_text(readout.et)),
        time: readout.elapsed_since_charge.map(timer_text),
        alert: None,
    }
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
        let after = sample_values(&readout(None, Some(211.0), Some(65.0)));
        assert_eq!(after.bt.as_deref(), Some("-.-"));
        assert_eq!(after.time.as_deref(), Some("01:05"));
        assert!(after.alert.is_none());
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

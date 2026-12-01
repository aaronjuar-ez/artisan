//! libusb-backed [`UsbLink`] (feature `usb`). Opening follows `_open_port` in the Python
//! drivers: find the device by VID and PID, optionally reset it, detach any kernel
//! driver, select the configuration, claim the interface, and discover bulk endpoints.

use std::time::Duration;

use rusb::{DeviceHandle, Direction, GlobalContext};

use crate::link::{UsbError, UsbLink};

/// An opened and claimed USB interface.
pub struct RusbLink {
    handle: Option<DeviceHandle<GlobalContext>>,
    interface: u8,
    endpoints: Option<(u8, u8)>,
    timeout: Duration,
}

impl RusbLink {
    /// Opens the first device matching `vid` and one of `pids`, then claims `interface`.
    ///
    /// `reset_first` resets the device before configuring it (the R2 driver does this;
    /// the R1 driver does not). Each transfer waits at most `timeout`.
    pub fn open(
        vid: u16,
        pids: &[u16],
        interface: u8,
        configuration: u8,
        reset_first: bool,
        timeout: Duration,
    ) -> Result<Self, UsbError> {
        let handle = pids
            .iter()
            .find_map(|&pid| rusb::open_device_with_vid_pid(vid, pid))
            .ok_or(UsbError::NotFound)?;

        if reset_first {
            // Best effort, as the Python R2 driver: a failed reset is not fatal.
            let _ = handle.reset();
        }
        // Detach failures are ignored, as in the Python driver (not supported on every OS).
        if handle.kernel_driver_active(interface).unwrap_or(false) {
            let _ = handle.detach_kernel_driver(interface);
        }
        handle
            .set_active_configuration(configuration)
            .map_err(map_error)?;
        handle.claim_interface(interface).map_err(map_error)?;

        let endpoints = discover_bulk_endpoints(&handle, interface)?;
        Ok(Self {
            handle: Some(handle),
            interface,
            endpoints,
            timeout,
        })
    }

    fn handle(&self) -> Result<&DeviceHandle<GlobalContext>, UsbError> {
        self.handle.as_ref().ok_or(UsbError::Disconnected)
    }
}

/// Finds the bulk OUT and IN endpoints on alternate setting 0 of `interface`.
/// As in the Python driver, the last endpoint of each direction wins.
fn discover_bulk_endpoints(
    handle: &DeviceHandle<GlobalContext>,
    interface: u8,
) -> Result<Option<(u8, u8)>, UsbError> {
    let config = handle
        .device()
        .active_config_descriptor()
        .map_err(map_error)?;
    let mut out = None;
    let mut input = None;
    for iface in config.interfaces().filter(|i| i.number() == interface) {
        for descriptor in iface.descriptors().filter(|d| d.setting_number() == 0) {
            for endpoint in descriptor.endpoint_descriptors() {
                match endpoint.direction() {
                    Direction::Out => out = Some(endpoint.address()),
                    Direction::In => input = Some(endpoint.address()),
                }
            }
        }
    }
    Ok(out.zip(input))
}

fn map_error(error: rusb::Error) -> UsbError {
    match error {
        rusb::Error::Timeout => UsbError::Timeout,
        rusb::Error::NoDevice => UsbError::Disconnected,
        rusb::Error::NotFound => UsbError::NotFound,
        other => UsbError::Other(other.to_string()),
    }
}

impl UsbLink for RusbLink {
    fn bulk_endpoints(&self) -> Option<(u8, u8)> {
        self.endpoints
    }

    fn write(&mut self, endpoint: u8, data: &[u8]) -> Result<(), UsbError> {
        let timeout = self.timeout;
        self.handle()?
            .write_bulk(endpoint, data, timeout)
            .map(|_| ())
            .map_err(map_error)
    }

    fn read(&mut self, endpoint: u8, len: usize) -> Result<Vec<u8>, UsbError> {
        let timeout = self.timeout;
        let mut buffer = vec![0u8; len];
        let received = self
            .handle()?
            .read_bulk(endpoint, &mut buffer, timeout)
            .map_err(map_error)?;
        buffer.truncate(received);
        Ok(buffer)
    }

    fn close(&mut self) -> Result<(), UsbError> {
        if let Some(handle) = self.handle.take() {
            // Dropping the handle closes the device; a failed release is not reported.
            let _ = handle.release_interface(self.interface);
        }
        Ok(())
    }
}

/// Opens an Aillio Bullet R1 (original or rev3 PID) over libusb, without a device reset,
/// as the Python R1 driver does.
pub fn open_r1() -> Result<crate::r1::R1<RusbLink>, UsbError> {
    use crate::r1::protocol as r1;
    let link = RusbLink::open(
        r1::VID,
        &[r1::PID, r1::PID_REV3],
        r1::INTERFACE,
        r1::CONFIGURATION,
        false,
        Duration::from_millis(crate::r2::protocol::TIMEOUT_MS),
    )?;
    Ok(crate::r1::R1::new(link))
}

/// Opens an Aillio Bullet R2 over libusb, resetting the device first, as the Python R2
/// driver does.
pub fn open_r2() -> Result<crate::r2::R2<RusbLink>, UsbError> {
    use crate::r2::protocol as r2;
    let link = RusbLink::open(
        r2::VID,
        &[r2::PID],
        r2::INTERFACE,
        r2::CONFIGURATION,
        true,
        Duration::from_millis(r2::TIMEOUT_MS),
    )?;
    Ok(crate::r2::R2::new(link))
}

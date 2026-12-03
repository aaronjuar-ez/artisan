//! Serial-port transport and port enumeration (feature `serial`).
//!
//! The settings types live in [`crate::serial_config`] and are re-exported here, so
//! `artisan_devices::serial::SerialSettings` keeps working. Line settings for each meter come from
//! `artisan_serial_devices::line_settings`.

use std::io::{self, ErrorKind, Read, Write};

use crate::transport::{Transport, TransportError};

pub use crate::serial_config::{DataBits, FlowControl, Parity, SerialSettings, StopBits};

/// A serial port over the `serialport` crate.
pub struct SerialTransport {
    settings: SerialSettings,
    port: Option<Box<dyn serialport::SerialPort>>,
}

impl SerialTransport {
    pub fn new(settings: SerialSettings) -> Self {
        Self {
            settings,
            port: None,
        }
    }

    /// The settings this transport opens its port with.
    pub fn settings(&self) -> &SerialSettings {
        &self.settings
    }

    fn port_mut(&mut self) -> Result<&mut Box<dyn serialport::SerialPort>, TransportError> {
        self.port.as_mut().ok_or(TransportError::NotOpen)
    }
}

/// Maps a [`Parity`] to the `serialport` crate. Mark and space have no equivalent there.
fn to_serialport_parity(parity: Parity) -> Result<serialport::Parity, TransportError> {
    Ok(match parity {
        Parity::None => serialport::Parity::None,
        Parity::Odd => serialport::Parity::Odd,
        Parity::Even => serialport::Parity::Even,
        Parity::Mark | Parity::Space => {
            return Err(TransportError::Io(io::Error::new(
                ErrorKind::Unsupported,
                "mark and space parity are not supported by the serialport crate",
            )))
        }
    })
}

fn to_serialport_data_bits(bits: DataBits) -> serialport::DataBits {
    match bits {
        DataBits::Five => serialport::DataBits::Five,
        DataBits::Six => serialport::DataBits::Six,
        DataBits::Seven => serialport::DataBits::Seven,
        DataBits::Eight => serialport::DataBits::Eight,
    }
}

fn to_serialport_stop_bits(bits: StopBits) -> serialport::StopBits {
    match bits {
        StopBits::One => serialport::StopBits::One,
        StopBits::Two => serialport::StopBits::Two,
    }
}

fn to_serialport_flow_control(flow: FlowControl) -> serialport::FlowControl {
    match flow {
        FlowControl::None => serialport::FlowControl::None,
        FlowControl::Software => serialport::FlowControl::Software,
        FlowControl::Hardware => serialport::FlowControl::Hardware,
    }
}

fn io_error(e: serialport::Error) -> TransportError {
    TransportError::Io(io::Error::other(e))
}

impl Transport for SerialTransport {
    fn open(&mut self) -> Result<(), TransportError> {
        if self.port.is_some() {
            return Ok(());
        }
        // Checked before opening, so an unsupported setting is reported as such and not as a
        // failure of the device.
        let parity = to_serialport_parity(self.settings.parity)?;
        let port = serialport::new(&self.settings.port, self.settings.baud_rate)
            .timeout(self.settings.timeout)
            .data_bits(to_serialport_data_bits(self.settings.data_bits))
            .parity(parity)
            .stop_bits(to_serialport_stop_bits(self.settings.stop_bits))
            .flow_control(to_serialport_flow_control(self.settings.flow_control))
            .open()
            .map_err(io_error)?;
        self.port = Some(port);
        Ok(())
    }

    fn close(&mut self) -> Result<(), TransportError> {
        self.port = None;
        Ok(())
    }

    fn is_open(&self) -> bool {
        self.port.is_some()
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), TransportError> {
        let port = self.port_mut()?;
        port.write_all(data)?;
        port.flush()?;
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
        let port = self.port_mut()?;
        match port.read(buf) {
            Ok(0) => Err(TransportError::Timeout),
            Ok(n) => Ok(n),
            Err(e) if e.kind() == ErrorKind::TimedOut => Err(TransportError::Timeout),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => Err(TransportError::Closed),
            Err(e) => Err(TransportError::Io(e)),
        }
    }

    fn reset_input_buffer(&mut self) -> Result<(), TransportError> {
        self.port_mut()?
            .clear(serialport::ClearBuffer::Input)
            .map_err(io_error)
    }

    fn reset_output_buffer(&mut self) -> Result<(), TransportError> {
        self.port_mut()?
            .clear(serialport::ClearBuffer::Output)
            .map_err(io_error)
    }
}

/// How a port is connected, from the OS enumeration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortKind {
    /// A USB adapter. The identifiers are the USB vendor and product IDs.
    Usb {
        vid: u16,
        pid: u16,
        manufacturer: Option<String>,
        product: Option<String>,
        serial_number: Option<String>,
    },
    Pci,
    Bluetooth,
    Unknown,
}

/// One port found by [`available_ports`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    /// The path to pass as [`SerialSettings::port`], such as `/dev/ttyUSB0` or `COM3`.
    pub name: String,
    pub kind: PortKind,
    /// A label for a picker: the USB product name, else the manufacturer, else a generic name
    /// for the connection type.
    pub description: String,
}

impl PortInfo {
    /// The USB vendor ID, if the port is a USB adapter.
    pub fn vid(&self) -> Option<u16> {
        match self.kind {
            PortKind::Usb { vid, .. } => Some(vid),
            _ => None,
        }
    }

    /// The USB product ID, if the port is a USB adapter.
    pub fn pid(&self) -> Option<u16> {
        match self.kind {
            PortKind::Usb { pid, .. } => Some(pid),
            _ => None,
        }
    }
}

impl From<serialport::SerialPortInfo> for PortInfo {
    fn from(info: serialport::SerialPortInfo) -> Self {
        let (kind, description) = match info.port_type {
            serialport::SerialPortType::UsbPort(usb) => {
                let description = usb
                    .product
                    .clone()
                    .or_else(|| usb.manufacturer.clone())
                    .unwrap_or_else(|| "USB serial port".to_owned());
                let kind = PortKind::Usb {
                    vid: usb.vid,
                    pid: usb.pid,
                    manufacturer: usb.manufacturer,
                    product: usb.product,
                    serial_number: usb.serial_number,
                };
                (kind, description)
            }
            serialport::SerialPortType::PciPort => (PortKind::Pci, "PCI serial port".to_owned()),
            serialport::SerialPortType::BluetoothPort => {
                (PortKind::Bluetooth, "Bluetooth serial port".to_owned())
            }
            serialport::SerialPortType::Unknown => (PortKind::Unknown, "Serial port".to_owned()),
        };
        Self {
            name: info.port_name,
            kind,
            description,
        }
    }
}

/// Lists the serial ports the OS reports, in the order it reports them. Opening none of them.
pub fn available_ports() -> Result<Vec<PortInfo>, TransportError> {
    let ports = serialport::available_ports().map_err(io_error)?;
    Ok(ports.into_iter().map(PortInfo::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb(product: Option<&str>, manufacturer: Option<&str>) -> serialport::SerialPortInfo {
        serialport::SerialPortInfo {
            port_name: "/dev/ttyUSB0".to_owned(),
            port_type: serialport::SerialPortType::UsbPort(serialport::UsbPortInfo {
                vid: 0x067b,
                pid: 0x2303,
                serial_number: Some("A1".to_owned()),
                manufacturer: manufacturer.map(str::to_owned),
                product: product.map(str::to_owned),
            }),
        }
    }

    #[test]
    fn usb_port_keeps_ids_and_prefers_product_for_description() {
        let port = PortInfo::from(usb(Some("USB-Serial"), Some("Prolific")));
        assert_eq!(port.name, "/dev/ttyUSB0");
        assert_eq!(port.description, "USB-Serial");
        assert_eq!((port.vid(), port.pid()), (Some(0x067b), Some(0x2303)));
    }

    #[test]
    fn usb_port_falls_back_to_manufacturer_then_generic_name() {
        let port = PortInfo::from(usb(None, Some("Prolific")));
        assert_eq!(port.description, "Prolific");
        let port = PortInfo::from(usb(None, None));
        assert_eq!(port.description, "USB serial port");
    }

    #[test]
    fn non_usb_ports_have_no_ids() {
        let pci = serialport::SerialPortInfo {
            port_name: "/dev/ttyS0".to_owned(),
            port_type: serialport::SerialPortType::PciPort,
        };
        let port = PortInfo::from(pci);
        assert_eq!(port.kind, PortKind::Pci);
        assert_eq!((port.vid(), port.pid()), (None, None));
        assert_eq!(port.description, "PCI serial port");
    }

    #[test]
    fn mark_and_space_parity_are_refused_before_opening() {
        assert!(to_serialport_parity(Parity::Odd).is_ok());
        assert!(to_serialport_parity(Parity::Even).is_ok());
        assert!(to_serialport_parity(Parity::None).is_ok());
        for parity in [Parity::Mark, Parity::Space] {
            match to_serialport_parity(parity) {
                Err(TransportError::Io(e)) => assert_eq!(e.kind(), ErrorKind::Unsupported),
                other => panic!("expected Unsupported, got {other:?}"),
            }
        }
    }

    #[test]
    fn open_reports_unsupported_parity_not_a_missing_port() {
        let mut settings = SerialSettings::new("/dev/artisan-no-such-port", 9600);
        settings.parity = Parity::Mark;
        let mut transport = SerialTransport::new(settings);
        match transport.open() {
            Err(TransportError::Io(e)) => assert_eq!(e.kind(), ErrorKind::Unsupported),
            other => panic!("expected Unsupported, got {other:?}"),
        }
        assert!(!transport.is_open());
    }

    #[test]
    fn data_bits_and_stop_bits_map_to_serialport() {
        assert_eq!(to_serialport_data_bits(DataBits::Seven), serialport::DataBits::Seven);
        assert_eq!(to_serialport_stop_bits(StopBits::Two), serialport::StopBits::Two);
        assert_eq!(
            to_serialport_flow_control(FlowControl::Hardware),
            serialport::FlowControl::Hardware
        );
    }
}

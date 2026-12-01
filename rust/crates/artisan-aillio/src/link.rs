//! USB bulk transfer abstraction.
//!
//! The drivers talk to the roaster only through [`UsbLink`]. The real implementation
//! ([`crate::usb::RusbLink`], feature `usb`) wraps libusb; tests use [`mock::MockLink`].

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use artisan_devices::{DeviceError, TransportError};

/// Errors from a USB transfer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UsbError {
    /// No matching device, or no permission to open it.
    #[error("device not found or no permission")]
    NotFound,
    /// The transfer did not complete within the link's timeout.
    #[error("usb transfer timed out")]
    Timeout,
    /// The device went away or the link was closed.
    #[error("usb device disconnected")]
    Disconnected,
    /// Any other failure, with the underlying message.
    #[error("usb error: {0}")]
    Other(String),
}

impl From<UsbError> for DeviceError {
    fn from(error: UsbError) -> Self {
        let transport = match error {
            UsbError::Timeout => TransportError::Timeout,
            UsbError::Disconnected => TransportError::Closed,
            UsbError::NotFound => TransportError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "usb device not found or no permission",
            )),
            UsbError::Other(message) => TransportError::Io(std::io::Error::other(message)),
        };
        DeviceError::Transport(transport)
    }
}

/// A claimed USB interface that moves bulk packets to and from numbered endpoints.
///
/// Implementations are used from one thread at a time, like [`artisan_devices::Device`].
pub trait UsbLink: Send {
    /// The bulk `(out, in)` endpoint addresses on the claimed interface, when the link
    /// discovers them from the device descriptors. `None` means the driver must use
    /// its fixed addresses (or fail).
    fn bulk_endpoints(&self) -> Option<(u8, u8)> {
        None
    }

    /// Writes one bulk packet to an OUT endpoint.
    fn write(&mut self, endpoint: u8, data: &[u8]) -> Result<(), UsbError>;

    /// Reads up to `len` bytes from an IN endpoint. Returns what the device sent, which
    /// may be shorter than `len`.
    fn read(&mut self, endpoint: u8, len: usize) -> Result<Vec<u8>, UsbError>;

    /// Releases the interface. Closing an already closed link is not an error.
    fn close(&mut self) -> Result<(), UsbError> {
        Ok(())
    }
}

/// In-memory [`UsbLink`] for tests. Clones share state, so a test keeps one handle
/// to script replies and inspect writes while the driver owns another.
pub mod mock {
    use super::*;

    #[derive(Debug, Default)]
    struct State {
        endpoints: Option<(u8, u8)>,
        reads: std::collections::HashMap<u8, VecDeque<Result<Vec<u8>, UsbError>>>,
        writes: Vec<(u8, Vec<u8>)>,
        write_error: Option<UsbError>,
        closed: bool,
    }

    #[derive(Debug, Clone, Default)]
    pub struct MockLink {
        state: Arc<Mutex<State>>,
    }

    impl MockLink {
        pub fn new() -> Self {
            Self::default()
        }

        /// A link that reports the given bulk endpoint pair from [`UsbLink::bulk_endpoints`].
        pub fn with_endpoints(out: u8, input: u8) -> Self {
            let link = Self::new();
            link.lock().endpoints = Some((out, input));
            link
        }

        fn lock(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// Queues a successful reply for the next read from `endpoint`.
        pub fn push_read(&self, endpoint: u8, bytes: impl Into<Vec<u8>>) {
            self.lock()
                .reads
                .entry(endpoint)
                .or_default()
                .push_back(Ok(bytes.into()));
        }

        /// Queues a failure for the next read from `endpoint`.
        pub fn push_read_error(&self, endpoint: u8, error: UsbError) {
            self.lock()
                .reads
                .entry(endpoint)
                .or_default()
                .push_back(Err(error));
        }

        /// Makes every later write fail with `error`, or succeed again with `None`.
        pub fn set_write_error(&self, error: Option<UsbError>) {
            self.lock().write_error = error;
        }

        /// Every packet written so far, as `(endpoint, bytes)`.
        pub fn writes(&self) -> Vec<(u8, Vec<u8>)> {
            self.lock().writes.clone()
        }

        /// Returns and clears the packets written so far.
        pub fn take_writes(&self) -> Vec<(u8, Vec<u8>)> {
            std::mem::take(&mut self.lock().writes)
        }

        /// Whether `close` has been called.
        pub fn is_closed(&self) -> bool {
            self.lock().closed
        }
    }

    impl UsbLink for MockLink {
        fn bulk_endpoints(&self) -> Option<(u8, u8)> {
            self.lock().endpoints
        }

        fn write(&mut self, endpoint: u8, data: &[u8]) -> Result<(), UsbError> {
            let mut state = self.lock();
            if state.closed {
                return Err(UsbError::Disconnected);
            }
            if let Some(error) = state.write_error.clone() {
                return Err(error);
            }
            state.writes.push((endpoint, data.to_vec()));
            Ok(())
        }

        fn read(&mut self, endpoint: u8, len: usize) -> Result<Vec<u8>, UsbError> {
            let mut state = self.lock();
            if state.closed {
                return Err(UsbError::Disconnected);
            }
            match state.reads.get_mut(&endpoint).and_then(VecDeque::pop_front) {
                Some(Ok(mut bytes)) => {
                    bytes.truncate(len);
                    Ok(bytes)
                }
                Some(Err(error)) => Err(error),
                // Nothing scripted: the device stayed silent until the timeout.
                None => Err(UsbError::Timeout),
            }
        }

        fn close(&mut self) -> Result<(), UsbError> {
            self.lock().closed = true;
            Ok(())
        }
    }
}

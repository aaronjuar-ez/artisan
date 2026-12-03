//! In-memory transport for tests. Clones share state, so a test keeps one handle to
//! inspect what the device wrote while the device owns another.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::transport::{Transport, TransportError};

#[derive(Debug, Default)]
struct State {
    open: bool,
    fail_open: bool,
    eof: bool,
    incoming: VecDeque<u8>,
    written: Vec<u8>,
    input_resets: usize,
}

#[derive(Debug, Clone, Default)]
pub struct MockTransport {
    state: Arc<Mutex<State>>,
}

impl MockTransport {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues bytes for the device to read.
    pub fn push_incoming(&self, bytes: &[u8]) {
        self.lock().incoming.extend(bytes.iter().copied());
    }

    /// Everything written so far.
    pub fn written(&self) -> Vec<u8> {
        self.lock().written.clone()
    }

    /// Returns and clears everything written so far.
    pub fn take_written(&self) -> Vec<u8> {
        std::mem::take(&mut self.lock().written)
    }

    /// How many times the input buffer was reset while open.
    pub fn input_resets(&self) -> usize {
        self.lock().input_resets
    }

    /// After the queued bytes are consumed, reads fail with `Closed` instead of `Timeout`.
    pub fn set_eof(&self, eof: bool) {
        self.lock().eof = eof;
    }

    /// Makes the next and later `open` calls fail, as if the port were missing.
    pub fn set_fail_open(&self, fail: bool) {
        self.lock().fail_open = fail;
    }
}

impl Transport for MockTransport {
    fn open(&mut self) -> Result<(), TransportError> {
        let mut s = self.lock();
        if s.fail_open {
            return Err(TransportError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "mock port missing",
            )));
        }
        s.open = true;
        Ok(())
    }

    fn close(&mut self) -> Result<(), TransportError> {
        self.lock().open = false;
        Ok(())
    }

    fn is_open(&self) -> bool {
        self.lock().open
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), TransportError> {
        let mut s = self.lock();
        if !s.open {
            return Err(TransportError::NotOpen);
        }
        s.written.extend_from_slice(data);
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
        let mut s = self.lock();
        if !s.open {
            return Err(TransportError::NotOpen);
        }
        if s.incoming.is_empty() {
            return Err(if s.eof {
                TransportError::Closed
            } else {
                TransportError::Timeout
            });
        }
        let n = buf.len().min(s.incoming.len());
        for slot in buf.iter_mut().take(n) {
            // Length was checked above, so pop_front cannot be None.
            *slot = s.incoming.pop_front().unwrap_or_default();
        }
        Ok(n)
    }

    fn reset_input_buffer(&mut self) -> Result<(), TransportError> {
        let mut s = self.lock();
        if !s.open {
            return Err(TransportError::NotOpen);
        }
        s.incoming.clear();
        s.input_resets += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_input_buffer_discards_unread_bytes_and_counts() {
        let mut port = MockTransport::new();
        port.open().unwrap();
        port.push_incoming(b"stale");
        port.reset_input_buffer().unwrap();
        let mut buf = [0u8; 8];
        assert!(matches!(port.read(&mut buf), Err(TransportError::Timeout)));
        assert_eq!(port.input_resets(), 1);
    }

    #[test]
    fn reset_requires_an_open_port() {
        let mut port = MockTransport::new();
        assert!(matches!(port.reset_input_buffer(), Err(TransportError::NotOpen)));
        assert!(port.reset_output_buffer().is_ok());
    }
}

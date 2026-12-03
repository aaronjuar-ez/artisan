//! Scripted transport for driver tests.
//!
//! Each write must match the next expected request exactly. The reply for that request, if
//! any, is queued for the reads that follow. A `None` reply makes the reads time out. Clones
//! share state, so a test keeps one handle to check what was sent.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use artisan_devices::transport::{Transport, TransportError};

#[derive(Default)]
struct State {
    open: bool,
    expected: VecDeque<(Vec<u8>, Option<Vec<u8>>)>,
    incoming: VecDeque<u8>,
    written: Vec<Vec<u8>>,
    input_resets: usize,
    after_reset: VecDeque<u8>,
}

#[derive(Clone, Default)]
pub struct ScriptedPort {
    state: Arc<Mutex<State>>,
}

impl ScriptedPort {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Expects a write of exactly `request`, answered by `reply` (or silence when `None`).
    pub fn expect(self, request: &[u8], reply: Option<&[u8]>) -> Self {
        self.lock()
            .expected
            .push_back((request.to_vec(), reply.map(<[u8]>::to_vec)));
        self
    }

    /// Queues bytes for the next reads without a matching write.
    pub fn push_incoming(&self, bytes: &[u8]) {
        self.lock().incoming.extend(bytes.iter().copied());
    }

    /// Expectations not yet used.
    pub fn remaining(&self) -> usize {
        self.lock().expected.len()
    }

    /// Queues bytes that arrive only after the next input reset, as a meter that streams after
    /// the host clears its buffers. Bytes already queued by [`ScriptedPort::push_incoming`] are
    /// discarded by that reset, as a real port discards them.
    pub fn push_after_reset(&self, bytes: &[u8]) {
        self.lock().after_reset.extend(bytes.iter().copied());
    }

    /// How many times the input buffer was reset while open.
    pub fn input_resets(&self) -> usize {
        self.lock().input_resets
    }

    /// Every write so far, in order.
    pub fn written(&self) -> Vec<Vec<u8>> {
        self.lock().written.clone()
    }
}

impl Transport for ScriptedPort {
    fn open(&mut self) -> Result<(), TransportError> {
        self.lock().open = true;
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
        s.written.push(data.to_vec());
        match s.expected.pop_front() {
            Some((request, reply)) if request == data => {
                if let Some(reply) = reply {
                    s.incoming.extend(reply);
                }
                Ok(())
            }
            Some((request, _)) => Err(TransportError::Io(io::Error::other(format!(
                "unexpected write {data:02X?}, expected {request:02X?}"
            )))),
            None => Err(TransportError::Io(io::Error::other(format!(
                "no expectation for write {data:02X?}"
            )))),
        }
    }

    fn reset_input_buffer(&mut self) -> Result<(), TransportError> {
        let mut s = self.lock();
        if !s.open {
            return Err(TransportError::NotOpen);
        }
        s.incoming.clear();
        let pending: Vec<u8> = s.after_reset.drain(..).collect();
        s.incoming.extend(pending);
        s.input_resets += 1;
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<usize, TransportError> {
        let mut s = self.lock();
        if !s.open {
            return Err(TransportError::NotOpen);
        }
        if s.incoming.is_empty() {
            return Err(TransportError::Timeout);
        }
        let n = buf.len().min(s.incoming.len());
        for slot in buf.iter_mut().take(n) {
            *slot = s.incoming.pop_front().unwrap_or_default();
        }
        Ok(n)
    }
}

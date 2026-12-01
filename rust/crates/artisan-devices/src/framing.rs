//! Stream framing shared by the device codecs.
//!
//! A device's `read` appends bytes from its transport into a [`FrameReader`] and asks
//! a codec's `parse_stream` function for the next frame. The codec answers with a
//! [`Parse`] result that says whether to skip bytes (garbage or a rejected frame),
//! wait for more bytes, or return a frame.

use crate::transport::{Transport, TransportError};

/// Result of trying to parse one frame from the front of a buffer.
#[derive(Debug, Clone, PartialEq)]
pub enum Parse<T> {
    /// Not enough bytes yet.
    Incomplete,
    /// Discard this many bytes from the front and try again. Always at least 1.
    Skip(usize),
    /// A complete frame occupying `len` bytes at the front of the buffer.
    Frame { value: T, len: usize },
}

/// Upper bound on buffered bytes. Older bytes are dropped beyond this, so a silent
/// or noisy device cannot grow the buffer without limit.
const MAX_BUFFERED: usize = 4096;

#[derive(Debug, Default)]
pub struct FrameReader {
    buf: Vec<u8>,
}

impl FrameReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends bytes received from outside, e.g. in tests.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
        if self.buf.len() > MAX_BUFFERED {
            let excess = self.buf.len() - MAX_BUFFERED;
            self.buf.drain(..excess);
        }
    }

    /// Reads whatever the transport has (one read call) into the buffer.
    pub fn fill(&mut self, transport: &mut dyn Transport) -> Result<(), TransportError> {
        let mut chunk = [0u8; 256];
        let n = transport.read(&mut chunk)?;
        if n == 0 {
            return Err(TransportError::Closed);
        }
        self.push(&chunk[..n]);
        Ok(())
    }

    /// Consumes and returns the next complete frame, if the buffer holds one.
    pub fn next_frame<T>(&mut self, mut parse: impl FnMut(&[u8]) -> Parse<T>) -> Option<T> {
        loop {
            match parse(&self.buf) {
                Parse::Incomplete => return None,
                Parse::Skip(n) => {
                    // A codec that returns Skip(0) would loop forever; treat it as one byte.
                    let n = n.max(1).min(self.buf.len());
                    self.buf.drain(..n);
                    if self.buf.is_empty() {
                        return None;
                    }
                }
                Parse::Frame { value, len } => {
                    self.buf.drain(..len.min(self.buf.len()));
                    return Some(value);
                }
            }
        }
    }
}

/// CRC-16/MODBUS (poly 0xA001 reflected, init 0xFFFF), as used by pymodbus' `FramerRTU.compute_CRC`.
pub fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_matches_modbus_check_value() {
        // Standard CRC-16/MODBUS check value for the ASCII string "123456789".
        assert_eq!(crc16_modbus(b"123456789"), 0x4B37);
    }

    #[test]
    fn crc16_of_empty_input_is_init_value() {
        assert_eq!(crc16_modbus(&[]), 0xFFFF);
    }

    #[test]
    fn next_frame_skips_garbage_then_returns_frame() {
        let mut r = FrameReader::new();
        r.push(&[0x00, 0x11, 0x42, 0x43]);
        let got = r.next_frame(|buf| {
            if let Some(pos) = buf.iter().position(|&b| b == 0x42) {
                if pos > 0 {
                    return Parse::Skip(pos);
                }
                return Parse::Frame {
                    value: buf[0],
                    len: 1,
                };
            }
            Parse::Incomplete
        });
        assert_eq!(got, Some(0x42));
        // The 0x43 byte stays buffered for the next frame.
        let next = r.next_frame(|buf| {
            if buf.is_empty() {
                Parse::Incomplete
            } else {
                Parse::Frame {
                    value: buf[0],
                    len: 1,
                }
            }
        });
        assert_eq!(next, Some(0x43));
    }

    #[test]
    fn next_frame_treats_zero_skip_as_one_byte() {
        let mut r = FrameReader::new();
        r.push(&[1, 2]);
        let mut calls = 0;
        let got: Option<u8> = r.next_frame(|buf| {
            calls += 1;
            if buf.len() > 1 {
                Parse::Skip(0)
            } else {
                Parse::Frame {
                    value: buf[0],
                    len: 1,
                }
            }
        });
        assert_eq!(got, Some(2));
        assert!(calls >= 2);
    }

    #[test]
    fn push_caps_buffer_and_keeps_newest_bytes() {
        let mut r = FrameReader::new();
        r.push(&vec![0u8; MAX_BUFFERED]);
        r.push(&[7, 8, 9]);
        let mut seen = Vec::new();
        let _ = r.next_frame(|buf| {
            seen = buf.to_vec();
            Parse::<()>::Incomplete
        });
        assert_eq!(seen.len(), MAX_BUFFERED);
        assert_eq!(&seen[seen.len() - 3..], &[7, 8, 9]);
    }
}

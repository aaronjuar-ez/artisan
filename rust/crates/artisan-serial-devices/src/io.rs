//! Byte-level helpers shared by the drivers.
//!
//! pyserial's `read(n)` and `readline()` return whatever arrived when the port times out.
//! These helpers keep that behaviour on top of [`Transport`], where a
//! [`TransportError::Timeout`] ends the read with the bytes received so far. Other transport
//! errors are returned to the caller.

use artisan_devices::transport::{Transport, TransportError};

/// Reads up to `n` bytes, like pyserial `read(n)`. A timeout ends the read early and returns
/// the bytes received so far. The read never takes more than `n` bytes.
pub fn read_up_to(transport: &mut dyn Transport, n: usize) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::with_capacity(n);
    let mut chunk = [0u8; 64];
    while out.len() < n {
        let want = (n - out.len()).min(chunk.len());
        match transport.read(&mut chunk[..want]) {
            Ok(0) => break,
            Ok(k) => out.extend_from_slice(&chunk[..k]),
            Err(TransportError::Timeout) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Reads one byte at a time until `eol` ends the buffer or the read times out, like pyserial
/// `readline()` and `readline_terminated()`. Byte-wise reads never take bytes past the terminator.
pub fn read_until(transport: &mut dyn Transport, eol: &[u8]) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match transport.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                out.push(byte[0]);
                if out.ends_with(eol) {
                    break;
                }
            }
            Err(TransportError::Timeout) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Python `reset_input_buffer()` then `reset_output_buffer()`, as the drivers call them before a
/// request. Input is cleared first so a late reply to an earlier request is not read as this one's.
pub fn reset_buffers(transport: &mut dyn Transport) -> Result<(), TransportError> {
    transport.reset_input_buffer()?;
    transport.reset_output_buffer()
}

/// Opens the transport if it is closed. The Python drivers call `openport()` at the same point,
/// so a port closed after an error is reopened by the next read.
pub fn ensure_open(transport: &mut dyn Transport) -> Result<(), TransportError> {
    if transport.is_open() {
        Ok(())
    } else {
        transport.open()
    }
}

/// Python `text[:-2]`: drops the last two characters (the `\r\n` ending of a reply).
pub fn drop_last2(text: &str) -> &str {
    let cut = text
        .char_indices()
        .rev()
        .nth(1)
        .map_or(0, |(index, _)| index);
    &text[..cut]
}

/// Python `hex2int(hi, lo)`: `hi * 256 + lo`, a big-endian 16-bit value.
pub fn be16(hi: u8, lo: u8) -> u16 {
    (u16::from(hi) << 8) | u16::from(lo)
}

/// Python `fromCtoFstrict`. The `-1` sentinel passes through unchanged.
pub fn c_to_f(celsius: f64) -> f64 {
    if celsius == -1.0 {
        celsius
    } else {
        celsius * 9.0 / 5.0 + 32.0
    }
}

/// Python `fromFtoCstrict`. The `-1` sentinel passes through unchanged.
pub fn f_to_c(fahrenheit: f64) -> f64 {
    if fahrenheit == -1.0 {
        fahrenheit
    } else {
        (fahrenheit - 32.0) * (5.0 / 9.0)
    }
}

/// Python `float(text)` on a reply fragment. `None` where Python raises `ValueError`.
pub fn py_float(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok()
}

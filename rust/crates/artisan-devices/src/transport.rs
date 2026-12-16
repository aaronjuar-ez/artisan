//! Byte-stream abstraction under every device.

/// Errors from a transport.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("transport is not open")]
    NotOpen,
    /// No data arrived within the transport's read timeout.
    #[error("timed out waiting for data")]
    Timeout,
    /// The peer closed the connection.
    #[error("connection closed")]
    Closed,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A bidirectional byte stream. Blocking, with a read timeout set by the implementation.
pub trait Transport: Send {
    /// Opens the stream. Opening an open transport is an error-free no-op.
    fn open(&mut self) -> Result<(), TransportError>;
    /// Closes the stream. Closing a closed transport is an error-free no-op.
    fn close(&mut self) -> Result<(), TransportError>;
    fn is_open(&self) -> bool;
    /// Writes all of `data` or fails.
    fn write_all(&mut self, data: &[u8]) -> Result<(), TransportError>;
    /// Reads up to `buf.len()` bytes. Returns [`TransportError::Timeout`] when nothing
    /// arrives within the read timeout, and [`TransportError::Closed`] at end of stream.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, TransportError>;
    /// Discards bytes received but not yet read (Python `reset_input_buffer`). Called before a
    /// request so a late reply to an earlier one is not taken as this one's answer. The default
    /// does nothing, which suits transports with no buffer to clear.
    fn reset_input_buffer(&mut self) -> Result<(), TransportError> {
        Ok(())
    }
    /// Discards bytes written but not yet sent (Python `reset_output_buffer`). The default does
    /// nothing.
    fn reset_output_buffer(&mut self) -> Result<(), TransportError> {
        Ok(())
    }
}

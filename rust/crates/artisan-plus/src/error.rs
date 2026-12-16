//! Error type shared by the plus modules.

use thiserror::Error;

/// Errors from the artisan.plus client.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PlusError {
    /// The server could not be reached (DNS failure, refused or dropped connection).
    #[error("offline: {0}")]
    Offline(String),
    /// The request timed out.
    #[error("request timed out: {0}")]
    Timeout(String),
    /// TLS certificate or handshake failure.
    #[error("TLS error: {0}")]
    Tls(String),
    /// Any other transport failure.
    #[error("transport error: {0}")]
    Transport(String),
    /// HTTP 401: the session token is missing or expired.
    #[error("unauthorized (401)")]
    Unauthorized,
    /// HTTP 429: too many requests.
    #[error("too many requests (429)")]
    RateLimited,
    /// Any other HTTP error status.
    #[error("HTTP status {status}")]
    Status {
        /// The HTTP status code.
        status: u16,
    },
    /// A response body that is empty or not valid for its content type.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    /// Login was refused. The message is the server's error text if it sent one.
    #[error("authentication failed: {0}")]
    AuthRejected(String),
    /// No session and no stored password to log in with.
    #[error("not authenticated")]
    NotAuthenticated,
    /// The credential store failed.
    #[error("credential store: {0}")]
    Credentials(String),
    /// Local file storage failed.
    #[error("storage: {0}")]
    Storage(String),
}

impl PlusError {
    /// Maps a non-success HTTP status to its error kind.
    #[must_use]
    pub fn from_status(status: u16) -> Self {
        match status {
            401 => Self::Unauthorized,
            429 => Self::RateLimited,
            _ => Self::Status { status },
        }
    }
}

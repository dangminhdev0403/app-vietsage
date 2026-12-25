//! Domain error types for `vietsage-core`.

use thiserror::Error;

/// Convenience result alias for `vietsage-core` operations.
pub type CoreResult<T> = Result<T, CoreError>;

/// Recoverable errors returned across the FFI / domain boundary.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Rejects non-HTTPS or malformed API base URLs.
    #[error("insecure HTTP API URL is rejected: {url}")]
    InsecureApiUrl {
        /// The rejected URL string.
        url: String,
    },

    /// Represents invalid or unparseable input data.
    #[error("invalid input: {reason}")]
    InvalidInput {
        /// Human-readable explanation of what failed validation.
        reason: String,
    },

    /// Represents network or transport failures.
    #[error("network error: {message}")]
    Network {
        /// Human-readable network failure description.
        message: String,
    },

    /// Represents an API error returned by the VietSage server.
    #[error("{message}")]
    Api {
        /// HTTP status code if available.
        status_code: Option<u16>,
        /// Optional backend error code.
        error_code: Option<String>,
        /// Human-readable error message.
        message: String,
    },

    /// Represents JSON serialization or deserialization failures.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// Represents local SQLite database failures.
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),

    /// Represents local filesystem I/O failures.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Represents Excel export generation failures.
    #[error("excel export error: {message}")]
    Excel {
        /// Human-readable Excel generation error.
        message: String,
    },
}

impl From<reqwest::Error> for CoreError {
    fn from(err: reqwest::Error) -> Self {
        Self::Network {
            message: err.to_string(),
        }
    }
}

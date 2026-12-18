//! Error type shared by the Phoenix API client and endpoint discovery.

use std::error::Error;
use std::fmt;

use reqwest::StatusCode;

/// Boxed error cause carried by transport failures.
type BoxError = Box<dyn Error + Send + Sync>;

/// Errors produced while resolving endpoints or talking to the Phoenix gateway.
#[derive(Debug)]
pub enum ApiError {
    /// Configuration required by the client is missing or invalid.
    Configuration {
        /// Dotted field that failed validation.
        field: String,
        /// Why the field is invalid.
        message: String,
    },
    /// The request could not be sent or its response could not be read.
    Transport {
        /// Request path that failed.
        path: String,
        /// Underlying transport error.
        source: BoxError,
    },
    /// The gateway answered with a non-success HTTP status.
    Status {
        /// HTTP status returned by the gateway.
        code: StatusCode,
        /// Request path that was answered.
        path: String,
        /// Response body kept as text because error bodies are not always JSON.
        body: String,
    },
    /// A response body was not valid JSON for the requested type.
    Decode {
        /// Request path whose response failed to decode.
        path: String,
        /// Underlying JSON error.
        source: serde_json::Error,
    },
    /// A streaming response failed while it was being consumed.
    Stream {
        /// Request path whose stream failed.
        path: String,
        /// Human-readable stream failure.
        message: String,
    },
}

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration { field, message } => {
                write!(formatter, "invalid configuration `{field}`: {message}")
            }
            Self::Transport { path, source } => {
                write!(formatter, "request `{path}` failed: {source}")
            }
            Self::Status { code, path, body } => {
                write!(formatter, "request `{path}` returned {code}: {body}")
            }
            Self::Decode { path, source } => {
                write!(
                    formatter,
                    "failed to decode response for `{path}`: {source}"
                )
            }
            Self::Stream { path, message } => {
                write!(formatter, "stream `{path}` failed: {message}")
            }
        }
    }
}

impl Error for ApiError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Transport { source, .. } => Some(source.as_ref()),
            Self::Decode { source, .. } => Some(source),
            Self::Configuration { .. } | Self::Status { .. } | Self::Stream { .. } => None,
        }
    }
}

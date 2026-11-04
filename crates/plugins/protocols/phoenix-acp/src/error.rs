//! The error type shared by the ACP server and its backend.

use serde_json::Value;

/// A JSON-RPC error code.
pub mod code {
    /// The message was not valid JSON.
    pub const PARSE_ERROR: i32 = -32700;
    /// The message was not a valid JSON-RPC request.
    pub const INVALID_REQUEST: i32 = -32600;
    /// The method is not one this agent answers.
    pub const METHOD_NOT_FOUND: i32 = -32601;
    /// The parameters were wrong.
    pub const INVALID_PARAMS: i32 = -32602;
    /// The agent failed.
    pub const INTERNAL_ERROR: i32 = -32603;
    /// The session does not exist.
    pub const SESSION_NOT_FOUND: i32 = -32002;
    /// The request was refused.
    pub const REQUEST_REFUSED: i32 = -32003;
}

/// A failure the ACP layer can report to a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpError {
    /// The JSON-RPC error code.
    pub code: i32,
    /// A short, secret-free explanation.
    pub message: String,
    /// Optional structured detail.
    pub data: Option<Value>,
}

impl AcpError {
    /// An error with an explicit code.
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// The method is not one this agent answers.
    pub fn method_not_found(method: &str) -> Self {
        Self::new(code::METHOD_NOT_FOUND, format!("unknown method `{method}`"))
    }

    /// The parameters were wrong.
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(code::INVALID_PARAMS, message)
    }

    /// The session does not exist.
    pub fn session_not_found(session_id: &str) -> Self {
        Self::new(
            code::SESSION_NOT_FOUND,
            format!("session `{session_id}` was not found"),
        )
    }

    /// The agent failed.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(code::INTERNAL_ERROR, message)
    }

    /// The request was refused.
    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(code::REQUEST_REFUSED, message)
    }

    /// Attach structured detail.
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }
}

impl std::fmt::Display for AcpError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for AcpError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_error_codes_are_the_standard_ones() {
        assert_eq!(code::PARSE_ERROR, -32700);
        assert_eq!(code::METHOD_NOT_FOUND, -32601);
    }

    #[test]
    fn an_unknown_method_names_itself() {
        let error = AcpError::method_not_found("session/nope");
        assert!(error.message.contains("session/nope"));
    }
}

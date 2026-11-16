use serde_json::Value;

pub mod code {
    pub const PARSE_ERROR: i32 = -32700;
    pub const INVALID_REQUEST: i32 = -32600;
    pub const METHOD_NOT_FOUND: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL_ERROR: i32 = -32603;
    pub const SESSION_NOT_FOUND: i32 = -32002;
    pub const REQUEST_REFUSED: i32 = -32003;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpError {
    pub code: i32,
    pub message: String,
    pub data: Option<Value>,
}

impl AcpError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(code::METHOD_NOT_FOUND, format!("unknown method `{method}`"))
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(code::INVALID_PARAMS, message)
    }

    pub fn session_not_found(session_id: &str) -> Self {
        Self::new(
            code::SESSION_NOT_FOUND,
            format!("session `{session_id}` was not found"),
        )
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(code::INTERNAL_ERROR, message)
    }

    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(code::REQUEST_REFUSED, message)
    }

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

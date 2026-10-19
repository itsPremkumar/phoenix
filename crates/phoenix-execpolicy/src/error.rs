//! Policy errors with optional source locations.

use std::fmt;

/// Result alias for the execpolicy engine.
pub type Result<T> = std::result::Result<T, Error>;

/// One-based position inside a `.rules` file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextPosition {
    pub line: usize,
    pub column: usize,
}

/// Where in a `.rules` file an error was found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ErrorLocation {
    pub path: String,
    pub position: TextPosition,
}

/// A parser, validation or I/O error from the execpolicy engine.
///
/// Errors carry a message and, when known, the file position they were found at; `Display`
/// renders `path:line:column: message` in that case.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Error {
    message: String,
    location: Option<ErrorLocation>,
}

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            location: None,
        }
    }

    pub(crate) fn invalid_decision(raw: &str) -> Self {
        Self::new(format!("invalid decision: {raw}"))
    }

    pub(crate) fn invalid_pattern(message: impl Into<String>) -> Self {
        Self::new(format!("invalid pattern element: {}", message.into()))
    }

    pub(crate) fn invalid_example(message: impl Into<String>) -> Self {
        Self::new(format!("invalid example: {}", message.into()))
    }

    pub(crate) fn invalid_rule(message: impl Into<String>) -> Self {
        Self::new(format!("invalid rule: {}", message.into()))
    }

    /// Attach `location` unless one is already recorded.
    pub(crate) fn or_location(self, location: ErrorLocation) -> Self {
        if self.location.is_some() {
            self
        } else {
            Self {
                message: self.message,
                location: Some(location),
            }
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn location(&self) -> Option<&ErrorLocation> {
        self.location.as_ref()
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.location {
            Some(location) => write!(
                formatter,
                "{}:{}:{}: {}",
                location.path, location.position.line, location.position.column, self.message
            ),
            None => formatter.write_str(&self.message),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn located_errors_render_the_file_position() {
        let error = Error::new("invalid decision: deny").or_location(ErrorLocation {
            path: "rules/default.rules".into(),
            position: TextPosition { line: 3, column: 5 },
        });
        assert_eq!(
            error.to_string(),
            "rules/default.rules:3:5: invalid decision: deny"
        );
    }

    #[test]
    fn unlocated_errors_render_only_the_message() {
        let error = Error::invalid_decision("nope");
        assert_eq!(error.to_string(), "invalid decision: nope");
        assert!(error.location().is_none());
    }
}

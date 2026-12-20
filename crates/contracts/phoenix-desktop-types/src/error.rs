//! Typed errors shared across the desktop embodiment contracts.
//!
//! Every variant names the offending value or operation so callers can act on
//! the failure; there are deliberately no `From<String>` conversions.

use thiserror::Error;

/// Failures raised by a desktop driver or the contracts it validates.
#[derive(Debug, Error)]
pub enum DesktopError {
    /// A caller supplied a value that cannot be used.
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// The platform cannot provide the requested capability.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// An observation ID no longer describes the current screen.
    #[error("stale observation: {0}")]
    StaleObservation(u64),
    /// The operating system refused the operation.
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    /// An operating-system operation failed.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Failures raised by the control session owner.
#[derive(Debug, Error)]
pub enum ControlError {
    /// The request does not fit the session's current state.
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    /// The desktop driver failed.
    #[error(transparent)]
    Driver(#[from] DesktopError),
    /// The HUD overlay failed.
    #[error("overlay error: {0}")]
    Overlay(String),
    /// Policy refused the action.
    #[error("denied: {0}")]
    Denied(String),
}

/// Failures raised by a native HUD overlay.
#[derive(Debug, Error)]
pub enum OverlayError {
    /// The platform has no overlay backend.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// The platform backend failed.
    #[error("platform error: {0}")]
    Platform(String),
}

/// Failures raised by grounding or verification models.
#[derive(Debug, Error)]
pub enum ModelError {
    /// The model configuration is incomplete or invalid.
    #[error("config error: {0}")]
    Config(String),
    /// The model endpoint cannot be reached.
    #[error("unavailable: {0}")]
    Unavailable(String),
    /// The model answered in a shape the caller cannot use.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
}

#[cfg(test)]
mod tests {
    use super::DesktopError;

    #[test]
    fn errors_name_the_offending_value() {
        let error = DesktopError::StaleObservation(7);
        assert!(error.to_string().contains('7'));
    }
}

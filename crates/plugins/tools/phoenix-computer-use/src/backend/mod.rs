//! The desktop backend contract and its implementations.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::{ComputerError, ToolErrorCode};
use crate::policy::{ComputerAction, Target};
use crate::protocol::Identity;
use crate::session::{BoundedText, Screenshot};

pub mod fake;
pub mod native;

/// The named state of a platform capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityState {
    Available,
    NotInstalled,
    NotConfigured,
    PermissionDenied,
    UnsupportedPlatform,
    WaylandLimited,
}

impl CapabilityState {
    /// The most honest state for one failure.
    #[must_use]
    pub fn from_error(error: &ComputerError) -> Self {
        match error {
            ComputerError::NotConfigured => Self::NotConfigured,
            ComputerError::Tool { code, .. } => match code {
                ToolErrorCode::PermissionRequired => Self::PermissionDenied,
                ToolErrorCode::Unsupported | ToolErrorCode::DisplayUnavailable => {
                    Self::UnsupportedPlatform
                }
                _ => Self::NotInstalled,
            },
            // A missing binary, a failed spawn or an unusable process all mean
            // the capability is not installed on this host.
            _ => Self::NotInstalled,
        }
    }
}

/// What the driver reports about permissions and identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DoctorReport {
    pub state: CapabilityState,
    pub permissions_ok: bool,
    pub accessibility: Option<bool>,
    pub missing: Vec<String>,
    pub fixes: Vec<String>,
    pub text: Option<String>,
    pub identity: Option<Identity>,
    pub note: Option<String>,
}

/// One bounded observation of a desktop window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub app: String,
    pub window: Option<String>,
    pub frontmost_app: Option<String>,
    pub frontmost_window: Option<String>,
    pub platform: Option<String>,
    pub source: Option<String>,
    pub tree: BoundedText,
    pub screenshot: Option<Screenshot>,
    pub screenshot_note: Option<String>,
    /// Element indices that look like password or secure fields.
    pub secure_elements: BTreeSet<u64>,
    pub displays: Vec<crate::protocol::DisplayInfo>,
    pub pid: Option<u32>,
    pub window_id: Option<i64>,
    pub note: Option<String>,
}

/// What one executed action did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionResult {
    pub action: String,
    pub app: String,
    pub ok: bool,
    pub waited_ms: Option<u64>,
    /// The post-action tree when the driver attached one.
    pub tree: Option<BoundedText>,
    pub note: Option<String>,
}

/// Observe and act on one desktop, synchronously.
///
/// Implementations are shared across tasks, so every method takes `&self`;
/// callers run them on a blocking thread.
pub trait DesktopBackend: Send + Sync + std::fmt::Debug {
    /// Report permissions and platform state.
    ///
    /// # Errors
    ///
    /// Returns a [`ComputerError`] when the driver cannot be asked.
    fn doctor(&self) -> Result<DoctorReport, ComputerError>;

    /// Read one bounded window observation.
    ///
    /// # Errors
    ///
    /// Returns a [`ComputerError`] for policy refusals and driver failures.
    fn observe(&self, target: &Target) -> Result<Observation, ComputerError>;

    /// Run one typed action.
    ///
    /// # Errors
    ///
    /// Returns a [`ComputerError`] for policy refusals and driver failures.
    fn act(&self, action: &ComputerAction) -> Result<ActionResult, ComputerError>;
}

/// A backend that answers every request with one typed failure.
#[derive(Debug, Clone)]
pub struct UnavailableBackend {
    state: CapabilityState,
    error: ComputerError,
}

impl UnavailableBackend {
    #[must_use]
    pub fn new(error: ComputerError) -> Self {
        let state = CapabilityState::from_error(&error);
        Self { state, error }
    }

    #[must_use]
    pub fn state(&self) -> &CapabilityState {
        &self.state
    }

    #[must_use]
    pub fn error(&self) -> &ComputerError {
        &self.error
    }
}

impl DesktopBackend for UnavailableBackend {
    fn doctor(&self) -> Result<DoctorReport, ComputerError> {
        Ok(DoctorReport {
            state: self.state.clone(),
            permissions_ok: false,
            accessibility: None,
            missing: Vec::new(),
            fixes: Vec::new(),
            text: None,
            identity: None,
            note: Some(self.error.to_string()),
        })
    }

    fn observe(&self, _target: &Target) -> Result<Observation, ComputerError> {
        Err(self.error.clone())
    }

    fn act(&self, _action: &ComputerAction) -> Result<ActionResult, ComputerError> {
        Err(self.error.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unavailable_backend_reports_its_state_and_refuses_work() {
        let backend = UnavailableBackend::new(ComputerError::NotConfigured);
        assert_eq!(backend.state(), &CapabilityState::NotConfigured);
        let doctor = backend.doctor().unwrap();
        assert_eq!(doctor.state, CapabilityState::NotConfigured);
        assert!(!doctor.permissions_ok);
        assert!(doctor.note.unwrap().contains("not configured"));
        assert!(matches!(
            backend.observe(&Target::new("notepad.exe")),
            Err(ComputerError::NotConfigured)
        ));
    }

    #[test]
    fn a_missing_binary_is_not_installed() {
        let backend = UnavailableBackend::new(ComputerError::NotInstalled {
            binary: "computer-use".into(),
        });
        assert_eq!(backend.state(), &CapabilityState::NotInstalled);
    }

    #[test]
    fn permission_failures_map_to_permission_denied() {
        let error = ComputerError::Tool {
            code: ToolErrorCode::PermissionRequired,
            message: "screen recording".into(),
        };
        assert_eq!(
            CapabilityState::from_error(&error),
            CapabilityState::PermissionDenied
        );
    }
}

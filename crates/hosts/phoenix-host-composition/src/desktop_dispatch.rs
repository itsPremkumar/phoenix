//! Host implementation of the API's desktop dispatch seam and of the MCP
//! desktop tools' control locator.
//!
//! [`ControlDispatch`] adapts the `ControlService` registered by
//! `phoenix.desktop.control` to [`phoenix_api_kernel::DesktopDispatch`], and
//! [`install`] hands it to the API through
//! [`phoenix_tools::ToolRegistry`]'s typed runtime-service registry.
//! [`McpDesktopControl`] adapts the same control handle to the MCP desktop
//! server's narrower trait, and [`install_mcp_control`] installs it in the
//! locator that server reads. Both seams exist only when the desktop plugins
//! are composed (`[tools] computer_control` enabled and the `desktop` feature
//! compiled in); without them nothing is registered and the MCP tools answer
//! their typed `unavailable` error.
//!
//! # Construction order
//!
//! `phoenix-api` constructs `AppState` after this composition returns, from an
//! explicit field list owned by another crate. Rather than add a field every
//! construction site would have to set, the handle travels inside the
//! `ToolRegistry` that `AppState` already owns; the registry is a typed
//! service locator shared by clones, so the later `AppState` reads the same
//! handle. Revising that field list to carry the seam directly is a
//! `phoenix-api` change, not a composition change.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_api_kernel::{
    DesktopCommand, DesktopDispatch, DesktopDispatchError, DesktopDispatchHandle, DesktopReceipt,
    DesktopSessionStatus, DesktopSubmission,
};
use phoenix_desktop_control::{ControlHandle, ControlService, CONTROL_SERVICE};
use phoenix_desktop_types::{
    Action, ControlError, Envelope, Observation, OverlayShape, SessionState, Status,
};
use phoenix_mcp::servers::desktop::{DesktopControl, DesktopControlLocator};

/// Adapter from one control session handle to the API seam.
#[derive(Debug, Clone)]
pub struct ControlDispatch {
    control: ControlHandle,
}

impl ControlDispatch {
    /// Adapt `control`.
    #[must_use]
    pub fn new(control: ControlHandle) -> Self {
        Self { control }
    }
}

/// Map a control-session refusal onto the API seam's typed error.
fn dispatch_error(error: ControlError) -> DesktopDispatchError {
    match error {
        ControlError::Denied(reason) => DesktopDispatchError::Denied(reason),
        ControlError::InvalidRequest(reason) => DesktopDispatchError::Invalid(reason),
        ControlError::Driver(error) => {
            DesktopDispatchError::Unavailable(format!("the desktop driver failed: {error}"))
        }
        ControlError::Overlay(reason) => {
            DesktopDispatchError::Unavailable(format!("the desktop overlay failed: {reason}"))
        }
    }
}

#[async_trait]
impl DesktopDispatch for ControlDispatch {
    fn status(&self) -> DesktopSessionStatus {
        let status = self.control.status();
        DesktopSessionStatus {
            state: status.state,
            revision: status.revision,
            review_id: status.review_id,
        }
    }

    async fn submit(
        &self,
        command: DesktopCommand,
    ) -> Result<DesktopSubmission, DesktopDispatchError> {
        let status = self.control.status();
        if command.revision != status.revision {
            return Err(DesktopDispatchError::StaleRevision {
                expected: command.revision,
                current: status.revision,
            });
        }
        if status.state == SessionState::Reviewing {
            // A review is pending and only the local HUD can clear it. The id
            // names the session's review; it is not a confirmation that this
            // command was the one parked.
            return match status.review_id {
                Some(review_id) => Ok(DesktopSubmission::PendingReview { review_id }),
                None => Err(DesktopDispatchError::Unavailable(
                    "the session is reviewing without a review id".into(),
                )),
            };
        }
        if status.state != SessionState::Active {
            let state = status.state;
            return Err(DesktopDispatchError::Unavailable(format!(
                "the session is {state:?} and accepts no actions"
            )));
        }
        // The caller's observation id is correlation only: the session
        // captures fresh server-owned evidence and binds the action to it.
        let observation = self.control.capture().await.map_err(dispatch_error)?;
        self.control
            .submit(
                Envelope {
                    observation_id: observation.id,
                    revision: status.revision,
                },
                command.action,
            )
            .map_err(dispatch_error)?;
        Ok(DesktopSubmission::Accepted(DesktopReceipt {
            session: command.session,
            request_id: command.request_id,
            observation_id: observation.id,
            revision: status.revision,
        }))
    }
}

/// Register the composed control session as the API's dispatch seam.
///
/// The handle is stored in [`phoenix_tools::ToolRegistry`]'s typed
/// runtime-service registry because `AppState` is constructed later by
/// `phoenix-api` from an explicit field list;
/// `AppState::desktop_dispatch` reads it back from the registry it already
/// owns.
///
/// # Errors
///
/// Returns the plugin error when the control service is not registered, and
/// the registry error when a dispatch seam is already installed.
pub fn install(
    tools: phoenix_tools::ToolRegistry,
    plugin_host: &phoenix_plugins::PluginHost,
) -> Result<phoenix_tools::ToolRegistry, Box<dyn std::error::Error + Send + Sync>> {
    let control = plugin_host.service::<ControlService>(CONTROL_SERVICE)?;
    let dispatch: Arc<dyn DesktopDispatch> = Arc::new(ControlDispatch::new(control.control()));
    Ok(tools.with_runtime_service(Arc::new(DesktopDispatchHandle::new(dispatch)))?)
}

/// Adapter from one control session handle to the MCP desktop tools.
///
/// `observe` captures through the owner and `act` submits the envelope-bound
/// action; the MCP server keeps its own sentinel and action validation before
/// calling `act`, so this adapter adds no second input path. `status`, `stop`
/// and `resume` map straight onto the handle, which keeps `session_stop`
/// independent of any in-flight action.
#[derive(Debug, Clone)]
pub struct McpDesktopControl {
    control: ControlHandle,
}

impl McpDesktopControl {
    /// Adapt `control`.
    #[must_use]
    pub fn new(control: ControlHandle) -> Self {
        Self { control }
    }
}

#[async_trait]
impl DesktopControl for McpDesktopControl {
    async fn observe(&self) -> Result<Observation, ControlError> {
        self.control.capture().await
    }

    async fn act(&self, envelope: Envelope, action: Action) -> Result<(), ControlError> {
        self.control.submit(envelope, action)
    }

    async fn annotate(&self, shapes: Vec<OverlayShape>) -> Result<(), ControlError> {
        self.control.annotate(shapes).await
    }

    fn status(&self) -> Status {
        self.control.status()
    }

    async fn stop(&self) -> Result<(), ControlError> {
        self.control.stop().await
    }

    async fn resume(&self) -> Result<(), ControlError> {
        self.control.resume().await
    }
}

/// Install the composed control session in the MCP desktop server's locator.
///
/// The MCP desktop server resolves its [`DesktopControl`] from `locator`, and
/// the production composition passes the process-wide one. The install is
/// idempotent: a second activation replaces the previously installed adapter
/// (the locator drops the replaced one), and a composition without desktop
/// control removes any installed adapter, so a plugin reload never leaves a
/// stale session reachable.
///
/// # Errors
///
/// Returns the plugin error when the control service is not registered.
pub fn install_mcp_control(
    locator: &DesktopControlLocator,
    plugin_host: &phoenix_plugins::PluginHost,
    composed: bool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !composed {
        drop(locator.clear());
        return Ok(());
    }
    let control = plugin_host.service::<ControlService>(CONTROL_SERVICE)?;
    locator.install(Arc::new(McpDesktopControl::new(control.control())));
    Ok(())
}

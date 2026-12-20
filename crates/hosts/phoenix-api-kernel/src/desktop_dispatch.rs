//! Host-owned seam between the HTTP routes and the desktop control session.
//!
//! The kernel must not depend on a desktop plugin crate, and a desktop plugin
//! must not see the HTTP layer. This module owns the narrow contract between
//! them: [`DesktopDispatch`] is implemented by `phoenix-host-composition` over
//! the `ControlService` that `phoenix.desktop.control` registers, and the
//! operator route reaches it through
//! [`AppState::desktop_dispatch`](crate::AppState::desktop_dispatch).
//!
//! The seam is optional. A host that did not compose the desktop plugins
//! answers `None`, and the route keeps its documented `503` for a well-formed
//! versioned command instead of pretending to execute it.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_desktop_types::{Action, ObservationId, SessionState};

/// The desktop session's authoritative status.
///
/// `revision` is the value a versioned dispatch command must carry: it is
/// bumped on every session transition, so a command planned against an older
/// status is refused as stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopSessionStatus {
    /// Lifecycle state of the session.
    pub state: SessionState,
    /// Monotonic session revision.
    pub revision: u64,
    /// Pending local review while `state` is [`SessionState::Reviewing`].
    pub review_id: Option<u64>,
}

/// One validated versioned dispatch command.
///
/// The identifiers are correlation only. The session re-resolves every target
/// against its own fresh capture and never treats the caller's observation id,
/// pixels or claimed identity as evidence.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopCommand {
    /// Session the command addresses.
    ///
    /// The current host owns exactly one control session, so this is echoed
    /// in the receipt for correlation rather than used to select one.
    pub session: String,
    /// Idempotency key of the command.
    pub request_id: String,
    /// Observation the caller planned against; correlation only.
    pub observation_id: String,
    /// Session revision the caller planned against.
    pub revision: u64,
    /// Action to execute, validated and re-resolved by the session.
    pub action: Action,
}

/// Correlation data for one queued command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopReceipt {
    /// Session that accepted the command.
    pub session: String,
    /// Idempotency key echoed from the command.
    pub request_id: String,
    /// Observation the session bound the action to.
    pub observation_id: ObservationId,
    /// Session revision at submission time.
    pub revision: u64,
}

/// What the session did with a submitted command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopSubmission {
    /// The action was queued for execution.
    Accepted(DesktopReceipt),
    /// A local review is pending; only the local HUD can confirm or cancel it.
    PendingReview {
        /// Identifier of the pending review.
        review_id: u64,
    },
}

/// Why the desktop session refused a command.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DesktopDispatchError {
    /// The command was planned against a different session revision.
    #[error(
        "the dispatch revision {expected} is stale; the desktop session is at revision {current}"
    )]
    StaleRevision {
        /// Revision the command carried.
        expected: u64,
        /// Current session revision.
        current: u64,
    },
    /// The session cannot accept actions in its current state.
    #[error("the desktop control session is unavailable: {0}")]
    Unavailable(String),
    /// The session's safety gates denied the action.
    #[error("the desktop session denied the action: {0}")]
    Denied(String),
    /// The command or its action is malformed for the session.
    #[error("the desktop session refused the command: {0}")]
    Invalid(String),
}

/// The host's desktop control session, as the HTTP routes see it.
///
/// Implemented by `phoenix-host-composition` over the control handle the
/// `phoenix.desktop.control` plugin registers. The trait carries only what the
/// operator route needs: the authoritative revision and submission of one
/// typed command.
#[async_trait]
pub trait DesktopDispatch: Send + Sync {
    /// Snapshot the session's authoritative status.
    #[must_use]
    fn status(&self) -> DesktopSessionStatus;

    /// Submit `command` to the session.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopDispatchError`] when the revision is stale, the
    /// session is unavailable, the action is denied or the command is
    /// malformed.
    async fn submit(
        &self,
        command: DesktopCommand,
    ) -> Result<DesktopSubmission, DesktopDispatchError>;
}

/// Typed wrapper that carries a [`DesktopDispatch`] through the tool registry.
///
/// `AppState` is constructed by `phoenix-api` from an explicit field list, so
/// the host hands the session over through
/// [`phoenix_tools::ToolRegistry`]'s typed runtime-service registry instead of
/// adding a field every construction site (including test fixtures) would have
/// to set. The wrapper is sized because the registry's downcast requires a
/// sized type; `dyn DesktopDispatch` itself is unsized.
#[derive(Clone)]
pub struct DesktopDispatchHandle {
    dispatch: Arc<dyn DesktopDispatch>,
}

impl DesktopDispatchHandle {
    /// Wrap one session handle.
    #[must_use]
    pub fn new(dispatch: Arc<dyn DesktopDispatch>) -> Self {
        Self { dispatch }
    }

    /// The wrapped session handle.
    #[must_use]
    pub fn dispatch(&self) -> Arc<dyn DesktopDispatch> {
        Arc::clone(&self.dispatch)
    }
}

impl fmt::Debug for DesktopDispatchHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DesktopDispatchHandle")
            .finish_non_exhaustive()
    }
}

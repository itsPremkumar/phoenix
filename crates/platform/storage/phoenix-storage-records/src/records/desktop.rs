//! Record rows for the desktop embodiment domain.
//!
//! These are metadata rows only: an observation references a recorded
//! artifact by pointer (`artifact_ref`), never frame bytes. The matching
//! schema lives in `0118_desktop_embodiment.surql` and the repository contract
//! in `phoenix-storage-contracts::desktop_repository`.

/// A session that has been created but is not driving the desktop yet.
pub const SESSION_STATUS_IDLE: &str = "idle";
/// A session that owns the desktop and may issue actions.
pub const SESSION_STATUS_ACTIVE: &str = "active";
/// A session paused by takeover or policy.
pub const SESSION_STATUS_PAUSED: &str = "paused";
/// A session waiting for a local confirm gate.
pub const SESSION_STATUS_REVIEWING: &str = "reviewing";
/// A session whose HUD annotation is being edited.
pub const SESSION_STATUS_EDITING: &str = "editing";
/// A session that has ended; `ended_at` is set.
pub const SESSION_STATUS_TERMINATED: &str = "terminated";

/// Every lifecycle state the `desktop_session.status` schema assertion accepts.
pub const SESSION_STATUSES: [&str; 6] = [
    SESSION_STATUS_IDLE,
    SESSION_STATUS_ACTIVE,
    SESSION_STATUS_PAUSED,
    SESSION_STATUS_REVIEWING,
    SESSION_STATUS_EDITING,
    SESSION_STATUS_TERMINATED,
];

/// One desktop platform a session can run on.
pub const PLATFORM_WINDOWS: &str = "windows";
/// The Linux desktop (X11 or Wayland backend).
pub const PLATFORM_LINUX: &str = "linux";
/// The macOS desktop.
pub const PLATFORM_MACOS: &str = "macos";

/// Every platform the `desktop_session.platform` schema assertion accepts.
pub const PLATFORMS: [&str; 3] = [PLATFORM_WINDOWS, PLATFORM_LINUX, PLATFORM_MACOS];

/// An approval that has been requested and not decided yet.
pub const APPROVAL_PENDING: &str = "pending";
/// The reviewer allowed the action.
pub const APPROVAL_APPROVED: &str = "approved";
/// The reviewer refused the action.
pub const APPROVAL_DENIED: &str = "denied";
/// The requester withdrew the action before a decision.
pub const APPROVAL_CANCELLED: &str = "cancelled";
/// The request timed out without a decision.
pub const APPROVAL_EXPIRED: &str = "expired";

/// Decisions a reviewer may set on a pending approval.
pub const APPROVAL_DECISIONS: [&str; 3] = [APPROVAL_APPROVED, APPROVAL_DENIED, APPROVAL_CANCELLED];

/// One durable desktop control session.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DesktopSessionRow {
    pub record_id: String,
    pub owner_id: String,
    pub platform: String,
    pub backend: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub status: String,
    pub model_roles: serde_json::Value,
}

/// One observation envelope's metadata. Frames are never stored in the row.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DesktopObservationRow {
    pub record_id: String,
    pub owner_id: String,
    pub session_id: String,
    pub observation_id: i64,
    pub bounds: serde_json::Value,
    pub monitors: serde_json::Value,
    pub window: Option<String>,
    pub artifact_ref: Option<String>,
    pub at: String,
}

/// One executed (or refused) action and its outcome.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DesktopActionRow {
    pub record_id: String,
    pub owner_id: String,
    pub session_id: String,
    pub observation_id: i64,
    pub action: serde_json::Value,
    pub target: Option<serde_json::Value>,
    pub outcome: String,
    pub latency_ms: Option<i64>,
    pub at: String,
}

/// One local review-gate request and its decision.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DesktopApprovalRow {
    pub record_id: String,
    pub owner_id: String,
    pub session_id: String,
    pub review_id: i64,
    pub summary: String,
    pub decision: String,
    pub principal: String,
    pub at: String,
}

/// One batch of HUD annotation shapes.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DesktopAnnotationRow {
    pub record_id: String,
    pub owner_id: String,
    pub session_id: String,
    pub shapes: serde_json::Value,
    pub at: String,
}

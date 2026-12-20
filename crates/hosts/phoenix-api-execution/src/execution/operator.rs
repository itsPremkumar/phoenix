//! Operator, desktop-control and policy routes.
//!
//! `/api/computer/dispatch` keeps the original decision-only payload and adds
//! an explicitly versioned command for the desktop control session.
//! `/api/computer/policy` exposes the API-side policy with a revision that
//! guards writes and invalidates pending versioned commands.
//!
//! # Host seam for the versioned command
//!
//! The versioned command needs the session that `phoenix-desktop-control`
//! registers as `ControlService` under `phoenix.desktop.control`. The kernel
//! does not depend on that plugin: [`AppState::desktop_dispatch`] exposes an
//! optional host-owned [`DesktopDispatch`] handle that
//! `phoenix-host-composition` installs when it composes the desktop plugins,
//! and answers `None` otherwise.
//!
//! With a session present this route validates the command's revision against
//! the session's authoritative status revision, submits the typed action, and
//! answers `200` with a receipt or `202` with the pending review id. Without
//! one, a well-formed command carrying the current revision is answered with
//! `503 Service Unavailable` and an actionable message. The route never
//! executes input itself: the session owner is the only component that may
//! drive the desktop, and it re-resolves every target against its own fresh
//! capture.
//!
//! The desktop rate limit (`429`) and review outcomes are answered by the
//! session once it is consulted.
//!
//! # Host seam for the effective policy
//!
//! The desktop control session is configured from `[tools]`, while the
//! API-side policy starts from [`SafetyPolicy::default`]. Host composition
//! maps the operator configuration once and calls
//! [`install_computer_policy`] with that value before the routes serve, so
//! both sides start from the same policy. Without a call the historical
//! default seed is kept.

use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use phoenix_api_kernel::{
    api_error, AppState, DesktopCommand, DesktopDispatch, DesktopDispatchError, DesktopSubmission,
    Principal,
};
use phoenix_desktop_types::{Action as DesktopAction, ConfirmPolicy, SafetyPolicy};
use phoenix_security::identity::{Action as SecurityAction, Permission, Resource, Role};
use phoenix_storage_surrealdb::restore::{RestoreOptions, RESTORABLE_VERSIONS};
use phoenix_tools::artifact_verify as artifact;
use phoenix_tools::computer;
use serde::Deserialize;
use serde_json::{json, Value};

/// Revision the API-side policy starts at.
///
/// The first write must carry this revision; every accepted write bumps it.
const INITIAL_POLICY_REVISION: u64 = 1;

/// Longest accepted session, request or observation identifier.
const MAX_IDENTIFIER_BYTES: usize = 256;

/// Version of the versioned dispatch command this host understands.
pub const DISPATCH_COMMAND_VERSION: u32 = 1;

/// The API-side control policy plus the revision that guards writes to it.
///
/// This is the policy the legacy decision-only evaluation uses and the
/// revision a versioned dispatch command must carry. The desktop control
/// session keeps its own [`SafetyPolicy`] inside the plugin owner; until the
/// host seam described in the module docs forwards writes there, a change here
/// does not by itself change what the session executes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PolicyState {
    /// Monotonic revision, bumped on every accepted write.
    revision: u64,
    /// Policy of the legacy decision-only evaluation.
    legacy: computer::ControlPolicy,
    /// Desktop safety limits exposed and validated by the policy route.
    safety: SafetyPolicy,
    /// Whether `safety` was seeded from host configuration.
    ///
    /// Set by [`PolicyState::install`] and never cleared: once a policy is
    /// installed, a later install can only repeat it, so a configuration seed
    /// can never overwrite an operator's write.
    seeded: bool,
}

impl Default for PolicyState {
    fn default() -> Self {
        Self {
            revision: INITIAL_POLICY_REVISION,
            legacy: computer::ControlPolicy::default(),
            safety: SafetyPolicy::default(),
            seeded: false,
        }
    }
}

/// Process-wide API policy shared by the dispatch and policy routes.
static CONTROL_POLICY: LazyLock<Mutex<PolicyState>> =
    LazyLock::new(|| Mutex::new(PolicyState::default()));

/// Recover a poisoned guard.
///
/// Poisoning only records that a thread panicked while holding the lock; the
/// guarded value is still a complete snapshot, because every write replaces
/// it as a whole under the lock.
fn recover_poisoned<T>(error: PoisonError<MutexGuard<'_, T>>) -> MutexGuard<'_, T> {
    error.into_inner()
}

/// Acquire the policy lock, recovering the guard if a previous holder panicked.
///
/// Recovering keeps the control plane available instead of turning one
/// request panic into a permanent failure of every later policy or dispatch
/// call; the poison flag stays set on the mutex for diagnostics.
fn lock_policy() -> MutexGuard<'static, PolicyState> {
    CONTROL_POLICY.lock().unwrap_or_else(recover_poisoned)
}

/// Why [`install_computer_policy`] refused to seed the API policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyInstallError {
    /// A policy is already in effect and differs from the requested one.
    AlreadyInstalled {
        /// Current policy revision; an install never rolls it back.
        revision: u64,
    },
    /// The requested policy failed [`SafetyPolicy::validate`].
    InvalidSafety(String),
}

impl fmt::Display for PolicyInstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyInstalled { revision } => write!(
                f,
                "the computer control policy was already installed at revision {revision}; restart the host to reseed it from configuration"
            ),
            Self::InvalidSafety(detail) => write!(f, "invalid safety policy: {detail}"),
        }
    }
}

impl std::error::Error for PolicyInstallError {}

/// Install the effective computer control policy from host configuration.
///
/// `phoenix-host-composition` maps `[tools]` onto one [`SafetyPolicy`] for the
/// desktop control session; the API-side policy must start from that same
/// value instead of [`SafetyPolicy::default`]. The integrator calls this once
/// at composition time, before the routes serve. The install seeds the
/// process-wide policy at [`INITIAL_POLICY_REVISION`], leaves the legacy
/// [`computer::ControlPolicy`] untouched, and never changes a revision that
/// has already advanced.
///
/// The install is idempotent only for the policy already in effect: a second
/// call carrying a different policy is refused, as is any call after an
/// accepted policy write, so an operator's PUT is never silently overwritten.
/// Without a call the routes keep the historical default seed.
///
/// # Errors
///
/// Returns [`PolicyInstallError::InvalidSafety`] when `policy` fails
/// validation, and [`PolicyInstallError::AlreadyInstalled`] when a different
/// policy is in effect or the revision has advanced past the initial one.
pub fn install_computer_policy(policy: SafetyPolicy) -> Result<(), PolicyInstallError> {
    lock_policy().install(policy)
}

/// Why a policy write was refused.
#[derive(Debug, PartialEq, Eq)]
enum PolicyUpdateError {
    /// The caller wrote against a revision that is no longer current.
    StaleRevision { expected: u64, current: u64 },
    /// The safety policy failed [`SafetyPolicy::validate`].
    InvalidSafety(String),
    /// The change widens control and needs consent the API cannot obtain.
    LocalConsentRequired(&'static str),
    /// The revision counter cannot advance; the host must restart.
    RevisionExhausted,
}

impl PolicyState {
    /// Seed `safety` from host configuration exactly once.
    ///
    /// The first install validates `policy` and stores it while keeping the
    /// revision at [`INITIAL_POLICY_REVISION`], so guarded writes and
    /// versioned dispatch commands planned against a fresh GET keep working.
    /// A repeat install of the policy already in effect is a no-op; any other
    /// install afterwards is refused, including after an operator write,
    /// which is never overwritten.
    ///
    /// # Errors
    ///
    /// Returns [`PolicyInstallError::InvalidSafety`] when `policy` fails
    /// validation and [`PolicyInstallError::AlreadyInstalled`] when a
    /// different policy is in effect or the revision has advanced.
    fn install(&mut self, policy: SafetyPolicy) -> Result<(), PolicyInstallError> {
        policy
            .validate()
            .map_err(|error| PolicyInstallError::InvalidSafety(error.to_string()))?;
        if self.seeded {
            if self.safety == policy {
                return Ok(());
            }
            return Err(PolicyInstallError::AlreadyInstalled {
                revision: self.revision,
            });
        }
        if self.revision != INITIAL_POLICY_REVISION {
            return Err(PolicyInstallError::AlreadyInstalled {
                revision: self.revision,
            });
        }
        self.safety = policy;
        self.seeded = true;
        Ok(())
    }

    /// Apply one write guarded by the revision the caller last read.
    ///
    /// Validation and the revision check happen under the caller's single
    /// lock, so two racing writes cannot both pass. An accepted write bumps
    /// the revision, which invalidates every pending versioned dispatch that
    /// carries the old one.
    ///
    /// # Errors
    ///
    /// Returns [`PolicyUpdateError::StaleRevision`] when `expected_revision`
    /// is not current, [`PolicyUpdateError::InvalidSafety`] when the safety
    /// policy fails validation, [`PolicyUpdateError::LocalConsentRequired`]
    /// when the change widens control, and
    /// [`PolicyUpdateError::RevisionExhausted`] at the end of the revision
    /// space.
    fn apply(
        &mut self,
        expected_revision: u64,
        legacy: Option<computer::ControlPolicy>,
        safety: Option<SafetyPolicy>,
    ) -> Result<(), PolicyUpdateError> {
        if expected_revision != self.revision {
            return Err(PolicyUpdateError::StaleRevision {
                expected: expected_revision,
                current: self.revision,
            });
        }
        let next_legacy = legacy.unwrap_or_else(|| self.legacy.clone());
        let next_safety = safety.unwrap_or_else(|| self.safety.clone());
        next_safety
            .validate()
            .map_err(|error| PolicyUpdateError::InvalidSafety(error.to_string()))?;
        if let Some(reason) =
            scope_expansion(&self.legacy, &self.safety, &next_legacy, &next_safety)
        {
            return Err(PolicyUpdateError::LocalConsentRequired(reason));
        }
        let next_revision = self
            .revision
            .checked_add(1)
            .ok_or(PolicyUpdateError::RevisionExhausted)?;
        self.legacy = next_legacy;
        self.safety = next_safety;
        self.revision = next_revision;
        Ok(())
    }
}

/// Rank of a confirm policy: a lower rank reviews fewer actions.
fn confirm_rank(policy: ConfirmPolicy) -> u8 {
    match policy {
        ConfirmPolicy::Never => 0,
        ConfirmPolicy::Destructive => 1,
        ConfirmPolicy::Always => 2,
    }
}

/// True when `next` lets input reach at least one window `current` refuses.
///
/// An empty list means every window is allowed.
fn widens_windows(current: &[String], next: &[String]) -> bool {
    if next.is_empty() {
        return !current.is_empty();
    }
    if current.is_empty() {
        return false;
    }
    next.iter().any(|window| {
        let window = window.trim();
        !current
            .iter()
            .any(|existing| existing.trim().eq_ignore_ascii_case(window))
    })
}

/// Name the widening a policy change performs, if any.
///
/// A widening needs fresh local consent, which only the desktop session can
/// collect; tightening a policy is always safe to accept.
fn scope_expansion(
    current_legacy: &computer::ControlPolicy,
    current_safety: &SafetyPolicy,
    next_legacy: &computer::ControlPolicy,
    next_safety: &SafetyPolicy,
) -> Option<&'static str> {
    if next_legacy.enabled && !current_legacy.enabled {
        return Some("enabling the legacy control policy");
    }
    if next_legacy.allow_paste && !current_legacy.allow_paste {
        return Some("allowing legacy clipboard paste");
    }
    if widens_windows(
        &current_legacy.allowed_windows,
        &next_legacy.allowed_windows,
    ) {
        return Some("widening the legacy allowed window list");
    }
    if next_safety.allow_paste && !current_safety.allow_paste {
        return Some("allowing clipboard paste");
    }
    if widens_windows(
        &current_safety.allowed_windows,
        &next_safety.allowed_windows,
    ) {
        return Some("widening the allowed window list");
    }
    if next_safety.max_actions_per_second > current_safety.max_actions_per_second {
        return Some("raising the action rate limit");
    }
    if next_safety.takeover_deadband_px < current_safety.takeover_deadband_px {
        return Some("narrowing the takeover deadband");
    }
    if confirm_rank(next_safety.confirm) < confirm_rank(current_safety.confirm) {
        return Some("reviewing fewer actions");
    }
    None
}

/// The policy response body shared by GET and an accepted PUT.
fn policy_payload(policy: &PolicyState) -> Value {
    json!({
        "policy": policy.legacy.clone(),
        "safety": policy.safety.clone(),
        "revision": policy.revision,
        "note": "control is disabled by default; actions are element indexes only, and dispatch re-resolves against a fresh observation",
    })
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/threads/restore", post(restore_thread))
        .route(
            "/api/threads/{thread_id}/bot",
            get(get_thread_bot).put(set_thread_bot),
        )
        .route(
            "/api/projects/{project_id}/members",
            get(list_members).post(assign_member),
        )
        .route(
            "/api/projects/{project_id}/members/{bot_id}",
            delete(remove_member),
        )
        .route("/api/projects/{project_id}/lead", get(get_lead))
        .route("/api/artifacts/verify", post(verify_artifact))
        .route("/api/computer/policy", get(get_policy).put(set_policy))
        .route("/api/computer/dispatch", post(dispatch))
}

#[derive(Debug, Deserialize)]
pub struct RestoreRequest {
    pub export: phoenix_storage_surrealdb::export::ThreadExport,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub title_prefix: Option<String>,
}

async fn restore_thread(
    State(state): State<AppState>,
    Json(body): Json<RestoreRequest>,
) -> Response {
    let options = RestoreOptions {
        dry_run: body.dry_run,
        title_prefix: body.title_prefix.or_else(|| Some("Restored".to_string())),
    };
    match state.store.restore_export(&body.export, &options).await {
        Ok(report) => (StatusCode::CREATED, Json(json!({ "data": report }))).into_response(),
        Err(error) => {
            let detail = error.to_string();
            if detail.contains("not one this build restores") {
                phoenix_api_kernel::api_error(
                    StatusCode::BAD_REQUEST,
                    format!("{detail} (restorable: {})", RESTORABLE_VERSIONS.join(", ")),
                )
            } else {
                phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, detail)
            }
        }
    }
}

async fn get_thread_bot(State(state): State<AppState>, Path(thread_id): Path<String>) -> Response {
    match state.store.thread_bot(&thread_id).await {
        Ok(bot) => Json(json!({ "data": { "bot_id": bot } })).into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ThreadBotRequest {
    pub bot_id: String,
}

async fn set_thread_bot(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Json(body): Json<ThreadBotRequest>,
) -> Response {
    match state.store.set_thread_bot(&thread_id, &body.bot_id).await {
        Ok(true) => Json(json!({ "data": { "thread_id": thread_id, "bot_id": body.bot_id } }))
            .into_response(),
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) if error.to_string().contains("not found") => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

async fn list_members(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let project = match super::projects::resolve(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    let lead = state.store.project_lead(&project.id).await;
    let members = state.store.list_project_members(&project.id).await;
    match (lead, members) {
        (Ok(lead), Ok(members)) => {
            Json(json!({ "data": { "lead": lead, "members": members } })).into_response()
        }
        (Err(error), _) | (_, Err(error)) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct MemberRequest {
    pub bot_id: String,
    #[serde(default = "default_member_role")]
    pub role: String,
    #[serde(default)]
    pub assigned_by: Option<String>,
}

fn default_member_role() -> String {
    phoenix_storage_surrealdb::bot_led::ROLE_ENGINEER.to_string()
}

async fn assign_member(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(body): Json<MemberRequest>,
) -> Response {
    match state
        .store
        .assign_project_member(
            &project_id,
            &body.bot_id,
            &body.role,
            body.assigned_by.as_deref(),
        )
        .await
    {
        Ok(row) => (StatusCode::CREATED, Json(json!({ "data": row }))).into_response(),
        Err(error) if error.to_string().contains("not found") => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

async fn remove_member(
    State(state): State<AppState>,
    Path((project_id, bot_id)): Path<(String, String)>,
) -> Response {
    match state
        .store
        .remove_project_member(&project_id, &bot_id)
        .await
    {
        Ok(true) => Json(json!({ "data": { "removed": true } })).into_response(),
        Ok(false) => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such member on the crew")
        }
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

async fn get_lead(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let project = match super::projects::resolve(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    match state.store.project_lead(&project.id).await {
        Ok(lead) => Json(json!({ "data": { "lead": lead } })).into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct VerifyRequest {
    #[serde(rename = "type")]
    pub kind: artifact::ArtifactKind,
    pub body: String,
    #[serde(default)]
    pub limits: Option<artifact::ArtifactLimits>,
}

async fn verify_artifact(Json(body): Json<VerifyRequest>) -> Response {
    let limits = body.limits.unwrap_or_default();
    let verification = artifact::verify(&body.kind, &body.body, &limits);
    let passed = matches!(verification, artifact::Verification::Passed { .. });
    (
        StatusCode::OK,
        Json(json!({ "data": { "accepted": passed, "verification": verification } })),
    )
        .into_response()
}

async fn get_policy() -> Response {
    let snapshot = lock_policy().clone();
    Json(json!({ "data": policy_payload(&snapshot) })).into_response()
}

/// One parsed policy write.
#[derive(Debug)]
enum PolicyWrite {
    /// Revision-guarded update: the shape this route requires.
    Guarded {
        expected_revision: u64,
        legacy: Option<computer::ControlPolicy>,
        safety: Option<SafetyPolicy>,
    },
    /// Bare legacy `ControlPolicy` body kept for existing clients.
    Legacy(computer::ControlPolicy),
}

/// Revision-guarded policy body.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GuardedPolicyWrite {
    expected_revision: u64,
    #[serde(default)]
    policy: Option<computer::ControlPolicy>,
    #[serde(default)]
    safety: Option<SafetyPolicy>,
}

/// Parse a PUT body as the guarded shape or the legacy bare policy.
///
/// The guarded shape is selected by the presence of `expected_revision`; a
/// bare [`computer::ControlPolicy`] keeps working for clients written against
/// the original route and is applied against the revision current at lock
/// time (last writer wins, as before).
fn parse_policy_write(body: Value) -> Result<PolicyWrite, String> {
    if body.get("expected_revision").is_some() {
        let write: GuardedPolicyWrite = serde_json::from_value(body)
            .map_err(|error| format!("invalid policy update: {error}"))?;
        Ok(PolicyWrite::Guarded {
            expected_revision: write.expected_revision,
            legacy: write.policy,
            safety: write.safety,
        })
    } else {
        let legacy: computer::ControlPolicy = serde_json::from_value(body)
            .map_err(|error| format!("invalid control policy: {error}"))?;
        Ok(PolicyWrite::Legacy(legacy))
    }
}

/// Map a refused policy write onto its HTTP status.
fn policy_error(error: PolicyUpdateError) -> Response {
    match error {
        PolicyUpdateError::StaleRevision { expected, current } => api_error(
            StatusCode::CONFLICT,
            format!(
                "policy revision {expected} is stale; the current revision is {current}; re-read GET /api/computer/policy and retry"
            ),
        ),
        PolicyUpdateError::InvalidSafety(detail) => {
            api_error(StatusCode::BAD_REQUEST, format!("invalid safety policy: {detail}"))
        }
        PolicyUpdateError::LocalConsentRequired(change) => api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            format!(
                "the policy change ({change}) expands desktop control and requires fresh local consent from the desktop session; the desktop control service is not reachable from this API host"
            ),
        ),
        PolicyUpdateError::RevisionExhausted => api_error(
            StatusCode::CONFLICT,
            "the policy revision space is exhausted; restart the host before changing the policy",
        ),
    }
}

/// Refuse a policy write unless the caller may administer configuration.
///
/// Mirrors the other admin routes: when authentication is disabled an
/// unauthenticated caller is the local operator, otherwise the caller needs
/// the admin role or the `settings:admin` permission. Returns the rejection
/// response instead of a `Result` because `Response` is large.
fn policy_admin_rejection(state: &AppState, principal: &Principal) -> Option<Response> {
    if !state.auth.is_enabled() && !principal.is_authenticated() {
        return None;
    }
    let permission = Permission::new(Resource::Settings, SecurityAction::Admin);
    if principal.has_role(Role::Admin) || state.auth.allows(principal, permission) {
        None
    } else {
        Some(api_error(
            StatusCode::FORBIDDEN,
            "changing the computer control policy requires an administrator",
        ))
    }
}

async fn set_policy(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Some(response) = policy_admin_rejection(&state, &principal) {
        return response;
    }
    let write = match parse_policy_write(body) {
        Ok(write) => write,
        Err(detail) => return api_error(StatusCode::BAD_REQUEST, detail),
    };
    let mut policy = lock_policy();
    let (expected_revision, legacy, safety) = match write {
        PolicyWrite::Guarded {
            expected_revision,
            legacy,
            safety,
        } => (expected_revision, legacy, safety),
        PolicyWrite::Legacy(legacy) => (policy.revision, Some(legacy), None),
    };
    if let Err(error) = policy.apply(expected_revision, legacy, safety) {
        return policy_error(error);
    }
    Json(json!({ "data": policy_payload(&policy) })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct DispatchRequest {
    pub fresh: computer::Observation,
    pub carried_sentinel: String,
    pub action: computer::ElementAction,
}

/// Evaluate a legacy dispatch request without performing any input.
///
/// This is the compatibility evaluation only: it has no driver, session or
/// store access, so it can return a decision and a step but never execute an
/// action. Real execution requires an explicitly versioned command carrying
/// server-owned evidence, handled by the desktop control session instead.
fn evaluate_dispatch(
    policy: &computer::ControlPolicy,
    request: &DispatchRequest,
) -> serde_json::Value {
    let decision = computer::resolve_dispatch(
        policy,
        &request.fresh,
        &request.carried_sentinel,
        &request.action,
    );
    let step = computer::to_step(&request.fresh, &decision);
    json!({ "decision": decision, "step": step })
}

/// The explicitly versioned desktop dispatch command.
///
/// Unlike the legacy payload, this command is not evidence: `observation_id`
/// only correlates a plan with an issued observation, and every target in
/// `operation` is re-resolved and hit-tested by the desktop control session
/// against its own fresh capture. Caller-supplied coordinates or claimed
/// identity are never trusted.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionedDispatch {
    /// Command version; this host accepts [`DISPATCH_COMMAND_VERSION`].
    pub version: u32,
    /// Desktop session the command addresses.
    pub session: String,
    /// Idempotency key for the command.
    pub request_id: String,
    /// Policy revision the caller planned against.
    pub revision: u64,
    /// Observation the plan was made from; correlation only, never evidence.
    pub observation_id: String,
    /// Requested action, validated and re-resolved by the session owner.
    pub operation: DesktopAction,
}

impl VersionedDispatch {
    /// Check the identifiers the route must not accept empty or unbounded.
    fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("session", &self.session),
            ("request_id", &self.request_id),
            ("observation_id", &self.observation_id),
        ] {
            let value = value.trim();
            if value.is_empty() {
                return Err(format!("`{name}` must not be empty"));
            }
            if value.len() > MAX_IDENTIFIER_BYTES {
                return Err(format!(
                    "`{name}` must be at most {MAX_IDENTIFIER_BYTES} bytes"
                ));
            }
        }
        Ok(())
    }
}

/// A parsed `/api/computer/dispatch` body.
#[derive(Debug)]
enum DispatchBody {
    /// Original decision-only request.
    Legacy(DispatchRequest),
    /// Versioned command for the desktop control session.
    Versioned(VersionedDispatch),
}

/// Parse the legacy or versioned dispatch body by the presence of `version`.
fn parse_dispatch(body: Value) -> Result<DispatchBody, String> {
    if body.get("version").is_some() {
        let command: VersionedDispatch = serde_json::from_value(body)
            .map_err(|error| format!("invalid versioned dispatch command: {error}"))?;
        Ok(DispatchBody::Versioned(command))
    } else {
        let request: DispatchRequest = serde_json::from_value(body)
            .map_err(|error| format!("invalid legacy dispatch request: {error}"))?;
        Ok(DispatchBody::Legacy(request))
    }
}

/// Refuse an anonymous caller unless authentication is disabled.
///
/// With authentication disabled the process is the local single-user
/// operator, matching the fallback of the other routes. Returns the rejection
/// response instead of a `Result` because `Response` is large.
fn dispatch_owner_rejection(auth_enabled: bool, principal: &Principal) -> Option<Response> {
    if !auth_enabled && !principal.is_authenticated() {
        return None;
    }
    if principal.is_authenticated() {
        None
    } else {
        Some(api_error(
            StatusCode::FORBIDDEN,
            "desktop dispatch requires an authenticated owner",
        ))
    }
}

/// The 503 a well-formed versioned command answers while the control service
/// is absent.
///
/// Actionable on purpose: it names the correlation ids, the plugin that owns
/// the session and what the host must expose. It never echoes the operation or
/// any observation content.
fn desktop_control_unavailable(command: &VersionedDispatch) -> Response {
    api_error(
        StatusCode::SERVICE_UNAVAILABLE,
        format!(
            "the desktop control service is not reachable from this API host, so request `{}` for session `{}` was not dispatched and no local grant can be verified; enable [tools] computer_control so the host composes phoenix.desktop.control, then retry with the current revision",
            command.request_id, command.session
        ),
    )
}

/// Validate and submit a versioned command against the authoritative revision.
///
/// The revision is server-owned and checked first: with a composed desktop
/// session the session's status revision is authoritative, otherwise the
/// API-side policy revision is. An anonymous caller is denied next. Without a
/// desktop session the route answers 503; with one it submits the typed
/// command and reports the receipt or the pending review.
async fn dispatch_versioned(
    policy: &PolicyState,
    auth_enabled: bool,
    principal: &Principal,
    command: &VersionedDispatch,
    desktop: Option<Arc<dyn DesktopDispatch>>,
) -> Response {
    if command.version != DISPATCH_COMMAND_VERSION {
        return api_error(
            StatusCode::BAD_REQUEST,
            format!(
                "unsupported dispatch command version {}; this host accepts version {DISPATCH_COMMAND_VERSION}",
                command.version
            ),
        );
    }
    if let Err(detail) = command.validate() {
        return api_error(StatusCode::BAD_REQUEST, detail);
    }
    if let Err(error) = command.operation.validate() {
        return api_error(
            StatusCode::BAD_REQUEST,
            format!("invalid operation: {error}"),
        );
    }
    let session = desktop.as_ref().map(|dispatch| dispatch.status());
    let authoritative_revision = session.map_or(policy.revision, |status| status.revision);
    if command.revision != authoritative_revision {
        let source = if session.is_some() {
            "desktop session"
        } else {
            "policy"
        };
        let revision = command.revision;
        return api_error(
            StatusCode::CONFLICT,
            format!(
                "dispatch revision {revision} is stale; the current {source} revision is {authoritative_revision}; re-read the control status and re-plan"
            ),
        );
    }
    if let Some(response) = dispatch_owner_rejection(auth_enabled, principal) {
        return response;
    }
    let Some(dispatch) = desktop else {
        return desktop_control_unavailable(command);
    };
    let submitted = dispatch
        .submit(DesktopCommand {
            session: command.session.clone(),
            request_id: command.request_id.clone(),
            observation_id: command.observation_id.clone(),
            revision: command.revision,
            action: command.operation.clone(),
        })
        .await;
    match submitted {
        Ok(DesktopSubmission::Accepted(receipt)) => (
            StatusCode::OK,
            Json(json!({
                "data": {
                    "status": "accepted",
                    "receipt": {
                        "session": receipt.session,
                        "request_id": receipt.request_id,
                        "observation_id": receipt.observation_id,
                        "revision": receipt.revision,
                    },
                },
            })),
        )
            .into_response(),
        Ok(DesktopSubmission::PendingReview { review_id }) => (
            StatusCode::ACCEPTED,
            Json(json!({
                "data": {
                    "status": "pending_review",
                    "review_id": review_id,
                },
            })),
        )
            .into_response(),
        Err(DesktopDispatchError::StaleRevision { expected, current }) => api_error(
            StatusCode::CONFLICT,
            format!(
                "dispatch revision {expected} is stale; the desktop session is at revision {current}; re-read the control status and re-plan"
            ),
        ),
        Err(DesktopDispatchError::Denied(reason)) => api_error(
            StatusCode::FORBIDDEN,
            format!("the desktop session denied the action: {reason}"),
        ),
        Err(DesktopDispatchError::Invalid(reason)) => api_error(
            StatusCode::BAD_REQUEST,
            format!("the desktop session refused the command: {reason}"),
        ),
        Err(DesktopDispatchError::Unavailable(reason)) => api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("the desktop control session is unavailable: {reason}"),
        ),
    }
}

async fn dispatch(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    match parse_dispatch(body) {
        Ok(DispatchBody::Legacy(request)) => {
            let policy = lock_policy().legacy.clone();
            Json(json!({ "data": evaluate_dispatch(&policy, &request) })).into_response()
        }
        Ok(DispatchBody::Versioned(command)) => {
            let policy = lock_policy().clone();
            dispatch_versioned(
                &policy,
                state.auth.is_enabled(),
                &principal,
                &command,
                state.desktop_dispatch(),
            )
            .await
        }
        Err(detail) => api_error(StatusCode::BAD_REQUEST, detail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use phoenix_api_kernel::{DesktopReceipt, DesktopSessionStatus};
    use phoenix_desktop_types::{MouseButton, ObservationId, SessionState, Target};
    use phoenix_tools::computer::{ControlPolicy, ElementAction, Observation, ObservedElement};

    fn observation(sentinel: &str) -> Observation {
        Observation::capture(
            sentinel,
            1,
            "Editor",
            vec![ObservedElement {
                index: 0,
                role: "button".into(),
                label: "Save".into(),
                actionable: true,
            }],
        )
    }

    fn request(carried: &str) -> DispatchRequest {
        DispatchRequest {
            fresh: observation("s2"),
            carried_sentinel: carried.to_string(),
            action: ElementAction::Click { index: 0 },
        }
    }

    fn enabled() -> ControlPolicy {
        ControlPolicy {
            enabled: true,
            ..ControlPolicy::default()
        }
    }

    #[test]
    fn the_legacy_dispatch_payload_is_decision_only() -> Result<(), Box<dyn std::error::Error>> {
        let value = evaluate_dispatch(&enabled(), &request("s2"));
        let object = value.as_object().ok_or("the payload must be an object")?;
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["decision", "step"]);
        Ok(())
    }

    #[test]
    fn the_legacy_evaluation_is_repeatable() {
        let first = evaluate_dispatch(&enabled(), &request("s2"));
        let second = evaluate_dispatch(&enabled(), &request("s2"));
        assert_eq!(first, second);
    }

    #[test]
    fn a_stale_carried_sentinel_is_still_refused() {
        let value = evaluate_dispatch(&enabled(), &request("s1"));
        assert!(value["step"].is_null());
        assert!(value["decision"].to_string().contains("stale"));
    }

    #[test]
    fn the_default_policy_is_disabled() {
        let value = evaluate_dispatch(&ControlPolicy::default(), &request("s2"));
        assert!(value["step"].is_null());
        assert!(value["decision"].to_string().contains("not_enabled"));
    }

    fn versioned(revision: u64) -> VersionedDispatch {
        VersionedDispatch {
            version: DISPATCH_COMMAND_VERSION,
            session: "session-1".into(),
            request_id: "request-1".into(),
            revision,
            observation_id: "obs-2".into(),
            operation: DesktopAction::Click {
                target: Target::Element(0),
                button: MouseButton::Left,
                count: 1,
            },
        }
    }

    fn tightening_safety() -> SafetyPolicy {
        SafetyPolicy {
            allowed_windows: vec!["Editor".into()],
            ..SafetyPolicy::default()
        }
    }

    #[tokio::test]
    async fn the_versioned_dispatch_is_refused_when_the_revision_is_stale() {
        let policy = PolicyState::default();
        let command = versioned(policy.revision + 1);
        let response =
            dispatch_versioned(&policy, false, &Principal::anonymous(), &command, None).await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn the_versioned_dispatch_reports_the_missing_desktop_service() {
        let policy = PolicyState::default();
        let command = versioned(policy.revision);
        let response =
            dispatch_versioned(&policy, false, &Principal::anonymous(), &command, None).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn the_versioned_dispatch_denies_an_anonymous_caller_when_auth_is_enabled() {
        let policy = PolicyState::default();
        let command = versioned(policy.revision);
        let response =
            dispatch_versioned(&policy, true, &Principal::anonymous(), &command, None).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn an_unknown_dispatch_version_is_invalid() {
        let policy = PolicyState::default();
        let mut command = versioned(policy.revision);
        command.version = DISPATCH_COMMAND_VERSION + 1;
        let response =
            dispatch_versioned(&policy, false, &Principal::anonymous(), &command, None).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn an_empty_request_id_is_invalid() {
        let policy = PolicyState::default();
        let mut command = versioned(policy.revision);
        command.request_id = "   ".into();
        let response =
            dispatch_versioned(&policy, false, &Principal::anonymous(), &command, None).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn an_invalid_operation_is_invalid() {
        let policy = PolicyState::default();
        let mut command = versioned(policy.revision);
        command.operation = DesktopAction::Click {
            target: Target::Element(0),
            button: MouseButton::Left,
            count: 0,
        };
        let response =
            dispatch_versioned(&policy, false, &Principal::anonymous(), &command, None).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    /// Status the scripted session reports.
    fn session_status(revision: u64) -> DesktopSessionStatus {
        DesktopSessionStatus {
            state: SessionState::Active,
            revision,
            review_id: None,
        }
    }

    /// A scripted [`DesktopDispatch`] that records every submitted command.
    #[derive(Debug)]
    struct ScriptedDispatch {
        status: DesktopSessionStatus,
        outcome: Result<DesktopSubmission, DesktopDispatchError>,
        submitted: Mutex<Vec<DesktopCommand>>,
    }

    impl ScriptedDispatch {
        fn new(
            status: DesktopSessionStatus,
            outcome: Result<DesktopSubmission, DesktopDispatchError>,
        ) -> Self {
            Self {
                status,
                outcome,
                submitted: Mutex::new(Vec::new()),
            }
        }

        fn submitted(&self) -> Vec<DesktopCommand> {
            self.submitted
                .lock()
                .unwrap_or_else(recover_poisoned)
                .clone()
        }
    }

    #[async_trait]
    impl DesktopDispatch for ScriptedDispatch {
        fn status(&self) -> DesktopSessionStatus {
            self.status
        }

        async fn submit(
            &self,
            command: DesktopCommand,
        ) -> Result<DesktopSubmission, DesktopDispatchError> {
            self.submitted
                .lock()
                .unwrap_or_else(recover_poisoned)
                .push(command);
            self.outcome.clone()
        }
    }

    /// Read a response body as JSON.
    async fn body_json(response: Response) -> Result<Value, Box<dyn std::error::Error>> {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    #[tokio::test]
    async fn a_composed_session_receives_the_exact_command_and_returns_the_receipt(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let policy = PolicyState::default();
        let command = versioned(policy.revision);
        let receipt = DesktopReceipt {
            session: command.session.clone(),
            request_id: command.request_id.clone(),
            observation_id: ObservationId(3),
            revision: command.revision,
        };
        let dispatch = Arc::new(ScriptedDispatch::new(
            session_status(command.revision),
            Ok(DesktopSubmission::Accepted(receipt.clone())),
        ));

        let response = dispatch_versioned(
            &policy,
            false,
            &Principal::anonymous(),
            &command,
            Some(dispatch.clone()),
        )
        .await;

        assert_eq!(response.status(), StatusCode::OK);
        let body = body_json(response).await?;
        assert_eq!(body["data"]["status"], "accepted");
        assert_eq!(body["data"]["receipt"]["session"], receipt.session.as_str());
        assert_eq!(
            body["data"]["receipt"]["request_id"],
            receipt.request_id.as_str()
        );
        assert_eq!(body["data"]["receipt"]["observation_id"], json!(3));
        assert_eq!(body["data"]["receipt"]["revision"], json!(command.revision));
        assert_eq!(
            dispatch.submitted(),
            vec![DesktopCommand {
                session: command.session.clone(),
                request_id: command.request_id.clone(),
                observation_id: command.observation_id.clone(),
                revision: command.revision,
                action: command.operation.clone(),
            }]
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_composed_session_refuses_a_stale_revision_before_submitting(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let policy = PolicyState::default();
        let command = versioned(policy.revision);
        let dispatch = Arc::new(ScriptedDispatch::new(
            session_status(command.revision + 1),
            Ok(DesktopSubmission::PendingReview { review_id: 1 }),
        ));

        let response = dispatch_versioned(
            &policy,
            false,
            &Principal::anonymous(),
            &command,
            Some(dispatch.clone()),
        )
        .await;

        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert!(dispatch.submitted().is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_pending_review_is_reported_with_its_identifier(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let policy = PolicyState::default();
        let command = versioned(policy.revision);
        let dispatch = Arc::new(ScriptedDispatch::new(
            session_status(command.revision),
            Ok(DesktopSubmission::PendingReview { review_id: 7 }),
        ));

        let response = dispatch_versioned(
            &policy,
            false,
            &Principal::anonymous(),
            &command,
            Some(dispatch),
        )
        .await;

        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let body = body_json(response).await?;
        assert_eq!(body["data"]["status"], "pending_review");
        assert_eq!(body["data"]["review_id"], json!(7));
        Ok(())
    }

    #[tokio::test]
    async fn a_denied_action_is_reported_as_forbidden() -> Result<(), Box<dyn std::error::Error>> {
        let policy = PolicyState::default();
        let command = versioned(policy.revision);
        let dispatch = Arc::new(ScriptedDispatch::new(
            session_status(command.revision),
            Err(DesktopDispatchError::Denied(
                "window outside the allowlist".into(),
            )),
        ));

        let response = dispatch_versioned(
            &policy,
            false,
            &Principal::anonymous(),
            &command,
            Some(dispatch),
        )
        .await;

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let body = body_json(response).await?;
        assert!(
            body["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("allowlist")),
            "{body}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_composed_session_still_denies_an_anonymous_caller_when_auth_is_enabled(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let policy = PolicyState::default();
        let command = versioned(policy.revision);
        let dispatch = Arc::new(ScriptedDispatch::new(
            session_status(command.revision),
            Ok(DesktopSubmission::Accepted(DesktopReceipt {
                session: command.session.clone(),
                request_id: command.request_id.clone(),
                observation_id: ObservationId(1),
                revision: command.revision,
            })),
        ));

        let response = dispatch_versioned(
            &policy,
            true,
            &Principal::anonymous(),
            &command,
            Some(dispatch.clone()),
        )
        .await;

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(dispatch.submitted().is_empty());
        Ok(())
    }

    #[test]
    fn the_policy_round_trips_with_its_revision() -> Result<(), PolicyUpdateError> {
        let mut policy = PolicyState::default();
        let revision = policy.revision;
        policy.apply(revision, None, Some(tightening_safety()))?;
        assert_eq!(policy.revision, revision + 1);
        assert_eq!(policy.safety, tightening_safety());
        let payload = policy_payload(&policy);
        assert_eq!(payload["revision"], revision + 1);
        assert_eq!(payload["safety"]["allowed_windows"][0], "Editor");
        assert!(payload["policy"]["enabled"].is_boolean());
        Ok(())
    }

    #[test]
    fn a_stale_policy_write_is_refused() {
        let mut policy = PolicyState::default();
        let revision = policy.revision;
        assert_eq!(
            policy.apply(revision, None, Some(tightening_safety())),
            Ok(())
        );
        assert_eq!(
            policy.apply(revision, None, None),
            Err(PolicyUpdateError::StaleRevision {
                expected: revision,
                current: revision + 1,
            })
        );
    }

    #[test]
    fn an_invalid_safety_policy_is_refused() {
        let mut policy = PolicyState::default();
        let revision = policy.revision;
        let invalid = SafetyPolicy {
            max_actions_per_second: 0,
            ..SafetyPolicy::default()
        };
        assert!(matches!(
            policy.apply(revision, None, Some(invalid)),
            Err(PolicyUpdateError::InvalidSafety(_))
        ));
        assert_eq!(policy.revision, revision);
    }

    #[test]
    fn a_policy_change_that_expands_control_needs_local_consent() {
        let mut policy = PolicyState::default();
        let revision = policy.revision;
        let enabled = ControlPolicy {
            enabled: true,
            ..ControlPolicy::default()
        };
        assert_eq!(
            policy.apply(revision, Some(enabled), None),
            Err(PolicyUpdateError::LocalConsentRequired(
                "enabling the legacy control policy"
            ))
        );
        assert_eq!(policy.revision, revision);
        assert!(!policy.legacy.enabled);
    }

    #[test]
    fn the_policy_payload_keeps_the_legacy_shape() {
        let payload = policy_payload(&PolicyState::default());
        for key in ["enabled", "allow_paste", "allowed_windows"] {
            assert!(
                payload["policy"].get(key).is_some(),
                "the legacy field `{key}` is missing"
            );
        }
        assert_eq!(payload["revision"], INITIAL_POLICY_REVISION);
    }

    #[test]
    fn the_legacy_policy_body_is_still_parsed() -> Result<(), String> {
        let write = parse_policy_write(json!({
            "enabled": true,
            "allow_paste": false,
            "allowed_windows": ["Editor"],
        }))?;
        assert!(matches!(write, PolicyWrite::Legacy(_)));
        Ok(())
    }

    #[test]
    fn the_guarded_policy_body_carries_its_revision() -> Result<(), String> {
        let write = parse_policy_write(json!({ "expected_revision": 3 }))?;
        match write {
            PolicyWrite::Guarded {
                expected_revision,
                legacy,
                safety,
            } => {
                assert_eq!(expected_revision, 3);
                assert!(legacy.is_none());
                assert!(safety.is_none());
            }
            other => return Err(format!("expected a guarded write, got {other:?}")),
        }
        Ok(())
    }

    #[test]
    fn a_guarded_body_with_legacy_fields_is_invalid() {
        let body = json!({ "expected_revision": 1, "enabled": true });
        assert!(parse_policy_write(body).is_err());
    }

    #[test]
    fn a_poisoned_policy_guard_is_recovered() -> Result<(), Box<dyn std::error::Error>> {
        let cell = Mutex::new(PolicyState::default());
        let guard = match cell.lock() {
            Ok(guard) => guard,
            Err(_) => return Err("a fresh mutex must not be poisoned".into()),
        };
        let recovered = recover_poisoned(PoisonError::new(guard));
        assert_eq!(recovered.revision, INITIAL_POLICY_REVISION);
        Ok(())
    }

    /// A safety policy shaped like the one host composition maps from `[tools]`.
    fn mapped_safety() -> SafetyPolicy {
        SafetyPolicy {
            allow_paste: false,
            max_actions_per_second: 10,
            allowed_windows: vec!["Editor".into()],
            ..SafetyPolicy::default()
        }
    }

    /// A policy that only tightens [`mapped_safety`], so a write accepts it.
    fn stricter_safety() -> SafetyPolicy {
        SafetyPolicy {
            max_actions_per_second: 5,
            ..mapped_safety()
        }
    }

    #[test]
    fn an_install_seeds_the_safety_policy_at_the_initial_revision() -> Result<(), PolicyInstallError>
    {
        let mut policy = PolicyState::default();
        policy.install(mapped_safety())?;
        assert_eq!(policy.revision, INITIAL_POLICY_REVISION);
        assert_eq!(policy.safety, mapped_safety());
        assert_eq!(policy.legacy, ControlPolicy::default());
        Ok(())
    }

    #[test]
    fn a_repeated_install_of_the_same_policy_is_idempotent() -> Result<(), PolicyInstallError> {
        let mut policy = PolicyState::default();
        policy.install(mapped_safety())?;
        policy.install(mapped_safety())?;
        assert_eq!(policy.revision, INITIAL_POLICY_REVISION);
        assert_eq!(policy.safety, mapped_safety());
        Ok(())
    }

    #[test]
    fn a_second_install_of_a_different_policy_is_refused() {
        let mut policy = PolicyState::default();
        assert_eq!(policy.install(mapped_safety()), Ok(()));
        assert_eq!(
            policy.install(SafetyPolicy::default()),
            Err(PolicyInstallError::AlreadyInstalled {
                revision: INITIAL_POLICY_REVISION
            })
        );
        assert_eq!(policy.safety, mapped_safety());
    }

    #[test]
    fn an_invalid_installed_policy_is_refused_without_changing_the_state() {
        let mut policy = PolicyState::default();
        let invalid = SafetyPolicy {
            max_actions_per_second: 0,
            ..mapped_safety()
        };
        assert!(matches!(
            policy.install(invalid),
            Err(PolicyInstallError::InvalidSafety(_))
        ));
        assert_eq!(policy.safety, SafetyPolicy::default());
        assert_eq!(policy.revision, INITIAL_POLICY_REVISION);
    }

    #[test]
    fn an_install_after_a_put_is_refused() {
        let mut policy = PolicyState::default();
        assert_eq!(policy.install(mapped_safety()), Ok(()));
        let revision = policy.revision;
        assert_eq!(
            policy.apply(revision, None, Some(stricter_safety())),
            Ok(())
        );
        assert_eq!(
            policy.install(mapped_safety()),
            Err(PolicyInstallError::AlreadyInstalled {
                revision: revision + 1
            })
        );
        assert_eq!(policy.safety, stricter_safety());
    }

    #[tokio::test]
    async fn the_installed_policy_is_served_and_guards_later_writes(
    ) -> Result<(), Box<dyn std::error::Error>> {
        *lock_policy() = PolicyState::default();
        install_computer_policy(mapped_safety())?;

        let body = body_json(get_policy().await).await?;
        assert_eq!(body["data"]["revision"], json!(INITIAL_POLICY_REVISION));
        let served: SafetyPolicy = serde_json::from_value(body["data"]["safety"].clone())?;
        assert_eq!(served, mapped_safety());

        let revision = INITIAL_POLICY_REVISION;
        assert_eq!(
            lock_policy().apply(revision, None, Some(stricter_safety())),
            Ok(())
        );

        let stale = lock_policy().apply(revision, None, None);
        let refused = match stale {
            Err(error) => error,
            Ok(()) => return Err("a stale write must be refused".into()),
        };
        assert_eq!(policy_error(refused).status(), StatusCode::CONFLICT);

        assert_eq!(
            install_computer_policy(mapped_safety()),
            Err(PolicyInstallError::AlreadyInstalled {
                revision: revision + 1
            })
        );
        let current = lock_policy().clone();
        assert_eq!(current.safety, stricter_safety());
        assert_eq!(current.revision, revision + 1);
        Ok(())
    }
}

//! Axum route handlers and the bundled [`SwarmApiState`] for the operator API.
//!
//! Handlers validate input, stamp a `now` RFC3339 timestamp, call the appropriate
//! feature service, and return `Json(...)`. Operator ("audited control") endpoints
//! read the `X-Operator-Token` header and emit a `RecoveryAction` event.

#[cfg(feature = "server")]
use std::sync::Arc;

#[cfg(feature = "server")]
use axum::{
    extract::{Path, Query, State},
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};

#[cfg(feature = "server")]
use serde::Deserialize;
#[cfg(feature = "server")]
use sha2::{Digest, Sha256};
#[cfg(feature = "server")]
use subtle::ConstantTimeEq;

#[cfg(feature = "server")]
use crate::config::SwarmConfig;
#[cfg(feature = "server")]
use crate::context;
#[cfg(feature = "server")]
use crate::error::{Result, SwarmError};
#[cfg(feature = "server")]
use crate::identity;
#[cfg(feature = "server")]
use crate::lease;
#[cfg(feature = "server")]
use crate::messaging;
#[cfg(feature = "server")]
use crate::planning;
#[cfg(feature = "server")]
use crate::storage::SwarmStore;
#[cfg(feature = "server")]
use crate::telemetry;
#[cfg(feature = "server")]
use crate::types::*;

/// Bundled shared state for the router.
///
/// Owns the backing store and config plus a constructed instance of every feature
/// service. Cloning is cheap (all fields are `Arc`/cheap-to-clone handles) so the
/// router can hand a copy to every handler.
#[derive(Clone)]
pub struct SwarmApiState {
    pub store: Arc<dyn SwarmStore>,
    pub config: Arc<SwarmConfig>,
    pub identity: Arc<identity::IdentityService>,
    pub leases: Arc<lease::LeaseService>,
    pub messaging: Arc<messaging::MessagingService>,
    pub blackboard: Arc<context::Blackboard>,
    pub planning: planning::PlanningService,
    pub telemetry: Arc<telemetry::Telemetry>,
    /// SHA-256 digest of the configured operator credential. The raw credential
    /// is never retained in router state.
    operator_token_digest: Option<[u8; 32]>,
}

impl SwarmApiState {
    /// Build the full state, constructing every sub-service from the shared
    /// store/config. `secret` is the HMAC key for the identity service.
    pub fn new(
        store: Arc<dyn SwarmStore>,
        config: Arc<SwarmConfig>,
        secret: impl Into<String>,
    ) -> Self {
        let store2 = Arc::clone(&store);
        let store3 = Arc::clone(&store);
        let store4 = Arc::clone(&store);
        let store5 = Arc::clone(&store);
        let store6 = Arc::clone(&store);
        let cfg2 = Arc::clone(&config);
        let cfg3 = Arc::clone(&config);
        let cfg4 = Arc::clone(&config);
        let cfg5 = Arc::clone(&config);
        let cfg6 = Arc::clone(&config);

        let identity = identity::IdentityService::new(store2, cfg2, secret);
        let leases = lease::LeaseService::new(store3, cfg3);
        let messaging = messaging::MessagingService::new(store4, cfg4);
        let blackboard = context::Blackboard::new(store5, cfg5);
        let planning = planning::PlanningService::new(store6, cfg6);
        let telemetry = telemetry::Telemetry::new(Arc::clone(&store), Arc::clone(&config));

        SwarmApiState {
            store,
            config,
            identity: Arc::new(identity),
            leases: Arc::new(leases),
            messaging: Arc::new(messaging),
            blackboard: Arc::new(blackboard),
            planning,
            telemetry: Arc::new(telemetry),
            operator_token_digest: None,
        }
    }

    /// Configure the operator credential used by audited administrative routes.
    /// Credentials shorter than 32 bytes or containing whitespace are rejected;
    /// callers should supply a randomly generated secret. The raw value is hashed
    /// immediately and is not retained in the API state.
    pub fn with_operator_token(mut self, token: impl AsRef<str>) -> Result<Self> {
        let token = token.as_ref();
        if token.as_bytes().len() < 32 || token.chars().any(char::is_whitespace) {
            return Err(SwarmError::Invalid(
                "operator token must contain at least 32 bytes and no whitespace".into(),
            ));
        }
        self.operator_token_digest = Some(Sha256::digest(token.as_bytes()).into());
        Ok(self)
    }

    fn operator_token_matches(&self, candidate: &str) -> bool {
        let Some(expected) = self.operator_token_digest.as_ref() else {
            return false;
        };
        if candidate.trim().is_empty() {
            return false;
        }
        let candidate_digest: [u8; 32] = Sha256::digest(candidate.as_bytes()).into();
        bool::from(candidate_digest.ct_eq(expected))
    }

    fn operator_audit_id(&self) -> &'static str {
        // The current operator contract has one configured principal. Do not copy
        // the credential itself into persisted plan/audit records.
        "operator:configured"
    }
}

// ---------------------------------------------------------------------------
// Auth helpers
// ---------------------------------------------------------------------------

/// Extract a bearer token from an `Authorization` header value.
///
/// Mirrors `identity::auth::parse_bearer`; provided here so the API module is
/// self-contained against the axum request parts.
pub fn parse_bearer(header: Option<&str>) -> Option<String> {
    let h = header?;
    let t = h
        .strip_prefix("Bearer ")
        .or_else(|| h.strip_prefix("bearer "))
        .unwrap_or(h);
    let t = t.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// An authenticated worker, extracted from the `Authorization: Bearer <token>` header.
///
/// The token is validated against the identity service and resolved to its associated
/// worker session. Each handler then enforces its specific credential scope and verifies
/// that the session is bound to the swarm named in the route.
#[derive(Clone, Debug)]
pub struct AuthenticatedWorker(pub WorkerSession);

#[cfg(feature = "server")]
impl axum::extract::FromRequestParts<SwarmApiState> for AuthenticatedWorker {
    type Rejection = SwarmError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &SwarmApiState,
    ) -> std::result::Result<Self, Self::Rejection> {
        let auth = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok());
        let token = parse_bearer(auth)
            .ok_or_else(|| SwarmError::Unauthenticated("missing bearer token".into()))?;
        let now = now_rfc3339();

        // Resolve identity first. Each handler repeats verification for the
        // precise operation scope after binding the session to its route swarm.
        let mut cred = None;
        for scope in [
            CredentialScope::Execute,
            CredentialScope::ReadContext,
            CredentialScope::WriteContext,
            CredentialScope::Propose,
        ] {
            if let Ok(c) = state.identity.verify_token(&token, scope, &now).await {
                cred = Some(c);
                break;
            }
        }
        let cred =
            cred.ok_or_else(|| SwarmError::Unauthenticated("invalid or expired token".into()))?;

        let session = state
            .store
            .session_by_worker(&cred.swarm_id, &cred.worker_id)
            .await?
            .ok_or_else(|| SwarmError::Unauthenticated(cred.worker_id.clone()))?;

        Ok(AuthenticatedWorker(session))
    }
}

#[cfg(feature = "server")]
async fn require_worker_scope(
    headers: &HeaderMap,
    state: &SwarmApiState,
    session: &WorkerSession,
    swarm_id: &str,
    scope: CredentialScope,
) -> Result<()> {
    if session.swarm_id != swarm_id {
        return Err(SwarmError::PolicyDenied(
            "worker credential is not scoped to this swarm".into(),
        ));
    }
    let token = parse_bearer(
        headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok()),
    )
    .ok_or_else(|| SwarmError::Unauthenticated("missing bearer token".into()))?;
    let now = now_rfc3339();
    let credential = state.identity.verify_token(&token, scope, &now).await?;
    if credential.swarm_id != swarm_id
        || credential.worker_id != session.worker_id
        || credential.owner_id != session.owner_id
    {
        return Err(SwarmError::Unauthenticated(
            "worker credential does not match the authenticated session".into(),
        ));
    }
    Ok(())
}

/// Require a configured operator credential. Missing configuration fails closed.
#[cfg(feature = "server")]
fn require_operator(headers: &HeaderMap, state: &SwarmApiState) -> Result<()> {
    let candidate = headers
        .get("X-Operator-Token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if state.operator_token_matches(candidate) {
        Ok(())
    } else {
        Err(SwarmError::PolicyDenied(
            "a valid configured operator token is required (X-Operator-Token)".into(),
        ))
    }
}

/// Emit a `RecoveryAction` event recording an audited operator control.
#[cfg(feature = "server")]
async fn emit_recovery(
    state: &SwarmApiState,
    swarm_id: &str,
    worker_id: Option<&str>,
    action: &str,
    detail: serde_json::Value,
) -> Result<()> {
    let ev = SwarmEvent::new(
        format!("evt_{}", id_suffix()),
        Some(swarm_id.to_string()),
        None,
        worker_id.map(str::to_string),
        SwarmEventKind::RecoveryAction,
        serde_json::json!({ "action": action, "detail": detail }),
        now_rfc3339(),
    );
    state.store.append_event(&ev).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Error -> HTTP response mapping
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
#[derive(serde::Serialize)]
struct ApiError {
    error: String,
    kind: &'static str,
}

#[cfg(feature = "server")]
impl axum::response::IntoResponse for SwarmError {
    fn into_response(self) -> axum::response::Response {
        let (status, kind): (StatusCode, &'static str) = match &self {
            SwarmError::Unauthenticated(_) => (StatusCode::UNAUTHORIZED, "unauthenticated"),
            SwarmError::CredentialInvalid(_) => (StatusCode::UNAUTHORIZED, "credential_invalid"),
            SwarmError::FenceConflict(..) => (StatusCode::CONFLICT, "fence_conflict"),
            SwarmError::LeaseStateInvalid(..) => (StatusCode::CONFLICT, "lease_state_invalid"),
            SwarmError::ClaimRaceLost(_) => (StatusCode::CONFLICT, "claim_race_lost"),
            SwarmError::PlanInvalid(..) => (StatusCode::UNPROCESSABLE_ENTITY, "plan_invalid"),
            SwarmError::ActivationRequired(_) => (StatusCode::CONFLICT, "activation_required"),
            SwarmError::DuplicateMessage(_) => (StatusCode::CONFLICT, "duplicate_message"),
            SwarmError::PayloadTooLarge(..) => (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
            SwarmError::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
            SwarmError::Invalid(_) => (StatusCode::BAD_REQUEST, "invalid"),
            SwarmError::PolicyDenied(_) => (StatusCode::FORBIDDEN, "policy_denied"),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        };
        (
            status,
            Json(ApiError {
                error: self.to_string(),
                kind,
            }),
        )
            .into_response()
    }
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Placeholder id suffix generator (replace with `uuid::Uuid::new_v4()` in prod).
#[cfg(feature = "server")]
fn id_suffix() -> String {
    let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
    format!("{:x}", nanos)
}

#[cfg(feature = "server")]
fn add_secs_rfc3339(now: &str, secs: u64) -> String {
    match chrono::DateTime::parse_from_rfc3339(now) {
        Ok(dt) => dt
            .checked_add_signed(chrono::Duration::seconds(secs as i64))
            .map(|d| d.to_rfc3339())
            .unwrap_or_else(|| now.to_string()),
        Err(_) => now.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Request bodies
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct RegisterBody {
    pub owner: String,
    pub worker: String,
    pub credential_id: String,
}

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct DrainBody {
    pub reason: Option<String>,
}

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct RevokeBody {
    pub credential_id: String,
    pub reason: String,
}

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct ReassignBody {
    pub reason: Option<String>,
}

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct SendMessageBody {
    pub target: MessageTarget,
    pub body: PeerMessageBody,
    pub ttl_secs: Option<u64>,
    pub correlation_id: Option<String>,
}

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct BlackboardPostBody {
    pub task_id: Option<String>,
    pub run_id: Option<String>,
    pub body: String,
    pub evidence: serde_json::Value,
    pub confidence: f32,
    pub trust: TrustClass,
    pub revision_of: Option<String>,
    pub supersedes: Vec<String>,
    pub tags: Vec<String>,
}

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct MessagesQuery {
    pub worker: Option<String>,
    pub topic: Option<String>,
    pub limit: Option<usize>,
}

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct ScopeQuery {
    pub scope: Option<String>,
}

#[cfg(feature = "server")]
#[derive(Deserialize)]
pub struct EventsQuery {
    pub after: Option<EventSeq>,
    pub limit: Option<usize>,
}

// ---------------------------------------------------------------------------
// Worker / identity handlers
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
async fn register_worker(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<RegisterBody>,
) -> Result<Json<WorkerSession>> {
    require_operator(&headers, &state)?;
    let now = now_rfc3339();
    let credential = state
        .store
        .get_credential(&body.credential_id)
        .await?
        .ok_or_else(|| SwarmError::NotFound(body.credential_id.clone()))?;
    if credential.owner_id != body.owner
        || credential.worker_id != body.worker
        || credential.swarm_id != swarm_id
        || !credential.is_usable(&now)
        || credential.scopes.is_empty()
    {
        return Err(SwarmError::PolicyDenied(
            "the credential is not usable for this owner, worker, and swarm".into(),
        ));
    }
    let session = state
        .identity
        .register_session(
            &body.owner,
            &body.worker,
            &swarm_id,
            &body.credential_id,
            &now,
        )
        .await?;
    emit_recovery(
        &state,
        &swarm_id,
        Some(&body.worker),
        "register_worker",
        serde_json::json!({ "worker": body.worker }),
    )
    .await?;
    Ok(Json(session))
}

#[cfg(feature = "server")]
async fn heartbeat(
    State(state): State<SwarmApiState>,
    Path((swarm_id, worker_id)): Path<(String, String)>,
    headers: HeaderMap,
    auth: AuthenticatedWorker,
) -> Result<Json<WorkerSession>> {
    if auth.0.worker_id != worker_id {
        return Err(SwarmError::PolicyDenied(
            "worker session does not match the requested worker".into(),
        ));
    }
    require_worker_scope(
        &headers,
        &state,
        &auth.0,
        &swarm_id,
        CredentialScope::Execute,
    )
    .await?;
    let now = now_rfc3339();
    let session = state.identity.heartbeat(&auth.0.session_id, &now).await?;
    Ok(Json(session))
}

#[cfg(feature = "server")]
async fn list_workers(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<WorkerSession>>> {
    require_operator(&headers, &state)?;
    let sessions = state.store.active_sessions(&swarm_id).await?;
    Ok(Json(sessions))
}

#[cfg(feature = "server")]
async fn drain_worker(
    State(state): State<SwarmApiState>,
    Path((swarm_id, worker_id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<DrainBody>,
) -> Result<Json<WorkerSession>> {
    require_operator(&headers, &state)?;
    let session = state
        .store
        .session_by_worker(&swarm_id, &worker_id)
        .await?
        .ok_or_else(|| SwarmError::NotFound(worker_id.clone()))?;
    let now = now_rfc3339();
    let drained = state
        .identity
        .drain_session(&session.session_id, body.reason.as_deref(), &now)
        .await?;
    emit_recovery(
        &state,
        &swarm_id,
        Some(&worker_id),
        "drain_session",
        serde_json::json!({ "reason": body.reason }),
    )
    .await?;
    Ok(Json(drained))
}

#[cfg(feature = "server")]
async fn revoke_credential(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<RevokeBody>,
) -> Result<Json<serde_json::Value>> {
    require_operator(&headers, &state)?;
    let now = now_rfc3339();
    let credential = state
        .store
        .get_credential(&body.credential_id)
        .await?
        .ok_or_else(|| SwarmError::NotFound(body.credential_id.clone()))?;
    if credential.swarm_id != swarm_id {
        return Err(SwarmError::PolicyDenied(
            "the credential does not belong to the requested swarm".into(),
        ));
    }
    state
        .identity
        .revoke_credential(&body.credential_id, &now, &body.reason)
        .await?;
    emit_recovery(
        &state,
        &swarm_id,
        None,
        "revoke_credential",
        serde_json::json!({ "credential_id": body.credential_id, "reason": body.reason }),
    )
    .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Lease handlers
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
async fn list_leases(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<TaskLease>>> {
    require_operator(&headers, &state)?;
    let leases = state.store.active_leases(&swarm_id).await?;
    Ok(Json(leases))
}

#[cfg(feature = "server")]
async fn reassign_task(
    State(state): State<SwarmApiState>,
    Path((swarm_id, task_id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<ReassignBody>,
) -> Result<Json<serde_json::Value>> {
    require_operator(&headers, &state)?;
    let now = now_rfc3339();
    let lease = state
        .store
        .lease_for_task(&task_id)
        .await?
        .ok_or_else(|| SwarmError::NotFound(task_id.clone()))?;
    if lease.swarm_id != swarm_id {
        return Err(SwarmError::NotFound(task_id));
    }
    if lease.state.is_terminal() {
        return Err(SwarmError::LeaseStateInvalid(
            lease.lease_id,
            lease.state.as_str().into(),
        ));
    }
    let reason = body
        .reason
        .clone()
        .unwrap_or_else(|| "operator reassign".into());
    // Expiry reconciliation is scoped to the requested task and swarm; an
    // operator action can never sweep another task's lease as a side effect.
    let reclaimed = state
        .leases
        .reclaim_expired_for_task(&swarm_id, &task_id, &reason, &now)
        .await?;
    if !reclaimed.iter().any(|item| item.lease_id == lease.lease_id) {
        state
            .leases
            .reassign(&lease.lease_id, &reason, &now)
            .await?;
    }
    emit_recovery(
        &state,
        &swarm_id,
        None,
        "reassign_task",
        serde_json::json!({ "task_id": task_id, "reclaimed_expired": reclaimed.len() }),
    )
    .await?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "reclaimed_expired": reclaimed.len(),
    })))
}

// ---------------------------------------------------------------------------
// Messaging handlers
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
async fn list_messages(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    Query(q): Query<MessagesQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<PeerMessage>>> {
    require_operator(&headers, &state)?;
    // PeerMessage has no persisted source-swarm ownership field, so this is an
    // operator-wide inventory despite the swarm-scoped route prefix. Do not filter
    // by MessageTarget::Swarm alone: worker/topic targets can also be swarm-owned.
    let _route_swarm_id = swarm_id;
    let limit = q.limit.unwrap_or(100);
    let msgs = if let Some(topic) = q.topic {
        state.messaging.inbox_for_topic(&topic, limit).await?
    } else if let Some(worker) = q.worker {
        state.messaging.inbox_for_worker(&worker, limit).await?
    } else {
        Vec::new()
    };
    Ok(Json(msgs))
}

#[cfg(feature = "server")]
async fn send_message(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    headers: HeaderMap,
    auth: AuthenticatedWorker,
    Json(body): Json<SendMessageBody>,
) -> Result<Json<serde_json::Value>> {
    require_worker_scope(
        &headers,
        &state,
        &auth.0,
        &swarm_id,
        CredentialScope::WriteContext,
    )
    .await?;
    let now = now_rfc3339();
    let ttl = body.ttl_secs;
    let msg = PeerMessage {
        id: format!("msg_{}", id_suffix()),
        correlation_id: body.correlation_id,
        from_worker: auth.0.worker_id.clone(),
        target: body.target,
        body: body.body,
        ttl_secs: ttl,
        created_at: now.clone(),
        expires_at: ttl.map(|t| add_secs_rfc3339(&now, t)),
        acked: false,
        acked_at: None,
        payload_size: 0,
        signature: None,
    };
    let id = state.messaging.send(msg, &now).await?;
    Ok(Json(serde_json::json!({ "id": id })))
}

// ---------------------------------------------------------------------------
// Blackboard handlers
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
async fn get_blackboard(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    Query(q): Query<ScopeQuery>,
    headers: HeaderMap,
    auth: AuthenticatedWorker,
) -> Result<Json<Vec<BlackboardNote>>> {
    require_worker_scope(
        &headers,
        &state,
        &auth.0,
        &swarm_id,
        CredentialScope::ReadContext,
    )
    .await?;
    let scope = q.scope.unwrap_or_else(|| "*".into());
    let notes = state.blackboard.retrieve(&swarm_id, &scope).await?;
    Ok(Json(notes))
}

#[cfg(feature = "server")]
async fn post_blackboard(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    headers: HeaderMap,
    auth: AuthenticatedWorker,
    Json(body): Json<BlackboardPostBody>,
) -> Result<Json<serde_json::Value>> {
    require_worker_scope(
        &headers,
        &state,
        &auth.0,
        &swarm_id,
        CredentialScope::WriteContext,
    )
    .await?;
    let now = now_rfc3339();
    let note = BlackboardNote {
        id: format!("note_{}", id_suffix()),
        swarm_id: swarm_id.clone(),
        task_id: body.task_id,
        run_id: body.run_id,
        author: auth.0.worker_id.clone(),
        body: body.body,
        evidence: body.evidence,
        confidence: body.confidence,
        trust: body.trust,
        revision_of: body.revision_of,
        supersedes: body.supersedes,
        tags: body.tags,
        created_at: now.clone(),
    };
    let id = state.blackboard.post(note, &now).await?;
    Ok(Json(serde_json::json!({ "id": id })))
}

// ---------------------------------------------------------------------------
// Planning handlers
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
async fn list_plans(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    headers: HeaderMap,
    auth: AuthenticatedWorker,
) -> Result<Json<Vec<PlanProposal>>> {
    require_worker_scope(
        &headers,
        &state,
        &auth.0,
        &swarm_id,
        CredentialScope::ReadContext,
    )
    .await?;
    let plans = state.planning.list(&swarm_id).await?;
    Ok(Json(plans))
}

#[cfg(feature = "server")]
async fn propose_plan(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    auth: AuthenticatedWorker,
    headers: HeaderMap,
    Json(mut body): Json<PlanProposal>,
) -> Result<Json<serde_json::Value>> {
    require_worker_scope(
        &headers,
        &state,
        &auth.0,
        &swarm_id,
        CredentialScope::Propose,
    )
    .await?;
    let now = now_rfc3339();

    body.swarm_id = swarm_id.clone();
    body.owner_id = auth.0.owner_id.clone();
    body.created_at = now.clone();
    if body.status == ProposalStatus::Draft {
        body.status = ProposalStatus::Proposed;
    }
    let id = state.planning.propose(body, &now).await?;
    Ok(Json(serde_json::json!({ "id": id })))
}

#[cfg(feature = "server")]
async fn activate_plan(
    State(state): State<SwarmApiState>,
    Path((swarm_id, plan_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>> {
    require_operator(&headers, &state)?;
    let proposal = state
        .planning
        .store
        .get_proposal(&plan_id)
        .await?
        .ok_or_else(|| SwarmError::NotFound(format!("plan proposal `{plan_id}`")))?;
    if proposal.swarm_id != swarm_id {
        return Err(SwarmError::NotFound(format!("plan proposal `{plan_id}`")));
    }
    let activated_by = state.operator_audit_id();
    let now = now_rfc3339();
    state
        .planning
        .activate(&plan_id, activated_by, &now)
        .await?;
    emit_recovery(
        &state,
        &swarm_id,
        None,
        "activate_plan",
        serde_json::json!({ "plan_id": plan_id }),
    )
    .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Telemetry / events handlers
// ---------------------------------------------------------------------------

#[cfg(feature = "server")]
async fn telemetry_snapshot(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<telemetry::SwarmMetrics>> {
    require_operator(&headers, &state)?;
    let now = now_rfc3339();
    let metrics = state.telemetry.snapshot(&swarm_id, &now).await?;
    Ok(Json(metrics))
}

#[cfg(feature = "server")]
async fn get_events(
    State(state): State<SwarmApiState>,
    Path(swarm_id): Path<String>,
    Query(q): Query<EventsQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<SwarmEvent>>> {
    require_operator(&headers, &state)?;
    let after = q.after.unwrap_or(0);
    let limit = q.limit.unwrap_or(state.config.replay_batch);
    let events = state
        .store
        .replay_events_for_swarm(&swarm_id, after, limit)
        .await?;
    Ok(Json(events))
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

/// Build the operator API router with all routes mounted under
/// `/api/swarms/{swarm_id}/...` and bound to the given [`SwarmApiState`].
#[cfg(feature = "server")]
pub fn router(state: SwarmApiState) -> Router {
    router_at("/api/swarms", state)
}

/// Build the plugin-hosted versioned API surface. Phoenix already owns workforce routes
/// under `/api/swarms`, so plugin composition uses this isolated namespace to avoid route
/// collisions while preserving the standalone router's existing paths.
#[cfg(feature = "server")]
pub fn plugin_router(state: SwarmApiState) -> Router {
    router_at("/api/plugins/phoenix.swarm/v1/swarms", state)
}

#[cfg(feature = "server")]
fn router_at(prefix: &str, state: SwarmApiState) -> Router {
    Router::new()
        .route(
            &format!("{prefix}/{{swarm_id}}/workers/register"),
            post(register_worker),
        )
        .route(
            &format!("{prefix}/{{swarm_id}}/workers/{{worker_id}}/heartbeat"),
            post(heartbeat),
        )
        .route(&format!("{prefix}/{{swarm_id}}/workers"), get(list_workers))
        .route(
            &format!("{prefix}/{{swarm_id}}/workers/{{worker_id}}/drain"),
            post(drain_worker),
        )
        .route(
            &format!("{prefix}/{{swarm_id}}/credentials/revoke"),
            post(revoke_credential),
        )
        .route(&format!("{prefix}/{{swarm_id}}/leases"), get(list_leases))
        .route(
            &format!("{prefix}/{{swarm_id}}/tasks/{{task_id}}/reassign"),
            post(reassign_task),
        )
        .route(
            &format!("{prefix}/{{swarm_id}}/messages"),
            get(list_messages).post(send_message),
        )
        .route(
            &format!("{prefix}/{{swarm_id}}/blackboard"),
            get(get_blackboard).post(post_blackboard),
        )
        .route(
            &format!("{prefix}/{{swarm_id}}/plans"),
            get(list_plans).post(propose_plan),
        )
        .route(
            &format!("{prefix}/{{swarm_id}}/plans/{{plan_id}}/activate"),
            post(activate_plan),
        )
        .route(
            &format!("{prefix}/{{swarm_id}}/telemetry"),
            get(telemetry_snapshot),
        )
        .route(&format!("{prefix}/{{swarm_id}}/events"), get(get_events))
        .with_state(state)
}

#[cfg(all(test, feature = "server"))]
mod operator_auth_tests {
    use super::*;

    fn state() -> SwarmApiState {
        SwarmApiState::new(
            Arc::new(crate::storage::MemorySwarmStore::new()),
            Arc::new(SwarmConfig::default()),
            "worker-identity-hmac-key",
        )
    }

    #[test]
    fn operator_routes_fail_closed_without_a_configured_token() {
        let mut headers = HeaderMap::new();
        headers.insert("X-Operator-Token", "anything-at-all".parse().unwrap());

        assert!(require_operator(&headers, &state()).is_err());
    }

    #[test]
    fn operator_token_is_required_to_be_strong_and_compared_by_digest() {
        let token = "a-secure-operator-token-with-32-bytes";
        assert!(state().with_operator_token("short").is_err());
        let configured = state().with_operator_token(token).unwrap();
        assert_eq!(configured.operator_audit_id(), "operator:configured");
        assert!(!configured.operator_audit_id().contains(token));

        let mut headers = HeaderMap::new();
        headers.insert("X-Operator-Token", token.parse().unwrap());
        assert!(require_operator(&headers, &configured).is_ok());

        headers.insert(
            "X-Operator-Token",
            "different-secure-token-value-123456".parse().unwrap(),
        );
        assert!(require_operator(&headers, &configured).is_err());
    }

    #[tokio::test]
    async fn worker_scope_checks_enforce_scope_and_route_swarm_binding() {
        let store = Arc::new(crate::storage::MemorySwarmStore::new());
        let state = SwarmApiState::new(
            store,
            Arc::new(SwarmConfig::default()),
            "worker-identity-hmac-key",
        );
        let now = chrono::Utc::now().to_rfc3339();
        let (credential, token) = state
            .identity
            .issue_credential(
                "owner-a",
                "worker-a",
                "swarm-a",
                vec![CredentialScope::ReadContext],
                &now,
            )
            .await
            .unwrap();
        let session = state
            .identity
            .register_session("owner-a", "worker-a", "swarm-a", &credential.id, &now)
            .await
            .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());

        assert!(require_worker_scope(
            &headers,
            &state,
            &session,
            "swarm-a",
            CredentialScope::ReadContext,
        )
        .await
        .is_ok());
        assert!(require_worker_scope(
            &headers,
            &state,
            &session,
            "swarm-a",
            CredentialScope::WriteContext,
        )
        .await
        .is_err());
        assert!(require_worker_scope(
            &headers,
            &state,
            &session,
            "swarm-b",
            CredentialScope::ReadContext,
        )
        .await
        .is_err());
    }
}

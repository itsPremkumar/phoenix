//! The APEX control surface, and the enterprise's deterministic evaluators.
//!
//! The plane is a singleton: there is one autonomy contract, one emergency stop and
//! one read-only status projection per installation, so the state lives here and not
//! in a request. The enterprise endpoints are evaluators: they take the DAG, the RFC,
//! the blackboard, the treasury or the attestation as given and answer the question
//! about it. They change nothing.
//!
//! The executive cycle is the durable port of Alpha's `apex/executive.py`: a
//! model-free pass that reads the session's frozen contract and durable state,
//! decides the next action with attributable reason codes, parks blocked
//! sessions behind real approval records, and applies only the transitions it
//! owns. It decides, it does not execute — except that a profile granting
//! autonomy may perform the exact durable dispatch claim the operator route
//! performs. `POST /api/apex/executive/sweep` runs one bounded pass over every
//! active session; no internal background loop drives it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{LazyLock, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use phoenix_core::{ApprovalId, RunId, ThreadId};
use phoenix_security::identity::{Action, Principal, Resource, Role};
use phoenix_orchestrator::apex::{
    AgentFactory, AutonomyContract, ControlPlane, DecisionCandidate, LockRegistry, Refusal,
    SubjectState,
};
use phoenix_orchestrator::enterprise;
use phoenix_storage_surrealdb::{
    capability_ledger::CapabilityLedger, ApprovalRepository, ConversationRepository, RunRepository,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The one control plane.
static PLANE: LazyLock<Mutex<ControlPlane>> = LazyLock::new(|| Mutex::new(ControlPlane::default()));

/// The one lock registry.
static LOCKS: LazyLock<Mutex<LockRegistry>> = LazyLock::new(|| Mutex::new(LockRegistry::new()));

/// The one agent factory.
static FACTORY: LazyLock<Mutex<AgentFactory>> = LazyLock::new(|| Mutex::new(AgentFactory::new()));

const APEX_SESSIONS: &str = "apex_session";
const APEX_MODES: &str = "apex_mode";
const APEX_GOALS: &str = "apex_goal";
const APEX_APPROVALS: &str = "apex_approval";
/// A claimed APEX dispatch that has not created a durable run for this long is
/// treated as an unknown admission outcome. It is fenced for operator review;
/// Phoenix must not guess whether starting it again would duplicate work.
const APEX_STARTING_DISPATCH_STALE_SECONDS: i64 = 60;
const ENTERPRISE_RFCS: &str = "enterprise_rfc";
const ENTERPRISE_TREASURY: &str = "enterprise_treasury";
const ENTERPRISE_RUNTIME: &str = "enterprise_runtime";

static ENTERPRISE_PROCESS_STARTED: LazyLock<std::time::Instant> =
    LazyLock::new(std::time::Instant::now);

/// The APEX and enterprise routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/apex/status", get(status))
        .route("/api/apex/policy", get(apex_policy))
        .route("/api/apex/estop", post(engage).delete(release))
        .route("/api/apex/cycle", post(run_cycle))
        .route("/api/apex/contract", put(set_contract))
        .route("/api/apex/locks", post(take_lock))
        .route("/api/apex/locks/{name}", delete(drop_lock))
        .route("/api/apex/strategy", post(resolve_strategy))
        .route("/api/apex/agents/spawn", post(spawn_agent))
        .route(
            "/api/apex/sessions",
            get(list_sessions).post(create_session),
        )
        .route("/api/apex/sessions/{session_id}", get(get_session))
        // Legacy alias the shared frontend still calls. Same handler, same ledger
        // record - not a second storage path.
        .route("/api/apex/{session_id}", get(get_session))
        .route(
            "/api/apex/sessions/{session_id}/dispatch",
            post(dispatch_session),
        )
        .route("/api/apex/sessions/{session_id}/cycle", post(cycle_session))
        .route("/api/apex/executive/sweep", post(executive_sweep))
        .route("/api/apex/sessions/{session_id}/steer", post(steer_session))
        .route(
            "/api/apex/sessions/{session_id}/replan",
            post(replan_session),
        )
        .route(
            "/api/apex/sessions/{session_id}/acceptance",
            post(submit_session_acceptance),
        )
        .route("/api/apex/pause", post(pause_apex))
        .route("/api/apex/resume", post(resume_apex))
        .route("/api/apex/stop", post(stop_apex))
        .route("/api/apex/mode", get(get_apex_mode))
        .route("/api/apex/enable", post(enable_apex_mode))
        .route("/api/apex/disable", post(disable_apex_mode))
        .route("/api/apex/invariants", get(run_apex_invariants))
        .route(
            "/api/apex/goals",
            get(list_apex_goals).post(create_apex_goal),
        )
        .route("/api/apex/goals/{goal_id}", get(get_apex_goal))
        .route("/api/apex/goals/{goal_id}/steer", post(steer_apex_goal))
        .route("/api/apex/goals/{goal_id}/replan", post(replan_apex_goal))
        .route("/api/apex/goals/{goal_id}/verify", post(verify_apex_goal))
        .route("/api/apex/goals/{goal_id}/tasks", get(list_apex_goal_tasks))
        .route(
            "/api/apex/goals/{goal_id}/agents",
            get(list_apex_goal_agents),
        )
        .route(
            "/api/apex/goals/{goal_id}/workflow",
            get(get_apex_goal_workflow),
        )
        .route(
            "/api/apex/goals/{goal_id}/events",
            get(list_apex_goal_events),
        )
        .route(
            "/api/apex/goals/{goal_id}/decisions",
            get(list_apex_goal_decisions),
        )
        .route(
            "/api/apex/goals/{goal_id}/evidence",
            get(list_apex_goal_evidence).post(record_apex_goal_evidence),
        )
        .route(
            "/api/apex/goals/{goal_id}/failures",
            get(list_apex_goal_failures),
        )
        .route("/api/apex/approvals", get(list_apex_approvals))
        .route(
            "/api/apex/approvals/{approval_id}/approve",
            post(approve_apex_approval),
        )
        .route(
            "/api/apex/approvals/{approval_id}/reject",
            post(reject_apex_approval),
        )
        .route("/api/enterprise/hierarchy", get(the_hierarchy))
        .route(
            "/api/enterprise/rfcs",
            get(list_enterprise_rfcs).post(create_enterprise_rfc),
        )
        .route("/api/enterprise/rfcs/{rfc_id}", get(get_enterprise_rfc))
        .route(
            "/api/enterprise/rfcs/{rfc_id}/review",
            post(review_enterprise_rfc),
        )
        .route(
            "/api/enterprise/rfcs/{rfc_id}/debate",
            post(debate_enterprise_rfc),
        )
        .route(
            "/api/enterprise/rfcs/{rfc_id}/gate",
            post(gate_enterprise_rfc),
        )
        .route("/api/enterprise/treasury", get(get_enterprise_treasury))
        .route(
            "/api/enterprise/treasury/allocate",
            post(allocate_enterprise_treasury_tokens),
        )
        .route(
            "/api/enterprise/treasury/reset-breaker",
            post(reset_enterprise_treasury_breaker),
        )
        .route("/api/enterprise/telemetry", get(get_enterprise_telemetry))
        .route(
            "/api/enterprise/heartbeat",
            post(trigger_enterprise_heartbeat),
        )
        .route("/api/enterprise/dag/validate", post(validate_dag))
        .route("/api/enterprise/rfc/verdict", post(rfc_verdict))
        .route(
            "/api/enterprise/blackboard/consensus",
            post(blackboard_consensus),
        )
        .route("/api/enterprise/treasury/simulate", post(treasury_simulate))
        .route("/api/enterprise/release/attest", post(release_attest))
}

#[derive(Debug, Deserialize)]
struct ApexStatusQuery {
    session_id: Option<String>,
    include_invariants: Option<bool>,
}

/// Read the APEX capability surface using the frontend's public response
/// contract. Unwired runtime enforcement is reported as unavailable.
async fn status(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ApexStatusQuery>,
) -> Response {
    let _include_invariants = query.include_invariants;
    if let Err(response) = require_apex_read(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner = crate::memory_owner_for_principal(&principal);
    let mode_key = apex_mode_record_id(&owner);
    let mode = match ledger.get(APEX_MODES, &mode_key).await {
        Ok(mode) => mode,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let loaded_rows = match ledger.list(APEX_SESSIONS, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let mut rows = Vec::with_capacity(loaded_rows.len());
    for row in loaded_rows {
        match reconcile_apex_run(&state, &ledger, row).await {
            Ok(row) => rows.push(row),
            Err(response) => return response,
        }
    }
    let mut by_state = BTreeMap::<String, usize>::new();
    let mut by_dispatch = BTreeMap::<String, usize>::new();
    let mut by_run_status = BTreeMap::<String, usize>::new();
    let mut needs_attention = 0usize;
    let mut active = 0usize;
    let mut terminal = 0usize;
    for row in &rows {
        *by_state.entry(row.state.clone()).or_default() += 1;
        if let Some(value) = row.body.get("dispatch_state").and_then(Value::as_str) {
            *by_dispatch.entry(value.to_owned()).or_default() += 1;
        }
        if let Some(value) = row.body.get("run_status").and_then(Value::as_str) {
            *by_run_status.entry(value.to_owned()).or_default() += 1;
        }
        if row.state == "active" {
            active += 1;
        }
        if matches!(row.state.as_str(), "completed" | "failed" | "cancelled") {
            terminal += 1;
        }
        if matches!(row.state.as_str(), "blocked" | "failed")
            || row.body.get("dispatch_state").and_then(Value::as_str)
                == Some("awaiting_verification")
        {
            needs_attention += 1;
        }
    }
    let plane_status = PLANE.lock().unwrap().status();
    // The per-session contract is enforced by the executive cycle (digest,
    // profile, budgets), so fleet-level admission is now: the durable mode is
    // enabled and the emergency stop is clear.
    let mode_enabled = mode
        .as_ref()
        .and_then(|r| r.body.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let fleet = json!({
        "available": true,
        "mode": if plane_status.emergency_stopped { "emergency_stopped" } else if mode_enabled { "requested" } else { "off" },
        "generation": Value::Null,
        "reason": "Phoenix persists APEX mode intent, but the profile contract is not connected to run admission.",
        "estop_sentinel": plane_status.emergency_stopped,
        "admits_work": mode_enabled && !plane_status.emergency_stopped,
    });
    let mut result = json!({
        "schema": "phoenix.apex.status.v1",
        "contract": {"available": true,
            "reason": "each session freezes its profile and budgets into a contract snapshot at creation; the executive cycle enforces the digest, the autonomy profile, and the max_tool_calls/max_replans budgets per session. Fleet-wide run admission is still not gated by a global contract."},
        "fleet": fleet,
        "sessions": {
            "available": true,
            "reason": if rows.len() == 500 { "counts cover the newest 500 owner-scoped sessions; older records may exist" } else { "" },
            "total": if rows.len() == 500 { Value::Null } else { json!(rows.len()) },
            "by_state": by_state,
            "by_dispatch_state": by_dispatch,
            "by_run_status": by_run_status,
            "needs_attention": needs_attention,
            "active": active,
            "terminal": terminal,
        }
    });
    if let Some(session_id) = query.session_id {
        match ledger.get(APEX_SESSIONS, &session_id).await {
            Ok(Some(record)) => {
                result["session"] = json!({"available": true, "session_id": record.body.get("session_id"),
                    "objective": record.body.get("objective"), "state": record.state,
                    "profile": record.body.get("profile"), "contract_digest": record.body.get("contract_digest"),
                    "mission_id": record.body.get("mission_id"), "contract_drift": false,
                    "blocked_reason": record.body.get("blocked_reason"), "cycle_count": record.body.get("cycle_count"),
                    "acceptance_criteria": record.body.get("acceptance_criteria"), "updated_at": record.body.get("updated_at")});
            }
            Ok(None) => {
                result["session"] = json!({"available": false, "reason": format!("APEX session `{session_id}` was not found for this owner")})
            }
            Err(error) => return crate::routes::parity::map_error(error),
        }
    }
    Json(result).into_response()
}

#[derive(Debug, Deserialize)]
struct ApexPolicyQuery {
    profile: Option<String>,
}

/// Explain the profile names without claiming that their permissions are
/// enforced by the run adapter yet.
async fn apex_policy(Query(query): Query<ApexPolicyQuery>) -> Response {
    let profile = query.profile.as_deref().unwrap_or("off");
    if !matches!(profile, "off" | "assist" | "autonomous" | "apex_max") {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "profile must be off, assist, autonomous, or apex_max",
        );
    }
    Json(json!({
        "profile": profile, "enabled": false, "digest": apex_mode_digest(profile),
        "budget": {"max_active_agents": Value::Null, "max_parallel_tasks": Value::Null,
            "max_delegation_depth": Value::Null, "max_replans": Value::Null,
            "max_retries_per_failure_class": Value::Null, "max_runtime_minutes": Value::Null,
            "max_tool_calls": Value::Null, "max_total_tokens": Value::Null},
        "emergency_stop": PLANE.lock().unwrap().status().emergency_stopped,
        "authority_granted": [], "protected_actions": {},
        "policy_sites": {
            "executive_cycle": "wired: the session cycle enforces the frozen contract digest, profile autonomy, and max_tool_calls/max_replans budgets",
            "dispatch_admission": "wired: autonomous profiles dispatch through the same durable claim as the operator route; assist and off profiles record the decision for an operator",
            "acceptance_gate": "wired: only the acceptance gate can complete a session"
        },
        "policy_sites_live": ["executive_cycle", "dispatch_admission", "acceptance_gate"],
        "policy_sites_missing": ["runtime_wide_policy_enforcement", "fleet_generation_admission"],
        "note": "This endpoint identifies the requested profile only; budgets are per-session, frozen into each session's contract snapshot and enforced by the executive cycle and the acceptance gate. Profile authority is not yet connected to every Phoenix run-admission surface."
    })).into_response()
}

/// Engage the emergency stop.
async fn engage() -> Response {
    let mut plane = PLANE.lock().unwrap();
    plane.engage_emergency_stop();
    Json(json!({ "data": plane.status(), "stopped": true })).into_response()
}

/// Release the emergency stop.
async fn release() -> Response {
    let mut plane = PLANE.lock().unwrap();
    plane.release_emergency_stop();
    Json(json!({ "data": plane.status(), "stopped": false })).into_response()
}

/// The body of a decision cycle.
#[derive(Debug, Deserialize)]
pub struct CycleRequest {
    /// The states the subjects are in, as the last observation saw them.
    #[serde(default)]
    pub subjects: Vec<SubjectState>,
    /// The things the executive is considering.
    #[serde(default)]
    pub candidates: Vec<DecisionCandidate>,
}

/// Run one bounded decision cycle through the plane.
async fn run_cycle(Json(body): Json<CycleRequest>) -> Response {
    let mut plane = PLANE.lock().unwrap();
    let cycle = plane.run_cycle(&body.subjects, &body.candidates);
    Json(json!({ "data": cycle })).into_response()
}

/// Replace the autonomy contract in force.
async fn set_contract(Json(contract): Json<AutonomyContract>) -> Response {
    let mut plane = PLANE.lock().unwrap();
    plane.contract = contract;
    Json(json!({ "data": plane.status() })).into_response()
}

/// The body of a lock take.
#[derive(Debug, Deserialize)]
pub struct LockRequest {
    /// The lock's name.
    pub name: String,
    /// Who wants the lock.
    pub holder: String,
    /// How long the lock lives, in milliseconds.
    pub ttl_ms: i64,
}

/// Take a lock.
async fn take_lock(Json(body): Json<LockRequest>) -> Response {
    let now = chrono::Utc::now().timestamp_millis();
    let mut locks = LOCKS.lock().unwrap();
    match locks.acquire(&body.name, &body.holder, body.ttl_ms, now) {
        Ok(()) => {
            let held: Vec<(String, String)> = locks.held(now);
            Json(json!({ "data": { "acquired": true, "held": held } })).into_response()
        }
        Err(refusal @ Refusal::LockHeld { .. }) => {
            crate::api_error(StatusCode::CONFLICT, format!("{refusal:?}"))
        }
        Err(_) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, "unreachable refusal"),
    }
}

/// The query for dropping a lock.
#[derive(Debug, Deserialize)]
pub struct HolderQuery {
    /// The holder that must want to release.
    pub holder: String,
}

/// Release a lock; only the holder may.
async fn drop_lock(Path(name): Path<String>, Query(query): Query<HolderQuery>) -> Response {
    let now = chrono::Utc::now().timestamp_millis();
    let mut locks = LOCKS.lock().unwrap();
    if locks.release(&name, &query.holder) {
        let held: Vec<(String, String)> = locks.held(now);
        Json(json!({ "data": { "released": true, "held": held } })).into_response()
    } else {
        crate::api_error(
            StatusCode::NOT_FOUND,
            "no such lock held by that holder (or it expired)",
        )
    }
}

/// The C-Suite, read from scratch.
async fn the_hierarchy() -> Response {
    let chiefs: Vec<_> = [
        enterprise::Chief::Ceo,
        enterprise::Chief::Cto,
        enterprise::Chief::Cfo,
        enterprise::Chief::Coo,
        enterprise::Chief::Clo,
    ]
    .into_iter()
    .map(|chief| {
        json!({
            "chief": chief.as_str(),
            "reports_to": chief.reports_to().map(|above| above.as_str()),
            "may_act_alone": chief.may_act_alone(),
        })
    })
    .collect();
    Json(json!({
        "data": {
            "sane": enterprise::hierarchy_sane(),
            "chiefs": chiefs,
        }
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct EnterpriseRfcCreateRequest {
    title: String,
    author_bot: String,
    department: String,
    summary: String,
    proposal_content: String,
    #[serde(default)]
    affected_departments: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct EnterpriseRfcListQuery {
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct EnterpriseRfcReviewRequest {
    reviewer_bot: String,
    department: String,
    verdict: String,
    argument: String,
    epistemic_confidence: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct EnterpriseRfcDebateRequest {
    speaker_bot: String,
    department: String,
    stance: String,
    claim: String,
    #[serde(default)]
    evidence: String,
    counter_to_id: Option<String>,
    epistemic_weight: Option<f64>,
}

fn require_enterprise_read(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Workflows, Action::Read)
}

fn require_enterprise_admin(state: &AppState, principal: &Principal) -> Result<(), Response> {
    if !state.auth.is_enabled() && !principal.is_authenticated() {
        return Ok(());
    }
    let permission = phoenix_security::identity::Permission::new(Resource::Workflows, Action::Admin);
    if principal.has_role(Role::Admin) || state.auth.allows(principal, permission) {
        Ok(())
    } else {
        Err(crate::api_error(
            StatusCode::FORBIDDEN,
            "enterprise RFC mutations require an administrator",
        ))
    }
}

fn enterprise_rfc_gate(body: &Value) -> (f64, bool, String) {
    let reviews = body
        .get("reviews")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if reviews.is_empty() {
        return (0.0, false, "No reviews submitted yet.".to_owned());
    }
    for review in &reviews {
        let verdict = review
            .get("verdict")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let reviewer = review
            .get("reviewer_bot")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if matches!(verdict, "reject" | "block")
            && matches!(reviewer, "bot-ciso" | "bot-cto" | "bot-ceo")
        {
            let argument = review
                .get("argument")
                .and_then(Value::as_str)
                .unwrap_or_default();
            return (
                0.2,
                false,
                format!("Blocked by leadership veto from {reviewer}: {argument}"),
            );
        }
    }
    let mut total = 0.0f64;
    let mut positive = 0.0f64;
    let mut departments = BTreeSet::new();
    for review in &reviews {
        let confidence = review
            .get("epistemic_confidence")
            .and_then(Value::as_f64)
            .unwrap_or(0.5);
        total += confidence;
        departments.insert(
            review
                .get("department")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        );
        match review
            .get("verdict")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "approve" => positive += confidence,
            "amend" => positive += confidence * 0.7,
            _ => {}
        }
    }
    let score = ((positive / total.max(0.001)) * 100.0).round() / 100.0;
    let required: BTreeSet<String> = body
        .get("affected_departments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let has_quorum =
        departments.len() >= 2 || (!required.is_empty() && required.is_subset(&departments));
    if score >= 0.75 && has_quorum {
        (
            score,
            true,
            format!("Consensus achieved ({score:.2} >= 0.75) with multi-department quorum."),
        )
    } else if !has_quorum {
        let reviewed = departments.into_iter().collect::<Vec<_>>().join(", ");
        let needed = required.into_iter().collect::<Vec<_>>().join(", ");
        (
            score,
            false,
            format!("Quorum not met: reviewed depts [{reviewed}] < required [{needed}]"),
        )
    } else {
        (
            score,
            false,
            format!("Consensus score {score:.2} below required 0.75 threshold."),
        )
    }
}

fn recompute_enterprise_rfc(body: &mut Value) {
    let (score, passed, reason) = enterprise_rfc_gate(body);
    body["consensus_score"] = json!(score);
    body["gating_passed"] = json!(passed);
    body["gating_reason"] = json!(reason);
    if passed {
        body["status"] = json!("approved");
    } else if body.get("status").and_then(Value::as_str) == Some("approved") {
        body["status"] = json!("debating");
    }
    body["updated_at"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
}

async fn list_enterprise_rfcs(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<EnterpriseRfcListQuery>,
) -> Response {
    if let Err(response) = require_enterprise_read(&state, &principal) {
        return response;
    }
    if query.status.as_deref().is_some_and(|status| {
        !matches!(
            status,
            "draft" | "under_review" | "debating" | "approved" | "rejected" | "implemented"
        )
    }) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "status is not a supported enterprise RFC state",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    match ledger.list(ENTERPRISE_RFCS, None, 500).await {
        Ok(records) => Json(
            records
                .into_iter()
                .map(|record| record.body)
                .filter(|body| {
                    query.status.as_deref().is_none_or(|status| {
                        body.get("status").and_then(Value::as_str) == Some(status)
                    })
                })
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn create_enterprise_rfc(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<EnterpriseRfcCreateRequest>,
) -> Response {
    if let Err(response) = require_enterprise_admin(&state, &principal) {
        return response;
    }
    for (name, value, min, max) in [
        ("title", input.title.as_str(), 3usize, 500usize),
        ("author_bot", input.author_bot.as_str(), 1usize, 200usize),
        ("department", input.department.as_str(), 1usize, 200usize),
        ("summary", input.summary.as_str(), 5usize, 8000usize),
        (
            "proposal_content",
            input.proposal_content.as_str(),
            5usize,
            64_000usize,
        ),
    ] {
        if value.trim().len() < min || value.len() > max {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("{name} must be between {min} and {max} bytes"),
            );
        }
    }
    if input.affected_departments.len() > 100
        || input
            .affected_departments
            .iter()
            .any(|value| value.trim().is_empty() || value.len() > 200)
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "affected_departments must contain at most 100 non-empty names of at most 200 bytes",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let id = crate::routes::parity::new_id("rfc");
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let body = json!({"rfc_id": id, "title": input.title.trim(), "author_bot": input.author_bot.trim(), "department": input.department.trim(), "status": "under_review", "summary": input.summary.trim(), "proposal_content": input.proposal_content, "affected_departments": input.affected_departments, "reviews": [], "debate_thread": [], "consensus_score": 0.0, "gating_passed": false, "gating_reason": "Under multi-agent review", "created_at": now, "updated_at": now});
    match ledger
        .put(ENTERPRISE_RFCS, &id, "under_review", body, Some(0))
        .await
    {
        Ok(record) => {
            let journal_warning = ledger
                .append_event(
                    ENTERPRISE_RFCS,
                    &id,
                    "rfc_created",
                    json!({"department": input.department, "author_bot": input.author_bot}),
                )
                .await
                .err()
                .map(|error| error.to_string());
            let mut response = record.body;
            response["journal_warning"] = json!(journal_warning);
            (StatusCode::CREATED, Json(response)).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn get_enterprise_rfc(
    State(state): State<AppState>,
    principal: Principal,
    Path(rfc_id): Path<String>,
) -> Response {
    if let Err(response) = require_enterprise_read(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    match ledger.get(ENTERPRISE_RFCS, &rfc_id).await {
        Ok(Some(record)) => Json(record.body).into_response(),
        Ok(None) => crate::routes::parity::not_found(format!("Enterprise RFC `{rfc_id}`")),
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn review_enterprise_rfc(
    State(state): State<AppState>,
    principal: Principal,
    Path(rfc_id): Path<String>,
    Json(input): Json<EnterpriseRfcReviewRequest>,
) -> Response {
    if let Err(response) = require_enterprise_admin(&state, &principal) {
        return response;
    }
    let verdict = input.verdict.trim().to_ascii_lowercase();
    if input.reviewer_bot.trim().is_empty()
        || input.reviewer_bot.len() > 200
        || input.department.trim().is_empty()
        || input.department.len() > 200
        || input.argument.trim().len() < 2
        || input.argument.len() > 8000
        || !matches!(verdict.as_str(), "approve" | "reject" | "amend")
        || input
            .epistemic_confidence
            .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "reviewer, department, argument, verdict, or epistemic_confidence is invalid",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let record = match ledger.get(ENTERPRISE_RFCS, &rfc_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return crate::routes::parity::not_found(format!("Enterprise RFC `{rfc_id}`")),
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let mut body = record.body.clone();
    let confidence = input.epistemic_confidence.unwrap_or(0.5).clamp(0.1, 1.0);
    let review_id = crate::routes::parity::new_id("review");
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let review = json!({"review_id": review_id, "reviewer_bot": input.reviewer_bot.trim(), "department": input.department.trim(), "verdict": verdict, "epistemic_confidence": confidence, "confidence_basis": if input.epistemic_confidence.is_some() { "caller_supplied" } else { "neutral_baseline_0.5" }, "argument": input.argument.trim(), "created_at": now});
    if !body["reviews"].is_array() {
        body["reviews"] = json!([]);
    }
    let Some(reviews) = body["reviews"].as_array_mut() else {
        return crate::api_error(StatusCode::CONFLICT, "RFC review list is malformed");
    };
    reviews.retain(|existing| {
        existing.get("reviewer_bot").and_then(Value::as_str) != Some(input.reviewer_bot.trim())
    });
    reviews.push(review.clone());
    recompute_enterprise_rfc(&mut body);
    let state_name = body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or(record.state.as_str())
        .to_owned();
    match ledger
        .put(
            ENTERPRISE_RFCS,
            &rfc_id,
            &state_name,
            body,
            Some(record.version),
        )
        .await
    {
        Ok(_) => {
            let journal_warning = ledger.append_event(ENTERPRISE_RFCS, &rfc_id, "rfc_review_submitted", json!({"review_id": review_id, "reviewer_bot": input.reviewer_bot, "verdict": verdict})).await.err().map(|error| error.to_string());
            let mut response = review;
            response["journal_warning"] = json!(journal_warning);
            (StatusCode::CREATED, Json(response)).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn debate_enterprise_rfc(
    State(state): State<AppState>,
    principal: Principal,
    Path(rfc_id): Path<String>,
    Json(input): Json<EnterpriseRfcDebateRequest>,
) -> Response {
    if let Err(response) = require_enterprise_admin(&state, &principal) {
        return response;
    }
    let stance = input.stance.trim().to_ascii_lowercase();
    if input.speaker_bot.trim().is_empty()
        || input.speaker_bot.len() > 200
        || input.department.trim().is_empty()
        || input.department.len() > 200
        || !matches!(stance.as_str(), "pro" | "con" | "amend" | "synthesis")
        || input.claim.trim().len() < 2
        || input.claim.len() > 8000
        || input.evidence.len() > 16_000
        || input
            .counter_to_id
            .as_ref()
            .is_some_and(|id| id.len() > 200)
        || input
            .epistemic_weight
            .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
    {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "speaker, department, stance, claim, evidence, counter_to_id, or epistemic_weight is invalid");
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let record = match ledger.get(ENTERPRISE_RFCS, &rfc_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return crate::routes::parity::not_found(format!("Enterprise RFC `{rfc_id}`")),
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let mut body = record.body.clone();
    let argument_id = crate::routes::parity::new_id("argument");
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let argument = json!({"argument_id": argument_id, "speaker_bot": input.speaker_bot.trim(), "department": input.department.trim(), "stance": stance, "claim": input.claim.trim(), "evidence": input.evidence, "counter_to_id": input.counter_to_id, "epistemic_weight": input.epistemic_weight.unwrap_or(0.5).clamp(0.1, 1.0), "confidence_basis": if input.epistemic_weight.is_some() { "caller_supplied" } else { "neutral_baseline_0.5" }, "created_at": now});
    if !body["debate_thread"].is_array() {
        body["debate_thread"] = json!([]);
    }
    let Some(thread) = body["debate_thread"].as_array_mut() else {
        return crate::api_error(StatusCode::CONFLICT, "RFC debate thread is malformed");
    };
    if thread.len() >= 1000 {
        return crate::api_error(
            StatusCode::CONFLICT,
            "RFC debate thread reached its 1000 argument limit",
        );
    }
    if let Some(counter_id) = input.counter_to_id.as_deref() {
        if !thread
            .iter()
            .any(|item| item.get("argument_id").and_then(Value::as_str) == Some(counter_id))
        {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "counter_to_id does not identify an argument in this RFC",
            );
        }
    }
    thread.push(argument.clone());
    if body.get("status").and_then(Value::as_str) == Some("under_review") {
        body["status"] = json!("debating");
    }
    recompute_enterprise_rfc(&mut body);
    let state_name = body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or(&record.state)
        .to_owned();
    match ledger
        .put(
            ENTERPRISE_RFCS,
            &rfc_id,
            &state_name,
            body,
            Some(record.version),
        )
        .await
    {
        Ok(_) => {
            let journal_warning = ledger.append_event(ENTERPRISE_RFCS, &rfc_id, "rfc_debate_argument", json!({"argument_id": argument_id, "speaker_bot": input.speaker_bot, "stance": stance})).await.err().map(|error| error.to_string());
            let mut response = argument;
            response["journal_warning"] = json!(journal_warning);
            (StatusCode::CREATED, Json(response)).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn gate_enterprise_rfc(
    State(state): State<AppState>,
    principal: Principal,
    Path(rfc_id): Path<String>,
) -> Response {
    if let Err(response) = require_enterprise_admin(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let record = match ledger.get(ENTERPRISE_RFCS, &rfc_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return crate::routes::parity::not_found(format!("Enterprise RFC `{rfc_id}`")),
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let mut body = record.body.clone();
    recompute_enterprise_rfc(&mut body);
    let answer = json!({"rfc_id": rfc_id, "gating_passed": body["gating_passed"], "consensus_score": body["consensus_score"], "reason": body["gating_reason"]});
    let state_name = body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or(&record.state)
        .to_owned();
    match ledger
        .put(
            ENTERPRISE_RFCS,
            &record.record_id,
            &state_name,
            body,
            Some(record.version),
        )
        .await
    {
        Ok(_) => {
            let journal_warning = ledger
                .append_event(
                    ENTERPRISE_RFCS,
                    &rfc_id,
                    "rfc_gate_evaluated",
                    answer.clone(),
                )
                .await
                .err()
                .map(|error| error.to_string());
            let mut response = answer;
            response["journal_warning"] = json!(journal_warning);
            Json(response).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct EnterpriseTreasuryResetRequest {
    dept_id: String,
    new_threshold_tpm: Option<f64>,
    top_up_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct EnterpriseTreasuryAllocateRequest {
    dept_id: String,
    tokens: u64,
}

fn default_enterprise_treasury() -> [(&'static str, &'static str, u64, f64); 5] {
    [
        (
            "dept-engineering",
            "Core Software Engineering",
            600_000,
            80_000.0,
        ),
        (
            "dept-architecture",
            "Systems Architecture",
            350_000,
            50_000.0,
        ),
        ("dept-security", "Security Assurance", 300_000, 45_000.0),
        (
            "dept-performance",
            "Performance & Benchmarks",
            250_000,
            40_000.0,
        ),
        (
            "dept-documentation",
            "Documentation & OpenAPI",
            200_000,
            30_000.0,
        ),
    ]
}

async fn ensure_enterprise_treasury(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
) -> Result<Vec<phoenix_storage_surrealdb::capability_ledger::LedgerRecord>, Response> {
    for (dept_id, department_name, allocation, threshold) in default_enterprise_treasury() {
        if ledger
            .get(ENTERPRISE_TREASURY, dept_id)
            .await
            .map_err(crate::routes::parity::map_error)?
            .is_some()
        {
            continue;
        }
        let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
        let body = json!({
            "dept_id": dept_id, "department_name": department_name,
            "allocated_tokens": allocation, "spent_tokens": 0,
            "balance_tokens": allocation, "burn_rate_tpm": 0.0,
            "burn_history": [], "roi_velocity": 1.2,
            "circuit_breaker_active": false,
            "circuit_breaker_threshold_tpm": threshold,
            "last_updated": now,
        });
        match ledger
            .put(ENTERPRISE_TREASURY, dept_id, "ready", body, Some(0))
            .await
        {
            Ok(_) => {
                let _ = ledger
                    .append_event(
                        ENTERPRISE_TREASURY,
                        dept_id,
                        "treasury_bootstrapped",
                        json!({"allocation": allocation}),
                    )
                    .await;
            }
            Err(error) if error.to_string().contains("version_conflict") => {}
            Err(error) => return Err(crate::routes::parity::map_error(error)),
        }
    }
    ledger
        .list(ENTERPRISE_TREASURY, None, 500)
        .await
        .map_err(crate::routes::parity::map_error)
}

async fn get_enterprise_treasury(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_enterprise_read(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let records = match ensure_enterprise_treasury(&ledger).await {
        Ok(records) => records,
        Err(response) => return response,
    };
    let allocations: Vec<Value> = records.iter().map(|record| record.body.clone()).collect();
    let total_allocated: u64 = allocations
        .iter()
        .filter_map(|item| item.get("allocated_tokens").and_then(Value::as_u64))
        .fold(0, u64::saturating_add);
    let total_spent: u64 = allocations
        .iter()
        .filter_map(|item| item.get("spent_tokens").and_then(Value::as_u64))
        .fold(0, u64::saturating_add);
    let total_balance: u64 = allocations
        .iter()
        .filter_map(|item| item.get("balance_tokens").and_then(Value::as_u64))
        .fold(0, u64::saturating_add);
    let burn_rate: f64 = allocations
        .iter()
        .filter_map(|item| item.get("burn_rate_tpm").and_then(Value::as_f64))
        .sum();
    let active_breakers = allocations
        .iter()
        .filter(|item| item.get("circuit_breaker_active").and_then(Value::as_bool) == Some(true))
        .count();
    let avg_roi = if allocations.is_empty() {
        0.0
    } else {
        allocations
            .iter()
            .filter_map(|item| item.get("roi_velocity").and_then(Value::as_f64))
            .sum::<f64>()
            / allocations.len() as f64
    };
    Json(json!({
        "total_allocated_tokens": total_allocated, "total_spent_tokens": total_spent,
        "total_balance_tokens": total_balance, "overall_burn_rate_tpm": (burn_rate * 10.0).round() / 10.0,
        "active_circuit_breakers_count": active_breakers,
        "average_roi_velocity": (avg_roi * 100.0).round() / 100.0,
        "departments": allocations,
        "accounting_note": "Enterprise treasury allocations are persisted in SurrealDB; Phoenix run token usage is not attributed to departments yet, so spend, burn, and ROI reflect only recorded treasury entries.",
    })).into_response()
}

/// Add budget to an existing department, or create an explicitly requested
/// department allocation. This mirrors Alpha's allocate contract while making
/// the mutation durable, owner-scoped, and concurrency guarded in SurrealDB.
async fn allocate_enterprise_treasury_tokens(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<EnterpriseTreasuryAllocateRequest>,
) -> Response {
    if let Err(response) = require_enterprise_admin(&state, &principal) {
        return response;
    }
    let dept_id = input.dept_id.trim();
    if dept_id.is_empty() || dept_id.len() > 200 || input.tokens == 0 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "dept_id must be non-empty (max 200 bytes) and tokens must be greater than zero",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    if let Err(response) = ensure_enterprise_treasury(&ledger).await {
        return response;
    }
    let existing = match ledger.get(ENTERPRISE_TREASURY, dept_id).await {
        Ok(record) => record,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let (body, expected_version) = match existing {
        Some(record) => {
            let allocated = record
                .body
                .get("allocated_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let balance = record
                .body
                .get("balance_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let Some(new_allocated) = allocated.checked_add(input.tokens) else {
                return crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "token allocation exceeds the supported integer range",
                );
            };
            let Some(new_balance) = balance.checked_add(input.tokens) else {
                return crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "department balance exceeds the supported integer range",
                );
            };
            let mut body = record.body;
            body["allocated_tokens"] = json!(new_allocated);
            body["balance_tokens"] = json!(new_balance);
            body["last_updated"] = json!(now);
            let threshold = body
                .get("circuit_breaker_threshold_tpm")
                .and_then(Value::as_f64)
                .unwrap_or(f64::INFINITY);
            let burn_rate = body
                .get("burn_rate_tpm")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if (new_balance as f64) > new_allocated as f64 * 0.05 && burn_rate < threshold {
                body["circuit_breaker_active"] = json!(false);
            }
            (body, Some(record.version))
        }
        None => (
            json!({
                "dept_id": dept_id, "department_name": dept_id,
                "allocated_tokens": input.tokens, "spent_tokens": 0,
                "balance_tokens": input.tokens, "burn_rate_tpm": 0.0,
                "burn_history": [], "roi_velocity": 1.2,
                "circuit_breaker_active": false,
                "circuit_breaker_threshold_tpm": 80_000.0,
                "last_updated": now,
            }),
            Some(0),
        ),
    };
    let state_name = if body.get("circuit_breaker_active").and_then(Value::as_bool) == Some(true) {
        "breaker_active"
    } else {
        "ready"
    };
    match ledger
        .put(
            ENTERPRISE_TREASURY,
            dept_id,
            state_name,
            body,
            expected_version,
        )
        .await
    {
        Ok(updated) => {
            let event = if expected_version == Some(0) {
                "department_allocation_created"
            } else {
                "department_budget_allocated"
            };
            let journal_warning = ledger
                .append_event(
                    ENTERPRISE_TREASURY,
                    dept_id,
                    event,
                    json!({"tokens": input.tokens}),
                )
                .await
                .is_err();
            let mut response = updated.body;
            response["journal_warning"] = json!(journal_warning);
            Json(response).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn reset_enterprise_treasury_breaker(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<EnterpriseTreasuryResetRequest>,
) -> Response {
    if let Err(response) = require_enterprise_admin(&state, &principal) {
        return response;
    }
    let dept_id = input.dept_id.trim();
    if dept_id.is_empty()
        || dept_id.len() > 200
        || input
            .new_threshold_tpm
            .is_some_and(|value| !value.is_finite() || value <= 0.0)
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "dept_id must be non-empty and threshold must be finite and positive when supplied",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    if let Err(response) = ensure_enterprise_treasury(&ledger).await {
        return response;
    }
    let record = match ledger.get(ENTERPRISE_TREASURY, dept_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return crate::api_error(
                StatusCode::NOT_FOUND,
                format!("Department `{dept_id}` not found in the treasury"),
            )
        }
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let mut body = record.body.clone();
    body["circuit_breaker_active"] = json!(false);
    if let Some(threshold) = input.new_threshold_tpm {
        body["circuit_breaker_threshold_tpm"] = json!(threshold);
    }
    let threshold = body
        .get("circuit_breaker_threshold_tpm")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let burn_rate = body
        .get("burn_rate_tpm")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    body["burn_rate_tpm"] = json!(burn_rate.min(threshold * 0.5));
    let allocated = body
        .get("allocated_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let balance = body
        .get("balance_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let top_up = input.top_up_tokens.unwrap_or_else(|| {
        if (balance as f64) < (allocated as f64 * 0.05) {
            ((allocated as f64 * 0.15) as u64).saturating_sub(balance)
        } else {
            0
        }
    });
    if top_up > 0 {
        body["allocated_tokens"] = json!(allocated.saturating_add(top_up));
        body["balance_tokens"] = json!(balance.saturating_add(top_up));
    }
    body["last_updated"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
    match ledger
        .put(
            ENTERPRISE_TREASURY,
            dept_id,
            "ready",
            body,
            Some(record.version),
        )
        .await
    {
        Ok(updated) => {
            let journal_warning = ledger.append_event(ENTERPRISE_TREASURY, dept_id, "circuit_breaker_reset", json!({"threshold_tpm": updated.body.get("circuit_breaker_threshold_tpm"), "top_up_tokens": top_up})).await.err().map(|error| error.to_string());
            let mut response = updated.body;
            response["journal_warning"] = json!(journal_warning);
            Json(response).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn enterprise_telemetry_snapshot(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
) -> Result<Value, Response> {
    let treasury = ensure_enterprise_treasury(ledger).await?;
    let rfcs = ledger
        .list(ENTERPRISE_RFCS, None, 500)
        .await
        .map_err(crate::routes::parity::map_error)?;
    let sprints = ledger
        .list("enterprise_sprint", None, 500)
        .await
        .map_err(crate::routes::parity::map_error)?;
    let runtime = ledger
        .get(ENTERPRISE_RUNTIME, "heartbeat")
        .await
        .map_err(crate::routes::parity::map_error)?;
    let departments: Vec<Value> = treasury.iter().map(|record| record.body.clone()).collect();
    let total_burn: f64 = departments
        .iter()
        .filter_map(|item| item.get("burn_rate_tpm").and_then(Value::as_f64))
        .sum();
    let active_breakers = departments
        .iter()
        .filter(|item| item.get("circuit_breaker_active").and_then(Value::as_bool) == Some(true))
        .count();
    let active_rfcs = rfcs
        .iter()
        .filter(|record| matches!(record.state.as_str(), "under_review" | "debating" | "draft"))
        .count();
    let approved_rfcs = rfcs
        .iter()
        .filter(|record| record.state == "approved")
        .count();
    let active_sprints = sprints
        .iter()
        .filter(|record| record.state == "active")
        .count();
    let tasks_completed = sprints
        .iter()
        .flat_map(|record| {
            record
                .body
                .get("tasks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .filter(|task| task.get("status").and_then(Value::as_str) == Some("completed"))
        .count();
    let cycle = runtime
        .as_ref()
        .and_then(|record| record.body.get("cycle"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let last_heartbeat = runtime
        .as_ref()
        .and_then(|record| record.body.get("last_heartbeat_timestamp"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut csuite_status = serde_json::Map::new();
    for chief in [
        enterprise::Chief::Ceo,
        enterprise::Chief::Cto,
        enterprise::Chief::Cfo,
        enterprise::Chief::Coo,
        enterprise::Chief::Clo,
    ] {
        csuite_status.insert(chief.as_str().to_ascii_lowercase(), json!("unmeasured"));
    }
    let total_allocated: u64 = departments
        .iter()
        .filter_map(|item| item.get("allocated_tokens").and_then(Value::as_u64))
        .fold(0, u64::saturating_add);
    let total_spent: u64 = departments
        .iter()
        .filter_map(|item| item.get("spent_tokens").and_then(Value::as_u64))
        .fold(0, u64::saturating_add);
    let total_balance: u64 = departments
        .iter()
        .filter_map(|item| item.get("balance_tokens").and_then(Value::as_u64))
        .fold(0, u64::saturating_add);
    let roi = if departments.is_empty() {
        0.0
    } else {
        departments
            .iter()
            .filter_map(|item| item.get("roi_velocity").and_then(Value::as_f64))
            .sum::<f64>()
            / departments.len() as f64
    };
    Ok(json!({
        "heartbeat_cycle": cycle,
        "uptime_seconds": ENTERPRISE_PROCESS_STARTED.elapsed().as_secs_f64(),
        "csuite_status": csuite_status,
        "departments_count": departments.len(),
        "active_workers_count": Value::Null,
        "active_rfcs_count": active_rfcs,
        "approved_rfcs_count": approved_rfcs,
        "active_sprints_count": active_sprints,
        "tasks_completed_count": tasks_completed,
        "treasury_overall_burn_rate_tpm": (total_burn * 10.0).round() / 10.0,
        "treasury_circuit_breakers_tripped": active_breakers,
        "system_latency_p95_ms": Value::Null,
        "security_posture_score": Value::Null,
        "holdout_pass_rate_percent": Value::Null,
        "latest_release_version": Value::Null,
        "stagnation_recovery_status": "not_measured",
        "last_heartbeat_timestamp": last_heartbeat,
        "accounting": {"allocated_tokens": total_allocated, "spent_tokens": total_spent, "balance_tokens": total_balance, "average_roi_velocity": (roi * 100.0).round() / 100.0},
        "measurement_notes": {
            "active_workers_count": "Phoenix does not yet maintain an Enterprise worker roster.",
            "performance_security_release_stagnation": "No integrated Enterprise heartbeat worker currently measures these signals.",
            "treasury": "Token usage is not attributed to departments; only explicit treasury records are included."
        }
    }))
}

async fn get_enterprise_telemetry(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_enterprise_read(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    match enterprise_telemetry_snapshot(&ledger).await {
        Ok(telemetry) => Json(telemetry).into_response(),
        Err(response) => response,
    }
}

async fn trigger_enterprise_heartbeat(
    State(state): State<AppState>,
    principal: Principal,
) -> Response {
    if let Err(response) = require_enterprise_admin(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let existing = match ledger.get(ENTERPRISE_RUNTIME, "heartbeat").await {
        Ok(value) => value,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let cycle = existing
        .as_ref()
        .and_then(|record| record.body.get("cycle"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(1);
    let now = chrono::Utc::now();
    let timestamp = now.to_rfc3339();
    let body = json!({"cycle": cycle, "last_heartbeat_timestamp": timestamp, "last_heartbeat_at": now.timestamp_millis()});
    match ledger
        .put(
            ENTERPRISE_RUNTIME,
            "heartbeat",
            "ready",
            body,
            Some(existing.as_ref().map(|record| record.version).unwrap_or(0)),
        )
        .await
    {
        Ok(_) => {
            let journal_warning = ledger
                .append_event(
                    ENTERPRISE_RUNTIME,
                    "heartbeat",
                    "heartbeat_recorded",
                    json!({"cycle": cycle, "at": timestamp}),
                )
                .await
                .err()
                .map(|error| error.to_string());
            let telemetry = match enterprise_telemetry_snapshot(&ledger).await {
                Ok(value) => value,
                Err(response) => return response,
            };
            Json(json!({"cycle": cycle, "system_latency_p95_ms": Value::Null, "telemetry": telemetry, "worker_actions": [], "journal_warning": journal_warning, "note": "heartbeat timestamp and telemetry snapshot recorded; autonomous discovery, security scans, sprint dispatch, and recovery workers are not wired to this route yet"})).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

/// The body of a DAG validation.
#[derive(Debug, Deserialize)]
pub struct DagRequest {
    /// The tasks of the plan.
    pub tasks: Vec<String>,
    /// The edges: `from` must finish before `to` may start.
    #[serde(default)]
    pub edges: Vec<enterprise::Depends>,
}

/// Whether the mission DAG has a cycle.
async fn validate_dag(Json(body): Json<DagRequest>) -> Response {
    Json(json!({
        "data": {
            "has_cycle": enterprise::dag_has_cycle(&body.tasks, &body.edges),
            "refusal": "a cycle is a deadlock; the plan would never run",
        }
    }))
    .into_response()
}

/// The verdict of one RFC, by counting.
async fn rfc_verdict(Json(rfc): Json<enterprise::Rfc>) -> Response {
    Json(json!({ "data": enterprise::rfc_decision(&rfc) })).into_response()
}

/// The body of a blackboard read.
#[derive(Debug, Deserialize)]
pub struct BlackboardRequest {
    /// The notes on the blackboard.
    pub notes: Vec<enterprise::BlackboardNote>,
    /// How many distinct authors a consensus needs.
    #[serde(default)]
    pub min_distinct_authors: usize,
}

/// Whether the blackboard carries a consensus.
async fn blackboard_consensus(Json(body): Json<BlackboardRequest>) -> Response {
    Json(json!({
        "data": {
            "consensus": enterprise::blackboard_consensus(&body.notes, body.min_distinct_authors),
        }
    }))
    .into_response()
}

/// The body of a treasury simulation.
#[derive(Debug, Deserialize)]
pub struct TreasuryRequest {
    /// The policy to simulate under. Absent means the default policy.
    #[serde(default)]
    pub policy: Option<enterprise::TreasuryPolicy>,
    /// The draws in order: `amount` at wall-clock `at` (ms since the epoch).
    #[serde(default)]
    pub draws: Vec<enterprise::TreasuryDraw>,
}

/// Play the draws through a fresh treasury and report each outcome.
///
/// This is a simulator: it answers "what would happen", it is not the accounting
/// ledger the runs write into, and the response says so.
async fn treasury_simulate(Json(body): Json<TreasuryRequest>) -> Response {
    let mut treasury = match body.policy {
        // The fields are public, so a policy without a treasury is a fresh treasury
        // under that policy, and the simulation says it simulated.
        Some(policy) => enterprise::Treasury {
            remaining: policy.capacity,
            policy,
            window: Vec::new(),
            breaker_until: None,
        },
        None => enterprise::Treasury::default(),
    };
    let outcomes: Vec<String> = body
        .draws
        .iter()
        .map(|draw| match treasury.draw(draw.amount, draw.at) {
            enterprise::DrawOutcome::Granted => "granted".into(),
            enterprise::DrawOutcome::BreakerTripped => "breaker_tripped".into(),
            enterprise::DrawOutcome::TooLarge => "too_large".into(),
            enterprise::DrawOutcome::Empty => "empty".into(),
        })
        .collect();
    Json(json!({
        "data": {
            "simulation": true,
            "outcomes": outcomes,
            "remaining": treasury.remaining,
            "breaker_until": treasury.breaker_until,
        }
    }))
    .into_response()
}

/// The body of an attestation check.
#[derive(Debug, Deserialize)]
pub struct AttestRequest {
    /// The attestation to check.
    pub attestation: enterprise::ReleaseAttestation,
    /// How many distinct signers the release needs.
    pub needed: usize,
    /// The digest the signatures must match.
    pub digest: String,
}

/// Whether a release is attested.
async fn release_attest(Json(body): Json<AttestRequest>) -> Response {
    Json(json!({
        "data": body.attestation.is_attested(body.needed, &body.digest)
    }))
    .into_response()
}

/// The body of a strategy resolution.
#[derive(Debug, Deserialize)]
pub struct StrategyRequest {
    /// The goal to turn into a plan.
    pub goal: String,
    /// How many independent parts the goal has, as the lower levels read it.
    #[serde(default)]
    pub independent_parts: usize,
    /// Whether the goal's output needs a review before it is accepted.
    #[serde(default)]
    pub review_required: bool,
}

/// Resolve a goal to an execution plan.
///
/// The strategy is the deterministic part of APEX: the same goal, the same parts and
/// the same review answer resolve to the same plan.
async fn resolve_strategy(Json(body): Json<StrategyRequest>) -> Response {
    let plan = phoenix_orchestrator::apex::resolve_strategy(
        &body.goal,
        body.independent_parts,
        body.review_required,
    );
    Json(json!({ "data": plan })).into_response()
}

/// The body of an agent spawn.
#[derive(Debug, Deserialize)]
pub struct SpawnAgentRequest {
    /// The APEX role the agent takes.
    pub role: String,
    /// A preferred name; the factory may refuse it and pick another.
    #[serde(default)]
    pub name: Option<String>,
    /// Whether the agent stops when its task is done.
    #[serde(default)]
    pub ephemeral: bool,
    /// Whether the request brings an isolated workspace. A role that requires one
    /// and does not see one here is refused, not silently given one.
    #[serde(default)]
    pub isolated_workspace: bool,
}

/// Spawn an agent through the factory.
///
/// The spawn consults the emergency stop: a stopped plane makes nothing.
async fn spawn_agent(Json(body): Json<SpawnAgentRequest>) -> Response {
    let Some(role) = phoenix_orchestrator::apex::ApexAgentRole::parse(body.role.trim()) else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "unknown APEX role; the roles are executive, planner, worker, reviewer and observer",
        );
    };
    let stopped = {
        let plane = PLANE.lock().unwrap();
        plane.status().emergency_stopped
    };
    let request = phoenix_orchestrator::apex::AgentSpawnRequest {
        role,
        ephemeral: body.ephemeral,
        isolated_workspace: body.isolated_workspace,
        name: body.name.as_deref().unwrap_or("agent").trim().to_string(),
    };
    let mut factory = FACTORY.lock().unwrap();
    let result = factory.spawn(&request, stopped);
    let refusals: Vec<String> = result
        .refusals
        .iter()
        .map(|refusal| refusal.as_str().to_string())
        .collect();
    Json(json!({ "data": {
        "accepted": result.accepted,
        "agent_id": result.agent_id,
        "refusals": refusals,
    } }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct CreateSessionRequest {
    objective: String,
    #[serde(default = "default_apex_profile")]
    profile: String,
    #[serde(default)]
    acceptance_criteria: Vec<String>,
    #[serde(default)]
    budget: Value,
    /// Per-session authority may only narrow a profile. The current Phoenix
    /// run adapter cannot enforce additional permission bits, so widening is
    /// rejected and narrowing declarations are preserved in the contract.
    #[serde(default)]
    authority: BTreeMap<String, bool>,
    #[serde(default)]
    mission_id: Option<String>,
    #[serde(default)]
    thread_id: Option<String>,
}

fn default_apex_profile() -> String {
    "autonomous".to_owned()
}

#[derive(Debug, Deserialize)]
struct ApexGoalCreateRequest {
    objective: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    parent_goal_id: String,
    #[serde(default)]
    session_id: String,
    #[serde(default)]
    mission_id: String,
    #[serde(default)]
    success_criteria: Vec<String>,
    #[serde(default)]
    constraints: Vec<String>,
    #[serde(default = "default_goal_priority")]
    priority: i64,
    #[serde(default = "default_goal_risk")]
    risk: String,
    #[serde(default)]
    budget: Value,
}

fn default_goal_priority() -> i64 {
    50
}
fn default_goal_risk() -> String {
    "R1".to_owned()
}

#[derive(Debug, Deserialize)]
struct ApexGoalListQuery {
    state: Option<String>,
    session_id: Option<String>,
    root_only: Option<bool>,
    limit: Option<usize>,
}

fn apex_goal_json(record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord) -> Value {
    record.body.clone()
}

fn apex_goal_tree(
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    records: &[phoenix_storage_surrealdb::capability_ledger::LedgerRecord],
    depth: usize,
) -> Value {
    let children: Vec<Value> = if depth >= 64 {
        Vec::new()
    } else {
        records
            .iter()
            .filter(|child| {
                child.body.get("parent_goal_id").and_then(Value::as_str)
                    == Some(record.record_id.as_str())
            })
            .map(|child| apex_goal_tree(child, records, depth + 1))
            .collect()
    };
    json!({"goal": apex_goal_json(record), "children": children})
}

async fn create_apex_goal(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<ApexGoalCreateRequest>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        Resource::Goals,
        Action::Write,
    ) {
        return response;
    }
    let objective = input.objective.trim();
    if objective.is_empty() || objective.len() > 4000 || input.description.len() > 4000 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "objective must be non-empty and objective/description are limited to 4000 bytes",
        );
    }
    if !(0..=100).contains(&input.priority) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "priority must be between 0 and 100",
        );
    }
    if input.risk.trim().is_empty() || input.risk.len() > 32 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "risk must be non-empty and at most 32 bytes",
        );
    }
    if input.success_criteria.len() > 100
        || input.constraints.len() > 100
        || input
            .success_criteria
            .iter()
            .chain(input.constraints.iter())
            .any(|item| item.trim().is_empty() || item.len() > 4000)
    {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "criteria and constraints must each have at most 100 non-empty entries of at most 4000 bytes");
    }
    if !input.budget.is_null() && !input.budget.is_object() {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "budget must be an object");
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if input.parent_goal_id.len() > 200
        || input.session_id.len() > 200
        || input.mission_id.len() > 200
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "parent_goal_id, session_id, and mission_id are limited to 200 bytes",
        );
    }
    let parent_id = input.parent_goal_id.trim();
    let mut parent = None;
    let mut visited = std::collections::BTreeSet::new();
    let mut cursor = parent_id.to_owned();
    while !cursor.is_empty() {
        if !visited.insert(cursor.clone()) || visited.len() > 64 {
            return crate::api_error(
                StatusCode::CONFLICT,
                "parent goal hierarchy is cyclic or exceeds the 64-level limit",
            );
        }
        let ancestor = match ledger.get(APEX_GOALS, &cursor).await {
            Ok(Some(record)) => record,
            Ok(None) => {
                return crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("parent goal `{cursor}` does not exist for this owner"),
                )
            }
            Err(error) => return crate::routes::parity::map_error(error),
        };
        if matches!(
            ancestor.state.as_str(),
            "completed" | "partial" | "failed" | "cancelled"
        ) {
            return crate::api_error(
                StatusCode::CONFLICT,
                "cannot create a child beneath a terminal goal",
            );
        }
        let ancestor_priority = ancestor
            .body
            .get("priority")
            .and_then(Value::as_i64)
            .unwrap_or(50);
        if input.priority > ancestor_priority {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "a child goal cannot outrank any parent goal",
            );
        }
        if parent.is_none() {
            parent = Some(ancestor.clone());
        }
        cursor = ancestor
            .body
            .get("parent_goal_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
    }
    let session_id = input.session_id.trim();
    let linked_session = if session_id.is_empty() {
        None
    } else {
        match ledger.get(APEX_SESSIONS, session_id).await {
            Ok(Some(record)) => Some(record),
            Ok(None) => {
                return crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "linked APEX session does not exist for this owner",
                )
            }
            Err(error) => return crate::routes::parity::map_error(error),
        }
    };
    let goal_owner = crate::memory_owner_for_principal(&principal);
    let goal_id = crate::routes::parity::new_id("goal");
    let now = chrono::Utc::now().timestamp();
    let mission_id = if !input.mission_id.trim().is_empty() {
        input.mission_id.trim().to_owned()
    } else {
        linked_session
            .as_ref()
            .and_then(|session| session.body.get("mission_id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    if linked_session.as_ref().is_some_and(|session| {
        !mission_id.is_empty()
            && session
                .body
                .get("mission_id")
                .and_then(Value::as_str)
                .is_some_and(|linked_mission| linked_mission != mission_id)
    }) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "mission_id does not match the linked APEX session",
        );
    }
    let goal = json!({
        "goal_id": goal_id,
        "objective": objective,
        "description": input.description,
        "parent_goal_id": parent.as_ref().map(|record| record.record_id.as_str()).unwrap_or(""),
        "state": "idle",
        "owner": goal_owner,
        "priority": input.priority,
        "risk": input.risk,
        "budget": if input.budget.is_null() { json!({}) } else { input.budget },
        "plan_version": 0,
        "replan_count": 0,
        "success_criteria": input.success_criteria,
        "constraints": input.constraints,
        "evidence": [],
        "agent_records": [],
        "artifacts": [],
        "session_id": session_id,
        "mission_id": mission_id,
        "current_strategy": "",
        "blocked_reason": "",
        "created_at": now,
        "updated_at": now,
    });
    match ledger
        .put(APEX_GOALS, &goal_id, "idle", goal.clone(), Some(0))
        .await
    {
        Ok(record) => {
            let journal_warning = ledger
                .append_event(
                    APEX_GOALS,
                    &goal_id,
                    "goal_created",
                    json!({
                        "parent_goal_id": record.body.get("parent_goal_id"),
                        "session_id": record.body.get("session_id"),
                    }),
                )
                .await
                .err()
                .map(|error| error.to_string());
            Json(json!({"goal": apex_goal_json(&record), "journal_warning": journal_warning}))
                .into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn list_apex_goals(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ApexGoalListQuery>,
) -> Response {
    if let Err(response) = require_apex_read(&state, &principal) {
        return response;
    }
    let limit = query.limit.unwrap_or(200);
    if !(1..=500).contains(&limit) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be between 1 and 500",
        );
    }
    let allowed_states = [
        "idle",
        "analyzing",
        "planning",
        "decomposing",
        "executing",
        "verifying",
        "recovering",
        "replanning",
        "blocked",
        "waiting",
        "paused",
        "completed",
        "partial",
        "failed",
        "cancelled",
    ];
    if query
        .state
        .as_deref()
        .is_some_and(|state| !allowed_states.contains(&state))
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "state is not a supported APEX goal state",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let all = match ledger.list(APEX_GOALS, query.state.as_deref(), 500).await {
        Ok(records) => records,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let saturated = all.len() == 500;
    let mut goals: Vec<_> = all
        .into_iter()
        .filter(|record| {
            query.session_id.as_deref().is_none_or(|session_id| {
                record.body.get("session_id").and_then(Value::as_str) == Some(session_id)
            }) && (query.root_only != Some(true)
                || record
                    .body
                    .get("parent_goal_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .is_empty())
        })
        .collect();
    goals.sort_by(|left, right| {
        right
            .body
            .get("priority")
            .and_then(Value::as_i64)
            .unwrap_or(50)
            .cmp(
                &left
                    .body
                    .get("priority")
                    .and_then(Value::as_i64)
                    .unwrap_or(50),
            )
            .then_with(|| right.updated_at.cmp(&left.updated_at))
    });
    let matched_count = goals.len();
    goals.truncate(limit);
    let response_reason = if saturated {
        "goal count is bounded to the newest 500 records"
    } else {
        ""
    };
    Json(json!({
        "available": true,
        "reason": response_reason,
        "count": if saturated { Value::Null } else { json!(matched_count) },
        "goals": goals.iter().map(apex_goal_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn get_apex_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    if let Err(response) = require_apex_read(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let goal = match ledger.get(APEX_GOALS, &goal_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return crate::routes::parity::not_found(format!("APEX goal `{goal_id}`")),
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let records = match ledger.list(APEX_GOALS, None, 500).await {
        Ok(records) => records,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    Json(json!({"goal": apex_goal_json(&goal), "tree": apex_goal_tree(&goal, &records, 0)}))
        .into_response()
}

#[derive(Debug, Deserialize)]
struct ApexGoalSteerRequest {
    instruction: String,
    #[serde(default = "default_goal_steer_source")]
    source: String,
}

fn default_goal_steer_source() -> String {
    "user".to_owned()
}

#[derive(Debug, Deserialize)]
struct ApexGoalEvidenceRequest {
    criterion: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    holds: Option<bool>,
    #[serde(default)]
    evidence_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApexGoalEventsQuery {
    #[serde(default)]
    after_seq: u64,
    limit: Option<usize>,
}

async fn load_apex_goal(
    state: &AppState,
    principal: &Principal,
    goal_id: &str,
) -> Result<
    (
        std::sync::Arc<dyn CapabilityLedger>,
        phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    ),
    Response,
> {
    require_apex_read(state, principal)?;
    let ledger = crate::routes::parity::ledger_for(state, principal)?;
    let record = ledger
        .get(APEX_GOALS, goal_id)
        .await
        .map_err(crate::routes::parity::map_error)?
        .ok_or_else(|| crate::routes::parity::not_found(format!("APEX goal `{goal_id}`")))?;
    Ok((ledger, record))
}

fn goal_latest_evidence(goal: &Value) -> BTreeMap<String, Value> {
    let mut latest = BTreeMap::new();
    if let Some(evidence) = goal.get("evidence").and_then(Value::as_array) {
        for item in evidence {
            if let Some(criterion) = item.get("criterion").and_then(Value::as_str) {
                latest.insert(criterion.to_owned(), item.clone());
            }
        }
    }
    latest
}

fn goal_criteria(goal: &Value) -> Vec<String> {
    goal.get("success_criteria")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn goal_terminal(state: &str) -> bool {
    matches!(state, "completed" | "partial" | "failed" | "cancelled")
}

async fn write_apex_goal(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    state: &str,
    body: Value,
    event_kind: &str,
    event_body: Value,
) -> Result<
    (
        phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
        Option<String>,
    ),
    Response,
> {
    let updated = ledger
        .put(
            APEX_GOALS,
            &record.record_id,
            state,
            body,
            Some(record.version),
        )
        .await
        .map_err(crate::routes::parity::map_error)?;
    // The capability ledger currently exposes record writes and journal appends
    // as separate operations. Surface a journal failure instead of implying the
    // lifecycle audit entry was committed atomically with the goal update.
    let journal_warning = ledger
        .append_event(APEX_GOALS, &record.record_id, event_kind, event_body)
        .await
        .err()
        .map(|error| error.to_string());
    Ok((updated, journal_warning))
}

async fn steer_apex_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
    Json(input): Json<ApexGoalSteerRequest>,
) -> Response {
    if let Err(response) = require_apex_goal_write(&state, &principal) {
        return response;
    }
    let instruction = input.instruction.trim();
    if instruction.is_empty() || instruction.len() > 4000 || input.source.len() > 128 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "instruction must be non-empty and at most 4000 bytes; source is limited to 128 bytes",
        );
    }
    let (ledger, record) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let goal_state = record.state.as_str();
    if goal_terminal(goal_state) {
        return crate::api_error(StatusCode::CONFLICT, "goal is terminal");
    }
    let mut body = record.body.clone();
    let Some(constraints) = body.get_mut("constraints").and_then(Value::as_array_mut) else {
        return crate::api_error(
            StatusCode::CONFLICT,
            "goal constraints are unavailable or malformed",
        );
    };
    if constraints.len() >= 100 {
        return crate::api_error(
            StatusCode::CONFLICT,
            "goal already has the maximum of 100 constraints",
        );
    }
    constraints.push(json!(instruction));
    body["updated_at"] = json!(chrono::Utc::now().timestamp());
    match write_apex_goal(
        &ledger,
        &record,
        goal_state,
        body,
        "goal_constraint_recorded",
        json!({"instruction": instruction, "source": input.source}),
    )
    .await
    {
        Ok((updated, journal_warning)) => {
            Json(json!({"goal": apex_goal_json(&updated), "journal_warning": journal_warning}))
                .into_response()
        }
        Err(response) => response,
    }
}

async fn replan_apex_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    if let Err(response) = require_apex_goal_write(&state, &principal) {
        return response;
    }
    let (ledger, record) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let target = "replanning";
    if record.state == target {
        return Json(json!({"goal": apex_goal_json(&record)})).into_response();
    }
    let allowed = match record.state.as_str() {
        "planning" | "decomposing" | "executing" | "verifying" | "recovering" | "replanning"
        | "blocked" | "waiting" | "paused" => true,
        _ => false,
    };
    if !allowed {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!("goal cannot move from `{}` to `{target}`", record.state),
        );
    }
    let previous = record.state.clone();
    let mut body = record.body.clone();
    body["state"] = json!(target);
    body["plan_version"] = json!(body
        .get("plan_version")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(1));
    body["replan_count"] = json!(body
        .get("replan_count")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(1));
    body["updated_at"] = json!(chrono::Utc::now().timestamp());
    match write_apex_goal(
        &ledger,
        &record,
        target,
        body,
        "goal_transitioned",
        json!({"from": previous, "to": target, "reason": "operator replan"}),
    )
    .await
    {
        Ok((updated, journal_warning)) => {
            Json(json!({"goal": apex_goal_json(&updated), "journal_warning": journal_warning}))
                .into_response()
        }
        Err(response) => response,
    }
}

async fn verify_apex_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    if let Err(response) = require_apex_goal_write(&state, &principal) {
        return response;
    }
    let (ledger, record) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if goal_terminal(&record.state) {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!(
                "goal is terminal (`{}`); it cannot be verified",
                record.state
            ),
        );
    }
    let criteria = goal_criteria(&record.body);
    if criteria.is_empty() {
        return crate::api_error(StatusCode::CONFLICT, "goal has no success criteria, so there is nothing to prove; record partial or failed instead");
    }
    let latest = goal_latest_evidence(&record.body);
    let unmeasured: Vec<_> = criteria
        .iter()
        .filter(|criterion| {
            !latest
                .get(*criterion)
                .and_then(|item| item.get("holds"))
                .is_some_and(|value| value.is_boolean())
        })
        .cloned()
        .collect();
    let failed: Vec<_> = criteria
        .iter()
        .filter(|criterion| {
            latest
                .get(*criterion)
                .and_then(|item| item.get("holds"))
                .and_then(Value::as_bool)
                == Some(false)
        })
        .cloned()
        .collect();
    if !failed.is_empty() {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!(
                "goal cannot be completed; failed criteria: {}",
                failed.join(", ")
            ),
        );
    }
    let target = if unmeasured.is_empty() {
        "completed"
    } else {
        "verifying"
    };
    if record.state == target {
        return Json(json!({"goal": apex_goal_json(&record)})).into_response();
    }
    let allowed = match record.state.as_str() {
        "executing" | "recovering" => target == "verifying",
        "verifying" => matches!(target, "verifying" | "completed"),
        _ => false,
    };
    if !allowed {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!("goal cannot move from `{}` to `{target}`", record.state),
        );
    }
    let previous = record.state.clone();
    let mut body = record.body.clone();
    body["state"] = json!(target);
    body["updated_at"] = json!(chrono::Utc::now().timestamp());
    let kind = if target == "completed" {
        "goal_verified"
    } else {
        "goal_transitioned"
    };
    match write_apex_goal(&ledger, &record, target, body, kind, json!({"from": previous, "to": target, "reason": if target == "completed" { "all criteria measured" } else { "criteria unmeasured" }, "unmeasured": unmeasured})).await {
        Ok((updated, journal_warning)) => Json(json!({"goal": apex_goal_json(&updated), "journal_warning": journal_warning})).into_response(), Err(response) => response,
    }
}

async fn list_apex_goal_tasks(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    let (ledger, _goal) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let records = match ledger.list(APEX_GOALS, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let tasks: Vec<Value> = records
        .iter()
        .filter(|item| {
            item.body.get("parent_goal_id").and_then(Value::as_str) == Some(goal_id.as_str())
        })
        .map(apex_goal_json)
        .collect();
    Json(json!({"goal_id": goal_id, "count": tasks.len(), "tasks": tasks})).into_response()
}

async fn list_apex_goal_agents(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    let (_ledger, goal) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let agents = goal
        .body
        .get("agent_records")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Json(json!({"goal_id": goal_id, "count": agents.len(), "agents": agents, "note": "agent lifecycle is owned by Phoenix subagent services; this is the list of agent asks recorded against this goal"})).into_response()
}

async fn get_apex_goal_workflow(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    let (_ledger, goal) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    Json(json!({"goal_id": goal_id, "strategy": goal.body.get("current_strategy").and_then(Value::as_str).unwrap_or(""), "plan_version": goal.body.get("plan_version").and_then(Value::as_u64).unwrap_or(0), "replan_count": goal.body.get("replan_count").and_then(Value::as_u64).unwrap_or(0), "available": false, "reason": "workflow graphs are owned by Phoenix workflow services; this goal records strategy metadata, not a duplicate workflow graph"})).into_response()
}

async fn list_apex_goal_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
    Query(query): Query<ApexGoalEventsQuery>,
) -> Response {
    let (ledger, _goal) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let limit = query.limit.unwrap_or(200);
    if !(1..=500).contains(&limit) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be between 1 and 500",
        );
    }
    let events = match ledger
        .events(APEX_GOALS, &goal_id, query.after_seq, limit)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    Json(json!({"goal_id": goal_id, "count": events.len(), "events": events})).into_response()
}

async fn list_apex_goal_decisions(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    let (ledger, goal) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let session_id = goal
        .body
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if session_id.is_empty() {
        return Json(json!({"goal_id": goal_id, "available": true, "decisions": [], "note": "goal is not linked to an APEX session, so it has no cycle decisions"})).into_response();
    }
    let session = match ledger.get(APEX_SESSIONS, session_id).await { Ok(Some(row)) => row, Ok(None) => return Json(json!({"goal_id": goal_id, "session_id": session_id, "available": false, "count": Value::Null, "decisions": [], "reason": "the linked APEX session is unavailable"})).into_response(), Err(error) => return crate::routes::parity::map_error(error) };
    if session.owner_id != goal.owner_id {
        return crate::api_error(
            StatusCode::CONFLICT,
            "goal session link violates the owner boundary",
        );
    }
    let events = match ledger.events(APEX_SESSIONS, session_id, 0, 500).await {
        Ok(rows) => rows,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let decisions: Vec<_> = events
        .into_iter()
        .filter(|event| event.kind.starts_with("cycle."))
        .collect();
    Json(json!({"goal_id": goal_id, "session_id": session_id, "count": decisions.len(), "decisions": decisions})).into_response()
}

async fn list_apex_goal_evidence(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    let (_ledger, goal) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let latest = goal_latest_evidence(&goal.body);
    let criteria = goal_criteria(&goal.body);
    let without: Vec<_> = criteria
        .iter()
        .filter(|criterion| {
            !latest
                .get(*criterion)
                .and_then(|item| item.get("holds"))
                .is_some_and(Value::is_boolean)
        })
        .cloned()
        .collect();
    let failed: Vec<_> = criteria
        .iter()
        .filter(|criterion| {
            latest
                .get(*criterion)
                .and_then(|item| item.get("holds"))
                .and_then(Value::as_bool)
                == Some(false)
        })
        .cloned()
        .collect();
    let evidence = goal
        .body
        .get("evidence")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Json(json!({"goal_id": goal_id, "count": evidence.len(), "criteria": criteria, "criteria_without_evidence": without, "criteria_failed": failed, "evidence": evidence})).into_response()
}

async fn record_apex_goal_evidence(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
    Json(input): Json<ApexGoalEvidenceRequest>,
) -> Response {
    if let Err(response) = require_apex_goal_write(&state, &principal) {
        return response;
    }
    let criterion = input.criterion.trim();
    if criterion.is_empty()
        || criterion.len() > 4000
        || input.source.len() > 512
        || input.detail.len() > 8000
        || input
            .evidence_id
            .as_ref()
            .is_some_and(|id| id.trim().is_empty() || id.len() > 200)
    {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "criterion must be non-empty (max 4000 bytes); source, detail, and evidence_id exceed allowed limits");
    }
    let (ledger, record) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    if goal_terminal(&record.state) {
        return crate::api_error(
            StatusCode::CONFLICT,
            "cannot add evidence to a terminal goal",
        );
    }
    if !goal_criteria(&record.body)
        .iter()
        .any(|item| item == criterion)
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "criterion must match one of the goal's declared success criteria",
        );
    }
    let mut body = record.body.clone();
    let evidence = body.get_mut("evidence").and_then(Value::as_array_mut);
    if evidence.is_none() {
        body["evidence"] = json!([]);
    }
    let evidence = body["evidence"]
        .as_array_mut()
        .expect("evidence array was initialized");
    let evidence_id = input
        .evidence_id
        .unwrap_or_else(|| crate::routes::parity::new_id("evidence"));
    if let Some(existing) = evidence
        .iter()
        .find(|item| item.get("evidence_id").and_then(Value::as_str) == Some(evidence_id.as_str()))
    {
        let same_measurement = existing.get("criterion").and_then(Value::as_str) == Some(criterion)
            && existing
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or_default()
                == input.source.as_str()
            && existing
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or_default()
                == input.detail.as_str()
            && existing.get("holds").and_then(Value::as_bool) == input.holds;
        if same_measurement {
            return Json(json!({"goal": apex_goal_json(&record), "idempotent": true}))
                .into_response();
        }
        return crate::api_error(
            StatusCode::CONFLICT,
            "evidence_id already exists with different measurement data",
        );
    }
    if evidence.len() >= 500 {
        return crate::api_error(
            StatusCode::CONFLICT,
            "goal evidence limit of 500 has been reached",
        );
    }
    let measured_at = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let item = json!({"evidence_id": evidence_id, "criterion": criterion, "source": input.source, "detail": input.detail, "holds": input.holds, "evaluated": input.holds.is_some(), "recorded_at": measured_at});
    evidence.push(item.clone());
    body["updated_at"] = json!(chrono::Utc::now().timestamp());
    match write_apex_goal(&ledger, &record, &record.state, body, "goal_evidence_recorded", json!({"evidence_id": item["evidence_id"], "criterion": criterion, "evaluated": input.holds.is_some(), "holds": input.holds, "source": item["source"]})).await {
        Ok((updated, journal_warning)) => Json(json!({"goal": apex_goal_json(&updated), "idempotent": false, "journal_warning": journal_warning})).into_response(), Err(response) => response,
    }
}

async fn list_apex_goal_failures(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    let (_ledger, goal) = match load_apex_goal(&state, &principal, &goal_id).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let latest = goal_latest_evidence(&goal.body);
    let mut failures = Vec::new();
    for criterion in goal_criteria(&goal.body) {
        if let Some(item) = latest
            .get(&criterion)
            .filter(|item| item.get("holds").and_then(Value::as_bool) == Some(false))
        {
            failures.push(json!({"kind": "criterion_failed", "criterion": criterion, "source": item.get("source"), "detail": item.get("detail"), "recorded_at": item.get("recorded_at")}));
        }
    }
    if let Some(reason) = goal
        .body
        .get("blocked_reason")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        failures.push(json!({"kind": "blocked", "reason": reason}));
    }
    if goal.state == "failed" {
        failures.push(json!({"kind": "goal_state", "state": "failed"}));
    }
    Json(json!({"goal_id": goal_id, "count": failures.len(), "failures": failures})).into_response()
}

fn require_apex_read(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Goals, Action::Read)
}

fn require_apex_goal_write(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Goals, Action::Write)
}

fn require_apex_admin(state: &AppState, principal: &Principal) -> Result<(), Response> {
    if !state.auth.is_enabled() && !principal.is_authenticated() {
        return Ok(());
    }
    let permission = phoenix_security::identity::Permission::new(Resource::Goals, Action::Admin);
    if principal.has_role(Role::Admin) || state.auth.allows(principal, permission) {
        Ok(())
    } else {
        Err(crate::api_error(
            StatusCode::FORBIDDEN,
            "APEX session creation requires an administrator",
        ))
    }
}

fn apex_session_json(record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord) -> Value {
    record.body.clone()
}

/// Create a durable APEX mission record. Creating it does not execute or
/// dispatch work; the response says so explicitly until a Phoenix run adapter
/// owns this lifecycle.
async fn create_session(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateSessionRequest>,
) -> Response {
    if let Err(response) = require_apex_admin(&state, &principal) {
        return response;
    }
    let objective = body.objective.trim();
    if objective.is_empty() || objective.len() > 16_000 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "objective must be non-empty and at most 16000 bytes",
        );
    }
    if !matches!(
        body.profile.as_str(),
        "off" | "assist" | "autonomous" | "apex_max"
    ) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "profile must be off, assist, autonomous, or apex_max",
        );
    }
    if body.authority.values().any(|enabled| *enabled) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "per-session authority cannot widen the selected profile",
        );
    }
    if body.authority.len() > 64
        || body
            .authority
            .keys()
            .any(|key| key.trim().is_empty() || key.len() > 128)
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "authority may contain at most 64 named narrowing declarations",
        );
    }
    if body.mission_id.as_deref().is_some_and(|id| id.len() > 200)
        || body.thread_id.as_deref().is_some_and(|id| id.len() > 512)
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "mission_id must be at most 200 bytes and thread_id at most 512 bytes",
        );
    }
    if body.acceptance_criteria.len() > 100
        || body
            .acceptance_criteria
            .iter()
            .any(|item| item.trim().is_empty() || item.len() > 4000)
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "acceptance_criteria must contain at most 100 non-empty entries of at most 4000 bytes",
        );
    }
    let criteria: std::collections::BTreeSet<String> = body
        .acceptance_criteria
        .iter()
        .map(|item| item.trim().to_owned())
        .collect();
    if criteria.len() != body.acceptance_criteria.len() {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "acceptance_criteria must not contain duplicates",
        );
    }
    if !body.budget.is_null() && !body.budget.is_object() {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "budget must be an object");
    }
    let budget = body.budget.as_object().cloned().unwrap_or_default();
    let allowed_budget = [
        "max_active_agents",
        "max_parallel_tasks",
        "max_delegation_depth",
        "max_replans",
        "max_retries_per_failure_class",
        "max_runtime_minutes",
        "max_tool_calls",
        "max_total_tokens",
    ];
    if let Some(key) = budget
        .keys()
        .find(|key| !allowed_budget.contains(&key.as_str()))
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown APEX budget field `{key}`"),
        );
    }
    for (key, value) in &budget {
        if !value.is_null() && value.as_u64().is_none() {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("budget `{key}` must be a non-negative integer or null"),
            );
        }
    }

    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let session_id = crate::routes::parity::new_id("apex");
    let now = chrono::Utc::now().timestamp();
    let owner = crate::memory_owner_for_principal(&principal);
    let requested_scope_key = body
        .thread_id
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&owner)
        .to_owned();
    // Alpha's APEX scope key is an arbitrary owner/scope string. Phoenix thread
    // records require a UUID-backed ThreadId, so retain the original scope key
    // separately and bind this session to a Phoenix thread identifier.
    let thread_id = requested_scope_key
        .parse::<ThreadId>()
        .map(|thread| thread.to_string())
        .unwrap_or_else(|_| ThreadId::new().to_string());
    let mission_id = body
        .mission_id
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| session_id.clone());
    let contract_snapshot = json!({
        "profile": body.profile.clone(),
        "budget": budget.clone(),
        "authority": body.authority.clone(),
        "note": "Phoenix records the requested profile and limits; this route does not grant new runtime authority.",
    });
    let contract_digest = {
        use sha2::Digest;
        let bytes = serde_json::to_vec(&contract_snapshot).unwrap_or_default();
        hex::encode(sha2::Sha256::digest(bytes))
    };
    let session = json!({
        "session_id": session_id.clone(),
        "owner": owner,
        "objective": objective,
        "state": "idle",
        "profile": body.profile.clone(),
        "contract_digest": contract_digest,
        "contract_snapshot": contract_snapshot,
        "dispatch_state": "idle",
        "run_id": "",
        "run_status": Value::Null,
        "mission_id": mission_id,
        "thread_id": thread_id,
        "scope_key": requested_scope_key,
        "blocked_reason": "",
        "cycle_count": 0,
        "usage": {"tool_calls": 0, "llm_calls": 0, "input_tokens": 0,
                  "output_tokens": 0, "total_tokens": 0, "replans": 0},
        "acceptance_criteria": body.acceptance_criteria,
        "acceptance": Value::Null,
        "created_at": now,
        "updated_at": now,
    });
    match ledger
        .put(APEX_SESSIONS, &session_id, "idle", session.clone(), Some(0))
        .await
    {
        Ok(record) => {
            let event_warning = ledger
                .append_event(
                    APEX_SESSIONS,
                    &session_id,
                    "session_created",
                    json!({
                        "profile": body.profile,
                        "mission_id": record.body.get("mission_id"),
                        "thread_id": record.body.get("thread_id"),
                    }),
                )
                .await
                .err()
                .map(|error| error.to_string());
            Json(json!({
                "session": apex_session_json(&record),
                "contract": record.body.get("contract_snapshot"),
                "note": "session created; Phoenix persists the mission but this endpoint does not dispatch agent work",
                "journal_warning": event_warning,
            })).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct SessionListQuery {
    state: Option<String>,
    limit: Option<usize>,
}

async fn list_sessions(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<SessionListQuery>,
) -> Response {
    if let Err(response) = require_apex_read(&state, &principal) {
        return response;
    }
    let limit = query.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be between 1 and 200",
        );
    }
    if query.state.as_deref().is_some_and(|value| {
        !matches!(
            value,
            "idle" | "active" | "paused" | "blocked" | "completed" | "failed" | "cancelled"
        )
    }) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "state must be idle, active, paused, blocked, completed, failed, or cancelled",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let records = match ledger.list(APEX_SESSIONS, None, 500).await {
        Ok(records) => records,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let saturated = records.len() == 500;
    let mut reconciled = Vec::with_capacity(records.len());
    for record in records {
        match reconcile_apex_run(&state, &ledger, record).await {
            Ok(record) => reconciled.push(record),
            Err(response) => return response,
        }
    }
    let mut reconciled: Vec<_> = reconciled
        .into_iter()
        .filter(|record| {
            query
                .state
                .as_deref()
                .is_none_or(|state| record.state == state)
        })
        .collect();
    let total = reconciled.len();
    reconciled.truncate(limit);
    let sessions: Vec<Value> = reconciled.iter().map(apex_session_json).collect();
    let count = if saturated { Value::Null } else { json!(total) };
    Json(json!({
        "available": true,
        "reason": if saturated { "sessions are scoped to the authenticated owner; counts are bounded to the newest 500 records" } else { "sessions are scoped to the authenticated owner; cross-owner listing is not available in this ledger adapter" },
        "count": count,
        "sessions": sessions,
    })).into_response()
}

async fn get_session(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
) -> Response {
    if let Err(response) = require_apex_read(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(APEX_SESSIONS, &session_id).await {
        Ok(Some(record)) => match reconcile_apex_run(&state, &ledger, record).await {
            Ok(record) => Json(json!({"session": apex_session_json(&record)})).into_response(),
            Err(response) => response,
        },
        Ok(None) => crate::routes::parity::not_found(format!("APEX session `{session_id}`")),
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn reconcile_apex_run(
    state: &AppState,
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    record: phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
) -> Result<phoenix_storage_surrealdb::capability_ledger::LedgerRecord, Response> {
    let dispatch_state = record.body.get("dispatch_state").and_then(Value::as_str);
    if !matches!(
        dispatch_state,
        Some("running" | "starting" | "awaiting_approval")
    ) {
        return Ok(record);
    }
    let Some(repository) = state.run_repository.as_ref() else {
        return Ok(record);
    };
    let Some(raw_run_id) = record.body.get("run_id").and_then(Value::as_str) else {
        if dispatch_state == Some("starting")
            && starting_dispatch_is_stale(&record, chrono::Utc::now().timestamp())
        {
            return fence_unknown_apex_dispatch(ledger, record).await;
        }
        return Ok(record);
    };
    let Ok(run_id) = raw_run_id.parse::<RunId>() else {
        if dispatch_state == Some("starting")
            && starting_dispatch_is_stale(&record, chrono::Utc::now().timestamp())
        {
            return fence_unknown_apex_dispatch(ledger, record).await;
        }
        return Ok(record);
    };
    let runs = repository.scoped_to(&record.owner_id);
    let run = match runs.get_run(run_id).await {
        Ok(run) => run,
        Err(error) => return Err(crate::routes::parity::map_error(error)),
    };
    let Some(run) = run else {
        if dispatch_state == Some("starting")
            && starting_dispatch_is_stale(&record, chrono::Utc::now().timestamp())
        {
            return fence_unknown_apex_dispatch(ledger, record).await;
        }
        return Ok(record);
    };
    if record.body.get("thread_id").and_then(Value::as_str) != Some(run.thread_id.as_str()) {
        return Ok(record);
    }
    if run.state == "awaiting_approval" {
        let approvals = state.approval_repository.scoped_to(&record.owner_id);
        let pending = approvals
            .list_pending_approvals(500)
            .await
            .map_err(crate::routes::parity::map_error)?;
        let linked: Vec<_> = pending
            .into_iter()
            .filter(|approval| {
                approval.run_id == run_id.to_string()
                    && approval.thread_id.as_deref() == Some(run.thread_id.as_str())
            })
            .collect();
        if linked.is_empty() {
            // The run state and approval row are written in separate durable
            // operations; leave the session as-is until the exact approval is visible.
            return Ok(record);
        }
        for approval in &linked {
            if ledger
                .get(APEX_APPROVALS, &approval.id)
                .await
                .map_err(crate::routes::parity::map_error)?
                .is_none()
            {
                let requested_at = approval
                    .created_at
                    .as_deref()
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                    .map(|value| value.timestamp());
                let body = json!({
                    "approval_id": approval.id,
                    "session_id": record.record_id,
                    "status": "pending",
                    "note": approval.reason.clone().unwrap_or_else(|| format!("Approval required for tool `{}`", approval.tool)),
                    "requester": "agent_runtime",
                    "operator": "",
                    "action": {"tool": approval.tool, "call_id": approval.call_id, "argument_digest": approval.argument_digest, "risk": approval.risk},
                    "requested_at": requested_at,
                    "decided_at": Value::Null,
                });
                match ledger
                    .put(APEX_APPROVALS, &approval.id, "pending", body, Some(0))
                    .await
                {
                    Ok(_) => {
                        let _ = ledger
                            .append_event(
                                APEX_APPROVALS,
                                &approval.id,
                                "apex_approval_opened",
                                json!({
                                    "session_id": record.record_id, "run_id": run_id,
                                }),
                            )
                            .await;
                    }
                    Err(error) if error.to_string().contains("version_conflict") => {}
                    Err(error) => return Err(crate::routes::parity::map_error(error)),
                }
            }
        }
        if record.state == "blocked" && dispatch_state == Some("awaiting_approval") {
            return Ok(record);
        }
        let mut body = record.body.clone();
        body["dispatch_state"] = json!("awaiting_approval");
        body["run_status"] = json!("awaiting_approval");
        body["blocked_reason"] = json!(linked
            .iter()
            .filter_map(|approval| approval.reason.as_deref())
            .collect::<Vec<_>>()
            .join("; "));
        body["updated_at"] = json!(chrono::Utc::now().timestamp());
        return match ledger
            .put(
                APEX_SESSIONS,
                &record.record_id,
                "blocked",
                body,
                Some(record.version),
            )
            .await
        {
            Ok(updated) => {
                let _ = ledger.append_event(APEX_SESSIONS, &record.record_id, "run_awaiting_operator_approval", json!({"run_id": run_id, "approval_ids": linked.iter().map(|approval| &approval.id).collect::<Vec<_>>()})).await;
                Ok(updated)
            }
            Err(error) if error.to_string().contains("version_conflict") => ledger
                .get(APEX_SESSIONS, &record.record_id)
                .await
                .map_err(crate::routes::parity::map_error)?
                .ok_or_else(|| {
                    crate::routes::parity::not_found(format!("APEX session `{}`", record.record_id))
                }),
            Err(error) => Err(crate::routes::parity::map_error(error)),
        };
    }
    let active_scope = if record.state == "paused" {
        "paused"
    } else {
        "active"
    };
    let (next_dispatch, next_scope) = match run.state.as_str() {
        "ready" if record.state == "blocked" => return Ok(record),
        "created" | "planning" | "ready" | "running" | "awaiting_approval"
        | "waiting_dependency" | "waiting_tool" | "verifying" | "retrying" | "paused" => {
            ("running", active_scope)
        }
        "completed" | "success" => ("awaiting_verification", active_scope),
        "failed" | "cancelled" | "rejected" | "failed_permanently" => ("failed", active_scope),
        _ => return Ok(record),
    };
    let mut body = record.body.clone();
    body["dispatch_state"] = json!(next_dispatch);
    body["run_status"] = json!(run.state);
    body["updated_at"] = json!(chrono::Utc::now().timestamp());
    if next_dispatch == "failed" {
        body["blocked_reason"] = json!(run
            .error
            .clone()
            .unwrap_or_else(|| "linked Phoenix run failed".to_owned()));
    }
    match ledger
        .put(
            APEX_SESSIONS,
            &record.record_id,
            next_scope,
            body,
            Some(record.version),
        )
        .await
    {
        Ok(updated) => {
            let _ = ledger
                .append_event(
                    APEX_SESSIONS,
                    &record.record_id,
                    "run_status_reconciled",
                    json!({
                        "run_id": run_id,
                        "run_status": run.state,
                        "dispatch_state": next_dispatch,
                    }),
                )
                .await;
            Ok(updated)
        }
        Err(error) if error.to_string().contains("version_conflict") => ledger
            .get(APEX_SESSIONS, &record.record_id)
            .await
            .map_err(crate::routes::parity::map_error)?
            .ok_or_else(|| {
                crate::routes::parity::not_found(format!("APEX session `{}`", record.record_id))
            }),
        Err(error) => Err(crate::routes::parity::map_error(error)),
    }
}

fn starting_dispatch_is_stale(
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    now: i64,
) -> bool {
    let Some(updated_at) = record.body.get("updated_at").and_then(Value::as_i64) else {
        return false;
    };
    now.saturating_sub(updated_at) >= APEX_STARTING_DISPATCH_STALE_SECONDS
}

async fn fence_unknown_apex_dispatch(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    record: phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
) -> Result<phoenix_storage_surrealdb::capability_ledger::LedgerRecord, Response> {
    let mut body = record.body.clone();
    // Keep the session active so the existing explicit operator replan path
    // remains available; the dispatch projection is failed and fenced.
    body["dispatch_state"] = json!("failed");
    body["run_status"] = json!("unknown");
    body["blocked_reason"] = json!(
        "dispatch admission remained in starting without a durable run; outcome is unknown, so Phoenix fenced automatic retry to prevent duplicate work"
    );
    body["dispatch_recovery"] = json!({
        "outcome": "unknown",
        "recovery_required": true,
        "automatic_retry": false,
        "detected_at": chrono::Utc::now().timestamp(),
    });
    body["updated_at"] = json!(chrono::Utc::now().timestamp());
    match ledger
        .put_and_append_event(
            APEX_SESSIONS,
            &record.record_id,
            &record.state,
            body,
            Some(record.version),
            "dispatch_admission_outcome_unknown",
            json!({
                "run_id": record.body.get("run_id"),
                "automatic_retry": false,
                "detected_at": chrono::Utc::now().timestamp(),
            }),
        )
        .await
    {
        Ok((updated, _event)) => Ok(updated),
        Err(error) if error.to_string().contains("version_conflict") => ledger
            .get(APEX_SESSIONS, &record.record_id)
            .await
            .map_err(crate::routes::parity::map_error)?
            .ok_or_else(|| {
                crate::routes::parity::not_found(format!("APEX session `{}`", record.record_id))
            }),
        Err(error) => Err(crate::routes::parity::map_error(error)),
    }
}

/// Admit an APEX objective as one durable Phoenix agent run. The session is
/// claimed with optimistic concurrency before the runner starts, making a
/// retried HTTP request observe the same run instead of duplicating side effects.
async fn dispatch_session(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
) -> Response {
    if let Err(response) = require_apex_admin(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match ledger.get(APEX_SESSIONS, &session_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return crate::routes::parity::not_found(format!("APEX session `{session_id}`"))
        }
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let record = match reconcile_apex_run(&state, &ledger, record).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    // Runtime policy enforcement: the operator's policy engine is consulted
    // before the run is admitted. A deny refuses the dispatch; an approval
    // verdict proceeds but is carried on the claimed session body and the
    // response, because APEX's own approval gate is the operator flow for
    // this dispatch. The owner is computed here so every later admission step
    // shares one scope.
    let owner = crate::memory_owner_for_principal(&principal);
    let policy_verdict = {
        let actor = record
            .body
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("off");
        let verdict = match crate::routes::policy::admission_verdict(
            &state,
            &owner,
            "apex.session.dispatch",
            actor,
            &session_id,
        )
        .await
        {
            Ok(verdict) => verdict,
            Err(error) => {
                return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error).into_response();
            }
        };
        let word = verdict
            .get("verdict")
            .and_then(Value::as_str)
            .unwrap_or("approval")
            .to_string();
        if word == "deny" {
            let reason = verdict
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("operator policy");
            return crate::api_error(
                StatusCode::FORBIDDEN,
                format!("the operator policy engine denied this dispatch: {reason}"),
            )
            .into_response();
        }
        Some(word)
    };
    // Fleet admission: the durable mode must be enabled and the emergency
    // stop clear before a dispatch is admitted. This is the check the status
    // surface's admits_work reports, now enforced at the dispatch site.
    {
        let mode_enabled = ledger
            .get(APEX_MODES, &apex_mode_record_id(&owner))
            .await
            .ok()
            .flatten()
            .and_then(|record| record.body.get("enabled").and_then(Value::as_bool))
            .unwrap_or(false);
        let emergency_stopped = PLANE.lock().unwrap().status().emergency_stopped;
        if !mode_enabled || emergency_stopped {
            return crate::api_error(
                StatusCode::FORBIDDEN,
                format!(
                    "the APEX fleet is not admitting work: mode {}, emergency stop {}",
                    if mode_enabled { "enabled" } else { "disabled" },
                    if emergency_stopped {
                        "engaged"
                    } else {
                        "clear"
                    }
                ),
            )
            .into_response();
        }
    }
    let dispatch_state = record
        .body
        .get("dispatch_state")
        .and_then(Value::as_str)
        .unwrap_or("idle");
    if let Some(raw_run_id) = record
        .body
        .get("run_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        if matches!(
            dispatch_state,
            "running" | "awaiting_verification" | "awaiting_approval" | "completed"
        ) {
            return Json(json!({
                "sessions": 1, "dispatched": 0,
                "running": if dispatch_state == "running" { 1 } else { 0 },
                "awaiting_verification": if dispatch_state == "awaiting_verification" { 1 } else { 0 },
                "awaiting_approval": if dispatch_state == "awaiting_approval" { 1 } else { 0 },
                "failed": 0, "budget_exhausted": 0,
                "errors": [], "run_id": raw_run_id,
                "session": apex_session_json(&record),
            })).into_response();
        }
        if dispatch_state == "starting" {
            return Json(json!({
                "sessions": 1, "dispatched": 0, "running": 0,
                "awaiting_verification": 0, "failed": 0, "budget_exhausted": 0,
                "errors": [{"session_id": session_id, "error": "dispatch admission is still being reconciled; no duplicate run was started"}],
                "run_id": raw_run_id, "session": apex_session_json(&record),
            })).into_response();
        }
        return Json(json!({
            "sessions": 1, "dispatched": 0, "running": 0,
            "awaiting_verification": 0, "failed": 1, "budget_exhausted": 0,
            "errors": [{"session_id": session_id, "error": "this session already has a failed dispatch; inspect it and use an explicit recovery path"}],
            "run_id": raw_run_id, "session": apex_session_json(&record),
        })).into_response();
    }
    if !matches!(record.state.as_str(), "idle" | "active") {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!("session state `{}` cannot be dispatched", record.state),
        );
    }
    if record
        .body
        .get("objective")
        .and_then(Value::as_str)
        .is_none_or(|value| value.trim().is_empty())
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "session has no dispatchable objective",
        );
    }
    let Some(repository) = state.conversation_repository.as_ref() else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the configured conversation repository is unavailable; APEX dispatch was not started",
        );
    };
    let conversations = repository.scoped_to(&owner);
    let thread_id = match record.body.get("thread_id").and_then(Value::as_str).unwrap_or_default().parse::<ThreadId>() {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "session thread_id is not a Phoenix thread identifier; create a new session with a valid thread_id"),
    };
    match conversations.get_thread(thread_id).await {
        Ok(Some(_)) => {}
        Ok(None) => match conversations
            .create_thread(thread_id, Some("APEX mission"), None)
            .await
        {
            Ok(()) => {}
            Err(error) => {
                return crate::api_error(
                    StatusCode::CONFLICT,
                    format!(
                        "could not create the session thread: {}",
                        error.public_message()
                    ),
                )
            }
        },
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message())
        }
    };

    let objective = record
        .body
        .get("objective")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let constraints: Vec<&str> = record
        .body
        .get("mission_constraints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("instruction").and_then(Value::as_str))
        .map(str::trim)
        .filter(|instruction| !instruction.is_empty())
        .collect();
    let run_input = if constraints.is_empty() {
        objective.to_owned()
    } else {
        format!("{objective}\n\nAdditional mission constraints recorded by the session owner/operator:\n{}", constraints.iter().map(|value| format!("- {value}")).collect::<Vec<_>>().join("\n"))
    };
    if run_input.len() > 64 * 1024 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "objective and mission constraints exceed Phoenix's 64 KiB run input limit",
        );
    }

    let run_id = RunId::new();
    let mut claimed_body = record.body.clone();
    claimed_body["state"] = json!("active");
    claimed_body["dispatch_state"] = json!("starting");
    claimed_body["run_id"] = json!(run_id.to_string());
    claimed_body["run_status"] = Value::Null;
    claimed_body["blocked_reason"] = json!("");
    claimed_body["policy_verdict"] = json!(policy_verdict);
    claimed_body["updated_at"] = json!(chrono::Utc::now().timestamp());
    let claimed = match ledger
        .put(
            APEX_SESSIONS,
            &session_id,
            "active",
            claimed_body,
            Some(record.version),
        )
        .await
    {
        Ok(claimed) => claimed,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let agent = state.agent.clone().with_memory_owner(&owner);
    match agent
        .start_api_run(run_id, thread_id, run_input, None)
        .await
    {
        Ok(_) => {
            let mut updated_body = claimed.body.clone();
            updated_body["dispatch_state"] = json!("running");
            updated_body["run_status"] = json!("running");
            updated_body["updated_at"] = json!(chrono::Utc::now().timestamp());
            let updated = match ledger
                .put(
                    APEX_SESSIONS,
                    &session_id,
                    "active",
                    updated_body,
                    Some(claimed.version),
                )
                .await
            {
                Ok(updated) => updated,
                Err(error) => return crate::routes::parity::map_error(error),
            };
            let journal_warning = ledger
                .append_event(
                    APEX_SESSIONS,
                    &session_id,
                    "run_dispatched",
                    json!({
                        "run_id": run_id,
                        "thread_id": thread_id,
                    }),
                )
                .await
                .err()
                .map(|error| error.to_string());
            Json(json!({
                "sessions": 1, "dispatched": 1, "running": 1,
                "awaiting_verification": 0, "failed": 0, "budget_exhausted": 0,
                "errors": [], "run_id": run_id,
                "session": apex_session_json(&updated), "journal_warning": journal_warning,
            }))
            .into_response()
        }
        Err(error) => {
            let mut failed_body = claimed.body.clone();
            failed_body["dispatch_state"] = json!("failed");
            failed_body["run_status"] = json!("failed");
            failed_body["blocked_reason"] = json!(error.public_message());
            failed_body["updated_at"] = json!(chrono::Utc::now().timestamp());
            let failed = match ledger
                .put(
                    APEX_SESSIONS,
                    &session_id,
                    "active",
                    failed_body,
                    Some(claimed.version),
                )
                .await
            {
                Ok(failed) => failed,
                Err(store_error) => return crate::routes::parity::map_error(store_error),
            };
            let _ = ledger
                .append_event(
                    APEX_SESSIONS,
                    &session_id,
                    "dispatch_failed",
                    json!({
                        "run_id": run_id,
                        "reason": error.public_message(),
                    }),
                )
                .await;
            Json(json!({
                "sessions": 1, "dispatched": 0, "running": 0,
                "awaiting_verification": 0, "failed": 1, "budget_exhausted": 0,
                "errors": [{"session_id": session_id, "error": error.public_message()}],
                "run_id": run_id, "session": apex_session_json(&failed),
            }))
            .into_response()
        }
    }
}

// ---- the executive cycle -----------------------------------------------------
//
// A durable port of Alpha's `apex/executive.py`: the model-free pass that reads
// the frozen contract and the session's durable state, chooses the next action,
// records the decision, and applies only the transitions it owns. It decides,
// it does not execute — the one exception being dispatch admission for profiles
// that grant autonomy, where the executive performs exactly the durable claim
// the operator's dispatch route performs, gated by that profile.

/// One budget number from the session's frozen contract snapshot.
fn apex_contract_budget(body: &Value, key: &str) -> Option<u64> {
    body.get("contract_snapshot")
        .and_then(|contract| contract.get("budget"))
        .and_then(|budget| budget.get(key))
        .and_then(Value::as_u64)
}

/// One usage counter from the session's durable usage block.
fn apex_usage_u64(body: &Value, key: &str) -> u64 {
    body.get("usage")
        .and_then(|usage| usage.get(key))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// Does the session's stored acceptance report cover its declared criteria
/// exactly once, and did every criterion hold? Outcomes: `passed`, `failed`,
/// `pending` (no report yet — healthy waiting), or `refused` (a report that
/// does not cover the declared criteria exactly once — Alpha parks that one).
fn apex_acceptance_verdict(body: &Value) -> (&'static str, String) {
    let declared: Vec<&str> = body
        .get("acceptance_criteria")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if declared.is_empty() {
        return ("none", String::new());
    }
    let Some(report) = body.get("acceptance").filter(|report| report.is_object()) else {
        return (
            "pending",
            "no acceptance report has been recorded yet".to_string(),
        );
    };
    let reported: Vec<&str> = report
        .get("criteria")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|criterion| criterion.get("criterion").and_then(Value::as_str))
        .collect();
    // Alpha's coverage rule: every declared criterion reported exactly once.
    let mut declared_counts: std::collections::BTreeMap<&str, usize> =
        std::collections::BTreeMap::new();
    for criterion in &declared {
        *declared_counts.entry(criterion).or_default() += 1;
    }
    let mut reported_counts: std::collections::BTreeMap<&str, usize> =
        std::collections::BTreeMap::new();
    for criterion in &reported {
        *reported_counts.entry(criterion).or_default() += 1;
    }
    let missing: Vec<&str> = declared_counts
        .iter()
        .filter(|(criterion, count)| reported_counts.get(*criterion).unwrap_or(&0) < *count)
        .map(|(criterion, _)| *criterion)
        .collect();
    let unexpected: Vec<&str> = reported_counts
        .keys()
        .copied()
        .filter(|criterion| !declared_counts.contains_key(criterion))
        .collect();
    let duplicated: Vec<&str> = reported_counts
        .iter()
        .filter(|(_, count)| **count > 1)
        .map(|(criterion, _)| *criterion)
        .collect();
    if !missing.is_empty() || !unexpected.is_empty() || !duplicated.is_empty() {
        let mut refusal =
            "acceptance report must cover every declared criterion exactly once".to_string();
        if !missing.is_empty() {
            refusal.push_str(&format!("; missing: {}", missing.join(", ")));
        }
        if !unexpected.is_empty() {
            refusal.push_str(&format!("; undeclared: {}", unexpected.join(", ")));
        }
        if !duplicated.is_empty() {
            refusal.push_str(&format!("; duplicated: {}", duplicated.join(", ")));
        }
        return ("refused", refusal);
    }
    let all_hold = report
        .get("criteria")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .all(|criterion| criterion.get("holds").and_then(Value::as_bool) == Some(true));
    if all_hold {
        (
            "passed",
            "every declared acceptance criterion held".to_string(),
        )
    } else {
        (
            "failed",
            "one or more acceptance criteria did not hold".to_string(),
        )
    }
}

/// One executive cycle for one session: load, policy, decide, apply, checkpoint.
///
/// The response keeps Alpha's `ExecutiveResult` shape — decision with
/// action/reason/confidence/detail/blocked, the evaluated steps, state before
/// and after, and whether anything changed.
async fn apex_executive_cycle(
    state: &AppState,
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    owner: &str,
    session_id: &str,
) -> Result<Value, Response> {
    let mut steps: Vec<Value> = Vec::new();
    let started = std::time::Instant::now();
    let mut step = |name: &str, outcome: &str, detail: String| {
        steps.push(json!({
            "name": name,
            "outcome": outcome,
            "detail": detail,
        }));
    };

    // Step: load_session — the reconciliation inside is also the recovery half
    // of the loop: stale dispatches fence, and linked-run state lands on the
    // session before the executive reads it.
    let record = match ledger.get(APEX_SESSIONS, session_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            step(
                "load_session",
                "absent",
                format!("session `{session_id}` was not found for this owner"),
            );
            return Ok(json!({
                "session_id": session_id,
                "decision": {"action": "none", "reason": "no_session", "confidence": 1.0, "blocked": true,
                    "detail": {"note": "no session row was resolved; the cycle will not decide without one"}},
                "steps": steps,
                "state_before": "", "state_after": "", "changed": false,
            }));
        }
        Err(error) => return Err(crate::routes::parity::map_error(error)),
    };
    let record = match reconcile_apex_run(state, ledger, record).await {
        Ok(record) => record,
        Err(response) => return Err(response),
    };
    step(
        "load_session",
        "loaded",
        record
            .body
            .get("objective")
            .and_then(Value::as_str)
            .map(|objective| objective.chars().take(80).collect())
            .unwrap_or_default(),
    );

    let body = record.body.clone();
    let state_before = record.state.clone();

    // Step: check_policy — the frozen contract is the session's authority
    // boundary. Phoenix freezes the contract at session creation, so drift
    // here is an integrity gate: the stored snapshot must still hash to the
    // digest the session was created with, or the cycle refuses to decide.
    let stored_digest = body
        .get("contract_digest")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let recomputed_digest = {
        use sha2::Digest;
        let bytes = body
            .get("contract_snapshot")
            .map(|snapshot| serde_json::to_vec(snapshot).unwrap_or_default())
            .unwrap_or_default();
        hex::encode(sha2::Sha256::digest(bytes))
    };
    let snapshot_is_object = body.get("contract_snapshot").is_some_and(Value::is_object);
    let policy_drift =
        !stored_digest.is_empty() && (!snapshot_is_object || stored_digest != recomputed_digest);
    if policy_drift {
        step(
            "check_policy",
            "drift",
            format!(
                "stored session contract {stored_digest} no longer matches its recorded snapshot"
            ),
        );
        return Ok(json!({
            "session_id": session_id,
            "decision": {"action": "none", "reason": "policy_drift", "confidence": 1.0, "blocked": true,
                "detail": {"refusal": "the session's frozen contract no longer hashes to its recorded digest; policy drift must be visible, not silently adopted"}},
            "steps": steps,
            "state_before": state_before, "state_after": state_before, "changed": false,
        }));
    }
    let profile = body
        .get("profile")
        .and_then(Value::as_str)
        .unwrap_or("off")
        .to_string();
    step(
        "check_policy",
        "ok",
        format!(
            "profile {profile}; digest {}",
            if stored_digest.is_empty() {
                "(unsigned)"
            } else {
                &stored_digest
            }
        ),
    );

    // Step: select_decision — the deterministic derivation, in Alpha's order.
    let make_decision =
        |action: &str, reason: &str, confidence: f64, blocked: bool, detail: Value| -> Value {
            json!({
                "action": action,
                "reason": reason,
                "confidence": confidence,
                "detail": detail,
                "blocked": blocked,
            })
        };
    let dispatch_state = body
        .get("dispatch_state")
        .and_then(Value::as_str)
        .unwrap_or("idle")
        .to_string();
    let is_terminal = matches!(record.state.as_str(), "completed" | "failed" | "cancelled");
    let decision = if profile == "off" {
        make_decision("none", "profile_off", 1.0, false, json!({}))
    } else if is_terminal {
        make_decision(
            "none",
            if record.state == "completed" {
                "acceptance_passed"
            } else {
                "blocked"
            },
            1.0,
            false,
            json!({"state": record.state}),
        )
    } else if record.state == "paused" {
        // Pause is the operator's act; a cycle that decided through a pause
        // would make the pause advisory. Alpha leaves paused rows untouched.
        make_decision(
            "none",
            "session_paused",
            1.0,
            true,
            json!({"note": "paused by operator; POST /api/apex/resume clears it"}),
        )
    } else if record.state == "blocked" {
        make_decision(
            "none",
            "awaiting_operator_approval",
            1.0,
            true,
            json!({"note": "parked; POST /api/apex/approvals/{id}/approve, /replan or /stop moves it"}),
        )
    } else if PLANE.lock().unwrap().status().emergency_stopped {
        make_decision(
            "none",
            "fleet_stopped",
            1.0,
            true,
            json!({"source": "estop_sentinel"}),
        )
    } else {
        let max_tool_calls = apex_contract_budget(&body, "max_tool_calls");
        let tool_calls = apex_usage_u64(&body, "tool_calls");
        if max_tool_calls.is_some_and(|limit| tool_calls >= limit) {
            make_decision(
                "none",
                "budget_exhausted",
                1.0,
                true,
                json!({"tool_calls": tool_calls, "max_tool_calls": max_tool_calls}),
            )
        } else {
            Value::Null
        }
    };
    // The budget gate returns Value::Null when it did not decide; the
    // acceptance and lifecycle branches follow. Keeping them as one chain makes
    // Alpha's precedence explicit: budget outranks acceptance, which outranks
    // mission presence, which outranks dispatch.
    let decision = if !decision.is_null() {
        decision
    } else if !body
        .get("acceptance_criteria")
        .and_then(Value::as_array)
        .is_none_or(std::vec::Vec::is_empty)
    {
        let (verdict, refusal) = apex_acceptance_verdict(&body);
        match verdict {
            // A stored report that does not cover the declared criteria exactly
            // once is a refusal Alpha parks. Phoenix gives it its own reason
            // word (`acceptance_refusal`) so the apply step can park it while
            // healthy evidence-waiting stays unparked: the acceptance route
            // requires an active session, and parking a healthy wait would
            // dead-end the very gate it waits on.
            "refused" => make_decision(
                "await_verification",
                "acceptance_refusal",
                1.0,
                true,
                json!({"refusal": refusal}),
            ),
            "pending" => make_decision(
                "await_verification",
                "acceptance_pending",
                1.0,
                false,
                json!({"refusal": refusal}),
            ),
            "failed" => {
                let max_replans = apex_contract_budget(&body, "max_replans");
                let replans_used = apex_usage_u64(&body, "replans");
                if max_replans.is_some_and(|limit| replans_used >= limit) {
                    make_decision(
                        "replan",
                        "replan_limit_exhausted",
                        1.0,
                        true,
                        json!({"replans_used": replans_used, "max_replans": max_replans, "failure": refusal}),
                    )
                } else {
                    make_decision(
                        "recover",
                        "acceptance_failed",
                        1.0,
                        false,
                        json!({"refusal": refusal}),
                    )
                }
            }
            _ => make_decision("report", "acceptance_passed", 1.0, false, json!({})),
        }
    } else if body
        .get("mission_id")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        make_decision("create_mission", "no_mission", 1.0, false, json!({}))
    } else {
        match dispatch_state.as_str() {
            // A linked run owns execution until its durable state changes.
            "starting" | "running" => make_decision(
                "none",
                "work_in_progress",
                0.8,
                false,
                json!({"run_id": body.get("run_id")}),
            ),
            "awaiting_verification" => make_decision(
                "await_verification",
                "acceptance_pending",
                1.0,
                false,
                json!({"run_id": body.get("run_id"), "note": "the linked run completed; acceptance evidence is required before anything else runs"}),
            ),
            "failed" => {
                let max_replans = apex_contract_budget(&body, "max_replans");
                let replans_used = apex_usage_u64(&body, "replans");
                if max_replans.is_some_and(|limit| replans_used >= limit) {
                    make_decision(
                        "replan",
                        "replan_limit_exhausted",
                        1.0,
                        true,
                        json!({"replans_used": replans_used, "max_replans": max_replans,
                            "failure": body.get("blocked_reason").cloned().unwrap_or(Value::Null)}),
                    )
                } else {
                    make_decision(
                        "recover",
                        "run_failed",
                        0.9,
                        false,
                        json!({"refusal": body.get("blocked_reason").cloned().unwrap_or(Value::Null)}),
                    )
                }
            }
            "idle" if record.state == "active" => make_decision(
                "dispatch",
                "work_in_progress",
                0.8,
                false,
                json!({"mission_id": body.get("mission_id")}),
            ),
            _ => make_decision(
                "plan",
                "awaiting_plan",
                0.6,
                false,
                json!({"state": record.state}),
            ),
        }
    };
    step(
        "select_decision",
        "selected",
        format!(
            "{} ({})",
            decision
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            decision
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or_default()
        ),
    );

    let action = decision
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("none")
        .to_string();
    let reason = decision
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let blocked = decision
        .get("blocked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let now = chrono::Utc::now().timestamp();

    // Step: apply_decision. Blocked decisions park the session and ask an
    // operator; autonomy cannot un-park itself. Paused sessions, and sessions
    // that are already parked for the same reason, are left untouched so a
    // repeated tick neither churns the row nor mints duplicate approvals.
    let mut changed = false;
    let mut state_after = state_before.clone();
    let mut applied = "noop";
    if (record.state == "paused" && reason == "session_paused")
        || (record.state == "blocked" && reason == "awaiting_operator_approval")
    {
        applied = "noop";
    } else if blocked {
        // Every blocked decision parks: healthy evidence-waiting selects
        // `blocked: false` by construction, so a block here is always an
        // operator ask.
        let mut parked = body.clone();
        parked["state"] = json!("blocked");
        parked["blocked_reason"] = json!(reason);
        parked["updated_at"] = json!(now);
        match ledger
            .put_and_append_event(
                APEX_SESSIONS,
                session_id,
                "blocked",
                parked,
                Some(record.version),
                "cycle.blocked",
                decision.clone(),
            )
            .await
        {
            Ok((updated, _)) => {
                // Alpha requests an operator approval for every parked cycle
                // except the replan limit and policy drift, which are the two
                // refusals that already name their operator exit.
                if !matches!(reason.as_str(), "replan_limit_exhausted" | "policy_drift") {
                    let approval_id = crate::routes::parity::new_id("apexap");
                    let approval_body = json!({
                        "approval_id": approval_id,
                        "session_id": session_id,
                        "status": "pending",
                        "note": reason,
                        "requester": "apex.executive",
                        "operator": "",
                        "action": {"kind": "executive_park", "detail": decision.get("detail").cloned().unwrap_or(Value::Null)},
                        "requested_at": now,
                        "decided_at": Value::Null,
                    });
                    let _ = ledger
                        .put(
                            APEX_APPROVALS,
                            &approval_id,
                            "pending",
                            approval_body,
                            Some(0),
                        )
                        .await;
                    let _ = ledger
                        .append_event(
                            APEX_APPROVALS,
                            &approval_id,
                            "apex_approval_opened",
                            json!({
                                "session_id": session_id, "requested_by": "apex.executive",
                            }),
                        )
                        .await;
                }
                state_after = updated.state.clone();
                changed = updated.state != state_before;
                applied = "blocked";
            }
            Err(error) => return Err(crate::routes::parity::map_error(error)),
        }
    } else if action == "report" && reason == "acceptance_passed" {
        let mut completed = body.clone();
        completed["state"] = json!("completed");
        completed["dispatch_state"] = json!("completed");
        completed["blocked_reason"] = json!("");
        completed["updated_at"] = json!(now);
        match ledger
            .put_and_append_event(
                APEX_SESSIONS,
                session_id,
                "completed",
                completed,
                Some(record.version),
                "cycle.completed",
                decision.clone(),
            )
            .await
        {
            Ok((updated, _)) => {
                state_after = updated.state.clone();
                changed = true;
                applied = "completed";
            }
            Err(error) => return Err(crate::routes::parity::map_error(error)),
        }
    } else if action == "recover" {
        // Two recoveries, both bounded by the same durable replan budget: an
        // acceptance failure re-opens the session for another bounded dispatch,
        // and a failed run clears the dead linkage so the next tick can
        // dispatch a fresh run. `usage.replans` is the counter the limit reads;
        // with no configured limit the recovery is unbounded, which is what an
        // unsigned contract means.
        let max_replans = apex_contract_budget(&body, "max_replans");
        let replans_used = apex_usage_u64(&body, "replans");
        if max_replans.is_some_and(|limit| replans_used >= limit) {
            // The limit moved between selection and application; park instead
            // of silently exceeding it.
            let mut parked = body.clone();
            parked["state"] = json!("blocked");
            parked["blocked_reason"] = json!("replan_limit_exhausted");
            parked["updated_at"] = json!(now);
            match ledger
                .put_and_append_event(
                    APEX_SESSIONS,
                    session_id,
                    "blocked",
                    parked,
                    Some(record.version),
                    "cycle.blocked",
                    decision.clone(),
                )
                .await
            {
                Ok((updated, _)) => {
                    state_after = updated.state.clone();
                    changed = true;
                    applied = "blocked";
                }
                Err(error) => return Err(crate::routes::parity::map_error(error)),
            }
        } else {
            let mut recovered = body.clone();
            recovered["state"] = json!("active");
            recovered["dispatch_state"] = json!("idle");
            recovered["run_id"] = json!("");
            recovered["run_status"] = Value::Null;
            recovered["blocked_reason"] = json!("");
            let mut usage = recovered
                .get("usage")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            usage.insert(
                "replans".to_string(),
                json!(apex_usage_u64(&body, "replans").saturating_add(1)),
            );
            recovered["usage"] = Value::Object(usage);
            recovered["updated_at"] = json!(now);
            match ledger
                .put_and_append_event(
                    APEX_SESSIONS,
                    session_id,
                    "active",
                    recovered,
                    Some(record.version),
                    "cycle.recovery_queued",
                    decision.clone(),
                )
                .await
            {
                Ok((updated, _)) => {
                    state_after = updated.state.clone();
                    changed = updated.state != state_before;
                    applied = "recovery_queued";
                }
                Err(error) => return Err(crate::routes::parity::map_error(error)),
            }
        }
    } else if action == "dispatch" && matches!(profile.as_str(), "autonomous" | "apex_max") {
        // The one execution the executive performs: dispatch admission for a
        // profile that grants autonomy. It is the same durable claim the
        // operator's dispatch route performs — optimistic claim, run start,
        // then running or failed — never a duplicate path with looser rules.
        if !matches!(record.state.as_str(), "idle" | "active") {
            step(
                "apply_decision",
                "refused",
                format!("session state `{}` cannot be dispatched", record.state),
            );
        } else if let Some(objective) = body
            .get("objective")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let Some(repository) = state.conversation_repository.as_ref() else {
                return Err(crate::api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "the configured conversation repository is unavailable; the executive dispatch was not started",
                ));
            };
            let conversations = repository.scoped_to(owner);
            let thread_id = match body
                .get("thread_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .parse::<ThreadId>()
            {
                Ok(id) => id,
                Err(_) => {
                    return Err(crate::api_error(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "session thread_id is not a Phoenix thread identifier; create a new session with a valid thread_id",
                    ))
                }
            };
            match conversations.get_thread(thread_id).await {
                Ok(Some(_)) => {}
                Ok(None) => match conversations
                    .create_thread(thread_id, Some("APEX mission"), None)
                    .await
                {
                    Ok(()) => {}
                    Err(error) => {
                        return Err(crate::api_error(
                            StatusCode::CONFLICT,
                            format!(
                                "could not create the session thread: {}",
                                error.public_message()
                            ),
                        ))
                    }
                },
                Err(error) => {
                    return Err(crate::api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        error.public_message(),
                    ))
                }
            }
            let run_id = RunId::new();
            // The executive's dispatch input matches the operator route's
            // exactly: the objective plus the session's steered mission
            // constraints, so an autonomous dispatch never carries less
            // instruction than an operator-approved one.
            let constraints: Vec<&str> = body
                .get("mission_constraints")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|item| item.get("instruction").and_then(Value::as_str))
                .map(str::trim)
                .filter(|instruction| !instruction.is_empty())
                .collect();
            let run_input = if constraints.is_empty() {
                objective.to_owned()
            } else {
                format!(
                    "{objective}\n\nAdditional mission constraints recorded by the session owner/operator:\n{}",
                    constraints.iter().map(|value| format!("- {value}")).collect::<Vec<_>>().join("\n")
                )
            };
            if run_input.len() > 64 * 1024 {
                return Err(crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "objective and mission constraints exceed Phoenix's 64 KiB run input limit",
                ));
            }
            let mut claimed = body.clone();
            claimed["state"] = json!("active");
            claimed["dispatch_state"] = json!("starting");
            claimed["run_id"] = json!(run_id.to_string());
            claimed["run_status"] = Value::Null;
            claimed["blocked_reason"] = json!("");
            claimed["updated_at"] = json!(now);
            let claimed = match ledger
                .put(
                    APEX_SESSIONS,
                    session_id,
                    "active",
                    claimed,
                    Some(record.version),
                )
                .await
            {
                Ok(claimed) => claimed,
                Err(error) => return Err(crate::routes::parity::map_error(error)),
            };
            let agent = state.agent.clone().with_memory_owner(owner);
            match agent
                .start_api_run(run_id, thread_id, run_input, None)
                .await
            {
                Ok(_) => {
                    let mut running = claimed.body.clone();
                    running["dispatch_state"] = json!("running");
                    running["run_status"] = json!("running");
                    running["updated_at"] = json!(now);
                    match ledger
                        .put(
                            APEX_SESSIONS,
                            session_id,
                            "active",
                            running,
                            Some(claimed.version),
                        )
                        .await
                    {
                        Ok(updated) => {
                            let _ = ledger
                                .append_event(APEX_SESSIONS, session_id, "run_dispatched", json!({
                                    "run_id": run_id, "thread_id": thread_id, "requested_by": "apex.executive",
                                }))
                                .await;
                            state_after = updated.state.clone();
                            changed = true;
                            applied = "dispatched";
                        }
                        Err(error) => return Err(crate::routes::parity::map_error(error)),
                    }
                }
                Err(error) => {
                    let mut failed = claimed.body.clone();
                    failed["dispatch_state"] = json!("failed");
                    failed["run_status"] = json!("failed");
                    failed["blocked_reason"] = json!(error.public_message());
                    failed["updated_at"] = json!(now);
                    let _ = ledger
                        .put(
                            APEX_SESSIONS,
                            session_id,
                            "active",
                            failed,
                            Some(claimed.version),
                        )
                        .await;
                    let _ = ledger
                        .append_event(
                            APEX_SESSIONS,
                            session_id,
                            "dispatch_failed",
                            json!({
                                "run_id": run_id, "reason": error.public_message(),
                            }),
                        )
                        .await;
                    applied = "dispatch_failed";
                }
            }
        } else {
            step(
                "apply_decision",
                "refused",
                "session has no dispatchable objective".to_string(),
            );
        }
    } else if action == "await_verification" {
        // Alpha emits the dedicated awaiting event: the session is healthy and
        // waiting for acceptance evidence, which is a different fact from a
        // recorded dispatch decision.
        let _ = ledger
            .append_event(
                APEX_SESSIONS,
                session_id,
                "cycle.awaiting_verification",
                decision.clone(),
            )
            .await;
        applied = "awaiting";
    } else if !action.is_empty() && action != "none" {
        // Every other decision is recorded, not executed: create_mission,
        // plan, delegate, and dispatch for profiles that do not grant
        // autonomy all name their host-adapter exit.
        let _ = ledger
            .append_event(
                APEX_SESSIONS,
                session_id,
                "cycle.decision_recorded",
                decision.clone(),
            )
            .await;
        applied = "recorded";
    }
    step("apply_decision", applied, format!("{action} ({reason})"));

    // Step: checkpoint. Only cycles that decided something bump the count; a
    // cycle that decided to do nothing writes nothing, so a parked session's
    // repeated ticks stay byte-identical (Alpha's measured-cycle rule).
    if action != "none" && applied != "refused" {
        let current = match ledger.get(APEX_SESSIONS, session_id).await {
            Ok(Some(current)) => current,
            _ => {
                step("checkpoint", "absent", "session row is gone".to_string());
                let duration_ms = started.elapsed().as_secs_f64() * 1000.0;
                return Ok(json!({
                    "session_id": session_id,
                    "decision": decision,
                    "steps": steps,
                    "state_before": state_before,
                    "state_after": state_after,
                    "changed": changed,
                    "duration_ms": (duration_ms * 100.0).round() / 100.0,
                }));
            }
        };
        let old_count = current
            .body
            .get("cycle_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let mut counted = current.body.clone();
        counted["cycle_count"] = json!(old_count.saturating_add(1));
        counted["last_cycle_at"] = json!(now);
        counted["updated_at"] = json!(now);
        match ledger
            .put(
                APEX_SESSIONS,
                session_id,
                &current.state,
                counted,
                Some(current.version),
            )
            .await
        {
            Ok(_) => step(
                "checkpoint",
                "recorded",
                format!("cycle {}", old_count.saturating_add(1)),
            ),
            Err(error) => return Err(crate::routes::parity::map_error(error)),
        }
    } else {
        step("checkpoint", "skipped", "no decision to record".to_string());
    }

    let duration_ms = started.elapsed().as_secs_f64() * 1000.0;
    Ok(json!({
        "session_id": session_id,
        "decision": decision,
        "steps": steps,
        "state_before": state_before,
        "state_after": state_after,
        "changed": changed,
        "duration_ms": (duration_ms * 100.0).round() / 100.0,
    }))
}

/// `POST /api/apex/sessions/{session_id}/cycle` — run one bounded executive
/// cycle for a session. This decides and applies state transitions; it never
/// invents a completion, and the acceptance gate remains the only path to
/// `completed`.
async fn cycle_session(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
    Json(_body): Json<Value>,
) -> Response {
    if let Err(response) = require_apex_admin(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner = crate::memory_owner_for_principal(&principal);
    match apex_executive_cycle(&state, &ledger, &owner, &session_id).await {
        Ok(result) => Json(result).into_response(),
        Err(response) => response,
    }
}

/// `POST /api/apex/executive/sweep` — one bounded executive pass over every
/// non-terminal, non-paused session. There is no internal background loop:
/// scheduling this endpoint is how an installation makes the executive
/// continuous, and the response says so.
async fn executive_sweep(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_apex_admin(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner = crate::memory_owner_for_principal(&principal);
    let records = match ledger.list(APEX_SESSIONS, None, 200).await {
        Ok(records) => records,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let mut results = Vec::new();
    let mut swept = 0usize;
    for record in &records {
        if matches!(
            record.state.as_str(),
            "completed" | "failed" | "cancelled" | "paused"
        ) {
            continue;
        }
        if swept >= 50 {
            break;
        }
        swept += 1;
        let outcome = apex_executive_cycle(&state, &ledger, &owner, &record.record_id).await;
        results.push(match outcome {
            Ok(result) => result,
            Err(response) => json!({
                "session_id": record.record_id,
                "status": "error",
                "detail": format!("executive cycle failed with HTTP {}", response.status().as_u16()),
            }),
        });
    }
    Json(json!({
        "swept": swept,
        "sessions_seen": records.len(),
        "results": results,
        "note": "no internal background loop runs the executive; schedule this endpoint through a durable scheduled job to make it continuous",
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct SteerSessionRequest {
    instruction: String,
    #[serde(default = "default_steer_priority")]
    priority: String,
}

fn default_steer_priority() -> String {
    "normal".to_owned()
}

/// Add a durable mission constraint. Constraints are included in future
/// dispatch input; an already admitted Phoenix run is never rewritten.
async fn steer_session(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
    Json(body): Json<SteerSessionRequest>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        Resource::Goals,
        Action::Write,
    ) {
        return response;
    }
    let instruction = body.instruction.trim();
    if instruction.is_empty() || instruction.len() > 2000 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "instruction must be non-empty and at most 2000 bytes",
        );
    }
    if !matches!(
        body.priority.as_str(),
        "low" | "normal" | "high" | "critical"
    ) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "priority must be low, normal, high, or critical",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match ledger.get(APEX_SESSIONS, &session_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return crate::routes::parity::not_found(format!("APEX session `{session_id}`"))
        }
        Err(error) => return crate::routes::parity::map_error(error),
    };
    if matches!(record.state.as_str(), "completed" | "failed" | "cancelled") {
        return crate::api_error(
            StatusCode::CONFLICT,
            "terminal sessions cannot accept new constraints",
        );
    }
    let now = chrono::Utc::now().timestamp();
    let constraint = json!({"constraint_id": crate::routes::parity::new_id("constraint"), "instruction": instruction, "priority": body.priority, "source": "owner", "created_at": now});
    let mut updated_body = record.body.clone();
    let mut constraints = updated_body
        .get("mission_constraints")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if constraints.len() >= 100 {
        return crate::api_error(
            StatusCode::CONFLICT,
            "session already has the maximum of 100 mission constraints",
        );
    }
    constraints.push(constraint.clone());
    updated_body["mission_constraints"] = json!(constraints);
    updated_body["updated_at"] = json!(now);
    match ledger
        .put(
            APEX_SESSIONS,
            &session_id,
            &record.state,
            updated_body,
            Some(record.version),
        )
        .await
    {
        Ok(updated) => {
            let journal_warning = ledger
                .append_event(
                    APEX_SESSIONS,
                    &session_id,
                    "mission_constraint_recorded",
                    constraint.clone(),
                )
                .await
                .err()
                .map(|error| error.to_string());
            Json(json!({"constraint": constraint, "session": apex_session_json(&updated), "journal_warning": journal_warning})).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct ReplanSessionRequest {
    reason: String,
    #[serde(default)]
    acknowledge_possible_side_effects: bool,
}

/// Make a failed mission dispatchable only after an operator acknowledges
/// possible external side effects and Phoenix confirms the linked run failed.
async fn replan_session(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
    Json(body): Json<ReplanSessionRequest>,
) -> Response {
    if let Err(response) = require_apex_admin(&state, &principal) {
        return response;
    }
    let reason = body.reason.trim();
    if reason.is_empty() || reason.len() > 1000 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "reason must be non-empty and at most 1000 bytes",
        );
    }
    if !body.acknowledge_possible_side_effects {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "acknowledge_possible_side_effects must be true after reviewing possible external side effects");
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match ledger.get(APEX_SESSIONS, &session_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return crate::routes::parity::not_found(format!("APEX session `{session_id}`"))
        }
        Err(error) => return crate::routes::parity::map_error(error),
    };
    if record.state != "active"
        || record.body.get("dispatch_state").and_then(Value::as_str) != Some("failed")
    {
        return crate::api_error(
            StatusCode::CONFLICT,
            "only an active session linked to a failed dispatch can be replanned",
        );
    }
    if !record.body.get("acceptance").is_none_or(Value::is_null) {
        return crate::api_error(
            StatusCode::CONFLICT,
            "a session with acceptance evidence cannot be replanned",
        );
    }
    let unknown_admission = record
        .body
        .get("dispatch_recovery")
        .and_then(|recovery| recovery.get("outcome"))
        .and_then(Value::as_str)
        == Some("unknown")
        && record
            .body
            .get("dispatch_recovery")
            .and_then(|recovery| recovery.get("recovery_required"))
            .and_then(Value::as_bool)
            == Some(true);
    let (previous_run_id, previous_run_status) = if unknown_admission {
        // The request's explicit acknowledgement is the operator's decision to
        // proceed despite uncertainty; it is not evidence that no side effect
        // occurred, and the audit keeps that distinction visible.
        (
            record.body.get("run_id").cloned().unwrap_or(json!("")),
            "unknown".to_owned(),
        )
    } else {
        let Some(raw_run_id) = record
            .body
            .get("run_id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        else {
            return crate::api_error(StatusCode::CONFLICT, "failed dispatch has no linked durable run; create a fresh session if its outcome is unknown");
        };
        let run_id = match raw_run_id.parse::<RunId>() {
            Ok(id) => id,
            Err(_) => {
                return crate::api_error(
                    StatusCode::CONFLICT,
                    "linked run id is invalid; cannot safely replan",
                )
            }
        };
        let Some(repository) = state.run_repository.as_ref() else {
            return crate::api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "durable run repository is unavailable; failure cannot be verified",
            );
        };
        let runs = repository.scoped_to(&crate::memory_owner_for_principal(&principal));
        let run = match runs.get_run(run_id).await {
            Ok(Some(run)) => run,
            Ok(None) => {
                return crate::api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "linked durable run is unavailable; failure cannot be verified",
                )
            }
            Err(error) => {
                return crate::api_error(StatusCode::SERVICE_UNAVAILABLE, error.public_message())
            }
        };
        if record.body.get("thread_id").and_then(Value::as_str) != Some(run.thread_id.as_str()) {
            return crate::api_error(
                StatusCode::CONFLICT,
                "linked run belongs to a different thread",
            );
        }
        if !matches!(run.state.as_str(), "failed" | "cancelled") {
            return crate::api_error(
                StatusCode::CONFLICT,
                format!(
                    "linked run is `{}`; replan requires a terminal failed run",
                    run.state
                ),
            );
        }
        (json!(run_id), run.state)
    };
    let mut updated_body = record.body.clone();
    let contract_budget = record
        .body
        .get("contract_snapshot")
        .and_then(|v| v.get("budget"));
    let max_replans = contract_budget
        .and_then(|v| v.get("max_replans"))
        .and_then(Value::as_u64);
    let mut usage = updated_body
        .get("usage")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let replans = usage.get("replans").and_then(Value::as_u64).unwrap_or(0);
    if max_replans.is_some_and(|limit| replans >= limit) {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!(
                "APEX replan ceiling reached ({replans}/{})",
                max_replans.unwrap_or_default()
            ),
        );
    }
    usage.insert("replans".to_owned(), json!(replans.saturating_add(1)));
    updated_body["usage"] = Value::Object(usage);
    let mut history = updated_body
        .get("dispatch_history")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    history.push(json!({
        "run_id": previous_run_id.clone(),
        "run_status": previous_run_status.clone(),
        "replan_reason": reason,
        "operator_acknowledged_unknown_side_effects": unknown_admission,
        "recorded_at": chrono::Utc::now().timestamp(),
    }));
    updated_body["dispatch_history"] = json!(history);
    let mut constraints = updated_body
        .get("mission_constraints")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    constraints.push(json!({"constraint_id": crate::routes::parity::new_id("constraint"), "instruction": format!("Recovery constraint after failed run: {reason}"), "priority": "high", "source": "operator_replan", "created_at": chrono::Utc::now().timestamp()}));
    updated_body["mission_constraints"] = json!(constraints);
    updated_body["run_id"] = json!("");
    updated_body["run_status"] = Value::Null;
    updated_body["dispatch_state"] = json!("idle");
    if unknown_admission {
        updated_body["dispatch_recovery"]["recovery_required"] = json!(false);
        updated_body["dispatch_recovery"]["acknowledged_at"] =
            json!(chrono::Utc::now().timestamp());
        updated_body["dispatch_recovery"]["acknowledged_by"] =
            json!(crate::memory_owner_for_principal(&principal));
    }
    updated_body["blocked_reason"] = json!("");
    updated_body["updated_at"] = json!(chrono::Utc::now().timestamp());
    match ledger.put_and_append_event(
        APEX_SESSIONS,
        &session_id,
        "active",
        updated_body,
        Some(record.version),
        "operator_replan_recorded",
        json!({
                "previous_run_id": previous_run_id,
                "previous_run_status": previous_run_status,
                "unknown_admission_acknowledged": unknown_admission,
                "reason": reason,
            }),
    ).await {
        Ok((updated, _event)) => {
            Json(json!({"replanned": true, "session": apex_session_json(&updated), "note": "operator replan recorded; the supervisor may dispatch a new generation", "journal_warning": null})).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct AcceptanceInput {
    results: Vec<AcceptanceResultInput>,
}

#[derive(Debug, Deserialize)]
struct AcceptanceResultInput {
    criterion: String,
    met: bool,
    evidence: String,
}

/// Evaluate a complete owner-submitted evidence report against the session's
/// declared criteria. This route verifies run completion and criterion
/// coverage; it does not independently verify the truth of the cited evidence.
async fn submit_session_acceptance(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
    Json(body): Json<AcceptanceInput>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        Resource::Goals,
        Action::Write,
    ) {
        return response;
    }
    if body.results.is_empty() || body.results.len() > 200 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "results must contain between 1 and 200 entries",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match ledger.get(APEX_SESSIONS, &session_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return crate::routes::parity::not_found(format!("APEX session `{session_id}`"))
        }
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let record = match reconcile_apex_run(&state, &ledger, record).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state != "active" {
        return crate::api_error(
            StatusCode::CONFLICT,
            "acceptance evidence requires an active APEX session",
        );
    }
    if record.body.get("dispatch_state").and_then(Value::as_str) != Some("awaiting_verification") {
        return crate::api_error(
            StatusCode::CONFLICT,
            "acceptance evidence is accepted only after the linked Phoenix run completes",
        );
    }
    let Some(raw_run_id) = record
        .body
        .get("run_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    else {
        return crate::api_error(StatusCode::CONFLICT, "session has no linked run to verify");
    };
    let run_id = match raw_run_id.parse::<RunId>() {
        Ok(id) => id,
        Err(_) => {
            return crate::api_error(
                StatusCode::CONFLICT,
                "session contains an invalid linked run id",
            )
        }
    };
    let Some(runs) = state.run_repository.as_ref() else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the durable run repository is unavailable; acceptance was not evaluated",
        );
    };
    let runs = runs.scoped_to(&crate::memory_owner_for_principal(&principal));
    let run = match runs.get_run(run_id).await {
        Ok(Some(run)) => run,
        Ok(None) => {
            return crate::api_error(
                StatusCode::CONFLICT,
                "the linked run is not visible in the caller's durable run repository",
            )
        }
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message())
        }
    };
    if record.body.get("thread_id").and_then(Value::as_str) != Some(run.thread_id.as_str()) {
        return crate::api_error(
            StatusCode::CONFLICT,
            "the linked run belongs to a different thread",
        );
    }
    if !matches!(run.state.as_str(), "completed" | "success") {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!(
                "linked run is `{}`; acceptance requires a completed run",
                run.state
            ),
        );
    }
    let criteria: Vec<String> = record
        .body
        .get("acceptance_criteria")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if criteria.is_empty() {
        return crate::api_error(
            StatusCode::CONFLICT,
            "session has no declared acceptance criteria",
        );
    }
    let mut supplied = BTreeMap::new();
    for result in &body.results {
        let criterion = result.criterion.trim();
        let evidence = result.evidence.trim();
        if criterion.is_empty()
            || criterion.len() > 4000
            || evidence.is_empty()
            || evidence.len() > 4000
        {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "each criterion and evidence value must be non-empty and at most 4000 bytes",
            );
        }
        if supplied.insert(criterion.to_owned(), result).is_some() {
            return crate::api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("criterion `{criterion}` was submitted more than once"),
            );
        }
    }
    let declared: std::collections::BTreeSet<&str> = criteria.iter().map(String::as_str).collect();
    let submitted: std::collections::BTreeSet<&str> = supplied.keys().map(String::as_str).collect();
    if declared.len() != criteria.len() {
        return crate::api_error(
            StatusCode::CONFLICT,
            "session declares duplicate acceptance criteria",
        );
    }
    if declared != submitted {
        let missing: Vec<&str> = declared.difference(&submitted).copied().collect();
        let unexpected: Vec<&str> = submitted.difference(&declared).copied().collect();
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, format!("results must cover every declared criterion exactly once; missing={missing:?}, undeclared={unexpected:?}"));
    }

    let now = chrono::Utc::now().timestamp();
    let criteria_report: Vec<Value> = criteria
        .iter()
        .map(|criterion| {
            let result = supplied.get(criterion).expect("coverage validated above");
            json!({
                "criterion": criterion,
                "verdict": if result.met { "met" } else { "not_met" },
                "evidence": result.evidence.trim(),
                "evaluated_at": now,
                "evaluated": true,
                "holds": result.met,
            })
        })
        .collect();
    let passed = criteria_report
        .iter()
        .all(|item| item.get("holds").and_then(Value::as_bool) == Some(true));
    let report = json!({
        "report_id": crate::routes::parity::new_id("acceptance"),
        "evaluator": "owner_submitted_measured_evidence",
        "generated_at": now,
        "criteria": criteria_report,
        "all_evaluated": true,
        "all_hold": passed,
        "passed": passed,
        "unevaluated": [],
        "not_met": criteria.iter().filter(|criterion| supplied.get(*criterion).is_some_and(|result| !result.met)).collect::<Vec<_>>(),
        "notes": ["Evidence was submitted by the session owner; Phoenix verified run completion and exact criterion coverage, not the truth of the cited evidence."],
    });
    let mut updated_body = record.body.clone();
    let mut history = updated_body
        .get("acceptance_history")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    history.push(report.clone());
    if history.len() > 20 {
        history.drain(0..history.len() - 20);
    }
    updated_body["acceptance_history"] = json!(history);
    updated_body["acceptance"] = report.clone();
    updated_body["run_status"] = json!(run.state);
    updated_body["updated_at"] = json!(now);
    if passed {
        updated_body["state"] = json!("completed");
        updated_body["dispatch_state"] = json!("completed");
        updated_body["blocked_reason"] = json!("");
    } else {
        // Keep the session open for an explicit operator recovery decision. A
        // failed acceptance report does not silently launch another run.
        updated_body["blocked_reason"] =
            json!("one or more submitted acceptance criteria were not met");
    }
    match ledger
        .put(
            APEX_SESSIONS,
            &session_id,
            if passed { "completed" } else { "active" },
            updated_body,
            Some(record.version),
        )
        .await
    {
        Ok(updated) => {
            let journal_warning = ledger
                .append_event(
                    APEX_SESSIONS,
                    &session_id,
                    "acceptance_report_submitted",
                    json!({
                        "report_id": report["report_id"], "passed": passed, "run_id": run_id,
                    }),
                )
                .await
                .err()
                .map(|error| error.to_string());
            let cycle = json!({
                "session_id": session_id,
                "decision": {"action": if passed { "complete" } else { "review_required" },
                    "reason": if passed { "all declared acceptance criteria were reported met" } else { "acceptance evidence did not satisfy every declared criterion" },
                    "confidence": 1.0, "blocked": !passed},
                "steps": [{"name": "acceptance_gate", "outcome": if passed { "passed" } else { "failed" },
                    "detail": "evaluated owner-submitted evidence against the frozen criterion list"}],
                "state_before": record.state,
                "state_after": updated.state,
                "changed": true,
            });
            Json(json!({
                "report": report,
                "cycle": cycle,
                "session": apex_session_json(&updated),
                "journal_warning": journal_warning,
            }))
            .into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct ApexApprovalListQuery {
    limit: Option<usize>,
}

fn apex_approval_json(
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
) -> Value {
    record.body.clone()
}

/// List APEX approvals mirrored from Phoenix's durable tool-approval ledger.
async fn list_apex_approvals(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ApexApprovalListQuery>,
) -> Response {
    if let Err(response) = require_apex_read(&state, &principal) {
        return response;
    }
    let limit = query.limit.unwrap_or(200);
    if !(1..=500).contains(&limit) {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit must be between 1 and 500",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let sessions = match ledger.list(APEX_SESSIONS, None, 500).await {
        Ok(records) => records,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    for session in sessions {
        if matches!(
            session.body.get("dispatch_state").and_then(Value::as_str),
            Some("starting" | "running" | "awaiting_approval")
        ) {
            if let Err(response) = reconcile_apex_run(&state, &ledger, session).await {
                return response;
            }
        }
    }
    let mut records = match ledger.list(APEX_APPROVALS, None, 500).await {
        Ok(records) => records,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    records.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    let total = records.len();
    let saturated = total == 500;
    let pending = records
        .iter()
        .filter(|record| record.state == "pending")
        .count();
    records.truncate(limit);
    Json(json!({
        "available": true,
        "reason": if saturated { "approval count is bounded to the newest 500 records" } else { "" },
        "count": if saturated { Value::Null } else { json!(total) },
        "pending": if saturated { Value::Null } else { json!(pending) },
        "returned": records.len(),
        "truncated": saturated || records.len() < total,
        "approvals": records.iter().map(apex_approval_json).collect::<Vec<_>>(),
    })).into_response()
}

#[derive(Debug, Deserialize)]
struct ApexApprovalDecisionRequest {
    #[serde(default)]
    note: String,
}

async fn decide_apex_approval(
    state: AppState,
    principal: Principal,
    approval_id: String,
    request: ApexApprovalDecisionRequest,
    allow: bool,
) -> Response {
    if let Err(response) = require_apex_admin(&state, &principal) {
        return response;
    }
    if request.note.len() > 2000 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "note must be at most 2000 bytes",
        );
    }
    let parsed_id = match approval_id.parse::<ApprovalId>() {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid approval id"),
    };
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let mirror = match ledger.get(APEX_APPROVALS, &approval_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return crate::routes::parity::not_found(format!("APEX approval `{approval_id}`"))
        }
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let expected_status = if allow { "approved" } else { "rejected" };
    if !matches!(mirror.state.as_str(), "pending" | "approved")
        || (!allow && mirror.state != "pending")
    {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!("approval was already decided as `{}`", mirror.state),
        );
    }
    let session_id = mirror
        .body
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let session = match ledger.get(APEX_SESSIONS, session_id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return crate::api_error(
                StatusCode::CONFLICT,
                "the approval's APEX session is no longer available",
            )
        }
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let owner = crate::memory_owner_for_principal(&principal);
    let approvals = state.approval_repository.scoped_to(&owner);
    let mut tool_approval = match approvals.get_approval(&approval_id).await {
        Ok(Some(approval)) => approval,
        Ok(None) => {
            return crate::api_error(
                StatusCode::CONFLICT,
                "the linked Phoenix tool approval no longer exists",
            )
        }
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let expected_run = session
        .body
        .get("run_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if tool_approval.run_id != expected_run
        || tool_approval.thread_id.as_deref()
            != session.body.get("thread_id").and_then(Value::as_str)
    {
        return crate::api_error(
            StatusCode::CONFLICT,
            "the linked approval does not belong to this APEX session's run and thread",
        );
    }
    if mirror.state == "pending" {
        if tool_approval.state != "pending" {
            return crate::api_error(
                StatusCode::CONFLICT,
                format!(
                    "linked Phoenix approval is `{}` and cannot be decided again",
                    tool_approval.state
                ),
            );
        }
        tool_approval = match approvals
            .decide_tool_approval(
                &approval_id,
                allow,
                &owner,
                if request.note.trim().is_empty() {
                    None
                } else {
                    Some(request.note.trim())
                },
                None,
            )
            .await
        {
            Ok(approval) => approval,
            Err(error) => return crate::routes::parity::map_error(error),
        };
    } else if tool_approval.state != "approved" {
        return crate::api_error(
            StatusCode::CONFLICT,
            "APEX and Phoenix approval decisions do not agree",
        );
    }

    let (updated_mirror, journal_warning) = if mirror.state == "pending" {
        let now = chrono::Utc::now().timestamp();
        let mut mirror_body = mirror.body.clone();
        mirror_body["status"] = json!(expected_status);
        mirror_body["operator"] = json!(owner);
        mirror_body["decided_at"] = json!(now);
        if !request.note.trim().is_empty() {
            mirror_body["note"] = json!(request.note.trim());
        }
        let updated = match ledger
            .put(
                APEX_APPROVALS,
                &approval_id,
                expected_status,
                mirror_body,
                Some(mirror.version),
            )
            .await
        {
            Ok(record) => record,
            Err(error) => return crate::routes::parity::map_error(error),
        };
        let warning = ledger
            .append_event(
                APEX_APPROVALS,
                &approval_id,
                if allow {
                    "approval_approved"
                } else {
                    "approval_rejected"
                },
                json!({
                    "session_id": session_id, "operator": owner, "note": request.note,
                }),
            )
            .await
            .err()
            .map(|error| error.to_string());
        (updated, warning)
    } else {
        // An approved request may be retried to recover the small window where
        // Phoenix recorded the verdict but the APEX session projection did not.
        (mirror.clone(), None)
    };

    let (updated_session, resumed) = if allow {
        if tool_approval.consumed_at.is_none() {
            let agent = state.agent.clone().with_memory_owner(&owner);
            if let Err(error) = agent.resume_approved_call(parsed_id).await {
                return crate::api_error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    format!(
                        "approval was recorded, but the Phoenix run could not resume yet: {}",
                        error.public_message()
                    ),
                );
            }
        }
        let latest_session = match ledger.get(APEX_SESSIONS, session_id).await {
            Ok(Some(record)) => record,
            Ok(None) => {
                return crate::api_error(
                    StatusCode::CONFLICT,
                    "APEX session disappeared after approval",
                )
            }
            Err(error) => return crate::routes::parity::map_error(error),
        };
        let mut body = latest_session.body.clone();
        body["state"] = json!("active");
        body["dispatch_state"] = json!("running");
        body["blocked_reason"] = json!("");
        body["updated_at"] = json!(chrono::Utc::now().timestamp());
        match ledger
            .put(
                APEX_SESSIONS,
                session_id,
                "active",
                body,
                Some(latest_session.version),
            )
            .await
        {
            Ok(record) => (Some(record), true),
            Err(error) => return crate::routes::parity::map_error(error),
        }
    } else {
        (Some(session), false)
    };
    let _ = ledger
        .append_event(
            APEX_SESSIONS,
            session_id,
            "apex_approval_decided",
            json!({
                "approval_id": approval_id, "status": expected_status,
            }),
        )
        .await;
    Json(json!({
        "approval": apex_approval_json(&updated_mirror),
        "resumed": resumed,
        "session": updated_session.as_ref().map(apex_session_json),
        "journal_warning": journal_warning,
    }))
    .into_response()
}

async fn approve_apex_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path(approval_id): Path<String>,
    Json(request): Json<ApexApprovalDecisionRequest>,
) -> Response {
    decide_apex_approval(state, principal, approval_id, request, true).await
}

async fn reject_apex_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path(approval_id): Path<String>,
    Json(request): Json<ApexApprovalDecisionRequest>,
) -> Response {
    decide_apex_approval(state, principal, approval_id, request, false).await
}

#[derive(Debug, Deserialize)]
struct ApexScopeControlRequest {
    #[serde(default)]
    scope_key: Option<String>,
}

async fn pause_apex(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ApexScopeControlRequest>,
) -> Response {
    control_apex_scope(state, principal, body, "pause").await
}

async fn resume_apex(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ApexScopeControlRequest>,
) -> Response {
    control_apex_scope(state, principal, body, "resume").await
}

async fn stop_apex(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ApexScopeControlRequest>,
) -> Response {
    control_apex_scope(state, principal, body, "stop").await
}

async fn control_apex_scope(
    state: AppState,
    principal: Principal,
    body: ApexScopeControlRequest,
    action: &'static str,
) -> Response {
    if let Err(response) = require_apex_admin(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let scope_key = body
        .scope_key
        .filter(|key| !key.trim().is_empty())
        .unwrap_or_else(|| crate::memory_owner_for_principal(&principal));
    let records = match ledger.list(APEX_SESSIONS, None, 500).await {
        Ok(records) => records,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let mut sessions: Vec<_> = records
        .into_iter()
        .filter(|record| {
            record.body.get("scope_key").and_then(Value::as_str) == Some(scope_key.as_str())
                && !matches!(record.state.as_str(), "completed" | "failed" | "cancelled")
        })
        .collect();
    sessions.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    if sessions.is_empty() {
        return crate::routes::parity::not_found(format!(
            "active APEX session for scope `{scope_key}`"
        ));
    }
    if sessions.len() > 1 {
        return crate::api_error(StatusCode::CONFLICT, "more than one non-terminal APEX session is bound to this scope; control the session by id after resolving the duplicate");
    }
    let record = &sessions[0];
    let target = match action {
        "pause" | "stop" => "paused",
        "resume" => "active",
        _ => unreachable!("control action is fixed by the route"),
    };
    if record.state == target {
        let mut response = json!({"applied": false, "reason": format!("already {target}"), "session": apex_session_json(record)});
        if action == "stop" {
            response["note"] = json!("mission session paused; an in-flight Phoenix run is not interrupted by this control route");
        }
        return Json(response).into_response();
    }
    let allowed = match action {
        "pause" => record.state == "active" || record.state == "idle",
        "stop" => record.state == "active" || record.state == "idle",
        "resume" => record.state == "paused",
        _ => false,
    };
    if !allowed {
        return crate::api_error(
            StatusCode::CONFLICT,
            format!(
                "cannot {action} an APEX session in state `{}`",
                record.state
            ),
        );
    }
    let mut updated_body = record.body.clone();
    updated_body["state"] = json!(target);
    updated_body["updated_at"] = json!(chrono::Utc::now().timestamp());
    updated_body["control_reason"] = json!(match action {
        "pause" => "operator pause",
        "stop" => "operator stop",
        _ => "operator resume",
    });
    match ledger
        .put(
            APEX_SESSIONS,
            &record.record_id,
            target,
            updated_body,
            Some(record.version),
        )
        .await
    {
        Ok(updated) => {
            let _ = ledger
                .append_event(
                    APEX_SESSIONS,
                    &record.record_id,
                    "session_control_changed",
                    json!({
                        "action": action, "from": record.state, "to": target,
                    }),
                )
                .await;
            let mut response =
                json!({"applied": true, "reason": "", "session": apex_session_json(&updated)});
            if action == "stop" {
                response["note"] = json!("mission session paused; an in-flight Phoenix run is not interrupted by this control route");
            }
            Json(response).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

/// Run APEX invariants check.
async fn run_apex_invariants(State(state): State<AppState>) -> Response {
    let mut registry = phoenix_core::invariants::InvariantRegistry::new();

    // The failure taxonomy has to be complete: a class with no rule cannot be acted on.
    registry.register(phoenix_core::invariants::InvariantCheck::new(
        "core.failure.taxonomy",
        "every failure class has a rule and a name that reads back",
        || {
            let mut broken = Vec::new();
            for class in phoenix_core::NodeFailureClass::all() {
                if class.rule().trim().is_empty() {
                    broken.push(format!("{} has no rule", class.as_str()));
                }
                if phoenix_core::NodeFailureClass::parse(class.as_str()).is_none() {
                    broken.push(format!("{} does not read back", class.as_str()));
                }
            }
            if broken.is_empty() {
                Ok(())
            } else {
                Err(broken.join("; "))
            }
        },
    ));

    // Probe the selected primary engine rather than the removed SQLite migration list.
    let health = if state.config.database.engine != phoenix_config::DatabaseEngine::Surreal {
        Err("the runtime requires SurrealDB; there is no SQLite fallback".to_string())
    } else {
        state
            .database_health()
            .await
            .map_err(|error| error.public_message().to_string())
    };
    registry.register(phoenix_core::invariants::InvariantCheck::new(
        "storage.primary.ready",
        "the selected SurrealDB database answers and has its engine marker",
        move || health.clone(),
    ));

    // Two tools with one name would make the registry's choice of which one to run
    // depend on the order they were registered in. The names are taken now, because a
    // check outlives the request that asked for it.
    let tool_names: Vec<String> = state
        .tools
        .specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    registry.register(phoenix_core::invariants::InvariantCheck::new(
        "tools.registry.distinct",
        "every tool has its own name",
        move || {
            let mut seen = std::collections::BTreeSet::new();
            let mut duplicated = Vec::new();
            for name in &tool_names {
                if !seen.insert(name.clone()) {
                    duplicated.push(name.clone());
                }
            }
            if duplicated.is_empty() {
                Ok(())
            } else {
                Err(format!("the tools {} share a name", duplicated.join(", ")))
            }
        },
    ));

    let report = registry.check_all();
    let status = if report.healthy {
        StatusCode::OK
    } else {
        // The failure is loud on purpose: the caller asked whether the runtime is
        // sound and the answer is that it is not.
        StatusCode::SERVICE_UNAVAILABLE
    };
    let checks: Vec<Value> = report
        .results
        .iter()
        .map(|result| {
            json!({
                "id": result.name,
                "statement": "Phoenix runtime invariant check",
                "live": result.holds,
                "module": "Phoenix runtime",
                "symbol": result.name,
                "reason": result.reason,
                "probe_scope": "runtime_check",
                "runtime_enforcement_verified": false,
            })
        })
        .collect();
    (
        status,
        Json(json!({
            "schema": "phoenix.apex.invariants.v1",
            "declared": report.results.len(),
            "live": report.results.iter().filter(|item| item.holds).count(),
            "all_live": report.healthy,
            "probe_scope": "runtime_check",
            "runtime_enforcement_verified": false,
            "invariants": checks,
            "failures": report.failures,
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct ApexModeQuery {
    scope_key: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApexModeRequest {
    #[serde(default = "default_assist_profile")]
    profile: String,
    scope_key: Option<String>,
}

fn default_assist_profile() -> String {
    "assist".to_owned()
}

fn apex_mode_record_id(scope_key: &str) -> String {
    use sha2::Digest;
    format!(
        "mode_{}",
        hex::encode(sha2::Sha256::digest(scope_key.as_bytes()))
    )
}

fn apex_mode_digest(profile: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(
        format!("phoenix.apex.profile.v1:{profile}").as_bytes(),
    ))
}

async fn apex_mode_response(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    scope_key: &str,
    record: Option<&phoenix_storage_surrealdb::capability_ledger::LedgerRecord>,
    changed: bool,
    durable: Option<bool>,
    reason: &str,
) -> Result<Value, phoenix_core::PhoenixError> {
    let profile = record
        .and_then(|record| record.body.get("profile"))
        .and_then(Value::as_str)
        .unwrap_or("assist");
    let enabled = record
        .and_then(|record| record.body.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let now = chrono::Utc::now().timestamp();
    let active_session = ledger
        .list(APEX_SESSIONS, None, 500)
        .await?
        .into_iter()
        .filter(|session| session.body.get("scope_key").and_then(Value::as_str) == Some(scope_key))
        .find(|session| !matches!(session.state.as_str(), "completed" | "failed" | "cancelled"))
        .map(|session| apex_session_json(&session));
    Ok(json!({
        "enabled": enabled,
        // The persisted switch is operator intent. Phoenix's run admission
        // does not yet consult this value as an authority gate.
        "contract_enabled": false,
        "profile": profile,
        "scope_key": scope_key,
        "changed": changed,
        "contract_digest": apex_mode_digest(profile),
        "durable": durable,
        "reason": if !reason.is_empty() { reason } else if enabled { "mode intent is stored; runtime authority enforcement is not connected" } else { "" },
        "enabled_at": record.and_then(|record| record.body.get("enabled_at")).and_then(Value::as_i64),
        "updated_at": record.and_then(|record| record.body.get("updated_at")).and_then(Value::as_i64).or(Some(now).filter(|_| record.is_some())),
        "load_note": Value::Null,
        "load_error": Value::Null,
        "active_session": active_session,
    }))
}

/// Read the durable mode for this owner's scope. The default profile is assist
/// and the default mode is disabled.
async fn get_apex_mode(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ApexModeQuery>,
) -> Response {
    if let Err(response) = require_apex_read(&state, &principal) {
        return response;
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner = crate::memory_owner_for_principal(&principal);
    let scope_key = query
        .scope_key
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or(owner);
    if scope_key.len() > 512 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "scope_key must be at most 512 bytes",
        );
    }
    let record = match ledger
        .get(APEX_MODES, &apex_mode_record_id(&scope_key))
        .await
    {
        Ok(record) => record,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    match apex_mode_response(&ledger, &scope_key, record.as_ref(), false, None, "").await {
        Ok(mode) => Json(mode).into_response(),
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn change_apex_mode(
    state: AppState,
    principal: Principal,
    body: ApexModeRequest,
    enabled: bool,
) -> Response {
    if let Err(response) = require_apex_admin(&state, &principal) {
        return response;
    }
    if enabled && !matches!(body.profile.as_str(), "assist" | "autonomous" | "apex_max") {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "profile must be assist, autonomous, or apex_max when enabling APEX",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner = crate::memory_owner_for_principal(&principal);
    let scope_key = body
        .scope_key
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or(owner);
    if scope_key.len() > 512 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "scope_key must be at most 512 bytes",
        );
    }
    let record_id = apex_mode_record_id(&scope_key);
    let record = match ledger.get(APEX_MODES, &record_id).await {
        Ok(record) => record,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let previous_enabled = record
        .as_ref()
        .and_then(|r| r.body.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let previous_profile = record
        .as_ref()
        .and_then(|r| r.body.get("profile"))
        .and_then(Value::as_str)
        .unwrap_or("assist");
    let next_profile = if enabled {
        body.profile.as_str()
    } else {
        previous_profile
    };
    let changed = enabled != previous_enabled || (enabled && next_profile != previous_profile);
    if !changed {
        return match apex_mode_response(
            &ledger,
            &scope_key,
            record.as_ref(),
            false,
            None,
            "already in the requested mode",
        )
        .await
        {
            Ok(mode) => Json(mode).into_response(),
            Err(error) => crate::routes::parity::map_error(error),
        };
    }
    let now = chrono::Utc::now().timestamp();
    let body = json!({
        "scope_key": scope_key,
        "enabled": enabled,
        "profile": next_profile,
        "contract_digest": apex_mode_digest(next_profile),
        "enabled_at": if enabled { json!(now) } else { record.as_ref().and_then(|r| r.body.get("enabled_at")).cloned().unwrap_or(Value::Null) },
        "updated_at": now,
    });
    let expected = record.as_ref().map(|r| r.version).unwrap_or(0);
    match ledger
        .put(
            APEX_MODES,
            &record_id,
            if enabled { "enabled" } else { "disabled" },
            body,
            Some(expected),
        )
        .await
    {
        Ok(updated) => {
            let journal_warning = ledger
                .append_event(
                    APEX_MODES,
                    &record_id,
                    if enabled {
                        "mode_enabled"
                    } else {
                        "mode_disabled"
                    },
                    json!({"profile": next_profile, "scope_key": scope_key}),
                )
                .await
                .err()
                .map(|error| error.to_string());
            match apex_mode_response(&ledger, &scope_key, Some(&updated), true, Some(true), "")
                .await
            {
                Ok(mut mode) => {
                    mode["journal_warning"] = json!(journal_warning);
                    Json(mode).into_response()
                }
                Err(error) => crate::routes::parity::map_error(error),
            }
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn enable_apex_mode(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ApexModeRequest>,
) -> Response {
    change_apex_mode(state, principal, body, true).await
}

async fn disable_apex_mode(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<ApexModeRequest>,
) -> Response {
    change_apex_mode(state, principal, body, false).await
}

#[cfg(test)]
mod dispatch_recovery_tests {
    use super::starting_dispatch_is_stale;
    use phoenix_storage_surrealdb::capability_ledger::LedgerRecord;
    use serde_json::json;

    fn starting_record(updated_at: i64) -> LedgerRecord {
        LedgerRecord {
            collection: "apex_session".into(),
            record_id: "apex-test".into(),
            owner_id: "owner-test".into(),
            state: "active".into(),
            version: 1,
            body: json!({"dispatch_state": "starting", "updated_at": updated_at}),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn only_stale_starting_dispatches_are_fenced() {
        let now = 10_000;
        assert!(!starting_dispatch_is_stale(&starting_record(now - 59), now));
        assert!(starting_dispatch_is_stale(&starting_record(now - 60), now));
        assert!(!starting_dispatch_is_stale(&starting_record(now + 10), now));
        let mut missing_timestamp = starting_record(now - 100);
        missing_timestamp
            .body
            .as_object_mut()
            .unwrap()
            .remove("updated_at");
        assert!(!starting_dispatch_is_stale(&missing_timestamp, now));
    }
}

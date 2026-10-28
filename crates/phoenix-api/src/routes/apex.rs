//! The APEX control surface, and the enterprise's deterministic evaluators.
//!
//! The plane is a singleton: there is one autonomy contract, one emergency stop and
//! one read-only status projection per installation, so the state lives here and not
//! in a request. The enterprise endpoints are evaluators: they take the DAG, the RFC,
//! the blackboard, the treasury or the attestation as given and answer the question
//! about it. They change nothing.

use std::sync::{LazyLock, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use phoenix_orchestrator::apex::{
    AgentFactory, AutonomyContract, ControlPlane, DecisionCandidate, LockRegistry, Refusal,
    SubjectState,
};
use phoenix_orchestrator::enterprise;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The one control plane.
static PLANE: LazyLock<Mutex<ControlPlane>> = LazyLock::new(|| Mutex::new(ControlPlane::default()));

/// The one lock registry.
static LOCKS: LazyLock<Mutex<LockRegistry>> = LazyLock::new(|| Mutex::new(LockRegistry::new()));

/// The one agent factory.
static FACTORY: LazyLock<Mutex<AgentFactory>> = LazyLock::new(|| Mutex::new(AgentFactory::new()));

/// SurrealDB session record.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionRecord {
    /// Phoenix's identifier.
    pub record_id: String,
    /// The principal (owner) of the session.
    pub principal: String,
    /// The capabilities the session needs.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// The state the session is in (e.g. active, completed, failed).
    #[serde(default)]
    pub state: String,
    /// When the session was created.
    pub created_at: String,
    /// When the session expires.
    pub expires_at: Option<String>,
}

/// The APEX and enterprise routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/apex/status", get(status))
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
        .route("/api/apex/invariants", get(run_apex_invariants))
        .route("/api/apex/mode{}", get(get_apex_mode))
        .route("/api/enterprise/hierarchy", get(the_hierarchy))
        .route("/api/enterprise/dag/validate", post(validate_dag))
        .route("/api/enterprise/rfc/verdict", post(rfc_verdict))
        .route(
            "/api/enterprise/blackboard/consensus",
            post(blackboard_consensus),
        )
        .route("/api/enterprise/treasury/simulate", post(treasury_simulate))
        .route("/api/enterprise/release/attest", post(release_attest))
}

/// The read-only status projection.
async fn status() -> Response {
    let plane = PLANE.lock().unwrap();
    Json(json!({ "data": plane.status() })).into_response()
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

/// The body of a session creation request.
#[derive(Debug, Deserialize)]
pub struct CreateSessionRequest {
    /// The principal (owner) of the session.
    pub principal: String,
    /// The capabilities the session needs.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// The state the session is in (e.g. active, completed, failed).
    #[serde(default)]
    pub state: String,
    /// When the session was created.
    pub created_at: String,
    /// When the session expires.
    pub expires_at: Option<String>,
}

/// Create a new session.
async fn create_session(Json(body): Json<CreateSessionRequest>) -> Response {
    let session = SessionRecord {
        record_id: format!("session-{}", chrono::Utc::now().timestamp_millis()),
        principal: body.principal,
        capabilities: body.capabilities,
        state: body.state,
        created_at: body.created_at,
        expires_at: body.expires_at,
    };
    Json(json!({ "data": session })).into_response()
}

/// List all sessions.
async fn list_sessions(State(state): State<AppState>) -> Response {
    Json(json!({ "data": [] })).into_response()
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

    // A migration is identified by its name, so two migrations with one name would
    // mean the second never ran.
    registry.register(phoenix_core::invariants::InvariantCheck::new(
        "storage.migrations.distinct",
        "every migration has its own name",
        || {
            let names = phoenix_storage::store::migration_names();
            let mut seen = std::collections::BTreeSet::new();
            let mut duplicated = Vec::new();
            for name in names {
                if !seen.insert(name) {
                    duplicated.push(name.to_string());
                }
            }
            if duplicated.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "the migrations {} share a name",
                    duplicated.join(", ")
                ))
            }
        },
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
    (status, Json(json!({"data": report.to_json()}))).into_response()
}

/// Get the current APEX mode.
async fn get_apex_mode(State(state): State<AppState>) -> Response {
    let mode = "off"; // Default mode; in a full implementation this would query the orchestrator
    Json(json!({ "data": mode })).into_response()
}

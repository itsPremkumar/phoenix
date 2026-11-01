//! Control-plane routes for the JCode-inspired feature set.
//!
//! These endpoints expose the SurrealDB-backed repositories for plan evolution,
//! goal assessment, scopes, worktrees, session snapshots, provider diagnostics,
//! run recovery and background/overnight runs. They are intentionally thin: the
//! logic lives in the repositories and the orchestrator lifecycle hooks.
//!
//! Every handler fail-closes when the selected database engine did not supply a
//! backend (the SQLite compatibility path keeps these `None`), answering `503`
//! rather than silently fabricating state in the wrong store.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::{
    assessment::AssessmentIteration, overnight::RunBudget, overnight::RunControlState,
    plan_evolution::PlanChangeSet, provider_diagnostics::FailureClass,
    run_recovery::RecoveryStatus, scope::ScopeViolation, worktree::ChangedFileInput,
    worktree::WorktreeStatus,
};

use crate::AppState;

/// Build the control-plane router.
pub fn router() -> Router<AppState> {
    Router::new()
        // ---- plan evolution (area 1) ----
        .route(
            "/api/control/plans/{goal_id}/revisions",
            post(propose_revision).get(list_revisions),
        )
        .route(
            "/api/control/plans/revisions/{revision_id}/apply",
            post(apply_revision),
        )
        .route("/api/control/plans/{goal_id}/history", get(plan_history))
        // ---- assessment / hill climbing (area 2) ----
        .route(
            "/api/control/goals/{goal_id}/assessment",
            put(set_assessment).get(get_assessment),
        )
        .route(
            "/api/control/goals/{goal_id}/assessment/iterations",
            post(record_iteration).get(list_iterations),
        )
        // ---- scopes (area 3) ----
        .route(
            "/api/control/scopes/{scope_id}/grants",
            post(grant_scope).get(list_grants),
        )
        .route(
            "/api/control/scopes/{scope_id}/check/path",
            post(check_path),
        )
        .route(
            "/api/control/scopes/{scope_id}/check/external",
            post(check_external),
        )
        // ---- worktrees (area 4) ----
        .route("/api/control/worktrees", post(provision_worktree))
        .route("/api/control/worktrees/{scope_id}", get(list_worktrees))
        .route(
            "/api/control/worktrees/{worktree_id}/changes",
            post(record_worktree_changes),
        )
        .route(
            "/api/control/worktrees/{worktree_id}/integrate",
            post(integrate_worktree),
        )
        // ---- session snapshots + imports (area 5) ----
        .route(
            "/api/control/sessions/{session_id}/snapshots",
            post(save_snapshot).get(list_snapshots),
        )
        .route(
            "/api/control/sessions/{session_id}/snapshots/current",
            get(current_snapshot),
        )
        .route("/api/control/imports", post(record_import))
        .route(
            "/api/control/imports/{import_id}/resolve",
            post(resolve_import),
        )
        // ---- provider diagnostics + routing (area 6) ----
        .route(
            "/api/control/providers/diagnostics",
            post(record_diagnostic),
        )
        .route("/api/control/providers/routes", post(set_route))
        .route("/api/control/providers/routes/{capability}", get(get_route))
        .route(
            "/api/control/providers/{provider}/recent",
            get(recent_diagnostics),
        )
        // ---- run recovery (area 7) ----
        .route(
            "/api/control/runs/{run_id}/recovery",
            post(begin_recovery).get(get_recovery),
        )
        .route(
            "/api/control/recovery/{recovery_id}/status",
            post(set_recovery_status),
        )
        .route(
            "/api/control/runs/{run_id}/ambiguous",
            post(record_ambiguous),
        )
        .route(
            "/api/control/ambiguous/{outcome_id}/resolve",
            post(resolve_ambiguous),
        )
        // ---- background / overnight (area 8) ----
        .route(
            "/api/control/runs/{run_id}/background",
            post(register_background),
        )
        .route(
            "/api/control/background/{background_run_id}/state",
            post(set_background_state),
        )
        .route(
            "/api/control/background/{background_run_id}/progress",
            post(report_progress).get(list_progress),
        )
        .route(
            "/api/control/background/{background_run_id}",
            get(get_background),
        )
}

// ----------------------------------------------------------------- requests

#[derive(Debug, Deserialize)]
pub struct ProposeRevisionBody {
    #[serde(default)]
    pub parent_revision_id: Option<String>,
    pub changes: PlanChangeSet,
}

#[derive(Debug, Deserialize)]
pub struct SetAssessmentBody {
    pub metric: String,
    pub direction: String,
    pub baseline: f64,
    pub target: f64,
    pub stop_rule: String,
}

#[derive(Debug, Deserialize)]
pub struct RecordIterationBody {
    pub baseline: f64,
    pub target: f64,
    pub evidence: String,
    pub action: String,
    pub measured: f64,
}

#[derive(Debug, Deserialize)]
pub struct GrantScopeBody {
    pub kind: String,
    pub target: String,
    pub access: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CheckScopeBody {
    pub path: String,
    pub access: String,
}

#[derive(Debug, Deserialize)]
pub struct ProvisionWorktreeBody {
    pub scope_id: String,
    pub base_branch: String,
    pub branch: String,
    pub path: String,
    #[serde(default)]
    pub assignee: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RecordWorktreeChangesBody {
    pub changes: Vec<ChangedFileInput>,
}

#[derive(Debug, Deserialize)]
pub struct IntegrateWorktreeBody {
    pub outcome: String,
    pub summary: String,
}

#[derive(Debug, Deserialize)]
pub struct SaveSnapshotBody {
    #[serde(default)]
    pub goal_id: Option<String>,
    pub version: i64,
    pub state: String,
}

#[derive(Debug, Deserialize)]
pub struct RecordImportBody {
    pub adapter: String,
    #[serde(default)]
    pub external_id: Option<String>,
    pub normalized_state: String,
    #[serde(default)]
    pub findings: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ResolveImportBody {
    pub decision: String,
}

#[derive(Debug, Deserialize)]
pub struct DiagnosticBody {
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub failure_class: Option<String>,
    #[serde(default)]
    pub status: Option<i64>,
    #[serde(default)]
    pub latency_ms: i64,
    #[serde(default)]
    pub attempt: i64,
    #[serde(default)]
    pub recovered: bool,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetRouteBody {
    pub capability: String,
    pub providers: Vec<String>,
    pub max_attempts: i64,
}

#[derive(Debug, Deserialize)]
pub struct BeginRecoveryBody {
    #[serde(default)]
    pub checkpoint_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SetRecoveryStatusBody {
    pub status: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RecordAmbiguousBody {
    pub tool: String,
    pub call_id: String,
    pub observed: String,
}

#[derive(Debug, Deserialize)]
pub struct ResolveAmbiguousBody {
    pub resolution: String,
}

#[derive(Debug, Deserialize)]
pub struct RegisterBackgroundBody {
    #[serde(default)]
    pub goal_id: Option<String>,
    #[serde(default)]
    pub budget: Option<RunBudget>,
}

#[derive(Debug, Deserialize)]
pub struct SetBackgroundStateBody {
    pub state: String,
}

#[derive(Debug, Deserialize)]
pub struct ReportProgressBody {
    pub steps: i64,
    pub tokens: i64,
    pub cost_micros: i64,
    #[serde(default)]
    pub message: Option<String>,
}

// ----------------------------------------------------------------- helpers

fn unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": "this feature requires the SurrealDB engine"})),
    )
        .into_response()
}

fn api_err(error: PhoenixError) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": error.to_string()})),
    )
        .into_response()
}

// ----------------------------------------------------------------- area 1: plan evolution

async fn propose_revision(
    State(state): State<AppState>,
    Path(goal_id): Path<String>,
    Json(body): Json<ProposeRevisionBody>,
) -> Response {
    let repo = match state.plan_evolution_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .propose_revision(&goal_id, body.parent_revision_id.as_deref(), &body.changes)
        .await
    {
        Ok(revision) => (StatusCode::CREATED, Json(json!(revision))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn list_revisions(State(state): State<AppState>, Path(goal_id): Path<String>) -> Response {
    let repo = match state.plan_evolution_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.list_revisions(&goal_id, 200).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn apply_revision(
    State(state): State<AppState>,
    Path(revision_id): Path<String>,
) -> Response {
    let repo = match state.plan_evolution_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.apply_revision(&revision_id).await {
        Ok(revision) => Json(json!(revision)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn plan_history(State(state): State<AppState>, Path(goal_id): Path<String>) -> Response {
    let repo = match state.plan_evolution_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.history(&goal_id, 200).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

// ----------------------------------------------------------------- area 2: assessment

async fn set_assessment(
    State(state): State<AppState>,
    Path(goal_id): Path<String>,
    Json(body): Json<SetAssessmentBody>,
) -> Response {
    let repo = match state.assessment_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .upsert_assessment(
            &goal_id,
            &body.metric,
            &body.direction,
            body.baseline,
            body.target,
            &body.stop_rule,
        )
        .await
    {
        Ok(assessment) => Json(json!(assessment)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn get_assessment(State(state): State<AppState>, Path(goal_id): Path<String>) -> Response {
    let repo = match state.assessment_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.get_assessment(&goal_id).await {
        Ok(Some(assessment)) => Json(json!(assessment)).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no assessment"})),
        )
            .into_response(),
        Err(error) => api_err(error),
    }
}

async fn record_iteration(
    State(state): State<AppState>,
    Path(goal_id): Path<String>,
    Json(body): Json<RecordIterationBody>,
) -> Response {
    let repo = match state.assessment_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .record_iteration(
            &goal_id,
            body.baseline,
            body.target,
            &body.evidence,
            &body.action,
            body.measured,
        )
        .await
    {
        Ok(_iteration) => StatusCode::CREATED.into_response(),
        Err(error) => api_err(error),
    }
}

async fn list_iterations(State(state): State<AppState>, Path(goal_id): Path<String>) -> Response {
    let repo = match state.assessment_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.list_iterations(&goal_id, 200).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

// ----------------------------------------------------------------- area 3: scopes

async fn grant_scope(
    State(state): State<AppState>,
    Path(scope_id): Path<String>,
    Json(body): Json<GrantScopeBody>,
) -> Response {
    let repo = match state.scope_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .grant(
            &scope_id,
            &body.kind,
            &body.target,
            &body.access,
            body.note.as_deref(),
        )
        .await
    {
        Ok(grant) => (StatusCode::CREATED, Json(json!(grant))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn list_grants(State(state): State<AppState>, Path(scope_id): Path<String>) -> Response {
    let repo = match state.scope_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.list_grants(&scope_id).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn check_path(
    State(state): State<AppState>,
    Path(scope_id): Path<String>,
    Json(body): Json<CheckScopeBody>,
) -> Response {
    let repo = match state.scope_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.check_path(&scope_id, &body.path, &body.access).await {
        Ok(grant) => Json(json!(grant)).into_response(),
        Err(ScopeViolation { reason, .. }) => {
            (StatusCode::FORBIDDEN, Json(json!({"error": reason}))).into_response()
        }
    }
}

async fn check_external(
    State(state): State<AppState>,
    Path(scope_id): Path<String>,
    Json(body): Json<CheckScopeBody>,
) -> Response {
    let repo = match state.scope_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .check_external(&scope_id, &body.path, &body.access)
        .await
    {
        Ok(grant) => Json(json!(grant)).into_response(),
        Err(ScopeViolation { reason, .. }) => {
            (StatusCode::FORBIDDEN, Json(json!({"error": reason}))).into_response()
        }
    }
}

// ----------------------------------------------------------------- area 4: worktrees

async fn provision_worktree(
    State(state): State<AppState>,
    Json(body): Json<ProvisionWorktreeBody>,
) -> Response {
    let repo = match state.worktree_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .provision(
            &body.scope_id,
            &body.base_branch,
            &body.branch,
            &body.path,
            body.assignee.as_deref(),
        )
        .await
    {
        Ok(worktree) => (StatusCode::CREATED, Json(json!(worktree))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn list_worktrees(State(state): State<AppState>, Path(scope_id): Path<String>) -> Response {
    let repo = match state.worktree_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.list_worktrees(&scope_id).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn record_worktree_changes(
    State(state): State<AppState>,
    Path(worktree_id): Path<String>,
    Json(body): Json<RecordWorktreeChangesBody>,
) -> Response {
    let repo = match state.worktree_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.record_changes(&worktree_id, &body.changes).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn integrate_worktree(
    State(state): State<AppState>,
    Path(worktree_id): Path<String>,
    Json(body): Json<IntegrateWorktreeBody>,
) -> Response {
    let repo = match state.worktree_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .integrate(&worktree_id, &body.outcome, &body.summary)
        .await
    {
        Ok(report) => Json(json!(report)).into_response(),
        Err(error) => api_err(error),
    }
}

// ----------------------------------------------------------------- area 5: snapshots + imports

async fn save_snapshot(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Json(body): Json<SaveSnapshotBody>,
) -> Response {
    let repo = match state.session_snapshot_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .save_snapshot(
            &session_id,
            body.goal_id.as_deref(),
            body.version,
            &body.state,
        )
        .await
    {
        Ok(snapshot) => (StatusCode::CREATED, Json(json!(snapshot))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn list_snapshots(State(state): State<AppState>, Path(session_id): Path<String>) -> Response {
    let repo = match state.session_snapshot_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.list_snapshots(&session_id, 100).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn current_snapshot(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> Response {
    let repo = match state.session_snapshot_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.current_snapshot(&session_id).await {
        Ok(Some(snapshot)) => Json(json!(snapshot)).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({"error": "no snapshot"}))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn record_import(
    State(state): State<AppState>,
    Json(body): Json<RecordImportBody>,
) -> Response {
    let repo = match state.session_snapshot_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .record_import(
            &body.adapter,
            body.external_id.as_deref(),
            &body.normalized_state,
            &body.findings,
        )
        .await
    {
        Ok(import) => (StatusCode::CREATED, Json(json!(import))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn resolve_import(
    State(state): State<AppState>,
    Path(import_id): Path<String>,
    Json(body): Json<ResolveImportBody>,
) -> Response {
    let repo = match state.session_snapshot_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.resolve_import(&import_id, &body.decision).await {
        Ok(import) => Json(json!(import)).into_response(),
        Err(error) => api_err(error),
    }
}

// ----------------------------------------------------------------- area 6: provider diagnostics

async fn record_diagnostic(
    State(state): State<AppState>,
    Json(body): Json<DiagnosticBody>,
) -> Response {
    let repo = match state.provider_diagnostics_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    let failure = body.failure_class.as_deref().map(FailureClass::from_str);
    match repo
        .record(
            &body.provider,
            &body.model,
            failure,
            body.status,
            body.latency_ms,
            body.attempt,
            body.recovered,
            body.detail.as_deref(),
        )
        .await
    {
        Ok(diag) => (StatusCode::CREATED, Json(json!(diag))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn set_route(State(state): State<AppState>, Json(body): Json<SetRouteBody>) -> Response {
    let repo = match state.provider_diagnostics_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .set_route(&body.capability, &body.providers, body.max_attempts)
        .await
    {
        Ok(route) => Json(json!(route)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn get_route(State(state): State<AppState>, Path(capability): Path<String>) -> Response {
    let repo = match state.provider_diagnostics_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.get_route(&capability).await {
        Ok(Some(route)) => Json(json!(route)).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({"error": "no route"}))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn recent_diagnostics(
    State(state): State<AppState>,
    Path(provider): Path<String>,
) -> Response {
    let repo = match state.provider_diagnostics_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.recent(&provider, 100).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

// ----------------------------------------------------------------- area 7: run recovery

async fn begin_recovery(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<BeginRecoveryBody>,
) -> Response {
    let repo = match state.run_recovery_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.begin(&run_id, body.checkpoint_id.as_deref()).await {
        Ok(recovery) => (StatusCode::CREATED, Json(json!(recovery))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn get_recovery(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    let repo = match state.run_recovery_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.latest(&run_id).await {
        Ok(Some(recovery)) => Json(json!(recovery)).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({"error": "no recovery"}))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn set_recovery_status(
    State(state): State<AppState>,
    Path(recovery_id): Path<String>,
    Json(body): Json<SetRecoveryStatusBody>,
) -> Response {
    let repo = match state.run_recovery_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    let status = RecoveryStatus::from_str(&body.status);
    match repo
        .set_status(&recovery_id, status, body.note.as_deref())
        .await
    {
        Ok(recovery) => Json(json!(recovery)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn record_ambiguous(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<RecordAmbiguousBody>,
) -> Response {
    let repo = match state.run_recovery_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo
        .record_ambiguous(&run_id, &body.tool, &body.call_id, &body.observed)
        .await
    {
        Ok(outcome) => (StatusCode::CREATED, Json(json!(outcome))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn resolve_ambiguous(
    State(state): State<AppState>,
    Path(outcome_id): Path<String>,
    Json(body): Json<ResolveAmbiguousBody>,
) -> Response {
    let repo = match state.run_recovery_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.resolve_ambiguous(&outcome_id, &body.resolution).await {
        Ok(outcome) => Json(json!(outcome)).into_response(),
        Err(error) => api_err(error),
    }
}

// ----------------------------------------------------------------- area 8: background / overnight

async fn register_background(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(body): Json<RegisterBackgroundBody>,
) -> Response {
    let repo = match state.overnight_run_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    let budget = body.budget.unwrap_or_default();
    match repo
        .register(&run_id, body.goal_id.as_deref(), &budget)
        .await
    {
        Ok(background) => (StatusCode::CREATED, Json(json!(background))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn set_background_state(
    State(state): State<AppState>,
    Path(background_run_id): Path<String>,
    Json(body): Json<SetBackgroundStateBody>,
) -> Response {
    let repo = match state.overnight_run_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    let state_enum = RunControlState::from_str(&body.state);
    match repo.set_state(&background_run_id, state_enum).await {
        Ok(background) => Json(json!(background)).into_response(),
        Err(error) => api_err(error),
    }
}

async fn report_progress(
    State(state): State<AppState>,
    Path(background_run_id): Path<String>,
    Json(body): Json<ReportProgressBody>,
) -> Response {
    let repo = match state.overnight_run_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    // Enforce budgets before accepting progress; a breach flips the run to a
    // terminal state the client can observe.
    if let Ok(Some(RunControlState::BudgetExceeded)) = repo.enforce_budget(&background_run_id).await
    {
        let _ = repo
            .set_state(&background_run_id, RunControlState::BudgetExceeded)
            .await;
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "budget exceeded"})),
        )
            .into_response();
    }
    match repo
        .report_progress(
            &background_run_id,
            body.steps,
            body.tokens,
            body.cost_micros,
            body.message.as_deref(),
        )
        .await
    {
        Ok(report) => (StatusCode::CREATED, Json(json!(report))).into_response(),
        Err(error) => api_err(error),
    }
}

async fn get_background(
    State(state): State<AppState>,
    Path(background_run_id): Path<String>,
) -> Response {
    let repo = match state.overnight_run_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.get(&background_run_id).await {
        Ok(Some(background)) => Json(json!(background)).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no background run"})),
        )
            .into_response(),
        Err(error) => api_err(error),
    }
}

async fn list_progress(
    State(state): State<AppState>,
    Path(background_run_id): Path<String>,
) -> Response {
    let repo = match state.overnight_run_repository {
        Some(repo) => repo,
        None => return unavailable(),
    };
    match repo.progress(&background_run_id, 200).await {
        Ok(rows) => Json(json!(rows)).into_response(),
        Err(error) => api_err(error),
    }
}

#[allow(dead_code)]
fn _assert_imports(
    _: Arc<dyn phoenix_storage_surrealdb::PlanEvolutionRepository>,
    _: AssessmentIteration,
    _: WorktreeStatus,
) {
}

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_evolution::{
    build_dataset, CandidateRegistry, DatasetSource, DecisionActor, EvolutionConfig,
    EvolutionError, EvolutionService, EvolutionTarget, TargetKind,
};
use phoenix_skills::default_skill_dirs;

use phoenix_api_kernel::{memory_owner_for_principal, phoenix_error, AppState};
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource, Role};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/evolution",
            get(list_experiments).post(start_evolution),
        )
        .route("/api/evolution/targets", get(list_targets))
        .route("/api/evolution/config", get(get_config))
        .route(
            "/api/evolution/generations/summary",
            get(get_generations_summary),
        )
        .route("/api/evolution/versions", get(list_versions))
        .route("/api/evolution/{experiment_id}", get(get_experiment))
        .route(
            "/api/evolution/{experiment_id}/candidates",
            get(list_candidates),
        )
        .route(
            "/api/evolution/{experiment_id}/evaluations",
            get(list_evaluations),
        )
        .route("/api/evolution/{experiment_id}/report", get(export_report))
        .route(
            "/api/evolution/{experiment_id}/approve",
            post(approve_candidate),
        )
        .route(
            "/api/evolution/{experiment_id}/reject",
            post(reject_candidate),
        )
        .route(
            "/api/evolution/{experiment_id}/promote",
            post(promote_candidate),
        )
        .route(
            "/api/evolution/{experiment_id}/rollback",
            post(rollback_target),
        )
}

#[derive(Debug, Deserialize)]
pub struct StartEvolution {
    pub target_kind: String,
    pub target_name: String,
    #[serde(default)]
    pub dataset_source: Option<String>,
    #[serde(default)]
    pub dataset_json: Option<String>,
    #[serde(default)]
    pub eval_model: Option<String>,
    #[serde(default)]
    pub optimizer_model: Option<String>,
    #[serde(default)]
    pub iterations: Option<usize>,
    #[serde(default)]
    pub population_size: Option<usize>,
    #[serde(default)]
    pub baseline: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The decision bodies deliberately have no `decided_by` field. The reviewer is
/// always the authenticated principal. Serde ignores unknown fields, so a
/// legacy client that still sends `decided_by` keeps working - its value is
/// simply never read.
#[derive(Debug, Deserialize)]
pub struct ApproveBody {
    #[serde(default)]
    pub candidate_id: Option<String>,
    /// The live version the caller observed; a stale value is refused.
    #[serde(default)]
    pub expected_version: Option<i64>,
    /// The candidate digest the caller reviewed; changed content is refused.
    #[serde(default)]
    pub candidate_digest: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RejectBody {
    #[serde(default)]
    pub candidate_id: Option<String>,
    /// The live version the caller observed; a stale value is refused.
    #[serde(default)]
    pub expected_version: Option<i64>,
    /// The candidate digest the caller reviewed; changed content is refused.
    #[serde(default)]
    pub candidate_digest: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PromoteBody {
    #[serde(default)]
    pub candidate_id: Option<String>,
    /// The live version the caller observed; a stale value is refused.
    #[serde(default)]
    pub expected_version: Option<i64>,
    /// The candidate digest the caller reviewed; changed content is refused.
    #[serde(default)]
    pub candidate_digest: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RollbackBody {
    #[serde(default)]
    pub version: Option<i64>,
    #[serde(default)]
    pub reason: Option<String>,
}

fn skill_dirs() -> Vec<std::path::PathBuf> {
    let root = std::env::current_dir().ok();
    default_skill_dirs(root.as_deref())
}

fn repository_for(
    state: &AppState,
    principal: &Principal,
) -> Arc<dyn phoenix_storage_surrealdb::EvolutionRepository> {
    state
        .evolution_repository
        .scoped_to(&memory_owner_for_principal(principal))
}

fn service(state: &AppState, principal: &Principal) -> EvolutionService {
    let config = EvolutionConfig::from(&state.config.evolution);
    let registry = CandidateRegistry::new(repository_for(state, principal));
    EvolutionService::new(registry, config, Some(state.models.clone()))
}

/// The evolution-approval permission: a decision is a governed approval write.
const REVIEW_PERMISSION: Permission = Permission::new(Resource::Approvals, Action::Write);

/// Derive the reviewer from the authenticated principal and the RBAC policy.
///
/// The request body is never consulted for the actor. The role is the
/// highest-privilege role the principal holds, and the same role is what the
/// permission check runs against, so the audit record states the authority the
/// decision actually used.
fn reviewer(policy: &RbacPolicy, principal: &Principal) -> Result<DecisionActor, Response> {
    if !policy.allows(principal, REVIEW_PERMISSION) {
        return Err(api_error(
            StatusCode::FORBIDDEN,
            format!(
                "reviewing an evolution decision requires the `{REVIEW_PERMISSION}` permission"
            ),
        ));
    }
    let role = Role::ALL
        .iter()
        .copied()
        .find(|role| principal.has_role(*role))
        .ok_or_else(|| {
            api_error(
                StatusCode::FORBIDDEN,
                "reviewing an evolution decision requires an authenticated role",
            )
        })?;
    Ok(DecisionActor::new(principal.id.to_string(), role))
}

/// Truthful HTTP status for a failed evolution decision.
///
/// The decision routes used to answer every service error with 409, which
/// reported "conflict" for a missing experiment, a malformed request or a
/// storage outage. Each error class now maps to what actually happened.
fn evolution_error_response(error: EvolutionError) -> Response {
    let status = match &error {
        EvolutionError::TargetNotFound(_) => StatusCode::NOT_FOUND,
        EvolutionError::StaleBaseline { .. }
        | EvolutionError::DecisionConflict(_)
        | EvolutionError::InvalidTransition(_)
        | EvolutionError::TargetBusy { .. } => StatusCode::CONFLICT,
        EvolutionError::InvalidCandidate(_)
        | EvolutionError::Constraint { .. }
        | EvolutionError::Regression { .. }
        | EvolutionError::Config(_)
        | EvolutionError::PathTraversal(_) => StatusCode::BAD_REQUEST,
        EvolutionError::PolicyViolation(_) => StatusCode::FORBIDDEN,
        EvolutionError::BudgetExhausted(_) => StatusCode::TOO_MANY_REQUESTS,
        EvolutionError::Provider(_) => StatusCode::BAD_GATEWAY,
        EvolutionError::Cancelled | EvolutionError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(status, error.to_string())
}

fn run_config(state: &AppState, body: &StartEvolution) -> Result<EvolutionConfig, String> {
    let mut config = EvolutionConfig::from(&state.config.evolution);
    if let Some(model) = body
        .eval_model
        .as_ref()
        .filter(|model| !model.trim().is_empty())
    {
        config.eval_model = model.clone();
    }
    if let Some(model) = body
        .optimizer_model
        .as_ref()
        .filter(|model| !model.trim().is_empty())
    {
        config.optimizer_model = model.clone();
    }
    if let Some(iterations) = body.iterations {
        config.iterations = iterations.clamp(1, 1_000);
    }
    if let Some(population) = body.population_size {
        config.population_size = population.clamp(1, 64);
    }
    if config.eval_model.trim().is_empty() {
        config.eval_model = state.config.default_model.clone().unwrap_or_default();
    }
    if config.optimizer_model.trim().is_empty() {
        config.optimizer_model = config.eval_model.clone();
    }
    config
        .validate()
        .map_err(|error| error.to_string())
        .map(|_| config)
}

fn baseline_text(
    body: &StartEvolution,
    baseline: Option<&str>,
) -> Result<(EvolutionTarget, String), String> {
    let kind = TargetKind::parse(body.target_kind.trim())
        .ok_or_else(|| format!("unknown target kind `{}`", body.target_kind))?;
    let target = EvolutionTarget::new(kind, body.target_name.trim().to_string());
    if target.name.is_empty() {
        return Err("the target name must not be empty".into());
    }
    let text = match kind {
        TargetKind::Skill => {
            phoenix_evolution::skill::validate_skill_name(&target.name)
                .map_err(|error| error.to_string())?;
            let document = phoenix_evolution::skill::find_skill(&target.name, None)
                .map_err(|error| error.to_string())?;
            document.body
        }
        TargetKind::Prompt | TargetKind::ToolDescription => baseline
            .map(str::to_string)
            .ok_or_else(|| "a prompt or tool-description target needs a baseline".to_string())?,
    };
    if text.trim().is_empty() {
        return Err("the target's current text is empty".into());
    }
    Ok((target, text))
}

async fn list_targets(_state: State<AppState>) -> Response {
    let mut targets: Vec<Value> = Vec::new();
    for dir in skill_dirs() {
        if !dir.is_dir() {
            continue;
        }
        let mut stack = vec![dir];
        let mut visited = 0usize;
        while let Some(current) = stack.pop() {
            visited += 1;
            if visited > 5_000 {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&current) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.file_name().and_then(|name| name.to_str()) != Some("SKILL.md") {
                    continue;
                }
                if let Ok(document) = phoenix_evolution::skill::SkillDocument::load(&path) {
                    targets.push(json!({
                        "kind": "skill",
                        "name": document.name,
                        "description": document.description,
                        "path": path.to_string_lossy(),
                    }));
                }
            }
        }
    }
    targets.sort_by(|left, right| {
        left.get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .cmp(
                right
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )
    });
    Json(json!({"data": targets})).into_response()
}

async fn get_config(State(state): State<AppState>) -> Response {
    let config = &state.config.evolution;
    Json(json!({
        "iterations": config.iterations,
        "population_size": config.population_size,
        "max_skill_size": config.max_skill_size,
        "max_tool_desc_size": config.max_tool_desc_size,
        "max_growth": config.max_growth,
        "eval_dataset_size": config.eval_dataset_size,
        "train_ratio": config.train_ratio,
        "val_ratio": config.val_ratio,
        "holdout_ratio": config.holdout_ratio,
        "min_improvement": config.min_improvement,
        "max_regression": config.max_regression,
        "iteration_timeout_secs": config.iteration_timeout_secs,
        "run_timeout_secs": config.run_timeout_secs,
        "max_retries": config.max_retries,
        "max_concurrent_jobs": config.max_concurrent_jobs,
        "max_tokens": config.max_tokens,
        "max_cost_micros": config.max_cost_micros,
        "require_approval": config.require_approval,
        "allow_session_history": config.allow_session_history,
    }))
    .into_response()
}

/// Real generation counts from the evolution registry/scheduler. The plugin
/// router has no host state, so this API surface exposes the same numbers.
async fn get_generations_summary(State(state): State<AppState>, principal: Principal) -> Response {
    const EXPERIMENT_LIMIT: usize = 200;
    match service(&state, &principal)
        .generations_summary(EXPERIMENT_LIMIT)
        .await
    {
        Ok(summary) => Json(json!({
            "active_candidates": summary.active_candidates,
            "promoted_variants": summary.promoted_variants,
            "running_jobs": summary.running_jobs,
            "max_concurrent_jobs": summary.max_concurrent_jobs,
        }))
        .into_response(),
        Err(error) => api_error(
            StatusCode::BAD_GATEWAY,
            format!("the evolution registry could not be read: {error}"),
        ),
    }
}

async fn list_experiments(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
    principal: Principal,
) -> Response {
    let rows = repository_for(&state, &principal)
        .list_evolution_experiments(
            query.kind.as_deref(),
            query.target.as_deref(),
            query.limit.unwrap_or(50),
        )
        .await
        .unwrap_or_default();
    let data: Vec<Value> = rows.iter().map(experiment_json).collect();
    Json(json!({"data": data})).into_response()
}

fn experiment_json(row: &phoenix_storage_surrealdb::evolution::EvolutionExperimentRow) -> Value {
    json!({
        "id": row.id,
        "target_kind": row.target_kind,
        "target_name": row.target_name,
        "status": row.status,
        "stage": row.stage,
        "iteration": row.iteration,
        "baseline_score": row.baseline_score,
        "best_score": row.best_score,
        "error": row.error,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

async fn get_experiment(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
) -> Response {
    match repository_for(&state, &principal)
        .get_evolution_experiment(&experiment_id)
        .await
    {
        Ok(Some(row)) => Json(experiment_json(&row)).into_response(),
        Ok(None) => api_error(
            StatusCode::NOT_FOUND,
            &format!("there is no experiment `{experiment_id}`"),
        ),
        Err(error) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("could not read the experiment: {error}"),
        ),
    }
}

async fn list_candidates(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
) -> Response {
    let rows = repository_for(&state, &principal)
        .list_evolution_candidates(&experiment_id)
        .await
        .unwrap_or_default();
    let data: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "iteration": row.iteration,
                "target_kind": row.target_kind,
                "target_name": row.target_name,
                "body": row.body,
                "parent_id": row.parent_id,
                "state": row.state,
                "composite": row.composite,
                "constraints": serde_json::from_str::<Value>(&row.constraints_json)
                    .unwrap_or(Value::Array(Vec::new())),
                "rejection_reason": row.rejection_reason,
                "rationale": row.rationale,
                "created_at": row.created_at,
            })
        })
        .collect();
    Json(json!({"data": data})).into_response()
}

async fn list_evaluations(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
) -> Response {
    let rows = repository_for(&state, &principal)
        .list_evolution_evaluations(&experiment_id)
        .await
        .unwrap_or_default();
    let data: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "candidate_id": row.candidate_id,
                "dataset_name": row.dataset_name,
                "split": row.split,
                "examples": row.examples,
                "score": row.score,
                "metrics": serde_json::from_str::<Value>(&row.metrics_json)
                    .unwrap_or(Value::Object(Default::default())),
                "created_at": row.created_at,
            })
        })
        .collect();
    Json(json!({"data": data})).into_response()
}

async fn export_report(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
) -> Response {
    let repository = repository_for(&state, &principal);
    let Some(experiment) = repository
        .get_evolution_experiment(&experiment_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(
            StatusCode::NOT_FOUND,
            &format!("there is no experiment `{experiment_id}`"),
        );
    };
    let candidates = repository
        .list_evolution_candidates(&experiment_id)
        .await
        .unwrap_or_default();
    let evaluations = repository
        .list_evolution_evaluations(&experiment_id)
        .await
        .unwrap_or_default();
    let decisions = repository
        .list_evolution_decisions(&experiment_id)
        .await
        .unwrap_or_default();
    let report = json!({
        "experiment": experiment_json(&experiment),
        "candidates": candidates.iter().map(|row| json!({
            "id": row.id,
            "iteration": row.iteration,
            "state": row.state,
            "composite": row.composite,
            "rejection_reason": row.rejection_reason,
            "rationale": row.rationale,
        })).collect::<Vec<_>>(),
        "evaluations": evaluations.iter().map(|row| json!({
            "id": row.id,
            "candidate_id": row.candidate_id,
            "split": row.split,
            "examples": row.examples,
            "score": row.score,
        })).collect::<Vec<_>>(),
        "decisions": decisions.iter().map(|row| json!({
            "candidate_id": row.candidate_id,
            "decision": row.decision,
            "reason": row.reason,
            "decided_by": row.decided_by,
            "created_at": row.created_at,
        })).collect::<Vec<_>>(),
    });
    Json(report).into_response()
}

async fn start_evolution(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<StartEvolution>,
) -> Response {
    let config = match run_config(&state, &body) {
        Ok(config) => config,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let (target, baseline) = match baseline_text(&body, body.baseline.as_deref()) {
        Ok(pair) => pair,
        Err(message) => return api_error(StatusCode::BAD_REQUEST, &message),
    };
    let source = match body
        .dataset_source
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("synthetic")
    {
        "synthetic" => DatasetSource::Synthetic,
        "golden" => DatasetSource::Golden,
        "session_history" => DatasetSource::SessionHistory,
        other => {
            return api_error(
                StatusCode::BAD_REQUEST,
                &format!("unknown dataset source `{other}`"),
            );
        }
    };

    if let Err(error) = build_dataset(
        &config,
        source,
        &baseline,
        body.dataset_json.as_deref(),
        Vec::new(),
    ) {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }

    let service = EvolutionService::new(
        CandidateRegistry::new(repository_for(&state, &principal)),
        config,
        Some(state.models.clone()),
    );
    let experiment_id = format!("exp_{}", phoenix_core::EventId::new().simple());
    let outcome = match service
        .start(
            &target,
            &baseline,
            source,
            body.dataset_json.as_deref(),
            Vec::new(),
            &experiment_id,
        )
        .await
    {
        Ok(outcome) => outcome,
        Err(error @ EvolutionError::BudgetExhausted(_)) => {
            return phoenix_error(error.into());
        }
        Err(error @ EvolutionError::TargetBusy { .. }) => {
            return api_error(StatusCode::CONFLICT, &error.to_string());
        }
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("the evolution run failed: {error}"),
            );
        }
    };

    Json(json!({
        "experiment_id": experiment_id,
        "stage": outcome.stage.as_str(),
        "iterations": outcome.iterations,
        "baseline_score": outcome.baseline_score,
        "best_score": outcome.best_score,
        "improved": outcome.improved(),
        "promotion": outcome.promotion,
        "candidates": outcome.candidates.iter().map(|candidate| json!({
            "id": candidate.id,
            "iteration": candidate.iteration,
            "state": candidate.state.as_str(),
            "composite": candidate.composite,
            "rejection_reason": candidate.rejection_reason,
            "rationale": candidate.rationale,
        })).collect::<Vec<_>>(),
        "error": outcome.error,
        "duration_ms": outcome.duration_ms,
    }))
    .into_response()
}

async fn approve_candidate(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
    Json(body): Json<ApproveBody>,
) -> Response {
    let actor = match reviewer(state.auth.policy(), &principal) {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    match service(&state, &principal)
        .approve(
            &experiment_id,
            body.candidate_id.as_deref(),
            &actor,
            body.reason.as_deref(),
            body.expected_version,
            body.candidate_digest.as_deref(),
        )
        .await
    {
        Ok(result) => Json(json!({
            "experiment_id": experiment_id,
            "candidate_id": result.candidate_id,
            "state": "approved",
            "decided_by": result.decided_by,
            "candidate_digest": result.candidate_digest,
        }))
        .into_response(),
        Err(error) => evolution_error_response(error),
    }
}

async fn reject_candidate(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
    Json(body): Json<RejectBody>,
) -> Response {
    let actor = match reviewer(state.auth.policy(), &principal) {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    match service(&state, &principal)
        .reject(
            &experiment_id,
            body.candidate_id.as_deref(),
            &actor,
            body.reason.as_deref(),
            body.expected_version,
            body.candidate_digest.as_deref(),
        )
        .await
    {
        Ok(result) => Json(json!({
            "experiment_id": experiment_id,
            "candidate_id": result.candidate_id,
            "state": "rejected",
            "decided_by": result.decided_by,
            "candidate_digest": result.candidate_digest,
        }))
        .into_response(),
        Err(error) => evolution_error_response(error),
    }
}

async fn promote_candidate(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
    Json(body): Json<PromoteBody>,
) -> Response {
    let actor = match reviewer(state.auth.policy(), &principal) {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    match service(&state, &principal)
        .promote(
            &experiment_id,
            body.candidate_id.as_deref(),
            &actor,
            body.reason.as_deref(),
            body.expected_version,
            body.candidate_digest.as_deref(),
        )
        .await
    {
        Ok(result) => Json(json!({
            "experiment_id": experiment_id,
            "candidate_id": result.candidate_id,
            "target": result.target.key(),
            "version": result.version,
            "state": "promoted",
            "decided_by": result.decided_by,
            "candidate_digest": result.candidate_digest,
        }))
        .into_response(),
        Err(error) => evolution_error_response(error),
    }
}

async fn rollback_target(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
    Json(body): Json<RollbackBody>,
) -> Response {
    let actor = match reviewer(state.auth.policy(), &principal) {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    match service(&state, &principal)
        .rollback(&experiment_id, body.version, &actor, body.reason.as_deref())
        .await
    {
        Ok(result) => Json(json!({
            "experiment_id": experiment_id,
            "target": result.target.key(),
            "version": result.version,
            "state": "rolled_back",
            "decided_by": result.decided_by,
        }))
        .into_response(),
        Err(error) => evolution_error_response(error),
    }
}

async fn list_versions(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
    principal: Principal,
) -> Response {
    let Some(kind) = query.kind.as_deref() else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the `kind` query parameter is required",
        );
    };
    let Some(name) = query.target.as_deref() else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the `target` query parameter is required",
        );
    };
    let Some(kind) = TargetKind::parse(kind) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            &format!("unknown target kind `{kind}`"),
        );
    };
    let target = EvolutionTarget::new(kind, name.to_string());
    let registry = CandidateRegistry::new(repository_for(&state, &principal));
    match registry.versions(&target).await {
        Ok(versions) => {
            let data: Vec<Value> = versions
                .iter()
                .map(|version| {
                    json!({
                        "version": version.version,
                        "live": version.live,
                        "source_candidate_id": version.source_candidate_id,
                        "created_at": version.created_at,
                    })
                })
                .collect();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("could not read the versions: {error}"),
        ),
    }
}

use phoenix_api_kernel::api_error_json as api_error;

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_security::identity::{PrincipalKind, UserId};
    use std::collections::BTreeSet;

    fn principal_with(role: Role) -> Principal {
        Principal {
            id: UserId::new(),
            kind: PrincipalKind::Session,
            email: Some("reviewer@example.com".into()),
            display_name: None,
            roles: BTreeSet::from([role]),
            scopes: BTreeSet::new(),
            token_id: None,
        }
    }

    #[test]
    fn a_viewer_cannot_review_an_evolution_decision() {
        let response = reviewer(&RbacPolicy::default_policy(), &principal_with(Role::Viewer))
            .err()
            .expect("a viewer must not review");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn an_anonymous_principal_cannot_review_an_evolution_decision() {
        let response = reviewer(&RbacPolicy::default_policy(), &Principal::anonymous())
            .err()
            .expect("an anonymous principal must not review");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn an_operator_can_review_an_evolution_decision() {
        let actor = reviewer(
            &RbacPolicy::default_policy(),
            &principal_with(Role::Operator),
        )
        .ok()
        .expect("an operator holds the approval permission");
        assert_eq!(actor.role, Role::Operator);
    }

    #[test]
    fn the_highest_held_role_is_recorded() {
        let mut principal = principal_with(Role::Viewer);
        principal.roles.insert(Role::Admin);
        let actor = reviewer(&RbacPolicy::default_policy(), &principal)
            .ok()
            .expect("an admin holds the approval permission");
        assert_eq!(actor.role, Role::Admin);
    }

    #[test]
    fn a_body_supplied_actor_is_ignored() {
        // Legacy clients may still send `decided_by`; serde drops it and no
        // struct field exposes it, so it can never reach the decision record.
        let approve: ApproveBody = serde_json::from_value(
            json!({"candidate_id": "cand-1", "expected_version": 3, "decided_by": "attacker"}),
        )
        .expect("unknown fields are ignored");
        assert_eq!(approve.candidate_id.as_deref(), Some("cand-1"));
        assert_eq!(approve.expected_version, Some(3));
        let promote: PromoteBody =
            serde_json::from_value(json!({"decided_by": "attacker"})).expect("body parses");
        assert!(promote.candidate_id.is_none());
        assert!(promote.expected_version.is_none());
        let rollback: RollbackBody =
            serde_json::from_value(json!({"decided_by": "attacker"})).expect("body parses");
        assert!(rollback.version.is_none());
        let reject: RejectBody = serde_json::from_value(
            json!({"candidate_id": "cand-2", "reason": "regressed", "decided_by": "attacker"}),
        )
        .expect("body parses");
        assert_eq!(reject.candidate_id.as_deref(), Some("cand-2"));
        assert_eq!(reject.reason.as_deref(), Some("regressed"));

        let actor = reviewer(
            &RbacPolicy::default_policy(),
            &principal_with(Role::Operator),
        )
        .ok()
        .expect("the reviewer comes from the principal");
        assert!(!actor.id.contains("attacker"));
        assert_eq!(actor.role, Role::Operator);
    }

    #[test]
    fn decision_errors_map_to_truthful_statuses() {
        let cases = [
            (
                EvolutionError::TargetNotFound("experiment".into()),
                StatusCode::NOT_FOUND,
            ),
            (
                EvolutionError::StaleBaseline {
                    expected: 1,
                    actual: 2,
                },
                StatusCode::CONFLICT,
            ),
            (
                EvolutionError::DecisionConflict("the candidate moved".into()),
                StatusCode::CONFLICT,
            ),
            (
                EvolutionError::InvalidTransition("already promoted".into()),
                StatusCode::CONFLICT,
            ),
            (
                EvolutionError::InvalidCandidate("every candidate was rejected".into()),
                StatusCode::BAD_REQUEST,
            ),
            (
                EvolutionError::Constraint {
                    constraint: "size".into(),
                    message: "too large".into(),
                },
                StatusCode::BAD_REQUEST,
            ),
            (
                EvolutionError::Storage("the store is unreachable".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
            (EvolutionError::Cancelled, StatusCode::INTERNAL_SERVER_ERROR),
            (
                EvolutionError::PolicyViolation("automatic promotion is not permitted".into()),
                StatusCode::FORBIDDEN,
            ),
            (
                EvolutionError::BudgetExhausted("the run spent its budget".into()),
                StatusCode::TOO_MANY_REQUESTS,
            ),
        ];
        for (error, expected) in cases {
            let label = error.to_string();
            assert_eq!(
                evolution_error_response(error).status(),
                expected,
                "{label}"
            );
        }
    }
}

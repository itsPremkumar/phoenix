//! The evolution routes: launching, observing, approving and rolling back self-evolution runs.
//!
//! The routes are deliberately thin. The workflow lives in `phoenix-evolution`'s service,
//! which the command line uses too, so the two front ends cannot disagree about what a
//! promotion requires.
//!
//! Two rules hold at the HTTP boundary:
//!
//! 1. **Nothing is promoted implicitly.** `POST /api/evolution/{id}/promote` refuses unless
//!    the candidate was approved and the promotion gate still accepts it.
//! 2. **A run never touches the live artifact.** A candidate is text; it becomes live only
//!    through the promote route, and the previous version is always kept so it can be rolled
//!    back.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_evolution::{
    build_dataset, CandidateRegistry, DatasetSource, EvolutionConfig, EvolutionService,
    EvolutionTarget, TargetKind,
};
use phoenix_skills::default_skill_dirs;

use crate::{memory_owner_for_principal, AppState};
use phoenix_security::identity::Principal;

/// The evolution routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/evolution",
            get(list_experiments).post(start_evolution),
        )
        .route("/api/evolution/targets", get(list_targets))
        .route("/api/evolution/config", get(get_config))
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
            "/api/evolution/{experiment_id}/promote",
            post(promote_candidate),
        )
        .route(
            "/api/evolution/{experiment_id}/rollback",
            post(rollback_target),
        )
}

/// Body of `POST /api/evolution`.
#[derive(Debug, Deserialize)]
pub struct StartEvolution {
    /// What to optimise: `skill`, `prompt` or `tool_description`.
    pub target_kind: String,
    /// The artifact's name. For a skill this is the skill's name.
    pub target_name: String,
    /// Where the evaluation examples come from: `synthetic`, `golden` or `session_history`.
    #[serde(default)]
    pub dataset_source: Option<String>,
    /// A JSON array of golden examples, used when the source is `golden`.
    #[serde(default)]
    pub dataset_json: Option<String>,
    /// The model that evaluates the candidate.
    #[serde(default)]
    pub eval_model: Option<String>,
    /// The model that generates candidates.
    #[serde(default)]
    pub optimizer_model: Option<String>,
    /// How many iterations to run. Bounded by the configured maximum.
    #[serde(default)]
    pub iterations: Option<usize>,
    /// How many candidates to generate per iteration. Bounded by the configured maximum.
    #[serde(default)]
    pub population_size: Option<usize>,
    /// The current text of the target.
    ///
    /// A skill is read from disk and does not need this. A prompt or a tool description has no
    /// canonical file, so the caller supplies the current text here.
    #[serde(default)]
    pub baseline: Option<String>,
}

/// Query of `GET /api/evolution`.
#[derive(Debug, Deserialize)]
pub struct ListQuery {
    /// The target kind to filter by.
    #[serde(default)]
    pub kind: Option<String>,
    /// The target name to filter by.
    #[serde(default)]
    pub target: Option<String>,
    /// How many records to return.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Body of `POST /api/evolution/{experiment_id}/approve`.
#[derive(Debug, Deserialize)]
pub struct ApproveBody {
    /// The candidate to approve. The best candidate is used when this is absent.
    #[serde(default)]
    pub candidate_id: Option<String>,
    /// Who made the decision.
    #[serde(default)]
    pub decided_by: Option<String>,
    /// A note recorded with the decision.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Body of `POST /api/evolution/{experiment_id}/promote`.
#[derive(Debug, Deserialize)]
pub struct PromoteBody {
    /// The candidate to promote. The approved candidate is used when this is absent.
    #[serde(default)]
    pub candidate_id: Option<String>,
    /// Who authorised the promotion.
    #[serde(default)]
    pub decided_by: Option<String>,
    /// A note recorded with the decision.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Body of `POST /api/evolution/{experiment_id}/rollback`.
#[derive(Debug, Deserialize)]
pub struct RollbackBody {
    /// The version to restore. The previous version is used when this is absent.
    #[serde(default)]
    pub version: Option<i64>,
    /// Who authorised the rollback.
    #[serde(default)]
    pub decided_by: Option<String>,
    /// A note recorded with the decision.
    #[serde(default)]
    pub reason: Option<String>,
}

/// The skill roots an evolution run may read from.
///
/// The current directory is the workspace, so the routes see the same skills the agent sees.
fn skill_dirs() -> Vec<std::path::PathBuf> {
    let root = std::env::current_dir().ok();
    default_skill_dirs(root.as_deref())
}

/// The service for this request.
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
    // The provider layer is shared with the agent runtime, so a run uses the same configured
    // cloud or local models, the same circuit breaker and the same usage accounting.
    EvolutionService::new(registry, config, Some(state.models.clone()))
}

/// The engine's configuration for this run, with the request's overrides applied.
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

/// Read the baseline text of a target.
///
/// A skill is read from disk. A prompt or a tool description is supplied by the caller in the
/// request, because Phoenix does not own a single canonical file for either.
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
            // The skill name is validated before it reaches the filesystem.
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

/// `GET /api/evolution/targets` — the artifacts that can be optimised.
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

/// `GET /api/evolution/config` — the configured bounds.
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

/// `GET /api/evolution` — the experiment history.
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

/// The JSON shape of an experiment.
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

/// `GET /api/evolution/{experiment_id}` — one experiment's state.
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

/// `GET /api/evolution/{experiment_id}/candidates` — the candidates a run produced.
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

/// `GET /api/evolution/{experiment_id}/evaluations` — the scores a run earned.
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

/// `GET /api/evolution/{experiment_id}/report` — the exportable JSON report.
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

/// `POST /api/evolution` — start a run.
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

    // The dataset is built once up front so a malformed golden set is refused before the
    // run starts.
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

/// `POST /api/evolution/{experiment_id}/approve` — approve a candidate.
async fn approve_candidate(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
    Json(body): Json<ApproveBody>,
) -> Response {
    let decided_by = body.decided_by.clone().unwrap_or_else(|| "operator".into());
    match service(&state, &principal)
        .approve(
            &experiment_id,
            body.candidate_id.as_deref(),
            &decided_by,
            body.reason.as_deref(),
        )
        .await
    {
        Ok(result) => Json(json!({
            "experiment_id": experiment_id,
            "candidate_id": result.candidate_id,
            "state": "approved",
            "decided_by": result.decided_by,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::CONFLICT, &error.to_string()),
    }
}

/// `POST /api/evolution/{experiment_id}/promote` — promote an approved candidate.
async fn promote_candidate(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
    Json(body): Json<PromoteBody>,
) -> Response {
    let decided_by = body.decided_by.clone().unwrap_or_else(|| "operator".into());
    match service(&state, &principal)
        .promote(
            &experiment_id,
            body.candidate_id.as_deref(),
            &decided_by,
            body.reason.as_deref(),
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
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::CONFLICT, &error.to_string()),
    }
}

/// `POST /api/evolution/{experiment_id}/rollback` — restore a previous version.
async fn rollback_target(
    State(state): State<AppState>,
    Path(experiment_id): Path<String>,
    principal: Principal,
    Json(body): Json<RollbackBody>,
) -> Response {
    let decided_by = body.decided_by.clone().unwrap_or_else(|| "operator".into());
    match service(&state, &principal)
        .rollback(
            &experiment_id,
            body.version,
            &decided_by,
            body.reason.as_deref(),
        )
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
        Err(error) => api_error(StatusCode::CONFLICT, &error.to_string()),
    }
}

/// `GET /api/evolution/versions` — the version history of a target.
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

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

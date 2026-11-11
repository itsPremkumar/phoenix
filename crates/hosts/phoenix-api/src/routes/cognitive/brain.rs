//! The workspace directive routes: the brain files and the proposals that change them.
//!
//! The files themselves are documents on disk. These routes report what the agent sees,
//! seed the templates, and carry the review queue for a proposed change. A proposal is
//! never applied without an explicit decision — the same rule the skill library follows.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_memory::brain::safety::WriteOptions;
use phoenix_storage_surrealdb::NewBrainProposal;

use crate::AppState;

/// The directive routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/brain/files", get(list_files))
        .route("/api/brain/files/{name}", get(get_file).put(put_file))
        .route("/api/brain/seed", post(seed))
        .route("/api/brain/backups/{name}", get(list_backups))
        .route(
            "/api/brain/proposals",
            get(list_proposals).post(create_proposal),
        )
        .route(
            "/api/brain/proposals/{proposal_id}/approve",
            post(approve_proposal),
        )
        .route(
            "/api/brain/proposals/{proposal_id}/reject",
            post(reject_proposal),
        )
}

/// The query of `GET /api/brain/proposals`.
#[derive(Debug, Deserialize)]
pub struct ProposalsQuery {
    #[serde(default)]
    pub status: Option<String>,
}

/// The body of `POST /api/brain/proposals`.
#[derive(Debug, Deserialize)]
pub struct CreateProposal {
    /// `brain_file`, `skill`, `command` or `tool`.
    pub target_kind: String,
    pub target_name: String,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub diff: Option<String>,
    pub rationale: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
}

/// The body of `PUT /api/brain/files/{name}`.
#[derive(Debug, Deserialize)]
pub struct PutFile {
    pub content: String,
    /// Confirm that removing content is intended. A brain file is append-only by
    /// default: a shrinking write needs an explicit statement.
    #[serde(default)]
    pub cleanup_intent: bool,
}

/// The brain directory, resolved from the configuration.
fn brain_root(state: &AppState) -> std::path::PathBuf {
    phoenix_memory::brain::resolve_root(&state.config.brain.root)
}

/// The directive files the agent sees.
async fn list_files(State(state): State<AppState>) -> Response {
    let root = brain_root(&state);
    let context = phoenix_memory::brain::discover(
        &root,
        &state.config.brain.core_files,
        &state.config.brain.contextual_files,
    );
    let known = state.store.list_brain_files().await.unwrap_or_default();
    let files: Vec<serde_json::Value> = context
        .files
        .iter()
        .map(|file| {
            let record = known
                .iter()
                .find(|entry| entry.name.eq_ignore_ascii_case(&file.name));
            json!({
                "name": file.name,
                "role": file.role.as_str(),
                "owns": file.owns,
                "bytes": file.bytes,
                "digest": record.map(|entry| entry.digest.clone()),
                "updated_at": record.map(|entry| entry.updated_at.clone()),
            })
        })
        .collect();
    Json(json!({
        "enabled": state.config.brain.enabled,
        "root": root.display().to_string(),
        "files": files,
        "missing": context.missing,
        "core_files": state.config.brain.core_files,
        "contextual_files": state.config.brain.contextual_files,
    }))
    .into_response()
}

/// One directive file.
async fn get_file(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let root = brain_root(&state);
    match phoenix_memory::brain::load_brain_file(&root, &name) {
        Ok(content) => Json(json!({
            "name": name,
            "content": content,
            "bytes": content.len(),
            "digest": phoenix_memory::brain::content_digest(&content),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// Write a directive file.
///
/// The write goes through the safety rules: a shrinking write is refused unless the
/// caller says it is intended, and a backup is taken first.
async fn put_file(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<PutFile>,
) -> Response {
    let root = brain_root(&state);
    let options = WriteOptions {
        cleanup_intent: body.cleanup_intent,
        ..WriteOptions::default()
    };
    match phoenix_memory::brain::safety::write_brain_file(&root, &name, &body.content, options) {
        Ok(outcome) => {
            let role = if state
                .config
                .brain
                .core_files
                .iter()
                .any(|entry| entry.eq_ignore_ascii_case(&name))
            {
                "core"
            } else {
                "contextual"
            };
            let _ = state
                .store
                .upsert_brain_file(
                    &outcome.name,
                    role,
                    None,
                    &outcome.digest,
                    outcome.bytes,
                    outcome
                        .backup
                        .as_ref()
                        .map(|backup| backup.path.to_string_lossy().to_string())
                        .as_deref(),
                )
                .await;
            Json(json!({
                "name": outcome.name,
                "bytes": outcome.bytes,
                "digest": outcome.digest,
                "shrank": outcome.shrank,
                "backup": outcome.backup.map(|backup| json!({
                    "path": backup.path.display().to_string(),
                    "created_at": backup.created_at,
                    "bytes": backup.bytes,
                })),
            }))
            .into_response()
        }
        Err(error) => {
            let status = match error {
                phoenix_memory::brain::SafetyError::ShrinkRefused { .. } => StatusCode::CONFLICT,
                phoenix_memory::brain::SafetyError::InvalidName(_) => StatusCode::BAD_REQUEST,
                _ => StatusCode::BAD_REQUEST,
            };
            (status, Json(json!({"error": error.to_string()}))).into_response()
        }
    }
}

/// Write the brain templates into the directory, without overwriting anything.
async fn seed(State(state): State<AppState>) -> Response {
    let root = brain_root(&state);
    match phoenix_memory::brain::seed_templates(&root) {
        Ok(report) => Json(json!({
            "root": root.display().to_string(),
            "created": report.created,
            "preserved": report.preserved,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// The backups of a directive file.
async fn list_backups(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let root = brain_root(&state);
    let backups = phoenix_memory::brain::safety::list_backups(&root, &name);
    Json(json!({
        "name": name,
        "backups": backups.iter().map(|backup| json!({
            "path": backup.path.display().to_string(),
            "created_at": backup.created_at,
            "bytes": backup.bytes,
        })).collect::<Vec<_>>(),
    }))
    .into_response()
}

/// The proposal queue.
async fn list_proposals(
    State(state): State<AppState>,
    Query(query): Query<ProposalsQuery>,
) -> Response {
    let proposals = state
        .store
        .list_brain_proposals(query.status.as_deref(), 200)
        .await
        .unwrap_or_default();
    Json(json!({
        "proposals": proposals.iter().map(|proposal| json!({
            "id": proposal.id,
            "target_kind": proposal.target_kind,
            "target_name": proposal.target_name,
            "content": proposal.content,
            "diff": proposal.diff,
            "rationale": proposal.rationale,
            "evidence_refs": proposal.evidence_refs,
            "confidence": proposal.confidence,
            "status": proposal.status,
            "created_at": proposal.created_at,
            "decided_at": proposal.decided_at,
            "decided_by": proposal.decided_by,
        })).collect::<Vec<_>>(),
        "count": proposals.len(),
    }))
    .into_response()
}

/// File a proposal to change a directive file.
async fn create_proposal(
    State(state): State<AppState>,
    Json(body): Json<CreateProposal>,
) -> Response {
    let proposal = match state
        .store
        .create_brain_proposal(NewBrainProposal {
            target_kind: body.target_kind,
            target_name: body.target_name,
            content: body.content,
            diff: body.diff,
            rationale: body.rationale,
            evidence_refs: body.evidence_refs,
            confidence: body.confidence.unwrap_or(0.5),
            ..NewBrainProposal::default()
        })
        .await
    {
        Ok(proposal) => proposal,
        Err(error) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    (
        StatusCode::CREATED,
        Json(json!({"id": proposal.id, "status": proposal.status})),
    )
        .into_response()
}

/// Approve a proposal.
async fn approve_proposal(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
) -> Response {
    decide(state, proposal_id, "approved").await
}

/// Reject a proposal.
async fn reject_proposal(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
) -> Response {
    decide(state, proposal_id, "rejected").await
}

/// Record a decision on a proposal.
async fn decide(state: AppState, proposal_id: String, decision: &str) -> Response {
    match state
        .store
        .decide_brain_proposal(&proposal_id, decision, None)
        .await
    {
        Ok(proposal) => Json(json!({
            "id": proposal.id,
            "status": proposal.status,
            "decided_at": proposal.decided_at,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::CONFLICT,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

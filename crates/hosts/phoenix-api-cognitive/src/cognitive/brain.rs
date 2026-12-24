use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_memory::brain::safety::WriteOptions;
use phoenix_memory::epistemics::CallerConfidence;
use phoenix_storage_surrealdb::NewBrainProposal;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/brain/files", get(list_files))
        .route("/api/brain/files/{name}", get(get_file).put(put_file))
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

#[derive(Debug, Deserialize)]
pub struct ProposalsQuery {
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateProposal {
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

#[derive(Debug, Deserialize)]
pub struct PutFile {
    pub content: String,
    #[serde(default)]
    pub cleanup_intent: bool,
}

fn brain_root(state: &AppState) -> std::path::PathBuf {
    phoenix_memory::brain::resolve_root(&state.config.brain.root)
}

/// A brain-file write is only a success when both the bytes and their
/// metadata landed. This body never reports the write as cleanly complete.
fn metadata_failure_body(name: &str, digest: &str, detail: &str) -> serde_json::Value {
    json!({
        "error": "brain file was written but its metadata could not be persisted",
        "metadata_persisted": false,
        "name": name,
        "digest": digest,
        "detail": detail,
    })
}

async fn list_files(State(state): State<AppState>) -> Response {
    let root = brain_root(&state);
    let context = phoenix_memory::brain::discover(
        &root,
        &state.config.brain.core_files,
        &state.config.brain.contextual_files,
    );
    let known = match state.store.list_brain_files().await {
        Ok(rows) => rows,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            )
        }
    };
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
        Err(error) => {
            // A bad name is a 400 and I/O/decoding failures are 500 Ã¢â‚¬â€ only a
            // genuinely missing file is 404. Treating everything as 404 hid
            // storage failures as "file not found".
            let status = match error {
                phoenix_memory::brain::BrainError::NotFound(_) => StatusCode::NOT_FOUND,
                phoenix_memory::brain::BrainError::InvalidName(_)
                | phoenix_memory::brain::BrainError::TooLarge(_)
                | phoenix_memory::brain::BrainError::NotUtf8(_) => StatusCode::BAD_REQUEST,
                phoenix_memory::brain::BrainError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (status, Json(json!({"error": error.to_string()}))).into_response()
        }
    }
}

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
            let metadata = state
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
            match metadata {
                Ok(_) => Json(json!({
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
                .into_response(),
                Err(error) => {
                    // The file reached disk, but claiming an unqualified
                    // success would hide a failed metadata write. Log it
                    // visibly and return an honest, non-success response.
                    tracing::error!(
                        name = %outcome.name,
                        digest = %outcome.digest,
                        error = %error,
                        "brain file written but its metadata could not be persisted"
                    );
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(metadata_failure_body(
                            &outcome.name,
                            &outcome.digest,
                            &error.public_message(),
                        )),
                    )
                        .into_response()
                }
            }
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

async fn list_proposals(
    State(state): State<AppState>,
    Query(query): Query<ProposalsQuery>,
) -> Response {
    let proposals = match state
        .store
        .list_brain_proposals(query.status.as_deref(), 200)
        .await
    {
        Ok(rows) => rows,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.to_string(),
            )
        }
    };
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

/// DL-05: build the create response from the caller's honesty envelope. An
/// omitted confidence stays `null` with an explicit basis; it is never
/// replaced by a neutral 0.5 and presented as a measured score.
fn created_proposal_body(id: &str, status: &str, honest: CallerConfidence) -> serde_json::Value {
    json!({
        "id": id,
        "status": status,
        "confidence": honest.value,
        "confidence_basis": honest.basis,
    })
}

async fn create_proposal(
    State(state): State<AppState>,
    Json(body): Json<CreateProposal>,
) -> Response {
    let honest = CallerConfidence::from_option(body.confidence);
    let proposal = match state
        .store
        .create_brain_proposal(NewBrainProposal {
            target_kind: body.target_kind,
            target_name: body.target_name,
            content: body.content,
            diff: body.diff,
            rationale: body.rationale,
            evidence_refs: body.evidence_refs,
            confidence: honest.value,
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
        Json(created_proposal_body(
            &proposal.id,
            &proposal.status,
            honest,
        )),
    )
        .into_response()
}

async fn approve_proposal(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
) -> Response {
    decide(state, proposal_id, "approved").await
}

async fn reject_proposal(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
) -> Response {
    decide(state, proposal_id, "rejected").await
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// DL-05 regression: a caller-omitted confidence is `null` with an
    /// explicit basis, never a fabricated neutral 0.5 shown as measured.
    #[test]
    fn an_omitted_confidence_is_null_with_an_explicit_basis() {
        let body = created_proposal_body("p-1", "pending", CallerConfidence::from_option(None));
        assert_eq!(body["confidence"], serde_json::Value::Null);
        assert_eq!(body["confidence_basis"], json!("caller_omitted"));
    }

    /// DL-05 regression: a caller-supplied confidence is preserved exactly
    /// and labelled as supplied.
    #[test]
    fn a_supplied_confidence_is_preserved_with_an_explicit_basis() {
        let body =
            created_proposal_body("p-1", "pending", CallerConfidence::from_option(Some(0.7)));
        assert_eq!(body["confidence"], json!(0.7));
        assert_eq!(body["confidence_basis"], json!("caller_supplied"));
    }

    /// A failed metadata write must never be reported as a clean success.
    #[test]
    fn a_failed_metadata_write_is_disclosed_as_a_failure() {
        let body = metadata_failure_body("MEMORY.md", "abc123", "database unavailable");
        assert_eq!(body["metadata_persisted"], json!(false));
        assert_eq!(body["name"], json!("MEMORY.md"));
        assert_eq!(body["digest"], json!("abc123"));
        assert_eq!(body["detail"], json!("database unavailable"));
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("could not be persisted"),
            "the response must not claim a clean write: {body}"
        );
        assert!(body.get("bytes").is_none(), "no success-only fields leaked");
    }
}

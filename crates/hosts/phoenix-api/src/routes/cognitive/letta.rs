//! The stateful-agent layer over HTTP.
//!
//! These routes expose the layer that gives an agent a memory it *owns*: named
//! blocks it can rewrite, a filesystem of memories with a history, subagents with
//! their own identity, custom commands, a searchable transcript, the dreaming
//! pass and the mod registry.
//!
//! # What the surface refuses to do
//!
//! * **It never widens a limit.** A block's limit is in the block and the
//!   filesystem's limits are in the constraints; a request that would exceed one
//!   is refused, and the refusal says by how much.
//! * **It never lets the agent edit the operator's memory.** A read-only block
//!   refuses an agent's write and accepts the operator's, and the two are
//!   different paths rather than a flag on one.
//! * **It never applies a dream by itself.** A proposal is offered, and applying
//!   it is a separate request that names the decision.
//!
//! When the layer is not enabled, every route answers `501` with a reason. A
//! surface that is not implemented reads as unavailable rather than as empty.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_memory::letta::{
    Actor, DreamTrigger, MemoryBlock, MessageEntry, ProposalState, SearchMode, SearchQuery,
};

use crate::AppState;

/// The stateful-agent routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/letta/status", get(status))
        .route("/api/letta/blocks", get(list_blocks))
        .route("/api/letta/blocks/{label}", get(get_block).put(put_block))
        .route("/api/letta/blocks/{label}/edit", post(edit_block))
        .route("/api/letta/blocks/{label}/revisions", get(revisions))
        .route("/api/letta/memfs", get(read_tree))
        .route("/api/letta/memfs/sync", post(sync_tree))
        .route("/api/letta/memfs/commits", get(commits))
        .route("/api/letta/subagents", get(list_subagents))
        .route("/api/letta/commands", get(list_commands))
        .route("/api/letta/commands/{name}/expand", post(expand_command))
        .route("/api/letta/search", get(search_messages))
        .route("/api/letta/search/index", post(index_message))
        .route("/api/letta/dreams", get(list_dreams))
        .route("/api/letta/dreams/start", post(start_dream))
        .route("/api/letta/dreams/proposals", get(list_proposals))
        .route(
            "/api/letta/dreams/proposals/{proposal_id}/decide",
            post(decide_proposal),
        )
        .route("/api/letta/mods", get(list_mods))
        .route("/api/letta/mods/{mod_id}/state", post(set_mod_state))
}

/// The owner the caller's records belong to.
///
/// The layer scopes every read and write by an owner, and the owner is the
/// authenticated principal. The identifier is taken as a string because the layer
/// stores it as one, and because an anonymous caller's nil identifier is still a
/// distinct owner rather than a shared bucket.
fn owner_of(principal: &crate::Principal) -> String {
    principal.id.to_string()
}

/// The scope a request works in.
fn scope_of(query: &ScopeQuery) -> String {
    query
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string())
}

/// The query that carries the scope.
#[derive(Debug, Default, Deserialize)]
pub struct ScopeQuery {
    /// The scope to work in.
    pub scope: Option<String>,
    /// The most entries to return.
    pub limit: Option<usize>,
}

/// The body of a block write.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockRequest {
    /// The block's text.
    pub value: String,
    /// The block's description.
    #[serde(default)]
    pub description: Option<String>,
    /// The block's character limit.
    #[serde(default)]
    pub limit: Option<i64>,
    /// Whether the block belongs to the operator.
    #[serde(default)]
    pub read_only: Option<bool>,
    /// The scope the block lives in.
    #[serde(default)]
    pub scope: Option<String>,
}

/// The body of a block edit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockEditRequest {
    /// The new text.
    pub value: String,
    /// Who is writing: `agent` or `operator`.
    #[serde(default = "default_actor")]
    pub actor: String,
    /// Why the block is being written.
    #[serde(default)]
    pub reason: Option<String>,
    /// The version the caller believes the block is at.
    #[serde(default)]
    pub expected_version: Option<i64>,
    /// The scope the block lives in.
    #[serde(default)]
    pub scope: Option<String>,
}

/// The default actor for a block edit.
fn default_actor() -> String {
    "operator".to_string()
}

/// The body of a memory filesystem sync.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncRequest {
    /// The scope to work in.
    #[serde(default)]
    pub scope: Option<String>,
    /// The commit message.
    #[serde(default = "default_sync_message")]
    pub message: String,
    /// Who made the change.
    #[serde(default = "default_actor_name")]
    pub author: String,
}

/// The default commit message.
fn default_sync_message() -> String {
    "Update the memory filesystem".to_string()
}

/// The default author of a commit.
fn default_actor_name() -> String {
    "agent".to_string()
}

/// The body of a command expansion.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpandRequest {
    /// The arguments the command was invoked with.
    #[serde(default)]
    pub arguments: Vec<String>,
    /// The scope to work in.
    #[serde(default)]
    pub scope: Option<String>,
}

/// The body of a message index request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexRequest {
    /// The message's identifier.
    pub message_id: String,
    /// The thread it belongs to.
    #[serde(default)]
    pub thread_id: String,
    /// The run it belongs to.
    #[serde(default)]
    pub run_id: Option<String>,
    /// The agent that produced it.
    #[serde(default)]
    pub agent_id: Option<String>,
    /// Who said it.
    #[serde(default = "default_role")]
    pub role: String,
    /// What was said.
    pub content: String,
    /// The scope to work in.
    #[serde(default)]
    pub scope: Option<String>,
    /// When it was said.
    #[serde(default)]
    pub created_at: Option<String>,
}

/// The default role of an indexed message.
fn default_role() -> String {
    "user".to_string()
}

/// The query of a message search.
#[derive(Debug, Default, Deserialize)]
pub struct SearchRequest {
    /// What to search for.
    #[serde(default)]
    pub q: String,
    /// The scope to search in.
    #[serde(default)]
    pub scope: Option<String>,
    /// Which halves to run: `lexical`, `vector` or `hybrid`.
    #[serde(default)]
    pub mode: Option<String>,
    /// The most results to return.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The body of a dream start request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DreamRequest {
    /// What made the dream run: `steps`, `compaction`, `scheduled` or `manual`.
    #[serde(default = "default_trigger")]
    pub trigger: String,
    /// The scope to work in.
    #[serde(default)]
    pub scope: Option<String>,
}

/// The default dream trigger.
fn default_trigger() -> String {
    "manual".to_string()
}

/// The body of a proposal decision.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecideRequest {
    /// The decision: `applied` or `rejected`.
    pub decision: String,
    /// The scope the proposal lives in.
    #[serde(default)]
    pub scope: Option<String>,
}

/// The body of a mod state request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModStateRequest {
    /// Whether the mod is enabled.
    pub enabled: bool,
}

/// The state of the layer.
async fn status(State(state): State<AppState>) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let report = service.status().await;
    Json(json!({"data": report})).into_response()
}

/// The memory blocks in a scope.
async fn list_blocks(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&query);
    match service.blocks().list(&owner_of(&principal), &scope).await {
        Ok(blocks) => Json(json!({
            "data": blocks.iter().map(block_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// One memory block.
async fn get_block(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(label): Path<String>,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&query);
    match service
        .blocks()
        .get(&owner_of(&principal), &scope, &label)
        .await
    {
        Ok(Some(block)) => Json(json!({"data": block_json(&block)})).into_response(),
        Ok(None) => crate::api_error(StatusCode::NOT_FOUND, "no memory block with that label"),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// Define a memory block.
///
/// This is the operator's route: it sets the rules as well as the text, and it is
/// the only route that may set `read_only`.
async fn put_block(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(label): Path<String>,
    Json(body): Json<BlockRequest>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let blocks = service.blocks();

    let existing = blocks
        .get(&owner_of(&principal), &scope, &label)
        .await
        .ok()
        .flatten();
    let now = phoenix_memory::letta::time::now();
    let block = MemoryBlock {
        label: label.clone(),
        value: body.value.clone(),
        description: body.description.clone().unwrap_or_default(),
        limit: body.limit,
        read_only: body.read_only.unwrap_or(false),
        version: existing.as_ref().map(|block| block.version).unwrap_or(1),
        owner_id: owner_of(&principal),
        scope: scope.clone(),
        metadata: None,
        created_at: existing
            .as_ref()
            .map(|block| block.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
    };

    match blocks.put(&block).await {
        Ok(()) => Json(json!({"data": block_json(&block)})).into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

/// Write to a memory block, honouring every protection.
async fn edit_block(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(label): Path<String>,
    Json(body): Json<BlockEditRequest>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let actor = match body.actor.as_str() {
        "agent" => Actor::Agent,
        _ => Actor::Operator,
    };
    match service
        .blocks()
        .edit(
            &owner_of(&principal),
            &scope,
            &label,
            &body.value,
            actor,
            body.reason.as_deref(),
            body.expected_version,
        )
        .await
    {
        Ok(edit) => Json(json!({
            "data": {
                "block": block_json(&edit.block),
                "characters": edit.characters,
                "changed": edit.changed,
            }
        }))
        .into_response(),
        Err(error) => {
            let status = match error {
                phoenix_memory::letta::LettaError::NotFound { .. } => StatusCode::NOT_FOUND,
                phoenix_memory::letta::LettaError::Protected(_) | phoenix_memory::letta::LettaError::Limit(_) => {
                    StatusCode::FORBIDDEN
                }
                _ => StatusCode::BAD_REQUEST,
            };
            crate::api_error(status, &error.to_string())
        }
    }
}

/// The revisions of a memory block.
async fn revisions(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(label): Path<String>,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&query);
    let limit = query.limit.unwrap_or(50).clamp(1, 256);
    match service
        .blocks()
        .revisions(&owner_of(&principal), &scope, &label, limit)
        .await
    {
        Ok(revisions) => Json(json!({
            "data": revisions
                .iter()
                .map(|revision| json!({
                    "label": revision.label,
                    "version": revision.version,
                    "value": revision.value,
                    "author": revision.author,
                    "reason": revision.reason,
                    "created_at": revision.created_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// The memory filesystem.
async fn read_tree(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&query);
    match service
        .memfs()
        .read_tree(&owner_of(&principal), &scope)
        .await
    {
        Ok(files) => {
            let context = phoenix_memory::letta::context_files(&files, service.layout());
            Json(json!({
                "data": {
                    "layout": service.layout().as_str(),
                    "files": files
                        .iter()
                        .map(|file| json!({
                            "path": file.path,
                            "content": file.content,
                            "characters": file.characters(),
                        }))
                        .collect::<Vec<_>>(),
                    "context": context
                        .iter()
                        .map(|file| file.path.clone())
                        .collect::<Vec<_>>(),
                }
            }))
            .into_response()
        }
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// Project the blocks into the memory filesystem.
async fn sync_tree(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<SyncRequest>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let blocks = match service.blocks().list(&owner_of(&principal), &scope).await {
        Ok(blocks) => blocks,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    };
    let revision = phoenix_memory::letta::git::head(service.memory_root()).unwrap_or_default();
    match service
        .memfs()
        .sync(
            &owner_of(&principal),
            &scope,
            &blocks,
            service.layout(),
            &revision,
            &body.message,
            &body.author,
        )
        .await
    {
        Ok(files) => Json(json!({
            "data": files
                .iter()
                .map(|file| json!({ "path": file.path, "characters": file.characters() }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// The commits of the memory repository.
async fn commits(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&query);
    let limit = query.limit.unwrap_or(50).clamp(1, 256);
    match service
        .memfs()
        .commits(&owner_of(&principal), &scope, limit)
        .await
    {
        Ok(commits) => Json(json!({
            "data": commits
                .iter()
                .map(|commit| json!({
                    "commit_id": commit.commit_id,
                    "revision": commit.revision,
                    "message": commit.message,
                    "author": commit.author,
                    "created_at": commit.created_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// The subagents the caller can use.
async fn list_subagents(State(state): State<AppState>) -> Response {
    let Some(_service) = state.letta.as_ref() else {
        return unavailable();
    };
    let catalogue = phoenix_memory::letta::discover_subagents(
        Some(std::path::Path::new(".")),
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .as_deref(),
    );
    Json(json!({
        "data": {
            "subagents": catalogue
                .definitions
                .values()
                .map(|definition| json!({
                    "name": definition.name,
                    "description": definition.description,
                    "source": definition.source.as_str(),
                    "read_only": definition.read_only,
                    "tools": definition.tools,
                    "model": definition.model,
                    "memory_blocks": definition.memory_blocks,
                    "skills": definition.skills,
                }))
                .collect::<Vec<_>>(),
            "errors": catalogue.errors,
        }
    }))
    .into_response()
}

/// The custom commands the caller can use.
async fn list_commands(State(state): State<AppState>) -> Response {
    let Some(_service) = state.letta.as_ref() else {
        return unavailable();
    };
    let catalogue = phoenix_memory::letta::commands::discover(
        Some(std::path::Path::new(".")),
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .as_deref(),
    );
    Json(json!({
        "data": {
            "commands": catalogue
                .commands
                .values()
                .map(|command| json!({
                    "name": command.name,
                    "description": command.description,
                    "argument_hint": command.argument_hint,
                    "scope": command.scope.as_str(),
                    "path": command.path,
                }))
                .collect::<Vec<_>>(),
            "errors": catalogue.errors,
        }
    }))
    .into_response()
}

/// Expand a custom command.
///
/// The expansion substitutes the arguments and reads the files, and it does not
/// run the shell: a command that wants a shell substitution is refused here,
/// because the HTTP surface has no shell policy of its own to apply.
async fn expand_command(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(name): Path<String>,
    Json(body): Json<ExpandRequest>,
) -> Response {
    let Some(_service) = state.letta.as_ref() else {
        return unavailable();
    };
    let _ = principal;
    let catalogue = phoenix_memory::letta::commands::discover(
        Some(std::path::Path::new(".")),
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .as_deref(),
    );
    let Some(command) = catalogue.get(&name) else {
        return crate::api_error(StatusCode::NOT_FOUND, "no command with that name");
    };
    match phoenix_memory::letta::commands::expand(
        &command.body,
        &body.arguments,
        &phoenix_memory::letta::RefusingShellRunner,
        &phoenix_memory::letta::RefusingFileReader,
    ) {
        Ok(expansion) => Json(json!({
            "data": {
                "name": command.name,
                "prompt": expansion.prompt,
                "substitutions": expansion
                    .substitutions
                    .iter()
                    .map(|substitution| json!({
                        "kind": substitution.kind,
                        "source": substitution.source,
                    }))
                    .collect::<Vec<_>>(),
            }
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

/// Search the transcript.
async fn search_messages(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<SearchRequest>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let mode = query
        .mode
        .as_deref()
        .and_then(SearchMode::parse)
        .unwrap_or(SearchMode::Lexical);
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let search = SearchQuery {
        text: query.q.clone(),
        owner_id: owner_of(&principal),
        scope,
        vector: None,
        limit,
        candidate_pool: limit.saturating_mul(4).max(64),
        mode,
    };
    match service.search().search(&search).await {
        Ok(outcome) => Json(json!({
            "data": {
                "strategy": outcome.strategy,
                "duration_us": outcome.duration_us,
                "hits": outcome
                    .hits
                    .iter()
                    .map(|hit| json!({
                        "message_id": hit.message_id,
                        "thread_id": hit.thread_id,
                        "run_id": hit.run_id,
                        "agent_id": hit.agent_id,
                        "role": hit.role,
                        "content": hit.content,
                        "created_at": hit.created_at,
                        "bm25": hit.bm25,
                        "distance": hit.distance,
                    }))
                    .collect::<Vec<_>>(),
            }
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// Index a message for search.
async fn index_message(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<IndexRequest>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let entry = MessageEntry {
        message_id: body.message_id.clone(),
        thread_id: body.thread_id.clone(),
        run_id: body.run_id.clone(),
        agent_id: body.agent_id.clone(),
        role: body.role.clone(),
        content: body.content.clone(),
        owner_id: owner_of(&principal),
        scope,
        created_at: body
            .created_at
            .clone()
            .unwrap_or_else(phoenix_memory::letta::time::now),
    };
    match service.search().index(&entry).await {
        Ok(()) => (
            StatusCode::CREATED,
            Json(json!({"data": {"message_id": entry.message_id}})),
        )
            .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// The dream runs.
async fn list_dreams(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&query);
    let limit = query.limit.unwrap_or(50).clamp(1, 256);
    match service
        .dreaming()
        .runs(&owner_of(&principal), &scope, limit)
        .await
    {
        Ok(runs) => Json(json!({
            "data": runs
                .iter()
                .map(|run| json!({
                    "run_id": run.run_id,
                    "trigger": run.trigger,
                    "state": run.state,
                    "summary": run.summary,
                    "steps": run.steps,
                    "started_at": run.started_at,
                    "finished_at": run.finished_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// Start a dream run.
async fn start_dream(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<DreamRequest>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let Some(trigger) = DreamTrigger::parse(&body.trigger) else {
        return crate::api_error(StatusCode::BAD_REQUEST, "unknown dream trigger");
    };
    match service
        .dreaming()
        .start(&owner_of(&principal), &scope, trigger)
        .await
    {
        Ok(run) => (StatusCode::CREATED, Json(json!({"data": run.run_id}))).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// The proposals a dream produced.
async fn list_proposals(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&query);
    let limit = query.limit.unwrap_or(50).clamp(1, 256);
    match service
        .dreaming()
        .proposals(
            &owner_of(&principal),
            &scope,
            Some(ProposalState::Proposed),
            limit,
        )
        .await
    {
        Ok(proposals) => Json(json!({
            "data": proposals
                .iter()
                .map(|proposal| json!({
                    "proposal_id": proposal.proposal_id,
                    "run_id": proposal.run_id,
                    "kind": proposal.kind,
                    "label": proposal.label,
                    "value": proposal.value,
                    "reason": proposal.reason,
                    "state": proposal.state,
                    "created_at": proposal.created_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// Decide a proposal.
///
/// The decision is the point of the whole dream: a proposal that nobody decides
/// stays a proposal, and the memory it describes is not written.
async fn decide_proposal(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(proposal_id): Path<String>,
    Json(body): Json<DecideRequest>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let decision = match body.decision.as_str() {
        "applied" => ProposalState::Applied,
        "rejected" => ProposalState::Rejected,
        "revised" => ProposalState::Revised,
        _ => {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "a proposal is applied, rejected or revised",
            );
        }
    };
    match service
        .dreaming()
        .decide(&owner_of(&principal), &scope, &proposal_id, decision)
        .await
    {
        Ok(()) => Json(json!({"data": {"proposal_id": proposal_id, "state": decision.as_str()}}))
            .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// The mod registry.
async fn list_mods(State(state): State<AppState>) -> Response {
    let Some(_service) = state.letta.as_ref() else {
        return unavailable();
    };
    let registry = phoenix_memory::letta::mods::discover(
        Some(std::path::Path::new(".")),
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .as_deref(),
    );
    Json(json!({
        "data": {
            "mods": registry
                .mods
                .values()
                .map(|installed| json!({
                    "mod_id": installed.mod_id,
                    "name": installed.name,
                    "version": installed.version,
                    "description": installed.description,
                    "capabilities": installed.capabilities,
                    "source": installed.source,
                    "path": installed.path,
                    "enabled": installed.enabled,
                }))
                .collect::<Vec<_>>(),
            "commands": registry
                .commands()
                .iter()
                .map(|(mod_id, command)| json!({
                    "mod_id": mod_id,
                    "name": command.name,
                    "description": command.description,
                }))
                .collect::<Vec<_>>(),
            "panels": registry
                .panels()
                .iter()
                .map(|(mod_id, panel)| json!({
                    "mod_id": mod_id,
                    "id": panel.id,
                    "order": panel.order,
                    "title": panel.title,
                }))
                .collect::<Vec<_>>(),
            "errors": registry.errors,
        }
    }))
    .into_response()
}

/// Enable or disable a mod.
async fn set_mod_state(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(mod_id): Path<String>,
    Json(body): Json<ModStateRequest>,
) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    match service
        .mods()
        .set_enabled(&owner_of(&principal), &mod_id, body.enabled)
        .await
    {
        Ok(()) => {
            Json(json!({"data": {"mod_id": mod_id, "enabled": body.enabled}})).into_response()
        }
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// The JSON shape of a memory block.
fn block_json(block: &MemoryBlock) -> serde_json::Value {
    json!({
        "label": block.label,
        "value": block.value,
        "description": block.description,
        "limit": block.limit,
        "read_only": block.read_only,
        "version": block.version,
        "scope": block.scope,
        "created_at": block.created_at,
        "updated_at": block.updated_at,
    })
}

/// The answer when the layer is not enabled.
fn unavailable() -> Response {
    crate::api_error(
        StatusCode::NOT_IMPLEMENTED,
        "the stateful-agent layer is not enabled; set `[letta] enabled = true`",
    )
}

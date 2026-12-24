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

use phoenix_api_kernel::AppState;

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

fn owner_of(principal: &phoenix_api_kernel::Principal) -> String {
    principal.id.to_string()
}

fn scope_of(query: &ScopeQuery) -> String {
    query
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string())
}

#[derive(Debug, Default, Deserialize)]
pub struct ScopeQuery {
    pub scope: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockRequest {
    pub value: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub read_only: Option<bool>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockEditRequest {
    pub value: String,
    #[serde(default = "default_actor")]
    pub actor: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub expected_version: Option<i64>,
    #[serde(default)]
    pub scope: Option<String>,
}

fn default_actor() -> String {
    "operator".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncRequest {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default = "default_sync_message")]
    pub message: String,
    #[serde(default = "default_actor_name")]
    pub author: String,
}

fn default_sync_message() -> String {
    "Update the memory filesystem".to_string()
}

fn default_actor_name() -> String {
    "agent".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpandRequest {
    #[serde(default)]
    pub arguments: Vec<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexRequest {
    pub message_id: String,
    #[serde(default)]
    pub thread_id: String,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default = "default_role")]
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

fn default_role() -> String {
    "user".to_string()
}

#[derive(Debug, Default, Deserialize)]
pub struct SearchRequest {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DreamRequest {
    #[serde(default = "default_trigger")]
    pub trigger: String,
    #[serde(default)]
    pub scope: Option<String>,
    /// Optional transcript lines to ground the dream. When omitted the dream
    /// reviews the existing memory blocks only.
    #[serde(default)]
    pub transcript: Vec<String>,
}

fn default_trigger() -> String {
    "manual".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecideRequest {
    pub decision: String,
    #[serde(default)]
    pub scope: Option<String>,
    /// Replacement text, required for a `revised` decision.
    #[serde(default)]
    pub revised_value: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModStateRequest {
    pub enabled: bool,
}

async fn status(State(state): State<AppState>) -> Response {
    let Some(service) = state.letta.as_ref() else {
        return unavailable();
    };
    let report = service.status().await;
    Json(json!({"data": report})).into_response()
}

async fn list_blocks(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn get_block(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Ok(None) => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no memory block with that label")
        }
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn put_block(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn edit_block(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
                phoenix_memory::letta::LettaError::Protected(_)
                | phoenix_memory::letta::LettaError::Limit(_) => StatusCode::FORBIDDEN,
                _ => StatusCode::BAD_REQUEST,
            };
            phoenix_api_kernel::api_error(status, &error.to_string())
        }
    }
}

async fn revisions(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn read_tree(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn sync_tree(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.to_string(),
            );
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn commits(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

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

async fn expand_command(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no command with that name");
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
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn search_messages(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn index_message(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn list_dreams(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn start_dream(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
    Json(body): Json<DreamRequest>,
) -> Response {
    if state.letta.is_none() {
        return unavailable();
    }
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| "workspace".to_string());
    let Some(trigger) = DreamTrigger::parse(&body.trigger) else {
        return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "unknown dream trigger");
    };
    let owner = owner_of(&principal);
    let transcript = body
        .transcript
        .into_iter()
        .map(phoenix_core::Message::user)
        .collect::<Vec<_>>();
    let agent = state.agent.clone();
    tokio::spawn(async move {
        agent
            .run_manual_dream(&owner, &scope, trigger, transcript)
            .await;
    });
    (
        StatusCode::ACCEPTED,
        Json(json!({"data": {"queued": true, "trigger": trigger.as_str()}})),
    )
        .into_response()
}

async fn list_proposals(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

async fn decide_proposal(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
            return phoenix_api_kernel::api_error(
                StatusCode::BAD_REQUEST,
                "a proposal is applied, rejected or revised",
            );
        }
    };
    let outcome = if decision == ProposalState::Revised {
        let Some(value) = body.revised_value.as_deref() else {
            return phoenix_api_kernel::api_error(
                StatusCode::BAD_REQUEST,
                "a revised decision needs a revised_value",
            );
        };
        service
            .dreaming()
            .revise(&owner_of(&principal), &scope, &proposal_id, value)
            .await
    } else {
        service
            .dreaming()
            .decide(&owner_of(&principal), &scope, &proposal_id, decision)
            .await
    };
    match outcome {
        Ok(()) => Json(json!({"data": {"proposal_id": proposal_id, "state": decision.as_str()}}))
            .into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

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

async fn set_mod_state(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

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

fn unavailable() -> Response {
    phoenix_api_kernel::api_error(
        StatusCode::NOT_IMPLEMENTED,
        "the stateful-agent layer is not enabled; set `[letta] enabled = true`",
    )
}

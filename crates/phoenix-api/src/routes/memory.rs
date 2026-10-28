//! The memory routes: the cognitive tiers, recall, consolidation and the local store.
//!
//! The flat local store (`memory_items`) and the cognitive tiers are two views of the same
//! system. A recall searches the tiers and the local store; a consolidation moves episodes
//! into facts and journals what it moved.

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_storage::{EpisodicRow, ProceduralRow, ProspectiveRow, SemanticRow, WorkingRow};

use crate::{AppState, ScopedAppState};

/// The memory routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/memory/status", get(status))
        .route("/api/memory", delete(clear_memory))
        .route("/api/memory/config", get(config))
        .route("/api/memory/export", get(export))
        .route("/api/memory/import", post(import))
        .route("/api/memory/reload", post(reload))
        .route("/api/memory/facts", get(facts).post(create_fact))
        .route(
            "/api/memory/facts/{fact_id}",
            axum::routing::patch(update_fact).delete(delete_fact),
        )
        .route("/api/memory/prospective", get(prospective))
        .route(
            "/api/memory/prospective/{item_id}/cancel",
            post(cancel_prospective),
        )
        .route(
            "/api/memory/prospective/{item_id}/complete",
            post(complete_prospective),
        )
        .route("/api/memory/cognitive/overview", get(overview))
        .route(
            "/api/memory/cognitive/episodic",
            get(list_episodic).post(create_episodic),
        )
        .route(
            "/api/memory/cognitive/episodic/{trace_id}",
            delete(delete_episodic),
        )
        .route(
            "/api/memory/cognitive/semantic",
            get(list_semantic).post(create_semantic),
        )
        .route(
            "/api/memory/cognitive/semantic/{node_id}",
            delete(delete_semantic),
        )
        .route(
            "/api/memory/cognitive/procedural",
            get(list_procedural).post(create_procedural),
        )
        .route(
            "/api/memory/cognitive/procedural/{skill_id}",
            delete(delete_procedural),
        )
        .route(
            "/api/memory/cognitive/working",
            get(list_working).post(set_working).delete(clear_working),
        )
        .route("/api/memory/cognitive/consolidate", post(consolidate))
        .route("/api/memory/cognitive/recall", post(recall))
        .route("/api/memory/cognitive/reconcile", post(reconcile))
}

/// Body of `POST /api/memory/cognitive/episodic`.
#[derive(Debug, Deserialize)]
pub struct CreateEpisodic {
    pub content: String,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub strength: Option<f64>,
    #[serde(default)]
    pub trace: Option<Value>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// Body of `POST /api/memory/cognitive/semantic`.
#[derive(Debug, Deserialize)]
pub struct CreateSemantic {
    pub content: String,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub predicate: Option<String>,
    #[serde(default)]
    pub object: Option<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// Body of `POST /api/memory/cognitive/procedural`.
#[derive(Debug, Deserialize)]
pub struct CreateProcedural {
    pub skill_id: String,
    pub title: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// Body of `POST /api/memory/cognitive/working`.
#[derive(Debug, Deserialize)]
pub struct SetWorking {
    pub task_id: String,
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
}

/// Body of `POST /api/memory/cognitive/consolidate`.
#[derive(Debug, Deserialize)]
pub struct Consolidate {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub threshold: Option<f64>,
}

/// Body of `POST /api/memory/cognitive/recall`.
#[derive(Debug, Deserialize)]
pub struct Recall {
    pub query: String,
    #[serde(default)]
    pub tiers: Vec<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// Body of `POST /api/memory/import`.
#[derive(Debug, Deserialize)]
pub struct Import {
    /// The flat memory items to import.
    #[serde(default)]
    pub items: Vec<Value>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// Query for the tier listings.
#[derive(Debug, Deserialize)]
pub struct ScopeQuery {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

fn scope_of(query: &ScopeQuery) -> String {
    query
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string())
}

async fn status(ScopedAppState(state): ScopedAppState) -> Response {
    let scope = "workspace";
    let overview = state
        .memory
        .repository()
        .cognitive_overview(scope)
        .await
        .unwrap_or_default();
    let local = state
        .memory
        .list(scope, 1)
        .await
        .map(|items| items.len())
        .unwrap_or(0);
    Json(json!({
        "scope": scope,
        "retrieval_enabled": state.config.memory.retrieval_enabled,
        "retrieval_limit": state.config.memory.retrieval_limit,
        "retention_days": state.config.memory.retention_days,
        "local_items": local,
        "tiers": overview.into_iter().map(|(tier, count)| json!({"tier": tier, "count": count}))
            .collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn config(ScopedAppState(state): ScopedAppState) -> Response {
    Json(json!({
        "retrieval_enabled": state.config.memory.retrieval_enabled,
        "retrieval_limit": state.config.memory.retrieval_limit,
        "context_budget_bytes": state.config.memory.context_budget_bytes,
        "retention_days": state.config.memory.retention_days,
        "tiers": ["episodic", "semantic", "procedural", "working", "prospective"],
    }))
    .into_response()
}

async fn export(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let episodes = state
        .memory
        .repository()
        .list_episodic(&scope, 1000)
        .await
        .unwrap_or_default();
    let semantics = state
        .memory
        .repository()
        .list_semantic(&scope, 1000)
        .await
        .unwrap_or_default();
    let procedures = state
        .memory
        .repository()
        .list_procedural(&scope)
        .await
        .unwrap_or_default();
    let working = state
        .memory
        .repository()
        .list_working(&scope)
        .await
        .unwrap_or_default();
    let prospective = state
        .memory
        .repository()
        .list_prospective(&scope)
        .await
        .unwrap_or_default();
    let local = state.memory.list(&scope, 1000).await.unwrap_or_default();
    Json(json!({
        "scope": scope,
        "episodic": episodes.iter().map(episodic_json).collect::<Vec<_>>(),
        "semantic": semantics.iter().map(semantic_json).collect::<Vec<_>>(),
        "procedural": procedures.iter().map(procedural_json).collect::<Vec<_>>(),
        "working": working.iter().map(working_json).collect::<Vec<_>>(),
        "prospective": prospective.iter().map(prospective_json).collect::<Vec<_>>(),
        "local": local,
    }))
    .into_response()
}

async fn import(ScopedAppState(state): ScopedAppState, Json(body): Json<Import>) -> Response {
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let mut imported = 0usize;
    for item in &body.items {
        let content = item
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if content.trim().is_empty() {
            continue;
        }
        let kind = item
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("semantic");
        let _id = phoenix_core::MemoryId::new();
        let added = state
            .memory
            .add(
                kind,
                &scope,
                content.to_string(),
                None::<String>,
                &[],
                0.5,
                0.5,
            )
            .await;
        if added.is_ok() {
            imported += 1;
        }
    }
    (
        StatusCode::CREATED,
        Json(json!({"imported": imported, "scope": scope})),
    )
        .into_response()
}

async fn reload(ScopedAppState(state): ScopedAppState) -> Response {
    let pruned = state
        .memory
        .repository()
        .prune_expired_memories()
        .await
        .unwrap_or(0);
    Json(json!({"reloaded": true, "pruned": pruned})).into_response()
}

/// Clear every saved memory item in the workspace scope.
///
/// Alpha's `DELETE /api/memory` resets the memory store to an empty state. Phoenix has
/// no single bulk-delete primitive, so this walks the scope's items and forgets each
/// one, reporting how many were removed.
async fn clear_memory(ScopedAppState(state): ScopedAppState) -> Response {
    let scope = "workspace";
    let items = match state.memory.list_all(scope, 100_000).await {
        Ok(items) => items,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let mut cleared = 0usize;
    for item in items {
        if state.memory.forget(&item.id.to_string()).await.is_ok() {
            cleared += 1;
        }
    }
    Json(json!({"cleared": cleared, "scope": scope})).into_response()
}

async fn facts(ScopedAppState(state): ScopedAppState, Query(query): Query<ScopeQuery>) -> Response {
    let scope = scope_of(&query);
    let semantics = state
        .memory
        .repository()
        .list_semantic(&scope, 1000)
        .await
        .unwrap_or_default();
    Json(json!({"data": semantics.iter().map(semantic_json).collect::<Vec<_>>()})).into_response()
}

/// Body of `POST /api/memory/facts`.
///
/// Mirrors Alpha's `FactCreateRequest`: `content` is required, `category`
/// defaults to `"context"` (stored on the semantic row's `subject`), and
/// `confidence` defaults to `0.5` and is clamped to `[0.0, 1.0]`.
#[derive(Debug, Deserialize)]
pub struct CreateFact {
    /// The fact content. Must not be empty.
    pub content: String,
    /// The fact category. Defaults to `"context"`.
    #[serde(default = "default_fact_category")]
    pub category: String,
    /// The confidence score in `[0.0, 1.0]`. Defaults to `0.5`.
    #[serde(default = "default_memory_confidence")]
    pub confidence: f64,
    /// An optional scope override. Defaults to `"workspace"`.
    #[serde(default)]
    pub scope: Option<String>,
}

fn default_fact_category() -> String {
    "context".to_string()
}

fn default_memory_confidence() -> f64 {
    0.5
}

/// Create a single memory fact manually.
///
/// Alpha stores facts as semantic-tier memories; a fact is a semantic row whose
/// `subject` is the caller-supplied `category`. The created row is returned so the
/// frontend can append it to the memory list without a second round trip.
async fn create_fact(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<CreateFact>,
) -> Response {
    if body.content.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the content must not be empty");
    }
    if !(0.0..=1.0).contains(&body.confidence) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the confidence must be between 0.0 and 1.0",
        );
    }
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let row = SemanticRow {
        id: format!("msem_{}", uuid::Uuid::now_v7().simple()),
        scope,
        subject: body.category.trim().to_string(),
        predicate: None,
        object: None,
        content: body.content.clone(),
        state: "asserted".into(),
        confidence: body.confidence,
        sources: "[]".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.memory.repository().insert_semantic(&row).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(semantic_json(&row))).into_response()
}

async fn update_fact(
    ScopedAppState(state): ScopedAppState,
    Path(fact_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let new_state = body.get("state").and_then(Value::as_str).unwrap_or("");
    if !matches!(new_state, "asserted" | "supported" | "refuted") {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the state must be asserted, supported or refuted",
        );
    }
    let confidence = body.get("confidence").and_then(Value::as_f64);
    match state
        .memory
        .repository()
        .update_semantic(&fact_id, new_state, confidence)
        .await
    {
        Ok(true) => Json(json!({"id": fact_id, "state": new_state})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "fact not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn delete_fact(
    ScopedAppState(state): ScopedAppState,
    Path(fact_id): Path<String>,
) -> Response {
    match state.memory.repository().delete_semantic(&fact_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "fact not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn prospective(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let items = state
        .memory
        .repository()
        .list_prospective(&scope)
        .await
        .unwrap_or_default();
    Json(json!({"data": items.iter().map(prospective_json).collect::<Vec<_>>()})).into_response()
}

async fn cancel_prospective(
    ScopedAppState(state): ScopedAppState,
    Path(item_id): Path<String>,
) -> Response {
    resolve_prospective(&state, &item_id, "cancelled").await
}

async fn complete_prospective(
    ScopedAppState(state): ScopedAppState,
    Path(item_id): Path<String>,
) -> Response {
    resolve_prospective(&state, &item_id, "completed").await
}

async fn resolve_prospective(state: &AppState, item_id: &str, new_state: &str) -> Response {
    match state
        .memory
        .repository()
        .resolve_prospective(item_id, new_state)
        .await
    {
        Ok(true) => Json(json!({"id": item_id, "state": new_state})).into_response(),
        Ok(false) => api_error(StatusCode::CONFLICT, "the intention is already resolved"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn overview(ScopedAppState(state): ScopedAppState) -> Response {
    let scope = "workspace";
    let overview = state
        .memory
        .repository()
        .cognitive_overview(scope)
        .await
        .unwrap_or_default();
    Json(json!({
        "scope": scope,
        "tiers": overview
            .into_iter()
            .map(|(tier, count)| json!({"tier": tier, "count": count}))
            .collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn list_episodic(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let limit = query.limit.unwrap_or(100).clamp(1, 1000);
    let rows = state
        .memory
        .repository()
        .list_episodic(&scope, limit)
        .await
        .unwrap_or_default();
    Json(json!({"data": rows.iter().map(episodic_json).collect::<Vec<_>>()})).into_response()
}

async fn create_episodic(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<CreateEpisodic>,
) -> Response {
    if body.content.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the content must not be empty");
    }
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let row = EpisodicRow {
        id: format!("mepi_{}", uuid::Uuid::now_v7().simple()),
        scope,
        trace: body
            .trace
            .as_ref()
            .map(|trace| trace.to_string())
            .unwrap_or_else(|| "{}".into()),
        content: body.content.clone(),
        outcome: body.outcome.clone(),
        strength: body.strength.unwrap_or(0.5).clamp(0.0, 1.0),
        sources: "[]".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        expires_at: None,
    };
    if let Err(error) = state.memory.repository().insert_episodic(&row).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(episodic_json(&row))).into_response()
}

async fn delete_episodic(
    ScopedAppState(state): ScopedAppState,
    Path(trace_id): Path<String>,
) -> Response {
    match state.memory.repository().delete_episodic(&trace_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "episode not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_semantic(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let limit = query.limit.unwrap_or(100).clamp(1, 1000);
    let rows = match state.memory.repository().list_semantic(&scope, limit).await {
        Ok(rows) => rows,
        Err(error) => {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    };
    Json(json!({
        "data": rows.iter().map(semantic_json).collect::<Vec<_>>(),
        "edges": rows.iter().filter_map(semantic_edge_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn create_semantic(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<CreateSemantic>,
) -> Response {
    if body.content.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the content must not be empty");
    }
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let row = SemanticRow {
        id: format!("msem_{}", uuid::Uuid::now_v7().simple()),
        scope,
        subject: body.subject.clone().unwrap_or_else(|| "fact".into()),
        predicate: body.predicate.clone(),
        object: body.object.clone(),
        content: body.content.clone(),
        state: "asserted".into(),
        confidence: body.confidence.unwrap_or(0.5).clamp(0.0, 1.0),
        sources: "[]".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.memory.repository().insert_semantic(&row).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(semantic_json(&row))).into_response()
}

async fn delete_semantic(
    ScopedAppState(state): ScopedAppState,
    Path(node_id): Path<String>,
) -> Response {
    match state.memory.repository().delete_semantic(&node_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "fact not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_procedural(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let rows = state
        .memory
        .repository()
        .list_procedural(&scope)
        .await
        .unwrap_or_default();
    Json(json!({"data": rows.iter().map(procedural_json).collect::<Vec<_>>()})).into_response()
}

async fn create_procedural(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<CreateProcedural>,
) -> Response {
    if body.skill_id.trim().is_empty() || body.title.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the skill id and title must not be empty",
        );
    }
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let row = ProceduralRow {
        id: format!("mpro_{}", uuid::Uuid::now_v7().simple()),
        scope,
        skill_id: body.skill_id.clone(),
        title: body.title.clone(),
        steps: serde_json::to_string(&body.steps).unwrap_or_else(|_| "[]".into()),
        success_count: 0,
        failure_count: 0,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.memory.repository().insert_procedural(&row).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(procedural_json(&row))).into_response()
}

async fn delete_procedural(
    ScopedAppState(state): ScopedAppState,
    Path(skill_id): Path<String>,
) -> Response {
    let scope = "workspace";
    let rows = state
        .memory
        .repository()
        .list_procedural(scope)
        .await
        .unwrap_or_default();
    let Some(row) = rows.into_iter().find(|row| row.skill_id == skill_id) else {
        return api_error(StatusCode::NOT_FOUND, "procedure not found");
    };
    match state.memory.repository().delete_procedural(&row.id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "procedure not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_working(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let rows = state
        .memory
        .repository()
        .list_working(&scope)
        .await
        .unwrap_or_default();
    Json(json!({"data": rows.iter().map(working_json).collect::<Vec<_>>()})).into_response()
}

async fn set_working(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<SetWorking>,
) -> Response {
    if body.key.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the key must not be empty");
    }
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let id = format!("mwrk_{}", uuid::Uuid::now_v7().simple());
    if let Err(error) = state
        .memory
        .repository()
        .set_working(
            &id,
            &scope,
            &body.task_id,
            &body.key,
            &body.value,
            body.expires_at.as_deref(),
        )
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let rows = state
        .memory
        .repository()
        .list_working(&scope)
        .await
        .unwrap_or_default();
    let row = rows
        .into_iter()
        .find(|row| row.task_id == body.task_id && row.key == body.key)
        .unwrap_or(WorkingRow {
            id,
            scope: scope.clone(),
            task_id: body.task_id.clone(),
            key: body.key.clone(),
            value: body.value.clone(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: body.expires_at.clone(),
        });
    (StatusCode::CREATED, Json(working_json(&row))).into_response()
}

async fn clear_working(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let cleared = state
        .memory
        .repository()
        .clear_working(&scope)
        .await
        .unwrap_or(0);
    Json(json!({"cleared": cleared, "scope": scope})).into_response()
}

async fn consolidate(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<Consolidate>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let threshold = body.threshold.unwrap_or(0.6).clamp(0.0, 1.0);
    let repository = state.memory.repository();
    let episodes = match repository.list_episodic(&scope, 500).await {
        Ok(episodes) => episodes,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let mut created = Vec::new();
    for episode in episodes
        .into_iter()
        .filter(|episode| episode.strength >= threshold)
    {
        let id = format!("msem_{}", phoenix_core::MemoryId::new().simple());
        let fact = SemanticRow {
            id: id.clone(),
            scope: scope.clone(),
            subject: "episode".into(),
            predicate: None,
            object: None,
            content: episode.content,
            state: "asserted".into(),
            confidence: episode.strength,
            sources: episode.sources,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
        };
        if let Err(error) = repository.insert_semantic(&fact).await {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
        created.push(id);
    }
    if !created.is_empty() {
        if let Err(error) = repository
            .journal_consolidation(&scope, "episodic", "semantic", created.len(), &created)
            .await
        {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    }
    Json(json!({
        "scope": scope,
        "moved": created.len(),
        "facts": created,
    }))
    .into_response()
}

async fn recall(ScopedAppState(state): ScopedAppState, Json(body): Json<Recall>) -> Response {
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let limit = body.limit.unwrap_or(20).clamp(1, 200);
    let needle = body.query.trim().to_lowercase();
    let requested: Vec<String> = if body.tiers.is_empty() {
        vec![
            "episodic".to_string(),
            "semantic".to_string(),
            "procedural".to_string(),
            "working".to_string(),
            "prospective".to_string(),
        ]
    } else {
        body.tiers.clone()
    };

    let mut hits: Vec<Value> = Vec::new();
    let mut identifiers: Vec<String> = Vec::new();
    if needle.is_empty() {
        return Json(json!({"hits": [], "tiers": requested})).into_response();
    }
    for tier in &requested {
        match tier.as_str() {
            "episodic" => {
                for row in state
                    .memory
                    .repository()
                    .list_episodic(&scope, 500)
                    .await
                    .unwrap_or_default()
                {
                    if row.content.to_lowercase().contains(&needle) {
                        identifiers.push(row.id.clone());
                        hits.push(episodic_json(&row));
                    }
                }
            }
            "semantic" => {
                for row in state
                    .memory
                    .repository()
                    .list_semantic(&scope, 500)
                    .await
                    .unwrap_or_default()
                {
                    if row.content.to_lowercase().contains(&needle) {
                        identifiers.push(row.id.clone());
                        hits.push(semantic_json(&row));
                    }
                }
            }
            "procedural" => {
                for row in state
                    .memory
                    .repository()
                    .list_procedural(&scope)
                    .await
                    .unwrap_or_default()
                {
                    if row.title.to_lowercase().contains(&needle) {
                        identifiers.push(row.id.clone());
                        hits.push(procedural_json(&row));
                    }
                }
            }
            "working" => {
                for row in state
                    .memory
                    .repository()
                    .list_working(&scope)
                    .await
                    .unwrap_or_default()
                {
                    if row.value.to_lowercase().contains(&needle) {
                        identifiers.push(row.id.clone());
                        hits.push(working_json(&row));
                    }
                }
            }
            "prospective" => {
                for row in state
                    .memory
                    .repository()
                    .list_prospective(&scope)
                    .await
                    .unwrap_or_default()
                {
                    if row.intent.to_lowercase().contains(&needle) {
                        identifiers.push(row.id.clone());
                        hits.push(prospective_json(&row));
                    }
                }
            }
            _ => {}
        }
        if hits.len() >= limit {
            break;
        }
    }
    hits.truncate(limit);
    let _ = state
        .memory
        .repository()
        .journal_recall(&scope, &body.query, &requested, &identifiers)
        .await;
    Json(json!({"hits": hits, "tiers": requested, "count": identifiers.len()})).into_response()
}

async fn reconcile(ScopedAppState(state): ScopedAppState, Json(body): Json<Value>) -> Response {
    let scope = body
        .get("scope")
        .and_then(Value::as_str)
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or("workspace")
        .to_string();
    // Reconciliation drops working memory that has expired and cancels intentions whose due
    // time has passed.
    let working = state
        .memory
        .repository()
        .list_working(&scope)
        .await
        .unwrap_or_default();
    let now = chrono::Utc::now().to_rfc3339();
    let expired = working
        .iter()
        .filter(|row| {
            row.expires_at
                .as_deref()
                .is_some_and(|at| at <= now.as_str())
        })
        .count();
    let cleared = state
        .memory
        .repository()
        .clear_working(&scope)
        .await
        .unwrap_or(0);
    let prospective = state
        .memory
        .repository()
        .list_prospective(&scope)
        .await
        .unwrap_or_default();
    let mut cancelled = 0usize;
    for item in prospective {
        if item.state != "pending" {
            continue;
        }
        if item
            .due_at
            .as_deref()
            .is_some_and(|due| due <= now.as_str())
        {
            if state
                .memory
                .repository()
                .resolve_prospective(&item.id, "cancelled")
                .await
                .unwrap_or(false)
            {
                cancelled += 1;
            }
        }
    }
    Json(json!({
        "scope": scope,
        "expired_working": expired,
        "cleared_working": cleared,
        "cancelled_intentions": cancelled,
    }))
    .into_response()
}

fn episodic_json(row: &EpisodicRow) -> Value {
    json!({
        "id": row.id,
        "scope": row.scope,
        "tier": "episodic",
        "content": row.content,
        "outcome": row.outcome,
        "strength": row.strength,
        "trace": serde_json::from_str::<Value>(&row.trace).unwrap_or(Value::Null),
        "sources": serde_json::from_str::<Value>(&row.sources).unwrap_or(json!([])),
        "created_at": row.created_at,
        "expires_at": row.expires_at,
    })
}

fn semantic_json(row: &SemanticRow) -> Value {
    json!({
        "id": row.id,
        "scope": row.scope,
        "tier": "semantic",
        "subject": row.subject,
        "predicate": row.predicate,
        "object": row.object,
        "content": row.content,
        "state": row.state,
        "confidence": row.confidence,
        "sources": serde_json::from_str::<Value>(&row.sources).unwrap_or(json!([])),
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

fn semantic_edge_json(row: &SemanticRow) -> Option<Value> {
    let predicate = row.predicate.as_deref()?.trim();
    let object = row.object.as_deref()?.trim();
    if row.subject.trim().is_empty() || predicate.is_empty() || object.is_empty() {
        return None;
    }
    Some(json!({
        "id": row.id,
        "from_id": row.subject,
        "to_id": object,
        "relation": predicate,
        "weight": row.confidence,
        "metadata": {"scope": row.scope, "state": row.state},
        "valid_from": null,
        "valid_to": null,
        "created_at": row.created_at,
    }))
}

fn procedural_json(row: &ProceduralRow) -> Value {
    json!({
        "id": row.id,
        "scope": row.scope,
        "tier": "procedural",
        "skill_id": row.skill_id,
        "title": row.title,
        "steps": serde_json::from_str::<Value>(&row.steps).unwrap_or(json!([])),
        "success_count": row.success_count,
        "failure_count": row.failure_count,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

fn working_json(row: &WorkingRow) -> Value {
    json!({
        "id": row.id,
        "scope": row.scope,
        "tier": "working",
        "task_id": row.task_id,
        "key": row.key,
        "value": row.value,
        "created_at": row.created_at,
        "expires_at": row.expires_at,
    })
}

fn prospective_json(row: &ProspectiveRow) -> Value {
    json!({
        "id": row.id,
        "scope": row.scope,
        "tier": "prospective",
        "intent": row.intent,
        "state": row.state,
        "trigger": serde_json::from_str::<Value>(&row.trigger).unwrap_or(Value::Null),
        "due_at": row.due_at,
        "created_at": row.created_at,
        "completed_at": row.completed_at,
    })
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

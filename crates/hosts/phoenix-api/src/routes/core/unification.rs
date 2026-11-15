//! SurrealDB 4.0 unified persistence routes for operator preferences, read cursors,
//! souls/personas, prompt input history, and skill documents.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{api_error, AppState, Principal};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/preferences", get(list_preferences))
        .route(
            "/api/preferences/{namespace}",
            get(get_preference)
                .put(put_preference)
                .delete(delete_preference),
        )
        .route("/api/cursors/{channel}", get(list_cursors))
        .route("/api/cursors/{channel}/{scope_id}", put(put_cursor))
        .route("/api/souls/{kind}/{scope_id}", get(get_soul).put(put_soul))
        .route(
            "/api/prompt-history",
            get(query_prompt_history).post(append_prompt_history),
        )
        .route("/api/skills/docs", get(list_skill_docs))
        .route("/api/skills/search", get(search_skill_docs))
        .route("/api/skills/docs/{slug}", put(put_skill_doc))
}

fn owner_of(principal: &Principal) -> String {
    principal.id.to_string()
}

fn repo(state: &AppState) -> &phoenix_storage_surrealdb::SurrealUnificationRepository {
    &state.store.repositories().unification
}

#[derive(Debug, Deserialize)]
struct PutPreferenceBody {
    #[serde(default)]
    payload: Value,
}

async fn list_preferences(State(state): State<AppState>, principal: Principal) -> Response {
    let owner = owner_of(&principal);
    match repo(&state).list_operator_prefs(&owner).await {
        Ok(items) => Json(json!({ "ok": true, "data": items })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn get_preference(
    State(state): State<AppState>,
    principal: Principal,
    Path(namespace): Path<String>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state).get_operator_pref(&owner, &namespace).await {
        Ok(Some(item)) => Json(json!({ "ok": true, "data": item })).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "preference namespace not found"),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_preference(
    State(state): State<AppState>,
    principal: Principal,
    Path(namespace): Path<String>,
    Json(body): Json<PutPreferenceBody>,
) -> Response {
    if namespace.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "namespace must not be empty");
    }
    let payload = if body.payload.is_object() {
        body.payload
    } else {
        json!({ "value": body.payload })
    };
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_operator_pref(&owner, namespace.trim(), payload)
        .await
    {
        Ok(item) => Json(json!({ "ok": true, "data": item })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn delete_preference(
    State(state): State<AppState>,
    principal: Principal,
    Path(namespace): Path<String>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state).delete_operator_pref(&owner, &namespace).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct PutCursorBody {
    seen_at: String,
}

async fn list_cursors(
    State(state): State<AppState>,
    principal: Principal,
    Path(channel): Path<String>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state).list_read_cursors(&owner, &channel).await {
        Ok(items) => Json(json!({ "ok": true, "data": items })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_cursor(
    State(state): State<AppState>,
    principal: Principal,
    Path((channel, scope_id)): Path<(String, String)>,
    Json(body): Json<PutCursorBody>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_read_cursor(&owner, &channel, &scope_id, &body.seen_at)
        .await
    {
        Ok(item) => Json(json!({ "ok": true, "data": item })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct PutSoulBody {
    body_md: String,
}

async fn get_soul(
    State(state): State<AppState>,
    principal: Principal,
    Path((kind, scope_id)): Path<(String, String)>,
) -> Response {
    if kind != "soul" && kind != "user" {
        return api_error(StatusCode::BAD_REQUEST, "kind must be 'soul' or 'user'");
    }
    let owner = owner_of(&principal);
    match repo(&state).get_soul_doc(&owner, &kind, &scope_id).await {
        Ok(Some(item)) => Json(json!({ "ok": true, "data": item })).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "soul document not found"),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_soul(
    State(state): State<AppState>,
    principal: Principal,
    Path((kind, scope_id)): Path<(String, String)>,
    Json(body): Json<PutSoulBody>,
) -> Response {
    if kind != "soul" && kind != "user" {
        return api_error(StatusCode::BAD_REQUEST, "kind must be 'soul' or 'user'");
    }
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_soul_doc(&owner, &kind, &scope_id, &body.body_md)
        .await
    {
        Ok(item) => Json(json!({ "ok": true, "data": item })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct PromptHistoryQuery {
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct AppendPromptBody {
    text: String,
    #[serde(default)]
    session_id: Option<String>,
}

async fn query_prompt_history(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<PromptHistoryQuery>,
) -> Response {
    let owner = owner_of(&principal);
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let result = match query.q.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => repo(&state).search_prompt_history(&owner, q, limit).await,
        None => repo(&state).list_prompt_history(&owner, limit).await,
    };
    match result {
        Ok(items) => Json(json!({ "ok": true, "data": items })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn append_prompt_history(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<AppendPromptBody>,
) -> Response {
    if body.text.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "text must not be empty");
    }
    let owner = owner_of(&principal);
    match repo(&state)
        .append_prompt_history(&owner, body.session_id.as_deref(), &body.text)
        .await
    {
        Ok(item) => (StatusCode::CREATED, Json(json!({ "ok": true, "data": item }))).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct SkillListQuery {
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct SkillSearchQuery {
    q: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct PutSkillDocBody {
    name: String,
    #[serde(default)]
    description: String,
    body_md: String,
    #[serde(default = "default_skill_tier")]
    tier: String,
}

fn default_skill_tier() -> String {
    "custom".to_string()
}

async fn list_skill_docs(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<SkillListQuery>,
) -> Response {
    let owner = owner_of(&principal);
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match repo(&state)
        .list_skill_docs(&owner, query.tier.as_deref(), limit)
        .await
    {
        Ok(items) => Json(json!({ "ok": true, "data": items })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn search_skill_docs(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<SkillSearchQuery>,
) -> Response {
    let q = query.q.trim();
    if q.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "q must not be empty");
    }
    let owner = owner_of(&principal);
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    match repo(&state).search_skills_bm25(&owner, q, limit).await {
        Ok(items) => Json(json!({ "ok": true, "data": items })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_skill_doc(
    State(state): State<AppState>,
    principal: Principal,
    Path(slug): Path<String>,
    Json(body): Json<PutSkillDocBody>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_skill_doc(
            &owner,
            slug.trim(),
            &body.name,
            &body.description,
            &body.body_md,
            &body.tier,
            None,
        )
        .await
    {
        Ok(item) => Json(json!({ "ok": true, "data": item })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

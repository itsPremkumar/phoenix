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
        .route(
            "/api/templates/{kind}/{name}",
            get(get_prompt_template).put(put_prompt_template),
        )
        .route("/api/recipes/search", get(search_recipes))
        .route("/api/recipes/{slug}", put(put_recipe))
        .route(
            "/api/learning/entries",
            get(list_learning_entries).post(upsert_learning_entry),
        )
        .route(
            "/api/roaming/nodes/{kind}/{node_id}",
            get(get_roaming_node).put(put_roaming_node),
        )
        .route("/api/workflow/gates/{gate_id}", put(put_workflow_gate))
        .route("/api/lanes/{lane_id}", put(put_lane_state))
        .route("/api/unification/seed", post(seed_defaults_route))
        .route("/api/unification/audit", get(list_audit_events))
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
    match repo(&state).search_skills_hybrid(&owner, q, limit).await {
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

#[derive(Debug, Deserialize)]
struct PutTemplateBody {
    body_md: String,
}

async fn get_prompt_template(
    State(state): State<AppState>,
    principal: Principal,
    Path((kind, name)): Path<(String, String)>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state).get_prompt_template(&owner, &kind, &name).await {
        Ok(Some(item)) => Json(json!({ "ok": true, "data": item })).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "template not found"),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_prompt_template(
    State(state): State<AppState>,
    principal: Principal,
    Path((kind, name)): Path<(String, String)>,
    Json(body): Json<PutTemplateBody>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_prompt_template(&owner, &kind, &name, &body.body_md)
        .await
    {
        Ok(item) => Json(json!({ "ok": true, "data": item })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct PutRecipeBody {
    title: String,
    #[serde(default)]
    description: String,
    prompt: String,
    #[serde(default)]
    params_json: Option<String>,
}

async fn search_recipes(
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
    match repo(&state).search_recipes_bm25(&owner, q, limit).await {
        Ok(items) => Json(json!({ "ok": true, "data": items })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_recipe(
    State(state): State<AppState>,
    principal: Principal,
    Path(slug): Path<String>,
    Json(body): Json<PutRecipeBody>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_recipe_doc(
            &owner,
            slug.trim(),
            &body.title,
            &body.description,
            &body.prompt,
            body.params_json.as_deref(),
        )
        .await
    {
        Ok(item) => Json(json!({ "ok": true, "data": item })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct LearningQuery {
    #[serde(default = "default_learning_kind")]
    kind: String,
    #[serde(default)]
    limit: Option<usize>,
}

fn default_learning_kind() -> String {
    "ledger".to_string()
}

#[derive(Debug, Deserialize)]
struct UpsertLearningBody {
    entry_id: String,
    kind: String,
    title: String,
    body: String,
    #[serde(default)]
    metadata_json: Option<String>,
}

async fn list_learning_entries(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<LearningQuery>,
) -> Response {
    let owner = owner_of(&principal);
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match repo(&state)
        .list_learning_entries(&owner, &query.kind, limit)
        .await
    {
        Ok(items) => Json(json!({ "ok": true, "data": items })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn upsert_learning_entry(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<UpsertLearningBody>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_learning_entry(
            &owner,
            &body.entry_id,
            &body.kind,
            &body.title,
            &body.body,
            body.metadata_json.as_deref(),
        )
        .await
    {
        Ok(item) => Json(json!({ "ok": true, "data": item })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[derive(Debug, Deserialize)]
struct PayloadJsonBody {
    payload_json: String,
}

async fn get_roaming_node(
    State(state): State<AppState>,
    principal: Principal,
    Path((kind, node_id)): Path<(String, String)>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state).get_roaming_node(&owner, &kind, &node_id).await {
        Ok(Some(payload_json)) => {
            Json(json!({ "ok": true, "data": { "kind": kind, "node_id": node_id, "payload_json": payload_json } }))
                .into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "roaming node not found"),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_roaming_node(
    State(state): State<AppState>,
    principal: Principal,
    Path((kind, node_id)): Path<(String, String)>,
    Json(body): Json<PayloadJsonBody>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_roaming_node(&owner, &kind, &node_id, &body.payload_json)
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_workflow_gate(
    State(state): State<AppState>,
    principal: Principal,
    Path(gate_id): Path<String>,
    Json(body): Json<PayloadJsonBody>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_workflow_gate(&owner, &gate_id, &body.payload_json)
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

async fn put_lane_state(
    State(state): State<AppState>,
    principal: Principal,
    Path(lane_id): Path<String>,
    Json(body): Json<PayloadJsonBody>,
) -> Response {
    let owner = owner_of(&principal);
    match repo(&state)
        .upsert_lane_state(&owner, &lane_id, &body.payload_json)
        .await
    {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(err) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

/// Seed bundled skills and collaboration templates into SurrealDB on demand.
pub async fn seed_phase2_defaults(
    unification: &phoenix_storage_surrealdb::SurrealUnificationRepository,
    owner: &str,
) -> usize {
    let bundled_skills = [
        (
            "coding",
            "Bundled coding skill",
            include_str!("../../../../../plugins/tools/phoenix-skills/bundled/coding/SKILL.md"),
        ),
        (
            "commit",
            "Bundled commit skill",
            include_str!("../../../../../plugins/tools/phoenix-skills/bundled/commit/SKILL.md"),
        ),
        (
            "commitment-digest",
            "Bundled commitment-digest skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/commitment-digest/SKILL.md"
            ),
        ),
        (
            "commitment-triage",
            "Bundled commitment-triage skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/commitment-triage/SKILL.md"
            ),
        ),
        (
            "decision-capture",
            "Bundled decision-capture skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/decision-capture/SKILL.md"
            ),
        ),
        (
            "delegation",
            "Bundled delegation skill",
            include_str!("../../../../../plugins/tools/phoenix-skills/bundled/delegation/SKILL.md"),
        ),
        (
            "delegation-tracker",
            "Bundled delegation-tracker skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/delegation-tracker/SKILL.md"
            ),
        ),
        (
            "idea-parking",
            "Bundled idea-parking skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/idea-parking/SKILL.md"
            ),
        ),
        (
            "office-bootstrap",
            "Bundled office-bootstrap skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/office-bootstrap/SKILL.md"
            ),
        ),
        (
            "product-prioritization",
            "Bundled product-prioritization skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/product-prioritization/SKILL.md"
            ),
        ),
        (
            "qa-review",
            "Bundled QA review skill",
            include_str!("../../../../../plugins/tools/phoenix-skills/bundled/qa-review/SKILL.md"),
        ),
        (
            "review-checklist",
            "Bundled review-checklist skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/review-checklist/SKILL.md"
            ),
        ),
        (
            "review-readiness",
            "Bundled review-readiness skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/review-readiness/SKILL.md"
            ),
        ),
        (
            "routine-advisor",
            "Bundled routine-advisor skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/routine-advisor/SKILL.md"
            ),
        ),
        (
            "security-review",
            "Bundled security-review skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/security-review/SKILL.md"
            ),
        ),
        (
            "tech-debt-tracker",
            "Bundled tech-debt-tracker skill",
            include_str!(
                "../../../../../plugins/tools/phoenix-skills/bundled/tech-debt-tracker/SKILL.md"
            ),
        ),
    ];
    let mut seeded = 0usize;
    for (slug, desc, body) in bundled_skills {
        if unification
            .upsert_skill_doc(owner, slug, slug, desc, body, "bundled", None)
            .await
            .is_ok()
        {
            seeded += 1;
        }
    }
    let templates = [
        (
            "collaboration",
            "plan",
            include_str!(
                "../../../../../platform/utilities/phoenix-collaboration-mode-templates/templates/plan.md"
            ),
        ),
        (
            "collaboration",
            "default",
            include_str!(
                "../../../../../platform/utilities/phoenix-collaboration-mode-templates/templates/default.md"
            ),
        ),
        (
            "context",
            "compaction",
            include_str!(
                "../../../../../plugins/agents/phoenix-context-management/src/prompts/compaction.md"
            ),
        ),
        (
            "context",
            "compaction_summary",
            include_str!(
                "../../../../../plugins/agents/phoenix-context-management/src/prompts/compaction_summary.md"
            ),
        ),
    ];
    for (kind, name, body) in templates {
        if unification
            .upsert_prompt_template(owner, kind, name, body)
            .await
            .is_ok()
        {
            seeded += 1;
        }
    }
    seeded
}

async fn seed_defaults_route(State(state): State<AppState>, principal: Principal) -> Response {
    let count = seed_phase2_defaults(repo(&state), &owner_of(&principal)).await;
    Json(json!({ "ok": true, "seeded": count })).into_response()
}

/// SurrealDB `PluginStateStore` adapter for `phoenix-plugins::Registry`.
#[derive(Debug)]
pub struct SurrealPluginStateStore {
    unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
    owner_id: String,
    handle: tokio::runtime::Handle,
}

impl SurrealPluginStateStore {
    pub fn new(
        unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
        owner_id: impl Into<String>,
        handle: tokio::runtime::Handle,
    ) -> Self {
        Self {
            unification,
            owner_id: owner_id.into(),
            handle,
        }
    }
}

impl phoenix_plugins::PluginStateStore for SurrealPluginStateStore {
    fn load(&self) -> std::result::Result<phoenix_plugins::RegistryState, phoenix_plugins::RegistryError> {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let rows = tokio::task::block_in_place(|| {
            self.handle.block_on(repo.list_plugin_states(&owner))
        })
        .map_err(|e| phoenix_plugins::RegistryError::Io(e.to_string()))?;
        let mut state = phoenix_plugins::RegistryState::default();
        for row in rows {
            if let Some(cfg) = row.config_json {
                if let Ok(parsed) = serde_json::from_str(&cfg) {
                    state.plugins.insert(row.plugin_id, parsed);
                }
            }
        }
        Ok(state)
    }

    fn save(&self, state: &phoenix_plugins::RegistryState) -> std::result::Result<(), phoenix_plugins::RegistryError> {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let entries: Vec<(String, bool, String)> = state
            .plugins
            .iter()
            .filter_map(|(id, pkg)| {
                serde_json::to_string(pkg).ok().map(|json| (id.clone(), pkg.enabled, json))
            })
            .collect();
        tokio::task::block_in_place(|| {
            self.handle.block_on(async move {
                for (id, enabled, json) in entries {
                    let _ = repo.upsert_plugin_state(&owner, &id, enabled, Some(&json)).await;
                }
            })
        });
        Ok(())
    }
}

async fn list_audit_events(State(state): State<AppState>) -> Response {
    let db = state.store.engine().db();
    let mut resp = match db
        .query("SELECT kind, target_id, event_name, at FROM unification_audit ORDER BY at DESC LIMIT 100;")
        .await
    {
        Ok(r) => r,
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let rows: Vec<Value> = resp.take(0).unwrap_or_default();
    Json(json!({ "ok": true, "data": rows })).into_response()
}

/// SurrealDB `RecipeStoreBackend` adapter for `phoenix-recipes`.
#[derive(Debug)]
pub struct SurrealRecipeStoreBackend {
    unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
    owner_id: String,
    handle: tokio::runtime::Handle,
}

impl SurrealRecipeStoreBackend {
    pub fn new(
        unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
        owner_id: impl Into<String>,
        handle: tokio::runtime::Handle,
    ) -> Self {
        Self {
            unification,
            owner_id: owner_id.into(),
            handle,
        }
    }
}

impl phoenix_recipes::loader::RecipeStoreBackend for SurrealRecipeStoreBackend {
    fn save(&self, slug: &str, yaml: &str) -> std::result::Result<(), phoenix_recipes::RecipeError> {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let slug = slug.to_string();
        let yaml = yaml.to_string();
        tokio::task::block_in_place(|| {
            self.handle.block_on(async move {
                repo.upsert_recipe_doc(&owner, &slug, &slug, "", &yaml, None)
                    .await
                    .map(|_| ())
            })
        })
        .map_err(|e| phoenix_recipes::RecipeError::Io {
            path: std::path::PathBuf::from(format!("surreal://recipe_doc/{slug}")),
            source: std::io::Error::new(std::io::ErrorKind::Other, e.to_string()),
        })
    }
}

/// SurrealDB `LedgerBackend` adapter for `phoenix-learning::ledger::SkillLedger`.
#[derive(Debug)]
pub struct SurrealLedgerBackend {
    unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
    owner_id: String,
    handle: tokio::runtime::Handle,
}

impl SurrealLedgerBackend {
    pub fn new(
        unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
        owner_id: impl Into<String>,
        handle: tokio::runtime::Handle,
    ) -> Self {
        Self {
            unification,
            owner_id: owner_id.into(),
            handle,
        }
    }
}

impl phoenix_learning::ledger::LedgerBackend for SurrealLedgerBackend {
    fn append(
        &self,
        entry: &phoenix_learning::ledger::LedgerEntry,
    ) -> std::result::Result<(), phoenix_learning::ledger::LedgerError> {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let id = entry.id.clone();
        let name = entry.name.clone();
        let body = serde_json::to_string(entry)
            .map_err(|e| phoenix_learning::ledger::LedgerError::Format(e.to_string()))?;
        tokio::task::block_in_place(|| {
            self.handle.block_on(async move {
                repo.upsert_learning_entry(&owner, &id, "skill_ledger", &name, &body, None)
                    .await
                    .map(|_| ())
            })
        })
        .map_err(|e| phoenix_learning::ledger::LedgerError::Format(e.to_string()))
    }

    fn entries(
        &self,
    ) -> std::result::Result<
        Vec<phoenix_learning::ledger::LedgerEntry>,
        phoenix_learning::ledger::LedgerError,
    > {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let rows = tokio::task::block_in_place(|| {
            self.handle
                .block_on(repo.list_learning_entries(&owner, "skill_ledger", 500))
        })
        .map_err(|e| phoenix_learning::ledger::LedgerError::Format(e.to_string()))?;
        let mut entries = Vec::new();
        for row in rows {
            if let Ok(parsed) = serde_json::from_str::<phoenix_learning::ledger::LedgerEntry>(&row.body) {
                entries.push(parsed);
            }
        }
        Ok(entries)
    }
}

/// SurrealDB `ModelCatalogCacheBackend` adapter for `phoenix-models::model_catalog::cache`.
#[derive(Debug)]
pub struct SurrealModelCatalogCacheBackend {
    unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
    owner_id: String,
    handle: tokio::runtime::Handle,
}

impl SurrealModelCatalogCacheBackend {
    pub fn new(
        unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
        owner_id: impl Into<String>,
        handle: tokio::runtime::Handle,
    ) -> Self {
        Self {
            unification,
            owner_id: owner_id.into(),
            handle,
        }
    }
}

impl phoenix_models::model_catalog::cache::ModelCatalogCacheBackend
    for SurrealModelCatalogCacheBackend
{
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let ns = format!("models.catalog_cache.{key}");
        let rec = tokio::task::block_in_place(|| {
            self.handle.block_on(repo.get_operator_pref(&owner, &ns))
        })
        .ok()??;
        let text = rec.payload.as_str()?;
        Some(text.as_bytes().to_vec())
    }

    fn set(&self, key: &str, bytes: &[u8]) -> std::result::Result<(), String> {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let ns = format!("models.catalog_cache.{key}");
        let text = String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())?;
        tokio::task::block_in_place(|| {
            self.handle
                .block_on(repo.upsert_operator_pref(&owner, &ns, Value::String(text)))
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
    }

    fn delete(&self, key: &str) {
        let repo = self.unification.clone();
        let owner = self.owner_id.clone();
        let ns = format!("models.catalog_cache.{key}");
        let _ = tokio::task::block_in_place(|| {
            self.handle
                .block_on(repo.upsert_operator_pref(&owner, &ns, Value::Null))
        });
    }
}

/// Wire all SurrealDB unification adapters and seed bundled defaults at host startup.
pub async fn wire_surreal_adapters(
    unification: std::sync::Arc<phoenix_storage_surrealdb::SurrealUnificationRepository>,
    owner_id: &str,
) -> usize {
    let handle = tokio::runtime::Handle::current();
    phoenix_plugins::registry::set_default_plugin_state_store(std::sync::Arc::new(
        SurrealPluginStateStore::new(unification.clone(), owner_id, handle.clone()),
    ));
    phoenix_recipes::loader::set_recipe_store_backend(std::sync::Arc::new(
        SurrealRecipeStoreBackend::new(unification.clone(), owner_id, handle.clone()),
    ));
    phoenix_learning::ledger::set_ledger_backend(std::sync::Arc::new(
        SurrealLedgerBackend::new(unification.clone(), owner_id, handle.clone()),
    ));
    phoenix_models::model_catalog::cache::set_model_catalog_cache_backend(std::sync::Arc::new(
        SurrealModelCatalogCacheBackend::new(unification.clone(), owner_id, handle),
    ));
    seed_phase2_defaults(&unification, owner_id).await
}

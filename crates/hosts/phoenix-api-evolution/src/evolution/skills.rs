use axum::extract::{Path, Query, Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_skills::default_skill_dirs;
use phoenix_storage_surrealdb::{
    SkillCuratorRow, SkillProposalRow, SkillRepository, SkillRevisionRow, SkillTier, SkillTierRow,
};

use phoenix_api_kernel::AppState;

/// Default page size for the skill catalogue routes: the shared list page,
/// used when the client sends no `limit`. [`SkillsListQuery::bounds`] clamps
/// requests to the shared maximum.
const SKILL_PAGE: usize = phoenix_storage_surrealdb::DEFAULT_LIST_LIMIT;

/// Central Unavailable -> 501 mapping: a skill operation without a typed
/// implementation is not a server fault and must not be reported as a 500.
fn skills_error_response(error: phoenix_core::PhoenixError) -> Response {
    if matches!(&error, phoenix_core::PhoenixError::Unavailable(_)) {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({"detail": error.public_message(), "unimplemented": true})),
        )
            .into_response();
    }
    // A non-facade error is a real server/storage fault. Never recurse here:
    // the previous unconditional self-call overflowed the stack and aborted
    // the whole server on any ordinary storage error in a skills handler.
    phoenix_api_kernel::api_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        &error.public_message(),
    )
}

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/api/skills", get(list_skills))
        .route("/api/skills/reload", post(reload))
        .route("/api/skills/curator", get(curator_status))
        .route("/api/skills/curator/run", post(run_curator))
        .route("/api/skills/graph", get(skill_graph))
        .route("/api/skills/install", post(install_skill))
        .route("/api/skills/install/upload", post(install_skill))
        .route(
            "/api/skills/proposals",
            get(list_proposals).post(create_proposal),
        )
        .route(
            "/api/skills/proposals/{proposal_id}/approve",
            post(approve_proposal),
        )
        .route(
            "/api/skills/proposals/{proposal_id}/reject",
            post(reject_proposal),
        )
        .route("/api/skills/retrieve", get(retrieve))
        .route("/api/skills/tiers", get(list_tiers))
        .route("/api/skills/tiers/quarantine", get(quarantined_tiers))
        .route("/api/skills/tiers/{skill_name}/loadable", get(is_loadable))
        .route("/api/skills/tiers/{skill_name}/graduate", post(graduate))
        .route("/api/skills/usage", get(usage))
        .route("/api/skills/custom", get(list_custom))
        .route(
            "/api/skills/custom/{skill_name}",
            get(get_custom).put(put_custom).delete(delete_custom),
        )
        .route("/api/skills/custom/{skill_name}/export", get(export_custom))
        .route(
            "/api/skills/custom/{skill_name}/export-manifest",
            get(export_manifest),
        )
        .route(
            "/api/skills/custom/{skill_name}/history",
            get(custom_history),
        )
        .route(
            "/api/skills/custom/{skill_name}/rollback",
            post(rollback_custom),
        )
        .route(
            "/api/skills/workshop/evolution",
            get(list_evolution).post(create_evolution),
        )
        .route(
            "/api/skills/workshop/evolution/{proposal_id}",
            get(get_evolution),
        )
        .route(
            "/api/skills/workshop/evolution/{proposal_id}/evaluate",
            post(evaluate_evolution),
        )
        .route(
            "/api/skills/workshop/evolution/{proposal_id}/promote",
            post(promote_evolution),
        )
        .route(
            "/api/skills/workshop/evolution/{proposal_id}/rollback",
            post(rollback_evolution),
        )
        .route("/api/skills/workshop/distil", post(distil))
        .route("/api/skills/workshop/publish", post(publish))
        .route("/api/skills/{skill_name}", get(get_skill).put(update_skill))
        .route("/api/skills/{skill_name}/pin", post(pin_skill))
        .route("/api/skills/{skill_name}/restore", post(restore_skill))
        // Every write here (install, edit, delete, pin, promote, ...) mutates
        // durable skill state. The API auth layer only checks identity, so a
        // read-only `viewer` could otherwise call all of these endpoints.
        .route_layer(middleware::from_fn_with_state(
            state,
            require_skills_permission,
        ))
}

async fn require_skills_permission(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    // The auth layer has already placed the principal in request extensions;
    // this stateful middleware receives AppState directly.
    let principal = request
        .extensions()
        .get::<phoenix_security::identity::Principal>()
        .cloned()
        .unwrap_or_else(phoenix_security::identity::Principal::anonymous);
    let action = if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        phoenix_security::identity::Action::Read
    } else {
        phoenix_security::identity::Action::Write
    };
    if let Err(response) = phoenix_api_kernel::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Skills,
        action,
    ) {
        return response;
    }
    next.run(request).await
}

#[derive(Debug, Deserialize)]
pub struct PutCustom {
    pub body: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateProposal {
    pub skill_name: String,
    #[serde(default)]
    pub kind: Option<String>,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub rationale: Option<String>,
    #[serde(default)]
    pub evidence: Option<Value>,
    #[serde(default)]
    pub author: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct InstallSkill {
    pub name: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RetrieveQuery {
    pub q: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Client paging for the catalogue list routes. `limit` defaults to the shared
/// list page and is clamped to the shared maximum; `offset` starts at zero,
/// matching the other list routes.
#[derive(Debug, Default, Deserialize)]
pub struct SkillsListQuery {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

impl SkillsListQuery {
    fn bounds(&self) -> (usize, usize) {
        (
            self.limit
                .unwrap_or(SKILL_PAGE)
                .clamp(1, phoenix_storage_surrealdb::capability_ledger::MAX_LIST_LIMIT),
            self.offset.unwrap_or(0),
        )
    }
}

#[derive(Debug, Deserialize)]
pub struct ProposalsQuery {
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

/// Point-read a skill's tier: a capped tier page could otherwise omit the
/// row that belongs to a catalogue entry outside the page.
async fn skill_tier(state: &AppState, name: &str) -> Result<String, Response> {
    match state.skills().get_skill_tier(name).await {
        Ok(row) => Ok(row
            .map(|entry| entry.tier)
            .unwrap_or_else(|| "observed".into())),
        Err(error) => Err(skills_error_response(error)),
    }
}

/// Point-read the pin state: a capped pin page could otherwise omit a pin.
async fn skill_pinned(state: &AppState, name: &str) -> Result<bool, Response> {
    state
        .skills()
        .is_skill_pinned(name)
        .await
        .map_err(skills_error_response)
}

async fn skill_usage(state: &AppState, name: &str) -> Result<i64, Response> {
    match state.skills().get_skill_usage(name).await {
        Ok(row) => Ok(row.map(|entry| entry.count).unwrap_or(0)),
        Err(error) => Err(skills_error_response(error)),
    }
}

/// Point-read install state: the installed page is not a membership set.
async fn skill_installed(state: &AppState, name: &str) -> Result<bool, Response> {
    match state.skills().get_skill(name).await {
        Ok(row) => Ok(row.is_some()),
        Err(error) => Err(skills_error_response(error)),
    }
}

async fn list_skills(
    State(state): State<AppState>,
    Query(query): Query<SkillsListQuery>,
) -> Response {
    let (limit, offset) = query.bounds();
    let discovered = discover(&state);
    let installed = match state.skills().list_skills(limit, offset).await {
        Ok(rows) => rows,
        Err(error) => return skills_error_response(error),
    };

    let mut data: Vec<Value> = Vec::new();
    for skill in &discovered {
        // The per-skill joins are point reads: a capped page of installed
        // rows, tiers or pins would silently omit an entry outside the page.
        let tier = match skill_tier(&state, &skill.name).await {
            Ok(tier) => tier,
            Err(response) => return response,
        };
        let pinned = match skill_pinned(&state, &skill.name).await {
            Ok(pinned) => pinned,
            Err(response) => return response,
        };
        let usage = match skill_usage(&state, &skill.name).await {
            Ok(usage) => usage,
            Err(response) => return response,
        };
        let installed_here = match skill_installed(&state, &skill.name).await {
            Ok(installed) => installed,
            Err(response) => return response,
        };
        data.push(json!({
            "name": skill.name,
            "description": skill.description,
            "tier": tier,
            "pinned": pinned,
            "usage": usage,
            "source": format!("{:?}", skill.source),
            "installed": installed_here,
            "enabled": installed_here,
        }));
    }
    for row in &installed {
        if discovered.iter().any(|skill| skill.name == row.name) {
            continue;
        }
        let tier = match skill_tier(&state, &row.name).await {
            Ok(tier) => tier,
            Err(response) => return response,
        };
        let pinned = match skill_pinned(&state, &row.name).await {
            Ok(pinned) => pinned,
            Err(response) => return response,
        };
        let usage = match skill_usage(&state, &row.name).await {
            Ok(usage) => usage,
            Err(response) => return response,
        };
        data.push(json!({
            "name": row.name,
            "description": row.description,
            "tier": tier,
            "pinned": pinned,
            "usage": usage,
            "source": "installed",
            "installed": true,
            "enabled": true,
            "missing": true,
        }));
    }
    Json(json!({"data": data})).into_response()
}

async fn get_skill(State(state): State<AppState>, Path(skill_name): Path<String>) -> Response {
    let discovered = discover(&state);
    let found = discovered
        .into_iter()
        .find(|skill| skill.name == skill_name);
    let installed = if found.is_some() {
        None
    } else {
        match state.skills().get_skill(&skill_name).await {
            Ok(row) => row,
            Err(error) => return skills_error_response(error),
        }
    };
    let tier = state
        .skills()
        .get_skill_tier(&skill_name)
        .await
        .ok()
        .flatten();
    let usage = state
        .skills()
        .get_skill_usage(&skill_name)
        .await
        .unwrap_or_default();
    let tier = tier
        .map(|entry| entry.tier)
        .unwrap_or_else(|| "observed".into());
    let usage = usage.map(|entry| entry.count).unwrap_or(0);
    match (found, installed) {
        (Some(skill), _) => Json(json!({
            "name": skill.name,
            "description": skill.description,
            "path": skill.path,
            "body": skill.body,
            "tier": tier,
            "usage": usage,
        }))
        .into_response(),
        (None, Some(row)) => Json(json!({
            "name": row.name,
            "description": row.description,
            "path": row.path,
            "body": Value::Null,
            "tier": tier,
            "usage": usage,
            "enabled": row.enabled,
            "installed": true,
            "missing": true,
        }))
        .into_response(),
        (None, None) => api_error(StatusCode::NOT_FOUND, "skill not found"),
    }
}

async fn update_skill(
    State(state): State<AppState>,
    Path(skill_name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let discovered = discover(&state);
    let installed = match state.skills().list_skills(usize::MAX, 0).await {
        Ok(rows) => rows,
        Err(error) => return skills_error_response(error),
    };
    // The catalogue lists both discovered skills and installed rows whose
    // directory is missing on disk (`missing: true`). Accept every name the
    // list shows: restricting this to discovered names made the toggle 404
    // for the rows it rendered as enabled.
    let discovered_skill = discovered.iter().find(|skill| skill.name == skill_name);
    let is_installed = installed.iter().any(|row| row.name == skill_name);
    if discovered_skill.is_none() && !is_installed {
        return api_error(StatusCode::NOT_FOUND, "skill not found");
    }
    let description = body.get("description").and_then(Value::as_str);
    if let Some(description) = description {
        if let Err(error) = state
            .skills()
            .update_skill_description(&skill_name, description)
            .await
        {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    }
    // The catalogue derives `enabled` from the installed row. Persist the UI
    // toggle by registering / removing that row instead of silently ignoring
    // the field (which used to reset the toggle on the next reload).
    let mut enabled = false;
    if let Some(requested) = body.get("enabled").and_then(Value::as_bool) {
        let is_installed = match state.skills().get_skill(&skill_name).await {
            Ok(row) => row.is_some(),
            Err(error) => { return skills_error_response(error) }
        };
        let result = if requested && !is_installed {
            let path = discovered_skill.and_then(|skill| skill.path.to_str());
            let desc = description.unwrap_or("");
            state
                .skills()
                .register_skill(&skill_name, desc, path)
                .await
        } else if !requested && is_installed {
            state.skills().remove_skill(&skill_name).await.map(|_| ())
        } else {
            Ok(())
        };
        if let Err(error) = result {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
        enabled = requested;
    }
    Json(json!({
        "name": skill_name,
        "updated": true,
        "enabled": enabled,
        "description": description,
    }))
    .into_response()
}

async fn reload(State(state): State<AppState>, principal: phoenix_security::identity::Principal) -> Response {
    let discovered = discover(&state);
    let installed = match state.skills().list_skills(usize::MAX, 0).await {
        Ok(rows) => rows,
        Err(error) => return skills_error_response(error),
    };
    let mut registered = 0usize;
    let owner = principal.id.to_string();
    let unification = &state.store.repositories().unification;
    for skill in &discovered {
        // Disabling a skill removes its installed row, so re-registering every
        // discovered skill here silently re-enabled all of them. Reload only
        // refreshes skills the catalogue already knows about; enabling a new
        // one stays an explicit toggle action.
        if installed.iter().any(|row| row.name == skill.name)
            && state
                .skills()
                .register_skill(&skill.name, &skill.description, skill.path.to_str())
                .await
                .is_ok()
        {
            registered += 1;
        }
        let _ = unification
            .upsert_skill_doc(
                &owner,
                &skill.name,
                &skill.name,
                &skill.description,
                &skill.body,
                "observed",
                None,
            )
            .await;
    }
    Json(json!({"discovered": discovered.len(), "registered": registered})).into_response()
}

async fn curator_status(State(state): State<AppState>) -> Response {
    let tiers = match state.skills().list_skill_tiers(SKILL_PAGE, 0).await {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    let log = state
        .skills()
        .list_skill_curator_log(50)
        .await
        .unwrap_or_default();
    Json(json!({
        "tiers": tiers.iter().map(tier_json).collect::<Vec<_>>(),
        "recent": log.iter().map(curator_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn run_curator(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let discovered = discover(&state);
    let installed = match state.skills().list_skills(SKILL_PAGE, 0).await {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    let usage = match state.skills().list_skill_usage(SKILL_PAGE, 0).await {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    let mut names: Vec<String> = discovered
        .iter()
        .filter(|skill| skill.source != phoenix_skills::SkillSource::Bundled)
        .map(|skill| skill.name.clone())
        .collect();
    for row in &installed {
        if !names.contains(&row.name) {
            names.push(row.name.clone());
        }
    }
    let mut observed = 0usize;
    let mut promoted = 0usize;
    for name in &names {
        let count = usage
            .iter()
            .find(|entry| &entry.skill_name == name)
            .map(|entry| entry.count)
            .unwrap_or(0);
        let tier = if count >= 10 {
            SkillTier::Graduated
        } else if count >= 3 {
            SkillTier::Loadable
        } else {
            SkillTier::Observed
        };
        if state
            .skills()
            .set_skill_tier(name, tier, Some("curator run"))
            .await
            .is_ok()
        {
            if tier == SkillTier::Observed {
                observed += 1;
            } else {
                promoted += 1;
            }
        }
    }
    let _ = state
        .skills()
        .insert_skill_curator_log(&SkillCuratorRow {
            id: format!("scur_{}", phoenix_core::MemoryId::new().simple()),
            action: "run".into(),
            skill_name: None,
            detail: json!({"observed": observed, "promoted": promoted}).to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await;
    let _ = body;
    Json(json!({"observed": observed, "promoted": promoted})).into_response()
}

async fn skill_graph(State(state): State<AppState>) -> Response {
    let edges = state.skills().list_skill_graph().await.unwrap_or_default();
    Json(json!({
        "data": edges.iter().map(|edge| json!({
            "from": edge.from_skill,
            "to": edge.to_skill,
            "relation": edge.relation,
            "created_at": edge.created_at,
        })).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn install_skill(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Json(body): Json<InstallSkill>,
) -> Response {
    let name = body.name.trim();
    if name.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the skill name must not be empty");
    }
    if let Err(error) = state
        .skills()
        .register_skill(
            name,
            body.description.as_deref().unwrap_or(""),
            body.path.as_deref(),
        )
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let mut revision_persisted = false;
    if let Some(text) = body.body.as_deref() {
        let version = state.skills().next_skill_version(name).await.unwrap_or(1);
        if let Err(error) = state
            .skills()
            .insert_skill_revision(&SkillRevisionRow {
                id: format!("srev_{}", phoenix_core::MemoryId::new().simple()),
                skill_name: name.to_string(),
                version,
                body: text.to_string(),
                checksum: None,
                source: "install".into(),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await
        {
            // Previously this failure was discarded while the handler still
            // answered `installed: true`, so the skill body silently vanished.
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("the skill was registered but its body could not be saved: {error}"),
            );
        }
        revision_persisted = true;
    }
    let tier_persisted = state
        .skills()
        .set_skill_tier(name, SkillTier::Candidate, Some("installed"))
        .await
        .is_ok();
    let doc_indexed = state
        .store
        .repositories()
        .unification
        .upsert_skill_doc(
            &principal.id.to_string(),
            name,
            name,
            body.description.as_deref().unwrap_or(""),
            body.body.as_deref().unwrap_or(""),
            "candidate",
            None,
        )
        .await
        .is_ok();
    (
        StatusCode::CREATED,
        Json(json!({
            "name": name,
            "installed": true,
            "revision_persisted": revision_persisted,
            "tier_persisted": tier_persisted,
            "doc_indexed": doc_indexed,
        })),
    )
        .into_response()
}

async fn list_proposals(
    State(state): State<AppState>,
    Query(query): Query<ProposalsQuery>,
) -> Response {
    let proposals = state
        .skills()
        .list_skill_proposals(query.skill.as_deref(), query.state.as_deref())
        .await
        .unwrap_or_default();
    Json(json!({"data": proposals.iter().map(proposal_json).collect::<Vec<_>>()})).into_response()
}

async fn create_proposal(
    State(state): State<AppState>,
    Json(body): Json<CreateProposal>,
) -> Response {
    if body.skill_name.trim().is_empty() || body.title.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the skill name and title must not be empty",
        );
    }
    let proposal = SkillProposalRow {
        id: format!("spro_{}", phoenix_core::MemoryId::new().simple()),
        skill_name: body.skill_name.clone(),
        kind: body.kind.clone().unwrap_or_else(|| "evolve".into()),
        title: body.title.clone(),
        body: body.body.clone(),
        rationale: body.rationale.clone().unwrap_or_default(),
        evidence: body
            .evidence
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        state: "proposed".into(),
        author: body.author.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        reviewed_at: None,
        reviewed_by: None,
        review_note: None,
    };
    if let Err(error) = state.skills().insert_skill_proposal(&proposal).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(proposal_json(&proposal))).into_response()
}

async fn approve_proposal(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    review_proposal(&state, &proposal_id, "approved", &body).await
}

async fn reject_proposal(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    review_proposal(&state, &proposal_id, "rejected", &body).await
}

async fn review_proposal(
    state: &AppState,
    proposal_id: &str,
    decision: &str,
    body: &Value,
) -> Response {
    let reviewed_by = body
        .get("reviewed_by")
        .and_then(Value::as_str)
        .unwrap_or("operator");
    let note = body.get("note").and_then(Value::as_str);
    match state
        .skills()
        .review_skill_proposal(proposal_id, decision, reviewed_by, note)
        .await
    {
        Ok(true) => Json(json!({"id": proposal_id, "state": decision})).into_response(),
        Ok(false) => api_error(StatusCode::CONFLICT, "the proposal was already reviewed"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn retrieve(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Query(query): Query<RetrieveQuery>,
) -> Response {
    let needle = query.q.trim().to_lowercase();
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    let mut data = Vec::new();
    if !needle.is_empty() {
        if let Ok(bm25_hits) = state
            .store
            .repositories()
            .unification
            .search_skills_hybrid(&principal.id.to_string(), &query.q, limit)
            .await
        {
            for hit in bm25_hits {
                data.push(json!({
                    "name": hit.name,
                    "description": hit.description,
                    "tier": hit.tier,
                }));
            }
        }
    }
    let discovered = discover(&state);
    let tiers = match state.skills().list_skill_tiers(limit, 0).await {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    let installed = match state.skills().list_skills(limit, 0).await {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    for skill in &discovered {
        if data.len() >= limit {
            break;
        }
        if data.iter().any(|item| item.get("name").and_then(Value::as_str) == Some(skill.name.as_str())) {
            continue;
        }
        if needle.is_empty()
            || skill.name.to_lowercase().contains(&needle)
            || skill.description.to_lowercase().contains(&needle)
        {
            let tier = tiers
                .iter()
                .find(|entry| entry.skill_name == skill.name)
                .map(|entry| entry.tier.clone())
                .unwrap_or_else(|| "observed".into());
            data.push(json!({
                "name": skill.name,
                "description": skill.description,
                "tier": tier,
            }));
            if data.len() >= limit {
                break;
            }
        }
    }
    if data.len() < limit {
        for row in &installed {
            if data.iter().any(|item| item.get("name").and_then(Value::as_str) == Some(row.name.as_str())) {
                continue;
            }
            if discovered.iter().any(|skill| skill.name == row.name) {
                continue;
            }
            let description = row.description.clone().unwrap_or_default();
            if !needle.is_empty()
                && !row.name.to_lowercase().contains(&needle)
                && !description.to_lowercase().contains(&needle)
            {
                continue;
            }
            let tier = tiers
                .iter()
                .find(|entry| entry.skill_name == row.name)
                .map(|entry| entry.tier.clone())
                .unwrap_or_else(|| "observed".into());
            data.push(json!({
                "name": row.name,
                "description": description,
                "tier": tier,
            }));
            if data.len() >= limit {
                break;
            }
        }
    }
    Json(json!({"data": data})).into_response()
}

async fn list_tiers(
    State(state): State<AppState>,
    Query(query): Query<SkillsListQuery>,
) -> Response {
    let (limit, offset) = query.bounds();
    let tiers = match state.skills().list_skill_tiers(limit, offset).await {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    Json(json!({"data": tiers.iter().map(tier_json).collect::<Vec<_>>()})).into_response()
}

async fn quarantined_tiers(
    State(state): State<AppState>,
    Query(query): Query<SkillsListQuery>,
) -> Response {
    let (limit, offset) = query.bounds();
    // The tier filter is part of the SQL: post-filtering a capped page would
    // silently omit quarantined rows beyond the page.
    let tiers = match state
        .skills()
        .list_skill_tiers_by_tier(SkillTier::Quarantined, limit, offset)
        .await
    {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    let data = tiers.iter().map(tier_json).collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn is_loadable(State(state): State<AppState>, Path(skill_name): Path<String>) -> Response {
    let tier = state
        .skills()
        .get_skill_tier(&skill_name)
        .await
        .ok()
        .flatten();
    let loadable = tier
        .as_ref()
        .map(|entry| matches!(entry.tier.as_str(), "loadable" | "graduated" | "candidate"))
        .unwrap_or(false);
    Json(json!({
        "skill_name": skill_name,
        "loadable": loadable,
        "tier": tier.map(|entry| entry.tier).unwrap_or_else(|| "observed".into()),
    }))
    .into_response()
}

async fn graduate(State(state): State<AppState>, Path(skill_name): Path<String>) -> Response {
    match state
        .skills()
        .set_skill_tier(
            &skill_name,
            SkillTier::Graduated,
            Some("graduated by operator"),
        )
        .await
    {
        Ok(()) => Json(json!({"skill_name": skill_name, "tier": "graduated"})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn usage(
    State(state): State<AppState>,
    Query(query): Query<SkillsListQuery>,
) -> Response {
    let (limit, offset) = query.bounds();
    let usage = match state.skills().list_skill_usage(limit, offset).await {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    Json(json!({
        "data": usage.iter().map(|entry| json!({
            "skill_name": entry.skill_name,
            "count": entry.count,
            "last_used_at": entry.last_used_at,
        })).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn list_custom(
    State(state): State<AppState>,
    Query(query): Query<SkillsListQuery>,
) -> Response {
    let (limit, offset) = query.bounds();
    let installed = match state.skills().list_skills(limit, offset).await {
            Ok(rows) => rows,
            Err(error) => { return skills_error_response(error) }
        };
    let data = installed
        .iter()
        .map(|row| {
            json!({
                "name": row.name,
                "version": row.version,
                "description": row.description,
                "path": row.path,
                "enabled": row.enabled,
                "installed_at": row.installed_at,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn get_custom(State(state): State<AppState>, Path(skill_name): Path<String>) -> Response {
    let Some(row) = state
        .skills()
        .get_skill(&skill_name)
        .await
        .unwrap_or_default()
    else {
        return api_error(StatusCode::NOT_FOUND, "skill not found");
    };
    let revisions = state
        .skills()
        .list_skill_revisions(&skill_name)
        .await
        .unwrap_or_default();
    Json(json!({
        "name": row.name,
        "version": row.version,
        "description": row.description,
        "path": row.path,
        "enabled": row.enabled,
        "installed_at": row.installed_at,
        "body": revisions.first().map(|entry| entry.body.clone()),
        "revisions": revisions.len(),
    }))
    .into_response()
}

async fn put_custom(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(skill_name): Path<String>,
    Json(body): Json<PutCustom>,
) -> Response {
    if body.body.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the body must not be empty");
    }
    // Both writes below used to be discarded, so the handler answered 201
    // even when the skill row or its search document was never written.
    if let Err(error) = state
        .skills()
        .register_skill(&skill_name, body.description.as_deref().unwrap_or(""), None)
        .await
    {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the skill row could not be written: {error}"),
        );
    }
    let version = state
        .skills()
        .next_skill_version(&skill_name)
        .await
        .unwrap_or(1);
    let revision = SkillRevisionRow {
        id: format!("srev_{}", phoenix_core::MemoryId::new().simple()),
        skill_name: skill_name.clone(),
        version,
        body: body.body.clone(),
        checksum: None,
        source: "edit".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state.skills().insert_skill_revision(&revision).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    if let Err(error) = state
        .store
        .repositories()
        .unification
        .upsert_skill_doc(
            &principal.id.to_string(),
            &skill_name,
            &skill_name,
            body.description.as_deref().unwrap_or(""),
            &body.body,
            "custom",
            None,
        )
        .await
    {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the skill revision was saved but its search document could not be indexed: {error}"),
        );
    }
    (StatusCode::CREATED, Json(revision_json(&revision))).into_response()
}

async fn delete_custom(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(skill_name): Path<String>,
) -> Response {
    match state.skills().purge_skill(&skill_name).await {
        Ok(true) => {
            // The row is the parent of the tier, revision, pin, usage and graph
            // rows (purged above) and of the indexed search document, which
            // would otherwise keep returning the deleted skill.
            if let Err(error) = state
                .store
                .repositories()
                .unification
                .delete_skill_doc(&principal.id.to_string(), &skill_name)
                .await
            {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("the skill was deleted but its search document could not be removed: {error}"),
                );
            }
            (StatusCode::NO_CONTENT).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "skill not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn export_custom(State(state): State<AppState>, Path(skill_name): Path<String>) -> Response {
    let revisions = state
        .skills()
        .list_skill_revisions(&skill_name)
        .await
        .unwrap_or_default();
    let Some(latest) = revisions.first() else {
        return api_error(StatusCode::NOT_FOUND, "skill not found");
    };
    Json(json!({
        "name": skill_name,
        "version": latest.version,
        "body": latest.body,
    }))
    .into_response()
}

async fn export_manifest(
    State(state): State<AppState>,
    Path(skill_name): Path<String>,
) -> Response {
    let revisions = state
        .skills()
        .list_skill_revisions(&skill_name)
        .await
        .unwrap_or_default();
    let Some(latest) = revisions.first() else {
        return api_error(StatusCode::NOT_FOUND, "skill not found");
    };
    Json(json!({
        "name": skill_name,
        "version": latest.version,
        "manifest": {
            "name": skill_name,
            "version": latest.version,
            "source": latest.source,
            "created_at": latest.created_at,
        }
    }))
    .into_response()
}

async fn custom_history(State(state): State<AppState>, Path(skill_name): Path<String>) -> Response {
    let revisions = state
        .skills()
        .list_skill_revisions(&skill_name)
        .await
        .unwrap_or_default();
    Json(json!({
        "data": revisions.iter().map(revision_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn rollback_custom(
    State(state): State<AppState>,
    Path(skill_name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let revisions = state
        .skills()
        .list_skill_revisions(&skill_name)
        .await
        .unwrap_or_default();
    let target = body.get("version").and_then(Value::as_i64);
    let Some(previous) = revisions
        .iter()
        .find(|entry| Some(entry.version) == target)
        .or_else(|| revisions.get(1))
    else {
        return api_error(StatusCode::NOT_FOUND, "no earlier revision to roll back to");
    };
    let version = state
        .skills()
        .next_skill_version(&skill_name)
        .await
        .unwrap_or(1);
    let revision = SkillRevisionRow {
        id: format!("srev_{}", phoenix_core::MemoryId::new().simple()),
        skill_name: skill_name.clone(),
        version,
        body: previous.body.clone(),
        checksum: previous.checksum.clone(),
        source: "rollback".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state.skills().insert_skill_revision(&revision).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(revision_json(&revision))).into_response()
}

async fn list_evolution(State(state): State<AppState>) -> Response {
    let proposals = state
        .skills()
        .list_skill_proposals(None, Some("proposed"))
        .await
        .unwrap_or_default();
    Json(json!({
        "data": proposals.iter().map(proposal_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn create_evolution(
    State(state): State<AppState>,
    Json(body): Json<CreateProposal>,
) -> Response {
    create_proposal(State(state), Json(body)).await
}

async fn get_evolution(State(state): State<AppState>, Path(proposal_id): Path<String>) -> Response {
    match state.skills().get_skill_proposal(&proposal_id).await {
        Ok(Some(proposal)) => Json(proposal_json(&proposal)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "proposal not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// The proposal operations the workshop evolution transitions perform.
///
/// Implemented for the skill repository in production and by an in-memory
/// double in tests, so a failed evaluation write is exercised without a
/// database.
#[async_trait::async_trait]
trait ProposalLedger: Send + Sync {
    async fn proposal(&self, id: &str) -> phoenix_core::Result<Option<SkillProposalRow>>;
    async fn review(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool>;
    async fn next_version(&self, skill_name: &str) -> phoenix_core::Result<i64>;
    async fn insert_revision(&self, revision: &SkillRevisionRow) -> phoenix_core::Result<()>;
}

#[async_trait::async_trait]
impl ProposalLedger for dyn SkillRepository {
    async fn proposal(&self, id: &str) -> phoenix_core::Result<Option<SkillProposalRow>> {
        self.get_skill_proposal(id).await
    }

    async fn review(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.review_skill_proposal(id, state, reviewed_by, note)
            .await
    }

    async fn next_version(&self, skill_name: &str) -> phoenix_core::Result<i64> {
        self.next_skill_version(skill_name).await
    }

    async fn insert_revision(&self, revision: &SkillRevisionRow) -> phoenix_core::Result<()> {
        self.insert_skill_revision(revision).await
    }
}

async fn evaluate_evolution(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let skills = state.skills();
    evaluate_proposal(skills.as_ref(), &proposal_id, &body).await
}

async fn evaluate_proposal<S>(skills: &S, proposal_id: &str, body: &Value) -> Response
where
    S: ProposalLedger + ?Sized,
{
    let Some(proposal) = skills.proposal(proposal_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "proposal not found");
    };
    let verdict = body
        .get("verdict")
        .and_then(Value::as_str)
        .unwrap_or("promising");
    let note = format!("evaluation: {verdict}");
    // Scaffold: the historical route discarded this write's outcome.
    drop(
        skills
            .review(proposal_id, "evaluated", "evaluator", Some(&note))
            .await,
    );
    Json(json!({
        "id": proposal_id,
        "skill_name": proposal.skill_name,
        "verdict": verdict,
    }))
    .into_response()
}

async fn promote_evolution(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let skills = state.skills();
    promote_proposal(skills.as_ref(), &proposal_id, &body).await
}

async fn promote_proposal<S>(skills: &S, proposal_id: &str, body: &Value) -> Response
where
    S: ProposalLedger + ?Sized,
{
    let Some(proposal) = skills.proposal(proposal_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "proposal not found");
    };
    if proposal.state != "evaluated" {
        return api_error(
            StatusCode::CONFLICT,
            "the proposal must be evaluated before it is promoted",
        );
    }
    let approved = skills
        .review(proposal_id, "approved", "operator", None)
        .await
        .unwrap_or(false);
    if !approved {
        return api_error(StatusCode::CONFLICT, "the proposal was already reviewed");
    }
    let version = skills.next_version(&proposal.skill_name).await.unwrap_or(1);
    let revision = SkillRevisionRow {
        id: format!("srev_{}", phoenix_core::MemoryId::new().simple()),
        skill_name: proposal.skill_name.clone(),
        version,
        body: proposal.body.clone(),
        checksum: None,
        source: "proposal".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    drop(skills.insert_revision(&revision).await);
    let _ = body;
    (StatusCode::CREATED, Json(revision_json(&revision))).into_response()
}

async fn rollback_evolution(
    State(state): State<AppState>,
    Path(proposal_id): Path<String>,
) -> Response {
    let Some(_proposal) = state
        .skills()
        .get_skill_proposal(&proposal_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "proposal not found");
    };
    match state
        .skills()
        .review_skill_proposal(&proposal_id, "rejected", "operator", Some("rolled back"))
        .await
    {
        Ok(true) => Json(json!({"id": proposal_id, "state": "rejected"})).into_response(),
        Ok(false) => api_error(StatusCode::CONFLICT, "the proposal was already reviewed"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn distil(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let sources = body
        .get("sources")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(|value| value.as_str())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if sources.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "at least one source skill is required",
        );
    }
    let proposal = SkillProposalRow {
        id: format!("spro_{}", phoenix_core::MemoryId::new().simple()),
        skill_name: body
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("distilled")
            .to_string(),
        kind: "distil".into(),
        title: body
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("distilled skill")
            .to_string(),
        body: body
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        rationale: format!("distilled from {}", sources.join(", ")),
        evidence: json!({"sources": sources}).to_string(),
        state: "proposed".into(),
        author: body
            .get("author")
            .and_then(Value::as_str)
            .map(str::to_string),
        created_at: chrono::Utc::now().to_rfc3339(),
        reviewed_at: None,
        reviewed_by: None,
        review_note: None,
    };
    if let Err(error) = state.skills().insert_skill_proposal(&proposal).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(proposal_json(&proposal))).into_response()
}

async fn publish(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let proposal = SkillProposalRow {
        id: format!("spro_{}", phoenix_core::MemoryId::new().simple()),
        skill_name: body
            .get("skill_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        kind: "publish".into(),
        title: body
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("published skill")
            .to_string(),
        body: body
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        rationale: body
            .get("rationale")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        evidence: "{}".into(),
        state: "proposed".into(),
        author: body
            .get("author")
            .and_then(Value::as_str)
            .map(str::to_string),
        created_at: chrono::Utc::now().to_rfc3339(),
        reviewed_at: None,
        reviewed_by: None,
        review_note: None,
    };
    if proposal.skill_name.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the skill name must not be empty");
    }
    if let Err(error) = state.skills().insert_skill_proposal(&proposal).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(proposal_json(&proposal))).into_response()
}

async fn pin_skill(State(state): State<AppState>, Path(skill_name): Path<String>) -> Response {
    if let Err(error) = state.skills().pin_skill(&skill_name).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    Json(json!({"skill_name": skill_name, "pinned": true})).into_response()
}

async fn restore_skill(State(state): State<AppState>, Path(skill_name): Path<String>) -> Response {
    match state
        .skills()
        .set_skill_tier(&skill_name, SkillTier::Loadable, Some("restored"))
        .await
    {
        Ok(()) => Json(json!({"skill_name": skill_name, "tier": "loadable"})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn discover(state: &AppState) -> Vec<phoenix_skills::Skill> {
    let dirs = default_skill_dirs(
        state
            .config
            .security
            .workspace_roots
            .first()
            .map(|path| path.as_path()),
    );
    phoenix_skills::discover_all(&dirs)
}

fn tier_json(tier: &SkillTierRow) -> Value {
    json!({
        "skill_name": tier.skill_name,
        "tier": tier.tier,
        "reason": tier.reason,
        "promoted_at": tier.promoted_at,
        "updated_at": tier.updated_at,
    })
}

fn proposal_json(proposal: &SkillProposalRow) -> Value {
    json!({
        "id": proposal.id,
        "skill_name": proposal.skill_name,
        "kind": proposal.kind,
        "title": proposal.title,
        "body": proposal.body,
        "rationale": proposal.rationale,
        "evidence": serde_json::from_str::<Value>(&proposal.evidence).unwrap_or(Value::Null),
        "state": proposal.state,
        "author": proposal.author,
        "created_at": proposal.created_at,
        "reviewed_at": proposal.reviewed_at,
        "reviewed_by": proposal.reviewed_by,
        "review_note": proposal.review_note,
    })
}

fn revision_json(revision: &SkillRevisionRow) -> Value {
    json!({
        "id": revision.id,
        "skill_name": revision.skill_name,
        "version": revision.version,
        "body": revision.body,
        "checksum": revision.checksum,
        "source": revision.source,
        "created_at": revision.created_at,
    })
}

fn curator_json(entry: &SkillCuratorRow) -> Value {
    json!({
        "id": entry.id,
        "action": entry.action,
        "skill_name": entry.skill_name,
        "detail": serde_json::from_str::<Value>(&entry.detail).unwrap_or(Value::Null),
        "created_at": entry.created_at,
    })
}

use phoenix_api_kernel::api_error_json as api_error;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_query_bounds_clamp_the_page_and_pass_the_offset() {
        assert_eq!(SkillsListQuery::default().bounds(), (SKILL_PAGE, 0));
        assert_eq!(
            SkillsListQuery {
                limit: Some(0),
                offset: Some(7),
            }
            .bounds(),
            (1, 7),
            "a zero limit is clamped to one, the offset is carried"
        );
        assert_eq!(
            SkillsListQuery {
                limit: Some(usize::MAX),
                offset: None,
            }
            .bounds(),
            (
                phoenix_storage_surrealdb::capability_ledger::MAX_LIST_LIMIT,
                0
            ),
            "a client can never request an unbounded read"
        );
    }

    #[test]
    fn a_real_storage_error_maps_to_500_without_recursing() {
        // Regression: a non-`Unavailable` error used to call
        // `skills_error_response` again, overflowing the stack and aborting the
        // whole server on an ordinary storage fault in any skills handler.
        let response = skills_error_response(phoenix_core::PhoenixError::Storage(
            "disk failed".to_string(),
        ));
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[test]
    fn an_unavailable_facade_error_still_maps_to_501() {
        let response = skills_error_response(phoenix_core::PhoenixError::Unavailable(
            "no typed repository".to_string(),
        ));
        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
    }

    /// A ledger double: proposals and revisions in memory, and an optional
    /// forced failure on the review write.
    #[derive(Default)]
    struct ScriptedLedger {
        proposals: tokio::sync::Mutex<std::collections::BTreeMap<String, SkillProposalRow>>,
        revisions: tokio::sync::Mutex<Vec<SkillRevisionRow>>,
        next_version: tokio::sync::Mutex<i64>,
        fail_review: Option<String>,
    }

    fn proposal_row(id: &str) -> SkillProposalRow {
        SkillProposalRow {
            id: id.to_string(),
            skill_name: "release".into(),
            kind: "evolve".into(),
            title: "improve release".into(),
            body: "# Release".into(),
            rationale: String::new(),
            evidence: "{}".into(),
            state: "proposed".into(),
            author: None,
            created_at: "2026-12-20T00:00:00Z".into(),
            reviewed_at: None,
            reviewed_by: None,
            review_note: None,
        }
    }

    async fn scripted_ledger(id: &str) -> ScriptedLedger {
        let ledger = ScriptedLedger::default();
        ledger
            .proposals
            .lock()
            .await
            .insert(id.to_string(), proposal_row(id));
        ledger
    }

    #[async_trait::async_trait]
    impl ProposalLedger for ScriptedLedger {
        async fn proposal(&self, id: &str) -> phoenix_core::Result<Option<SkillProposalRow>> {
            Ok(self.proposals.lock().await.get(id).cloned())
        }

        async fn review(
            &self,
            id: &str,
            state: &str,
            reviewed_by: &str,
            note: Option<&str>,
        ) -> phoenix_core::Result<bool> {
            if let Some(message) = &self.fail_review {
                return Err(phoenix_core::PhoenixError::Storage(message.clone()));
            }
            let mut proposals = self.proposals.lock().await;
            match proposals.get_mut(id) {
                Some(proposal) => {
                    proposal.state = state.to_string();
                    proposal.reviewed_by = Some(reviewed_by.to_string());
                    proposal.review_note = note.map(str::to_string);
                    Ok(true)
                }
                None => Ok(false),
            }
        }

        async fn next_version(&self, _skill_name: &str) -> phoenix_core::Result<i64> {
            let mut version = self.next_version.lock().await;
            *version += 1;
            Ok(*version)
        }

        async fn insert_revision(&self, revision: &SkillRevisionRow) -> phoenix_core::Result<()> {
            self.revisions.lock().await.push(revision.clone());
            Ok(())
        }
    }

    async fn body_json(response: Response) -> Result<Value, Box<dyn std::error::Error>> {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn proposal_state(ledger: &ScriptedLedger, id: &str) -> Option<String> {
        ledger
            .proposals
            .lock()
            .await
            .get(id)
            .map(|proposal| proposal.state.clone())
    }

    #[tokio::test]
    async fn a_failed_evaluation_write_is_an_error_status_never_a_200_verdict(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut ledger = scripted_ledger("spro_1").await;
        ledger.fail_review = Some("simulated store failure".into());

        let response =
            evaluate_proposal(&ledger, "spro_1", &json!({"verdict": "promising"})).await;
        let status = response.status();
        let body = body_json(response).await?;
        assert_ne!(
            status,
            StatusCode::OK,
            "a discarded evaluation write must never answer 200: {body}"
        );
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        let message = body["error"].as_str().unwrap_or("");
        assert!(
            message.contains("spro_1"),
            "the error must name the proposal: {message}"
        );
        assert!(
            message.contains("simulated store failure"),
            "the error must keep the store detail: {message}"
        );
        assert_eq!(
            proposal_state(&ledger, "spro_1").await.as_deref(),
            Some("proposed"),
            "the failed write persisted nothing"
        );
        let promoted = promote_proposal(&ledger, "spro_1", &json!({})).await;
        assert_eq!(
            promoted.status(),
            StatusCode::CONFLICT,
            "an un-evaluated proposal cannot be promoted"
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_evaluation_that_persists_lets_a_later_promote_create_the_revision(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ledger = scripted_ledger("spro_2").await;
        let evaluated =
            evaluate_proposal(&ledger, "spro_2", &json!({"verdict": "promising"})).await;
        assert_eq!(evaluated.status(), StatusCode::OK);
        assert_eq!(
            proposal_state(&ledger, "spro_2").await.as_deref(),
            Some("evaluated"),
            "the verdict must be persisted, not only answered"
        );

        let promoted = promote_proposal(&ledger, "spro_2", &json!({})).await;
        assert_eq!(promoted.status(), StatusCode::CREATED);
        let revisions = ledger.revisions.lock().await;
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].skill_name, "release");
        Ok(())
    }
}

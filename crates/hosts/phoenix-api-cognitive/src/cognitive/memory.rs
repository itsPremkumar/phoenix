use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use phoenix_storage_surrealdb::{
    EpisodicRow, ProceduralRow, ProspectiveRow, SemanticConflictRow, SemanticRow, WorkingRow,
};

use phoenix_api_kernel::{memory_owner_for_principal, AppState, Principal, ScopedAppState};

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
        .route("/api/memory/cognitive/conflicts", get(semantic_conflicts))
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
        .route("/api/memory/substrate", get(substrate_records))
        .route("/api/memory/substrate/remember", post(substrate_remember))
        .route("/api/memory/substrate/recall", post(substrate_recall))
        .route(
            "/api/memory/substrate/recall/feedback",
            post(substrate_recall_feedback),
        )
        .route(
            "/api/memory/substrate/prospective/due",
            get(substrate_due_intentions),
        )
        .route(
            "/api/memory/substrate/blackboard/{section}",
            get(substrate_blackboard_read)
                .post(substrate_blackboard_post)
                .delete(substrate_blackboard_clear),
        )
        .route(
            "/api/memory/substrate/blackboard/{section}/stream",
            get(substrate_blackboard_stream),
        )
        .route(
            "/api/memory/substrate/sensory/promote",
            post(substrate_sensory_promote),
        )
        .route(
            "/api/memory/substrate/lifecycle/watermark",
            get(substrate_lifecycle_watermark),
        )
        .route(
            "/api/memory/substrate/lifecycle/run",
            post(substrate_lifecycle_run),
        )
        .route("/api/memory/substrate/export", get(substrate_export_bundle))
        .route(
            "/api/memory/substrate/import",
            post(substrate_import_bundle),
        )
        .route("/api/memory/substrate/benchmark", post(substrate_benchmark))
        .route(
            "/api/memory/substrate/parametric",
            get(substrate_parametric_list).post(substrate_parametric_upsert),
        )
        .route("/api/memory/substrate/{record_id}", get(substrate_record))
        .route(
            "/api/memory/substrate/{record_id}/forget",
            post(substrate_forget),
        )
        .route(
            "/api/memory/substrate/{record_id}/corroborate",
            post(substrate_corroborate),
        )
        .route(
            "/api/memory/substrate/{record_id}/outcome",
            post(substrate_procedure_outcome),
        )
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateQuery {
    #[serde(default)]
    pub pillar: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    /// Opaque `next_cursor` from a previous browse response.
    #[serde(default)]
    pub cursor: Option<String>,
    /// Also show superseded rows in the default live browse.
    #[serde(default)]
    pub include_superseded: bool,
}

/// Default browse page size and the read window one browse request scans.
/// The window bounds the work; when it fills up, the total is a lower bound
/// and the response says `capped: true` instead of pretending it is exact.
const SUBSTRATE_BROWSE_PAGE: usize = 50;
const SUBSTRATE_BROWSE_SCAN_LIMIT: usize = 1_000;

struct SubstrateBrowse {
    records: Vec<phoenix_storage_surrealdb::memory_substrate::MemoryRecord>,
    total: usize,
    capped: bool,
    next_cursor: Option<String>,
}

fn trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

/// Applies the browse filters, newest-first order and `(created_at, id)`
/// cursor paging to a window of canonical records.
///
/// The repository read is newest-first by `updated_at`; the remaining filters
/// and the stable order live here. A cursor is the last row's
/// `created_at|id`, so rows created between two pages cannot shift a boundary
/// and a deleted boundary row cannot restart the listing.
fn browse_substrate_records(
    records: Vec<phoenix_storage_surrealdb::memory_substrate::MemoryRecord>,
    query: &SubstrateQuery,
    page: usize,
    scan_limit: usize,
) -> SubstrateBrowse {
    let capped = records.len() >= scan_limit;
    let state = trimmed(query.state.as_deref());
    let pillar = trimmed(query.pillar.as_deref());
    let category = trimmed(query.category.as_deref());
    let about = trimmed(query.about.as_deref());
    let mut filtered: Vec<_> = records
        .into_iter()
        .filter(|record| {
            let state_ok = match state {
                Some(state) => record.state == state,
                None if query.include_superseded => {
                    record.state == "active" || record.state == "superseded"
                }
                None => record.state == "active",
            };
            state_ok
                && pillar.is_none_or(|pillar| record.pillar == pillar)
                && category.is_none_or(|category| record.category == category)
                && about.is_none_or(|about| record.about.as_deref() == Some(about))
        })
        .collect();
    filtered.sort_by(|left, right| {
        right
            .created_at
            .cmp(&left.created_at)
            .then_with(|| right.id.cmp(&left.id))
    });
    let total = filtered.len();
    if let Some((created_at, id)) = query
        .cursor
        .as_deref()
        .and_then(|cursor| cursor.split_once('|'))
    {
        filtered.retain(|record| {
            (
                record.created_at.as_deref().unwrap_or_default(),
                record.id.as_str(),
            ) < (created_at, id)
        });
    }
    let has_more = filtered.len() > page;
    filtered.truncate(page);
    let next_cursor = if has_more {
        filtered.last().map(|last| {
            format!(
                "{}|{}",
                last.created_at.as_deref().unwrap_or_default(),
                last.id
            )
        })
    } else {
        None
    };
    SubstrateBrowse {
        records: filtered,
        total,
        capped,
        next_cursor,
    }
}

async fn substrate_records(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Query(query): Query<SubstrateQuery>,
) -> Response {
    if state.memory.substrate().is_none() {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    }
    let owner = memory_owner_for_principal(&principal);
    let page = query.limit.unwrap_or(SUBSTRATE_BROWSE_PAGE).clamp(1, 200);
    // Live browse reads only live rows by default; an explicit state filter
    // (or include_superseded) widens it.
    let storage_state = query
        .state
        .as_deref()
        .map(str::trim)
        .filter(|state| !state.is_empty())
        .or(if query.include_superseded {
            None
        } else {
            Some("active")
        });
    match state
        .memory
        .repository()
        .list_substrate_records(None, storage_state, SUBSTRATE_BROWSE_SCAN_LIMIT)
        .await
    {
        Ok(Some(records)) => {
            let browse =
                browse_substrate_records(records, &query, page, SUBSTRATE_BROWSE_SCAN_LIMIT);
            Json(json!({
                "owner": owner,
                "count": browse.records.len(),
                "total": browse.total,
                "capped": browse.capped,
                "next_cursor": browse.next_cursor,
                "records": browse.records,
            }))
            .into_response()
        }
        Ok(None) => api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        ),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn substrate_record(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(record_id): Path<String>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    let owner = memory_owner_for_principal(&principal);
    let record = match substrate.get_record(&owner, &record_id).await {
        Ok(record) => record,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let Some(record) = record else {
        return api_error(StatusCode::NOT_FOUND, "memory record not found");
    };
    let traces = substrate
        .recent_traces(&owner, &record_id, 20)
        .await
        .unwrap_or_default();
    let associations = substrate
        .links_from(&owner, &record_id, None)
        .await
        .unwrap_or_default();
    let corroboration_count = substrate
        .corroboration_count(&owner, &record_id)
        .await
        .unwrap_or(0);
    Json(json!({
        "record": record,
        "recent_traces": traces,
        "associations": associations,
        "corroboration_count": corroboration_count,
    }))
    .into_response()
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateRememberBody {
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub pillar: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub source_ref: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub predicate: Option<String>,
    #[serde(default)]
    pub object: Option<String>,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub trust: Option<f64>,
    #[serde(default)]
    pub salience: Option<f64>,
    #[serde(default)]
    pub trigger_when: Option<Value>,
    #[serde(default)]
    pub steps: Option<Vec<Value>>,
    #[serde(default)]
    pub spatial: Option<phoenix_storage_surrealdb::memory_substrate::SpatialPayload>,
}

async fn substrate_remember(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<SubstrateRememberBody>,
) -> Response {
    if state.memory.substrate().is_none() {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    }
    if body.content.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "content is required");
    }
    let pillar = body
        .pillar
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("experiential")
        .to_string();
    let category = body
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("knowledge")
        .to_string();
    let confidence = body
        .confidence
        .unwrap_or(if pillar == "authoritative" { 0.9 } else { 0.7 })
        .clamp(0.0, 1.0);
    let trust = body
        .trust
        .unwrap_or(if pillar == "authoritative" { 0.9 } else { 0.5 })
        .clamp(0.0, 1.0);
    let salience = body.salience.unwrap_or(0.5).clamp(0.0, 1.0);
    let req = phoenix_storage_surrealdb::memory_substrate::RememberRequest {
        workspace: body.workspace.or_else(|| Some("workspace".into())),
        project: body.project,
        content: body.content,
        summary: body.summary,
        pillar,
        category,
        about: body.about,
        source_kind: body.source_kind.or_else(|| Some("api".into())),
        source_ref: body.source_ref,
        tags: body.tags,
        predicate: body.predicate,
        object: body.object,
        valid_from: body.valid_from,
        valid_until: body.valid_until,
        confidence,
        trust,
        salience,
        trigger_when: body.trigger_when,
        steps: body.steps,
        spatial: body.spatial,
        ..Default::default()
    };
    match state
        .memory
        .reconcile_or_remember_substrate_record(req)
        .await
    {
        Ok(outcome) => {
            let record_id = outcome
                .new_record_id
                .clone()
                .or(outcome.existing_record_id.clone());
            Json(json!({
                "record_id": record_id,
                "outcome": outcome,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateRecallBody {
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub strategy: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub include_uncertain: bool,
    #[serde(default)]
    pub limit: Option<usize>,
}

async fn substrate_recall(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Json(body): Json<SubstrateRecallBody>,
) -> Response {
    use phoenix_memory::strategies::{
        MemoryServiceRecaller, MemoryStrategy, RecallQuery, StrategyRecaller,
    };
    if body.query.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "query is required");
    }
    let owner = memory_owner_for_principal(&principal);
    let mut query = RecallQuery::new(&owner, &body.query);
    query.workspace = body.workspace.unwrap_or_default();
    query.project = body.project.unwrap_or_default();
    query.limit = body.limit.unwrap_or(10).clamp(1, 50);
    query.include_uncertain = body.include_uncertain;
    let mut selected_strategy: Option<String> = None;
    if let Some(strategy_name) = body.strategy.as_deref() {
        let trimmed = strategy_name.trim();
        if trimmed.eq_ignore_ascii_case("adaptive") {
            let chosen = if let Some(substrate) = state.memory.substrate() {
                MemoryStrategy::select_adaptive(&substrate, &owner, 1.2).await
            } else {
                MemoryStrategy::Semantic
            };
            selected_strategy = Some(chosen.as_str().to_string());
            query = chosen.preset(&query);
        } else if !trimmed.is_empty() {
            let Some(strategy) = MemoryStrategy::parse(trimmed) else {
                return api_error(StatusCode::BAD_REQUEST, "unknown memory strategy");
            };
            selected_strategy = Some(strategy.as_str().to_string());
            query = strategy.preset(&query);
        }
    }
    if body.category.is_some() {
        query.category = body.category;
    }
    if body.about.is_some() {
        query.about = body.about;
    }
    let recaller = MemoryServiceRecaller::new(state.memory.clone());
    match recaller.recall(&query).await {
        Ok(hits) => Json(json!({
            "owner": owner,
            "count": hits.len(),
            "selected_strategy": selected_strategy,
            "hits": hits,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateRecallFeedbackBody {
    #[serde(default)]
    pub strategy: String,
    #[serde(default)]
    pub useful: bool,
    #[serde(default)]
    pub hit_count: Option<usize>,
}

async fn substrate_recall_feedback(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Json(body): Json<SubstrateRecallFeedbackBody>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    let owner = memory_owner_for_principal(&principal);
    let hit_count = body.hit_count.unwrap_or(1);
    match phoenix_memory::strategies::record_strategy_feedback(
        &substrate,
        &owner,
        body.strategy.trim(),
        body.useful,
        hit_count,
    )
    .await
    {
        Ok(arm) => Json(json!({
            "owner": owner,
            "arm": arm,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error),
    }
}

async fn substrate_forget(
    ScopedAppState(state): ScopedAppState,
    Path(record_id): Path<String>,
) -> Response {
    match state
        .memory
        .forget_substrate_or_invalidate(&record_id)
        .await
    {
        Ok(true) => Json(json!({
            "record_id": record_id,
            "state": "forgotten",
            "forgotten": true,
        }))
        .into_response(),
        Ok(false) => api_error(
            StatusCode::NOT_FOUND,
            "memory record not found or already not live",
        ),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateCorroborateBody {
    #[serde(default)]
    pub by_agent: String,
    #[serde(default)]
    pub promote_threshold: Option<i64>,
    #[serde(default)]
    pub promotion_threshold: Option<i64>,
}

async fn substrate_corroborate(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(record_id): Path<String>,
    Json(body): Json<SubstrateCorroborateBody>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    let owner = memory_owner_for_principal(&principal);
    let by_agent = body.by_agent.trim();
    if by_agent.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "by_agent is required");
    }
    let provenance_id = match substrate.corroborate(&owner, &record_id, by_agent).await {
        Ok(id) => id,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    let count = substrate
        .corroboration_count(&owner, &record_id)
        .await
        .unwrap_or(1);
    let threshold = body
        .promotion_threshold
        .or(body.promote_threshold)
        .unwrap_or(3)
        .max(1);
    let promoted = substrate
        .promote_if_corroborated(&owner, &record_id, threshold)
        .await
        .unwrap_or(false);
    Json(json!({
        "record_id": record_id,
        "provenance_record_id": provenance_id,
        "corroboration_count": count,
        "promotion_threshold": threshold,
        "promoted": promoted,
    }))
    .into_response()
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateOutcomeBody {
    #[serde(default)]
    pub succeeded: bool,
    #[serde(default)]
    pub failure_note: Option<String>,
}

async fn substrate_procedure_outcome(
    ScopedAppState(state): ScopedAppState,
    Path(record_id): Path<String>,
    Json(body): Json<SubstrateOutcomeBody>,
) -> Response {
    match state
        .memory
        .record_procedural_outcome_with_lesson(
            &record_id,
            body.succeeded,
            body.failure_note.as_deref(),
        )
        .await
    {
        Ok((confidence, failure_lesson_id)) => Json(json!({
            "record_id": record_id,
            "succeeded": body.succeeded,
            "confidence": confidence,
            "failure_lesson_id": failure_lesson_id,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct BlackboardPostBody {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default)]
    pub by_agent: String,
    #[serde(default)]
    pub ttl_seconds: Option<u64>,
}

async fn substrate_blackboard_read(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(section): Path<String>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    // `ScopedAppState` scopes `memory` but not `store`; using the store owner
    // here would expose one tenant's blackboard to every authenticated caller.
    let owner = memory_owner_for_principal(&principal);
    match substrate.blackboard_read(&owner, &section).await {
        Ok(raw_entries) => {
            let entries: Vec<_> = raw_entries
                .into_iter()
                .filter(|entry| {
                    !entry
                        .payload
                        .as_ref()
                        .map(phoenix_memory::structures::blackboard::is_tombstone)
                        .unwrap_or(false)
                })
                .collect();
            Json(json!({
                "owner": owner,
                "section": section,
                "count": entries.len(),
                "entries": entries,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn substrate_blackboard_post(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(section): Path<String>,
    Json(body): Json<BlackboardPostBody>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    let owner = memory_owner_for_principal(&principal);
    let by_agent = if body.by_agent.trim().is_empty() {
        "api"
    } else {
        body.by_agent.trim()
    };
    let redacted_payload = state.memory.redact_value(&body.payload);
    match substrate
        .blackboard_post(&owner, &section, &body.key, redacted_payload, by_agent)
        .await
    {
        Ok(entry_id) => Json(json!({
            "entry_id": entry_id,
            "section": section,
            "key": body.key,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn substrate_blackboard_clear(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(section): Path<String>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    let owner = memory_owner_for_principal(&principal);
    let job_substrate: phoenix_memory::lifecycle_jobs::Substrate = std::sync::Arc::new(
        phoenix_memory::lifecycle_jobs::bridge::EngineSubstrate::new(substrate, &owner),
    );
    let board = phoenix_memory::structures::Blackboard::new(job_substrate);
    match board
        .clear_section(&owner, "workspace", &section, "api")
        .await
    {
        Ok(cleared) => Json(json!({
            "owner": owner,
            "section": section,
            "cleared_keys": cleared,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct BlackboardStreamQuery {
    #[serde(default)]
    pub follow: bool,
    #[serde(default)]
    pub interval_ms: Option<u64>,
}

async fn substrate_blackboard_stream(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Path(section): Path<String>,
    Query(query): Query<BlackboardStreamQuery>,
) -> Response {
    use axum::response::sse::{Event, Sse};
    use std::convert::Infallible;

    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    let owner = memory_owner_for_principal(&principal);
    let follow = query.follow;
    let interval_ms = query.interval_ms.unwrap_or(1000).clamp(200, 10_000);
    let stream = async_stream::stream! {
    'stream: {
        // A failed read must never be reported as an empty blackboard: that is
        // indistinguishable from "no entries" to the browser.
        let initial_rows = match substrate.blackboard_read(&owner, &section).await {
            Ok(rows) => rows,
            Err(_) => {
                yield Ok::<Event, Infallible>(Event::default().event("error").data(
                    json!({"message": "the blackboard could not be read", "section": section}).to_string(),
                ));
                break 'stream;
            }
        };
        let initial_entries: Vec<_> = initial_rows
            .into_iter()
            .filter(|entry| {
                !entry
                    .payload
                    .as_ref()
                    .map(phoenix_memory::structures::blackboard::is_tombstone)
                    .unwrap_or(false)
            })
            .collect();
        let initial_payload = json!({
            "owner": owner,
            "section": section,
            "count": initial_entries.len(),
            "entries": initial_entries,
        });
        let mut last_serialized = initial_payload.to_string();
        yield Ok::<Event, Infallible>(
            Event::default()
                .event("blackboard_snapshot")
                .data(last_serialized.clone()),
        );
        if follow {
            let mut ticker = tokio::time::interval(std::time::Duration::from_millis(interval_ms));
            ticker.tick().await;
            for _ in 0..120 {
                ticker.tick().await;
                let rows = match substrate.blackboard_read(&owner, &section).await {
                    Ok(rows) => rows,
                    Err(_) => {
                        yield Ok::<Event, Infallible>(Event::default().event("error").data(
                            json!({"message": "the blackboard could not be read", "section": section}).to_string(),
                        ));
                        break 'stream;
                    }
                };
                let entries: Vec<_> = rows
                    .into_iter()
                    .filter(|entry| {
                        !entry
                            .payload
                            .as_ref()
                            .map(phoenix_memory::structures::blackboard::is_tombstone)
                            .unwrap_or(false)
                    })
                    .collect();
                let payload = json!({
                    "owner": owner,
                    "section": section,
                    "count": entries.len(),
                    "entries": entries,
                });
                let serialized = payload.to_string();
                if serialized != last_serialized {
                    last_serialized = serialized.clone();
                    yield Ok::<Event, Infallible>(
                        Event::default()
                            .event("blackboard_update")
                            .data(serialized),
                    );
                }
            }
        }
    }
    };
    Sse::new(stream).into_response()
}

#[derive(Debug, Default, Deserialize)]
pub struct SensoryPromoteBody {
    #[serde(default)]
    pub frame_id: String,
    #[serde(default)]
    pub modality: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
}

async fn substrate_sensory_promote(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<SensoryPromoteBody>,
) -> Response {
    let ws = body.workspace.as_deref().unwrap_or("workspace");
    match state
        .memory
        .promote_sensory_frame(
            &body.frame_id,
            &body.modality,
            &body.summary,
            body.about.as_deref(),
            ws,
        )
        .await
    {
        Ok(record_id) => Json(json!({
            "record_id": record_id,
            "frame_id": body.frame_id,
            "modality": body.modality,
            "category": "episodic",
            "source_kind": "sensory",
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct LifecycleWatermarkQuery {
    #[serde(default)]
    pub workspace: Option<String>,
}

async fn substrate_lifecycle_watermark(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Query(query): Query<LifecycleWatermarkQuery>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let ws = query.workspace.as_deref().unwrap_or("default");
    let repository: std::sync::Arc<dyn phoenix_storage_surrealdb::MemoryRepository> =
        std::sync::Arc::new(state.store.clone());
    match phoenix_memory::lifecycle_jobs::runner::read_owner_watermark(repository, &owner, ws).await
    {
        Ok(watermark) => Json(json!({
            "owner": owner,
            "workspace": ws,
            "watermark": watermark,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::SERVICE_UNAVAILABLE, &error),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct LifecycleRunBody {
    #[serde(default)]
    pub workspace: Option<String>,
}

async fn substrate_lifecycle_run(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    body: Option<Json<LifecycleRunBody>>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let ws = body
        .as_ref()
        .and_then(|b| b.workspace.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("default");
    let repository: std::sync::Arc<dyn phoenix_storage_surrealdb::MemoryRepository> =
        std::sync::Arc::new(state.store.clone());
    let synth = phoenix_memory::lifecycle_jobs::runner::GroundedExtractiveSynthesizer;
    match phoenix_memory::lifecycle_jobs::runner::run_owner_pass_with_synthesizer(
        repository.clone(),
        &owner,
        ws,
        Some(&synth),
    )
    .await
    {
        Ok(report) => {
            // The proactive candidate upsert used to be discarded with
            // `let _ =`, so a failed write vanished from the run result.
            let mut proactive_candidates = json!({
                "dispatched": 0,
                "failed": 0,
                "failures": [],
            });
            if let Some(proactive_repo) = state.proactive_candidate_repository.as_ref() {
                if let Some(substrate) = state.memory.substrate() {
                    let mut dispatched = 0usize;
                    let mut failures: Vec<Value> = Vec::new();
                    for id in &report.dispatched_intention_ids {
                        match substrate.get_record(&owner, id).await {
                            Ok(Some(rec)) => {
                                let input = phoenix_storage_surrealdb::ProactiveCandidateInput {
                                    owner_id: owner.clone(),
                                    project_id: None,
                                    dedup_key: format!("prospective:{id}"),
                                    source: "memory.prospective".into(),
                                    source_event_id: Some(id.clone()),
                                    title: phoenix_memory::truncate_utf8(&rec.content, 100)
                                        .to_string(),
                                    summary: rec.summary.unwrap_or_else(|| rec.content.clone()),
                                    evidence: json!({
                                        "record_id": id,
                                        "about": rec.about,
                                        "trigger_when": rec.trigger_when,
                                    }),
                                    confidence: rec.confidence.clamp(0.0, 1.0),
                                    urgency: rec.salience.clamp(0.0, 1.0),
                                    impact: rec.trust.clamp(0.0, 1.0),
                                    risk: 0.2,
                                    goal_id: None,
                                    expires_at: rec.valid_until,
                                };
                                match proactive_repo.upsert(&input).await {
                                    Ok(_) => dispatched += 1,
                                    Err(error) => failures.push(json!({
                                        "record_id": id,
                                        "error": error.to_string(),
                                    })),
                                }
                            }
                            Ok(None) => failures.push(json!({
                                "record_id": id,
                                "error": "the dispatched intention record was not found",
                            })),
                            Err(error) => failures.push(json!({
                                "record_id": id,
                                "error": error.to_string(),
                            })),
                        }
                    }
                    proactive_candidates = json!({
                        "dispatched": dispatched,
                        "failed": failures.len(),
                        "failures": failures,
                    });
                }
            }
            let watermark = phoenix_memory::lifecycle_jobs::runner::read_owner_watermark(
                repository, &owner, ws,
            )
            .await
            .ok()
            .flatten();
            Json(json!({
                "owner": owner,
                "workspace": ws,
                "report": report,
                "proactive_candidates": proactive_candidates,
                "watermark": watermark,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateExportQuery {
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

async fn substrate_export_bundle(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<SubstrateExportQuery>,
) -> Response {
    let ws = query.workspace.as_deref().unwrap_or("");
    let limit = query.limit.unwrap_or(200);
    match phoenix_memory::export_substrate_bundle(&state.memory, ws, limit).await {
        Ok(bundle) => Json(bundle).into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateImportBody {
    pub bundle: phoenix_memory::SubstrateBundle,
    #[serde(default)]
    pub dry_run: bool,
}

async fn substrate_import_bundle(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<SubstrateImportBody>,
) -> Response {
    match phoenix_memory::import_substrate_bundle(&state.memory, &body.bundle, body.dry_run).await {
        Ok(report) => Json(report).into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SubstrateBenchmarkBody {
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default = "default_benchmark_cleanup")]
    pub cleanup: bool,
}

fn default_benchmark_cleanup() -> bool {
    true
}

async fn substrate_benchmark(
    ScopedAppState(state): ScopedAppState,
    body: Option<Json<SubstrateBenchmarkBody>>,
) -> Response {
    let ws = body
        .as_ref()
        .and_then(|b| b.workspace.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("benchmark_scope");
    let cleanup = body.as_ref().map(|b| b.cleanup).unwrap_or(true);
    match phoenix_memory::run_strategy_benchmark(&state.memory, ws, cleanup).await {
        Ok(report) => Json(report).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct DueIntentionsQuery {
    #[serde(default)]
    pub at: Option<String>,
}

async fn substrate_due_intentions(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Query(query): Query<DueIntentionsQuery>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    let owner = memory_owner_for_principal(&principal);
    let now = query.at.unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
    match substrate.due_intentions(&owner, &now).await {
        Ok(records) => Json(json!({
            "owner": owner,
            "at": now,
            "count": records.len(),
            "intentions": records,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct ParametricQuery {
    #[serde(default)]
    pub model_name: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

async fn substrate_parametric_list(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Query(query): Query<ParametricQuery>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    let owner = memory_owner_for_principal(&principal);
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    match substrate.list_parametric_registry(&owner, limit).await {
        Ok(mut entries) => {
            if let Some(model_name) = query.model_name.as_deref() {
                entries.retain(|entry| entry.model_name.as_deref() == Some(model_name));
            }
            Json(json!({
                "owner": owner,
                "count": entries.len(),
                "entries": entries,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn substrate_parametric_upsert(
    ScopedAppState(state): ScopedAppState,
    principal: Principal,
    Json(mut row): Json<phoenix_storage_surrealdb::memory_substrate::ParametricRegistryRow>,
) -> Response {
    let Some(substrate) = state.memory.substrate() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the canonical memory substrate is unavailable on this backend",
        );
    };
    row.owner = memory_owner_for_principal(&principal);
    match substrate.upsert_parametric_registry(&row).await {
        Ok(id) => Json(json!({
            "record_id": id,
            "owner": row.owner,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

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

#[derive(Debug, Deserialize)]
pub struct CreateProcedural {
    pub skill_id: String,
    pub title: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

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

#[derive(Debug, Deserialize)]
pub struct Consolidate {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub threshold: Option<f64>,
}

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

#[derive(Debug, Deserialize)]
pub struct Import {
    #[serde(default)]
    pub items: Vec<Value>,
    #[serde(default)]
    pub scope: Option<String>,
}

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
    let overview = match state.memory.repository().cognitive_overview(scope).await {
        Ok(overview) => overview,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let local = match state
        .memory
        .repository()
        .count_memory_records_by_kind(scope)
        .await
    {
        Ok(counts) => counts.into_iter().map(|(_, count)| count).sum::<usize>(),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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

/// Per-tier read limit for the JSON export. The storage read may still cap
/// lower; the response's `totals`/`truncated` disclose any shortfall instead
/// of silently returning a short tier.
const MEMORY_EXPORT_TIER_LIMIT: usize = 1_000;

async fn export(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let repository = state.memory.repository();
    let episodes = match repository
        .list_episodic(&scope, MEMORY_EXPORT_TIER_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let semantics = match repository
        .list_semantic(&scope, MEMORY_EXPORT_TIER_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let procedures = match repository.list_procedural(&scope).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let working = match repository.list_working(&scope).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let prospective = match repository.list_prospective(&scope).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    // `list` caps at 100 rows inside the service; `list_all` is the full read.
    let local = match state
        .memory
        .list_all(&scope, MEMORY_EXPORT_TIER_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let overview = match repository.cognitive_overview(&scope).await {
        Ok(overview) => overview,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let local_total = match state.memory.count(&scope).await {
        Ok(total) => total,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let tier_total = |tier: &str| {
        overview
            .iter()
            .find(|(name, _)| name == tier)
            .map_or(0, |(_, count)| *count)
    };
    let returned = [
        ("episodic", episodes.len()),
        ("semantic", semantics.len()),
        ("procedural", procedures.len()),
        ("working", working.len()),
        ("prospective", prospective.len()),
        ("local", local.len()),
    ];
    let totals = [
        ("episodic", tier_total("episodic")),
        ("semantic", tier_total("semantic")),
        ("procedural", tier_total("procedural")),
        ("working", tier_total("working")),
        ("prospective", tier_total("prospective")),
        ("local", local_total),
    ];
    let truncated = truncated_tiers(&returned, &totals);
    Json(json!({
        "scope": scope,
        "episodic": episodes.iter().map(episodic_json).collect::<Vec<_>>(),
        "semantic": semantics.iter().map(semantic_json).collect::<Vec<_>>(),
        "procedural": procedures.iter().map(procedural_json).collect::<Vec<_>>(),
        "working": working.iter().map(working_json).collect::<Vec<_>>(),
        "prospective": prospective.iter().map(prospective_json).collect::<Vec<_>>(),
        "local": local,
        "returned": returned.iter().map(|(tier, count)| json!({ "tier": tier, "count": count })).collect::<Vec<_>>(),
        "totals": totals.iter().map(|(tier, count)| json!({ "tier": tier, "count": count })).collect::<Vec<_>>(),
        "truncated": truncated,
    }))
    .into_response()
}

/// Names the tiers whose export is short of the stored total, so a truncated
/// backup is disclosed instead of looking complete.
fn truncated_tiers(returned: &[(&str, usize)], totals: &[(&str, usize)]) -> Vec<String> {
    returned
        .iter()
        .filter_map(|(tier, count)| {
            let total = totals
                .iter()
                .find(|(name, _)| name == tier)
                .map_or(0, |(_, total)| *total);
            (total > *count).then(|| (*tier).to_string())
        })
        .collect()
}

/// One exported item, restored into the tier it came from.
enum ImportTarget {
    Episodic(EpisodicRow),
    Semantic(SemanticRow),
    Procedural(ProceduralRow),
    Working(WorkingRow),
    Prospective(ProspectiveRow),
    Record(phoenix_memory::MemoryWrite),
    Skipped(&'static str),
}

fn item_text(item: &Value, key: &str) -> Option<String> {
    item.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn item_number(item: &Value, key: &str) -> Option<f64> {
    item.get(key).and_then(Value::as_f64)
}

fn item_i64(item: &Value, key: &str) -> Option<i64> {
    item.get(key).and_then(Value::as_i64)
}

/// Reads a column that the API serializes as parsed JSON (`trace`, `steps`,
/// `sources`, `trigger`) back into the string form the repository stores.
fn item_stored(item: &Value, key: &str, default: &str) -> String {
    match item.get(key) {
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        Some(value) if !value.is_null() => value.to_string(),
        _ => default.to_string(),
    }
}

/// Maps one exported JSON item back onto its tier row, preserving the scope,
/// state, subject/predicate/object and supersession the export carried.
///
/// Items without a `tier` (the original text-ingest shape) still go to the
/// record store, so old clients keep working; an unknown tier is skipped
/// instead of being silently collapsed into the record store.
fn plan_import_item(item: &Value, fallback_scope: &str) -> ImportTarget {
    let scope = item_text(item, "scope").unwrap_or_else(|| fallback_scope.to_string());
    let content = item
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let created_at =
        item_text(item, "created_at").unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
    let id = |prefix: &str| {
        item_text(item, "id")
            .unwrap_or_else(|| format!("{prefix}_{}", uuid::Uuid::now_v7().simple()))
    };
    match item.get("tier").and_then(Value::as_str) {
        Some("episodic") => {
            if content.trim().is_empty() {
                return ImportTarget::Skipped("content is required");
            }
            ImportTarget::Episodic(EpisodicRow {
                id: id("mepi"),
                scope,
                trace: item_stored(item, "trace", "{}"),
                content: content.to_string(),
                outcome: item_text(item, "outcome"),
                strength: item_number(item, "strength").unwrap_or(0.5).clamp(0.0, 1.0),
                sources: item_stored(item, "sources", "[]"),
                created_at,
                expires_at: item_text(item, "expires_at"),
            })
        }
        Some("semantic") => {
            if content.trim().is_empty() {
                return ImportTarget::Skipped("content is required");
            }
            ImportTarget::Semantic(SemanticRow {
                id: id("msem"),
                scope,
                subject: item_text(item, "subject").unwrap_or_else(|| "fact".to_string()),
                predicate: item_text(item, "predicate"),
                object: item_text(item, "object"),
                content: content.to_string(),
                state: item_text(item, "state").unwrap_or_else(|| "asserted".to_string()),
                confidence: item_number(item, "confidence")
                    .unwrap_or(0.5)
                    .clamp(0.0, 1.0),
                sources: item_stored(item, "sources", "[]"),
                created_at,
                updated_at: item_text(item, "updated_at"),
                superseded_by: item_text(item, "superseded_by"),
            })
        }
        Some("procedural") => {
            let title = item_text(item, "title").unwrap_or_else(|| content.to_string());
            if title.trim().is_empty() {
                return ImportTarget::Skipped("title is required");
            }
            ImportTarget::Procedural(ProceduralRow {
                id: id("mpro"),
                scope,
                skill_id: item_text(item, "skill_id").unwrap_or_else(|| "imported".to_string()),
                title,
                steps: item_stored(item, "steps", "[]"),
                success_count: item_i64(item, "success_count").unwrap_or(0),
                failure_count: item_i64(item, "failure_count").unwrap_or(0),
                created_at,
                updated_at: item_text(item, "updated_at"),
            })
        }
        Some("working") => {
            let payload = item_text(item, "value")
                .or_else(|| (!content.trim().is_empty()).then(|| content.to_string()));
            let Some(value) = payload else {
                return ImportTarget::Skipped("value is required");
            };
            ImportTarget::Working(WorkingRow {
                id: id("mwrk"),
                scope,
                task_id: item_text(item, "task_id").unwrap_or_else(|| "imported".to_string()),
                key: item_text(item, "key").unwrap_or_else(|| "imported".to_string()),
                value,
                created_at,
                expires_at: item_text(item, "expires_at"),
            })
        }
        Some("prospective") => {
            let intent = item_text(item, "intent")
                .or_else(|| (!content.trim().is_empty()).then(|| content.to_string()));
            let Some(intent) = intent else {
                return ImportTarget::Skipped("intent is required");
            };
            ImportTarget::Prospective(ProspectiveRow {
                id: id("mpros"),
                scope,
                intent,
                state: item_text(item, "state").unwrap_or_else(|| "pending".to_string()),
                trigger: item_stored(item, "trigger", "{}"),
                due_at: item_text(item, "due_at"),
                created_at,
                completed_at: item_text(item, "completed_at"),
            })
        }
        Some("record") | Some("local") | None => plan_record_import(item, scope, content),
        Some(_) => ImportTarget::Skipped("unknown memory tier"),
    }
}

fn plan_record_import(item: &Value, scope: String, content: &str) -> ImportTarget {
    let kind = item_text(item, "memory_type")
        .or_else(|| item_text(item, "kind"))
        .or_else(|| item_text(item, "type"));
    let memory_type = match kind.as_deref() {
        Some(kind) => match phoenix_memory::MemoryType::parse(kind) {
            Some(memory_type) => memory_type,
            None => return ImportTarget::Skipped("unknown memory type"),
        },
        None => phoenix_memory::MemoryType::Semantic,
    };
    ImportTarget::Record(phoenix_memory::MemoryWrite {
        memory_type: Some(memory_type),
        scope: Some(scope),
        key: item_text(item, "key"),
        agent_id: item_text(item, "agent_id"),
        content: content.to_string(),
        summary: item_text(item, "summary"),
        tags: item
            .get("tags")
            .and_then(Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        source_kind: Some("import".to_string()),
        // The exported id is not a MemoryWrite field, so the service mints a
        // new id on ingest; keep the origin id as provenance instead of
        // silently dropping the identity.
        source_ref: item_text(item, "id"),
        confidence: item_number(item, "confidence"),
        salience: item_number(item, "salience"),
        importance: item_number(item, "importance"),
        uncertainty: item_number(item, "uncertainty"),
        valid_from: item_text(item, "valid_from"),
        valid_to: item_text(item, "valid_to"),
        // Keep the exported expiry: without it the service derives one from
        // the retention policy, which turns an expiring record into a
        // permanent (or differently expiring) one after a round trip.
        expires_at: item_text(item, "expires_at"),
        ..phoenix_memory::MemoryWrite::default()
    })
}

async fn import(ScopedAppState(state): ScopedAppState, Json(body): Json<Import>) -> Response {
    let scope = body
        .scope
        .clone()
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or_else(|| "workspace".to_string());
    let repository = state.memory.repository();
    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut failures = Vec::new();
    let mut skipped_items = Vec::new();
    let mut tiers = [
        ("episodic", 0usize),
        ("semantic", 0),
        ("procedural", 0),
        ("working", 0),
        ("prospective", 0),
        ("records", 0),
    ];
    for (index, item) in body.items.iter().enumerate() {
        let result = match plan_import_item(item, &scope) {
            ImportTarget::Episodic(row) => repository
                .insert_episodic(&row)
                .await
                .map(|()| "episodic")
                .map_err(|error| error.to_string()),
            ImportTarget::Semantic(row) => repository
                .insert_semantic(&row)
                .await
                .map(|()| "semantic")
                .map_err(|error| error.to_string()),
            ImportTarget::Procedural(row) => repository
                .insert_procedural(&row)
                .await
                .map(|()| "procedural")
                .map_err(|error| error.to_string()),
            ImportTarget::Working(row) => repository
                .set_working(
                    &row.id,
                    &row.scope,
                    &row.task_id,
                    &row.key,
                    &row.value,
                    row.expires_at.as_deref(),
                )
                .await
                .map(|()| "working")
                .map_err(|error| error.to_string()),
            ImportTarget::Prospective(row) => repository
                .insert_prospective(&row)
                .await
                .map(|()| "prospective")
                .map_err(|error| error.to_string()),
            ImportTarget::Record(request) => state
                .memory
                .write(request)
                .await
                .map(|_| "records")
                .map_err(|error| error.to_string()),
            ImportTarget::Skipped(reason) => {
                skipped += 1;
                skipped_items.push(json!({ "index": index, "reason": reason }));
                continue;
            }
        };
        match result {
            Ok(tier) => {
                if let Some(entry) = tiers.iter_mut().find(|(name, _)| *name == tier) {
                    entry.1 += 1;
                }
                imported += 1;
            }
            Err(error) => failures.push(json!({ "index": index, "error": error })),
        }
    }
    (
        StatusCode::CREATED,
        Json(json!({
            "imported": imported,
            "by_tier": tiers.iter().map(|(tier, count)| json!({ "tier": tier, "count": count })).collect::<Vec<_>>(),
            "skipped": skipped,
            "skipped_items": skipped_items,
            "failed": failures.len(),
            "failures": failures,
            "scope": scope
        })),
    )
        .into_response()
}

async fn reload(ScopedAppState(state): ScopedAppState) -> Response {
    let pruned = match state.memory.repository().prune_expired_memories().await {
        Ok(pruned) => pruned,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(json!({"reloaded": true, "pruned": pruned})).into_response()
}

async fn clear_memory(ScopedAppState(state): ScopedAppState, principal: Principal) -> Response {
    // `DELETE /api/memory` promises a full clear. It used to remove only the
    // active items in the single `workspace` scope, leaving every other tier
    // and scope behind. The owner-scoped repository now clears them all.
    let owner = memory_owner_for_principal(&principal);
    match state.memory.repository().clear_owner_memory().await {
        Ok(cleared) => {
            let total: usize = cleared.iter().map(|(_, count)| count).sum();
            Json(json!({
                "cleared": total,
                "scope": "owner",
                "owner": owner,
                "tiers": cleared
                    .iter()
                    .map(|(tier, count)| json!({"tier": tier, "cleared": count}))
                    .collect::<Vec<_>>(),
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn facts(ScopedAppState(state): ScopedAppState, Query(query): Query<ScopeQuery>) -> Response {
    let scope = scope_of(&query);
    let limit = query.limit.unwrap_or(100).clamp(1, MAX_FACT_SCAN);
    let repository = state.memory.repository();
    // Refuted and superseded rows are history, not live facts. Widen the read
    // window until `limit` live rows are found so a page of old non-live rows
    // cannot hide the facts behind it.
    let mut window = limit;
    loop {
        let rows = match repository.list_semantic(&scope, window).await {
            Ok(rows) => rows,
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        };
        let fetched = rows.len();
        let live = live_fact_rows(rows, limit);
        if live.len() >= limit || fetched < window || window >= MAX_FACT_SCAN {
            return Json(json!({
                "data": live.iter().map(semantic_json).collect::<Vec<_>>(),
            }))
            .into_response();
        }
        window = (window.saturating_mul(2)).min(MAX_FACT_SCAN);
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateFact {
    pub content: String,
    #[serde(default = "default_fact_category")]
    pub category: String,
    #[serde(default = "default_memory_confidence")]
    pub confidence: f64,
    #[serde(default)]
    pub scope: Option<String>,
}

fn default_fact_category() -> String {
    "context".to_string()
}

fn default_memory_confidence() -> f64 {
    0.5
}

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
    if let Err(error) = state.memory.validate_identifier("scope", &scope) {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    if let Err(error) = state
        .memory
        .validate_identifier("fact category", &body.category)
    {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    let row = SemanticRow {
        id: format!("msem_{}", uuid::Uuid::now_v7().simple()),
        scope,
        subject: body.category.trim().to_string(),
        predicate: None,
        object: None,
        content: state.memory.redact_text(&body.content),
        state: "asserted".into(),
        confidence: body.confidence,
        sources: "[]".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        superseded_by: None,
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
    let items = match state.memory.repository().list_prospective(&scope).await {
        Ok(items) => items,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let (items, resolved) = live_prospective_rows(items);
    Json(json!({
        "data": items.iter().map(prospective_json).collect::<Vec<_>>(),
        "resolved": resolved,
    }))
    .into_response()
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
    let overview = match state.memory.repository().cognitive_overview(scope).await {
        Ok(overview) => overview,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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
    let rows = match state.memory.repository().list_episodic(&scope, limit).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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
    if let Err(error) = state.memory.validate_identifier("scope", &scope) {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    let trace = body
        .trace
        .as_ref()
        .map(|trace| state.memory.redact_value(trace).to_string())
        .unwrap_or_else(|| "{}".into());
    let row = EpisodicRow {
        id: format!("mepi_{}", uuid::Uuid::now_v7().simple()),
        scope,
        trace,
        content: state.memory.redact_text(&body.content),
        outcome: body
            .outcome
            .as_deref()
            .map(|outcome| state.memory.redact_text(outcome)),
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
    if let Err(error) = state.memory.validate_identifier("scope", &scope) {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    let subject = body.subject.clone().unwrap_or_else(|| "fact".into());
    if let Err(error) = state
        .memory
        .validate_identifier("semantic subject", &subject)
    {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    let row = SemanticRow {
        id: format!("msem_{}", uuid::Uuid::now_v7().simple()),
        scope,
        subject,
        predicate: body
            .predicate
            .as_deref()
            .map(|value| state.memory.redact_text(value)),
        object: body
            .object
            .as_deref()
            .map(|value| state.memory.redact_text(value)),
        content: state.memory.redact_text(&body.content),
        state: "asserted".into(),
        confidence: body.confidence.unwrap_or(0.5).clamp(0.0, 1.0),
        sources: "[]".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        superseded_by: None,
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
    let rows = match state.memory.repository().list_procedural(&scope).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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
    if let Err(error) = state.memory.validate_identifier("scope", &scope) {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    if let Err(error) = state
        .memory
        .validate_identifier("procedure ID", &body.skill_id)
    {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    let row = ProceduralRow {
        id: format!("mpro_{}", uuid::Uuid::now_v7().simple()),
        scope,
        skill_id: body.skill_id.clone(),
        title: state.memory.redact_text(&body.title),
        steps: serde_json::to_string(
            &body
                .steps
                .iter()
                .map(|step| state.memory.redact_text(step))
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".into()),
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
    let rows = match state.memory.repository().list_procedural(scope).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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
    let rows = match state.memory.repository().list_working(&scope).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let (rows, expired) = partition_live_working(rows, chrono::Utc::now().fixed_offset());
    Json(json!({
        "data": rows.iter().map(working_json).collect::<Vec<_>>(),
        "expired": expired,
    }))
    .into_response()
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
    for (field, value) in [
        ("scope", scope.as_str()),
        ("task ID", body.task_id.as_str()),
        ("working-memory key", body.key.as_str()),
    ] {
        if let Err(error) = state.memory.validate_identifier(field, value) {
            return api_error(StatusCode::BAD_REQUEST, &error.to_string());
        }
    }
    if let Some(expires_at) = body.expires_at.as_deref() {
        if let Err(error) = state
            .memory
            .validate_identifier("working-memory expiry", expires_at)
        {
            return api_error(StatusCode::BAD_REQUEST, &error.to_string());
        }
        if chrono::DateTime::parse_from_rfc3339(expires_at).is_err() {
            return api_error(
                StatusCode::BAD_REQUEST,
                "working-memory expiry must be an RFC3339 timestamp",
            );
        }
    }
    let value = state.memory.redact_text(&body.value);
    let id = format!("mwrk_{}", uuid::Uuid::now_v7().simple());
    if let Err(error) = state
        .memory
        .repository()
        .set_working(
            &id,
            &scope,
            &body.task_id,
            &body.key,
            &value,
            body.expires_at.as_deref(),
        )
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let rows = match state.memory.repository().list_working(&scope).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let row = rows
        .into_iter()
        .find(|row| row.task_id == body.task_id && row.key == body.key)
        .unwrap_or(WorkingRow {
            id,
            scope: scope.clone(),
            task_id: body.task_id.clone(),
            key: body.key.clone(),
            value,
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
    let cleared = match state.memory.repository().clear_working(&scope).await {
        Ok(cleared) => cleared,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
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
    // Consolidation used to mint a fresh random id per episode on every call,
    // so re-running duplicated every fact and always reported the full count.
    // Ids are now deterministic from the episode id and we skip ones already
    // produced, so a second run is a no-op that reports moved: 0.
    let existing: std::collections::HashSet<String> =
        match repository.list_semantic(&scope, 2_000).await {
            Ok(rows) => rows.into_iter().map(|row| row.id).collect(),
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        };
    let mut created = Vec::new();
    for episode in episodes
        .into_iter()
        .filter(|episode| episode.strength >= threshold)
    {
        // Prefix avoids colliding with the random `msem_<uuid>` ids used by
        // manual semantic creation.
        let id = format!("msem_ep_{}", episode.id);
        if existing.contains(&id) {
            continue;
        }
        let fact = SemanticRow {
            id: id.clone(),
            scope: scope.clone(),
            subject: "episode".into(),
            predicate: None,
            object: None,
            content: state.memory.redact_text(&episode.content),
            state: "asserted".into(),
            confidence: episode.strength,
            sources: episode.sources,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            superseded_by: None,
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
    let repository = state.memory.repository();
    for tier in &requested {
        match tier.as_str() {
            "episodic" => {
                let rows = match repository.list_episodic(&scope, 500).await {
                    Ok(rows) => rows,
                    Err(error) => {
                        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
                    }
                };
                for row in rows {
                    if row.content.to_lowercase().contains(&needle) {
                        identifiers.push(row.id.clone());
                        hits.push(episodic_json(&row));
                    }
                }
            }
            "semantic" => {
                let rows = match repository.list_semantic(&scope, 500).await {
                    Ok(rows) => rows,
                    Err(error) => {
                        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
                    }
                };
                for row in rows {
                    if row.content.to_lowercase().contains(&needle) {
                        identifiers.push(row.id.clone());
                        hits.push(semantic_json(&row));
                    }
                }
            }
            "procedural" => {
                let rows = match repository.list_procedural(&scope).await {
                    Ok(rows) => rows,
                    Err(error) => {
                        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
                    }
                };
                for row in rows {
                    if row.title.to_lowercase().contains(&needle) {
                        identifiers.push(row.id.clone());
                        hits.push(procedural_json(&row));
                    }
                }
            }
            "working" => {
                let rows = match repository.list_working(&scope).await {
                    Ok(rows) => rows,
                    Err(error) => {
                        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
                    }
                };
                for row in recall_working_rows(rows, &needle, chrono::Utc::now().fixed_offset()) {
                    identifiers.push(row.id.clone());
                    hits.push(working_json(&row));
                }
            }
            "prospective" => {
                let rows = match repository.list_prospective(&scope).await {
                    Ok(rows) => rows,
                    Err(error) => {
                        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
                    }
                };
                for row in recall_prospective_rows(rows, &needle) {
                    identifiers.push(row.id.clone());
                    hits.push(prospective_json(&row));
                }
            }
            _ => {}
        }
        if hits.len() >= limit {
            break;
        }
    }
    hits.truncate(limit);
    if let Err(error) = repository
        .journal_recall(&scope, &body.query, &requested, &identifiers)
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    Json(json!({"hits": hits, "tiers": requested, "count": identifiers.len()})).into_response()
}

async fn reconcile(ScopedAppState(state): ScopedAppState, Json(body): Json<Value>) -> Response {
    let scope = body
        .get("scope")
        .and_then(Value::as_str)
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or("workspace")
        .to_string();
    if let Err(error) = state.memory.validate_identifier("scope", &scope) {
        return api_error(StatusCode::BAD_REQUEST, &error.to_string());
    }
    let repository = state.memory.repository();
    let semantic_rows = match repository.list_semantic(&scope, 2_000).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let mut reconciled_rows = semantic_rows.clone();
    let mut conflict_pairs = Vec::new();
    let mut semantic_conflicts = Vec::new();
    let mut details = Vec::new();
    let mut conflicts_truncated = false;
    'detect: for first_index in 0..semantic_rows.len() {
        for second_index in (first_index + 1)..semantic_rows.len() {
            let first = &semantic_rows[first_index];
            let second = &semantic_rows[second_index];
            if !is_active_semantic_state(&first.state)
                || !is_active_semantic_state(&second.state)
                || !first.subject.eq_ignore_ascii_case(&second.subject)
                || first.predicate.as_deref().map_or(true, str::is_empty)
                || first
                    .predicate
                    .as_deref()
                    .zip(second.predicate.as_deref())
                    .map_or(true, |(left, right)| !left.eq_ignore_ascii_case(right))
                || first
                    .object
                    .as_deref()
                    .zip(second.object.as_deref())
                    .map_or(true, |(left, right)| left.eq_ignore_ascii_case(right))
            {
                continue;
            }
            conflict_pairs.push((first_index, second_index));
            details.push(json!({
                "n1": semantic_statement(first),
                "n2": semantic_statement(second),
                "reason": format!(
                    "direct value contradiction: '{}' vs '{}' for predicate '{}'",
                    first.object.as_deref().unwrap_or_default(),
                    second.object.as_deref().unwrap_or_default(),
                    first.predicate.as_deref().unwrap_or_default()
                ),
                "first_id": first.id,
                "second_id": second.id
            }));
            if conflict_pairs.len() >= MAX_SEMANTIC_RECONCILIATION_PAIRS {
                conflicts_truncated = true;
                break 'detect;
            }
        }
    }

    let mut reconciled_count = 0usize;
    for (first_index, second_index) in conflict_pairs {
        let first = reconciled_rows[first_index].clone();
        let second = reconciled_rows[second_index].clone();
        if !is_active_semantic_state(&first.state) || !is_active_semantic_state(&second.state) {
            continue;
        }

        let first_created = match chrono::DateTime::parse_from_rfc3339(&first.created_at) {
            Ok(created_at) => created_at,
            Err(error) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("invalid semantic-memory timestamp: {error}"),
                );
            }
        };
        let second_created = match chrono::DateTime::parse_from_rfc3339(&second.created_at) {
            Ok(created_at) => created_at,
            Err(error) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!("invalid semantic-memory timestamp: {error}"),
                );
            }
        };
        let (first_state, second_state) = if first_created > second_created
            && first.confidence >= second.confidence - 0.15
        {
            ("asserted", "superseded")
        } else if second_created > first_created && second.confidence >= first.confidence - 0.15 {
            ("superseded", "asserted")
        } else {
            ("contested", "contested")
        };
        reconciled_rows[first_index].state = first_state.to_string();
        reconciled_rows[second_index].state = second_state.to_string();
        if first_state == "superseded" {
            reconciled_rows[first_index].superseded_by = Some(second.id.clone());
        } else if second_state == "superseded" {
            reconciled_rows[second_index].superseded_by = Some(first.id.clone());
        }
        let outcome = if first_state == "contested" {
            "contested"
        } else {
            "superseded"
        };
        let (record_a, record_b) = if first.id <= second.id {
            (first.id.as_str(), second.id.as_str())
        } else {
            (second.id.as_str(), first.id.as_str())
        };
        let identity = format!("{}\0{}\0{}\0{}", scope, record_a, record_b, outcome);
        let digest = Sha256::digest(identity.as_bytes());
        semantic_conflicts.push(SemanticConflictRow {
            id: format!("semconf_{}", hex::encode(digest)),
            scope: scope.clone(),
            subject: state.memory.redact_text(&first.subject),
            predicate: state
                .memory
                .redact_text(first.predicate.as_deref().unwrap_or_default()),
            record_a: record_a.to_string(),
            record_b: record_b.to_string(),
            detail: state.memory.redact_text(&format!(
                "{} contradicts {} for {}: '{}' versus '{}'; outcome: {}",
                first.id,
                second.id,
                first.predicate.as_deref().unwrap_or_default(),
                first.object.as_deref().unwrap_or_default(),
                second.object.as_deref().unwrap_or_default(),
                outcome
            )),
            outcome: outcome.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        });
        reconciled_count += 1;
    }
    let state_changes: Vec<(String, String, String, Option<String>)> = semantic_rows
        .iter()
        .zip(&reconciled_rows)
        .filter(|(before, after)| {
            before.state != after.state || before.superseded_by != after.superseded_by
        })
        .map(|(before, after)| {
            (
                after.id.clone(),
                before.state.clone(),
                after.state.clone(),
                after.superseded_by.clone(),
            )
        })
        .collect();
    if let Err(error) = repository
        .update_semantic_states(&scope, &state_changes, &semantic_conflicts)
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let working = match repository.list_working(&scope).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let now = chrono::Utc::now().fixed_offset();
    let mut expired_ids = Vec::new();
    for row in &working {
        if let Some(expires_at) = row.expires_at.as_deref() {
            let expires_at = match chrono::DateTime::parse_from_rfc3339(expires_at) {
                Ok(expires_at) => expires_at,
                Err(error) => {
                    return api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &format!("invalid persisted working-memory expiry: {error}"),
                    )
                }
            };
            if expires_at <= now {
                expired_ids.push(row.id.as_str());
            }
        }
    }
    let mut cleared = 0usize;
    let expired_count = expired_ids.len();
    for id in expired_ids {
        match repository.delete_working(&scope, id).await {
            Ok(true) => cleared += 1,
            Ok(false) => {}
            Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        }
    }
    let prospective = match repository.list_prospective(&scope).await {
        Ok(items) => items,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let mut cancelled = 0usize;
    for item in prospective {
        if item.state != "pending" {
            continue;
        }
        let due = match item.due_at.as_deref() {
            Some(due) => match chrono::DateTime::parse_from_rfc3339(due) {
                Ok(due) => due <= now,
                Err(error) => {
                    return api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &format!("invalid persisted prospective due time: {error}"),
                    )
                }
            },
            None => false,
        };
        if due {
            match repository.resolve_prospective(&item.id, "cancelled").await {
                Ok(true) => cancelled += 1,
                Ok(false) => {}
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
                }
            }
        }
    }
    Json(json!({
        "scope": scope,
        "reconciled_count": reconciled_count,
        "conflicts_detected_count": details.len(),
        "details": details,
        "conflicts_truncated": conflicts_truncated || semantic_rows.len() >= 2_000,
        "expired_working": expired_count,
        "cleared_working": cleared,
        "cancelled_intentions": cancelled,
    }))
    .into_response()
}

async fn semantic_conflicts(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ScopeQuery>,
) -> Response {
    let scope = scope_of(&query);
    let rows = match state
        .memory
        .repository()
        .list_semantic_conflicts(&scope, query.limit.unwrap_or(100))
        .await
    {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let data: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "scope": row.scope,
                "subject": row.subject,
                "predicate": row.predicate,
                "record_a": row.record_a,
                "record_b": row.record_b,
                "detail": row.detail,
                "outcome": row.outcome,
                "created_at": row.created_at,
            })
        })
        .collect();
    Json(json!({"data": data, "scope": scope})).into_response()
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

fn is_active_semantic_state(state: &str) -> bool {
    matches!(state, "asserted" | "supported" | "active")
}

/// Upper bound for the facts read window. It matches the repository's own
/// `list_semantic` clamp, so a wider window cannot return more rows anyway.
const MAX_FACT_SCAN: usize = 2_000;

/// Keeps only live fact states, in stored order, capped at `limit`.
fn live_fact_rows(rows: Vec<SemanticRow>, limit: usize) -> Vec<SemanticRow> {
    rows.into_iter()
        .filter(|row| is_active_semantic_state(&row.state))
        .take(limit)
        .collect()
}

const MAX_SEMANTIC_RECONCILIATION_PAIRS: usize = 1_000;

fn semantic_statement(row: &SemanticRow) -> String {
    match (&row.predicate, &row.object) {
        (Some(predicate), Some(object)) => {
            format!("{} {} {}", row.subject, predicate, object)
        }
        _ => row.content.clone(),
    }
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
        "superseded_by": row.superseded_by,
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

/// Splits working-memory rows into live rows and the expired count.
///
/// A read must never present an expired slot as live, but the reconcile
/// sweep still needs every row, so expiry is filtered here, at the read
/// endpoint, and not inside the repository listing the sweep consumes. A row
/// with an unparseable expiry stays visible: reconcile reports it as an
/// error instead of silently hiding it.
fn partition_live_working(
    rows: Vec<WorkingRow>,
    now: chrono::DateTime<chrono::FixedOffset>,
) -> (Vec<WorkingRow>, usize) {
    let mut live = Vec::with_capacity(rows.len());
    let mut expired = 0usize;
    for row in rows {
        match row
            .expires_at
            .as_deref()
            .map(chrono::DateTime::parse_from_rfc3339)
        {
            Some(Ok(expires_at)) if expires_at <= now => expired += 1,
            _ => live.push(row),
        }
    }
    (live, expired)
}

/// Keeps only intentions that are still live (`pending`); every other state
/// is resolved history. The withheld count is returned so the response says
/// how many rows were left out instead of dropping them silently.
fn live_prospective_rows(rows: Vec<ProspectiveRow>) -> (Vec<ProspectiveRow>, usize) {
    let mut live = Vec::with_capacity(rows.len());
    let mut resolved = 0usize;
    for row in rows {
        if row.state == "pending" {
            live.push(row);
        } else {
            resolved += 1;
        }
    }
    (live, resolved)
}

/// Working-memory rows a recall query may return: the needle matches the
/// payload and the slot is still live. Recall reads the same rows as the list
/// handler, so it applies the same liveness rule instead of handing an
/// expired slot back as a hit.
fn recall_working_rows(
    rows: Vec<WorkingRow>,
    needle: &str,
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Vec<WorkingRow> {
    let (live, _) = partition_live_working(rows, now);
    live.into_iter()
        .filter(|row| row.value.to_lowercase().contains(needle))
        .collect()
}

/// Prospective rows a recall query may return: the needle matches the
/// intention and only an unresolved (`pending`) intention is a live hit;
/// resolved rows are history and stay out of recall like the list handler.
fn recall_prospective_rows(rows: Vec<ProspectiveRow>, needle: &str) -> Vec<ProspectiveRow> {
    let (live, _) = live_prospective_rows(rows);
    live.into_iter()
        .filter(|row| row.intent.to_lowercase().contains(needle))
        .collect()
}

use phoenix_api_kernel::api_error_json as api_error;

#[cfg(test)]
mod tests {
    use super::*;

    fn semantic_row(id: &str, state: &str) -> SemanticRow {
        SemanticRow {
            id: id.into(),
            scope: "workspace".into(),
            subject: "release".into(),
            predicate: None,
            object: None,
            content: format!("fact {id}"),
            state: state.into(),
            confidence: 0.5,
            sources: "[]".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            superseded_by: None,
        }
    }

    #[test]
    fn facts_keep_only_live_states_and_honor_the_limit() {
        let rows = vec![
            semantic_row("asserted", "asserted"),
            semantic_row("refuted", "refuted"),
            semantic_row("superseded", "superseded"),
            semantic_row("supported", "supported"),
            semantic_row("contested", "contested"),
            semantic_row("active", "active"),
        ];
        let live = live_fact_rows(rows, 2);
        assert_eq!(
            live.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["asserted", "supported"],
        );
        let unbounded = live_fact_rows(
            vec![semantic_row("a", "asserted"), semantic_row("b", "active")],
            10,
        );
        assert_eq!(unbounded.len(), 2);
    }

    #[test]
    fn a_page_of_dead_facts_yields_no_live_rows() {
        let rows = vec![
            semantic_row("refuted", "refuted"),
            semantic_row("superseded", "superseded"),
        ];
        assert!(live_fact_rows(rows, 5).is_empty());
    }

    fn substrate_record(
        id: &str,
        state: &str,
        created_at: &str,
    ) -> phoenix_storage_surrealdb::memory_substrate::MemoryRecord {
        phoenix_storage_surrealdb::memory_substrate::MemoryRecord {
            id: id.into(),
            state: state.into(),
            created_at: Some(created_at.into()),
            content: format!("record {id}"),
            ..Default::default()
        }
    }

    fn browse_ids(browse: &SubstrateBrowse) -> Vec<&str> {
        browse
            .records
            .iter()
            .map(|record| record.id.as_str())
            .collect()
    }

    #[test]
    fn substrate_browse_defaults_to_live_rows_newest_first() {
        let records = vec![
            substrate_record("active-old", "active", "2026-01-01T00:00:00Z"),
            substrate_record("superseded-new", "superseded", "2026-01-03T00:00:00Z"),
            substrate_record("active-new", "active", "2026-01-02T00:00:00Z"),
        ];
        let browse = browse_substrate_records(records, &SubstrateQuery::default(), 50, 1_000);
        assert_eq!(browse_ids(&browse), ["active-new", "active-old"]);
        assert_eq!(
            browse.total, 2,
            "the total is the filtered set, not the page size"
        );
        assert!(!browse.capped);
        assert_eq!(browse.next_cursor, None);
    }

    #[test]
    fn substrate_browse_can_include_superseded_rows_on_request() {
        let records = vec![
            substrate_record("active", "active", "2026-01-01T00:00:00Z"),
            substrate_record("superseded", "superseded", "2026-01-03T00:00:00Z"),
        ];
        let browse = browse_substrate_records(
            records,
            &SubstrateQuery {
                include_superseded: true,
                ..SubstrateQuery::default()
            },
            50,
            1_000,
        );
        assert_eq!(browse_ids(&browse), ["superseded", "active"]);
    }

    #[test]
    fn substrate_browse_pages_with_a_cursor_without_repeating_rows() {
        let records = || {
            vec![
                substrate_record("r3", "active", "2026-01-03T00:00:00Z"),
                substrate_record("r2", "active", "2026-01-02T00:00:00Z"),
                substrate_record("r1", "active", "2026-01-01T00:00:00Z"),
            ]
        };
        let first = browse_substrate_records(
            records(),
            &SubstrateQuery {
                limit: Some(2),
                ..SubstrateQuery::default()
            },
            2,
            1_000,
        );
        assert_eq!(browse_ids(&first), ["r3", "r2"]);
        assert_eq!(first.total, 3);
        let cursor = first.next_cursor.expect("a second page exists");

        let second = browse_substrate_records(
            records(),
            &SubstrateQuery {
                cursor: Some(cursor),
                ..SubstrateQuery::default()
            },
            2,
            1_000,
        );
        assert_eq!(browse_ids(&second), ["r1"]);
        assert_eq!(
            second.total, 3,
            "the total does not shrink to the remaining page"
        );
        assert_eq!(second.next_cursor, None);
    }

    #[test]
    fn substrate_browse_marks_a_full_read_window_as_capped() {
        let records = vec![
            substrate_record("r2", "active", "2026-01-02T00:00:00Z"),
            substrate_record("r1", "active", "2026-01-01T00:00:00Z"),
        ];
        let browse = browse_substrate_records(records, &SubstrateQuery::default(), 1, 2);
        assert!(browse.capped, "a full read window may hide more rows");
        assert_eq!(browse.total, 2);
    }

    fn working_row(id: &str, expires_at: Option<&str>) -> WorkingRow {
        WorkingRow {
            id: id.into(),
            scope: "workspace".into(),
            task_id: "task".into(),
            key: id.into(),
            value: "value".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            expires_at: expires_at.map(str::to_string),
        }
    }

    #[test]
    fn working_list_hides_expired_rows() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-02-01T00:00:00Z").unwrap();
        let rows = vec![
            working_row("expired", Some("2026-01-15T00:00:00Z")),
            working_row("live", Some("2026-03-01T00:00:00Z")),
            working_row("no-expiry", None),
        ];
        let (live, expired) = partition_live_working(rows, now);
        assert_eq!(
            live.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["live", "no-expiry"]
        );
        assert_eq!(expired, 1);
    }

    fn prospective_row(id: &str, state: &str) -> ProspectiveRow {
        ProspectiveRow {
            id: id.into(),
            scope: "workspace".into(),
            intent: format!("intent {id}"),
            state: state.into(),
            trigger: "{}".into(),
            due_at: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            completed_at: None,
        }
    }

    #[test]
    fn prospective_list_keeps_only_live_intentions() {
        let rows = vec![
            prospective_row("pending", "pending"),
            prospective_row("completed", "completed"),
            prospective_row("cancelled", "cancelled"),
        ];
        let (live, resolved) = live_prospective_rows(rows);
        assert_eq!(
            live.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["pending"]
        );
        assert_eq!(resolved, 2);
    }

    #[test]
    fn recall_hides_expired_working_and_resolved_prospective_rows() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-02-01T00:00:00Z").unwrap();
        let working = recall_working_rows(
            vec![
                working_row("expired", Some("2026-01-15T00:00:00Z")),
                working_row("live", Some("2026-03-01T00:00:00Z")),
                working_row("no-expiry", None),
            ],
            "value",
            now,
        );
        assert_eq!(
            working
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            ["live", "no-expiry"],
            "an expired working slot is history, not a recall hit"
        );
        let prospective = recall_prospective_rows(
            vec![
                prospective_row("pending", "pending"),
                prospective_row("completed", "completed"),
                prospective_row("cancelled", "cancelled"),
            ],
            "intent",
        );
        assert_eq!(
            prospective
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            ["pending"],
            "a resolved intention is history, not a recall hit"
        );
    }

    #[test]
    fn export_discloses_every_truncated_tier() {
        let returned = [("episodic", 500), ("local", 100), ("semantic", 5)];
        let totals = [("episodic", 501), ("local", 250), ("semantic", 5)];
        assert_eq!(truncated_tiers(&returned, &totals), ["episodic", "local"]);
    }

    #[test]
    fn semantic_import_round_trips_scope_state_and_relations() {
        let row = SemanticRow {
            scope: "bot:alpha".into(),
            predicate: Some("located_in".into()),
            object: Some("berlin".into()),
            state: "superseded".into(),
            superseded_by: Some("msem_new".into()),
            ..semantic_row("msem_old", "superseded")
        };
        match plan_import_item(&semantic_json(&row), "workspace") {
            ImportTarget::Semantic(restored) => {
                assert_eq!(restored.id, row.id);
                assert_eq!(restored.scope, "bot:alpha");
                assert_eq!(restored.state, "superseded");
                assert_eq!(restored.subject, row.subject);
                assert_eq!(restored.predicate.as_deref(), Some("located_in"));
                assert_eq!(restored.object.as_deref(), Some("berlin"));
                assert_eq!(restored.superseded_by.as_deref(), Some("msem_new"));
            }
            _ => panic!("expected a semantic restore"),
        }
    }

    #[test]
    fn episodic_import_round_trips_outcome_strength_and_expiry() {
        let row = EpisodicRow {
            id: "mepi_1".into(),
            scope: "bot:beta".into(),
            trace: "{\"tool\":\"search\"}".into(),
            content: "searched the docs".into(),
            outcome: Some("success".into()),
            strength: 0.8,
            sources: "[\"doc\"]".into(),
            created_at: "2026-01-02T00:00:00Z".into(),
            expires_at: Some("2026-02-02T00:00:00Z".into()),
        };
        match plan_import_item(&episodic_json(&row), "workspace") {
            ImportTarget::Episodic(restored) => {
                assert_eq!(restored.scope, "bot:beta");
                assert_eq!(restored.outcome.as_deref(), Some("success"));
                assert!((restored.strength - 0.8).abs() < f64::EPSILON);
                assert_eq!(restored.expires_at.as_deref(), Some("2026-02-02T00:00:00Z"));
                assert_eq!(
                    serde_json::from_str::<Value>(&restored.trace).unwrap(),
                    json!({"tool": "search"})
                );
                assert_eq!(
                    serde_json::from_str::<Value>(&restored.sources).unwrap(),
                    json!(["doc"])
                );
            }
            _ => panic!("expected an episodic restore"),
        }
    }

    #[test]
    fn working_and_prospective_imports_keep_their_payloads() {
        let working = WorkingRow {
            id: "mwrk_1".into(),
            scope: "bot:gamma".into(),
            task_id: "task".into(),
            key: "k".into(),
            value: "remember me".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            expires_at: Some("2026-03-01T00:00:00Z".into()),
        };
        match plan_import_item(&working_json(&working), "workspace") {
            ImportTarget::Working(restored) => {
                assert_eq!(restored.scope, "bot:gamma");
                assert_eq!(restored.value, "remember me");
                assert_eq!(restored.expires_at.as_deref(), Some("2026-03-01T00:00:00Z"));
            }
            _ => panic!("expected a working restore"),
        }
        let prospective = ProspectiveRow {
            id: "mpros_1".into(),
            scope: "bot:gamma".into(),
            intent: "follow up".into(),
            state: "completed".into(),
            trigger: "{\"at\":\"2026-01-01T00:00:00Z\"}".into(),
            due_at: Some("2026-01-01T00:00:00Z".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            completed_at: Some("2026-01-02T00:00:00Z".into()),
        };
        match plan_import_item(&prospective_json(&prospective), "workspace") {
            ImportTarget::Prospective(restored) => {
                assert_eq!(restored.intent, "follow up");
                assert_eq!(restored.state, "completed");
                assert_eq!(
                    restored.completed_at.as_deref(),
                    Some("2026-01-02T00:00:00Z")
                );
            }
            _ => panic!("expected a prospective restore"),
        }
    }

    #[test]
    fn record_import_keeps_the_exported_expiry_and_origin() {
        match plan_import_item(
            &json!({
                "id": "m_01origin",
                "tier": "local",
                "content": "an expiring note",
                "kind": "note",
                "expires_at": "2026-02-02T00:00:00Z",
            }),
            "workspace",
        ) {
            ImportTarget::Record(write) => {
                assert_eq!(
                    write.expires_at.as_deref(),
                    Some("2026-02-02T00:00:00Z"),
                    "an imported record must keep its expiry instead of becoming permanent"
                );
                assert_eq!(
                    write.source_ref.as_deref(),
                    Some("m_01origin"),
                    "the exported id must stay traceable even though the write path re-mints it"
                );
            }
            _ => panic!("expected a record ingest"),
        }
    }

    #[test]
    fn untiered_items_still_ingest_as_records_and_unknown_tiers_are_skipped() {
        match plan_import_item(
            &json!({"content": "plain note", "scope": "bot:delta", "kind": "note"}),
            "workspace",
        ) {
            ImportTarget::Record(write) => {
                assert_eq!(write.scope.as_deref(), Some("bot:delta"));
                assert_eq!(write.content, "plain note");
            }
            _ => panic!("expected a record ingest"),
        }
        assert!(matches!(
            plan_import_item(&json!({"tier": "mystery", "content": "x"}), "workspace"),
            ImportTarget::Skipped(_)
        ));
        assert!(matches!(
            plan_import_item(&json!({"tier": "semantic"}), "workspace"),
            ImportTarget::Skipped(_)
        ));
    }
}

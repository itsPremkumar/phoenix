use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_memory::{
    Consent, ContextAssembler, HybridRetriever, MemoryType, PreferenceService, Provenance,
    ProvenanceSource, RelationKind, RetrievalOptions, Sensitivity,
};

use crate::{AppState, ScopedAppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/memory/types", get(types))
        .route("/api/memory/overview", get(overview))
        .route("/api/memory/records", get(list_records).post(create_record))
        .route(
            "/api/memory/records/{record_id}",
            get(get_record).delete(forget_record),
        )
        .route(
            "/api/memory/records/{record_id}/invalidate",
            post(invalidate_record),
        )
        .route("/api/memory/recall", post(recall))
        .route(
            "/api/memory/preferences",
            get(list_preferences).post(set_preference),
        )
        .route(
            "/api/memory/preferences/{preference_id}",
            axum::routing::delete(delete_preference),
        )
        .route("/api/memory/relations/{record_id}", get(relations))
        .route("/api/memory/relations", post(create_relation))
        .route("/api/memory/summaries", get(summaries))
        .route("/api/memory/conflicts", get(conflicts))
        .route(
            "/api/memory/conflicts/{conflict_id}/resolve",
            post(resolve_conflict),
        )
        .route("/api/memory/consolidate", post(consolidate))
        .route("/api/memory/benchmark", post(benchmark))
        .route("/api/memory/backup", post(backup))
        .route("/api/memory/restore", post(restore))
        .route(
            "/api/memory/records/{record_id}/reinforce",
            post(reinforce_record),
        )
        .route(
            "/api/memory/records/{record_id}/outcome",
            post(record_outcome),
        )
        .route("/api/memory/summarize", post(summarize))
        .route("/api/memory/decay", get(decay))
        .route("/api/memory/health", get(health))
        .route(
            "/api/memory/consolidation/proposals",
            get(proposals).post(plan),
        )
        .route(
            "/api/memory/consolidation/proposals/{proposal_id}",
            post(apply_proposal),
        )
        .route("/api/memory/dream", post(dream))
        .route(
            "/api/memory/consensus",
            get(consensus).post(record_divergences),
        )
        .route("/api/memory/beliefs", get(beliefs).post(claim_belief))
        .route(
            "/api/memory/beliefs/{belief_id}",
            axum::routing::delete(retract_belief),
        )
        .route(
            "/api/memory/experiences",
            get(experiences).post(record_experience),
        )
        .route(
            "/api/memory/experiences/{experience_id}/outcome",
            post(record_experience_outcome),
        )
        .route("/api/memory/consequence", post(simulate_consequence))
        .route("/api/memory/failures", get(failure_counts))
        .route("/api/memory/ground", post(ground_claim))
        .route("/api/memory/repair", post(repair))
}

#[derive(Debug, Default, Deserialize)]
pub struct RecordQuery {
    pub scope: Option<String>,
    #[serde(rename = "type")]
    pub memory_type: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRecord {
    pub content: String,
    #[serde(rename = "type")]
    pub memory_type: Option<String>,
    pub scope: Option<String>,
    pub key: Option<String>,
    pub agent_id: Option<String>,
    pub summary: Option<String>,
    pub tags: Option<Vec<String>>,
    pub source: Option<String>,
    pub confidence: Option<f64>,
    pub salience: Option<f64>,
    pub importance: Option<f64>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecallRequest {
    pub query: String,
    pub scope: Option<String>,
    #[serde(rename = "type")]
    pub memory_type: Option<String>,
    pub limit: Option<usize>,
    pub context_budget_bytes: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPreference {
    pub key: String,
    pub value: String,
    pub subject: Option<String>,
    pub scope: Option<String>,
    pub sensitivity: Option<String>,
    pub consent: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveConflict {
    pub keep: String,
    pub refute: String,
    pub resolution: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsolidateRequest {
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchmarkRequest {
    #[serde(default = "default_benchmark_records")]
    pub records: usize,
    #[serde(default = "default_benchmark_topics")]
    pub topics: usize,
    #[serde(default = "default_benchmark_queries")]
    pub queries: usize,
    #[serde(default = "default_benchmark_top_k")]
    pub top_k: usize,
    #[serde(default = "default_true")]
    pub cleanup: bool,
    #[serde(default)]
    pub verbose: bool,
}

fn default_benchmark_records() -> usize {
    200
}
fn default_benchmark_topics() -> usize {
    20
}
fn default_benchmark_queries() -> usize {
    40
}
fn default_benchmark_top_k() -> usize {
    10
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreRequest {
    pub backup: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeRequest {
    pub success: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummarizeRequest {
    pub thread_id: String,
    pub scope: Option<String>,
    #[serde(default = "default_summarize_turns")]
    pub turns: usize,
}

fn default_summarize_turns() -> usize {
    40
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvalidateRecord {
    pub state: String,
}

async fn types(ScopedAppState(_state): ScopedAppState) -> Response {
    let types: Vec<Value> = MemoryType::ALL
        .iter()
        .map(|memory_type| {
            json!({
                "type": memory_type.as_str(),
                "retention_days": memory_type.default_retention_days(),
                "default_confidence": memory_type.default_confidence(),
                "default_salience": memory_type.default_salience(),
                "default_importance": memory_type.default_importance(),
                "transient": memory_type.is_transient(),
                "durable": memory_type.is_durable(),
                "private": memory_type.is_private(),
                "requires_provenance": memory_type.requires_provenance(),
                "cognitive_tier": memory_type.cognitive_tier().map(|tier| tier.as_str()),
            })
        })
        .collect();
    Json(json!({"data": types})).into_response()
}

async fn overview(ScopedAppState(state): ScopedAppState) -> Response {
    let scope = state.config.memory.scope_name();
    match state.memory.overview(&scope).await {
        Ok(counts) => {
            let data: Vec<Value> = counts
                .into_iter()
                .map(|(memory_type, count)| json!({"type": memory_type.as_str(), "count": count}))
                .collect();
            Json(json!({"data": data, "scope": scope})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn list_records(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let types = match &query.memory_type {
        Some(name) => match MemoryType::parse(name) {
            Some(memory_type) => vec![memory_type],
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    &format!("`{name}` is not a known memory type"),
                );
            }
        },
        None => Vec::new(),
    };
    let mut items = Vec::new();
    for memory_type in &types {
        match state.memory.list_typed(*memory_type, &scope, limit).await {
            Ok(records) => items.extend(records),
            Err(error) => {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
            }
        }
    }
    if types.is_empty() {
        match state.memory.list_all(&scope, limit).await {
            Ok(records) => {
                items.extend(records);
            }
            Err(error) => {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
            }
        }
    }
    let data: Vec<Value> = items
        .into_iter()
        .take(limit)
        .map(|item| serde_json::to_value(&item).unwrap_or(Value::Null))
        .collect();
    Json(json!({"data": data, "scope": scope})).into_response()
}

async fn create_record(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<CreateRecord>,
) -> Response {
    let memory_type = match &body.memory_type {
        Some(name) => match MemoryType::parse(name) {
            Some(memory_type) => memory_type,
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    &format!("`{name}` is not a known memory type"),
                );
            }
        },
        None => MemoryType::Note,
    };
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let provenance = match &body.source {
        Some(source) => {
            Provenance::single(ProvenanceSource::new("operator_api").with_reference(source.clone()))
        }
        None => Provenance::default(),
    };
    let request = phoenix_memory::MemoryWrite {
        memory_type: Some(memory_type),
        scope: Some(scope),
        key: body.key.clone(),
        agent_id: body.agent_id.clone(),
        content: body.content.clone(),
        summary: body.summary.clone(),
        tags: body.tags.clone().unwrap_or_default(),
        source_kind: Some("operator_api".to_string()),
        confidence: body.confidence,
        salience: body.salience,
        importance: body.importance,
        provenance,
        valid_from: body.valid_from.clone(),
        valid_to: body.valid_to.clone(),
        ..phoenix_memory::MemoryWrite::default()
    };
    match state.memory.write(request).await {
        Ok(item) => (StatusCode::CREATED, Json(json!({"data": item}))).into_response(),
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn get_record(
    ScopedAppState(state): ScopedAppState,
    Path(record_id): Path<String>,
) -> Response {
    if record_id.trim().is_empty() || record_id.len() > 128 {
        return api_error(StatusCode::BAD_REQUEST, "invalid memory ID");
    }
    match state.memory.get(&record_id).await {
        Ok(Some(item)) => Json(json!({"data": item})).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "memory not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn forget_record(
    ScopedAppState(state): ScopedAppState,
    Path(record_id): Path<String>,
) -> Response {
    if record_id.trim().is_empty() || record_id.len() > 128 {
        return api_error(StatusCode::BAD_REQUEST, "invalid memory ID");
    }
    match state.memory.get(&record_id).await {
        Ok(None) => api_error(StatusCode::NOT_FOUND, "memory not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
        Ok(Some(_)) => match state.memory.forget(&record_id).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
        },
    }
}

async fn invalidate_record(
    ScopedAppState(state): ScopedAppState,
    Path(record_id): Path<String>,
    Json(body): Json<InvalidateRecord>,
) -> Response {
    let target = match phoenix_memory::MemoryState::parse(&body.state) {
        Some(target) => target,
        None => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "`state` must be one of active, superseded, refuted, expired, forgotten or deleted",
            );
        }
    };
    let effective = match target {
        phoenix_memory::MemoryState::Deleted => phoenix_memory::MemoryState::Forgotten,
        other => other,
    };
    match state.memory.invalidate(&record_id, effective).await {
        Ok(true) => Json(json!({
            "invalidated": record_id,
            "state": effective.as_str(),
        }))
        .into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "memory not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn recall(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<RecallRequest>,
) -> Response {
    if body.query.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "`query` must be a non-empty string",
        );
    }
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let types = match &body.memory_type {
        Some(name) => match MemoryType::parse(name) {
            Some(memory_type) => vec![memory_type],
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    &format!("`{name}` is not a known memory type"),
                );
            }
        },
        None => Vec::new(),
    };
    let limit = body.limit.unwrap_or(8).clamp(1, 50);
    let retriever = match memory_plugin_service(
        &state,
        phoenix_memory::MemoryPlugin::RETRIEVAL_PLUGIN,
        || HybridRetriever::new(state.memory.clone()),
    ) {
        Ok(service) => service,
        Err(response) => return response,
    };
    let mut options = RetrievalOptions {
        limit,
        types,
        ..RetrievalOptions::default()
    };
    if !state.config.memory.hybrid_search {
        options.vector_weight = 0.0;
    }
    let hits = match retriever
        .retrieve(&body.query, Some(&scope), &options)
        .await
    {
        Ok(hits) => hits,
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            return api_error(StatusCode::BAD_REQUEST, &message);
        }
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let assembler =
        match memory_plugin_service(&state, phoenix_memory::MemoryPlugin::CONTEXT_PLUGIN, || {
            ContextAssembler::new(state.memory.clone())
        }) {
            Ok(service) => service,
            Err(response) => return response,
        };
    let budget = body
        .context_budget_bytes
        .unwrap_or(state.config.memory.context_budget_bytes)
        .clamp(512, 65_536);
    let context = assembler.assemble_from(hits.clone(), budget);
    let data: Vec<Value> = hits
        .iter()
        .map(|hit| {
            json!({
                "id": hit.item.id,
                "type": hit.item.memory_type.as_str(),
                "scope": hit.item.scope,
                "content": hit.item.content,
                "summary": hit.item.summary,
                "confidence": hit.item.confidence,
                "relevance": hit.score,
                "lexical_rank": hit.lexical_rank,
                "vector_rank": hit.vector_rank,
                "state": hit.item.state.as_str(),
                "created_at": hit.item.created_at,
            })
        })
        .collect();
    Json(json!({
        "data": data,
        "scope": scope,
        "context": context.text,
        "memory_ids": context.memory_ids,
    }))
    .into_response()
}

async fn list_preferences(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let preferences = match memory_plugin_service(
        &state,
        phoenix_memory::MemoryPlugin::PREFERENCES_PLUGIN,
        || PreferenceService::new(state.memory.clone()),
    ) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match preferences.list(&scope).await {
        Ok(preferences) => {
            let data: Vec<Value> = preferences.iter().map(preference_json).collect();
            Json(json!({"data": data, "scope": scope})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

fn preference_json(preference: &phoenix_memory::MemoryPreference) -> Value {
    json!({
        "id": preference.id,
        "scope": preference.scope,
        "subject": preference.subject,
        "key": preference.key,
        "value": preference.value,
        "category": preference.category,
        "sensitivity": preference.sensitivity.as_str(),
        "consent": preference.consent.as_str(),
        "is_applicable": preference.is_applicable(),
        "is_shareable": preference.is_shareable(),
        "confidence": preference.confidence,
        "created_at": preference.created_at,
        "updated_at": preference.updated_at,
    })
}

async fn set_preference(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<SetPreference>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let subject = body.subject.clone().unwrap_or_else(|| "user".to_string());
    let sensitivity = match &body.sensitivity {
        Some(name) => match Sensitivity::parse(name) {
            Some(sensitivity) => sensitivity,
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    &format!("`{name}` is not a known sensitivity"),
                );
            }
        },
        None => Sensitivity::Normal,
    };
    let consent = match &body.consent {
        Some(name) => match Consent::parse(name) {
            Some(consent) => consent,
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    &format!("`{name}` is not a known consent state"),
                );
            }
        },
        None => Consent::Granted,
    };
    let preferences = match memory_plugin_service(
        &state,
        phoenix_memory::MemoryPlugin::PREFERENCES_PLUGIN,
        || PreferenceService::new(state.memory.clone()),
    ) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match preferences
        .set(
            &scope,
            &subject,
            &body.key,
            &body.value,
            sensitivity,
            consent,
        )
        .await
    {
        Ok(preference) => (
            StatusCode::CREATED,
            Json(json!({"data": preference_json(&preference)})),
        )
            .into_response(),
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn delete_preference(
    ScopedAppState(state): ScopedAppState,
    Path(preference_id): Path<String>,
) -> Response {
    if preference_id.trim().is_empty() || preference_id.len() > 128 {
        return api_error(StatusCode::BAD_REQUEST, "invalid preference ID");
    }
    let preferences = match memory_plugin_service(
        &state,
        phoenix_memory::MemoryPlugin::PREFERENCES_PLUGIN,
        || PreferenceService::new(state.memory.clone()),
    ) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match preferences.remove(&preference_id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "preference not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRelation {
    pub from_id: String,
    pub to_id: String,
    pub relation: String,
    pub weight: Option<f64>,
}

async fn relations(
    ScopedAppState(state): ScopedAppState,
    Path(record_id): Path<String>,
) -> Response {
    if record_id.trim().is_empty() || record_id.len() > 128 {
        return api_error(StatusCode::BAD_REQUEST, "invalid memory ID");
    }
    match state.memory.links(&record_id).await {
        Ok(links) => {
            let data: Vec<Value> = links
                .iter()
                .map(|link| {
                    json!({
                        "id": link.id,
                        "from_id": link.from_id,
                        "to_id": link.to_id,
                        "relation": link.relation,
                        "weight": link.weight,
                        "created_at": link.created_at,
                    })
                })
                .collect();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn create_relation(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<CreateRelation>,
) -> Response {
    let relation = match RelationKind::parse(&body.relation) {
        Some(relation) => relation,
        None => {
            return api_error(
                StatusCode::BAD_REQUEST,
                &format!("`{}` is not a known relation", body.relation),
            );
        }
    };
    match state
        .memory
        .link(
            &body.from_id,
            &body.to_id,
            relation,
            body.weight.unwrap_or(1.0),
        )
        .await
    {
        Ok(id) => (StatusCode::CREATED, Json(json!({"id": id}))).into_response(),
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn summaries(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    match state.memory.summaries(&scope, None, 100).await {
        Ok(summaries) => {
            let data: Vec<Value> = summaries
                .iter()
                .map(|summary| {
                    json!({
                        "id": summary.id,
                        "scope": summary.scope,
                        "thread_id": summary.thread_id,
                        "kind": summary.kind,
                        "content": summary.content,
                        "covers_from": summary.covers_from,
                        "covers_to": summary.covers_to,
                        "message_count": summary.message_count,
                        "source_ids": summary.source_ids,
                        "created_at": summary.created_at,
                    })
                })
                .collect();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn conflicts(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    match state
        .store
        .list_memory_conflicts(&scope, Some("open"), 100)
        .await
    {
        Ok(conflicts) => {
            let data: Vec<Value> = conflicts
                .iter()
                .map(|conflict| {
                    json!({
                        "id": conflict.id,
                        "scope": conflict.scope,
                        "subject": conflict.subject,
                        "predicate": conflict.predicate,
                        "record_a": conflict.record_a,
                        "record_b": conflict.record_b,
                        "detail": serde_json::from_str::<Value>(&conflict.detail).unwrap_or(Value::Null),
                        "status": conflict.status,
                        "created_at": conflict.created_at,
                    })
                })
                .collect();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn resolve_conflict(
    ScopedAppState(state): ScopedAppState,
    Path(conflict_id): Path<String>,
    Json(body): Json<ResolveConflict>,
) -> Response {
    if body.keep.trim().is_empty() || body.refute.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "`keep` and `refute` are required");
    }
    let consolidation = match consolidation_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    let resolution = body
        .resolution
        .clone()
        .unwrap_or_else(|| "resolved by the operator".to_string());
    match consolidation
        .resolve_conflict(&conflict_id, &body.keep, &body.refute, &resolution)
        .await
    {
        Ok(true) => Json(json!({"resolved": conflict_id})).into_response(),
        Ok(false) => api_error(StatusCode::CONFLICT, "the conflict is not open"),
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn consolidate(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<ConsolidateRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let consolidation = match consolidation_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match consolidation.consolidate(&scope).await {
        Ok(report) => Json(json!({
            "scope": scope,
            "expired": report.expired,
            "deduplicated": report.deduplicated,
            "promoted": report.promoted.len(),
            "conflicts": report.conflicts.len(),
            "trimmed": report.trimmed,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

pub(crate) fn consolidation_service(
    state: &AppState,
) -> Result<phoenix_memory::ConsolidationService, Response> {
    let service = memory_plugin_service(
        state,
        phoenix_memory::MemoryPlugin::CONSOLIDATION_PLUGIN,
        || phoenix_memory::ConsolidationService::new(state.memory.clone()),
    )?;
    let service = service
        .as_ref()
        .clone()
        .with_policy(phoenix_memory::ConsolidationPolicy {
            max_items_per_type: state.config.memory.max_items_per_type,
            ..phoenix_memory::ConsolidationPolicy::default()
        });
    if !state.config.memory.model_conflict_detection {
        return Ok(service);
    }
    match model_detector(state) {
        Some(detector) => Ok(service.with_detector(detector)),
        None => Ok(service),
    }
}

fn model_detector(
    state: &AppState,
) -> Option<std::sync::Arc<phoenix_memory::ModelConflictDetector>> {
    let model = state.config.default_model.clone()?;
    Some(std::sync::Arc::new(
        phoenix_memory::ModelConflictDetector::new(
            std::sync::Arc::new(state.models.clone()),
            model,
        ),
    ))
}

fn memory_plugin_service<T>(
    state: &AppState,
    plugin_id: &'static str,
    compatibility: impl FnOnce() -> T,
) -> Result<std::sync::Arc<T>, Response>
where
    T: phoenix_memory::MemoryServiceBinding,
{
    let prototype = if let Some(status) = state
        .plugin_statuses
        .iter()
        .find(|status| status.id == plugin_id)
    {
        if status.state != phoenix_plugins::PluginState::Active {
            return Err(api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("memory plugin `{plugin_id}` is not active"),
            ));
        }
        state.tools.runtime_service::<T>().ok_or_else(|| {
            api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("memory plugin `{plugin_id}` did not publish its required service"),
            )
        })?
    } else if state.plugin_statuses.is_empty() {
        std::sync::Arc::new(compatibility())
    } else {
        return Err(api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("memory plugin `{plugin_id}` is not part of the active composition"),
        ));
    };
    Ok(std::sync::Arc::new(
        prototype.bind_memory(state.memory.clone()),
    ))
}

fn summary_service(state: &AppState) -> Result<phoenix_memory::SummaryService, Response> {
    let service = memory_plugin_service(state, "phoenix.memory.summarization", || {
        phoenix_memory::SummaryService::new(state.memory.clone())
    })?;
    let service = service.as_ref().clone();
    if !state.config.memory.model_summarization {
        return Ok(service);
    }
    let Some(model) = state.config.default_model.clone() else {
        return Ok(service);
    };
    Ok(
        service.with_summarizer(std::sync::Arc::new(phoenix_memory::ModelSummarizer::new(
            std::sync::Arc::new(state.models.clone()),
            model,
        ))),
    )
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

async fn reinforce_record(
    ScopedAppState(state): ScopedAppState,
    Path(record_id): Path<String>,
) -> Response {
    if record_id.trim().is_empty() || record_id.len() > 128 {
        return api_error(StatusCode::BAD_REQUEST, "invalid memory ID");
    }
    match state.memory.reinforce(&record_id).await {
        Ok(true) => Json(json!({"reinforced": record_id})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "memory not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn record_outcome(
    ScopedAppState(state): ScopedAppState,
    Path(record_id): Path<String>,
    Json(body): Json<OutcomeRequest>,
) -> Response {
    if record_id.trim().is_empty() || record_id.len() > 128 {
        return api_error(StatusCode::BAD_REQUEST, "invalid memory ID");
    }
    match state
        .memory
        .record_procedure_outcome(&record_id, body.success)
        .await
    {
        Ok(true) => Json(json!({"recorded": record_id, "success": body.success})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "memory not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn benchmark(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<BenchmarkRequest>,
) -> Response {
    let options = phoenix_memory::BenchmarkOptions {
        records: body.records,
        topics: body.topics,
        queries: body.queries,
        top_k: body.top_k,
        scope: "benchmark".to_string(),
        cleanup: body.cleanup,
    };
    let benchmark = match memory_plugin_service(&state, "phoenix.memory.benchmark", || {
        phoenix_memory::MemoryBenchmarkService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match benchmark.run(&options).await {
        Ok(report) => {
            let mut payload = serde_json::to_value(&report).unwrap_or(Value::Null);
            if !body.verbose {
                if let Some(object) = payload.as_object_mut() {
                    object.remove("cases");
                }
            }
            Json(json!({"data": payload})).into_response()
        }
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn backup(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<ConsolidateRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let backup = match memory_plugin_service(&state, "phoenix.memory.backup", || {
        phoenix_memory::MemoryBackupService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match backup.export(&scope).await {
        Ok(document) => Json(json!({"data": document})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn restore(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<RestoreRequest>,
) -> Response {
    let raw = match serde_json::to_string(&body.backup) {
        Ok(raw) => raw,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    };
    let document = match phoenix_memory::backup::parse_backup(&raw) {
        Ok(document) => document,
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            return api_error(StatusCode::BAD_REQUEST, &message);
        }
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let backup = match memory_plugin_service(&state, "phoenix.memory.backup", || {
        phoenix_memory::MemoryBackupService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match backup.import(&document).await {
        Ok(report) => Json(json!({"data": report})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn summarize(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<SummarizeRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let thread_id: phoenix_core::ThreadId = match body.thread_id.parse() {
        Ok(thread_id) => thread_id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
    };
    let messages = match state
        .store
        .list_messages(thread_id, body.turns.clamp(1, 500))
        .await
    {
        Ok(messages) => messages,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let turns: Vec<phoenix_memory::Turn> = messages
        .iter()
        .map(|message| phoenix_memory::Turn {
            role: message.role.clone(),
            text: message.parts.clone(),
            message_id: Some(message.id.clone()),
        })
        .collect();
    if turns.is_empty() {
        return api_error(
            StatusCode::NOT_FOUND,
            "the thread has no messages to summarize",
        );
    }
    let summaries = match summary_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match summaries
        .summarize(&scope, Some(&body.thread_id), &turns)
        .await
    {
        Ok(summary) => Json(json!({"data": summary})).into_response(),
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyProposalRequest {
    #[serde(default = "default_apply_action")]
    pub action: String,
    #[serde(default)]
    pub note: Option<String>,
}

fn default_apply_action() -> String {
    "apply".to_string()
}

async fn proposals(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let consolidation = match consolidation_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match consolidation.proposals(&scope, Some("pending")).await {
        Ok(proposals) => {
            let data: Vec<Value> = proposals
                .iter()
                .map(|proposal| serde_json::to_value(proposal).unwrap_or(Value::Null))
                .collect();
            Json(json!({"data": data, "scope": scope})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn plan(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<ConsolidateRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let consolidation = match consolidation_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match consolidation.plan(&scope).await {
        Ok(proposal) => (StatusCode::CREATED, Json(json!({"data": proposal}))).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn apply_proposal(
    ScopedAppState(state): ScopedAppState,
    Path(proposal_id): Path<String>,
    Json(body): Json<ApplyProposalRequest>,
) -> Response {
    let consolidation = match consolidation_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match body.action.as_str() {
        "apply" => match consolidation
            .apply(&proposal_id, body.note.as_deref())
            .await
        {
            Ok(report) => Json(json!({"data": report})).into_response(),
            Err(phoenix_core::PhoenixError::NotFound { .. }) => api_error(
                StatusCode::NOT_FOUND,
                "the consolidation proposal was not found",
            ),
            Err(phoenix_core::PhoenixError::Invalid(message)) => {
                api_error(StatusCode::BAD_REQUEST, &message)
            }
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
        },
        "reject" => match consolidation
            .reject(&proposal_id, body.note.as_deref())
            .await
        {
            Ok(true) => Json(json!({"rejected": proposal_id})).into_response(),
            Ok(false) => api_error(StatusCode::CONFLICT, "the proposal is not pending"),
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
        },
        other => api_error(
            StatusCode::BAD_REQUEST,
            &format!("`{other}` is not a known action; use apply or reject"),
        ),
    }
}

async fn dream(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<ConsolidateRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let consolidation = match consolidation_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match consolidation.dream(&scope).await {
        Ok(report) => Json(json!({"data": report, "scope": scope})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn consensus(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let service = match memory_plugin_service(&state, "phoenix.memory.consensus", || {
        phoenix_memory::ConsensusService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service.report(&scope).await {
        Ok(reports) => {
            let data: Vec<Value> = reports
                .iter()
                .map(|report| serde_json::to_value(report).unwrap_or(Value::Null))
                .collect();
            let divergences = reports
                .iter()
                .filter(|report| report.has_divergence())
                .count();
            Json(json!({
                "data": data,
                "scope": scope,
                "agents": reports.len(),
                "divergences": divergences,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn record_divergences(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<ConsolidateRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let service = match memory_plugin_service(&state, "phoenix.memory.consensus", || {
        phoenix_memory::ConsensusService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service.record_divergences(&scope).await {
        Ok(recorded) => Json(json!({"recorded": recorded, "scope": scope})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimBeliefRequest {
    pub proposition: String,
    pub subject: Option<String>,
    pub confidence: Option<f64>,
    pub reason: Option<String>,
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordExperienceRequest {
    pub situation: String,
    pub action: String,
    pub outcome: String,
    #[serde(default = "default_true")]
    pub success: bool,
    pub min_evidence: Option<i64>,
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperienceOutcomeRequest {
    pub success: bool,
    pub evidence: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsequenceRequest {
    pub action: String,
    pub scope: Option<String>,
}

async fn beliefs(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let service = match memory_plugin_service(&state, "phoenix.memory.epistemic", || {
        phoenix_memory::EpistemicService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service.beliefs(&scope).await {
        Ok(beliefs) => {
            let data: Vec<Value> = beliefs
                .iter()
                .map(|belief| serde_json::to_value(belief).unwrap_or(Value::Null))
                .collect();
            Json(json!({"data": data, "scope": scope})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn claim_belief(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<ClaimBeliefRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let service = match memory_plugin_service(&state, "phoenix.memory.epistemic", || {
        phoenix_memory::EpistemicService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    let claim = phoenix_memory::BeliefClaim {
        scope: Some(scope),
        proposition: body.proposition.clone(),
        subject: body.subject.clone(),
        confidence: body.confidence,
        evidence: Vec::new(),
        reason: body.reason.clone(),
        agent_id: None,
    };
    match service.claim(claim).await {
        Ok(belief) => (StatusCode::CREATED, Json(json!({"data": belief}))).into_response(),
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn retract_belief(
    ScopedAppState(state): ScopedAppState,
    Path(belief_id): Path<String>,
) -> Response {
    let service = match memory_plugin_service(&state, "phoenix.memory.epistemic", || {
        phoenix_memory::EpistemicService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service.retract(&belief_id, None).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "the belief was not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn experiences(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let service = match memory_plugin_service(&state, "phoenix.memory.epistemic", || {
        phoenix_memory::EpistemicService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service.experiences(&scope).await {
        Ok(experiences) => {
            let data: Vec<Value> = experiences
                .iter()
                .map(|experience| {
                    let mut value = serde_json::to_value(experience).unwrap_or(Value::Null);
                    if let Some(object) = value.as_object_mut() {
                        object.insert("usable".into(), json!(experience.is_usable()));
                    }
                    value
                })
                .collect();
            Json(json!({"data": data, "scope": scope})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn record_experience(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<RecordExperienceRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let service = match memory_plugin_service(&state, "phoenix.memory.epistemic", || {
        phoenix_memory::EpistemicService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    let request = phoenix_memory::ExperienceRecord {
        scope: Some(scope),
        situation: body.situation.clone(),
        action: body.action.clone(),
        outcome: body.outcome.clone(),
        evidence: None,
        success: body.success,
        min_evidence: body.min_evidence,
    };
    match service.record_experience(request).await {
        Ok(experience) => (StatusCode::CREATED, Json(json!({"data": experience}))).into_response(),
        Err(phoenix_core::PhoenixError::Invalid(message)) => {
            api_error(StatusCode::BAD_REQUEST, &message)
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn record_experience_outcome(
    ScopedAppState(state): ScopedAppState,
    Path(experience_id): Path<String>,
    Json(body): Json<ExperienceOutcomeRequest>,
) -> Response {
    let service = match memory_plugin_service(&state, "phoenix.memory.epistemic", || {
        phoenix_memory::EpistemicService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match service
        .record_experience_outcome(&experience_id, body.success, body.evidence.as_deref())
        .await
    {
        Ok(true) => {
            Json(json!({"recorded": experience_id, "success": body.success})).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "the experience was not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn simulate_consequence(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<ConsequenceRequest>,
) -> Response {
    if body.action.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "`action` must be a non-empty string",
        );
    }
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let simulator = match memory_plugin_service(&state, "phoenix.memory.consequence", || {
        phoenix_memory::ConsequenceSimulator::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match simulator.simulate(&scope, &body.action).await {
        Ok(consequences) => Json(json!({"data": consequences})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn failure_counts(ScopedAppState(state): ScopedAppState) -> Response {
    match state.memory.store().failure_counts().await {
        Ok(counts) => {
            let data: Vec<Value> = counts
                .iter()
                .map(|(kind, count)| json!({"kind": kind, "count": count}))
                .collect();
            Json(json!({"data": data})).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundClaimRequest {
    pub claim: String,
    #[serde(default)]
    pub evidence: Vec<GroundEvidence>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundEvidence {
    #[serde(default = "default_evidence_kind")]
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
    pub content: String,
}

fn default_evidence_kind() -> String {
    "tool_output".to_string()
}

async fn ground_claim(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<GroundClaimRequest>,
) -> Response {
    if body.claim.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "`claim` must be a non-empty string",
        );
    }
    let evidence: Vec<phoenix_memory::Evidence> = body
        .evidence
        .iter()
        .map(|item| phoenix_memory::Evidence {
            kind: item.kind.clone(),
            id: item.id.clone(),
            content: item.content.clone(),
        })
        .collect();
    let grounder = match memory_plugin_service(&state, "phoenix.memory.grounding", || {
        phoenix_memory::ClaimGrounder::new()
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    let grounding = grounder.ground(&body.claim, &evidence);
    Json(json!({
        "data": grounding,
        "summary": grounding.summary(),
    }))
    .into_response()
}

async fn repair(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<ConsolidateRequest>,
) -> Response {
    let scope = body
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let sentinel = match memory_plugin_service(&state, "phoenix.memory.repair", || {
        phoenix_memory::Sentinel::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match sentinel.repair(&scope).await {
        Ok(report) => Json(json!({"data": report, "summary": report.summary()})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn health(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let health = match memory_plugin_service(&state, "phoenix.memory.health", || {
        phoenix_memory::MemoryHealthService::new(state.memory.clone())
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    match health.report(&scope).await {
        Ok(report) => {
            let status = if report.healthy {
                StatusCode::OK
            } else {
                StatusCode::OK
            };
            (status, Json(json!({"data": report}))).into_response()
        }
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn decay(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<RecordQuery>,
) -> Response {
    let decay = match memory_plugin_service(&state, "phoenix.memory.decay", || {
        phoenix_memory::MemoryDecayService
    }) {
        Ok(service) => service,
        Err(response) => return response,
    };
    let scope = query
        .scope
        .clone()
        .unwrap_or_else(|| state.config.memory.scope_name());
    let rows = match state.memory.list_all(&scope, 500).await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let data: Vec<Value> = rows
        .into_iter()
        .map(|item| {
            let assessment = decay.assess(&item);
            json!({
                "id": item.id,
                "type": item.memory_type.as_str(),
                "salience": item.salience,
                "decayed_salience": assessment.salience,
                "importance": item.importance,
                "decayed_importance": assessment.importance,
                "decay_factor": assessment.factor,
                "access_count": item.access_count,
                "last_reinforced_at": item.last_reinforced_at,
                "affect": {"valence": item.affect.valence, "arousal": item.affect.arousal},
            })
        })
        .collect();
    Json(json!({"data": data, "scope": scope})).into_response()
}

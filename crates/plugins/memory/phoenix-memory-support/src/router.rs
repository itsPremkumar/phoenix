use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::service::{MemoryKind, MemoryService};
use crate::types::MemoryType;

/// The scope memory records are written to when a caller names none. The host
/// memory routes and [`MemoryService`] use the same default, so a plugin read
/// without `?scope=` sees the records the runtime actually stored.
const DEFAULT_MEMORY_SCOPE: &str = "workspace";

/// `?scope=` for the status and overview reads.
#[derive(Debug, Deserialize)]
struct ScopeQuery {
    #[serde(default)]
    scope: Option<String>,
}

/// One scope resolution for every `/v1` handler: a missing, blank or
/// whitespace-only scope means the runtime default, never a second key that
/// the runtime would not read.
fn normalize_scope(scope: Option<&str>) -> &str {
    scope
        .map(str::trim)
        .filter(|scope| !scope.is_empty())
        .unwrap_or(DEFAULT_MEMORY_SCOPE)
}

fn scope_of(query: &ScopeQuery) -> String {
    normalize_scope(query.scope.as_deref()).to_string()
}

/// One wire shape for per-type counts: `[{tier, count}]` with the same
/// snake_case tier names the host routes and `frontend/src/lib/memory.ts` read.
fn tier_counts(counts: Vec<(MemoryType, usize)>) -> Vec<Value> {
    counts
        .into_iter()
        .map(|(memory_type, count)| json!({ "tier": memory_type.as_str(), "count": count }))
        .collect()
}

#[derive(Clone)]
pub struct MemoryApiState {
    pub service: MemoryService,
}

#[derive(Debug, Deserialize)]
pub struct RecallRequest {
    pub query: String,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub strategy: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub include_uncertain: bool,
}

#[derive(Debug, Deserialize)]
pub struct RememberRequest {
    pub content: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub pillar: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct ForgetRequest {
    #[serde(default)]
    pub record_id: String,
}

pub fn create_router(service: MemoryService) -> Router {
    let state = Arc::new(MemoryApiState { service });

    Router::new()
        .route("/health", get(health_check))
        .route("/status", get(status_handler))
        .route("/recall", post(recall_handler))
        .route("/remember", post(remember_handler))
        .route("/forget", post(forget_handler))
        .route("/inspect/{id}", get(inspect_handler))
        .route("/consolidate", post(consolidate_handler))
        .route("/overview", get(overview_handler))
        .with_state(state)
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.memory.core",
        "tier": "sovereign_memory"
    }))
}

async fn status_handler(
    State(state): State<Arc<MemoryApiState>>,
    Query(query): Query<ScopeQuery>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let scope = scope_of(&query);
    let counts = state
        .service
        .overview(&scope)
        .await
        .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
    Ok(Json(json!({
        "plugin_id": "phoenix.memory.core",
        "scope": scope,
        "tiers": tier_counts(counts),
    })))
}

async fn recall_handler(
    State(state): State<Arc<MemoryApiState>>,
    Json(payload): Json<RecallRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    use crate::strategies::{MemoryServiceRecaller, MemoryStrategy, RecallQuery, StrategyRecaller};

    let limit = payload.limit.unwrap_or(10);
    let scope = normalize_scope(payload.scope.as_deref());

    let mut strat_query = RecallQuery::new(&state.service.owner_id(), &payload.query);
    strat_query.workspace = scope.to_string();
    strat_query.limit = limit;
    strat_query.include_uncertain = payload.include_uncertain;
    if let Some(strategy_name) = payload.strategy.as_deref() {
        if let Some(strategy) = MemoryStrategy::parse(strategy_name) {
            strat_query = strategy.preset(&strat_query);
        }
    }
    if payload.category.is_some() {
        strat_query.category = payload.category.clone();
    }
    if payload.about.is_some() {
        strat_query.about = payload.about.clone();
    }
    let recaller = MemoryServiceRecaller::new(state.service.clone());
    // A failed substrate recall must not look like an empty result set.
    let hits = recaller
        .recall(&strat_query)
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?;

    match state
        .service
        .search(&payload.query, Some(scope), limit)
        .await
    {
        Ok(items) => Ok(Json(json!({
            "query": payload.query,
            "count": items.len(),
            "items": items,
            "hits": hits,
        }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn remember_handler(
    State(state): State<Arc<MemoryApiState>>,
    Json(payload): Json<RememberRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let kind_str = payload
        .category
        .as_deref()
        .or(payload.kind.as_deref())
        .unwrap_or("semantic");
    let scope = normalize_scope(payload.scope.as_deref());
    let mem_type = payload
        .kind
        .as_deref()
        .and_then(MemoryType::parse)
        .or_else(|| crate::strategies::parse_category(kind_str))
        .unwrap_or_else(|| MemoryKind::parse(kind_str).memory_type());

    if state.service.substrate().is_some() {
        let pillar = payload
            .pillar
            .as_deref()
            .unwrap_or("experiential")
            .to_string();
        let category = crate::strategies::category_of(mem_type).to_string();
        let confidence = payload
            .confidence
            .unwrap_or(if pillar == "authoritative" { 0.9 } else { 0.7 })
            .clamp(0.0, 1.0);
        let trust = if pillar == "authoritative" { 0.9 } else { 0.5 };
        let req = crate::storage_backend::memory_substrate::RememberRequest {
            workspace: Some(scope.to_string()),
            content: payload.content.clone(),
            memory_type: Some(mem_type.as_str().to_string()),
            pillar,
            category,
            about: payload.about.clone(),
            source_kind: payload.source_kind.clone().or_else(|| Some("api".into())),
            confidence,
            trust,
            ..Default::default()
        };
        let outcome = state
            .service
            .reconcile_or_remember_substrate_record(req)
            .await
            .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
        let record_id = outcome
            .new_record_id
            .clone()
            .or(outcome.existing_record_id.clone())
            .unwrap_or_default();
        let stored = state.service.get(&record_id).await.ok().flatten();
        return Ok(Json(json!({
            "status": "stored",
            "record_id": record_id,
            "reconcile": outcome,
            "item": stored,
        })));
    }

    match state
        .service
        .remember(mem_type, scope, payload.content)
        .await
    {
        Ok(stored) => Ok(Json(json!({ "status": "stored", "item": stored }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn forget_handler(
    State(state): State<Arc<MemoryApiState>>,
    Json(payload): Json<ForgetRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let record_id = payload.record_id.trim();
    if record_id.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "record_id is required".into()));
    }
    match state
        .service
        .forget_substrate_or_invalidate(record_id)
        .await
    {
        Ok(forgotten) => Ok(Json(json!({
            "record_id": record_id,
            "forgotten": forgotten,
        }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn inspect_handler(
    State(state): State<Arc<MemoryApiState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    use phoenix_plugin_sdk::PhoenixTool;
    let tool = crate::memory_tools::MemoryInspectTool::new(state.service.clone());
    let output = tool.execute(&json!({ "record_id": id })).await;
    if output.is_error {
        return Err((StatusCode::NOT_FOUND, output.content));
    }
    Ok(Json(
        output
            .structured
            .unwrap_or_else(|| json!({ "summary": output.content })),
    ))
}

async fn consolidate_handler(
    State(state): State<Arc<MemoryApiState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let lifecycle_pass = if state.service.substrate().is_some() {
        crate::lifecycle_jobs::runner::run_owner_pass(
            state.service.repository(),
            &state.service.owner_id(),
            DEFAULT_MEMORY_SCOPE,
        )
        .await
        .ok()
    } else {
        None
    };
    match state.service.consolidate().await {
        Ok(count) => Ok(Json(json!({
            "status": "consolidated",
            "records_processed": count,
            "lifecycle_pass": lifecycle_pass,
            "timestamp": chrono::Utc::now().to_rfc3339()
        }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn overview_handler(
    State(state): State<Arc<MemoryApiState>>,
    Query(query): Query<ScopeQuery>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let scope = scope_of(&query);
    let counts = state
        .service
        .overview(&scope)
        .await
        .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
    Ok(Json(json!({
        "scope": scope,
        "tiers": tier_counts(counts),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use phoenix_core::{PhoenixError, Result};
    use phoenix_storage_surrealdb::memory_substrate::{
        RecallHit as SubstrateHit, RecallQuery as SubstrateQuery,
    };
    use phoenix_storage_surrealdb::{
        MemoryRecordFilter, MemoryRecordPatch, MemoryRepository, MemoryRow,
    };
    use std::sync::Mutex;

    /// A repository double for the router's own control flow: it records the
    /// scopes it was asked for and can fail the substrate recall on demand.
    #[derive(Clone, Default)]
    struct FakeMemoryRepository {
        overview: Vec<(String, usize)>,
        overview_error: Option<String>,
        search_rows: Vec<MemoryRow>,
        substrate_hits: Option<Vec<SubstrateHit>>,
        substrate_error: Option<String>,
        overview_scopes: Arc<Mutex<Vec<String>>>,
        search_scopes: Arc<Mutex<Vec<Option<String>>>>,
        records: Arc<Mutex<Vec<MemoryRow>>>,
    }

    fn poisoned(what: &str) -> PhoenixError {
        PhoenixError::Internal(format!("{what} log lock poisoned"))
    }

    impl FakeMemoryRepository {
        /// The rows a scoped read would see: what the test staged plus what was
        /// written through the router, filtered by the requested scope exactly
        /// like the real repository's scoped queries.
        fn rows_in_scope(&self, scope: Option<&str>) -> Result<Vec<MemoryRow>> {
            let mut rows = self.search_rows.clone();
            rows.extend(
                self.records
                    .lock()
                    .map_err(|_| poisoned("record"))?
                    .iter()
                    .cloned(),
            );
            Ok(rows
                .into_iter()
                .filter(|row| scope.is_none_or(|scope| row.scope == scope))
                .collect())
        }
    }

    #[async_trait]
    impl MemoryRepository for FakeMemoryRepository {
        fn scoped_to(&self, _owner_id: &str) -> Arc<dyn MemoryRepository> {
            Arc::new(self.clone())
        }

        async fn insert_memory_record(&self, row: &MemoryRow, _index_body: &str) -> Result<()> {
            self.records
                .lock()
                .map_err(|_| poisoned("record"))?
                .push(row.clone());
            Ok(())
        }

        async fn list_memory_records(
            &self,
            _filter: &MemoryRecordFilter,
            _limit: usize,
        ) -> Result<Vec<MemoryRow>> {
            Ok(Vec::new())
        }

        async fn update_memory_record(
            &self,
            _id: &str,
            _patch: &MemoryRecordPatch,
        ) -> Result<bool> {
            Ok(false)
        }

        async fn delete_memory_record(&self, _id: &str) -> Result<bool> {
            Ok(false)
        }

        async fn get_memory(&self, _id: &str) -> Result<Option<MemoryRow>> {
            Ok(None)
        }

        async fn count_memory_records_by_kind(&self, scope: &str) -> Result<Vec<(String, usize)>> {
            self.overview_scopes
                .lock()
                .map_err(|_| poisoned("overview scope"))?
                .push(scope.to_string());
            match &self.overview_error {
                Some(error) => Err(PhoenixError::Unavailable(error.clone())),
                None => Ok(self.overview.clone()),
            }
        }

        async fn search_memory_terms(
            &self,
            _terms: &[String],
            scope: Option<&str>,
            _limit: usize,
        ) -> Result<Vec<MemoryRow>> {
            self.search_scopes
                .lock()
                .map_err(|_| poisoned("search scope"))?
                .push(scope.map(str::to_string));
            self.rows_in_scope(scope)
        }

        async fn search_memory(
            &self,
            _query: &str,
            scope: Option<&str>,
            _limit: usize,
        ) -> Result<Vec<MemoryRow>> {
            self.search_scopes
                .lock()
                .map_err(|_| poisoned("search scope"))?
                .push(scope.map(str::to_string));
            self.rows_in_scope(scope)
        }

        async fn recall_substrate_records(
            &self,
            _query: &SubstrateQuery,
        ) -> Result<Option<Vec<SubstrateHit>>> {
            match &self.substrate_error {
                Some(error) => Err(PhoenixError::Unavailable(error.clone())),
                None => Ok(self.substrate_hits.clone()),
            }
        }
    }

    fn state_with(repository: FakeMemoryRepository) -> Arc<MemoryApiState> {
        Arc::new(MemoryApiState {
            service: MemoryService::new(Arc::new(repository)),
        })
    }

    fn recall_request(query: &str) -> RecallRequest {
        RecallRequest {
            query: query.to_string(),
            limit: Some(10),
            scope: Some("workspace".to_string()),
            strategy: None,
            category: None,
            about: None,
            include_uncertain: false,
        }
    }

    fn deployment_row() -> MemoryRow {
        MemoryRow::new(
            "mem-1",
            "semantic",
            "workspace",
            "the deployment pipeline runs cargo build",
        )
    }

    #[tokio::test]
    async fn recall_count_is_the_number_of_returned_items() {
        let repository = FakeMemoryRepository {
            search_rows: vec![deployment_row()],
            substrate_hits: Some(vec![
                SubstrateHit {
                    record_id: "sub-1".into(),
                    score: 0.9,
                    ..SubstrateHit::default()
                },
                SubstrateHit {
                    record_id: "sub-2".into(),
                    score: 0.8,
                    ..SubstrateHit::default()
                },
                SubstrateHit {
                    record_id: "sub-3".into(),
                    score: 0.7,
                    ..SubstrateHit::default()
                },
            ]),
            ..FakeMemoryRepository::default()
        };

        let Json(body) = recall_handler(
            State(state_with(repository)),
            Json(recall_request("deployment pipeline")),
        )
        .await
        .expect("recall should succeed");

        assert_eq!(body["count"], 1);
        assert_eq!(body["items"].as_array().map(Vec::len), Some(1));
        assert_eq!(body["hits"].as_array().map(Vec::len), Some(3));
    }

    #[tokio::test]
    async fn recall_reports_a_substrate_failure_instead_of_an_empty_hit_list() {
        let repository = FakeMemoryRepository {
            search_rows: vec![deployment_row()],
            substrate_error: Some("the substrate recall is down".into()),
            ..FakeMemoryRepository::default()
        };

        let error = recall_handler(
            State(state_with(repository)),
            Json(recall_request("deployment pipeline")),
        )
        .await
        .expect_err("a failed substrate recall must not answer 200");

        assert_eq!(error.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(error.1.contains("the substrate recall is down"));
    }

    #[tokio::test]
    async fn status_and_overview_read_the_callers_scope_with_one_tier_shape() {
        let repository = FakeMemoryRepository {
            overview: vec![("episodic".into(), 4), ("semantic".into(), 2)],
            ..FakeMemoryRepository::default()
        };
        let scopes = repository.overview_scopes.clone();
        let state = state_with(repository);

        let Json(status) = status_handler(
            State(state.clone()),
            Query(ScopeQuery {
                scope: Some("team-a".into()),
            }),
        )
        .await
        .expect("status should read the overview");
        let Json(overview) = overview_handler(
            State(state.clone()),
            Query(ScopeQuery {
                scope: Some("team-a".into()),
            }),
        )
        .await
        .expect("overview should read the overview");
        let Json(default_overview) =
            overview_handler(State(state), Query(ScopeQuery { scope: None }))
                .await
                .expect("overview should read the default scope");

        assert_eq!(status["scope"], "team-a");
        assert_eq!(overview["scope"], "team-a");
        assert_eq!(
            status["tiers"],
            json!([
                { "tier": "episodic", "count": 4 },
                { "tier": "semantic", "count": 2 },
            ])
        );
        assert_eq!(overview["tiers"], status["tiers"]);
        assert_eq!(default_overview["scope"], DEFAULT_MEMORY_SCOPE);
        assert_eq!(
            *scopes.lock().expect("scope log lock"),
            vec!["team-a", "team-a", DEFAULT_MEMORY_SCOPE]
        );
    }

    #[tokio::test]
    async fn status_reports_a_failed_overview_read_instead_of_an_empty_breakdown() {
        let repository = FakeMemoryRepository {
            overview_error: Some("the memory store is down".into()),
            ..FakeMemoryRepository::default()
        };

        let error = status_handler(
            State(state_with(repository)),
            Query(ScopeQuery { scope: None }),
        )
        .await
        .expect_err("a failed overview read must not answer 200");

        assert_eq!(error.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(error.1.contains("the memory store is down"));
    }

    fn remember_request(content: &str) -> RememberRequest {
        RememberRequest {
            content: content.to_string(),
            kind: None,
            scope: None,
            category: None,
            pillar: None,
            about: None,
            source_kind: None,
            confidence: None,
        }
    }

    fn recall_without_scope(query: &str) -> RecallRequest {
        RecallRequest {
            query: query.to_string(),
            limit: Some(10),
            scope: None,
            strategy: None,
            category: None,
            about: None,
            include_uncertain: false,
        }
    }

    fn recalled_contents(body: &Value) -> Vec<String> {
        body["items"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|hit| hit["item"]["content"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// MEMM-5: the `/v1` handlers defaulted a missing scope to `default` while
    /// the runtime stores under `workspace`, so a plugin write and a plugin
    /// read each saw a scope the runtime never used. A no-scope remember must
    /// round-trip through a no-scope recall in the one runtime scope.
    #[tokio::test]
    async fn a_no_scope_remember_round_trips_through_a_no_scope_recall() {
        let state = state_with(FakeMemoryRepository::default());

        let Json(stored) = remember_handler(
            State(state.clone()),
            Json(remember_request("the deployment pipeline runs cargo build")),
        )
        .await
        .expect("a no-scope remember should succeed");
        assert_eq!(
            stored["item"]["scope"], DEFAULT_MEMORY_SCOPE,
            "a no-scope write must land in the scope the runtime reads"
        );

        let Json(recalled) = recall_handler(
            State(state.clone()),
            Json(recall_without_scope("deployment pipeline")),
        )
        .await
        .expect("a no-scope recall should succeed");
        assert!(
            recalled_contents(&recalled)
                .iter()
                .any(|content| content == "the deployment pipeline runs cargo build"),
            "the no-scope recall must return the no-scope remember: {recalled}"
        );

        // The reverse direction: what the runtime writes under its own default
        // is visible to the plugin's no-scope recall.
        state
            .service
            .remember(
                MemoryType::Semantic,
                DEFAULT_MEMORY_SCOPE,
                "the runtime stores this fact",
            )
            .await
            .expect("the runtime write should succeed");
        let Json(recalled) = recall_handler(
            State(state),
            Json(recall_without_scope("runtime stores fact")),
        )
        .await
        .expect("a no-scope recall should succeed");
        assert!(
            recalled_contents(&recalled)
                .iter()
                .any(|content| content == "the runtime stores this fact"),
            "a record the runtime wrote under its default must be recalled without a scope: {recalled}"
        );
    }
}

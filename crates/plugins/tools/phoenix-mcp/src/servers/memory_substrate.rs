use std::sync::Arc;

use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, ErrorCode, ErrorData, Implementation, InitializeResult,
        ServerCapabilities, ServerConfig,
    },
    schemars::JsonSchema,
    tool, tool_handler, tool_router, RoleServer, ServerHandler,
};
use serde::{Deserialize, Serialize};

use phoenix_storage_surrealdb as storage_backend;
use storage_backend::memory_substrate::{MemorySubstrate, RecallQuery, RememberRequest};

fn invalid(message: impl std::fmt::Display) -> ErrorData {
    ErrorData::new(ErrorCode::INVALID_PARAMS, message.to_string(), None)
}

fn failed(error: impl std::fmt::Display) -> ErrorData {
    ErrorData::new(ErrorCode::INTERNAL_ERROR, error.to_string(), None)
}

fn text(value: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(value.into())])
}

fn json(value: &impl Serialize) -> Result<CallToolResult, ErrorData> {
    Ok(text(serde_json::to_string_pretty(value).map_err(failed)?))
}

fn required<'a>(value: &'a str, field: &str) -> Result<&'a str, ErrorData> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err(invalid(format!("{field} must not be empty")))
    } else {
        Ok(trimmed)
    }
}

fn owner() -> String {
    std::env::var("PHOENIX_MEMORY_OWNER")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "mcp".to_string())
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RememberParams {
    pub content: String,
    #[serde(default = "default_pillar")]
    pub pillar: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub memory_type: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
}

fn default_pillar() -> String {
    "experiential".to_string()
}
fn default_category() -> String {
    "knowledge".to_string()
}
fn default_confidence() -> f64 {
    0.6
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RecallParams {
    pub query: String,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_limit() -> usize {
    10
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ContextParams {
    #[serde(default = "default_limit")]
    pub limit: usize,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReflectParams {
    pub topic: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RecordParams {
    pub record_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct UploadParams {
    pub title: String,
    pub content: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RecallAtParams {
    pub scope: Option<String>,
    pub at_rfc3339: String,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct HandoffContextParams {
    pub handoff_record_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CompanyProjectSearchParams {
    pub target: String,
    pub query: String,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct TracePathParams {
    pub from_record_id: String,
    pub to_record_id: Option<String>,
    pub max_depth: Option<u8>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct KgGlobalSearchParams {
    pub query: String,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct KgResolveEntityParams {
    pub name: String,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProjectLockParams {
    pub project_key: String,
    pub resource: String,
    pub holder_bot: String,
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorkingMemoryPutParams {
    pub scope: Option<String>,
    pub agent_id: String,
    pub key: String,
    pub content: String,
    pub step: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorkingMemoryListParams {
    pub scope: Option<String>,
    pub agent_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorkingMemoryPromoteParams {
    pub scope: Option<String>,
    pub agent_id: String,
    pub key: String,
    pub confidence: Option<f32>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct BucketPutParams {
    pub key: String,
    pub content: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct BucketGetParams {
    pub key: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct KgPprReasonParams {
    pub seed_record_ids: Vec<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct KgUpsertEntityParams {
    pub scope: Option<String>,
    pub canonical_name: String,
    pub entity_type: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

struct State {
    substrate: tokio::sync::OnceCell<MemorySubstrate>,
    working_memory: tokio::sync::OnceCell<storage_backend::working_memory::WorkingMemoryStore>,
    owner: String,
}

/// Resolve the substrate's database configuration: environment overrides
/// (`PHOENIX_SURREAL_ENDPOINT/PATH/NAMESPACE/DATABASE/USERNAME/PASSWORD`) win
/// over the defaults, credential references are expanded, and the engine
/// validates the result. There is no embedded fallback.
fn substrate_config_from(
    mut settings: storage_backend::config::DatabaseSettings,
) -> Result<storage_backend::SurrealConfig, String> {
    settings.apply_env_overrides()?;
    settings.resolve_credentials()?;
    storage_backend::SurrealConfig::from_settings(&settings)
}

impl State {
    async fn substrate(&self) -> Result<&MemorySubstrate, ErrorData> {
        self.substrate
            .get_or_try_init(|| async {
                // There is no embedded engine: use the configured SurrealDB
                // service and fail closed when none is configured.
                let config = substrate_config_from(
                    storage_backend::config::DatabaseSettings::default(),
                )
                .map_err(failed)?;
                let engine = storage_backend::engine::SurrealEngine::open(&config)
                    .await
                    .map_err(failed)?;
                let substrate = MemorySubstrate::new(engine);
                substrate.apply_schema().await.map_err(failed)?;
                Ok::<_, ErrorData>(substrate)
            })
            .await
    }

    async fn working_memory(
        &self,
    ) -> Result<&storage_backend::working_memory::WorkingMemoryStore, ErrorData> {
        self.working_memory
            .get_or_try_init(|| async {
                storage_backend::working_memory::WorkingMemoryStore::open()
                    .await
                    .map_err(failed)
            })
            .await
    }
}

#[derive(Clone)]
pub struct SubstrateMemoryServer {
    tool_router: ToolRouter<Self>,
    state: Arc<State>,
}

impl Default for SubstrateMemoryServer {
    fn default() -> Self {
        Self::new()
    }
}

#[tool_router(router = tool_router)]
impl SubstrateMemoryServer {
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
            state: Arc::new(State {
                substrate: tokio::sync::OnceCell::new(),
                working_memory: tokio::sync::OnceCell::new(),
                owner: owner(),
            }),
        }
    }

    #[tool(
        name = "memory_remember",
        description = "Remember one fact, experience or instruction in Phoenix's canonical memory substrate"
    )]
    pub async fn memory_remember(
        &self,
        params: Parameters<RememberParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let content = required(&params.content, "content")?;
        let request = RememberRequest {
            owner: self.state.owner.clone(),
            content: content.to_string(),
            memory_type: params.memory_type,
            pillar: params.pillar,
            category: params.category,
            about: params.about,
            confidence: params.confidence,
            ..RememberRequest::default()
        };
        let substrate = self.state.substrate().await?;
        let id = substrate.remember(&request).await.map_err(failed)?;
        json(&serde_json::json!({ "record_id": id, "stored": true }))
    }

    #[tool(
        name = "memory_recall",
        description = "Hybrid recall over Phoenix memory: BM25 text, HNSW vectors, graph associations and reinforcement"
    )]
    pub async fn memory_recall(
        &self,
        params: Parameters<RecallParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let query_text = required(&params.query, "query")?;
        let limit = params.limit.clamp(1, 50);
        let mut query = RecallQuery::new(&self.state.owner, query_text, Vec::new());
        query.limit = limit;
        let substrate = self.state.substrate().await?;
        let hits = substrate.recall_hybrid(&query).await.map_err(failed)?;
        let session = uuid::Uuid::new_v4().to_string();
        for (rank, hit) in hits.iter().enumerate() {
            substrate
                .trace_recall(
                    &self.state.owner,
                    &hit.record_id,
                    Some(session.as_str()),
                    query_text,
                    rank,
                )
                .await
                .map_err(failed)?;
        }
        json(&hits)
    }

    #[tool(
        name = "memory_context",
        description = "Read the active working-context records for the current task"
    )]
    pub async fn memory_context(
        &self,
        params: Parameters<ContextParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let substrate = self.state.substrate().await?;
        let records = substrate
            .list_records(phoenix_storage_surrealdb::memory_substrate::RecordQuery {
                owner: &self.state.owner,
                workspace: "",
                project: "",
                pillar: None,
                category: Some("context"),
                state: Some("active"),
                about: None,
                limit: params.limit.clamp(1, 50),
            })
            .await
            .map_err(failed)?;
        json(&records)
    }

    #[tool(
        name = "memory_reflect",
        description = "Synthesize a low-trust reflection from recent recalled memories and store it"
    )]
    pub async fn memory_reflect(
        &self,
        params: Parameters<ReflectParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let topic = required(&params.topic, "topic")?;
        let substrate = self.state.substrate().await?;
        let mut query = RecallQuery::new(&self.state.owner, topic, Vec::new());
        query.limit = 5;
        let hits = substrate.recall_hybrid(&query).await.map_err(failed)?;
        let digest = hits
            .iter()
            .map(|hit| hit.text.as_str())
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        let content = if digest.is_empty() {
            format!("reflection on `{topic}`: no traced experience yet")
        } else {
            format!("reflection on `{topic}`: {digest}")
        };
        let request = RememberRequest {
            owner: self.state.owner.clone(),
            content,
            pillar: "reflection".to_string(),
            category: "knowledge".to_string(),
            about: Some(topic.to_string()),
            confidence: 0.5,
            trust: 0.3,
            source_kind: Some("reflect".to_string()),
            ..RememberRequest::default()
        };
        let id = substrate.remember(&request).await.map_err(failed)?;
        json(&serde_json::json!({
            "record_id": id,
            "cited_records": hits.len(),
            "trust": 0.3
        }))
    }

    #[tool(
        name = "memory_forget",
        description = "Soft-forget one memory record; the row is never deleted so its provenance survives"
    )]
    pub async fn memory_forget(
        &self,
        params: Parameters<RecordParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let id = required(&params.record_id, "record_id")?;
        let substrate = self.state.substrate().await?;
        let forgotten = substrate
            .forget(&self.state.owner, id)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "record_id": id, "forgotten": forgotten }))
    }

    #[tool(
        name = "memory_upload",
        description = "Ingest an authoritative document into Phoenix memory with its title as provenance"
    )]
    pub async fn memory_upload(
        &self,
        params: Parameters<UploadParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let title = required(&params.title, "title")?;
        let content = required(&params.content, "content")?;
        let request = RememberRequest {
            owner: self.state.owner.clone(),
            content: content.to_string(),
            pillar: "authoritative".to_string(),
            category: "knowledge".to_string(),
            source_kind: Some("document".to_string()),
            source_ref: Some(title.to_string()),
            confidence: 0.9,
            trust: 0.8,
            ..RememberRequest::default()
        };
        let substrate = self.state.substrate().await?;
        let id = substrate.remember(&request).await.map_err(failed)?;
        json(&serde_json::json!({ "record_id": id, "pillar": "authoritative" }))
    }

    #[tool(
        name = "memory_inspect",
        description = "Inspect one memory record's provenance, recent recall traces and graph associations"
    )]
    pub async fn memory_inspect(
        &self,
        params: Parameters<RecordParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let id = required(&params.record_id, "record_id")?;
        let substrate = self.state.substrate().await?;
        let record = substrate
            .get_record(&self.state.owner, id)
            .await
            .map_err(failed)?;
        let Some(record) = record else {
            return Err(invalid(format!("memory `{id}` was not found")));
        };
        let traces = substrate
            .recent_traces(&self.state.owner, id, 20)
            .await
            .map_err(failed)?;
        let links = substrate
            .links_from(&self.state.owner, id, None)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({
            "record": record,
            "recent_traces": traces,
            "associations": links,
        }))
    }

    #[tool(
        name = "memory_recall_at",
        description = "Point-in-time memory recall using SurrealKV VERSION $at (inspect what was believed at an RFC3339 timestamp)"
    )]
    pub async fn memory_recall_at(
        &self,
        params: Parameters<RecallAtParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let at = required(&params.at_rfc3339, "at_rfc3339")?;
        let scope = params.scope.as_deref().unwrap_or("global");
        let limit = params.limit.unwrap_or(10);
        let substrate = self.state.substrate().await?;
        let hits = substrate
            .recall_at(&self.state.owner, scope, at, limit)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "hits": hits }))
    }

    #[tool(
        name = "handoff_context",
        description = "Fetch grounded MemorySubstrate context and 1-hop linked_to neighbors for a project_handoff"
    )]
    pub async fn handoff_context(
        &self,
        params: Parameters<HandoffContextParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let handoff_id = required(&params.handoff_record_id, "handoff_record_id")?;
        let substrate = self.state.substrate().await?;
        let store = storage_backend::company_project_recall::CompanyProjectGraphStore::new(
            substrate.engine().clone(),
        );
        let context = store
            .recall_handoff_context(&self.state.owner, handoff_id)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "context": context }))
    }

    #[tool(
        name = "company_project_search",
        description = "Hybrid BM25 + DISKANN search::rrf across Company OS documents or Project decisions"
    )]
    pub async fn company_project_search(
        &self,
        params: Parameters<CompanyProjectSearchParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let query = required(&params.query, "query")?;
        let limit = params.limit.unwrap_or(10);
        let substrate = self.state.substrate().await?;
        let store = storage_backend::company_project_recall::CompanyProjectGraphStore::new(
            substrate.engine().clone(),
        );
        let hits = match params.target.as_str() {
            "company" => store
                .search_company_docs_hybrid(&self.state.owner, query, None, limit)
                .await
                .map_err(failed)?,
            "project" => store
                .search_project_decisions_hybrid(&self.state.owner, query, None, limit)
                .await
                .map_err(failed)?,
            other => {
                return Err(invalid(format!(
                    "target must be 'company' or 'project', got `{other}`"
                )))
            }
        };
        json(&serde_json::json!({ "hits": hits }))
    }

    #[tool(
        name = "memory_trace_path",
        description = "Trace multi-hop linked_to context ({1..N}) or find the shortest path ({..+shortest}) between two memory_item records"
    )]
    pub async fn memory_trace_path(
        &self,
        params: Parameters<TracePathParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let from_id = required(&params.from_record_id, "from_record_id")?;
        let substrate = self.state.substrate().await?;
        if let Some(to_id) = params
            .to_record_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            let path = substrate
                .shortest_memory_path(&self.state.owner, from_id, to_id)
                .await
                .map_err(failed)?;
            return json(&serde_json::json!({ "shortest_path": path }));
        }
        let depth = params.max_depth.unwrap_or(3);
        let context = substrate
            .recall_deep_context(&self.state.owner, from_id, depth)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "deep_context": context }))
    }

    #[tool(
        name = "kg_global_search",
        description = "Global thematic search over hierarchical Leiden graph_community summaries using BM25 + DISKANN search::rrf"
    )]
    pub async fn kg_global_search(
        &self,
        params: Parameters<KgGlobalSearchParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let query = required(&params.query, "query")?;
        let limit = params.limit.unwrap_or(8);
        let substrate = self.state.substrate().await?;
        let store = storage_backend::company_project_recall::CompanyProjectGraphStore::new(
            substrate.engine().clone(),
        );
        let hits = store
            .search_graph_communities_global(&self.state.owner, query, None, limit)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "communities": hits }))
    }

    #[tool(
        name = "kg_resolve_entity",
        description = "Resolve an entity name or alias against canonical graph_entity records"
    )]
    pub async fn kg_resolve_entity(
        &self,
        params: Parameters<KgResolveEntityParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let name = required(&params.name, "name")?;
        let limit = params.limit.unwrap_or(10);
        let substrate = self.state.substrate().await?;
        let store = storage_backend::company_project_recall::CompanyProjectGraphStore::new(
            substrate.engine().clone(),
        );
        let candidates = store
            .resolve_graph_entities(&self.state.owner, name, limit)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "candidates": candidates }))
    }

    #[tool(
        name = "project_lock_acquire",
        description = "Atomically acquire a project_lock for a resource; raises project_conflict on contention"
    )]
    pub async fn project_lock_acquire(
        &self,
        params: Parameters<ProjectLockParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let project_key = required(&params.project_key, "project_key")?;
        let resource = required(&params.resource, "resource")?;
        let holder_bot = required(&params.holder_bot, "holder_bot")?;
        let substrate = self.state.substrate().await?;
        let store = storage_backend::company_project_recall::CompanyProjectGraphStore::new(
            substrate.engine().clone(),
        );
        let acquired = store
            .acquire_project_lock_atomic(
                &self.state.owner,
                project_key,
                resource,
                holder_bot,
                params.detail.as_deref(),
            )
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "acquired": acquired }))
    }

    #[tool(
        name = "working_memory_put",
        description = "Store an ephemeral process-local scratchpad entry in hot working memory"
    )]
    pub async fn working_memory_put(
        &self,
        params: Parameters<WorkingMemoryPutParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let agent_id = required(&params.agent_id, "agent_id")?;
        let key = required(&params.key, "key")?;
        let scope = params.scope.as_deref().unwrap_or("global");
        let step = params.step.unwrap_or(0);
        let hot = self.state.working_memory().await?;
        hot.put(
            &self.state.owner,
            scope,
            agent_id,
            key,
            &params.content,
            step,
        )
        .await
        .map_err(failed)?;
        json(
            &serde_json::json!({ "stored": true, "scope": scope, "agent_id": agent_id, "key": key, "step": step }),
        )
    }

    #[tool(
        name = "working_memory_list",
        description = "List ephemeral process-local hot working-memory entries for an agent"
    )]
    pub async fn working_memory_list(
        &self,
        params: Parameters<WorkingMemoryListParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let agent_id = required(&params.agent_id, "agent_id")?;
        let scope = params.scope.as_deref().unwrap_or("global");
        let hot = self.state.working_memory().await?;
        let entries = hot
            .list_for_agent(&self.state.owner, scope, agent_id)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "entries": entries }))
    }

    #[tool(
        name = "working_memory_promote",
        description = "Promote a SurrealMX hot working-memory entry into durable SurrealKV MemorySubstrate"
    )]
    pub async fn working_memory_promote(
        &self,
        params: Parameters<WorkingMemoryPromoteParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let agent_id = required(&params.agent_id, "agent_id")?;
        let key = required(&params.key, "key")?;
        let scope = params.scope.as_deref().unwrap_or("global");
        let confidence = params.confidence.unwrap_or(0.75);
        let hot = self.state.working_memory().await?;
        let substrate = self.state.substrate().await?;
        let memory_id = hot
            .promote_to_durable(
                substrate,
                &self.state.owner,
                scope,
                agent_id,
                key,
                confidence,
            )
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "promoted": memory_id.is_some(), "memory_id": memory_id }))
    }

    #[tool(
        name = "bucket_put_file",
        description = "Store file content in SurrealDB 4.0 DEFINE BUCKET (phoenix_local_files)"
    )]
    pub async fn bucket_put_file(
        &self,
        params: Parameters<BucketPutParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let key = required(&params.key, "key")?;
        let substrate = self.state.substrate().await?;
        let bucket =
            storage_backend::bucket_store::SurrealBucketStore::new(substrate.engine().clone());
        // Use the durable file backend, not "memory" — files must survive restarts.
        bucket
            .ensure_bucket(&storage_backend::bucket_store::durable_backend())
            .await
            .map_err(failed)?;
        let pointer = bucket
            .put_bytes(key, params.content.as_bytes())
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "pointer": pointer }))
    }

    #[tool(
        name = "bucket_get_file",
        description = "Read file content from SurrealDB 4.0 DEFINE BUCKET (phoenix_local_files)"
    )]
    pub async fn bucket_get_file(
        &self,
        params: Parameters<BucketGetParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let key = required(&params.key, "key")?;
        let substrate = self.state.substrate().await?;
        let bucket =
            storage_backend::bucket_store::SurrealBucketStore::new(substrate.engine().clone());
        let bytes = bucket.get_bytes(key).await.map_err(failed)?;
        let content = bytes.map(|b| String::from_utf8_lossy(&b).into_owned());
        json(&serde_json::json!({ "found": content.is_some(), "content": content }))
    }

    #[tool(
        name = "kg_ppr_reason",
        description = "Run HippoRAG Personalized PageRank (PPR) over SurrealDB associative edges from seed memory_item ids"
    )]
    pub async fn kg_ppr_reason(
        &self,
        params: Parameters<KgPprReasonParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        if params.seed_record_ids.is_empty() {
            return Err(invalid("seed_record_ids must not be empty"));
        }
        let limit = params.limit.unwrap_or(8);
        let substrate = self.state.substrate().await?;
        let store = storage_backend::company_project_recall::CompanyProjectGraphStore::new(
            substrate.engine().clone(),
        );
        let ranked = store
            .ppr_reason(&self.state.owner, &params.seed_record_ids, limit)
            .await
            .map_err(failed)?;
        let hits: Vec<serde_json::Value> = ranked
            .into_iter()
            .map(|(record_id, ppr_score)| serde_json::json!({ "record_id": record_id, "ppr_score": ppr_score }))
            .collect();
        json(&serde_json::json!({ "hits": hits }))
    }

    #[tool(
        name = "kg_upsert_entity",
        description = "Insert or merge a graph_entity through the 3-stage ER gate (>=0.90 merge, 0.75..0.90 uncertain edge)"
    )]
    pub async fn kg_upsert_entity(
        &self,
        params: Parameters<KgUpsertEntityParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let params = params.0;
        let canonical_name = required(&params.canonical_name, "canonical_name")?;
        let entity_type = required(&params.entity_type, "entity_type")?;
        let scope = params.scope.as_deref().unwrap_or("global");
        let substrate = self.state.substrate().await?;
        let store = storage_backend::company_project_recall::CompanyProjectGraphStore::new(
            substrate.engine().clone(),
        );
        let (record_id, outcome) = store
            .upsert_resolved_graph_entity(
                &self.state.owner,
                scope,
                canonical_name,
                entity_type,
                &params.aliases,
                None,
            )
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "record_id": record_id, "outcome": outcome }))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for SubstrateMemoryServer {
    fn get_info(&self) -> ServerConfig {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "phoenix-memory-substrate",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "Phoenix canonical agent memory. Seven tools: remember, recall, \
                 context, reflect, forget, upload, inspect. Records are \
                 pillar-encoded and tri-temporal; conflicts are stored as \
                 uncertainty, never silently blended.",
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use storage_backend::config::DatabaseSettings;

    // The process environment is global; this test binary's env-mutating
    // tests share this lock.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    const PHOENIX_SURREAL_VARIABLES: [&str; 6] = [
        "PHOENIX_SURREAL_ENDPOINT",
        "PHOENIX_SURREAL_PATH",
        "PHOENIX_SURREAL_NAMESPACE",
        "PHOENIX_SURREAL_DATABASE",
        "PHOENIX_SURREAL_USERNAME",
        "PHOENIX_SURREAL_PASSWORD",
    ];

    /// The substrate must keep the configured namespace/database identity and
    /// credentials instead of silently using `phoenix`/`phoenix` with none.
    #[test]
    fn substrate_config_keeps_the_configured_identity_and_resolves_credentials() {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let saved: Vec<(&str, Option<std::ffi::OsString>)> = PHOENIX_SURREAL_VARIABLES
            .iter()
            .map(|name| (*name, std::env::var_os(name)))
            .collect();
        for name in PHOENIX_SURREAL_VARIABLES {
            std::env::remove_var(name);
        }
        const SECRET: &str = "PHOENIX_SURREAL_TEST_SUBSTRATE_SECRET";
        std::env::set_var(SECRET, "resolved-secret");

        let config = substrate_config_from(DatabaseSettings {
            endpoint: Some("ws://127.0.0.1:18000".to_string()),
            namespace: "agent_ns".to_string(),
            database: "agent_db".to_string(),
            username: Some("agent".to_string()),
            password: Some(format!("env:{SECRET}")),
            ..DatabaseSettings::default()
        })
        .expect("the configured identity and credentials resolve");

        assert_eq!(config.namespace, "agent_ns");
        assert_eq!(config.database, "agent_db");
        assert_eq!(config.username.as_deref(), Some("agent"));
        assert_eq!(config.password.as_deref(), Some("resolved-secret"));
        assert!(matches!(
            config.endpoint,
            storage_backend::SurrealEndpoint::Remote { .. }
        ));

        std::env::remove_var(SECRET);
        for (name, value) in saved {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}

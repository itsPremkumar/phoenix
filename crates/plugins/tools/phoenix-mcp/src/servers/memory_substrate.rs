//! `memory_substrate` — the Wave-5 MCP surface of Phoenix's canonical memory.
//!
//! The seven tools mirror the in-process `phoenix-memory` tools
//! (`memory_remember / recall / context / reflect / forget / upload / inspect`)
//! but are backed **directly** by
//! `storage_backend::memory_substrate::MemorySubstrate` — one canonical
//! `memory_item` table, pillar/category/tri-temporal stamps, HNSW + BM25 hybrid
//! recall, `recalled` trace edges and `linked_to` associations.
//!
//! The server is lazy: the embedded SurrealDB engine is opened on the first
//! tool call, not at construction, because the bundled-server factory is a plain
//! `fn() -> Self`. `PHOENIX_MEMORY_OWNER` selects the owner partition (default
//! `mcp`), so a single MCP client cannot read another principal's rows; the
//! owner is never a tool argument.
//!
//! Recall writes one `recalled` edge per hit: the metamemory trace layer is not
//! a separate log, it is part of the same graph that ranks and decays records.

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

/// The owner partition this server is bound to, from the environment.
fn owner() -> String {
    std::env::var("PHOENIX_MEMORY_OWNER")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "mcp".to_string())
}

// ---------------------------------------------------------------------------
// Tool arguments — every optional field is serde-defaulted (repo rule).
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RememberParams {
    /// The fact, experience or instruction to store.
    pub content: String,
    /// Trust stream: authoritative | experiential | elaboration | reflection | consolidation.
    #[serde(default = "default_pillar")]
    pub pillar: String,
    /// Canonical category: episodic | identity | knowledge | context | instructions | uncertainty | procedural | case | summary.
    #[serde(default = "default_category")]
    pub category: String,
    /// Optional fine-grained Phoenix memory taxonomy type.
    #[serde(default)]
    pub memory_type: Option<String>,
    /// Subject key used for reconciliation matching ("same subject, different content").
    #[serde(default)]
    pub about: Option<String>,
    /// Calibration confidence in [0, 1]; below the floor the record becomes uncertainty.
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
    /// The query text; the BM25 half is skipped when blank.
    pub query: String,
    /// Maximum hits (1..=50).
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_limit() -> usize {
    10
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ContextParams {
    /// Maximum working-context records to return.
    #[serde(default = "default_limit")]
    pub limit: usize,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReflectParams {
    /// The topic to synthesize a reflection about.
    pub topic: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RecordParams {
    /// Phoenix's own record id (the key of `memory_item:<id>`).
    pub record_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct UploadParams {
    /// Document title, kept as the record's `source_ref`.
    pub title: String,
    /// The document text (authoritative pillar).
    pub content: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RecallAtParams {
    /// Memory scope (defaults to `"global"`).
    pub scope: Option<String>,
    /// RFC3339 timestamp for SurrealKV `VERSION $at` time-travel recall.
    pub at_rfc3339: String,
    /// Maximum records to return (default 10).
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct HandoffContextParams {
    /// The `project_handoff` record id whose grounded GraphRAG context to fetch.
    pub handoff_record_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CompanyProjectSearchParams {
    /// Search target: `"company"` (Company OS docs) or `"project"` (Project decisions).
    pub target: String,
    /// Search query text (matched via BM25 + DISKANN `search::rrf`).
    pub query: String,
    /// Maximum hits to return (default 10).
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct TracePathParams {
    /// Starting `memory_item` record id.
    pub from_record_id: String,
    /// Optional target `memory_item` record id for shortest-path lookup.
    pub to_record_id: Option<String>,
    /// Max traversal depth (1..5, default 3) when `to_record_id` is omitted.
    pub max_depth: Option<u8>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct KgGlobalSearchParams {
    /// Broad thematic query across hierarchical Leiden `graph_community` summaries.
    pub query: String,
    /// Maximum community summaries to return (default 8).
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct KgResolveEntityParams {
    /// Entity name or alias to resolve against `graph_entity`.
    pub name: String,
    /// Maximum candidate entities to return (default 10).
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProjectLockParams {
    /// Project key / record id.
    pub project_key: String,
    /// Resource path or identifier to lock atomically.
    pub resource: String,
    /// Bot identifier requesting the lock.
    pub holder_bot: String,
    /// Optional reason/detail for the lock.
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorkingMemoryPutParams {
    /// Memory scope (defaults to `"global"`).
    pub scope: Option<String>,
    /// Agent identifier owning the scratchpad entry.
    pub agent_id: String,
    /// Scratchpad key.
    pub key: String,
    /// Scratchpad content.
    pub content: String,
    /// Execution step counter (defaults to `0`).
    pub step: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorkingMemoryListParams {
    /// Memory scope (defaults to `"global"`).
    pub scope: Option<String>,
    /// Agent identifier owning the scratchpad entries.
    pub agent_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorkingMemoryPromoteParams {
    /// Memory scope (defaults to `"global"`).
    pub scope: Option<String>,
    /// Agent identifier owning the scratchpad entry.
    pub agent_id: String,
    /// Scratchpad key to promote into durable `MemorySubstrate`.
    pub key: String,
    /// Confidence score (0.0..=1.0, defaults to `0.75`).
    pub confidence: Option<f32>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct BucketPutParams {
    /// File key inside `phoenix_local_files` bucket.
    pub key: String,
    /// UTF-8 file contents to store.
    pub content: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct BucketGetParams {
    /// File key inside `phoenix_local_files` bucket.
    pub key: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct KgPprReasonParams {
    /// Seed `memory_item` record ids to run HippoRAG Personalized PageRank from.
    pub seed_record_ids: Vec<String>,
    /// Maximum top-ranked associative nodes to return (1..=10, default 8).
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct KgUpsertEntityParams {
    /// Memory/project scope (defaults to `"global"`).
    pub scope: Option<String>,
    /// Canonical entity name (e.g. `"Phoenix API"`).
    pub canonical_name: String,
    /// Controlled ontology type (`person`, `bot`, `project`, `company`, `file`, `symbol`, `concept`, `decision`, `service`).
    pub entity_type: String,
    /// Known aliases for entity resolution.
    #[serde(default)]
    pub aliases: Vec<String>,
}

// ---------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------

struct State {
    substrate: tokio::sync::OnceCell<MemorySubstrate>,
    working_memory: tokio::sync::OnceCell<storage_backend::working_memory::WorkingMemoryStore>,
    owner: String,
}

impl State {
    /// Open the embedded engine and apply the substrate DDL exactly once.
    async fn substrate(&self) -> Result<&MemorySubstrate, ErrorData> {
        self.substrate
            .get_or_try_init(|| async {
                let engine = storage_backend::engine::SurrealEngine::open_in_memory()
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

/// The MCP server over Phoenix's canonical memory substrate, SurrealMX working memory, and buckets.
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
    /// Build a lazy server bound to `PHOENIX_MEMORY_OWNER` (default `mcp`).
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

    /// Store one assertion on the canonical record. Conflicts are never
    /// silently blended: use `memory_inspect` to see reconciliation edges.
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

    /// Hybrid recall (BM25 + HNSW + graph + reinforcement) in one query, with
    /// a `recalled` trace edge written for every returned hit.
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

    /// The active working set (`category = 'context'`), newest first.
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
            .list_records(
                &self.state.owner,
                "",
                "",
                None,
                Some("context"),
                Some("active"),
                None,
                params.limit.clamp(1, 50),
            )
            .await
            .map_err(failed)?;
        json(&records)
    }

    /// Synthesize a LOW-trust reflection from recalled records and persist it.
    /// Reflections cite experience; they never outrank it.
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

    /// Soft-forget: `state = 'forgotten'`, never a row delete (audit survives).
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

    /// Authoritative document ingestion (the `authoritative` trust pillar).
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

    /// Provenance inspection: the record, its recent `recalled` traces and its
    /// `linked_to` associations — memory about memory, in one view.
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

    /// Time-travel recall via SurrealKV `VERSION $at`.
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

    /// Single-query GraphRAG traversal for a `project_handoff`.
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
        let store =
            storage_backend::company_project_recall::CompanyProjectGraphStore::new(
                substrate.engine().clone(),
            );
        let context = store
            .recall_handoff_context(&self.state.owner, handoff_id)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "context": context }))
    }

    /// Hybrid BM25 + DISKANN `search::rrf` across Company OS docs or Project decisions.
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
        let store =
            storage_backend::company_project_recall::CompanyProjectGraphStore::new(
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

    /// Recursive multi-hop GraphRAG traversal or shortest-path lookup across `linked_to`.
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
        if let Some(to_id) = params.to_record_id.as_deref().filter(|s| !s.trim().is_empty()) {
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

    /// Global Search over hierarchical Leiden `graph_community` summaries (`DISKANN` + `BM25`).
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
        let store =
            storage_backend::company_project_recall::CompanyProjectGraphStore::new(
                substrate.engine().clone(),
            );
        let hits = store
            .search_graph_communities_global(&self.state.owner, query, None, limit)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "communities": hits }))
    }

    /// Resolve a canonical entity or alias against `graph_entity`.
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
        let store =
            storage_backend::company_project_recall::CompanyProjectGraphStore::new(
                substrate.engine().clone(),
            );
        let candidates = store
            .resolve_graph_entities(&self.state.owner, name, limit)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "candidates": candidates }))
    }

    /// Atomic resource lock acquisition for multi-bot Project collaboration.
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
        let store =
            storage_backend::company_project_recall::CompanyProjectGraphStore::new(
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

    /// Write or update a zero-disk SurrealMX (`mem://`) hot working-memory entry.
    #[tool(
        name = "working_memory_put",
        description = "Store an ephemeral scratchpad entry in SurrealMX (mem://) hot working memory"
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
        hot.put(&self.state.owner, scope, agent_id, key, &params.content, step)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "stored": true, "scope": scope, "agent_id": agent_id, "key": key, "step": step }))
    }

    /// List SurrealMX (`mem://`) hot working-memory entries for an agent.
    #[tool(
        name = "working_memory_list",
        description = "List ephemeral SurrealMX (mem://) hot working-memory entries for an agent"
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

    /// Promote a SurrealMX hot working-memory entry into durable `MemorySubstrate`.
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
            .promote_to_durable(substrate, &self.state.owner, scope, agent_id, key, confidence)
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "promoted": memory_id.is_some(), "memory_id": memory_id }))
    }

    /// Store text/artifact bytes into SurrealDB 4.0 `DEFINE BUCKET` (`phoenix_local_files`).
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
        bucket.ensure_bucket("memory").await.map_err(failed)?;
        let pointer = bucket
            .put_bytes(key, params.content.as_bytes())
            .await
            .map_err(failed)?;
        json(&serde_json::json!({ "pointer": pointer }))
    }

    /// Read text/artifact bytes from SurrealDB 4.0 `DEFINE BUCKET` (`phoenix_local_files`).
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

    /// Run HippoRAG Personalized PageRank over the 2-hop SurrealDB associative graph.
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
        let store =
            storage_backend::company_project_recall::CompanyProjectGraphStore::new(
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

    /// Upsert a knowledge-graph entity through the 3-stage Entity Resolution gate.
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
        let store =
            storage_backend::company_project_recall::CompanyProjectGraphStore::new(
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

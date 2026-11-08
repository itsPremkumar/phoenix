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

use phoenix_storage_surrealdb as storage_backend; use storage_backend::memory_substrate::{
    MemorySubstrate, RecallQuery, RememberRequest,
};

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

// ---------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------

struct State {
    substrate: tokio::sync::OnceCell<MemorySubstrate>,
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
}

/// The seven-tool MCP server over the canonical memory substrate.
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

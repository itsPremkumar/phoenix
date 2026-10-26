use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::core::{
    CognitiveTier, MemoryContext, MemoryId, MemoryKind, MemoryRecord, OwnerId, ScopeId,
};

/// A recall request: which mode, what query, scoped by `context`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecallQuery {
    pub context: MemoryContext,
    pub kind: Option<MemoryKind>,
    pub tier: Option<CognitiveTier>,
    /// Free-text / lexical query.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Optional dense vector (for vector/hybrid modes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vector: Option<Vec<f32>>,
    /// Exact key/ID lookup (for `exact_keyed`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<MemoryId>,
    pub mode: RecallMode,
    pub limit: usize,
    /// Graph expansion depth (1–2 typical).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hops: Option<u8>,
}

/// Retrieval mode — one per `retrieval/` plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecallMode {
    ExactKeyed,
    Lexical,
    Vector,
    Hybrid,
    Graph,
    Temporal,
}

/// A single ranked recall result.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecallHit<T> {
    pub record: MemoryRecord<T>,
    /// Blended score in `[0,1]` (mode-specific before fusion).
    pub score: f32,
    /// Which retrieval mode produced this hit.
    pub mode: RecallMode,
}

/// Storage backend contract. Only SurrealDB implements this in the project,
/// but the trait stays open for future engines.
#[async_trait]
pub trait PluginBackend: Send + Sync {
    /// Open / migrate the backend for an owner+scope namespace.
    async fn open(&self, ctx: &MemoryContext) -> Result<(), crate::core::MemoryError>;
    /// Insert or update a record (transactional; embeds + provenance together).
    async fn put<T: Serialize + Send + Sync>(
        &self,
        ctx: &MemoryContext,
        record: &MemoryRecord<T>,
    ) -> Result<(), crate::core::MemoryError>;
    /// Fetch by id, scoped.
    async fn get<T: for<'de> Deserialize<'de> + Send + Sync>(
        &self,
        ctx: &MemoryContext,
        id: &MemoryId,
    ) -> Result<Option<MemoryRecord<T>>, crate::core::MemoryError>;
    /// Soft-forget: purge derived artifacts and mark `Forgotten`.
    async fn forget(&self, ctx: &MemoryContext, id: &MemoryId)
        -> Result<(), crate::core::MemoryError>;
    /// Health / integrity probe.
    async fn health(&self, ctx: &MemoryContext) -> Result<bool, crate::core::MemoryError>;
}

/// Typed store for one memory kind. Built on top of a `PluginBackend`.
#[async_trait]
pub trait Store<K: MemoryKindMarker>: Send + Sync {
    type Value: Serialize + for<'de> Deserialize<'de> + Send + Sync;
    async fn put(
        &self,
        ctx: &MemoryContext,
        value: Self::Value,
    ) -> Result<MemoryRecord<Self::Value>, crate::core::MemoryError>;
    async fn get(
        &self,
        ctx: &MemoryContext,
        id: &MemoryId,
    ) -> Result<Option<MemoryRecord<Self::Value>>, crate::core::MemoryError>;
    async fn forget(&self, ctx: &MemoryContext, id: &MemoryId)
        -> Result<(), crate::core::MemoryError>;
}

/// Marker so a `Store` is bound to a concrete `MemoryKind`.
pub trait MemoryKindMarker {
    fn kind() -> MemoryKind;
    fn tier() -> CognitiveTier;
}

/// Retrieval strategy contract (one per `retrieval/` plugin).
#[async_trait]
pub trait Retriever: Send + Sync {
    fn mode(&self) -> RecallMode;
    async fn recall<T: for<'de> Deserialize<'de> + Send + Sync>(
        &self,
        query: &RecallQuery,
    ) -> Result<Vec<RecallHit<T>>, crate::core::MemoryError>;
}

/// Embedding contract (local, deterministic base + optional model adapter).
#[async_trait]
pub trait Embedder: Send + Sync {
    fn dim(&self) -> usize;
    async fn embed(&self, text: &str) -> Result<Vec<f32>, crate::core::MemoryError>;
}

/// Lifecycle process contract (one per `lifecycle/` plugin).
#[async_trait]
pub trait Lifecycle: Send + Sync {
    fn name(&self) -> &'static str;
    async fn run(&self, ctx: &MemoryContext) -> Result<LifecycleReport, crate::core::MemoryError>;
}

/// Standard report returned by a lifecycle process.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LifecycleReport {
    pub processed: u64,
    pub changed: u64,
    pub proposals: u64,
    pub notes: Vec<String>,
}

/// The single contract every plugin (backend, memory type, retrieval, lifecycle)
/// fulfills to register itself.
pub trait MemoryPlugin: Send + Sync {
    fn manifest(&self) -> crate::plugin::PluginManifest;
    fn register(self, registry: &mut crate::plugin::PluginRegistry);
}

// Re-export owner/scope helpers for convenience.
pub type Owner = OwnerId;
pub type Scope = ScopeId;

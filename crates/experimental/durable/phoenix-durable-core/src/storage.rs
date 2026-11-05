//! The storage contract. The core is storage-agnostic; the only persistent
//! backend is SurrealDB (`phoenix-durable-storage`), with the test-only
//! [`crate::memory::MemoryStorage`] in this crate.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commit::{CommitBatch, Seq};
use crate::entry::Entry;
use crate::error::StorageError;
use crate::task::{ConversationRow, Submission, TaskRecord};
use crate::Ctx;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryMode {
    Latest,
    Rewindable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryRow {
    /// Assigned by the backend at commit time.
    pub seq: Seq,
    /// Position within the commit.
    pub idx: u32,
    pub conversation_id: String,
    pub entry: Entry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentRow {
    pub conversation_id: String,
    pub kind: String,
    pub version: u64,
    pub history_mode: HistoryMode,
    pub data: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentHistoryRow {
    pub conversation_id: String,
    pub kind: String,
    pub version: u64,
    pub seq: Seq,
    pub data: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoRow {
    pub task_id: String,
    pub key: String,
    pub value: Value,
}

pub const CONVERSATION_ROW_ID_ROOT: &str = "root";

/// The full deserialized world, returned by [`StorageBackend::load`].
#[derive(Debug, Clone, Default)]
pub struct SessionSnapshot {
    pub conversations: Vec<ConversationRow>,
    pub entries: Vec<EntryRow>,
    pub documents: Vec<DocumentRow>,
    pub document_history: Vec<DocumentHistoryRow>,
    pub tasks: Vec<TaskRecord>,
    pub submissions: Vec<Submission>,
    pub memos: Vec<MemoRow>,
    pub last_seq: Seq,
}

/// One durable commit as recorded by the journal, for `tail` and replay.
#[derive(Debug, Clone)]
pub struct CommittedRecord {
    pub seq: Seq,
    pub batch: CommitBatch,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StorageCaps {
    pub durable: bool,
    pub rewindable: bool,
}

#[derive(Debug, Clone)]
pub struct OwnershipLease {
    pub owner: String,
    pub expires_at_ms: i64,
}

#[async_trait]
pub trait StorageBackend: Send + Sync {
    /// Durably append one commit; returns the assigned sequence once durable.
    /// The session adopts the batch into memory only after this resolves, so
    /// memory never shows a partial log.
    async fn commit(&self, batch: CommitBatch, ctx: &Ctx) -> Result<Seq, StorageError>;

    /// Full load at open: conversations, entries, docs, tasks, submissions, memos.
    async fn load(&self, ctx: &Ctx) -> Result<SessionSnapshot, StorageError>;

    /// Incremental journal tail after `since` (viewer attach + event replay).
    async fn tail(
        &self,
        since: Seq,
        limit: usize,
        ctx: &Ctx,
    ) -> Result<Vec<CommittedRecord>, StorageError>;

    /// Best-effort single-owner lease. Fails with
    /// [`StorageError::AlreadyOwned`] when another owner holds it.
    async fn try_acquire_ownership(
        &self,
        owner: &str,
        ttl_ms: u64,
        ctx: &Ctx,
    ) -> Result<OwnershipLease, StorageError>;

    async fn refresh_ownership(
        &self,
        owner: &str,
        ttl_ms: u64,
        ctx: &Ctx,
    ) -> Result<OwnershipLease, StorageError>;

    async fn release_ownership(&self, owner: &str, ctx: &Ctx) -> Result<(), StorageError>;

    fn capabilities(&self) -> StorageCaps;
}

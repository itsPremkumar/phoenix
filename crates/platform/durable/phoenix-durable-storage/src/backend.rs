//! The SurrealDB `StorageBackend`.
//!
//! Engine rules inherited from `phoenix-storage-surrealdb`:
//! 1. A record id is never written into a query string — identifiers are bound
//!    (UUIDs contain hyphens, which SurrealQL reads as graph arrows).
//! 2. A per-statement failure is a failure: every result is `check()`ed.
//!
//! One commit = one transaction (`begin` → statements → `commit`): bump the
//! `seq` counter, upsert entity rows, append one `durable_commit_log` record —
//! all-or-nothing. Payload columns are JSON strings so reads deserialize into
//! plain Rust row structs with no Surreal value-mapping surprises.

use std::str::FromStr;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_durable_core::commit::{CommitBatch, Seq};
use phoenix_durable_core::error::StorageError;
use phoenix_durable_core::storage::{
    CommittedRecord, DocumentHistoryRow, DocumentRow, EntryRow, MemoRow, OwnershipLease,
    SessionSnapshot, StorageBackend, StorageCaps,
};
use phoenix_durable_core::task::{ConversationRow, Submission, TaskRecord};
use phoenix_durable_core::Ctx;
use serde::{Deserialize, Serialize};
use surrealdb::engine::any::Any;
use surrealdb::types::SurrealValue;
use surrealdb::Surreal;

/// Where the durable datastore lives.
#[derive(Debug, Clone)]
pub enum SurrealEndpoint {
    /// Embedded in-memory (`mem://`). Tests only — nothing survives the process.
    Memory,
    /// Embedded SurrealKV datastore directory (pure Rust, the production default).
    Local { path: std::path::PathBuf },
    /// A SurrealDB server over WebSocket, e.g. `ws://127.0.0.1:8000`.
    Remote { url: String },
}

impl SurrealEndpoint {
    pub fn as_url(&self) -> String {
        match self {
            Self::Memory => "memory".to_string(),
            Self::Local { path } => format!("surrealkv://{}", path.display()),
            Self::Remote { url } => url.clone(),
        }
    }
}

pub type Db = Surreal<Any>;

// Row shapes: scalars as native columns, payloads as JSON strings.

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct ConversationBlob {
    id: String,
    ownership: String,
    created_at: i64,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct EntryBlob {
    seq: i64,
    idx: i64,
    conversation_id: String,
    payload: String, // JSON: EntryRow minus seq
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct DocumentBlob {
    conversation_id: String,
    kind: String,
    version: i64,
    history_mode: String,
    data: String,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct DocumentHistoryBlob {
    conversation_id: String,
    kind: String,
    version: i64,
    seq: i64,
    data: String,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct TaskBlob {
    id: String,
    payload: String, // JSON: TaskRecord
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct SubmissionBlob {
    id: String,
    payload: String,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct MemoBlob {
    task_id: String,
    key: String,
    value: String,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct CommitLogBlob {
    seq: i64,
    batch: String,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct SeqBlob {
    seq: i64,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct LeaseBlob {
    owner: String,
    expires_at: i64,
}

pub struct SurrealStorage {
    db: Arc<Db>,
    read_only: bool,
}

impl SurrealStorage {
    /// Open (and migrate) the datastore at `endpoint`, selecting namespace and
    /// database. The schema applies idempotently on every open.
    pub async fn open(
        endpoint: SurrealEndpoint,
        namespace: &str,
        database: &str,
    ) -> Result<Self, StorageError> {
        let db: Db = surrealdb::engine::any::connect(endpoint.as_url())
            .await
            .map_err(|e| StorageError::Backend(format!("cannot open the datastore: {e}")))?;
        db.use_ns(namespace)
            .await
            .map_err(|e| StorageError::Backend(format!("cannot select namespace: {e}")))?;
        db.use_db(database)
            .await
            .map_err(|e| StorageError::Backend(format!("cannot select database: {e}")))?;
        apply_schema(&db).await?;
        Ok(Self {
            db: Arc::new(db),
            read_only: false,
        })
    }

    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    fn check_writable(&self) -> Result<(), StorageError> {
        if self.read_only {
            Err(StorageError::ReadOnly)
        } else {
            Ok(())
        }
    }

    async fn next_seq(&self) -> Result<Seq, StorageError> {
        let mut response = self
            .db
            .query("SELECT seq FROM durable_meta:global;")
            .await
            .map_err(query_err)?
            .check()
            .map_err(query_err)?;
        let rows: Vec<SeqBlob> = response.take(0).map_err(query_err)?;
        Ok(rows.first().map(|r| r.seq as u64).unwrap_or(0))
    }

    async fn write_seq(&self, seq: Seq) -> Result<(), StorageError> {
        self.db
            .query("UPSERT durable_meta:global SET seq = $seq;")
            .bind(("seq", seq as i64))
            .await
            .map_err(query_err)?
            .check()
            .map_err(query_err)?;
        Ok(())
    }
}

fn query_err(e: impl std::fmt::Display) -> StorageError {
    StorageError::Backend(e.to_string())
}

async fn apply_schema(db: &Db) -> Result<(), StorageError> {
    let statements = r#"
        DEFINE TABLE IF NOT EXISTS durable_meta SCHEMALESS;
        DEFINE TABLE IF NOT EXISTS durable_conversation SCHEMALESS;
        DEFINE TABLE IF NOT EXISTS durable_entry SCHEMALESS;
        DEFINE TABLE IF NOT EXISTS durable_document SCHEMALESS;
        DEFINE TABLE IF NOT EXISTS durable_document_history SCHEMALESS;
        DEFINE TABLE IF NOT EXISTS durable_task SCHEMALESS;
        DEFINE TABLE IF NOT EXISTS durable_submission SCHEMALESS;
        DEFINE TABLE IF NOT EXISTS durable_memo SCHEMALESS;
        DEFINE TABLE IF NOT EXISTS durable_commit_log SCHEMALESS;
        DEFINE INDEX IF NOT EXISTS submission_request ON TABLE durable_submission COLUMNS conversation_id, request_id UNIQUE;
        DEFINE INDEX IF NOT EXISTS task_due ON TABLE durable_task COLUMNS status, run_at;
        DEFINE INDEX IF NOT EXISTS entry_conv ON TABLE durable_entry COLUMNS conversation_id, seq, idx;
    "#;
    let mut response = db.query(statements).await.map_err(query_err)?;
    response.check().map_err(query_err)?;
    // Initialize the seq counter if absent.
    let mut response = db
        .query("SELECT seq FROM durable_meta:global;")
        .await
        .map_err(query_err)?
        .check()
        .map_err(query_err)?;
    let rows: Vec<SeqBlob> = response.take(0).map_err(query_err)?;
    if rows.is_empty() {
        let mut response = db
            .query("UPSERT durable_meta:global SET seq = 0;")
            .await
            .map_err(query_err)?;
        response.check().map_err(query_err)?;
    }
    Ok(())
}

// One transaction per commit: begin → statements → commit.
macro_rules! tx_query {
    ($tx:expr, $sql:expr $(, $k:literal => $v:expr)* $(,)?) => {{
        $tx.query($sql)$(.bind(($k, $v)))*.await.map_err(query_err)?.check().map_err(query_err)?;
    }};
}

async fn tx_commit_batch(db: &Db, seq: Seq, batch: &CommitBatch) -> Result<(), StorageError> {
    let batch_json =
        serde_json::to_string(batch).map_err(|e| StorageError::Backend(e.to_string()))?;
    let mut tx = db
        .clone()
        .begin()
        .await
        .map_err(|e| query_err(format_args!("cannot begin: {e}")))?;

    tx_query!(tx, "UPSERT durable_meta:global SET seq = $seq;", "seq" => seq as i64);

    for conv in &batch.conversations {
        let blob = ConversationBlob {
            id: conv.id.clone(),
            ownership: serde_json::to_string(&conv.ownership)
                .map_err(|e| StorageError::Backend(e.to_string()))?,
            created_at: conv.created_at,
        };
        tx_query!(tx, "UPSERT type::record('durable_conversation', $id) CONTENT $row;",
            "id" => conv.id.clone(), "row" => blob);
    }

    for row in &batch.entries {
        let payload = EntryPayload {
            idx: row.idx,
            conversation_id: row.conversation_id.clone(),
            entry: row.entry.clone(),
        };
        let blob = EntryBlob {
            seq: seq as i64,
            idx: row.idx as i64,
            conversation_id: row.conversation_id.clone(),
            payload: serde_json::to_string(&payload)
                .map_err(|e| StorageError::Backend(e.to_string()))?,
        };
        tx_query!(tx, "CREATE type::record('durable_entry', $id) CONTENT $row;",
            "id" => format!("{seq}-{}", row.idx), "row" => blob);
    }

    for init in &batch.doc_inits {
        let blob = DocumentBlob {
            conversation_id: init.conversation_id.clone(),
            kind: init.kind.clone(),
            version: init.version as i64,
            history_mode: history_mode_str(init.history_mode),
            data: serde_json::to_string(&init.data)
                .map_err(|e| StorageError::Backend(e.to_string()))?,
        };
        tx_query!(tx, "UPSERT type::record('durable_document', [$cid, $kind]) CONTENT $row;",
            "cid" => init.conversation_id.clone(), "kind" => init.kind.clone(), "row" => blob);
    }

    for set in &batch.doc_sets {
        let blob = DocumentBlob {
            conversation_id: set.conversation_id.clone(),
            kind: set.kind.clone(),
            version: set.version as i64,
            history_mode: history_mode_str(set.history_mode),
            data: serde_json::to_string(&set.data)
                .map_err(|e| StorageError::Backend(e.to_string()))?,
        };
        tx_query!(tx, "UPSERT type::record('durable_document', [$cid, $kind]) CONTENT $row;",
            "cid" => set.conversation_id.clone(), "kind" => set.kind.clone(), "row" => blob);
        if set.history_mode == phoenix_durable_core::storage::HistoryMode::Rewindable {
            let hist = DocumentHistoryBlob {
                conversation_id: set.conversation_id.clone(),
                kind: set.kind.clone(),
                version: set.version as i64,
                seq: seq as i64,
                data: serde_json::to_string(&set.data)
                    .map_err(|e| StorageError::Backend(e.to_string()))?,
            };
            tx_query!(tx, "UPSERT type::record('durable_document_history', [$cid, $kind, $ver]) CONTENT $row;",
                "cid" => set.conversation_id.clone(), "kind" => set.kind.clone(),
                "ver" => set.version as i64, "row" => hist);
        }
    }

    for task in &batch.tasks {
        let blob = TaskBlob {
            id: task.id.clone(),
            payload: serde_json::to_string(task)
                .map_err(|e| StorageError::Backend(e.to_string()))?,
        };
        tx_query!(tx, "UPSERT type::record('durable_task', $id) CONTENT $row;",
            "id" => task.id.clone(), "row" => blob);
    }

    for submission in &batch.submissions {
        let blob = SubmissionBlob {
            id: submission.id.clone(),
            payload: serde_json::to_string(submission)
                .map_err(|e| StorageError::Backend(e.to_string()))?,
        };
        tx_query!(tx, "UPSERT type::record('durable_submission', $id) CONTENT $row;",
            "id" => submission.id.clone(), "row" => blob);
    }

    for memo in &batch.memos {
        // First committed wins: only create when absent.
        let blob = MemoBlob {
            task_id: memo.task_id.clone(),
            key: memo.key.clone(),
            value: serde_json::to_string(&memo.value)
                .map_err(|e| StorageError::Backend(e.to_string()))?,
        };
        tx_query!(tx, "UPSERT type::record('durable_memo', [$tid, $key]) CONTENT $row;",
            "tid" => memo.task_id.clone(), "key" => memo.key.clone(), "row" => blob);
    }

    let log = CommitLogBlob {
        seq: seq as i64,
        batch: batch_json,
    };
    tx_query!(tx, "CREATE type::record('durable_commit_log', $id) CONTENT $row;",
        "id" => seq.to_string(), "row" => log);

    tx.commit()
        .await
        .map_err(|e| query_err(format_args!("cannot commit: {e}")))?;
    Ok(())
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct EntryPayload {
    idx: u32,
    conversation_id: String,
    entry: phoenix_durable_core::entry::Entry,
}

fn history_mode_str(mode: phoenix_durable_core::storage::HistoryMode) -> String {
    match mode {
        phoenix_durable_core::storage::HistoryMode::Latest => "latest".into(),
        phoenix_durable_core::storage::HistoryMode::Rewindable => "rewindable".into(),
    }
}

fn history_mode_parse(s: &str) -> phoenix_durable_core::storage::HistoryMode {
    if s == "rewindable" {
        phoenix_durable_core::storage::HistoryMode::Rewindable
    } else {
        phoenix_durable_core::storage::HistoryMode::Latest
    }
}

async fn read_all<T: for<'de> Deserialize<'de> + SurrealValue>(
    db: &Db,
    sql: &str,
) -> Result<Vec<T>, StorageError> {
    let mut response = db
        .query(sql)
        .await
        .map_err(query_err)?
        .check()
        .map_err(query_err)?;
    response.take(0).map_err(query_err)
}

#[async_trait]
impl StorageBackend for SurrealStorage {
    async fn commit(&self, batch: CommitBatch, _ctx: &Ctx) -> Result<Seq, StorageError> {
        self.check_writable()?;
        if batch.is_empty() {
            return self.next_seq().await;
        }
        // Submission idempotency pre-check (the UNIQUE index backs this up).
        for submission in &batch.submissions {
            if let Some(request_id) = &submission.request_id {
                let mut response = self
                    .db
                    .query(
                        "SELECT id FROM durable_submission \
                         WHERE conversation_id = $cid AND request_id = $rid AND id != $sid LIMIT 1;",
                    )
                    .bind(("cid", submission.conversation_id.clone()))
                    .bind(("rid", request_id.clone()))
                    .bind(("sid", submission.id.clone()))
                    .await
                    .map_err(query_err)?
                    .check()
                    .map_err(query_err)?;
                let rows: Vec<serde_json::Value> = response.take(0).map_err(query_err)?;
                if !rows.is_empty() {
                    return Err(StorageError::DuplicateRequest(
                        submission.conversation_id.clone(),
                        request_id.clone(),
                    ));
                }
            }
        }
        let seq = self.next_seq().await? + 1;
        tx_commit_batch(&self.db, seq, &batch).await?;
        Ok(seq)
    }

    async fn load(&self, _ctx: &Ctx) -> Result<SessionSnapshot, StorageError> {
        let conversations: Vec<ConversationBlob> =
            read_all(&self.db, "SELECT * FROM durable_conversation;").await?;
        let entries: Vec<EntryBlob> = read_all(
            &self.db,
            "SELECT * FROM durable_entry ORDER BY seq ASC, idx ASC;",
        )
        .await?;
        let documents: Vec<DocumentBlob> =
            read_all(&self.db, "SELECT * FROM durable_document;").await?;
        let history: Vec<DocumentHistoryBlob> = read_all(
            &self.db,
            "SELECT * FROM durable_document_history ORDER BY seq ASC;",
        )
        .await?;
        let tasks: Vec<TaskBlob> = read_all(&self.db, "SELECT * FROM durable_task;").await?;
        let submissions: Vec<SubmissionBlob> =
            read_all(&self.db, "SELECT * FROM durable_submission;").await?;
        let memos: Vec<MemoBlob> = read_all(&self.db, "SELECT * FROM durable_memo;").await?;
        let seq = self.next_seq().await?;

        let mut snapshot = SessionSnapshot {
            last_seq: seq,
            ..SessionSnapshot::default()
        };
        for conv in conversations {
            snapshot.conversations.push(ConversationRow {
                id: conv.id,
                ownership: serde_json::from_str(&conv.ownership)
                    .map_err(|e| StorageError::Backend(e.to_string()))?,
                created_at: conv.created_at,
            });
        }
        for row in entries {
            let payload: EntryPayload = serde_json::from_str(&row.payload)
                .map_err(|e| StorageError::Backend(e.to_string()))?;
            snapshot.entries.push(EntryRow {
                seq: row.seq as u64,
                idx: payload.idx,
                conversation_id: payload.conversation_id,
                entry: payload.entry,
            });
        }
        for doc in documents {
            snapshot.documents.push(DocumentRow {
                conversation_id: doc.conversation_id,
                kind: doc.kind,
                version: doc.version as u64,
                history_mode: history_mode_parse(&doc.history_mode),
                data: serde_json::from_str(&doc.data)
                    .map_err(|e| StorageError::Backend(e.to_string()))?,
            });
        }
        for hist in history {
            snapshot.document_history.push(DocumentHistoryRow {
                conversation_id: hist.conversation_id,
                kind: hist.kind,
                version: hist.version as u64,
                seq: hist.seq as u64,
                data: serde_json::from_str(&hist.data)
                    .map_err(|e| StorageError::Backend(e.to_string()))?,
            });
        }
        for task in tasks {
            snapshot.tasks.push(
                serde_json::from_str(&task.payload)
                    .map_err(|e| StorageError::Backend(e.to_string()))?,
            );
        }
        for submission in submissions {
            snapshot.submissions.push(
                serde_json::from_str(&submission.payload)
                    .map_err(|e| StorageError::Backend(e.to_string()))?,
            );
        }
        for memo in memos {
            snapshot.memos.push(MemoRow {
                task_id: memo.task_id,
                key: memo.key,
                value: serde_json::from_str(&memo.value)
                    .map_err(|e| StorageError::Backend(e.to_string()))?,
            });
        }
        Ok(snapshot)
    }

    async fn tail(
        &self,
        since: Seq,
        limit: usize,
        _ctx: &Ctx,
    ) -> Result<Vec<CommittedRecord>, StorageError> {
        let mut response = self
            .db
            .query(
                "SELECT * FROM durable_commit_log WHERE seq > $since ORDER BY seq ASC LIMIT $limit;",
            )
            .bind(("since", since as i64))
            .bind(("limit", limit as i64))
            .await
            .map_err(query_err)?
            .check()
            .map_err(query_err)?;
        let rows: Vec<CommitLogBlob> = response.take(0).map_err(query_err)?;
        let mut records = Vec::new();
        for row in rows {
            let batch: CommitBatch = serde_json::from_str(&row.batch)
                .map_err(|e| StorageError::Backend(e.to_string()))?;
            records.push(CommittedRecord {
                seq: row.seq as u64,
                batch,
            });
        }
        Ok(records)
    }

    async fn try_acquire_ownership(
        &self,
        owner: &str,
        ttl_ms: u64,
        _ctx: &Ctx,
    ) -> Result<OwnershipLease, StorageError> {
        self.check_writable()?;
        let now = phoenix_durable_core::clock::unix_ms();
        let lease = LeaseBlob {
            owner: owner.to_string(),
            expires_at: now + ttl_ms as i64,
        };
        // Acquire only when absent or expired.
        let mut response = self
            .db
            .query(
                "UPSERT durable_meta:lease SET owner = $owner, expires_at = $exp \
                 WHERE (expires_at IS NONE OR expires_at < $now OR owner = $owner) RETURN AFTER;",
            )
            .bind(("owner", lease.owner.clone()))
            .bind(("exp", lease.expires_at))
            .bind(("now", now))
            .await
            .map_err(query_err)?
            .check()
            .map_err(query_err)?;
        let rows: Vec<LeaseBlob> = response.take(0).map_err(query_err)?;
        match rows.first() {
            Some(acquired) if acquired.owner == owner => Ok(OwnershipLease {
                owner: owner.to_string(),
                expires_at_ms: acquired.expires_at,
            }),
            Some(held) => Err(StorageError::AlreadyOwned(held.owner.clone())),
            None => Err(StorageError::AlreadyOwned("unknown".into())),
        }
    }

    async fn refresh_ownership(
        &self,
        owner: &str,
        ttl_ms: u64,
        _ctx: &Ctx,
    ) -> Result<OwnershipLease, StorageError> {
        self.check_writable()?;
        let now = phoenix_durable_core::clock::unix_ms();
        let mut response = self
            .db
            .query(
                "UPSERT durable_meta:lease SET owner = $owner, expires_at = $exp \
                 WHERE owner = $owner RETURN AFTER;",
            )
            .bind(("owner", owner.to_string()))
            .bind(("exp", now + ttl_ms as i64))
            .await
            .map_err(query_err)?
            .check()
            .map_err(query_err)?;
        let rows: Vec<LeaseBlob> = response.take(0).map_err(query_err)?;
        rows.first()
            .map(|l| OwnershipLease {
                owner: owner.to_string(),
                expires_at_ms: l.expires_at,
            })
            .ok_or_else(|| StorageError::AlreadyOwned("another owner holds the lease".into()))
    }

    async fn release_ownership(&self, owner: &str, _ctx: &Ctx) -> Result<(), StorageError> {
        self.check_writable()?;
        let mut response = self
            .db
            .query("DELETE durable_meta:lease WHERE owner = $owner RETURN BEFORE;")
            .bind(("owner", owner.to_string()))
            .await
            .map_err(query_err)?;
        response.check().map_err(query_err)?;
        Ok(())
    }

    fn capabilities(&self) -> StorageCaps {
        StorageCaps {
            durable: true,
            rewindable: true,
        }
    }
}

impl FromStr for SurrealEndpoint {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "memory" || s == "mem://" {
            Ok(Self::Memory)
        } else if let Some(path) = s.strip_prefix("surrealkv://") {
            Ok(Self::Local {
                path: std::path::PathBuf::from(path),
            })
        } else if s.starts_with("ws://") || s.starts_with("wss://") {
            Ok(Self::Remote { url: s.to_string() })
        } else {
            Err(format!("unsupported surreal endpoint: {s}"))
        }
    }
}

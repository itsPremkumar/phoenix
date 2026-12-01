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

#[derive(Debug, Clone)]
pub enum SurrealEndpoint {
    Remote { url: String },
}

impl SurrealEndpoint {
    pub fn as_url(&self) -> String {
        match self {
            Self::Remote { url } => url.clone(),
        }
    }
}

pub type Db = Surreal<Any>;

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
    payload: String,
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
    payload: String,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct SubmissionBlob {
    id: String,
    #[serde(default)]
    conversation_id: String,
    #[serde(default)]
    request_id: Option<String>,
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
    commit_lock: tokio::sync::Mutex<()>,
}

impl SurrealStorage {
    pub async fn open(
        endpoint: SurrealEndpoint,
        namespace: &str,
        database: &str,
    ) -> Result<Self, StorageError> {
        Self::open_with_credentials(endpoint, namespace, database, None, None).await
    }

    pub async fn open_with_credentials(
        endpoint: SurrealEndpoint,
        namespace: &str,
        database: &str,
        username: Option<&str>,
        password: Option<&str>,
    ) -> Result<Self, StorageError> {
        let db: Db = surrealdb::engine::any::connect(endpoint.as_url())
            .await
            .map_err(|e| StorageError::Backend(format!("cannot open the datastore: {e}")))?;
        if let (Some(username), Some(password)) = (username, password) {
            db.signin(surrealdb::opt::auth::Root {
                username: username.to_string(),
                password: password.to_string(),
            })
            .await
            .map_err(|error| {
                StorageError::Backend(format!("cannot authenticate to the datastore: {error}"))
            })?;
        }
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
            commit_lock: tokio::sync::Mutex::new(()),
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

/// Bounded retry for transient SurrealDB transaction conflicts under burst
/// load. Only conflict-shaped backend errors are retried; validation and
/// duplicate-request errors are returned to the caller immediately.
const MAX_COMMIT_CONFLICT_ATTEMPTS: u32 = 32;

fn commit_conflict_backoff(attempt: u32) -> std::time::Duration {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    let exponent = attempt.saturating_sub(1).min(6);
    let base_ms = (4_u64 << exponent).min(256);
    let jitter_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| u64::from(time.subsec_nanos()) % (base_ms / 2 + 1))
        .unwrap_or_default();
    Duration::from_millis(base_ms + jitter_ms)
}

fn is_conflict_error(error: &StorageError) -> bool {
    let message = error.to_string().to_lowercase();
    [
        "write conflict",
        "transaction conflict",
        "concurrent write",
        "lock timeout",
    ]
    .iter()
    .any(|needle| message.contains(needle))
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

macro_rules! tx_query {
    ($tx:expr, $sql:expr $(, $k:literal => $v:expr)* $(,)?) => {{
        $tx.query($sql)$(.bind(($k, $v)))*.await.map_err(query_err)?.check().map_err(query_err)?;
    }};
}

async fn tx_commit_batch(db: &Db, batch: &CommitBatch) -> Result<Seq, StorageError> {
    let batch_json =
        serde_json::to_string(batch).map_err(|e| StorageError::Backend(e.to_string()))?;
    let mut tx = db
        .clone()
        .begin()
        .await
        .map_err(|e| query_err(format_args!("cannot begin: {e}")))?;

    // Allocate the sequence INSIDE the transaction. The previous design read
    // `durable_meta:global.seq` on the connection before `begin()` and wrote
    // `seq + 1` in the transaction — a non-atomic read-modify-write. Two
    // concurrent commits could claim the same seq, collide on the
    // `durable_commit_log` primary key (losing one batch) and publish a
    // non-monotonic sequence. `UPSERT ... seq = seq + 1 RETURN AFTER` is
    // atomic under SurrealDB transaction isolation.
    let mut response = tx
        .query("UPSERT durable_meta:global SET seq = IF seq = NONE THEN 1 ELSE seq + 1 END RETURN AFTER;")
        .await
        .map_err(query_err)?
        .check()
        .map_err(query_err)?;
    let rows: Vec<SeqBlob> = response.take(0).map_err(query_err)?;
    let seq = rows.first().map(|row| row.seq as u64).ok_or_else(|| {
        StorageError::Backend("durable sequence allocation returned no record".into())
    })?;

    // Idempotency check inside the same transaction. A SELECT on the bare
    // connection before `begin()` let a concurrent duplicate slip past and
    // only fail later on the UNIQUE index as a generic backend error.
    for submission in &batch.submissions {
        if let Some(request_id) = &submission.request_id {
            let mut response = tx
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
            conversation_id: submission.conversation_id.clone(),
            request_id: submission.request_id.clone(),
            payload: serde_json::to_string(submission)
                .map_err(|e| StorageError::Backend(e.to_string()))?,
        };
        tx_query!(tx, "UPSERT type::record('durable_submission', $id) CONTENT $row;",
            "id" => submission.id.clone(), "row" => blob);
    }

    for memo in &batch.memos {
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
    Ok(seq)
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
        // Local callers share one global sequence row. Serialize them here to
        // avoid making every task race and retry the same database write; the
        // bounded retry below still handles concurrent Phoenix processes.
        let _commit_guard = self.commit_lock.lock().await;
        // Sequence allocation and the idempotency check both happen inside
        // the transaction in `tx_commit_batch`; doing either on the bare
        // connection first was a TOCTOU/non-atomic read-modify-write.
        let mut attempt = 1;
        loop {
            match tx_commit_batch(&self.db, &batch).await {
                Ok(seq) => return Ok(seq),
                Err(error) => {
                    if !is_conflict_error(&error) || attempt >= MAX_COMMIT_CONFLICT_ATTEMPTS {
                        return Err(error);
                    }
                    tokio::time::sleep(commit_conflict_backoff(attempt)).await;
                    attempt += 1;
                }
            }
        }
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
        let parsed = url::Url::parse(s)
            .map_err(|_| "invalid external SurrealDB endpoint URL".to_string())?;
        if !matches!(parsed.scheme(), "ws" | "wss")
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(
                "Phoenix durable storage requires an external ws:// or wss:// SurrealDB endpoint without inline credentials, query, or fragment".to_string(),
            );
        }
        Ok(Self::Remote { url: s.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_durable_core::storage::StorageBackend;
    use phoenix_durable_core::task::{Submission, SubmissionPayload, SubmissionStatus};
    use std::collections::HashSet;
    use std::sync::Arc;

    async fn test_storage() -> (SurrealStorage, String) {
        let config = phoenix_config::Config::load().expect("load Phoenix database configuration");
        let surreal =
            phoenix_surreal_engine::SurrealConfig::from_settings(&config.database.surreal)
                .expect("resolve configured Phoenix database settings");
        let endpoint = match &surreal.endpoint {
            phoenix_surreal_engine::SurrealEndpoint::Remote { url } => {
                SurrealEndpoint::from_str(url).expect("valid remote endpoint")
            }
            _ => panic!("durable storage tests require the external SurrealDB service"),
        };
        let database = format!("phoenix_test_{}", uuid::Uuid::new_v4().simple());
        let storage = SurrealStorage::open_with_credentials(
            endpoint,
            &surreal.namespace,
            &database,
            surreal.username.as_deref(),
            surreal.password.as_deref(),
        )
        .await
        .expect("open isolated database on the external SurrealDB service");
        (storage, database)
    }

    async fn remove_test_database(storage: &SurrealStorage, database: &str) {
        assert!(database.starts_with("phoenix_test_"));
        storage
            .db
            .query(format!("REMOVE DATABASE {database};"))
            .await
            .expect("remove isolated test database")
            .check()
            .expect("database removal succeeds");
    }

    #[test]
    fn endpoint_parser_rejects_embedded_and_local_storage() {
        for endpoint in ["memory", "file://./data", "ws://user:pass@localhost"] {
            assert!(
                SurrealEndpoint::from_str(endpoint).is_err(),
                "unsupported embedded endpoint was accepted: {endpoint}"
            );
        }
        assert!(SurrealEndpoint::from_str("ws://127.0.0.1:8000").is_ok());
        assert!(SurrealEndpoint::from_str("wss://db.example.test").is_ok());
    }

    #[tokio::test]
    async fn concurrent_commits_allocate_unique_monotonic_sequences() {
        let (storage, database) = test_storage().await;
        let storage = Arc::new(storage);
        let mut handles = Vec::new();
        for index in 0..24_u64 {
            let storage = Arc::clone(&storage);
            handles.push(tokio::spawn(async move {
                let mut batch = CommitBatch::default();
                batch.memos.push(MemoRow {
                    task_id: format!("task-{index}"),
                    key: "probe".into(),
                    value: serde_json::json!(index),
                });
                storage.commit(batch, &Ctx::new()).await
            }));
        }
        let mut sequences = Vec::new();
        for handle in handles {
            sequences.push(handle.await.expect("task joins").expect("commit succeeds"));
        }
        sequences.sort_unstable();
        let expected: Vec<Seq> = (1..=sequences.len() as u64).collect();
        assert_eq!(
            sequences, expected,
            "commit sequences must be unique and contiguous"
        );
        assert_eq!(
            HashSet::<Seq>::from_iter(sequences.iter().copied()).len(),
            sequences.len()
        );

        let snapshot = storage.load(&Ctx::new()).await.expect("load");
        assert_eq!(snapshot.last_seq, sequences.len() as u64);
        assert_eq!(snapshot.memos.len(), sequences.len());
        remove_test_database(&storage, &database).await;
    }

    #[tokio::test]
    async fn duplicate_request_ids_are_rejected_by_the_commit_path() {
        let (storage, database) = test_storage().await;
        let submission = |id: &str| Submission {
            id: id.to_string(),
            conversation_id: "conv".to_string(),
            request_id: Some("same-request".to_string()),
            payload: SubmissionPayload::Input {
                content: "hello".into(),
                attachments: Vec::new(),
            },
            status: SubmissionStatus::Pending,
            trace: None,
            created_at: 1,
        };
        let mut first = CommitBatch::default();
        first.submissions.push(submission("one"));
        storage
            .commit(first, &Ctx::new())
            .await
            .expect("first commit");

        let mut duplicate = CommitBatch::default();
        duplicate.submissions.push(submission("two"));
        let error = storage
            .commit(duplicate, &Ctx::new())
            .await
            .expect_err("duplicate request id is refused");
        assert!(
            matches!(error, StorageError::DuplicateRequest(..)),
            "{error:?}"
        );
        remove_test_database(&storage, &database).await;
    }
}

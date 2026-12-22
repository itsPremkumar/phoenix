use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use crate::commit::{CommitBatch, Seq};
use crate::error::StorageError;
use crate::storage::{
    CommittedRecord, DocumentHistoryRow, DocumentRow, EntryRow, MemoRow, OwnershipLease,
    SessionSnapshot, StorageBackend, StorageCaps,
};
use crate::Ctx;

#[derive(Default)]
struct MemState {
    last_seq: Seq,
    journal: Vec<(Seq, CommitBatch)>,
    entries: Vec<EntryRow>,
    documents: HashMap<(String, String), DocumentRow>,
    document_history: Vec<DocumentHistoryRow>,
    tasks: HashMap<String, crate::task::TaskRecord>,
    submissions: HashMap<String, crate::task::Submission>,
    memos: HashMap<(String, String), serde_json::Value>,
    conversations: HashMap<String, crate::task::ConversationRow>,
    lease: Option<OwnershipLease>,
}

impl MemState {
    fn fold(&mut self, seq: Seq, batch: &CommitBatch) {
        for conv in &batch.conversations {
            self.conversations.insert(conv.id.clone(), conv.clone());
        }
        for mut row in batch.entries.clone() {
            row.seq = seq;
            self.entries.push(row);
        }
        for init in &batch.doc_inits {
            self.documents
                .entry((init.conversation_id.clone(), init.kind.clone()))
                .or_insert_with(|| init.clone());
        }
        for set in &batch.doc_sets {
            let key = (set.conversation_id.clone(), set.kind.clone());
            if set.history_mode == crate::storage::HistoryMode::Rewindable {
                self.document_history.push(DocumentHistoryRow {
                    conversation_id: set.conversation_id.clone(),
                    kind: set.kind.clone(),
                    version: set.version,
                    seq,
                    data: set.data.clone(),
                });
            }
            self.documents.insert(key, set.clone());
        }
        for task in &batch.tasks {
            self.tasks.insert(task.id.clone(), task.clone());
        }
        for submission in &batch.submissions {
            self.submissions
                .insert(submission.id.clone(), submission.clone());
        }
        for memo in &batch.memos {
            self.memos
                .entry((memo.task_id.clone(), memo.key.clone()))
                .or_insert_with(|| memo.value.clone());
        }
    }
}

pub struct MemoryStorage {
    state: Mutex<MemState>,
    read_only: bool,
}

impl std::fmt::Debug for MemoryStorage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryStorage")
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

impl Default for MemoryStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryStorage {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemState::default()),
            read_only: false,
        }
    }

    #[must_use]
    pub fn read_only() -> Self {
        Self {
            state: Mutex::new(MemState::default()),
            read_only: true,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[async_trait]
impl StorageBackend for MemoryStorage {
    async fn commit(&self, batch: CommitBatch, _ctx: &Ctx) -> Result<Seq, StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        let mut state = self.lock();
        for submission in &batch.submissions {
            if let Some(request_id) = &submission.request_id {
                if state.submissions.values().any(|s| {
                    s.conversation_id == submission.conversation_id
                        && s.request_id.as_deref() == Some(request_id.as_str())
                        && s.id != submission.id
                }) {
                    return Err(StorageError::DuplicateRequest(
                        submission.conversation_id.clone(),
                        request_id.clone(),
                    ));
                }
            }
        }
        state.last_seq += 1;
        let seq = state.last_seq;
        state.journal.push((seq, batch.clone()));
        state.fold(seq, &batch);
        Ok(seq)
    }

    async fn load(&self, _ctx: &Ctx) -> Result<SessionSnapshot, StorageError> {
        let state = self.lock();
        Ok(SessionSnapshot {
            conversations: state.conversations.values().cloned().collect(),
            entries: state.entries.clone(),
            documents: state.documents.values().cloned().collect(),
            document_history: state.document_history.clone(),
            tasks: state.tasks.values().cloned().collect(),
            submissions: state.submissions.values().cloned().collect(),
            memos: state
                .memos
                .iter()
                .map(|((task_id, key), value)| MemoRow {
                    task_id: task_id.clone(),
                    key: key.clone(),
                    value: value.clone(),
                })
                .collect(),
            last_seq: state.last_seq,
        })
    }

    async fn tail(
        &self,
        since: Seq,
        limit: usize,
        _ctx: &Ctx,
    ) -> Result<Vec<CommittedRecord>, StorageError> {
        let state = self.lock();
        Ok(state
            .journal
            .iter()
            .filter(|(seq, _)| *seq > since)
            .take(limit)
            .map(|(seq, batch)| CommittedRecord {
                seq: *seq,
                batch: batch.clone(),
            })
            .collect())
    }

    async fn try_acquire_ownership(
        &self,
        owner: &str,
        ttl_ms: u64,
        ctx: &Ctx,
    ) -> Result<OwnershipLease, StorageError> {
        let mut state = self.lock();
        let now = crate::clock::unix_ms();
        if let Some(lease) = &state.lease {
            if lease.owner != owner && lease.expires_at_ms > now {
                return Err(StorageError::AlreadyOwned(lease.owner.clone()));
            }
        }
        let lease = OwnershipLease {
            owner: owner.to_string(),
            expires_at_ms: i64::try_from(ttl_ms).map_or(i64::MAX, |ttl| now.saturating_add(ttl)),
        };
        state.lease = Some(lease.clone());
        let _ = ctx;
        Ok(lease)
    }

    async fn refresh_ownership(
        &self,
        owner: &str,
        ttl_ms: u64,
        _ctx: &Ctx,
    ) -> Result<OwnershipLease, StorageError> {
        let mut state = self.lock();
        let now = crate::clock::unix_ms();
        match &state.lease {
            Some(lease) if lease.owner == owner => {
                let lease = OwnershipLease {
                    owner: owner.to_string(),
                    expires_at_ms: i64::try_from(ttl_ms)
                        .map_or(i64::MAX, |ttl| now.saturating_add(ttl)),
                };
                state.lease = Some(lease.clone());
                Ok(lease)
            }
            Some(lease) => Err(StorageError::AlreadyOwned(lease.owner.clone())),
            None => Err(StorageError::Invalid("no lease held".into())),
        }
    }

    async fn release_ownership(&self, owner: &str, _ctx: &Ctx) -> Result<(), StorageError> {
        let mut state = self.lock();
        match &state.lease {
            Some(lease) if lease.owner == owner => {
                state.lease = None;
                Ok(())
            }
            other => Err(StorageError::Invalid(format!(
                "lease held by {:?}, not `{owner}`",
                other.as_ref().map(|l| l.owner.as_str())
            ))),
        }
    }

    fn capabilities(&self) -> StorageCaps {
        StorageCaps {
            durable: false,
            rewindable: true,
        }
    }
}

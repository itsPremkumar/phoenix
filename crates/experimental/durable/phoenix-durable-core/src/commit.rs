//! The Commit: one atomic unit of work. Entries, document upserts, task
//! records, submissions, and memos land all-or-nothing and become visible only
//! after storage accepts the batch.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entry::{Entry, EntryData};
use crate::storage::{DocumentHistoryRow, DocumentRow, EntryRow, MemoRow};
use crate::task::{ConversationRow, Submission, TaskRecord};
use crate::{CommitError, Ownership};

/// The assigned monotonically increasing commit sequence for one storage.
pub type Seq = u64;

/// Collected writes of one commit; handed to the storage backend as a unit.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommitBatch {
    pub conversations: Vec<ConversationRow>,
    pub entries: Vec<EntryRow>,
    pub doc_inits: Vec<DocumentRow>,
    pub doc_sets: Vec<DocumentRow>,
    pub doc_history: Vec<DocumentHistoryRow>,
    pub tasks: Vec<TaskRecord>,
    pub submissions: Vec<Submission>,
    pub memos: Vec<MemoRow>,
}

impl CommitBatch {
    pub fn is_empty(&self) -> bool {
        self.conversations.is_empty()
            && self.entries.is_empty()
            && self.doc_inits.is_empty()
            && self.doc_sets.is_empty()
            && self.tasks.is_empty()
            && self.submissions.is_empty()
            && self.memos.is_empty()
    }
}

/// Builder handed to commit closures. IDs are allocated here; sequence numbers
/// are assigned by the backend.
pub struct Tx {
    batch: CommitBatch,
    now: i64,
    doc_versions: Vec<(String, String, u64)>, // (conversation, kind) → next version, filled by the harness
}

impl Tx {
    pub fn new(now: i64) -> Self {
        Self {
            batch: CommitBatch::default(),
            now,
            doc_versions: Vec::new(),
        }
    }

    pub fn now(&self) -> i64 {
        self.now
    }

    pub fn create_conversation(&mut self, id: impl Into<String>, ownership: Ownership) -> String {
        let id = id.into();
        self.batch.conversations.push(ConversationRow {
            id: id.clone(),
            ownership,
            created_at: self.now,
        });
        id
    }

    /// Append an entry to a conversation; returns the entry id.
    pub fn entry(&mut self, conversation_id: &str, kind: &str, data: EntryData) -> String {
        let entry = Entry::new(kind, data, self.now);
        let id = entry.id.clone();
        self.batch.entries.push(EntryRow {
            seq: 0,
            idx: self.batch.entries.len() as u32,
            conversation_id: conversation_id.to_string(),
            entry,
        });
        id
    }

    /// Create a document at its initial value.
    pub fn doc_init(&mut self, conversation_id: &str, kind: &str, data: Value) {
        self.batch.doc_inits.push(DocumentRow {
            conversation_id: conversation_id.to_string(),
            kind: kind.to_string(),
            version: 1,
            history_mode: crate::storage::HistoryMode::Latest,
            data,
        });
    }

    /// Overwrite a document. The harness fills the next version and history
    /// rows based on the kind's [`DocSpec`].
    pub fn doc_set(&mut self, conversation_id: &str, kind: &str, data: Value) {
        self.doc_versions.push((
            conversation_id.to_string(),
            kind.to_string(),
            u64::MAX, // resolved by the harness at commit time
        ));
        self.batch.doc_sets.push(DocumentRow {
            conversation_id: conversation_id.to_string(),
            kind: kind.to_string(),
            version: 0,
            history_mode: crate::storage::HistoryMode::Latest,
            data,
        });
    }

    pub fn upsert_task(&mut self, task: TaskRecord) {
        self.batch.tasks.push(task);
    }

    pub fn upsert_submission(&mut self, submission: Submission) {
        self.batch.submissions.push(submission);
    }

    /// Save a memo — first committed value wins; later writes of the same
    /// (task, key) are ignored by storage.
    pub fn memo(&mut self, task_id: &str, key: &str, value: Value) {
        self.batch.memos.push(MemoRow {
            task_id: task_id.to_string(),
            key: key.to_string(),
            value,
        });
    }

    pub fn into_batch(self) -> Result<CommitBatch, CommitError> {
        Ok(self.batch)
    }

    /// (internal) Pending doc version resolutions set by the harness.
    pub(crate) fn pending_doc_versions(&self) -> &[(String, String, u64)] {
        &self.doc_versions
    }

    pub(crate) fn batch_mut(&mut self) -> &mut CommitBatch {
        &mut self.batch
    }
}

pub type CommitBuild = Box<dyn FnOnce(&mut Tx) -> Result<(), CommitError> + Send>;

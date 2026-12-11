use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entry::{Entry, EntryData};
use crate::storage::{DocumentHistoryRow, DocumentRow, EntryRow, MemoRow};
use crate::task::{ConversationRow, Submission, TaskRecord};
use crate::{CommitError, Ownership};

pub type Seq = u64;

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
            && self.doc_history.is_empty()
            && self.tasks.is_empty()
            && self.submissions.is_empty()
            && self.memos.is_empty()
    }
}

pub struct Tx {
    batch: CommitBatch,
    now: i64,
    doc_versions: Vec<(String, String, u64)>,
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

    pub fn doc_init(&mut self, conversation_id: &str, kind: &str, data: Value) {
        self.batch.doc_inits.push(DocumentRow {
            conversation_id: conversation_id.to_string(),
            kind: kind.to_string(),
            version: 1,
            history_mode: crate::storage::HistoryMode::Latest,
            data,
        });
    }

    pub fn doc_set(&mut self, conversation_id: &str, kind: &str, data: Value) {
        self.doc_versions.push((
            conversation_id.to_string(),
            kind.to_string(),
            u64::MAX,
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

    pub(crate) fn pending_doc_versions(&self) -> &[(String, String, u64)] {
        &self.doc_versions
    }

    pub(crate) fn batch_mut(&mut self) -> &mut CommitBatch {
        &mut self.batch
    }
}

pub type CommitBuild = Box<dyn FnOnce(&mut Tx) -> Result<(), CommitError> + Send>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_only_batch_is_not_empty() {
        let mut batch = CommitBatch::default();
        assert!(batch.is_empty());

        batch.doc_history.push(DocumentHistoryRow {
            conversation_id: "conversation-1".into(),
            kind: "rewindable_doc".into(),
            version: 2,
            seq: 7,
            data: serde_json::json!({"version": 2}),
        });
        assert!(
            !batch.is_empty(),
            "a rewindable document history row is a real write"
        );
    }
}

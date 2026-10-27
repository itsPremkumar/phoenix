//! Recovery: bringing interrupted subagent runs back after a restart.
//!
//! The platform document requires persisted recovery for child runs: *parent
//! run, child run, assigned bot, ancestry, checkpoint, event sequence, budget
//! and final result stored through run/task/subagent repositories*. This module
//! is the subagent half: it finds resumable records in the store, classifies
//! them, and hands them back to the runtime for requeue.
//!
//! The default policy is deliberate:
//!
//! - A run in `running`, `ready`, `routed`, `authorized` or `verifying` when the
//!   process died is **interrupted**: it is resumable, because its work was
//!   real and its record is consistent.
//! - A run in `completed`, `failed`, `cancelled` or `paused` is **waiting**:
//!   someone may still want to resume it, but startup does not requeue it
//!   unasked.
//! - A `closed` run is history; recovery never touches it.
//! - Depth-zero roots are requeued first, children after their parents: a child
//!   whose parent is still interrupted inherits the parent's new attempt rather
//!   than racing it.

use async_trait::async_trait;
use phoenix_core::RunId;
use serde::{Deserialize, Serialize};

use crate::error::SubagentResult;
use crate::state::SubagentState;
use crate::store::SubagentRunStore;

/// One run recovery picked up at startup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveredRun {
    pub run_id: String,
    /// `interrupted` for runs that were live when the process died (requeued
    /// automatically), `waiting` for finished-but-resumable runs (requeued only
    /// when asked).
    pub kind: RecoveredKind,
    pub state: SubagentState,
    pub parent_run_id: Option<String>,
    /// Whether the run may requeue now: interrupted roots and interrupted
    /// children whose parents are not themselves interrupted.
    pub requeue: bool,
}

/// The two classes recovery distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveredKind {
    Interrupted,
    Waiting,
}

/// The recovery port.
#[async_trait]
pub trait SubagentRecovery: Send + Sync {
    /// Survey the store and classify every recoverable run.
    async fn survey(&self) -> SubagentResult<Vec<RecoveredRun>>;

    /// The recovery's stable short name.
    fn recovery_name(&self) -> &str {
        "recovery"
    }
}

/// The store-backed recovery: the default implementation.
pub struct StoreRecovery {
    store: std::sync::Arc<dyn SubagentRunStore>,
}

impl StoreRecovery {
    /// Recovery over one store.
    pub fn new(store: std::sync::Arc<dyn SubagentRunStore>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl SubagentRecovery for StoreRecovery {
    async fn survey(&self) -> SubagentResult<Vec<RecoveredRun>> {
        let live = self.store.list_live(1_000).await?;
        let resumable = self.store.list_resumable(1_000).await?;

        let interrupted_ids: Vec<String> =
            live.iter().map(|record| record.run_id.clone()).collect();
        let mut recovered: Vec<RecoveredRun> = Vec::with_capacity(live.len() + resumable.len());

        // Roots first, then children whose parents are not themselves pending —
        // the child inherits the parent's requeued attempt instead of racing it.
        for record in &live {
            let parent_pending = record
                .parent_run_id
                .as_deref()
                .map(|parent| interrupted_ids.iter().any(|id| id == parent))
                .unwrap_or(false);
            recovered.push(RecoveredRun {
                run_id: record.run_id.clone(),
                kind: RecoveredKind::Interrupted,
                state: record.state,
                parent_run_id: record.parent_run_id.clone(),
                requeue: !parent_pending,
            });
        }
        for record in &resumable {
            recovered.push(RecoveredRun {
                run_id: record.run_id.clone(),
                kind: RecoveredKind::Waiting,
                state: record.state,
                parent_run_id: record.parent_run_id.clone(),
                requeue: false,
            });
        }
        Ok(recovered)
    }

    fn recovery_name(&self) -> &str {
        "store"
    }
}

/// The id recovery uses to synthesize requeue attempts.
pub fn fresh_run_id() -> RunId {
    RunId::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::Budget;
    use crate::lineage::Lineage;
    use crate::store::InMemorySubagentStore;
    use std::sync::Arc;

    fn record(run_id: &str, owner: &str, state: SubagentState) -> crate::store::SubagentRunRecord {
        let mut record = crate::store::SubagentRunRecord::new(
            &RunId::new(),
            Lineage::root(&RunId::new()),
            owner,
            "goal",
            "delegate",
            Budget::default(),
        );
        record.run_id = run_id.to_string();
        record.state = state;
        record
    }

    #[tokio::test]
    async fn interrupted_roots_requeue_before_their_children() {
        let store = Arc::new(InMemorySubagentStore::new());
        let mut root = record("root", "owner", SubagentState::Running);
        store.create(root.clone()).await.unwrap();

        let mut child = record("child", "owner", SubagentState::Ready);
        child.parent_run_id = Some("root".into());
        child.lineage.parent_run_id = Some("root".into());
        child.lineage.depth = 1;
        store.create(child).await.unwrap();

        let mut grandchild = record("grandchild", "owner", SubagentState::Running);
        grandchild.parent_run_id = Some("child".into());
        grandchild.lineage.parent_run_id = Some("child".into());
        grandchild.lineage.depth = 2;
        store.create(grandchild).await.unwrap();

        let recovery = StoreRecovery::new(store.clone());
        let survey = recovery.survey().await.unwrap();
        assert_eq!(survey.len(), 3);

        let root_entry = survey.iter().find(|r| r.run_id == "root").unwrap();
        assert_eq!(root_entry.kind, RecoveredKind::Interrupted);
        assert!(root_entry.requeue, "a root with no pending parent requeues");

        let child_entry = survey.iter().find(|r| r.run_id == "child").unwrap();
        assert!(
            !child_entry.requeue,
            "a child of an interrupted parent waits for the parent"
        );

        let grandchild_entry = survey
            .iter()
            .find(|r| r.run_id == "grandchild")
            .unwrap();
        assert!(!grandchild_entry.requeue);
    }

    #[tokio::test]
    async fn finished_runs_wait_and_closed_runs_are_invisible() {
        let store = Arc::new(InMemorySubagentStore::new());
        let mut finished = record("done", "owner", SubagentState::Completed);
        store.create(finished.clone()).await.unwrap();
        let mut paused = record("parked", "owner", SubagentState::Paused);
        paused.attempts = 2;
        store.create(paused).await.unwrap();
        let mut closed = record("gone", "owner", SubagentState::Completed);
        closed.state = SubagentState::Running;
        store.create(closed).await.unwrap();
        store
            .transition("gone", SubagentState::Closed, None)
            .await
            .unwrap();

        let survey = StoreRecovery::new(store).survey().await.unwrap();
        assert_eq!(survey.len(), 2, "closed runs are not recoverable");
        assert!(survey
            .iter()
            .all(|entry| entry.kind == RecoveredKind::Waiting && !entry.requeue));

        let _ = finished;
    }
}

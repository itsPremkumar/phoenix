//! The durable run store: the subagent domain's port over SurrealDB.
//!
//! The platform document fixes one authority per durable fact: subagent runs
//! live in the primary database as *subagent parent-child run and result*
//! entities, next to runs, tasks and swarms — never in a side database a plugin
//! owns. This crate owns the **contract** ([`SubagentRunStore`]) and an
//! in-memory implementation for tests and non-durable modes; the SurrealDB
//! adapter lives behind the `surreal` feature ([`crate::surreal_store`]) and the
//! CLI composition selects which one the runtime gets.
//!
//! Records are owner-scoped from birth: every method that lists takes the
//! records' stored owner into account, and the scoped view
//! ([`SubagentRunStore::scoped_to`]) hides every other owner's rows — owner
//! isolation is a store invariant, not a caller habit.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::RunId;
use serde::{Deserialize, Serialize};

use crate::budget::Budget;
use crate::error::{SubagentError, SubagentResult};
use crate::lineage::Lineage;
use crate::state::SubagentState;

/// The stored outcome of a finished run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StoredResult {
    pub answer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structured: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_report: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub usage: crate::spawn::Usage,
    pub truncated: bool,
}

impl StoredResult {
    /// The stored form of a [`crate::spawn::ChildResult`].
    pub fn from_result(result: &crate::spawn::ChildResult) -> Self {
        Self {
            answer: result.answer.clone(),
            structured: result.structured.clone(),
            route_report: result.route_report.clone(),
            worktree: result.worktree.clone(),
            group: result.group.clone(),
            usage: result.usage.clone(),
            truncated: result.truncated,
        }
    }

    /// The collected [`crate::spawn::ChildResult`] for the run.
    pub fn to_result(&self, run_id: &str) -> crate::spawn::ChildResult {
        crate::spawn::ChildResult {
            run_id: run_id.to_string(),
            answer: self.answer.clone(),
            structured: self.structured.clone(),
            route_report: self.route_report.clone(),
            worktree: self.worktree.clone(),
            usage: self.usage.clone(),
            group: self.group.clone(),
            truncated: self.truncated,
        }
    }
}

/// One durable subagent run record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentRunRecord {
    pub run_id: String,
    pub parent_run_id: Option<String>,
    /// The conversation thread the run belongs to, when the caller had one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    /// The owner scope the run is visible in.
    pub owner: String,
    pub goal: String,
    #[serde(default)]
    pub context: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub strategy: String,
    pub state: SubagentState,
    pub budget: Budget,
    pub lineage: Lineage,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<StoredResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The verification verdict, when the run was verified.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<crate::verifier::Verdict>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, serde_json::Value>,
    /// How many times the run was resumed.
    #[serde(default)]
    pub attempts: u32,
    /// The validated request the run spawned from, kept verbatim so a resume
    /// replays the same work rather than a reconstruction of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn_request: Option<crate::spawn::SpawnRequest>,
}

impl SubagentRunRecord {
    /// A fresh record for a validated spawn.
    pub fn new(
        run_id: &RunId,
        lineage: Lineage,
        owner: impl Into<String>,
        goal: impl Into<String>,
        strategy: impl Into<String>,
        budget: Budget,
    ) -> Self {
        let now = Utc::now();
        Self {
            run_id: run_id.to_string(),
            parent_run_id: lineage.parent_run_id.clone(),
            thread_id: None,
            owner: owner.into(),
            goal: goal.into(),
            context: String::new(),
            preset: None,
            role: None,
            strategy: strategy.into(),
            state: SubagentState::Created,
            budget,
            lineage,
            created_at: now,
            updated_at: now,
            result: None,
            error: None,
            verdict: None,
            metadata: BTreeMap::new(),
            attempts: 1,
            spawn_request: None,
        }
    }
}

/// The durable subagent store. All methods are owner-isolating: a scoped view
/// sees only its owner's rows.
#[async_trait]
pub trait SubagentRunStore: Send + Sync {
    /// Persist a new record. A duplicate run id is a store error.
    async fn create(&self, record: SubagentRunRecord) -> SubagentResult<()>;

    /// Move a run to the next state, stamping the update time and the terminal
    /// error when one is given. An illegal transition is refused by the store,
    /// mirroring the in-memory state machine.
    async fn transition(
        &self,
        run_id: &str,
        next: SubagentState,
        error: Option<&str>,
    ) -> SubagentResult<SubagentRunRecord>;

    /// Persist the final result and move the run to `completed` in one write.
    async fn complete(
        &self,
        run_id: &str,
        result: StoredResult,
        verdict: Option<crate::verifier::Verdict>,
    ) -> SubagentResult<SubagentRunRecord>;

    /// The run record, if the owner may see it.
    async fn get(&self, run_id: &str) -> SubagentResult<Option<SubagentRunRecord>>;

    /// The direct children of a run, oldest first.
    async fn list_children(
        &self,
        parent_run_id: &str,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>>;

    /// Every record currently holding budget slots, newest first.
    async fn list_live(&self, limit: usize) -> SubagentResult<Vec<SubagentRunRecord>>;

    /// Every resumable record (finished or stopped, not closed), newest first.
    async fn list_resumable(&self, limit: usize) -> SubagentResult<Vec<SubagentRunRecord>>;

    /// Every record of one owner, newest first.
    async fn list_by_owner(
        &self,
        owner: &str,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>>;

    /// How many records of one owner hold budget slots.
    async fn count_live(&self) -> SubagentResult<usize>;

    /// Increment the resume counter and stamp the update time.
    async fn record_resume(&self, run_id: &str) -> SubagentResult<SubagentRunRecord>;

    /// Attach metadata to a run without touching its state.
    async fn merge_metadata(
        &self,
        run_id: &str,
        metadata: BTreeMap<String, serde_json::Value>,
    ) -> SubagentResult<SubagentRunRecord>;

    /// The owner-scoped view of this store: the same backend, every read and
    /// write restricted to records whose owner matches.
    fn scoped_to(&self, owner: &str) -> Arc<dyn SubagentRunStore>;
}

/// The in-memory store: tests, tools and non-durable modes. A scoped view
/// shares the same backing records as its wide parent and filters by owner, so
/// scoping is a visibility boundary, never a second copy of the data.
#[derive(Default)]
pub struct InMemorySubagentStore {
    records: Arc<RwLock<BTreeMap<String, SubagentRunRecord>>>,
    scope: Option<String>,
}

impl InMemorySubagentStore {
    /// A store that sees every owner.
    pub fn new() -> Self {
        Self::default()
    }

    /// A store scoped to one owner from birth.
    pub fn scoped(owner: impl Into<String>) -> Self {
        Self {
            records: Arc::default(),
            scope: Some(owner.into()),
        }
    }

    fn visible(&self, record: &SubagentRunRecord) -> bool {
        match self.scope.as_deref() {
            Some(owner) => record.owner == owner,
            None => true,
        }
    }
}

#[async_trait]
impl SubagentRunStore for InMemorySubagentStore {
    async fn create(&self, record: SubagentRunRecord) -> SubagentResult<()> {
        let mut records = self
            .records
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if records.contains_key(&record.run_id) {
            return Err(SubagentError::Store(format!(
                "run {} already exists",
                record.run_id
            )));
        }
        if !self.visible(&record) {
            return Err(SubagentError::Store(format!(
                "owner '{}' does not match this store's scope",
                record.owner
            )));
        }
        records.insert(record.run_id.clone(), record);
        Ok(())
    }

    async fn transition(
        &self,
        run_id: &str,
        next: SubagentState,
        error: Option<&str>,
    ) -> SubagentResult<SubagentRunRecord> {
        let mut records = self.records.write().unwrap_or_else(|e| e.into_inner());
        let record = records
            .get_mut(run_id)
            .ok_or_else(|| SubagentError::Store(format!("run {run_id} was not found")))?;
        if !self.visible(record) {
            return Err(SubagentError::Store(format!(
                "run {run_id} is not visible in this scope"
            )));
        }
        let next = record.state.transition(next)?;
        record.state = next;
        record.error = error.map(str::to_string);
        record.updated_at = Utc::now();
        Ok(record.clone())
    }

    async fn complete(
        &self,
        run_id: &str,
        result: StoredResult,
        verdict: Option<crate::verifier::Verdict>,
    ) -> SubagentResult<SubagentRunRecord> {
        let mut records = self
            .records
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let record = records
            .get_mut(run_id)
            .ok_or_else(|| SubagentError::Store(format!("run {run_id} was not found")))?;
        if !self.visible(record) {
            return Err(SubagentError::Store(format!(
                "run {run_id} is not visible in this scope"
            )));
        }
        record.state = record.state.transition(SubagentState::Completed)?;
        record.error = None;
        record.result = Some(result);
        record.verdict = verdict;
        record.updated_at = Utc::now();
        Ok(record.clone())
    }

    async fn get(&self, run_id: &str) -> SubagentResult<Option<SubagentRunRecord>> {
        let records = self
            .records
            .read()
            .unwrap_or_else(|error| error.into_inner());
        Ok(records
            .get(run_id)
            .filter(|record| self.visible(record))
            .cloned())
    }

    async fn list_children(
        &self,
        parent_run_id: &str,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>> {
        let records = self
            .records
            .read()
            .unwrap_or_else(|error| error.into_inner());
        let mut children: Vec<SubagentRunRecord> = records
            .values()
            .filter(|record| {
                self.visible(record) && record.parent_run_id.as_deref() == Some(parent_run_id)
            })
            .cloned()
            .collect();
        children.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        children.truncate(limit);
        Ok(children)
    }

    async fn list_live(&self, limit: usize) -> SubagentResult<Vec<SubagentRunRecord>> {
        let records = self
            .records
            .read()
            .unwrap_or_else(|error| error.into_inner());
        let mut live: Vec<SubagentRunRecord> = records
            .values()
            .filter(|record| self.visible(record) && record.state.holds_budget())
            .cloned()
            .collect();
        live.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        live.truncate(limit);
        Ok(live)
    }

    async fn list_resumable(&self, limit: usize) -> SubagentResult<Vec<SubagentRunRecord>> {
        let records = self
            .records
            .read()
            .unwrap_or_else(|error| error.into_inner());
        let mut resumable: Vec<SubagentRunRecord> = records
            .values()
            .filter(|record| self.visible(record) && record.state.is_resumable())
            .cloned()
            .collect();
        resumable.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        resumable.truncate(limit);
        Ok(resumable)
    }

    async fn list_by_owner(
        &self,
        owner: &str,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>> {
        let records = self
            .records
            .read()
            .unwrap_or_else(|error| error.into_inner());
        let mut owned: Vec<SubagentRunRecord> = records
            .values()
            .filter(|record| self.visible(record) && record.owner == owner)
            .cloned()
            .collect();
        owned.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        owned.truncate(limit);
        Ok(owned)
    }

    async fn count_live(&self) -> SubagentResult<usize> {
        let records = self
            .records
            .read()
            .unwrap_or_else(|error| error.into_inner());
        Ok(records
            .values()
            .filter(|record| self.visible(record) && record.state.holds_budget())
            .count())
    }

    async fn record_resume(&self, run_id: &str) -> SubagentResult<SubagentRunRecord> {
        let mut records = self
            .records
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let record = records
            .get_mut(run_id)
            .ok_or_else(|| SubagentError::Store(format!("run {run_id} was not found")))?;
        if !self.visible(record) {
            return Err(SubagentError::Store(format!(
                "run {run_id} is not visible in this scope"
            )));
        }
        record.attempts = record.attempts.saturating_add(1);
        record.updated_at = Utc::now();
        Ok(record.clone())
    }

    async fn merge_metadata(
        &self,
        run_id: &str,
        metadata: BTreeMap<String, serde_json::Value>,
    ) -> SubagentResult<SubagentRunRecord> {
        let mut records = self
            .records
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let record = records
            .get_mut(run_id)
            .ok_or_else(|| SubagentError::Store(format!("run {run_id} was not found")))?;
        if !self.visible(record) {
            return Err(SubagentError::Store(format!(
                "run {run_id} is not visible in this scope"
            )));
        }
        record.metadata.extend(metadata);
        record.updated_at = Utc::now();
        Ok(record.clone())
    }

    fn scoped_to(&self, owner: &str) -> Arc<dyn SubagentRunStore> {
        // The scoped view shares the same backing records; only its
        // visibility filter changes. Never a second copy of the data.
        Arc::new(InMemorySubagentStore {
            records: Arc::clone(&self.records),
            scope: Some(owner.to_string()),
        })
    }
}

impl SubagentRunRecord {
    /// Test helper: rename a record's id before creating it.
    #[doc(hidden)]
    pub fn with_id(mut self, run_id: impl Into<String>) -> Self {
        self.run_id = run_id.into();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::SubagentState;

    fn record(run_id: &str, owner: &str) -> SubagentRunRecord {
        SubagentRunRecord {
            run_id: run_id.to_string(),
            parent_run_id: None,
            thread_id: None,
            owner: owner.to_string(),
            goal: "test the store".into(),
            context: String::new(),
            preset: None,
            role: None,
            strategy: "delegate".into(),
            state: SubagentState::Created,
            budget: Budget::default(),
            lineage: crate::lineage::Lineage::root(&RunId::new()),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            result: None,
            error: None,
            verdict: None,
            metadata: BTreeMap::new(),
            attempts: 1,
            spawn_request: None,
        }
    }

    #[tokio::test]
    async fn records_are_created_transitioned_and_completed() {
        let store = InMemorySubagentStore::new();
        store.create(record("r1", "owner-a")).await.unwrap();

        store
            .transition("r1", SubagentState::Routed, None)
            .await
            .unwrap();
        for state in [
            SubagentState::Authorized,
            SubagentState::Ready,
            SubagentState::Running,
        ] {
            store.transition("r1", state, None).await.unwrap();
        }

        let result = store
            .complete(
                "r1",
                StoredResult {
                    answer: "done".into(),
                    structured: None,
                    route_report: None,
                    worktree: None,
                    group: None,
                    usage: Default::default(),
                    truncated: false,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(result.state, SubagentState::Completed);
        assert_eq!(result.result.as_ref().unwrap().answer, "done");

        // An illegal transition is refused by the store itself.
        let error = store
            .transition("r1", SubagentState::Running, None)
            .await
            .expect_err("completed refuses running");
        assert!(
            matches!(error, SubagentError::IllegalTransition { .. }),
            "{error}"
        );
    }

    #[tokio::test]
    async fn duplicate_ids_and_missing_runs_are_named_errors() {
        let store = InMemorySubagentStore::new();
        store.create(record("r1", "owner-a")).await.unwrap();
        let error = store
            .create(record("r1", "owner-a"))
            .await
            .expect_err("duplicates are refused");
        assert!(error.to_string().contains("already exists"), "{error}");
        let error = store
            .transition("missing", SubagentState::Running, None)
            .await
            .expect_err("missing runs are refused");
        assert!(error.to_string().contains("was not found"), "{error}");
    }

    #[tokio::test]
    async fn scoping_hides_other_owners() {
        let store = InMemorySubagentStore::new();
        store.create(record("mine", "owner-a")).await.unwrap();
        store.create(record("theirs", "owner-b")).await.unwrap();

        let scoped = store.scoped_to("owner-a");
        assert!(scoped.get("mine").await.unwrap().is_some());
        assert!(scoped.get("theirs").await.unwrap().is_none());
        assert_eq!(scoped.list_by_owner("owner-a", 10).await.unwrap().len(), 1);

        // The wide store still sees both; both records hold budget slots
        // because a created run reserves one before it executes.
        assert_eq!(store.list_by_owner("owner-a", 10).await.unwrap().len(), 1);
        assert_eq!(store.count_live().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn listings_answer_children_live_and_resumable() {
        let store = InMemorySubagentStore::new();
        store.create(record("parent", "owner-a")).await.unwrap();
        let mut child = record("child", "owner-a");
        child.parent_run_id = Some("parent".into());
        child.lineage.parent_run_id = Some("parent".into());
        child.state = SubagentState::Running;
        store.create(child).await.unwrap();

        assert_eq!(store.list_children("parent", 10).await.unwrap().len(), 1);
        // Both records hold budget slots: the created parent and the running child.
        assert_eq!(store.count_live().await.unwrap(), 2);
        assert!(store
            .list_live(10)
            .await
            .unwrap()
            .iter()
            .any(|record| record.run_id == "child"));

        store
            .transition("child", SubagentState::Failed, Some("boom"))
            .await
            .unwrap();
        let resumed = store.record_resume("child").await.unwrap();
        assert_eq!(resumed.attempts, 2);
        assert!(store.list_resumable(10).await.unwrap()[0].run_id == "child");

        let merged = store
            .merge_metadata(
                "child",
                BTreeMap::from([("k".into(), serde_json::json!(1))]),
            )
            .await
            .unwrap();
        assert_eq!(merged.metadata["k"], serde_json::json!(1));
    }
}

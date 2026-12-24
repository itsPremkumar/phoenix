//! Wire-only checkpoint adapters and the workflow store's durable projection.
//!
//! Persistence owns only the workflow checkpoint DTO, the tagged `CheckpointRow`
//! adapter and the runtime keys/queries. The git-artifact checkpoint store is
//! owned by `phoenix-storage-artifacts`; this module aliases the real type
//! rather than mirroring it. Canonical contracts stay in their owning crates.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::RwLock;

use phoenix_surreal_engine::{value, SurrealEngine, LOCAL_OWNER_SCOPE};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

/// Rows per keyset page when the checkpoint projection is rebuilt.
const CHECKPOINT_LOAD_PAGE_SIZE: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowCheckpoint {
    pub checkpoint_id: String,
    pub run_id: String,
    pub completed_step_ids: Vec<String>,
    pub pending_step_ids: Vec<String>,
    pub step_outputs: HashMap<String, Value>,
    pub context_snapshot_ref: Option<String>,
    pub consumed_budget_usd: f64,
    pub created_at: DateTime<Utc>,
}

/// Distinct family names for the two checkpoint concepts. Artifact (git)
/// checkpoints own commits and refs; workflow checkpoints own step progress.
/// Keeping the names distinct prevents a caller from projecting one into the
/// other store.
///
/// This alias names this crate's own workflow store; the DDL and runtime
/// queries below are unchanged.
pub type WorkflowCheckpointStore = CheckpointStore;

/// The git-artifact checkpoint family. This resolves to the real store type
/// owned by `phoenix-storage-artifacts` (`CheckpointStore` in its `checkpoint`
/// module); it is not a local mirror or a marker. The DDL and runtime behaviour
/// here are untouched.
pub type GitCheckpointStore = phoenix_storage_artifacts::checkpoint::CheckpointStore;

/// Legacy marker for the git-artifact checkpoint family, retained for source
/// compatibility. `GitCheckpointStore` now aliases the real artifact store, so
/// new code should use that alias instead.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GitCheckpointFamily;

/// Tag carried by the unified checkpoint row contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointKind {
    Git,
    Workflow,
}

/// Canonical, tagged checkpoint row DTO: `{key, owner_id, sequence, payload,
/// at, kind}`. The `SurrealDB` storage row below keeps its historical field
/// names (`record_id`, `run_id`, `payload`, `created_at`); this DTO is the
/// stable conversion surface shared by the two checkpoint families and does
/// not change any query or write performed by the stores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointRow {
    pub key: String,
    pub owner_id: String,
    pub sequence: u64,
    pub payload: String,
    pub at: String,
    pub kind: CheckpointKind,
}

impl CheckpointRow {
    /// Owner-scoped key derivation shared with `WorkflowCheckpointStore`.
    #[must_use]
    pub fn workflow_key(owner_id: &str, run_id: &str) -> String {
        format!("{owner_id}::{run_id}")
    }
}

/// Build a workflow-family DTO from an owner and its checkpoint. The payload
/// is the JSON of the checkpoint, so the conversion is lossless in both
/// directions (see `TryFrom<&CheckpointRow>`).
impl From<(&str, &WorkflowCheckpoint)> for CheckpointRow {
    fn from((owner_id, checkpoint): (&str, &WorkflowCheckpoint)) -> Self {
        let sequence = checkpoint
            .checkpoint_id
            .rsplit('-')
            .next()
            .and_then(|suffix| suffix.parse::<u64>().ok())
            .unwrap_or(0);
        Self {
            key: Self::workflow_key(owner_id, &checkpoint.run_id),
            owner_id: owner_id.to_string(),
            sequence,
            payload: serde_json::to_string(checkpoint).unwrap_or_default(),
            at: checkpoint.created_at.to_rfc3339(),
            kind: CheckpointKind::Workflow,
        }
    }
}

/// Build a git-family DTO from explicit row parts. Git checkpoints do not use
/// the workflow sequence, so their sequence is zero unless supplied by the
/// caller.
impl From<(String, String, String, String)> for CheckpointRow {
    fn from((owner_id, key, at, payload): (String, String, String, String)) -> Self {
        Self {
            key,
            owner_id,
            sequence: 0,
            payload,
            at,
            kind: CheckpointKind::Git,
        }
    }
}

impl TryFrom<&CheckpointRow> for WorkflowCheckpoint {
    type Error = String;

    fn try_from(row: &CheckpointRow) -> Result<Self, Self::Error> {
        if row.kind != CheckpointKind::Workflow {
            return Err(format!(
                "checkpoint row `{}` is a {} checkpoint, not a workflow checkpoint",
                row.key,
                row.kind.as_str()
            ));
        }
        serde_json::from_str(&row.payload)
            .map_err(|error| format!("cannot decode checkpoint {}: {error}", row.key))
    }
}

impl CheckpointKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CheckpointKind::Git => "git",
            CheckpointKind::Workflow => "workflow",
        }
    }
}

#[derive(Clone, SurrealValue)]
struct WorkflowCheckpointRow {
    id: RecordId,
    record_id: String,
    owner_id: String,
    run_id: String,
    payload: String,
    created_at: Datetime,
}

/// The durability half of an in-memory projection. It owns the engine handle,
/// the owner scope and the per-store key derivation, but never the projected
/// state, so each store keeps its own lock and concurrency semantics.
///
/// `persist_first` / `persist_then` enforce the historical ordering: the
/// durable row is written before the caller is allowed to touch its in-memory
/// projection. With no engine the persist step is a no-op and only the
/// projection runs, matching the old in-memory-only behaviour.
/// Key derivation callback shared by durable projections.
type DeriveKey<T> = Arc<dyn Fn(&str, &T) -> String + Send + Sync>;

#[derive(Clone)]
pub(crate) struct DurableProjection<T> {
    engine: Option<SurrealEngine>,
    owner_id: String,
    derive_key: DeriveKey<T>,
}

impl<T> DurableProjection<T> {
    pub(crate) fn new(
        engine: Option<SurrealEngine>,
        owner_id: impl Into<String>,
        derive_key: impl Fn(&str, &T) -> String + Send + Sync + 'static,
    ) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
            derive_key: Arc::new(derive_key),
        }
    }

    pub(crate) fn engine(&self) -> Option<&SurrealEngine> {
        self.engine.as_ref()
    }

    pub(crate) fn owner_id(&self) -> &str {
        &self.owner_id
    }

    pub(crate) fn derive_key(&self, value: &T) -> String {
        (self.derive_key)(&self.owner_id, value)
    }

    /// Persist first; the caller updates its projection only after this
    /// returns `Ok`. A persistence error leaves the projection untouched.
    pub(crate) async fn persist_first<F, Fut>(&self, value: &T, persist: F) -> Result<(), String>
    where
        F: FnOnce(SurrealEngine, String) -> Fut,
        Fut: Future<Output = Result<(), String>>,
    {
        if let Some(engine) = self.engine.clone() {
            let key = self.derive_key(value);
            persist(engine, key).await?;
        }
        Ok(())
    }

    /// Persist first, then run the caller's projection closure.
    pub(crate) async fn persist_then<F, Fut, P, PFut>(
        &self,
        value: &T,
        persist: F,
        project: P,
    ) -> Result<(), String>
    where
        F: FnOnce(SurrealEngine, String) -> Fut,
        Fut: Future<Output = Result<(), String>>,
        P: FnOnce() -> PFut,
        PFut: Future<Output = ()>,
    {
        self.persist_first(value, persist).await?;
        project().await;
        Ok(())
    }
}

/// In-memory checkpoints are a projection of `persistence_checkpoint` in
/// `SurrealDB`. When no engine is supplied the store stays in-memory (the
/// historical behaviour); `load()` hydrates the projection at startup.
#[derive(Clone)]
pub struct CheckpointStore {
    durable: DurableProjection<WorkflowCheckpoint>,
    checkpoints: Arc<RwLock<HashMap<String, WorkflowCheckpoint>>>,
}

impl std::fmt::Debug for CheckpointStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CheckpointStore")
            .field("owner_id", &self.durable.owner_id())
            .finish_non_exhaustive()
    }
}

impl Default for CheckpointStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CheckpointStore {
    #[must_use]
    pub fn new() -> Self {
        Self::with_owner(None, LOCAL_OWNER_SCOPE)
    }

    pub fn with_engine(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self::with_owner(Some(engine), owner_id)
    }

    fn with_owner(engine: Option<SurrealEngine>, owner_id: impl Into<String>) -> Self {
        Self {
            durable: DurableProjection::new(
                engine,
                owner_id,
                |owner_id: &str, checkpoint: &WorkflowCheckpoint| {
                    CheckpointRow::workflow_key(owner_id, &checkpoint.run_id)
                },
            ),
            checkpoints: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    fn row_id(&self, run_id: &str) -> String {
        CheckpointRow::workflow_key(self.durable.owner_id(), run_id)
    }

    /// One bounded keyset page of durable checkpoint rows ordered by `record_id`.
    ///
    /// `load` drains it so the projection is rebuilt from bounded statements
    /// while the public `load` result stays unchanged.
    async fn load_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
    ) -> std::result::Result<(Vec<WorkflowCheckpointRow>, Option<String>), String> {
        let Some(engine) = self.durable.engine() else {
            return Ok((Vec::new(), None));
        };
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement =
            String::from("SELECT * FROM persistence_checkpoint WHERE owner_id = $owner");
        let mut bindings = vec![
            ("owner", value(self.durable.owner_id())),
            ("limit", value(fetch as i64)),
        ];
        if let Some(cursor) = cursor {
            statement.push_str(" AND record_id > $cursor");
            bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows: Vec<WorkflowCheckpointRow> = engine
            .query_with(&statement, bindings)
            .await
            .map_err(|error| format!("cannot load checkpoints: {error}"))?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    /// Load every checkpoint owned by this store into the projection.
    pub async fn load(&self) -> std::result::Result<usize, String> {
        if self.durable.engine().is_none() {
            return Ok(0);
        }
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .load_page(cursor.as_deref(), CHECKPOINT_LOAD_PAGE_SIZE)
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let mut loaded = 0;
        let mut map = self.checkpoints.write().await;
        for row in rows {
            let checkpoint: WorkflowCheckpoint = serde_json::from_str(&row.payload)
                .map_err(|error| format!("cannot decode checkpoint {}: {error}", row.record_id))?;
            map.insert(checkpoint.run_id.clone(), checkpoint);
            loaded += 1;
        }
        Ok(loaded)
    }

    /// Persist first; only then update the projection. An error is returned
    /// so callers that must not lose work can surface it.
    ///
    /// # Errors
    ///
    /// Returns an error when the checkpoint cannot be encoded, its timestamp is
    /// invalid, or the durable write fails.
    pub async fn try_save_checkpoint(&self, checkpoint: WorkflowCheckpoint) -> Result<(), String> {
        let payload = serde_json::to_string(&checkpoint)
            .map_err(|error| format!("cannot encode checkpoint: {error}"))?;
        let created_at: Datetime = checkpoint
            .created_at
            .to_rfc3339()
            .parse()
            .map_err(|error| format!("invalid checkpoint timestamp: {error}"))?;
        let owner_id = self.durable.owner_id().to_string();
        let row = WorkflowCheckpointRow {
            id: RecordId::new(
                "persistence_checkpoint",
                self.row_id(&checkpoint.run_id).as_str(),
            ),
            record_id: self.row_id(&checkpoint.run_id),
            owner_id,
            run_id: checkpoint.run_id.clone(),
            payload,
            created_at,
        };
        let projected = checkpoint.clone();
        let checkpoints = Arc::clone(&self.checkpoints);
        self.durable
            .persist_then(
                &checkpoint,
                move |engine, key| {
                    let mut row = row;
                    async move {
                        row.id = RecordId::new("persistence_checkpoint", key.as_str());
                        row.record_id = key;
                        let persisted: Option<WorkflowCheckpointRow> = engine
                            .db()
                            .upsert(row.id.clone())
                            .content(row)
                            .await
                            .map_err(|error| format!("cannot persist checkpoint: {error}"))?;
                        drop(persisted);
                        Ok(())
                    }
                },
                move || {
                    let checkpoints = Arc::clone(&checkpoints);
                    async move {
                        checkpoints
                            .write()
                            .await
                            .insert(projected.run_id.clone(), projected);
                    }
                },
            )
            .await
    }

    pub async fn save_checkpoint(&self, checkpoint: WorkflowCheckpoint) {
        if let Err(error) = self.try_save_checkpoint(checkpoint).await {
            tracing::warn!(%error, "checkpoint could not be persisted");
        }
    }

    pub async fn get_latest_checkpoint(&self, run_id: &str) -> Option<WorkflowCheckpoint> {
        let map = self.checkpoints.read().await;
        map.get(run_id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::TypeId;

    fn checkpoint(run_id: &str) -> WorkflowCheckpoint {
        WorkflowCheckpoint {
            checkpoint_id: "cp-1".into(),
            run_id: run_id.into(),
            completed_step_ids: vec!["a".into()],
            pending_step_ids: vec!["b".into()],
            step_outputs: HashMap::new(),
            context_snapshot_ref: None,
            consumed_budget_usd: 0.5,
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn in_memory_store_keeps_the_historical_projection() {
        let store = CheckpointStore::new();
        store.save_checkpoint(checkpoint("run-1")).await;
        assert_eq!(
            store
                .get_latest_checkpoint("run-1")
                .await
                .expect("checkpoint present")
                .checkpoint_id,
            "cp-1"
        );
        assert_eq!(store.load().await.expect("no engine is a no-op"), 0);
    }

    #[tokio::test]
    async fn durable_store_survives_a_new_projection() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("engine opens with the durability migration");
        let write = CheckpointStore::with_engine(engine.clone(), "owner-a");
        write
            .try_save_checkpoint(checkpoint("run-durable"))
            .await
            .expect("checkpoint persists");
        let read = CheckpointStore::with_engine(engine, "owner-a");
        assert_eq!(read.load().await.expect("load succeeds"), 1);
        assert!(read.get_latest_checkpoint("run-durable").await.is_some());

        let other = CheckpointStore::with_engine(
            SurrealEngine::open_isolated().await.expect("second engine"),
            "owner-a",
        );
        assert_eq!(other.load().await.expect("empty store loads"), 0);
    }

    /// Task 10: `load` used to read every durable checkpoint in one SELECT. 120
    /// rows at page size 50 must take exactly three bounded pages, every row
    /// once, and the full `load` must still return all of them.
    #[tokio::test]
    async fn checkpoint_load_is_paged_and_walks_every_row_once() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("engine opens with the durability migration");
        let write = CheckpointStore::with_engine(engine.clone(), "owner-a");
        for n in 0..120 {
            write
                .try_save_checkpoint(checkpoint(&format!("run-{n:03}")))
                .await
                .expect("checkpoint persists");
        }

        let read = CheckpointStore::with_engine(engine, "owner-a");
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = read
                .load_page(cursor.as_deref(), 50)
                .await
                .expect("page loads");
            assert!(page.len() <= 50, "page {pages} exceeded the 50-row limit");
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.record_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "120 rows at 50 per page is exactly three pages");
        assert_eq!(seen.len(), 120);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 120, "no row is returned by two pages");
        assert_eq!(read.load().await.expect("full load"), 120);
    }

    #[test]
    fn tagged_row_conversion_is_lossless_and_keeps_the_family_tag() {
        let cp = checkpoint("run-1");
        let row = CheckpointRow::from(("owner-a", &cp));
        assert_eq!(row.kind, CheckpointKind::Workflow);
        assert_eq!(row.key, "owner-a::run-1");
        assert_eq!(row.owner_id, "owner-a");
        assert_eq!(row.sequence, 1, "cp-1 carries sequence 1");
        assert_eq!(row.at, cp.created_at.to_rfc3339());

        assert_eq!(
            serde_json::to_value(&row)
                .unwrap()
                .get("kind")
                .and_then(|kind| kind.as_str()),
            Some("workflow")
        );
        let restored = WorkflowCheckpoint::try_from(&row).expect("workflow row decodes");
        assert_eq!(restored.checkpoint_id, cp.checkpoint_id);
        assert_eq!(restored.run_id, cp.run_id);
        assert_eq!(restored.consumed_budget_usd, cp.consumed_budget_usd);
        assert_eq!(
            serde_json::to_value(&restored).expect("restored JSON"),
            serde_json::to_value(&cp).expect("original JSON"),
            "the tagged row conversion must be lossless"
        );

        let git = CheckpointRow::from((
            "owner-a".into(),
            "owner-a::sha-1".into(),
            "2026-01-01T00:00:00Z".into(),
            "{}".into(),
        ));
        assert_eq!(git.kind, CheckpointKind::Git);
        assert_eq!(
            serde_json::to_value(&git)
                .unwrap()
                .get("kind")
                .and_then(|kind| kind.as_str()),
            Some("git")
        );
        assert!(
            WorkflowCheckpoint::try_from(&git).is_err(),
            "a git row must not be read as a workflow checkpoint"
        );
    }

    #[test]
    fn aliases_resolve_to_the_real_checkpoint_store_types() {
        // These assignments only typecheck when each alias resolves to exactly
        // the named concrete store type, not to a local stand-in.
        let git: Option<GitCheckpointStore> = None;
        let real_git: Option<phoenix_storage_artifacts::checkpoint::CheckpointStore> = git;
        assert!(
            real_git.is_none(),
            "placeholder resolves to the artifact store"
        );
        let workflow: Option<WorkflowCheckpointStore> = None;
        let real_workflow: Option<CheckpointStore> = workflow;
        assert!(
            real_workflow.is_none(),
            "placeholder resolves to the workflow store"
        );

        assert_eq!(
            TypeId::of::<GitCheckpointStore>(),
            TypeId::of::<phoenix_storage_artifacts::checkpoint::CheckpointStore>()
        );
        assert_eq!(
            TypeId::of::<WorkflowCheckpointStore>(),
            TypeId::of::<CheckpointStore>()
        );
        assert_ne!(
            TypeId::of::<GitCheckpointStore>(),
            TypeId::of::<WorkflowCheckpointStore>(),
            "the two checkpoint families must stay distinct"
        );
    }

    #[tokio::test]
    async fn durable_projection_derives_owner_keys_and_persists_before_projecting() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let projection = DurableProjection::<WorkflowCheckpoint>::new(
            Some(engine),
            "owner-a",
            |owner_id: &str, cp: &WorkflowCheckpoint| {
                CheckpointRow::workflow_key(owner_id, &cp.run_id)
            },
        );
        let cp = checkpoint("run-1");
        assert_eq!(projection.derive_key(&cp), "owner-a::run-1");

        let mut projected = false;
        let result = projection
            .persist_then(
                &cp,
                |_engine, key| async move {
                    assert_eq!(key, "owner-a::run-1");
                    Ok(())
                },
                || {
                    projected = true;
                    async {}
                },
            )
            .await;
        assert!(result.is_ok());
        assert!(projected, "projection runs only after a successful persist");
    }

    #[tokio::test]
    async fn durable_projection_never_projects_a_failed_persist() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let projection = DurableProjection::<WorkflowCheckpoint>::new(
            Some(engine),
            "owner-b",
            |owner_id: &str, cp: &WorkflowCheckpoint| {
                CheckpointRow::workflow_key(owner_id, &cp.run_id)
            },
        );
        let mut projected = false;
        let result = projection
            .persist_then(
                &checkpoint("run-2"),
                |_engine, _key| async { Err("durable write failed".into()) },
                || {
                    projected = true;
                    async {}
                },
            )
            .await;
        assert_eq!(result, Err("durable write failed".into()));
        assert!(
            !projected,
            "a failed durable write must not touch the projection"
        );
    }
}

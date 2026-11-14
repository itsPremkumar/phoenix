//! Workspace persistence.
//!
//! A workspace snapshot is one JSON document per company, stored in the primary
//! datastore's key/value area - the same area the cognitive plan mode already
//! uses. No new table and no second store: the durable source of truth stays
//! SurrealDB, and this crate owns only the document shape.
//!
//! Saves are best effort and asynchronous. A failed save never turns a completed
//! board mutation into an error; it is logged and the next mutation retries. A
//! restore reads the index, then each company document.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_company::CompanySpec;
use phoenix_kanban::KanbanBoard;
use serde::{Deserialize, Serialize};

use crate::automation::AutomationRuleSet;
use crate::policy::{CompanyPolicy, Member};
use crate::{Bot, CompanyRoom, CompanyWorkspace, Project, WorkspaceError, WorkspaceState};

/// The key holding the newline-separated company ids.
pub const INDEX_KEY: &str = "company.workspace:index";
/// The key prefix for one company snapshot.
pub const SNAPSHOT_PREFIX: &str = "company.workspace:";
/// Snapshot format version.
pub const SNAPSHOT_VERSION: u32 = 1;

/// One company's complete workspace state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    /// Format version.
    #[serde(default = "snapshot_version")]
    pub version: u32,
    /// The company aggregate.
    pub company: CompanySpec,
    /// Roster.
    #[serde(default)]
    pub bots: Vec<Bot>,
    /// Projects.
    #[serde(default)]
    pub projects: Vec<Project>,
    /// Board.
    pub board: KanbanBoard,
    /// Rooms.
    #[serde(default)]
    pub rooms: Vec<CompanyRoom>,
    /// Policy.
    #[serde(default)]
    pub policy: CompanyPolicy,
    /// Automation rules.
    #[serde(default)]
    pub rules: AutomationRuleSet,
    /// Members.
    #[serde(default)]
    pub members: Vec<Member>,
    /// WIP limits.
    #[serde(default)]
    pub wip: BTreeMap<String, usize>,
}

fn snapshot_version() -> u32 {
    SNAPSHOT_VERSION
}

/// Where snapshots live.
#[async_trait]
pub trait SnapshotStore: Send + Sync {
    /// Write one document.
    async fn put(&self, key: &str, value: &str) -> Result<(), String>;
    /// Read one document.
    async fn get(&self, key: &str) -> Result<Option<String>, String>;
    /// Remove one document. Returns whether a document was removed. A store
    /// that cannot delete keeps the document; callers treat a kept snapshot as
    /// a stale record a restore may still load.
    async fn delete(&self, _key: &str) -> Result<bool, String> {
        Ok(false)
    }
}

/// The primary datastore adapter.
pub struct KvSnapshotStore {
    store: phoenix_storage_surrealdb::Store,
}

impl KvSnapshotStore {
    /// Wrap the host store.
    pub fn new(store: phoenix_storage_surrealdb::Store) -> Self {
        Self { store }
    }
}

#[async_trait]
impl SnapshotStore for KvSnapshotStore {
    async fn put(&self, key: &str, value: &str) -> Result<(), String> {
        self.store
            .kv_set(key, value)
            .await
            .map_err(|error| error.to_string())
    }

    async fn get(&self, key: &str) -> Result<Option<String>, String> {
        self.store
            .kv_get(key)
            .await
            .map_err(|error| error.to_string())
    }

    async fn delete(&self, key: &str) -> Result<bool, String> {
        self.store
            .kv_del(key)
            .await
            .map_err(|error| error.to_string())
    }
}

/// An in-memory snapshot store for tests and demos.
#[derive(Debug, Default)]
pub struct MemorySnapshotStore {
    documents: std::sync::Mutex<BTreeMap<String, String>>,
}

impl MemorySnapshotStore {
    /// Build an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many documents are held.
    pub fn len(&self) -> usize {
        self.documents
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[async_trait]
impl SnapshotStore for MemorySnapshotStore {
    async fn put(&self, key: &str, value: &str) -> Result<(), String> {
        self.documents
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key.to_string(), value.to_string());
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self
            .documents
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(key)
            .cloned())
    }
}

impl CompanyWorkspace {
    fn snapshot_write_lock(&self) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(&self.snapshot_writes)
    }

    /// Attach a durable snapshot store.
    pub fn attach_store(&self, store: Arc<dyn SnapshotStore>) {
        *self
            .snapshots
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(store);
    }

    /// Whether a store is attached.
    pub fn has_store(&self) -> bool {
        self.snapshots
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some()
    }

    fn store(&self) -> Option<Arc<dyn SnapshotStore>> {
        self.snapshots
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Build one company snapshot from the current state.
    pub fn snapshot(&self, company_id: &str) -> Result<WorkspaceSnapshot, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let company = state
            .companies
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        Ok(WorkspaceSnapshot {
            version: SNAPSHOT_VERSION,
            company,
            bots: state.bots.get(company_id).cloned().unwrap_or_default(),
            projects: state.projects.get(company_id).cloned().unwrap_or_default(),
            board: state
                .boards
                .get(company_id)
                .cloned()
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?,
            rooms: state.rooms.get(company_id).cloned().unwrap_or_default(),
            policy: state.policies.get(company_id).cloned().unwrap_or_default(),
            rules: state
                .automation
                .get(company_id)
                .cloned()
                .unwrap_or_else(AutomationRuleSet::shipped),
            members: state.members.get(company_id).cloned().unwrap_or_default(),
            wip: state.wip.get(company_id).cloned().unwrap_or_default(),
        })
    }

    /// Write one snapshot now.
    pub async fn save_now(&self, company_id: &str) -> Result<(), WorkspaceError> {
        let Some(store) = self.store() else {
            return Ok(());
        };
        let lock = self.snapshot_write_lock();
        let _guard = lock.lock().await;
        let snapshot = self.snapshot(company_id)?;
        let value = serde_json::to_string(&snapshot)
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        put_with_retry(&store, &format!("{SNAPSHOT_PREFIX}{company_id}"), &value)
            .await
            .map_err(WorkspaceError::Storage)
    }

    /// Record one company id in the index, idempotently.
    pub async fn register_in_index(&self, company_id: &str) -> Result<(), WorkspaceError> {
        let Some(store) = self.store() else {
            return Ok(());
        };
        let lock = self.snapshot_write_lock();
        let _guard = lock.lock().await;
        let mut ids: Vec<String> = store
            .get(INDEX_KEY)
            .await
            .map_err(WorkspaceError::Storage)?
            .map(|raw| {
                raw.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if !ids.iter().any(|id| id == company_id) {
            ids.push(company_id.to_string());
            put_with_retry(&store, INDEX_KEY, &ids.join("\n"))
                .await
                .map_err(WorkspaceError::Storage)?;
        }
        Ok(())
    }

    /// Forget one company's durable snapshot and index entry.
    ///
    /// A deleted company must not come back on the next restart, so its
    /// snapshot document and its index line go with it.
    pub async fn forget_company(&self, company_id: &str) -> Result<(), WorkspaceError> {
        let Some(store) = self.store() else {
            return Ok(());
        };
        let lock = self.snapshot_write_lock();
        let _guard = lock.lock().await;
        let deleted = store
            .delete(&format!("{SNAPSHOT_PREFIX}{company_id}"))
            .await
            .map_err(WorkspaceError::Storage)?;
        if !deleted {
            tracing::warn!(company = company_id, "workspace snapshot to forget was absent");
        }
        if let Some(raw) = store
            .get(INDEX_KEY)
            .await
            .map_err(WorkspaceError::Storage)?
        {
            let remaining: Vec<&str> = raw
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && *line != company_id)
                .collect();
            put_with_retry(&store, INDEX_KEY, &remaining.join("\n"))
                .await
                .map_err(WorkspaceError::Storage)?;
        }
        Ok(())
    }

    /// Persist after a mutation, without blocking the caller.
    pub(crate) fn autosave(&self, company_id: &str) {
        let Some(store) = self.store() else {
            return;
        };
        let key = format!("{SNAPSHOT_PREFIX}{company_id}");
        let company_id = company_id.to_string();
        let state = Arc::clone(&self.state);
        let lock = self.snapshot_write_lock();
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        tokio::spawn(async move {
            let _guard = lock.lock().await;
            let snapshot = {
                let state = state.lock().unwrap_or_else(|error| error.into_inner());
                snapshot_from_state(&state, &company_id)
            };
            let value = match snapshot.and_then(|snapshot| {
                serde_json::to_string(&snapshot)
                    .map_err(|error| WorkspaceError::Storage(error.to_string()))
            }) {
                Ok(value) => value,
                Err(error) => {
                    tracing::warn!(%error, "workspace snapshot could not be prepared");
                    return;
                }
            };
            if let Err(error) = put_with_retry(&store, &key, &value).await {
                tracing::warn!(%error, "workspace snapshot save failed");
            }
        });
    }

    /// Load every company snapshot the index names.
    pub async fn restore(&self) -> Result<usize, WorkspaceError> {
        let Some(store) = self.store() else {
            return Ok(0);
        };
        let Some(raw) = store
            .get(INDEX_KEY)
            .await
            .map_err(WorkspaceError::Storage)?
        else {
            return Ok(0);
        };
        let mut loaded = 0usize;
        for id in raw.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let Some(text) = store
                .get(&format!("{SNAPSHOT_PREFIX}{id}"))
                .await
                .map_err(WorkspaceError::Storage)?
            else {
                continue;
            };
            let snapshot: WorkspaceSnapshot = match serde_json::from_str(&text) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    tracing::warn!(%error, company = id, "skipping an unreadable snapshot");
                    continue;
                }
            };
            self.install(snapshot).await?;
            loaded += 1;
        }
        Ok(loaded)
    }

    /// Put one snapshot into the live state and the company repository.
    pub async fn install(&self, mut snapshot: WorkspaceSnapshot) -> Result<(), WorkspaceError> {
        if snapshot.version > SNAPSHOT_VERSION {
            return Err(WorkspaceError::Invalid(format!(
                "snapshot version {} is newer than {SNAPSHOT_VERSION}",
                snapshot.version
            )));
        }
        // Older workspace snapshots listed bots in group rooms but omitted the
        // operator. Migrate those rooms on restore so sender membership checks
        // do not lock operators out of existing conversations. Direct rooms keep
        // their explicit two-person membership unchanged.
        for entry in &mut snapshot.rooms {
            if entry.room.category.as_deref() != Some("direct") {
                entry.room.add_member(crate::HUMAN);
            }
        }
        let company_id = snapshot.company.company_id.clone();
        self.repository
            .save_company(&snapshot.company)
            .await
            .map_err(crate::storage)?;
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state
                .companies
                .insert(company_id.clone(), snapshot.company.clone());
            state.boards.insert(company_id.clone(), snapshot.board);
            state.bots.insert(company_id.clone(), snapshot.bots);
            state.projects.insert(company_id.clone(), snapshot.projects);
            state.rooms.insert(company_id.clone(), snapshot.rooms);
            state.policies.insert(company_id.clone(), snapshot.policy);
            state.automation.insert(company_id.clone(), snapshot.rules);
            state.members.insert(company_id.clone(), snapshot.members);
            state.wip.insert(company_id.clone(), snapshot.wip);
        }
        // A restored company's employees are bot profiles: the ones that have no
        // profile yet get one, so the roster and the Bots view are the same
        // bots.
        self.ensure_profiles(&company_id).await?;
        self.sync_projects_with_store(&company_id).await?;
        self.sync_board_with_store(&company_id).await?;
        self.sync_rooms_with_store(&company_id).await?;
        // And the links are kept, so the next restore does not have to make
        // them again.
        self.save_now(&company_id).await?;
        Ok(())
    }
}

fn snapshot_from_state(
    state: &WorkspaceState,
    company_id: &str,
) -> Result<WorkspaceSnapshot, WorkspaceError> {
    let company = state
        .companies
        .get(company_id)
        .cloned()
        .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
    Ok(WorkspaceSnapshot {
        version: SNAPSHOT_VERSION,
        company,
        bots: state.bots.get(company_id).cloned().unwrap_or_default(),
        projects: state.projects.get(company_id).cloned().unwrap_or_default(),
        board: state
            .boards
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?,
        rooms: state.rooms.get(company_id).cloned().unwrap_or_default(),
        policy: state.policies.get(company_id).cloned().unwrap_or_default(),
        rules: state
            .automation
            .get(company_id)
            .cloned()
            .unwrap_or_else(AutomationRuleSet::shipped),
        members: state.members.get(company_id).cloned().unwrap_or_default(),
        wip: state.wip.get(company_id).cloned().unwrap_or_default(),
    })
}

async fn put_with_retry(
    store: &Arc<dyn SnapshotStore>,
    key: &str,
    value: &str,
) -> Result<(), String> {
    const RETRY_DELAYS_MS: [u64; 3] = [10, 25, 50];
    for attempt in 0..=RETRY_DELAYS_MS.len() {
        match store.put(key, value).await {
            Ok(()) => return Ok(()),
            Err(error)
                if attempt < RETRY_DELAYS_MS.len()
                    && error.contains("Transaction write conflict") =>
            {
                tokio::time::sleep(std::time::Duration::from_millis(RETRY_DELAYS_MS[attempt]))
                    .await;
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("the retry loop always returns on its final attempt")
}

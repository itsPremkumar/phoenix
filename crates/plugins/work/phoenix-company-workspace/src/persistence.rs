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
use crate::{Bot, CompanyRoom, CompanyWorkspace, Project, WorkspaceError};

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
            policy: state
                .policies
                .get(company_id)
                .cloned()
                .unwrap_or_default(),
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
        let snapshot = self.snapshot(company_id)?;
        let value = serde_json::to_string(&snapshot)
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        store
            .put(&format!("{SNAPSHOT_PREFIX}{company_id}"), &value)
            .await
            .map_err(WorkspaceError::Storage)
    }

    /// Record one company id in the index, idempotently.
    pub async fn register_in_index(&self, company_id: &str) -> Result<(), WorkspaceError> {
        let Some(store) = self.store() else {
            return Ok(());
        };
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
            store
                .put(INDEX_KEY, &ids.join("\n"))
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
        let Ok(snapshot) = self.snapshot(company_id) else {
            return;
        };
        let Ok(value) = serde_json::to_string(&snapshot) else {
            return;
        };
        let key = format!("{SNAPSHOT_PREFIX}{company_id}");
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        tokio::spawn(async move {
            if let Err(error) = store.put(&key, &value).await {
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
        for id in raw
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
        {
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
    pub async fn install(&self, snapshot: WorkspaceSnapshot) -> Result<(), WorkspaceError> {
        if snapshot.version > SNAPSHOT_VERSION {
            return Err(WorkspaceError::Invalid(format!(
                "snapshot version {} is newer than {SNAPSHOT_VERSION}",
                snapshot.version
            )));
        }
        let company_id = snapshot.company.company_id.clone();
        self.repository
            .save_company(&snapshot.company)
            .await
            .map_err(crate::storage)?;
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
        state.wip.insert(company_id, snapshot.wip);
        Ok(())
    }
}

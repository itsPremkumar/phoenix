use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_company::CompanySpec;
use phoenix_kanban::KanbanBoard;
use serde::{Deserialize, Serialize};

use crate::automation::AutomationRuleSet;
use crate::policy::{CompanyPolicy, Member};
use crate::{
    AuditEntry, Bot, CompanyRoom, CompanyWorkspace, Project, WorkspaceError, WorkspaceState,
};

pub const INDEX_KEY: &str = "company.workspace:index";
pub const SNAPSHOT_PREFIX: &str = "company.workspace:";
pub const SNAPSHOT_VERSION: u32 = 1;

/// Hard safety cap on the per-company audit ring. The audit log used to live
/// only in RAM and grow on every workspace action; over an unattended run it
/// was both unbounded and silently lost on restart. Keeping the newest
/// `MAX_AUDIT_ENTRIES` entries bounds memory and snapshot size while preserving
/// the most recent evidence.
pub const MAX_AUDIT_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    #[serde(default = "snapshot_version")]
    pub version: u32,
    pub company: CompanySpec,
    #[serde(default)]
    pub bots: Vec<Bot>,
    #[serde(default)]
    pub projects: Vec<Project>,
    pub board: KanbanBoard,
    #[serde(default)]
    pub rooms: Vec<CompanyRoom>,
    #[serde(default)]
    pub policy: CompanyPolicy,
    #[serde(default)]
    pub rules: AutomationRuleSet,
    #[serde(default)]
    pub members: Vec<Member>,
    #[serde(default)]
    pub wip: BTreeMap<String, usize>,
    /// Bounded audit history. `#[serde(default)]` keeps pre-existing snapshots
    /// readable; they simply have no recorded history until the next save.
    #[serde(default)]
    pub audit: Vec<AuditEntry>,
}

fn snapshot_version() -> u32 {
    SNAPSHOT_VERSION
}

/// Keep only the newest entries so the in-memory ring, its snapshot and the
/// serialized snapshot all share one bounded size.
fn bounded_audit(entries: Vec<AuditEntry>) -> Vec<AuditEntry> {
    if entries.len() > MAX_AUDIT_ENTRIES {
        entries[entries.len() - MAX_AUDIT_ENTRIES..].to_vec()
    } else {
        entries
    }
}

#[async_trait]
pub trait SnapshotStore: Send + Sync {
    async fn put(&self, key: &str, value: &str) -> Result<(), String>;
    async fn get(&self, key: &str) -> Result<Option<String>, String>;
    async fn delete(&self, _key: &str) -> Result<bool, String> {
        Ok(false)
    }
}

pub struct KvSnapshotStore {
    store: phoenix_storage_surrealdb::Store,
}

impl KvSnapshotStore {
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

#[derive(Debug, Default)]
pub struct MemorySnapshotStore {
    documents: std::sync::Mutex<BTreeMap<String, String>>,
}

impl MemorySnapshotStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.documents
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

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

    pub fn attach_store(&self, store: Arc<dyn SnapshotStore>) {
        *self
            .snapshots
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(store);
    }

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
            audit: bounded_audit(state.audit.get(company_id).cloned().unwrap_or_default()),
        })
    }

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

    pub async fn install(&self, mut snapshot: WorkspaceSnapshot) -> Result<(), WorkspaceError> {
        if snapshot.version > SNAPSHOT_VERSION {
            return Err(WorkspaceError::Invalid(format!(
                "snapshot version {} is newer than {SNAPSHOT_VERSION}",
                snapshot.version
            )));
        }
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
            state
                .audit
                .insert(company_id.clone(), bounded_audit(snapshot.audit));
        }
        self.ensure_profiles(&company_id).await?;
        self.sync_projects_with_store(&company_id).await?;
        self.sync_board_with_store(&company_id).await?;
        self.sync_rooms_with_store(&company_id).await?;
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
        audit: bounded_audit(state.audit.get(company_id).cloned().unwrap_or_default()),
    })
}

async fn put_with_retry(
    store: &Arc<dyn SnapshotStore>,
    key: &str,
    value: &str,
) -> Result<(), String> {
    const RETRY_DELAYS_MS: [u64; 3] = [10, 25, 50];
    let mut last_conflict = String::new();
    for attempt in 0..=RETRY_DELAYS_MS.len() {
        match store.put(key, value).await {
            Ok(()) => return Ok(()),
            Err(error)
                if attempt < RETRY_DELAYS_MS.len()
                    && error.contains("Transaction write conflict") =>
            {
                last_conflict = error;
                tokio::time::sleep(std::time::Duration::from_millis(RETRY_DELAYS_MS[attempt]))
                    .await;
            }
            // The final attempt must surface a conflict as an error, never panic
            // inside an unattended activation/restore path.
            Err(error) => return Err(error),
        }
    }
    Err(last_conflict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InMemoryCompanyRepository, ProvisionRequest};
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct AlwaysConflict {
        calls: AtomicUsize,
    }

    #[async_trait]
    impl SnapshotStore for AlwaysConflict {
        async fn put(&self, _key: &str, _value: &str) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err("Transaction write conflict".into())
        }

        async fn get(&self, _key: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
    }

    struct FailingStore;

    #[async_trait]
    impl SnapshotStore for FailingStore {
        async fn put(&self, _key: &str, _value: &str) -> Result<(), String> {
            Err("the store is down".into())
        }

        async fn get(&self, _key: &str) -> Result<Option<String>, String> {
            Err("the store is down".into())
        }
    }

    #[tokio::test]
    async fn a_store_read_failure_is_not_reported_as_an_empty_restore() {
        let workspace = CompanyWorkspace::new(Arc::new(InMemoryCompanyRepository::new()));
        workspace.attach_store(Arc::new(FailingStore));
        let error = workspace
            .restore()
            .await
            .expect_err("a failed index read must fail activation");
        assert!(
            error.to_string().contains("the store is down"),
            "the failure must be surfaced, not converted to an empty restore"
        );
    }

    #[tokio::test]
    async fn a_permanent_write_conflict_is_an_error_not_a_panic() {
        let store = Arc::new(AlwaysConflict::default());
        let store_dyn: Arc<dyn SnapshotStore> = store.clone();
        let error = put_with_retry(&store_dyn, "key", "value")
            .await
            .expect_err("a permanent conflict must surface as an error");
        assert!(error.contains("Transaction write conflict"));
        assert_eq!(store.calls.load(Ordering::SeqCst), 4);
    }

    fn provision_request() -> ProvisionRequest {
        ProvisionRequest {
            name: "QA Audit Workspace".into(),
            blueprint: "software_agency".into(),
            tagline: None,
            autonomy_tier: None,
        }
    }

    #[test]
    fn audit_history_is_bounded_to_the_newest_entries() {
        let entries: Vec<AuditEntry> = (0..MAX_AUDIT_ENTRIES + 5)
            .map(|index| AuditEntry {
                at: chrono::Utc::now(),
                actor: "qa".into(),
                action: "check".into(),
                subject: format!("entry-{index}"),
                detail: None,
            })
            .collect();
        let bounded = bounded_audit(entries);
        assert_eq!(bounded.len(), MAX_AUDIT_ENTRIES);
        assert_eq!(
            bounded.last().map(|entry| entry.subject.as_str()),
            Some("entry-10004")
        );
    }

    #[tokio::test]
    async fn audit_survives_a_snapshot_round_trip() {
        let snapshots = Arc::new(MemorySnapshotStore::new());
        let workspace = CompanyWorkspace::new(Arc::new(InMemoryCompanyRepository::new()));
        workspace.attach_store(snapshots.clone());
        let company = workspace.provision(provision_request()).await.unwrap();
        workspace.push_audit(&company.company_id, "qa", "check", "entry-1", None);
        let in_memory = workspace
            .audit_log(&company.company_id, MAX_AUDIT_ENTRIES)
            .unwrap();
        workspace.save_now(&company.company_id).await.unwrap();

        let restarted = CompanyWorkspace::new(Arc::new(InMemoryCompanyRepository::new()));
        restarted.attach_store(snapshots);
        assert_eq!(restarted.restore().await.unwrap(), 1);
        let restored = restarted
            .audit_log(&company.company_id, MAX_AUDIT_ENTRIES)
            .unwrap();
        assert_eq!(restored, in_memory, "audit history must survive a restart");
    }
}

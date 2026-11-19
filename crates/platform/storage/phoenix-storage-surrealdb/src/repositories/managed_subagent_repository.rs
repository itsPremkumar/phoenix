use crate::{ManagedSubagentRepository, ManagedSubagentRow};
use async_trait::async_trait;
use chrono::Utc;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{RecordId, RecordIdKey, SurrealValue};

use crate::{engine::value, SurrealCoreStore};

#[derive(Debug, Clone, SurrealValue)]
struct ManagedRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    subagent_id: Option<String>,
    name: String,
    role: String,
    objective: Option<String>,
    bot_name: Option<String>,
    parent_run_id: Option<String>,
    state: String,
    checkpoint: String,
    result: String,
    last_heartbeat_at: Option<String>,
    created_at: String,
    updated_at: Option<String>,
}

#[derive(Clone)]
pub struct SurrealManagedSubagentRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealManagedSubagentRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }
    fn id(key: &str) -> RecordId {
        RecordId::new("managed_subagent", RecordIdKey::String(key.to_owned()))
    }
    fn key(&self, name: &str) -> String {
        format!("{}:{name}", self.owner_id)
    }
    fn error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn row(record: ManagedRecord) -> ManagedSubagentRow {
        ManagedSubagentRow {
            id: record
                .subagent_id
                .unwrap_or_else(|| record.record_id.clone()),
            name: record.name,
            role: record.role,
            objective: record.objective,
            bot_name: record.bot_name,
            parent_run_id: record.parent_run_id,
            state: record.state,
            checkpoint: record.checkpoint,
            result: record.result,
            last_heartbeat_at: record.last_heartbeat_at,
            created_at: record.created_at,
            updated_at: record.updated_at,
        }
    }
    fn now() -> String {
        Utc::now().to_rfc3339()
    }
}

#[async_trait]
impl ManagedSubagentRepository for SurrealManagedSubagentRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ManagedSubagentRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }
    async fn upsert(&self, row: &ManagedSubagentRow) -> Result<()> {
        let key = self.key(&row.name);
        let now = Self::now();
        self.core.engine().execute_with(
            "UPSERT $id SET record_id = $rid, owner_id = $owner, subagent_id = $subagent_id, name = $name, role = $role, objective = $objective, bot_name = $bot, parent_run_id = $parent_run, state = $state, checkpoint = $checkpoint, result = $result, last_heartbeat_at = $heartbeat, created_at = created_at ?? $created, updated_at = IF created_at = NONE { $updated } ELSE { $now };",
            vec![("id", value(Self::id(&key))), ("rid", value(key)), ("owner", value(self.owner_id.clone())), ("subagent_id", value(row.id.clone())), ("name", value(row.name.clone())), ("role", value(row.role.clone())), ("objective", value(row.objective.clone())), ("bot", value(row.bot_name.clone())), ("parent_run", value(row.parent_run_id.clone())), ("state", value(row.state.clone())), ("checkpoint", value(row.checkpoint.clone())), ("result", value(row.result.clone())), ("heartbeat", value(row.last_heartbeat_at.clone())), ("created", value(row.created_at.clone())), ("updated", value(row.updated_at.clone())), ("now", value(now))],
        ).await.map_err(Self::error)
    }
    async fn get(&self, name: &str) -> Result<Option<ManagedSubagentRow>> {
        let rows: Vec<ManagedRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM managed_subagent WHERE owner_id = $owner AND name = $name LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("name", value(name.to_owned())),
                ],
            )
            .await
            .map_err(Self::error)?;
        Ok(rows.into_iter().next().map(Self::row))
    }
    async fn list(&self) -> Result<Vec<ManagedSubagentRow>> {
        let rows: Vec<ManagedRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM managed_subagent WHERE owner_id = $owner ORDER BY name ASC;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }
    async fn set_state(&self, name: &str, state: &str) -> Result<bool> {
        let rows: Vec<ManagedRecord> = self.core.engine().query_with("UPDATE managed_subagent SET state = $state, updated_at = $now WHERE owner_id = $owner AND name = $name RETURN AFTER;", vec![("owner", value(self.owner_id.clone())), ("name", value(name.to_owned())), ("state", value(state.to_owned())), ("now", value(Self::now()))]).await.map_err(Self::error)?;
        Ok(!rows.is_empty())
    }
    async fn set_checkpoint(&self, name: &str, checkpoint: &str) -> Result<bool> {
        let now = Self::now();
        let rows: Vec<ManagedRecord> = self.core.engine().query_with("UPDATE managed_subagent SET checkpoint = $checkpoint, last_heartbeat_at = $now, updated_at = $now WHERE owner_id = $owner AND name = $name RETURN AFTER;", vec![("owner", value(self.owner_id.clone())), ("name", value(name.to_owned())), ("checkpoint", value(checkpoint.to_owned())), ("now", value(now))]).await.map_err(Self::error)?;
        Ok(!rows.is_empty())
    }
    async fn set_result(&self, name: &str, result: &str) -> Result<bool> {
        let rows: Vec<ManagedRecord> = self.core.engine().query_with("UPDATE managed_subagent SET result = $result, state = 'completed', updated_at = $now WHERE owner_id = $owner AND name = $name RETURN AFTER;", vec![("owner", value(self.owner_id.clone())), ("name", value(name.to_owned())), ("result", value(result.to_owned())), ("now", value(Self::now()))]).await.map_err(Self::error)?;
        Ok(!rows.is_empty())
    }
}

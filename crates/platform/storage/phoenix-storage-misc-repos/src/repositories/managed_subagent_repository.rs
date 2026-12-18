use crate::{ManagedSubagentRepository, ManagedSubagentRow};
use async_trait::async_trait;
use chrono::Utc;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{RecordId, RecordIdKey, SurrealValue};

use crate::{
    engine::{value, Param},
    SurrealCoreStore,
};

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

/// Which identity a managed-subagent operation addresses.
///
/// The record key is owner+name, so an id-addressed operation filters the
/// canonical `subagent_id` column instead: a scan of one owner's small
/// subagent table, not a record lookup.
#[derive(Clone, Copy)]
enum SubagentKey<'a> {
    Name(&'a str),
    Id(&'a str),
}

impl SubagentKey<'_> {
    /// The owner-scoped filter fragment and the parameter it binds.
    fn filter(self) -> (&'static str, Param) {
        match self {
            Self::Name(name) => ("name = $key", ("key", value(name.to_owned()))),
            Self::Id(id) => ("subagent_id = $key", ("key", value(id.to_owned()))),
        }
    }
}

#[derive(Clone)]
pub struct SurrealManagedSubagentRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealManagedSubagentRepository {
    phoenix_storage_contracts::storage_repo_new!(core, SurrealCoreStore);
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
    async fn select(&self, key: SubagentKey<'_>) -> Result<Option<ManagedSubagentRow>> {
        let (filter, binding) = key.filter();
        let rows: Vec<ManagedRecord> = self
            .core
            .engine()
            .query_with(
                &format!(
                    "SELECT * FROM managed_subagent WHERE owner_id = $owner AND {filter} LIMIT 1;"
                ),
                vec![("owner", value(self.owner_id.clone())), binding],
            )
            .await
            .map_err(Self::error)?;
        Ok(rows.into_iter().next().map(Self::row))
    }
    async fn update(
        &self,
        key: SubagentKey<'_>,
        assignments: &str,
        params: Vec<Param>,
    ) -> Result<bool> {
        let (filter, binding) = key.filter();
        let mut bound = vec![
            ("owner", value(self.owner_id.clone())),
            ("now", value(Self::now())),
        ];
        bound.extend(params);
        bound.push(binding);
        let rows: Vec<ManagedRecord> = self
            .core
            .engine()
            .query_with(
                &format!(
                    "UPDATE managed_subagent SET {assignments}, updated_at = $now WHERE owner_id = $owner AND {filter} RETURN AFTER;"
                ),
                bound,
            )
            .await
            .map_err(Self::error)?;
        Ok(!rows.is_empty())
    }
    async fn set_state_keyed(&self, key: SubagentKey<'_>, state: &str) -> Result<bool> {
        self.update(key, "state = $state", vec![("state", value(state.to_owned()))])
            .await
    }
    async fn set_checkpoint_keyed(
        &self,
        key: SubagentKey<'_>,
        checkpoint: &str,
    ) -> Result<bool> {
        self.update(
            key,
            "checkpoint = $checkpoint, last_heartbeat_at = $now",
            vec![("checkpoint", value(checkpoint.to_owned()))],
        )
        .await
    }
    async fn set_result_keyed(&self, key: SubagentKey<'_>, result: &str) -> Result<bool> {
        self.update(
            key,
            "result = $result, state = 'completed'",
            vec![("result", value(result.to_owned()))],
        )
        .await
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
        self.select(SubagentKey::Name(name)).await
    }
    async fn get_by_id(&self, id: &str) -> Result<Option<ManagedSubagentRow>> {
        self.select(SubagentKey::Id(id)).await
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
        self.set_state_keyed(SubagentKey::Name(name), state).await
    }
    async fn set_state_by_id(&self, id: &str, state: &str) -> Result<bool> {
        self.set_state_keyed(SubagentKey::Id(id), state).await
    }
    async fn set_checkpoint(&self, name: &str, checkpoint: &str) -> Result<bool> {
        self.set_checkpoint_keyed(SubagentKey::Name(name), checkpoint)
            .await
    }
    async fn set_checkpoint_by_id(&self, id: &str, checkpoint: &str) -> Result<bool> {
        self.set_checkpoint_keyed(SubagentKey::Id(id), checkpoint)
            .await
    }
    async fn set_result(&self, name: &str, result: &str) -> Result<bool> {
        self.set_result_keyed(SubagentKey::Name(name), result).await
    }
    async fn set_result_by_id(&self, id: &str, result: &str) -> Result<bool> {
        self.set_result_keyed(SubagentKey::Id(id), result).await
    }
}

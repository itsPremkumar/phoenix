use crate::{ManagedSubagentRepository, ManagedSubagentRow};
use async_trait::async_trait;
use chrono::Utc;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{RecordId, RecordIdKey, SurrealValue};

use crate::{
    engine::{value, Param},
    SurrealCoreStore, SurrealError,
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

/// The name of a row that already holds a `subagent_id`.
#[derive(SurrealValue)]
struct IdHolder {
    name: String,
}

/// Outcome of one guarded upsert. Kept as a value inside the transaction so a
/// duplicate id becomes a typed conflict at the caller instead of a storage
/// error, and so a refused write rolls back without touching the first row.
enum UpsertOutcome {
    Written,
    IdConflict { holder: String },
}

fn query_error(error: impl std::fmt::Display) -> SurrealError {
    SurrealError::Query(error.to_string())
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
        self.update(
            key,
            "state = $state",
            vec![("state", value(state.to_owned()))],
        )
        .await
    }
    async fn set_checkpoint_keyed(&self, key: SubagentKey<'_>, checkpoint: &str) -> Result<bool> {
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
        let record = Self::id(&key);
        let now = Self::now();
        let owner = self.owner_id.clone();
        let subagent_id = row.id.clone();
        let name = row.name.clone();
        // The transaction closure must be 'static, so every field it reads is
        // cloned out of the borrowed row first (as id/name already were).
        let role = row.role.clone();
        let objective = row.objective.clone();
        let bot_name = row.bot_name.clone();
        let parent_run_id = row.parent_run_id.clone();
        let state = row.state.clone();
        let checkpoint = row.checkpoint.clone();
        let result = row.result.clone();
        let last_heartbeat_at = row.last_heartbeat_at.clone();
        let created_at = row.created_at.clone();
        let updated_at = row.updated_at.clone();
        // One transaction: the id-owner check and the write either both see a
        // consistent snapshot or the write conflicts and is retried/rolled
        // back by the engine. A read-then-write outside a transaction could
        // hand the same id to two names under concurrency.
        let outcome = self
            .core
            .engine()
            .transaction(move |tx| {
                Box::pin(async move {
                    let mut response = tx
                        .query(
                            "SELECT name FROM managed_subagent \
                             WHERE owner_id = $owner AND subagent_id = $subagent_id \
                             AND name != $name LIMIT 1;",
                        )
                        .bind(("owner", value(owner.clone())))
                        .bind(("subagent_id", value(subagent_id.clone())))
                        .bind(("name", value(name.clone())))
                        .await
                        .map_err(query_error)?
                        .check()
                        .map_err(query_error)?;
                    if let Some(holder) = response
                        .take::<Vec<IdHolder>>(0)
                        .map_err(query_error)?
                        .into_iter()
                        .next()
                    {
                        return Ok(UpsertOutcome::IdConflict {
                            holder: holder.name,
                        });
                    }
                    tx.query(
                        "UPSERT $id SET record_id = $rid, owner_id = $owner, subagent_id = $subagent_id, name = $name, role = $role, objective = $objective, bot_name = $bot, parent_run_id = $parent_run, state = $state, checkpoint = $checkpoint, result = $result, last_heartbeat_at = $heartbeat, created_at = created_at ?? $created, updated_at = IF created_at = NONE { $updated } ELSE { $now };",
                    )
                    .bind(("id", value(record)))
                    .bind(("rid", value(key)))
                    .bind(("owner", value(owner)))
                    .bind(("subagent_id", value(subagent_id)))
                    .bind(("name", value(name)))
                    .bind(("role", value(role)))
                    .bind(("objective", value(objective)))
                    .bind(("bot", value(bot_name)))
                    .bind(("parent_run", value(parent_run_id)))
                    .bind(("state", value(state)))
                    .bind(("checkpoint", value(checkpoint)))
                    .bind(("result", value(result)))
                    .bind(("heartbeat", value(last_heartbeat_at)))
                    .bind(("created", value(created_at)))
                    .bind(("updated", value(updated_at)))
                    .bind(("now", value(now)))
                    .await
                    .map_err(query_error)?
                    .check()
                    .map_err(query_error)?;
                    Ok(UpsertOutcome::Written)
                })
            })
            .await
            .map_err(Self::error)?;
        match outcome {
            UpsertOutcome::Written => Ok(()),
            UpsertOutcome::IdConflict { holder } => Err(PhoenixError::Conflict(format!(
                "managed subagent id '{}' already belongs to subagent '{holder}'; \
                 refusing to assign it to a second name '{}'",
                row.id, row.name
            ))),
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SurrealEngine;

    fn row(name: &str, id: &str) -> ManagedSubagentRow {
        ManagedSubagentRow {
            id: id.to_string(),
            name: name.to_string(),
            role: "worker".into(),
            objective: None,
            bot_name: None,
            parent_run_id: None,
            state: "running".into(),
            checkpoint: String::new(),
            result: String::new(),
            last_heartbeat_at: None,
            created_at: Utc::now().to_rfc3339(),
            updated_at: None,
        }
    }

    /// One `subagent_id` belongs to exactly one name: `get_by_id` is a
    /// `LIMIT 1`, so a second row with the same id would be silently
    /// unreachable. The upsert refuses the write and leaves the first row
    /// untouched instead of overwriting it.
    #[tokio::test]
    async fn a_subagent_id_cannot_be_upserted_under_a_second_name() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("an isolated external SurrealDB test store");
        let repository = SurrealManagedSubagentRepository::new(
            SurrealCoreStore::new(engine),
            "managed-subagent-owner",
        );

        repository
            .upsert(&row("first", "msub_shared"))
            .await
            .expect("the first name stores its id");

        let error = repository
            .upsert(&row("second", "msub_shared"))
            .await
            .expect_err("a second name cannot take the same id");
        assert!(matches!(error, PhoenixError::Conflict(_)), "{error}");

        let first = repository
            .get("first")
            .await
            .expect("the first row is readable")
            .expect("the first row still exists");
        assert_eq!(first.id, "msub_shared");
        assert_eq!(first.name, "first");
        assert!(
            repository
                .get("second")
                .await
                .expect("the second name is readable")
                .is_none(),
            "the refused upsert wrote nothing"
        );

        // Refreshing the same name with the same id is not a conflict.
        repository
            .upsert(&row("first", "msub_shared"))
            .await
            .expect("the owning name may refresh its own id");
    }
}

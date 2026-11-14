//! Bot model overrides and named routines on SurrealDB.

use crate::{engine::value, SurrealCoreStore};
use crate::{BotConfigRepository, BotModelConfigRow, BotRoutineRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{RecordId, RecordIdKey, SurrealValue};

#[derive(Debug, Clone, SurrealValue)]
struct ModelRecord {
    record_id: String,
    owner_id: String,
    bot_name: String,
    model: String,
    provider: Option<String>,
    params: String,
    updated_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct RoutineRecord {
    record_id: String,
    owner_id: String,
    id: String,
    bot_name: String,
    name: String,
    steps: String,
    trigger: String,
    state: String,
    runs: i64,
    created_at: String,
    updated_at: Option<String>,
}

#[derive(Clone)]
pub struct SurrealBotConfigRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealBotConfigRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }
    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, RecordIdKey::String(key.to_owned()))
    }
    fn key(&self, id: &str) -> String {
        format!("{}:{id}", self.owner_id)
    }
    fn err(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn routine(row: RoutineRecord) -> BotRoutineRow {
        BotRoutineRow {
            id: row.id,
            bot_name: row.bot_name,
            name: row.name,
            steps: row.steps,
            trigger: row.trigger,
            state: row.state,
            runs: row.runs,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[async_trait]
impl BotConfigRepository for SurrealBotConfigRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotConfigRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }
    async fn get_model_config(&self, bot_name: &str) -> Result<Option<BotModelConfigRow>> {
        let rows: Vec<ModelRecord> = self.core.engine().query_with("SELECT * FROM bot_model_config WHERE owner_id = $owner AND bot_name = $bot LIMIT 1;", vec![("owner", value(self.owner_id.clone())), ("bot", value(bot_name.to_owned()))]).await.map_err(Self::err)?;
        Ok(rows.into_iter().next().map(|row| BotModelConfigRow {
            bot_name: row.bot_name,
            model: row.model,
            provider: row.provider,
            params: row.params,
            updated_at: row.updated_at,
        }))
    }
    async fn set_model_config(&self, row: &BotModelConfigRow) -> Result<()> {
        let key = self.key(&row.bot_name);
        self.core.engine().execute_with("UPSERT $id SET record_id = $rid, owner_id = $owner, bot_name = $bot, model = $model, provider = $provider, params = $params, updated_at = $updated;", vec![("id", value(Self::id("bot_model_config", &key))), ("rid", value(key)), ("owner", value(self.owner_id.clone())), ("bot", value(row.bot_name.clone())), ("model", value(row.model.clone())), ("provider", value(row.provider.clone())), ("params", value(row.params.clone())), ("updated", value(row.updated_at.clone()))]).await.map_err(Self::err)
    }
    async fn delete_model_config(&self, bot_name: &str) -> Result<bool> {
        let rows: Vec<ModelRecord> = self.core.engine().query_with("DELETE bot_model_config WHERE owner_id = $owner AND bot_name = $bot RETURN BEFORE;", vec![("owner", value(self.owner_id.clone())), ("bot", value(bot_name.to_owned()))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
    async fn insert_routine(&self, row: &BotRoutineRow) -> Result<()> {
        let key = self.key(&row.id);
        self.core.engine().execute_with("CREATE $id CONTENT { record_id: $rid, owner_id: $owner, id: $routine_id, bot_name: $bot, name: $name, steps: $steps, trigger: $trigger, state: $state, runs: $runs, created_at: $created, updated_at: $updated };", vec![("id", value(Self::id("bot_routine", &key))), ("rid", value(key)), ("owner", value(self.owner_id.clone())), ("routine_id", value(row.id.clone())), ("bot", value(row.bot_name.clone())), ("name", value(row.name.clone())), ("steps", value(row.steps.clone())), ("trigger", value(row.trigger.clone())), ("state", value(row.state.clone())), ("runs", value(row.runs)), ("created", value(row.created_at.clone())), ("updated", value(row.updated_at.clone()))]).await.map_err(Self::err)
    }
    async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutineRow>> {
        let rows: Vec<RoutineRecord> = self.core.engine().query_with("SELECT * FROM bot_routine WHERE owner_id = $owner AND bot_name = $bot ORDER BY created_at ASC, record_id ASC;", vec![("owner", value(self.owner_id.clone())), ("bot", value(bot_name.to_owned()))]).await.map_err(Self::err)?;
        Ok(rows.into_iter().map(Self::routine).collect())
    }
    async fn mark_routine_run(&self, bot_name: &str, name: &str, ran_at: &str) -> Result<()> {
        self.core
            .engine()
            .execute_with(
                "UPDATE bot_routine SET runs += 1, updated_at = $ran_at WHERE owner_id = $owner AND bot_name = $bot AND name = $name;",
                vec![
                    ("ran_at", value(ran_at.to_string())),
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(bot_name.to_string())),
                    ("name", value(name.to_string())),
                ],
            )
            .await
            .map_err(Self::err)?;
        Ok(())
    }

    async fn delete_routine(&self, bot_name: &str, name: &str) -> Result<bool> {
        let rows: Vec<RoutineRecord> = self.core.engine().query_with("DELETE bot_routine WHERE owner_id = $owner AND bot_name = $bot AND name = $name RETURN BEFORE;", vec![("owner", value(self.owner_id.clone())), ("bot", value(bot_name.to_owned())), ("name", value(name.to_owned()))]).await.map_err(Self::err)?;
        Ok(!rows.is_empty())
    }
}

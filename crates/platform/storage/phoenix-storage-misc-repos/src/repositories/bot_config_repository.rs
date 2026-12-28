use crate::{engine::value, SurrealCoreStore};
use crate::{BotConfigRepository, BotModelConfigRow, BotRoutineRow, BotSettingsRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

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
    bot_name: String,
    name: String,
    steps: String,
    trigger: String,
    state: String,
    runs: i64,
    created_at: String,
    updated_at: Option<String>,
}
#[derive(Debug, Clone, SurrealValue)]
struct SettingsRecord {
    record_id: String,
    owner_id: String,
    bot_id: String,
    bot_name: String,
    section: String,
    value: surrealdb::types::Value,
    version: i64,
    updated_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealBotConfigRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealBotConfigRepository {
    phoenix_storage_contracts::storage_repo_new!(core, SurrealCoreStore);
    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, RecordIdKey::String(key.to_owned()))
    }
    fn key(&self, id: &str) -> String {
        format!("{}:{id}", self.owner_id)
    }
    fn err(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn routine(&self, row: RoutineRecord) -> BotRoutineRow {
        // `record_id` is `key(id)`; the id is the part after the owner prefix.
        let prefix = format!("{}:", self.owner_id);
        BotRoutineRow {
            id: row
                .record_id
                .strip_prefix(&prefix)
                .unwrap_or(&row.record_id)
                .to_string(),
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
    fn settings(row: SettingsRecord) -> BotSettingsRow {
        BotSettingsRow {
            bot_name: row.bot_name,
            bot_id: row.bot_id,
            section: row.section,
            value: row.value.into_json_value(),
            version: row.version,
            updated_at: row.updated_at.to_string(),
        }
    }
    fn settings_key(&self, bot_name: &str, section: &str) -> String {
        format!("{}:{bot_name}:{section}", self.owner_id)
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
        self.core.engine().execute_with("CREATE $id CONTENT { record_id: $rid, owner_id: $owner, bot_name: $bot, name: $name, steps: $steps, trigger: $trigger, state: $state, runs: $runs, created_at: $created, updated_at: $updated };", vec![("id", value(Self::id("bot_routine", &key))), ("rid", value(key)), ("owner", value(self.owner_id.clone())), ("bot", value(row.bot_name.clone())), ("name", value(row.name.clone())), ("steps", value(row.steps.clone())), ("trigger", value(row.trigger.clone())), ("state", value(row.state.clone())), ("runs", value(row.runs)), ("created", value(row.created_at.clone())), ("updated", value(row.updated_at.clone()))]).await.map_err(Self::err)
    }
    async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutineRow>> {
        let rows: Vec<RoutineRecord> = self.core.engine().query_with("SELECT * FROM bot_routine WHERE owner_id = $owner AND bot_name = $bot ORDER BY created_at ASC, record_id ASC;", vec![("owner", value(self.owner_id.clone())), ("bot", value(bot_name.to_owned()))]).await.map_err(Self::err)?;
        Ok(rows.into_iter().map(|row| self.routine(row)).collect())
    }
    async fn get_routine(&self, bot_name: &str, name: &str) -> Result<Option<BotRoutineRow>> {
        let rows: Vec<RoutineRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot_routine WHERE owner_id = $owner AND bot_name = $bot AND name = $name LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(bot_name.to_owned())),
                    ("name", value(name.to_owned())),
                ],
            )
            .await
            .map_err(Self::err)?;
        Ok(rows.into_iter().next().map(|row| self.routine(row)))
    }
    async fn update_routine(&self, row: &BotRoutineRow) -> Result<bool> {
        let rows: Vec<RoutineRecord> = self
            .core
            .engine()
            .query_with(
                "UPDATE bot_routine SET steps = $steps, trigger = $trigger, state = $state, updated_at = $updated WHERE owner_id = $owner AND bot_name = $bot AND name = $name RETURN AFTER;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(row.bot_name.clone())),
                    ("name", value(row.name.clone())),
                    ("steps", value(row.steps.clone())),
                    ("trigger", value(row.trigger.clone())),
                    ("state", value(row.state.clone())),
                    ("updated", value(row.updated_at.clone())),
                ],
            )
            .await
            .map_err(Self::err)?;
        Ok(!rows.is_empty())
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

    async fn list_bot_settings(&self, bot_name: &str) -> Result<Vec<BotSettingsRow>> {
        let rows: Vec<SettingsRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot_settings WHERE owner_id = $owner AND bot_name = $bot ORDER BY section ASC;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(bot_name.to_owned())),
                ],
            )
            .await
            .map_err(Self::err)?;
        Ok(rows.into_iter().map(Self::settings).collect())
    }

    async fn get_bot_setting(
        &self,
        bot_name: &str,
        section: &str,
    ) -> Result<Option<BotSettingsRow>> {
        let rows: Vec<SettingsRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot_settings WHERE owner_id = $owner AND bot_name = $bot AND section = $section LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(bot_name.to_owned())),
                    ("section", value(section.to_owned())),
                ],
            )
            .await
            .map_err(Self::err)?;
        Ok(rows.into_iter().next().map(Self::settings))
    }

    async fn put_bot_setting(
        &self,
        bot_name: &str,
        bot_id: &str,
        section: &str,
        section_value: &serde_json::Value,
        expected_version: Option<i64>,
    ) -> Result<BotSettingsRow> {
        let existing = self.get_bot_setting(bot_name, section).await?;
        let current = existing.as_ref().map(|row| row.version).unwrap_or(0);
        if let Some(expected) = expected_version {
            if expected != current {
                return Err(PhoenixError::Conflict(format!(
                    "bot settings `{section}` for `{bot_name}` changed: expected version {expected}, current {current}"
                )));
            }
        }
        let key = self.settings_key(bot_name, section);
        let id = Self::id("bot_settings", &key);
        if existing.is_some() {
            let guard = expected_version.unwrap_or(-1);
            let rows: Vec<SettingsRecord> = self
                .core
                .engine()
                .query_with(
                    "UPDATE $id SET value = $value, version = version + 1, updated_at = time::now() WHERE owner_id = $owner AND ($guard < 0 OR version = $guard) RETURN AFTER;",
                    vec![
                        ("id", value(id)),
                        ("owner", value(self.owner_id.clone())),
                        ("value", value(section_value.clone())),
                        ("guard", value(guard)),
                    ],
                )
                .await
                .map_err(Self::err)?;
            return rows.into_iter().next().map(Self::settings).ok_or_else(|| {
                PhoenixError::Conflict(format!(
                    "bot settings `{section}` for `{bot_name}` changed while it was being written"
                ))
            });
        }
        let created: std::result::Result<Vec<SettingsRecord>, _> = self
            .core
            .engine()
            .query_with(
                "CREATE $id CONTENT { record_id: $rid, owner_id: $owner, bot_id: $bot_id, bot_name: $bot, section: $section, value: $value, version: 1, updated_at: time::now() } RETURN AFTER;",
                vec![
                    ("id", value(id)),
                    ("rid", value(key)),
                    ("owner", value(self.owner_id.clone())),
                    ("bot_id", value(bot_id.to_owned())),
                    ("bot", value(bot_name.to_owned())),
                    ("section", value(section.to_owned())),
                    ("value", value(section_value.clone())),
                ],
            )
            .await;
        match created {
            Ok(rows) => {
                rows.into_iter().next().map(Self::settings).ok_or_else(|| {
                    PhoenixError::Storage("bot settings create returned no row".into())
                })
            }
            Err(error) => {
                // A concurrent writer created the same (owner, bot, section)
                // row first; the unique index turns that into a conflict, not
                // a storage failure.
                if self.get_bot_setting(bot_name, section).await?.is_some() {
                    Err(PhoenixError::Conflict(format!(
                        "bot settings `{section}` for `{bot_name}` were created concurrently"
                    )))
                } else {
                    Err(Self::err(error))
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) async fn open_isolated_test_engine(
    prefix: &str,
    requirement: &str,
) -> (phoenix_surreal_engine::SurrealEngine, String) {
    use phoenix_surreal_engine::config::DatabaseSettings;
    use phoenix_surreal_engine::SurrealConfig;
    use std::path::Path;

    let mut settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.into(),
        database: format!("{prefix}_{}", uuid::Uuid::new_v4().simple()),
        ..Default::default()
    };
    if settings.endpoint.is_none() && settings.path.is_none() {
        settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
        if settings.endpoint.is_none() {
            let endpoints =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../config/endpoints.json");
            if let Ok(content) = std::fs::read_to_string(endpoints) {
                let value: serde_json::Value =
                    serde_json::from_str(&content).expect("endpoints config is valid JSON");
                let host = value
                    .get("host")
                    .and_then(serde_json::Value::as_str)
                    .expect("endpoint host is configured");
                let port = value
                    .get("surreal")
                    .and_then(serde_json::Value::as_u64)
                    .expect("SurrealDB port is configured");
                settings.endpoint = Some(format!("ws://{host}:{port}"));
            }
        }
    }
    settings
        .apply_env_overrides()
        .expect("resolve external database settings");
    settings
        .resolve_credentials()
        .expect("resolve database credentials");
    let config = SurrealConfig::from_settings(&settings).expect("configured external SurrealDB");
    assert!(
        matches!(
            config.endpoint,
            phoenix_surreal_engine::config::SurrealEndpoint::Remote { .. }
        ),
        "{requirement}"
    );
    let database = settings.database.clone();
    let engine = phoenix_surreal_engine::SurrealEngine::open(&config)
        .await
        .expect("open isolated external database");
    (engine, database)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn isolated_repository() -> (
        SurrealBotConfigRepository,
        phoenix_surreal_engine::SurrealEngine,
        String,
    ) {
        let (engine, database) = open_isolated_test_engine(
            "bot_settings",
            "bot settings storage tests require the configured external SurrealDB service",
        )
        .await;
        let repository =
            SurrealBotConfigRepository::new(SurrealCoreStore::new(engine.clone()), "owner-a");
        (repository, engine, database)
    }

    #[tokio::test]
    async fn bot_settings_round_trip_and_stale_version_are_rejected() {
        let (repository, engine, database) = isolated_repository().await;

        let general = repository
            .put_bot_setting(
                "ops",
                "bot-1",
                "general",
                &serde_json::json!({"display_name": "Ops"}),
                None,
            )
            .await
            .expect("first write");
        assert_eq!(general.version, 1);
        assert_eq!(general.value["display_name"], "Ops");
        assert!(!general.updated_at.is_empty());

        let updated = repository
            .put_bot_setting(
                "ops",
                "bot-1",
                "general",
                &serde_json::json!({"display_name": "Ops 2"}),
                Some(1),
            )
            .await
            .expect("versioned write");
        assert_eq!(updated.version, 2);

        let stale = repository
            .put_bot_setting(
                "ops",
                "bot-1",
                "general",
                &serde_json::json!({"display_name": "Stale"}),
                Some(1),
            )
            .await;
        assert!(matches!(stale, Err(PhoenixError::Conflict(_))));

        let loaded = repository
            .get_bot_setting("ops", "general")
            .await
            .expect("read")
            .expect("exists");
        assert_eq!(loaded.version, 2);
        assert_eq!(loaded.value["display_name"], "Ops 2");

        repository
            .put_bot_setting(
                "ops",
                "bot-1",
                "voice",
                &serde_json::json!({"enabled": false}),
                None,
            )
            .await
            .expect("second section");
        let all = repository.list_bot_settings("ops").await.expect("list");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].section, "general");
        assert_eq!(all[1].section, "voice");

        assert!(repository
            .get_bot_setting("ops", "chat")
            .await
            .expect("missing read")
            .is_none());
        assert!(repository
            .list_bot_settings("other-bot")
            .await
            .expect("empty list")
            .is_empty());

        engine
            .remove_database(&database)
            .await
            .expect("remove isolated test database");
    }
}

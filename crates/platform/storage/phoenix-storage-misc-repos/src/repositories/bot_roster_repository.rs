use crate::{engine::value, SurrealCoreStore};
use crate::{BotRosterRepository, BotRosterRow, BotSectionRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

#[derive(Debug, Clone, SurrealValue)]
struct SectionRecord {
    record_id: String,
    owner_id: String,
    name: String,
    sort_order: i64,
    created_at: Datetime,
    updated_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct RosterRecord {
    record_id: String,
    owner_id: String,
    bot_name: String,
    section_id: Option<String>,
    hidden: bool,
    pinned: bool,
    sort_order: i64,
    is_default: bool,
    title: Option<String>,
    description: Option<String>,
    updated_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealBotRosterRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealBotRosterRepository {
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
    fn datetime(text: &str, field: &str) -> Result<Datetime> {
        text.parse::<Datetime>().map_err(|error| {
            PhoenixError::Invalid(format!("invalid {field} timestamp `{text}`: {error}"))
        })
    }
    fn section(row: SectionRecord) -> BotSectionRow {
        BotSectionRow {
            id: row.record_id,
            name: row.name,
            sort_order: row.sort_order,
            created_at: row.created_at.to_string(),
            updated_at: row.updated_at.to_string(),
        }
    }
    fn roster(row: RosterRecord) -> BotRosterRow {
        BotRosterRow {
            bot_name: row.bot_name,
            section_id: row.section_id,
            hidden: row.hidden,
            pinned: row.pinned,
            sort_order: row.sort_order,
            is_default: row.is_default,
            title: row.title,
            description: row.description,
            updated_at: row.updated_at.to_string(),
        }
    }
}

#[async_trait]
impl BotRosterRepository for SurrealBotRosterRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRosterRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn list_sections(&self) -> Result<Vec<BotSectionRow>> {
        let rows: Vec<SectionRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot_section WHERE owner_id = $owner ORDER BY sort_order ASC, name ASC;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::err)?;
        Ok(rows.into_iter().map(Self::section).collect())
    }

    async fn upsert_section(&self, row: &BotSectionRow) -> Result<()> {
        let key = self.key(&row.name);
        let created = Self::datetime(&row.created_at, "bot section created_at")?;
        let updated = Self::datetime(&row.updated_at, "bot section updated_at")?;
        self.core
            .engine()
            .execute_with(
                "UPSERT $id SET record_id = $rid, owner_id = $owner, name = $name, sort_order = $sort, created_at = $created, updated_at = $updated;",
                vec![
                    ("id", value(Self::id("bot_section", &key))),
                    ("rid", value(row.id.clone())),
                    ("owner", value(self.owner_id.clone())),
                    ("name", value(row.name.clone())),
                    ("sort", value(row.sort_order)),
                    ("created", value(created)),
                    ("updated", value(updated)),
                ],
            )
            .await
            .map_err(Self::err)
    }

    async fn delete_section(&self, id: &str) -> Result<bool> {
        let rows: Vec<SectionRecord> = self
            .core
            .engine()
            .query_with(
                "DELETE bot_section WHERE owner_id = $owner AND record_id = $id RETURN BEFORE;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(id.to_owned())),
                ],
            )
            .await
            .map_err(Self::err)?;
        Ok(!rows.is_empty())
    }

    async fn list_roster(&self) -> Result<Vec<BotRosterRow>> {
        let rows: Vec<RosterRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot_roster WHERE owner_id = $owner ORDER BY sort_order ASC, bot_name ASC;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::err)?;
        Ok(rows.into_iter().map(Self::roster).collect())
    }

    async fn get_roster(&self, bot_name: &str) -> Result<Option<BotRosterRow>> {
        let rows: Vec<RosterRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot_roster WHERE owner_id = $owner AND bot_name = $bot LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(bot_name.to_owned())),
                ],
            )
            .await
            .map_err(Self::err)?;
        Ok(rows.into_iter().next().map(Self::roster))
    }

    async fn upsert_roster(&self, row: &BotRosterRow) -> Result<()> {
        let key = self.key(&row.bot_name);
        let updated = Self::datetime(&row.updated_at, "bot roster updated_at")?;
        self.core
            .engine()
            .execute_with(
                "UPSERT $id SET record_id = $rid, owner_id = $owner, bot_name = $bot, section_id = $section, hidden = $hidden, pinned = $pinned, sort_order = $sort, is_default = $default, title = $title, description = $description, updated_at = $updated;",
                vec![
                    ("id", value(Self::id("bot_roster", &key))),
                    ("rid", value(key)),
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(row.bot_name.clone())),
                    ("section", value(row.section_id.clone())),
                    ("hidden", value(row.hidden)),
                    ("pinned", value(row.pinned)),
                    ("sort", value(row.sort_order)),
                    ("default", value(row.is_default)),
                    ("title", value(row.title.clone())),
                    ("description", value(row.description.clone())),
                    ("updated", value(updated)),
                ],
            )
            .await
            .map_err(Self::err)
    }

    async fn set_default(&self, bot_name: &str) -> Result<()> {
        // One statement keeps the invariant: at most one default row per owner.
        // Rows that are already default and the named bot are rewritten in the
        // same atomic UPDATE, so no window exists with two (or zero) defaults.
        self.core
            .engine()
            .execute_with(
                "UPDATE bot_roster SET is_default = IF bot_name = $bot THEN true ELSE false END WHERE owner_id = $owner AND (is_default = true OR bot_name = $bot);",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(bot_name.to_owned())),
                ],
            )
            .await
            .map_err(Self::err)
    }
}

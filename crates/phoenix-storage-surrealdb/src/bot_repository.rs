//! The workforce bot repository over SurrealDB.
//!
//! Bots, their prompt revision stream, their usage attribution, their inbox and
//! the fleet kill switch all live in the same engine as the rest of the
//! transactional core, so a workforce query never crosses a database boundary.

use async_trait::async_trait;
use phoenix_core::{BotState, EventId, PhoenixError, Result};
use phoenix_storage::{
    BotPatch, BotProfileRevisionRow, BotRepository, BotRow, BotUsageTotals, KillSwitchRow,
    WorkforceEventRow,
};
use serde::Deserialize;
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::{engine::value, BotRecord, SurrealCoreStore, SurrealEngine, SurrealResult};

const LEGACY_OWNER: &str = "__legacy__";
const MAX_LIST_LIMIT: i64 = 500;

fn storage(error: impl std::fmt::Display) -> PhoenixError {
    PhoenixError::Storage(error.to_string())
}

fn parse_datetime(raw: &str, field: &str) -> SurrealResult<Datetime> {
    raw.parse::<Datetime>().map_err(|error| {
        SurrealError::Record(format!("invalid RFC3339 {field} datetime: {error}"))
    })
}

fn optional_datetime(raw: Option<&str>, field: &str) -> SurrealResult<Option<Datetime>> {
    match raw {
        Some(raw) => parse_datetime(raw, field).map(Some),
        None => Ok(None),
    }
}

fn string_list(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn record_key(id: &RecordId) -> String {
    match &id.key {
        RecordIdKey::String(value) => value.clone(),
        RecordIdKey::Uuid(value) => value.to_string(),
        RecordIdKey::Number(value) => value.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn optional_record_key(id: &Option<RecordId>) -> Option<String> {
    id.as_ref().map(record_key)
}

fn bot_row(record: BotRecord) -> BotRow {
    BotRow {
        id: record.record_id,
        name: record.name,
        display_name: record.display_name,
        role: record.role.unwrap_or_default(),
        state: record.state,
        model: record.model,
        soul: record.soul,
        department: record.department,
        capabilities: serde_json::to_string(&record.capabilities).unwrap_or_default(),
        toolsets: serde_json::to_string(&record.toolsets).unwrap_or_default(),
        skills: serde_json::to_string(&record.skills).unwrap_or_default(),
        budget: record.budget,
        max_concurrency: record.max_concurrency,
        paused_reason: record.paused_reason,
        paused_at: record.paused_at.map(|time| time.to_string()),
        last_heartbeat_at: record.heartbeat_at.map(|time| time.to_string()),
        heartbeat_task_id: optional_record_key(&record.heartbeat_task_id),
        heartbeat_details: record.heartbeat_details,
        version: record.version,
        metadata: record
            .metadata
            .as_ref()
            .and_then(|meta| serde_json::to_string(meta).ok()),
        created_at: record.created_at.to_string(),
        updated_at: Some(record.updated_at.to_string()),
        archived_at: record.archived_at.map(|time| time.to_string()),
    }
}

fn bot_record(row: &BotRow, owner_id: &str) -> SurrealResult<BotRecord> {
    Ok(BotRecord {
        id: RecordId::new("bot", row.id.as_str()),
        record_id: row.id.clone(),
        owner_id: owner_id.to_string(),
        name: row.name.clone(),
        display_name: row.display_name.clone(),
        role: Some(row.role.clone()),
        model: row.model.clone(),
        soul: row.soul.clone(),
        department: row.department.clone(),
        capabilities: string_list(&row.capabilities),
        toolsets: string_list(&row.toolsets),
        skills: string_list(&row.skills),
        budget: row.budget.clone(),
        max_concurrency: row.max_concurrency,
        paused_reason: row.paused_reason.clone(),
        paused_at: optional_datetime(row.paused_at.as_deref(), "paused_at")?,
        state: row.state.clone(),
        heartbeat_at: optional_datetime(row.last_heartbeat_at.as_deref(), "heartbeat_at")?,
        heartbeat_task_id: row
            .heartbeat_task_id
            .as_deref()
            .map(|task| RecordId::new("task", task)),
        heartbeat_details: row.heartbeat_details.clone(),
        version: row.version,
        metadata: row
            .metadata
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok()),
        created_at: parse_datetime(&row.created_at, "created_at")?,
        updated_at: optional_datetime(row.updated_at.as_deref(), "updated_at")?
            .unwrap_or_else(Datetime::now),
        archived_at: optional_datetime(row.archived_at.as_deref(), "archived_at")?,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct BotProfileRevisionRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    bot_id: RecordId,
    revision: i64,
    soul: Option<String>,
    source: String,
    author: String,
    note: Option<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct WorkforceEventRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    entity_kind: String,
    entity_id: String,
    seq: i64,
    kind: String,
    from_state: Option<String>,
    to_state: Option<String>,
    actor: Option<String>,
    message: Option<String>,
    payload: String,
    created_at: Datetime,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct KillSwitchRecord {
    record_id: String,
    active: bool,
    reason: Option<String>,
    changed_at: Option<Datetime>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct Total {
    total: i64,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct RunUsage {
    tokens_in: i64,
    tokens_out: i64,
    cost_micros: i64,
}

use serde::Serialize;

use crate::SurrealError;

/// The SurrealDB workforce bot repository, bound to one owner.
#[derive(Clone)]
pub struct SurrealBotRepository {
    engine: SurrealEngine,
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealBotRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            core: SurrealCoreStore::new(engine.clone()),
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn visible(record_owner: &str, owner_id: &str) -> bool {
        record_owner == LEGACY_OWNER || record_owner == owner_id
    }

    async fn append_workforce_event(
        &self,
        entity_kind: &str,
        entity_id: &str,
        kind: &str,
        from_state: Option<&str>,
        to_state: Option<&str>,
        actor: Option<&str>,
        message: Option<&str>,
        payload: &serde_json::Value,
    ) -> SurrealResult<()> {
        let seq = {
            let rows: Vec<Total> = self
                .engine
                .query_with(
                    "SELECT count() AS total FROM workforce_event WHERE entity_kind = $kind AND entity_id = $entity;",
                    vec![
                        ("kind", value(entity_kind.to_string())),
                        ("entity", value(entity_id.to_string())),
                    ],
                )
                .await?;
            rows.first().map(|row| row.total).unwrap_or(0) + 1
        };
        let record = WorkforceEventRecord {
            id: RecordId::new("workforce_event", EventId::new().to_string().as_str()),
            record_id: EventId::new().to_string(),
            owner_id: self.owner_id.clone(),
            entity_kind: entity_kind.to_string(),
            entity_id: entity_id.to_string(),
            seq,
            kind: kind.to_string(),
            from_state: from_state.map(str::to_string),
            to_state: to_state.map(str::to_string),
            actor: actor.map(str::to_string),
            message: message.map(str::to_string),
            payload: serde_json::to_string(payload).unwrap_or_else(|_| "{}".into()),
            created_at: Datetime::now(),
        };
        let id = record.id.clone();
        self.engine
            .db()
            .upsert::<Option<WorkforceEventRecord>>(id)
            .content(record)
            .await
            .map_err(|error| SurrealError::Record(format!("cannot write workforce event: {error}")))?;
        Ok(())
    }

    async fn write_bot(&self, record: &BotRecord) -> SurrealResult<()> {
        self.core.upsert_bot(record).await
    }
}

#[async_trait]
impl BotRepository for SurrealBotRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn create_bot(&self, bot: &BotRow) -> Result<()> {
        let existing: Vec<BotRecord> = self
            .engine
            .query_with(
                "SELECT * FROM bot WHERE name = $name LIMIT 1;",
                vec![("name", value(bot.name.clone()))],
            )
            .await
            .map_err(storage)?;
        if existing.first().is_some() {
            return Err(PhoenixError::Invalid(format!(
                "bot name `{}` already exists",
                bot.name
            )));
        }
        let record = bot_record(bot, &self.owner_id).map_err(storage)?;
        self.write_bot(&record).await.map_err(storage)?;
        self.append_workforce_event(
            "bot",
            &bot.id,
            "bot.created",
            None,
            Some(&bot.state),
            None,
            None,
            &serde_json::json!({"name": bot.name}),
        )
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn get_bot(&self, id: &str) -> Result<Option<BotRow>> {
        let record = self.core.get_bot(id).await.map_err(storage)?;
        Ok(record
            .filter(|record| Self::visible(&record.owner_id, &self.owner_id))
            .map(bot_row))
    }

    async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>> {
        let records: Vec<BotRecord> = self
            .engine
            .query_with(
                "SELECT * FROM bot WHERE name = $name ORDER BY id LIMIT 1;",
                vec![("name", value(name.to_string()))],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .next()
            .filter(|record| Self::visible(&record.owner_id, &self.owner_id))
            .map(bot_row))
    }

    async fn list_bots(&self, state: Option<&str>, limit: usize) -> Result<Vec<BotRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<BotRecord> = self
            .engine
            .query_with(
                "SELECT * FROM bot WHERE (owner_id = $owner OR owner_id = $legacy) \
                 AND ($state = NONE OR state = $state) \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("legacy", value(LEGACY_OWNER.to_string())),
                    ("state", value(state.map(str::to_string))),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records.into_iter().map(bot_row).collect())
    }

    async fn patch_bot(&self, id: &str, patch: &BotPatch, actor: &str) -> Result<()> {
        let record = self
            .core
            .get_bot(id)
            .await
            .map_err(storage)?
            .filter(|record| Self::visible(&record.owner_id, &self.owner_id))
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;

        let mut next = record.clone();
        if let Some(display_name) = &patch.display_name {
            next.display_name = Some(display_name.clone());
        }
        if let Some(role) = &patch.role {
            next.role = Some(role.clone());
        }
        if let Some(soul) = &patch.soul {
            next.soul = if soul.trim().is_empty() {
                None
            } else {
                Some(soul.clone())
            };
        }
        if let Some(model) = &patch.model {
            next.model = if model.trim().is_empty() {
                None
            } else {
                Some(model.clone())
            };
        }
        if let Some(department) = &patch.department {
            next.department = department.clone();
        }
        if let Some(capabilities) = &patch.capabilities {
            next.capabilities = capabilities.clone();
        }
        if let Some(toolsets) = &patch.toolsets {
            next.toolsets = toolsets.clone();
        }
        if let Some(skills) = &patch.skills {
            next.skills = skills.clone();
        }
        if let Some(budget) = &patch.budget {
            next.budget = if budget.is_unlimited() {
                None
            } else {
                serde_json::to_string(budget).ok()
            };
        }
        if let Some(max_concurrency) = patch.max_concurrency {
            next.max_concurrency = max_concurrency as i64;
        }
        if let Some(metadata) = &patch.metadata {
            next.metadata = serde_json::from_value(metadata.clone()).ok();
        }
        next.version = record.version + 1;
        next.updated_at = Datetime::now();

        self.write_bot(&next).await.map_err(storage)?;

        if patch.soul.is_some() && record.soul != next.soul {
            let revision = BotProfileRevisionRecord {
                id: RecordId::new(
                    "bot_profile_revision",
                    format!("{}_{}", next.record_id, next.version).as_str(),
                ),
                record_id: EventId::new().to_string(),
                owner_id: self.owner_id.clone(),
                bot_id: RecordId::new("bot", next.record_id.as_str()),
                revision: next.version,
                soul: next.soul.clone(),
                source: "operator".to_string(),
                author: actor.to_string(),
                note: None,
                created_at: Datetime::now(),
            };
            let revision_id = revision.id.clone();
            self.engine
                .db()
                .upsert::<Option<BotProfileRevisionRecord>>(revision_id)
                .content(revision)
                .await
                .map_err(|error| {
                    SurrealError::Record(format!("cannot write profile revision: {error}"))
                })
                .map_err(storage)?;
        }

        self.append_workforce_event(
            "bot",
            id,
            "bot.patched",
            None,
            None,
            Some(actor),
            None,
            &serde_json::json!({"version": next.version}),
        )
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<()> {
        let record = self
            .core
            .get_bot(id)
            .await
            .map_err(storage)?
            .filter(|record| Self::visible(&record.owner_id, &self.owner_id))
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        let state = BotState::parse(&record.state).ok_or_else(|| {
            PhoenixError::Storage(format!("invalid persisted bot state: {}", record.state))
        })?;
        if state.is_terminal() {
            return Err(PhoenixError::Invalid(
                "an archived bot cannot be paused".into(),
            ));
        }
        if record.paused_at.is_some() {
            return Ok(());
        }
        self.engine
            .execute_with(
                "UPDATE $id SET paused_reason = $reason, paused_at = time::now(), \
                 updated_at = time::now();",
                vec![
                    ("id", value(RecordId::new("bot", id))),
                    ("reason", value(reason.to_string())),
                ],
            )
            .await
            .map_err(storage)?;
        self.append_workforce_event("bot", id, "bot.paused", None, None, Some(actor), Some(reason), &serde_json::json!({}))
            .await
            .map_err(storage)?;
        Ok(())
    }

    async fn resume_bot(&self, id: &str, actor: &str) -> Result<()> {
        let record = self
            .core
            .get_bot(id)
            .await
            .map_err(storage)?
            .filter(|record| Self::visible(&record.owner_id, &self.owner_id))
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        if record.paused_at.is_none() {
            return Ok(());
        }
        self.engine
            .execute_with(
                "UPDATE $id SET paused_reason = NONE, paused_at = NONE, updated_at = time::now();",
                vec![("id", value(RecordId::new("bot", id)))],
            )
            .await
            .map_err(storage)?;
        self.append_workforce_event(
            "bot",
            id,
            "bot.resumed",
            None,
            None,
            Some(actor),
            None,
            &serde_json::json!({}),
        )
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>> {
        let limit = limit.clamp(1, 100) as i64;
        let records: Vec<BotProfileRevisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM bot_profile_revision WHERE bot_id = $bot \
                 ORDER BY revision DESC LIMIT $limit;",
                vec![
                    ("bot", value(RecordId::new("bot", bot_id))),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| BotProfileRevisionRow {
                bot_id: bot_id.to_string(),
                revision: record.revision,
                soul: record.soul,
                source: record.source,
                author: record.author,
                note: record.note,
                created_at: record.created_at.to_string(),
            })
            .collect())
    }

    async fn bot_usage_totals(&self, bot_id: &str) -> Result<Option<BotUsageTotals>> {
        let runs: Vec<RunUsage> = self
            .engine
            .query_with(
                "SELECT tokens_in, tokens_out, cost_micros FROM run WHERE agent_id = $bot;",
                vec![("bot", value(bot_id.to_string()))],
            )
            .await
            .map_err(storage)?;
        let mut totals = BotUsageTotals::default();
        totals.runs = runs.len() as i64;
        for run in runs {
            totals.input_tokens += run.tokens_in;
            totals.output_tokens += run.tokens_out;
            totals.cost_micros += run.cost_micros;
        }
        Ok(Some(totals))
    }

    async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<u64> {
        let swarms: Vec<RecordId> = self
            .engine
            .query_with(
                "SELECT VALUE in FROM swarm_member WHERE out = $bot;",
                vec![("bot", value(RecordId::new("bot", bot_id)))],
            )
            .await
            .map_err(storage)?;
        let totals: Vec<Total> = self
            .engine
            .query_with(
                "SELECT count() AS total FROM agent_message \
                 WHERE from_bot != $bot AND status = 'unread' \
                 AND (to_bot = $bot OR (to_bot = NONE AND swarm_id IN $swarms));",
                vec![
                    ("bot", value(bot_id.to_string())),
                    ("swarms", value(swarms)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(totals
            .first()
            .map(|total| total.total.max(0) as u64)
            .unwrap_or(0))
    }

    async fn bot_events(&self, bot_id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<WorkforceEventRecord> = self
            .engine
            .query_with(
                "SELECT * FROM workforce_event WHERE entity_kind = 'bot' AND entity_id = $bot \
                 ORDER BY seq DESC LIMIT $limit;",
                vec![
                    ("bot", value(bot_id.to_string())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| WorkforceEventRow {
                id: record.record_id,
                entity_kind: record.entity_kind,
                entity_id: record.entity_id,
                seq: record.seq,
                kind: record.kind,
                from_state: record.from_state,
                to_state: record.to_state,
                actor: record.actor,
                message: record.message,
                payload: record.payload,
                created_at: record.created_at.to_string(),
            })
            .collect())
    }

    async fn get_kill_switch(&self) -> Result<Option<KillSwitchRow>> {
        let records: Vec<KillSwitchRecord> = self
            .engine
            .query_with(
                "SELECT * FROM kill_switch WHERE record_id = 'global';",
                vec![],
            )
            .await
            .map_err(storage)?;
        // An absent row means the switch has never been engaged: report it as
        // disengaged, exactly as the SQLite store does.
        Ok(Some(
            records.into_iter().next().map_or_else(
                || KillSwitchRow {
                    active: false,
                    reason: None,
                    changed_at: None,
                },
                |record| KillSwitchRow {
                    active: record.active,
                    reason: record.reason,
                    changed_at: record.changed_at.map(|time| time.to_string()),
                },
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bots_round_trip_with_pause_resume_and_inbox() {
        let repository = SurrealBotRepository::new(
            SurrealEngine::open_in_memory().await.expect("engine opens"),
            "owner-a",
        );

        let bot = BotRow {
            id: "bot_test_1".into(),
            name: "TestBot".into(),
            display_name: Some("Test Bot".into()),
            role: "engineer".into(),
            state: "active".into(),
            model: Some("test-model".into()),
            soul: Some("be helpful".into()),
            department: "engineering".into(),
            capabilities: "[\"rust\"]".into(),
            toolsets: "[\"shell\"]".into(),
            skills: "[\"testing\"]".into(),
            budget: None,
            max_concurrency: 2,
            paused_reason: None,
            paused_at: None,
            last_heartbeat_at: None,
            heartbeat_task_id: None,
            heartbeat_details: None,
            version: 1,
            metadata: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        };
        repository.create_bot(&bot).await.expect("bot is created");

        let fetched = repository
            .get_bot("bot_test_1")
            .await
            .expect("bot is readable")
            .expect("bot exists");
        assert_eq!(fetched.name, "TestBot");
        assert_eq!(fetched.capabilities, "[\"rust\"]");

        let duplicate = repository.create_bot(&bot).await;
        assert!(duplicate.is_err(), "duplicate names are refused");

        repository
            .pause_bot("bot_test_1", "maintenance", "operator")
            .await
            .expect("bot pauses");
        let paused = repository
            .get_bot("bot_test_1")
            .await
            .expect("paused bot is readable")
            .expect("bot exists");
        assert!(paused.paused_at.is_some());

        repository
            .resume_bot("bot_test_1", "operator")
            .await
            .expect("bot resumes");
        let resumed = repository
            .get_bot("bot_test_1")
            .await
            .expect("resumed bot is readable")
            .expect("bot exists");
        assert!(resumed.paused_at.is_none());

        let events = repository
            .bot_events("bot_test_1", 10)
            .await
            .expect("events are readable");
        assert!(events.iter().any(|event| event.kind == "bot.paused"));
        assert!(events.iter().any(|event| event.kind == "bot.resumed"));

        assert_eq!(
            repository
                .bot_inbox_unread_count("bot_test_1")
                .await
                .expect("inbox count works"),
            0
        );
        let kill_switch = repository
            .get_kill_switch()
            .await
            .expect("kill switch is readable");
        assert!(!kill_switch.expect("kill switch row").active);
    }
}

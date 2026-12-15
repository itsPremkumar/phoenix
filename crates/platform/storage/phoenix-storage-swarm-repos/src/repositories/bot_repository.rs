use crate::{
    BotPatch, BotProfileProposalRow, BotProfileRevisionRow, BotRepository, BotRow, BotSpec,
    BotUsageTotals, KillSwitchRow, WorkforceEventRow,
};
use async_trait::async_trait;
use phoenix_core::{normalize_bot_name, PhoenixError, Result, SpecialistRole};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue, Value};

use crate::{engine::value, BotRecord, SurrealCoreStore, SurrealError};

#[derive(Debug, Clone, SurrealValue)]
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

#[derive(Debug, Clone, SurrealValue)]
struct BotProfileProposalRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    bot_id: String,
    base_version: i64,
    proposed_soul: Option<String>,
    rationale: String,
    evidence: Option<String>,
    proposer: String,
    state: String,
    reviewer: Option<String>,
    review_note: Option<String>,
    created_at: Datetime,
    reviewed_at: Option<Datetime>,
}

#[derive(Debug, Clone, SurrealValue)]
struct ProfileRevisionRecord {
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

#[derive(Debug, Clone, SurrealValue)]
struct KillSwitchRecord {
    id: RecordId,
    record_id: String,
    active: bool,
    reason: Option<String>,
    actor: Option<String>,
    event_seq: i64,
    changed_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct CountRecord {
    total: i64,
}

#[derive(Debug, Clone, SurrealValue)]
struct BotUsageTotalsRecord {
    runs: i64,
    input_tokens: i64,
    output_tokens: i64,
    cost_micros: i64,
}

#[derive(Clone)]
pub struct SurrealBotRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealBotRepository {
    phoenix_storage_contracts::storage_repo_new!(core, SurrealCoreStore);

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn validate_text(value: Option<&str>, field: &str, max_bytes: usize) -> Result<()> {
        if value.is_some_and(|value| value.len() > max_bytes) {
            return Err(PhoenixError::Invalid(format!(
                "{field} must be at most {max_bytes} bytes"
            )));
        }
        Ok(())
    }

    fn validate_role(role: &str) -> Result<String> {
        let normalized = role.trim().to_ascii_lowercase();
        if let Some(r) = SpecialistRole::parse(&normalized) {
            return Ok(r.as_str().to_string());
        }
        if normalized.contains("code")
            || normalized.contains("frontend")
            || normalized.contains("backend")
            || normalized.contains("dev")
            || normalized.contains("engineer")
        {
            return Ok("coder".into());
        }
        if normalized.contains("review")
            || normalized.contains("audit")
            || normalized.contains("security")
        {
            return Ok("reviewer".into());
        }
        if normalized.contains("test") || normalized.contains("qa") {
            return Ok("tester".into());
        }
        if normalized.contains("architect") || normalized.contains("infra") {
            return Ok("architect".into());
        }
        if normalized.contains("research")
            || normalized.contains("data")
            || normalized.contains("analysis")
        {
            return Ok("researcher".into());
        }
        if normalized.contains("plan")
            || normalized.contains("product")
            || normalized.contains("lead")
        {
            return Ok("planner".into());
        }
        Ok("general".into())
    }

    fn validate_department(department: &str) -> Result<String> {
        let mut slug = department
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect::<String>();
        while slug.contains("--") {
            slug = slug.replace("--", "-");
        }
        let slug = slug.trim_matches('-').to_string();
        if slug.is_empty() {
            Ok("engineering".into())
        } else {
            Ok(slug.chars().take(64).collect())
        }
    }

    fn validate_declared(items: &[String], field: &str) -> Result<()> {
        if items.len() > 32
            || items
                .iter()
                .any(|value| value.trim().is_empty() || value.len() > 64)
        {
            return Err(PhoenixError::Invalid(format!(
                "{field} may contain at most 32 entries, each 1 to 64 characters"
            )));
        }
        Ok(())
    }

    fn id(record: &str) -> RecordId {
        RecordId::new("bot", record)
    }

    fn key(id: &RecordId) -> String {
        super::common::record_key_from_id(id)
    }

    fn row(bot: BotRecord) -> BotRow {
        BotRow {
            id: bot.record_id,
            name: bot.name,
            display_name: bot.display_name,
            role: bot.role.unwrap_or_default(),
            state: bot.state,
            model: bot.model,
            soul: bot.soul,
            department: bot.department,
            capabilities: serde_json::to_string(&bot.capabilities).unwrap_or_else(|_| "[]".into()),
            toolsets: serde_json::to_string(&bot.toolsets).unwrap_or_else(|_| "[]".into()),
            skills: serde_json::to_string(&bot.skills).unwrap_or_else(|_| "[]".into()),
            budget: bot.budget,
            max_concurrency: bot.max_concurrency,
            paused_reason: bot.paused_reason,
            paused_at: bot.paused_at.map(|value| value.to_string()),
            last_heartbeat_at: bot.heartbeat_at.map(|value| value.to_string()),
            heartbeat_task_id: bot.heartbeat_task_id.as_ref().map(Self::key),
            heartbeat_details: bot.heartbeat_details,
            version: bot.version,
            metadata: bot
                .metadata
                .map(|value| value.into_json_value().to_string()),
            created_at: bot.created_at.to_string(),
            updated_at: Some(bot.updated_at.to_string()),
            archived_at: bot.archived_at.map(|value| value.to_string()),
        }
    }

    fn event_row(event: WorkforceEventRecord) -> WorkforceEventRow {
        WorkforceEventRow {
            id: event.record_id,
            entity_kind: event.entity_kind,
            entity_id: event.entity_id,
            seq: event.seq,
            kind: event.kind,
            from_state: event.from_state,
            to_state: event.to_state,
            actor: event.actor,
            message: event.message,
            payload: event.payload,
            created_at: event.created_at.to_string(),
        }
    }

    fn proposal_row(record: BotProfileProposalRecord) -> BotProfileProposalRow {
        BotProfileProposalRow {
            id: record.record_id,
            bot_id: record.bot_id,
            base_version: record.base_version,
            proposed_soul: record.proposed_soul,
            rationale: record.rationale,
            evidence: record.evidence,
            proposer: record.proposer,
            state: record.state,
            reviewer: record.reviewer,
            review_note: record.review_note,
            created_at: record.created_at.to_string(),
            reviewed_at: record.reviewed_at.map(|time| time.to_string()),
        }
    }

    fn revision_row(revision: ProfileRevisionRecord) -> BotProfileRevisionRow {
        BotProfileRevisionRow {
            bot_id: Self::key(&revision.bot_id),
            revision: revision.revision,
            soul: revision.soul,
            source: revision.source,
            author: revision.author,
            note: revision.note,
            created_at: revision.created_at.to_string(),
        }
    }

    async fn get_record(&self, id: &str) -> Result<Option<BotRecord>> {
        let rows: Vec<BotRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot WHERE id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(Self::id(id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        if let Some(record) = rows.into_iter().next() {
            return Ok(Some(record));
        }
        let by_name: Vec<BotRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot WHERE (owner_id = $owner OR owner_id = NONE) AND name = $name LIMIT 1;",
                vec![
                    ("name", value(id)),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(by_name.into_iter().next())
    }
}

#[async_trait]
impl BotRepository for SurrealBotRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn create_bot(&self, spec: BotSpec<'_>) -> Result<BotRow> {
        let BotSpec {
            name,
            display_name,
            role,
            soul,
            model,
            department,
            capabilities,
            toolsets,
            skills,
            budget,
            max_concurrency,
            metadata,
            actor,
        } = spec;
        let name = normalize_bot_name(name)?;
        let role = Self::validate_role(role)?;
        let department = Self::validate_department(department.unwrap_or("engineering"))?;
        Self::validate_text(display_name, "display_name", 128)?;
        Self::validate_text(soul, "soul", 32 * 1024)?;
        Self::validate_text(model, "model", 256)?;
        Self::validate_text(Some(actor), "actor", 128)?;
        if actor.trim().is_empty() {
            return Err(PhoenixError::Invalid("actor must be non-empty".into()));
        }
        if !(1..=8).contains(&max_concurrency) {
            return Err(PhoenixError::Invalid(
                "bot max_concurrency must be 1..8".into(),
            ));
        }
        Self::validate_declared(capabilities, "capabilities")?;
        Self::validate_declared(toolsets, "toolsets")?;
        Self::validate_declared(skills, "skills")?;
        let id = uuid::Uuid::new_v4().to_string();
        let now = Datetime::now();
        let budget = budget
            .filter(|budget| !budget.is_unlimited())
            .map(|value| serde_json::to_string(&value))
            .transpose()
            .map_err(Self::storage_error)?;
        if budget.as_ref().is_some_and(|value| value.len() > 8 * 1024) {
            return Err(PhoenixError::Invalid(
                "budget must be at most 8192 bytes".into(),
            ));
        }
        if metadata.is_some_and(|value| value.to_string().len() > 8 * 1024) {
            return Err(PhoenixError::Invalid(
                "metadata must be at most 8192 bytes".into(),
            ));
        }
        let metadata = metadata
            .filter(|value| !value.is_null())
            .map(|value| Value::from_t(value.clone()));
        let record = BotRecord {
            id: Self::id(&id),
            record_id: id.clone(),
            owner_id: self.owner_id.clone(),
            name,
            display_name: display_name.map(str::to_string),
            role: Some(role),
            model: model.map(str::to_string),
            soul: soul.map(str::to_string),
            department,
            capabilities: capabilities.to_vec(),
            toolsets: toolsets.to_vec(),
            skills: skills.to_vec(),
            budget,
            max_concurrency: i64::from(max_concurrency),
            paused_reason: None,
            paused_at: None,
            state: "active".into(),
            heartbeat_at: None,
            heartbeat_task_id: None,
            heartbeat_details: None,
            version: 1,
            event_seq: Some(1),
            metadata,
            created_at: now,
            updated_at: now,
            archived_at: None,
        };
        let event_id = uuid::Uuid::new_v4().to_string();
        let revision_id = uuid::Uuid::new_v4().to_string();
        let query = r#"
            BEGIN TRANSACTION;
            CREATE $id CONTENT $bot;
            CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'bot', entity_id: $bot_id, seq: 1, kind: 'bot.created', from_state: NONE, to_state: 'active', actor: $actor, message: NONE, payload: '{}', created_at: time::now() };
            CREATE type::record('bot_profile_revision', $revision_id) CONTENT { record_id: $revision_id, owner_id: $owner, bot_id: $id, revision: 1, soul: $soul, source: 'created', author: $actor, note: NONE, created_at: time::now() };
            COMMIT TRANSACTION;
        "#;
        self.core
            .engine()
            .execute_with(
                query,
                vec![
                    ("id", value(Self::id(&id))),
                    ("bot", value(record.clone())),
                    ("owner", value(self.owner_id.clone())),
                    ("bot_id", value(id.clone())),
                    ("event_id", value(event_id)),
                    ("revision_id", value(revision_id)),
                    ("soul", value(record.soul.clone())),
                    ("actor", value(actor.to_string())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(Self::row(record))
    }

    async fn get_bot(&self, id: &str) -> Result<Option<BotRow>> {
        if let Some(row) = self.get_record(id).await?.map(Self::row) {
            return Ok(Some(row));
        }
        let records: Vec<BotRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot WHERE owner_id = $owner AND (id = $id OR name = $name) LIMIT 1;",
                vec![
                    ("id", value(Self::id(id))),
                    ("name", value(id)),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(records.into_iter().next().map(Self::row))
    }

    async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>> {
        let name = normalize_bot_name(name)?;
        let records: Vec<BotRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM bot WHERE owner_id = $owner AND name = $name LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("name", value(name)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(records.into_iter().next().map(Self::row))
    }

    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotRow>> {
        let limit = limit.clamp(1, 500) as i64;
        let records: Vec<BotRecord> = self.core.engine().query_with(
            "SELECT * FROM bot WHERE owner_id = $owner AND ($state = NONE OR state = $state) AND ($department = NONE OR department = $department) ORDER BY name ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("state", value(state.map(str::to_string))), ("department", value(department.map(str::to_string))), ("limit", value(limit))],
        ).await.map_err(Self::storage_error)?;
        Ok(records.into_iter().map(Self::row).collect())
    }

    async fn patch_bot(&self, id: &str, patch: BotPatch, actor: &str) -> Result<BotRow> {
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        Self::validate_text(Some(actor), "actor", 128)?;
        if actor.trim().is_empty() {
            return Err(PhoenixError::Invalid("actor must be non-empty".into()));
        }
        let mut assignments = vec![
            "version += 1",
            "updated_at = time::now()",
            "event_seq = (event_seq ?? 0) + 1",
        ];
        let mut params = vec![
            ("id", value(Self::id(id))),
            ("owner", value(self.owner_id.clone())),
        ];
        let mut values = Vec::new();
        macro_rules! set {
            ($field:literal, $name:literal, $value:expr) => {{
                assignments.push(concat!($field, " = $", $name));
                params.push(($name, value($value)));
                values.push($field);
            }};
        }
        if let Some(v) = patch.display_name {
            Self::validate_text(Some(&v), "display_name", 128)?;
            let v = if v.trim().is_empty() { None } else { Some(v) };
            if current.display_name != v {
                set!("display_name", "display_name", v);
            }
        }
        if let Some(v) = patch.role {
            let v = Self::validate_role(&v)?;
            if current.role.as_deref() != Some(v.as_str()) {
                set!("role", "role", Some(v));
            }
        }
        if let Some(v) = patch.soul {
            Self::validate_text(Some(&v), "soul", 32 * 1024)?;
            let v = if v.is_empty() { None } else { Some(v) };
            if current.soul != v {
                set!("soul", "soul", v);
            }
        }
        if let Some(v) = patch.model {
            Self::validate_text(Some(&v), "model", 256)?;
            let v = if v.is_empty() { None } else { Some(v) };
            if current.model != v {
                set!("model", "model", v);
            }
        }
        if let Some(v) = patch.department {
            let v = Self::validate_department(&v)?;
            if current.department != v {
                set!("department", "department", v);
            }
        }
        if let Some(v) = patch.capabilities {
            Self::validate_declared(&v, "capabilities")?;
            if current.capabilities != v {
                set!("capabilities", "capabilities", v);
            }
        }
        if let Some(v) = patch.toolsets {
            Self::validate_declared(&v, "toolsets")?;
            if current.toolsets != v {
                set!("toolsets", "toolsets", v);
            }
        }
        if let Some(v) = patch.skills {
            Self::validate_declared(&v, "skills")?;
            if current.skills != v {
                set!("skills", "skills", v);
            }
        }
        if let Some(v) = patch.budget {
            let budget = if v.is_unlimited() {
                None
            } else {
                Some(serde_json::to_string(&v).map_err(Self::storage_error)?)
            };
            Self::validate_text(budget.as_deref(), "budget", 8 * 1024)?;
            if current.budget != budget {
                set!("budget", "budget", budget);
            }
        }
        if let Some(v) = patch.max_concurrency {
            if !(1..=8).contains(&v) {
                return Err(PhoenixError::Invalid(
                    "bot max_concurrency must be 1..8".into(),
                ));
            }
            if current.max_concurrency != i64::from(v) {
                set!("max_concurrency", "max_concurrency", i64::from(v));
            }
        }
        if let Some(v) = patch.metadata {
            if v.to_string().len() > 8 * 1024 {
                return Err(PhoenixError::Invalid(
                    "metadata must be at most 8192 bytes".into(),
                ));
            }
            if v.is_null() {
                if current.metadata.is_some() {
                    set!("metadata", "metadata", Option::<Value>::None);
                }
            } else if current
                .metadata
                .as_ref()
                .map(|meta| meta.clone().into_json_value().to_string())
                != Some(v.to_string())
            {
                set!("metadata", "metadata", Value::from_t(v));
            }
        }
        if values.is_empty() {
            return Ok(Self::row(current));
        }
        let soul_changed = values.contains(&"soul");
        let event_id = uuid::Uuid::new_v4().to_string();
        let assignments = assignments.join(", ");
        // Compare-and-set on the version read inside the transaction: a
        // concurrent patch that committed after our pre-transaction read
        // leaves the row untouched instead of overwriting its fields.
        let update_sql = format!(
            "UPDATE $id SET {assignments} WHERE owner_id = $owner AND version = $expected RETURN AFTER;"
        );
        let event_record_id = RecordId::new("workforce_event", event_id);
        let revision_record_id =
            RecordId::new("bot_profile_revision", uuid::Uuid::new_v4().to_string());
        let owner_id = self.owner_id.clone();
        let bot_id = id.to_string();
        let actor = actor.to_string();
        let payload = serde_json::to_string(&serde_json::json!({"changed": values}))
            .map_err(Self::storage_error)?;
        // A guarded miss aborts the transaction with `SurrealError::Transaction`;
        // retrying it here re-runs the transaction against the committed row.
        let attempts = self.core.engine().connection_tuning().max_conflict_attempts;
        let mut attempt = 1;
        loop {
            let update_sql = update_sql.clone();
            let params = params.clone();
            let event_record_id = event_record_id.clone();
            let revision_record_id = revision_record_id.clone();
            let owner_id = owner_id.clone();
            let bot_id = bot_id.clone();
            let actor = actor.clone();
            let payload = payload.clone();
            let outcome = self
                .core
                .engine()
                .transaction_with_retry(move || {
                    let update_sql = update_sql.clone();
                    let params = params.clone();
                    let event_record_id = event_record_id.clone();
                    let revision_record_id = revision_record_id.clone();
                    let owner_id = owner_id.clone();
                    let bot_id = bot_id.clone();
                    let actor = actor.clone();
                    let payload = payload.clone();
                    move |transaction| {
                        Box::pin(async move {
                            // Read the expected version under the transaction so
                            // the guard compares against the committed row, not
                            // the earlier read that built this patch.
                            let mut version_response = transaction
                                .query(
                                    "SELECT VALUE version FROM $id WHERE owner_id = $owner LIMIT 1;",
                                )
                                .bind(("id", value(Self::id(&bot_id))))
                                .bind(("owner", value(owner_id.clone())))
                                .await
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot read the bot version: {error}"
                                    ))
                                })?
                                .check()
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot read the bot version: {error}"
                                    ))
                                })?;
                            let versions: Vec<Option<i64>> = version_response.take(0).map_err(
                                |error| {
                                    SurrealError::Query(format!(
                                        "cannot decode the bot version: {error}"
                                    ))
                                },
                            )?;
                            let expected = versions.into_iter().next().flatten().ok_or_else(
                                || SurrealError::Record("bot does not exist for owner".into()),
                            )?;

                            let mut query = transaction.query(&update_sql);
                            for (key, parameter) in params {
                                query = query.bind((key, parameter));
                            }
                            let mut response = query
                                .bind(("expected", value(expected)))
                                .await
                                .map_err(|error| {
                                    SurrealError::Query(format!("cannot patch bot: {error}"))
                                })?
                                .check()
                                .map_err(|error| {
                                    SurrealError::Query(format!("cannot patch bot: {error}"))
                                })?;
                            let mut rows: Vec<BotRecord> = response.take(0).map_err(|error| {
                                SurrealError::Query(format!(
                                    "cannot decode patched bot: {error}"
                                ))
                            })?;
                            let updated = match rows.pop() {
                                Some(updated) => updated,
                                None => {
                                    return Err(SurrealError::Transaction(format!(
                                        "bot `{bot_id}` changed while it was being patched"
                                    )));
                                }
                            };

                            let event = WorkforceEventRecord {
                                id: event_record_id.clone(),
                                record_id: Self::key(&event_record_id),
                                owner_id: owner_id.clone(),
                                entity_kind: "bot".into(),
                                entity_id: bot_id,
                                seq: updated.event_seq.unwrap_or(1),
                                kind: "bot.updated".into(),
                                from_state: None,
                                to_state: None,
                                actor: Some(actor.clone()),
                                message: None,
                                payload,
                                created_at: Datetime::now(),
                            };
                            transaction
                                .query("CREATE $id CONTENT $event;")
                                .bind(("id", value(event.id.clone())))
                                .bind(("event", value(event)))
                                .await
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot append bot event: {error}"
                                    ))
                                })?
                                .check()
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot append bot event: {error}"
                                    ))
                                })?;

                            if soul_changed {
                                let revision = ProfileRevisionRecord {
                                    id: revision_record_id.clone(),
                                    record_id: Self::key(&revision_record_id),
                                    owner_id,
                                    bot_id: updated.id.clone(),
                                    revision: updated.version,
                                    soul: updated.soul.clone(),
                                    source: "operator".into(),
                                    author: actor,
                                    note: None,
                                    created_at: Datetime::now(),
                                };
                                transaction
                                    .query("CREATE $id CONTENT $revision;")
                                    .bind(("id", value(revision.id.clone())))
                                    .bind(("revision", value(revision)))
                                    .await
                                    .map_err(|error| {
                                        SurrealError::Query(format!(
                                            "cannot append bot profile revision: {error}"
                                        ))
                                    })?
                                    .check()
                                    .map_err(|error| {
                                        SurrealError::Query(format!(
                                            "cannot append bot profile revision: {error}"
                                        ))
                                    })?;
                            }

                            Ok(updated)
                        })
                    }
                })
                .await;
            match outcome {
                Ok(updated) => return Ok(Self::row(updated)),
                Err(SurrealError::Transaction(_)) if attempt < attempts => {
                    tokio::time::sleep(std::time::Duration::from_millis(u64::from(attempt) * 10))
                        .await;
                    attempt += 1;
                }
                Err(SurrealError::Transaction(message)) => {
                    return Err(PhoenixError::Conflict(format!(
                        "bot `{id}` could not be patched after {attempts} attempt(s): {message}"
                    )));
                }
                Err(error) => return Err(Self::storage_error(error)),
            }
        }
    }

    async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> Result<BotRow> {
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        Self::validate_text(task_id, "task_id", 128)?;
        Self::validate_text(details, "details", 8 * 1024)?;
        let task = task_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| RecordId::new("task", value));
        let updated: Vec<BotRecord> = self
            .core
            .engine()
            .query_with(
                "UPDATE $id SET heartbeat_at = time::now(), heartbeat_task_id = $task, \
                 heartbeat_details = $details, updated_at = time::now() \
                 WHERE owner_id = $owner RETURN AFTER;",
                vec![
                    ("id", value(Self::id(id))),
                    ("owner", value(self.owner_id.clone())),
                    ("task", value(task)),
                    ("details", value(details.map(str::to_string))),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        let updated = updated
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        debug_assert_eq!(current.name, updated.name);
        Ok(Self::row(updated))
    }

    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow> {
        Self::validate_text(Some(reason), "reason", 8 * 1024)?;
        Self::validate_text(Some(actor), "actor", 128)?;
        if reason.trim().is_empty() || actor.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "reason and actor must be non-empty".into(),
            ));
        }
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        if current.state == "archived" {
            return Err(PhoenixError::Invalid(
                "an archived bot cannot be paused".into(),
            ));
        }
        if current.paused_at.is_some() {
            return Ok(Self::row(current));
        }
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $updated = UPDATE $id SET paused_reason = $reason, paused_at = time::now(), updated_at = time::now(), event_seq = (event_seq ?? 0) + 1 WHERE owner_id = $owner AND paused_at = NONE RETURN AFTER; IF array::len($updated) > 0 { CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'bot', entity_id: $bot_id, seq: $updated[0].event_seq, kind: 'bot.paused', from_state: NONE, to_state: NONE, actor: $actor, message: $reason, payload: '{}', created_at: time::now() }; }; COMMIT TRANSACTION;",
            vec![("id", value(Self::id(id))), ("owner", value(self.owner_id.clone())), ("reason", value(reason.to_string())), ("event_id", value(uuid::Uuid::new_v4().to_string())), ("bot_id", value(id.to_string())), ("actor", value(actor.to_string()))]
        ).await.map_err(Self::storage_error)?;
        self.get_record(id)
            .await?
            .map(Self::row)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })
    }

    async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotRow> {
        Self::validate_text(Some(actor), "actor", 128)?;
        if actor.trim().is_empty() {
            return Err(PhoenixError::Invalid("actor must be non-empty".into()));
        }
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        if current.paused_at.is_none() {
            return Ok(Self::row(current));
        }
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $updated = UPDATE $id SET paused_reason = NONE, paused_at = NONE, updated_at = time::now(), event_seq = (event_seq ?? 0) + 1 WHERE owner_id = $owner AND paused_at != NONE RETURN AFTER; IF array::len($updated) > 0 { CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'bot', entity_id: $bot_id, seq: $updated[0].event_seq, kind: 'bot.resumed', from_state: NONE, to_state: NONE, actor: $actor, message: NONE, payload: '{}', created_at: time::now() }; }; COMMIT TRANSACTION;",
            vec![("id", value(Self::id(id))), ("owner", value(self.owner_id.clone())), ("event_id", value(uuid::Uuid::new_v4().to_string())), ("bot_id", value(id.to_string())), ("actor", value(actor.to_string()))]
        ).await.map_err(Self::storage_error)?;
        self.get_record(id)
            .await?
            .map(Self::row)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })
    }

    async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotRow> {
        Self::validate_text(Some(actor), "actor", 128)?;
        if actor.trim().is_empty() {
            return Err(PhoenixError::Invalid("actor must be non-empty".into()));
        }
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        if current.state == "active" {
            return Ok(Self::row(current));
        }
        if current.state != "sleeping" {
            return Err(PhoenixError::Invalid(format!(
                "cannot wake bot from state `{}`",
                current.state
            )));
        }
        if current.paused_at.is_some() {
            return Err(PhoenixError::Invalid(
                "cannot wake a paused bot for task dispatch".into(),
            ));
        }
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $updated = UPDATE $id SET state = 'active', updated_at = time::now(), event_seq = (event_seq ?? 0) + 1 WHERE owner_id = $owner AND state = 'sleeping' AND paused_at = NONE RETURN AFTER; IF array::len($updated) > 0 { CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'bot', entity_id: $bot_id, seq: $updated[0].event_seq, kind: 'bot.state_changed', from_state: 'sleeping', to_state: 'active', actor: $actor, message: 'woken for an accepted task handoff', payload: '{}', created_at: time::now() }; }; COMMIT TRANSACTION;",
            vec![("id", value(Self::id(id))), ("owner", value(self.owner_id.clone())), ("event_id", value(uuid::Uuid::new_v4().to_string())), ("bot_id", value(id.to_string())), ("actor", value(actor.to_string()))]
        ).await.map_err(Self::storage_error)?;
        let updated = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        if updated.state != "active" {
            return Err(PhoenixError::Invalid(format!(
                "bot `{id}` changed state while it was being woken"
            )));
        }
        Ok(Self::row(updated))
    }

    async fn archive_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow> {
        Self::validate_text(Some(reason), "reason", 8 * 1024)?;
        Self::validate_text(Some(actor), "actor", 128)?;
        if reason.trim().is_empty() || actor.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "reason and actor must be non-empty".into(),
            ));
        }
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        if current.state == "archived" {
            return Ok(Self::row(current));
        }
        let previous_state = current.state.clone();
        self.core
            .engine()
            .execute_with(
                "BEGIN TRANSACTION; LET $updated = UPDATE $id SET state = 'archived', archived_at = time::now(), updated_at = time::now(), event_seq = (event_seq ?? 0) + 1 WHERE owner_id = $owner AND state != 'archived' RETURN AFTER; IF array::len($updated) > 0 { CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'bot', entity_id: $bot_id, seq: $updated[0].event_seq, kind: 'bot.archived', from_state: $from_state, to_state: 'archived', actor: $actor, message: $reason, payload: '{}', created_at: time::now() }; }; COMMIT TRANSACTION;",
                vec![
                    ("id", value(Self::id(id))),
                    ("owner", value(self.owner_id.clone())),
                    ("reason", value(reason.to_string())),
                    ("from_state", value(previous_state)),
                    ("event_id", value(uuid::Uuid::new_v4().to_string())),
                    ("bot_id", value(id.to_string())),
                    ("actor", value(actor.to_string())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        self.get_record(id)
            .await?
            .map(Self::row)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })
    }

    async fn delete_bot(&self, id: &str, actor: &str) -> Result<bool> {
        Self::validate_text(Some(actor), "actor", 128)?;
        if actor.trim().is_empty() {
            return Err(PhoenixError::Invalid("actor must be non-empty".into()));
        }
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            })?;
        self.core
            .engine()
            .execute_with(
                "BEGIN TRANSACTION; \
                 LET $bumped = UPDATE $id SET event_seq = (event_seq ?? 0) + 1 RETURN AFTER; \
                 CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'bot', entity_id: $bot_id, seq: $bumped[0].event_seq, kind: 'bot.deleted', from_state: $from_state, to_state: NONE, actor: $actor, message: 'bot deleted', payload: '{}', created_at: time::now() }; \
                 DELETE FROM bot_model_config WHERE owner_id = $owner AND bot_name = $name; \
                 DELETE FROM bot_routine WHERE owner_id = $owner AND bot_name = $name; \
                 DELETE FROM bot WHERE id = $id AND owner_id = $owner; \
                 COMMIT TRANSACTION;",
                vec![
                    ("id", value(Self::id(id))),
                    ("owner", value(self.owner_id.clone())),
                    ("event_id", value(uuid::Uuid::new_v4().to_string())),
                    ("bot_id", value(id.to_string())),
                    ("from_state", value(current.state.clone())),
                    ("actor", value(actor.to_string())),
                    ("name", value(current.name.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(true)
    }

    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>> {
        if self.get_record(bot_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: bot_id.to_string(),
            });
        }
        let rows: Vec<ProfileRevisionRecord> = self.core.engine().query_with(
            "SELECT * FROM bot_profile_revision WHERE owner_id = $owner AND bot_id = $id ORDER BY revision DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(Self::id(bot_id))), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::revision_row).collect())
    }

    async fn bot_usage_totals(&self, bot_id: &str) -> Result<BotUsageTotals> {
        if self.get_record(bot_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: bot_id.to_string(),
            });
        }
        let rows: Vec<BotUsageTotalsRecord> = self.core.engine().query_with(
            "SELECT count() AS runs, math::sum(tokens_in) AS input_tokens, math::sum(tokens_out) AS output_tokens, math::sum(cost_micros) AS cost_micros FROM usage_record WHERE owner_id = $owner AND run_id IN (SELECT VALUE record_id FROM run WHERE owner_id = $owner AND agent_id = $bot_id) GROUP ALL;",
            vec![("owner", value(self.owner_id.clone())), ("bot_id", value(bot_id.to_string()))],
        ).await.map_err(Self::storage_error)?;
        let totals = rows.into_iter().next();
        Ok(totals
            .map(|row| BotUsageTotals {
                runs: row.runs,
                input_tokens: row.input_tokens,
                output_tokens: row.output_tokens,
                cost_micros: row.cost_micros,
            })
            .unwrap_or_default())
    }

    async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<u64> {
        let record = match self.get_record(bot_id).await? {
            Some(r) => r,
            None => {
                return Err(PhoenixError::NotFound {
                    entity: "bot",
                    id: bot_id.to_string(),
                });
            }
        };
        let bot = record.id;
        let rows: Vec<CountRecord> = self.core.engine().query_with(
            "SELECT count() AS total FROM agent_message WHERE owner_id = $owner AND from_bot != $bot AND status = 'unread' AND (to_bot = $bot OR (to_bot = NONE AND swarm_id IN (SELECT VALUE in FROM swarm_member WHERE out = $bot AND in.owner_id = $owner))) GROUP ALL;",
            vec![("owner", value(self.owner_id.clone())), ("bot", value(bot))],
        ).await.map_err(Self::storage_error)?;
        Ok(rows
            .into_iter()
            .next()
            .map(|row| row.total.max(0) as u64)
            .unwrap_or(0))
    }

    async fn bot_events(&self, bot_id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        let record = match self.get_record(bot_id).await? {
            Some(r) => r,
            None => {
                return Err(PhoenixError::NotFound {
                    entity: "bot",
                    id: bot_id.to_string(),
                });
            }
        };
        let rows: Vec<WorkforceEventRecord> = self.core.engine().query_with(
            "SELECT * FROM workforce_event WHERE owner_id = $owner AND entity_kind = 'bot' AND (entity_id = $id OR entity_id = $name) ORDER BY seq DESC LIMIT $limit;",
            vec![
                ("owner", value(self.owner_id.clone())),
                ("id", value(record.record_id)),
                ("name", value(record.name)),
                ("limit", value(limit.clamp(1, 500) as i64)),
            ],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::event_row).collect())
    }

    async fn get_kill_switch(&self) -> Result<KillSwitchRow> {
        let rows: Vec<KillSwitchRecord> = self
            .core
            .engine()
            .query_with("SELECT * FROM kill_switch:global LIMIT 1;", vec![])
            .await
            .map_err(Self::storage_error)?;
        Ok(rows
            .into_iter()
            .next()
            .map(|row| KillSwitchRow {
                active: row.active,
                reason: row.reason,
                changed_at: Some(row.changed_at.to_string()),
            })
            .unwrap_or(KillSwitchRow {
                active: false,
                reason: None,
                changed_at: None,
            }))
    }

    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchRow> {
        Self::validate_text(reason, "reason", 8 * 1024)?;
        Self::validate_text(Some(actor), "actor", 128)?;
        if actor.trim().is_empty() {
            return Err(PhoenixError::Invalid("actor must be non-empty".into()));
        }
        if active && reason.map_or(true, |text| text.trim().is_empty()) {
            return Err(PhoenixError::Invalid(
                "engaging the kill switch requires a reason".into(),
            ));
        }
        let record: KillSwitchRecord = KillSwitchRecord {
            id: RecordId::new("kill_switch", "global"),
            record_id: "global".into(),
            active,
            reason: reason.map(str::to_string),
            actor: Some(actor.to_string()),
            event_seq: 0,
            changed_at: Datetime::now(),
        };
        let event_id = uuid::Uuid::new_v4().to_string();
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $switch = UPSERT kill_switch:global SET record_id = 'global', active = $active, reason = $reason, actor = $actor, changed_at = time::now(), event_seq += 1 RETURN AFTER; CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'kill_switch', entity_id: 'global', seq: $switch[0].event_seq, kind: IF $active { 'kill_switch.engaged' } ELSE { 'kill_switch.disengaged' }, from_state: NONE, to_state: IF $active { 'active' } ELSE { 'inactive' }, actor: $actor, message: $reason, payload: '{}', created_at: time::now() }; COMMIT TRANSACTION;",
            vec![("active", value(active)), ("reason", value(reason.map(str::to_string))), ("actor", value(actor.to_string())), ("owner", value(self.owner_id.clone())), ("event_id", value(event_id))],
        ).await.map_err(Self::storage_error)?;
        Ok(KillSwitchRow {
            active,
            reason: record.reason,
            changed_at: Some(record.changed_at.to_string()),
        })
    }

    async fn create_bot_profile_proposal(
        &self,
        bot_id: &str,
        base_version: i64,
        proposed_soul: Option<&str>,
        rationale: &str,
        evidence: Option<&str>,
        proposer: &str,
    ) -> Result<BotProfileProposalRow> {
        Self::validate_text(Some(rationale), "rationale", 32 * 1024)?;
        Self::validate_text(Some(proposer), "proposer", 128)?;
        if proposed_soul.is_some() {
            Self::validate_text(proposed_soul, "proposed_soul", 256 * 1024)?;
        }
        let record_id = RecordId::new("bot_profile_proposal", uuid::Uuid::new_v4().to_string());
        let record = BotProfileProposalRecord {
            id: record_id.clone(),
            record_id: Self::key(&record_id),
            owner_id: self.owner_id.clone(),
            bot_id: bot_id.to_string(),
            base_version,
            proposed_soul: proposed_soul.map(str::to_string),
            rationale: rationale.to_string(),
            evidence: evidence.map(str::to_string),
            proposer: proposer.to_string(),
            state: "pending".into(),
            reviewer: None,
            review_note: None,
            created_at: Datetime::now(),
            reviewed_at: None,
        };
        let rows: Vec<BotProfileProposalRecord> = self
            .core
            .engine()
            .query_with(
                "CREATE $id CONTENT $record RETURN AFTER;",
                vec![("id", value(record.id.clone())), ("record", value(record))],
            )
            .await
            .map_err(Self::storage_error)?;
        let row = rows
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("proposal create returned no record".into()))?;
        Ok(Self::proposal_row(row))
    }

    async fn list_bot_profile_proposals(
        &self,
        bot_id: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotProfileProposalRow>> {
        let (sql, params) = match state {
            Some(state_filter) => (
                "SELECT * FROM bot_profile_proposal WHERE owner_id = $owner AND bot_id = $bot AND state = $state ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(bot_id.to_string())),
                    ("state", value(state_filter.to_string())),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            ),
            None => (
                "SELECT * FROM bot_profile_proposal WHERE owner_id = $owner AND bot_id = $bot ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("bot", value(bot_id.to_string())),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            ),
        };
        let rows: Vec<BotProfileProposalRecord> = self
            .core
            .engine()
            .query_with(sql, params)
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::proposal_row).collect())
    }

    async fn review_bot_profile_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
        approve: bool,
        reviewer: &str,
        review_note: Option<&str>,
    ) -> Result<BotProfileProposalRow> {
        Self::validate_text(Some(reviewer), "reviewer", 128)?;
        let proposals = self.list_bot_profile_proposals(bot_id, None, 500).await?;
        let proposal = proposals
            .into_iter()
            .find(|proposal| proposal.id == proposal_id)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot_profile_proposal",
                id: proposal_id.to_string(),
            })?;
        if proposal.state != "pending" {
            return Err(PhoenixError::Conflict(format!(
                "proposal '{proposal_id}' was already reviewed ({})",
                proposal.state
            )));
        }
        let now = Datetime::now();
        self.core
            .engine()
            .execute_with(
                "UPDATE type::record('bot_profile_proposal', $rid) SET state = $state, reviewer = $reviewer, review_note = $note, reviewed_at = time::now() WHERE owner_id = $owner;",
                vec![
                    ("rid", value(proposal_id.to_string())),
                    (
                        "state",
                        value(if approve { "approved" } else { "rejected" }.to_string()),
                    ),
                    ("reviewer", value(reviewer.to_string())),
                    ("note", value(review_note.map(str::to_string))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;

        if approve {
            if let Some(soul) = proposal.proposed_soul.as_deref() {
                self.patch_bot(
                    bot_id,
                    crate::BotPatch {
                        soul: Some(soul.to_string()),
                        ..Default::default()
                    },
                    reviewer,
                )
                .await?;
            }
        }

        let reviewed_at = now.to_string();
        Ok(BotProfileProposalRow {
            state: if approve {
                "approved".into()
            } else {
                "rejected".into()
            },
            reviewer: Some(reviewer.to_string()),
            review_note: review_note.map(str::to_string),
            reviewed_at: Some(reviewed_at),
            ..proposal
        })
    }

    async fn rollback_bot_profile(
        &self,
        bot_id: &str,
        target_revision: i64,
        actor: &str,
        _reason: &str,
    ) -> Result<(BotRow, BotProfileRevisionRow)> {
        let revisions = self.list_bot_profile_revisions(bot_id, 500).await?;
        let revision = revisions
            .into_iter()
            .find(|revision| revision.revision == target_revision)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "bot_profile_revision",
                id: target_revision.to_string(),
            })?;
        let soul = revision.soul.clone().ok_or_else(|| {
            PhoenixError::Invalid(format!(
                "revision {target_revision} carries no soul to restore"
            ))
        })?;
        let bot = self
            .patch_bot(
                bot_id,
                crate::BotPatch {
                    soul: Some(soul),
                    ..Default::default()
                },
                actor,
            )
            .await?;
        Ok((bot, revision))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_bot_with_metadata_survives_being_read_back() {
        let engine = crate::SurrealEngine::open_isolated().await.unwrap();
        let owner = SurrealBotRepository::new(SurrealCoreStore::new(engine), "local");
        let bot = owner
            .create_bot(BotSpec {
                name: "coded",
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: Some(&serde_json::json!({"behavior_mode": "advanced"})),
                actor: "operator",
            })
            .await
            .unwrap();
        let read = owner
            .get_bot(&bot.id)
            .await
            .unwrap()
            .expect("the bot is there");
        assert_eq!(
            read.metadata.as_deref(),
            Some("{\"behavior_mode\":\"advanced\"}")
        );
    }

    #[tokio::test]
    async fn bot_repository_is_owner_scoped_and_keeps_revision_events_and_kill_switch() {
        let engine = crate::SurrealEngine::open_isolated().await.unwrap();
        let core = SurrealCoreStore::new(engine);
        let owner = SurrealBotRepository::new(core.clone(), "bot-owner-a");
        let other = SurrealBotRepository::new(core, "bot-owner-b");
        let bot = owner
            .create_bot(BotSpec {
                name: "  coder-one ",
                display_name: None,
                role: "coder",
                soul: Some("first"),
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: None,
                actor: "operator",
            })
            .await
            .unwrap();

        assert_eq!(
            owner.get_bot(&bot.id).await.unwrap().unwrap().name,
            "coder-one"
        );
        assert!(other.get_bot(&bot.id).await.unwrap().is_none());
        assert!(other.get_bot_by_name("coder-one").await.unwrap().is_none());
        assert!(other.list_bots(None, None, 50).await.unwrap().is_empty());

        owner
            .core
            .engine()
            .execute_with(
                "UPDATE $id SET state = 'sleeping' WHERE owner_id = $owner;",
                vec![
                    ("id", value(SurrealBotRepository::id(&bot.id))),
                    ("owner", value("bot-owner-a".to_string())),
                ],
            )
            .await
            .unwrap();
        assert!(other.wake_bot(&bot.id, "operator").await.is_err());
        let awake = owner.wake_bot(&bot.id, "operator").await.unwrap();
        assert_eq!(awake.state, "active");
        assert_eq!(
            owner.wake_bot(&bot.id, "operator").await.unwrap().state,
            "active"
        );
        let wake_events = owner.bot_events(&bot.id, 20).await.unwrap();
        assert!(wake_events.iter().any(|event| {
            event.kind == "bot.state_changed"
                && event.from_state.as_deref() == Some("sleeping")
                && event.to_state.as_deref() == Some("active")
        }));

        let patched = owner
            .patch_bot(
                &bot.id,
                BotPatch {
                    soul: Some("second".into()),
                    ..BotPatch::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(patched.soul.as_deref(), Some("second"));
        let revisions = owner.list_bot_profile_revisions(&bot.id, 10).await.unwrap();
        assert_eq!(revisions.len(), 2);
        assert!(other.list_bot_profile_revisions(&bot.id, 10).await.is_err());

        owner
            .pause_bot(&bot.id, "maintenance", "operator")
            .await
            .unwrap();
        owner.resume_bot(&bot.id, "operator").await.unwrap();
        let events = owner.bot_events(&bot.id, 20).await.unwrap();
        assert!(events.iter().any(|event| event.kind == "bot.paused"));
        assert!(events.iter().any(|event| event.kind == "bot.resumed"));
        assert!(other.bot_events(&bot.id, 20).await.is_err());

        owner
            .set_kill_switch(true, Some("maintenance drill"), "operator")
            .await
            .unwrap();
        assert!(owner.get_kill_switch().await.unwrap().active);
        assert!(other.get_kill_switch().await.unwrap().active);
        owner
            .set_kill_switch(false, None, "operator")
            .await
            .unwrap();
    }

    /// Two tasks patch different fields of the same bot at the same time.
    /// Both build their patch from the same read, so without a version guard
    /// the losing write conflicts and its patch is dropped; with the guarded
    /// update the loser retries, re-reads and merges, and every patch bumps
    /// the version once.
    #[tokio::test]
    async fn concurrent_bot_patches_do_not_drop_fields() {
        let engine = crate::SurrealEngine::open_isolated().await.unwrap();
        let owner = SurrealBotRepository::new(SurrealCoreStore::new(engine), "local");
        let bot = owner
            .create_bot(BotSpec {
                name: "concurrent",
                display_name: None,
                role: "coder",
                soul: None,
                model: None,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 1,
                metadata: None,
                actor: "operator",
            })
            .await
            .unwrap();

        for round in 0..10i64 {
            let soul = format!("soul-round-{round}");
            let model = format!("model-round-{round}");
            let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(3));
            let first = {
                let owner = owner.clone();
                let barrier = barrier.clone();
                let id = bot.id.clone();
                let soul = soul.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    owner
                        .patch_bot(
                            &id,
                            BotPatch {
                                soul: Some(soul),
                                ..BotPatch::default()
                            },
                            "operator",
                        )
                        .await
                })
            };
            let second = {
                let owner = owner.clone();
                let barrier = barrier.clone();
                let id = bot.id.clone();
                let model = model.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    owner
                        .patch_bot(
                            &id,
                            BotPatch {
                                model: Some(model),
                                ..BotPatch::default()
                            },
                            "operator",
                        )
                        .await
                })
            };
            barrier.wait().await;
            first.await.unwrap().unwrap();
            second.await.unwrap().unwrap();

            let stored = owner.get_bot(&bot.id).await.unwrap().unwrap();
            assert_eq!(
                stored.soul.as_deref(),
                Some(soul.as_str()),
                "round {round}: the soul patch was lost"
            );
            assert_eq!(
                stored.model.as_deref(),
                Some(model.as_str()),
                "round {round}: the model patch was lost"
            );
            assert_eq!(
                stored.version,
                1 + 2 * (round + 1),
                "round {round}: a concurrent patch lost its version increment"
            );
        }
    }
}

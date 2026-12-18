use crate::{
    SwarmBudget, SwarmMemberRow, SwarmPlanRevisionRow, SwarmRepository, SwarmRow, SwarmSpec,
    SwarmStrategy, SwarmTaskRow, TaskRepository, WorkforceEventRow,
};
use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result, SpecialistRole, SwarmId, SwarmState, TaskId, TaskState};
use std::{
    collections::HashSet,
    str::FromStr,
    sync::Arc,
};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::{engine::value, error::SurrealError, repositories::core::{GoalTaskPlanApproval, TaskRecord}, SurrealCoreStore};

#[derive(Debug, Clone, SurrealValue)]
struct SwarmRecord {
    record_id: String,
    owner_id: String,
    goal_id: Option<RecordId>,
    name: Option<String>,
    state: String,
    strategy: String,
    max_concurrency: i64,
    budget: Option<String>,
    plan_summary: Option<String>,
    result: Option<String>,
    error: Option<String>,
    terminal_reason: Option<String>,
    event_seq: i64,
    created_at: Datetime,
    updated_at: Datetime,
    started_at: Option<Datetime>,
    ended_at: Option<Datetime>,
}
#[derive(Debug, Clone, SurrealValue)]
struct MemberRecord {
    swarm_id: String,
    bot_id: String,
    role: Option<String>,
    state: String,
    joined_at: Datetime,
}
#[derive(Debug, Clone, SurrealValue)]
struct AssignmentRecord {
    task_id: String,
    assigned_bot: Option<RecordId>,
}
#[derive(Debug, Clone, SurrealValue)]
struct HandoffBotRecord {
    state: String,
    paused_at: Option<Datetime>,
}
#[derive(Debug, Clone, SurrealValue)]
struct TaskEventSequenceRecord {
    seq: i64,
}
#[derive(Debug, Clone, SurrealValue)]
struct CountRecord {
    total: i64,
}
#[derive(Debug, Clone, SurrealValue)]
struct ExistsRecord {
    record_id: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct MemberDispatchRecord {
    bot_id: String,
    role: Option<String>,
    bot_role: Option<String>,
    state: String,
    paused_at: Option<Datetime>,
}
#[derive(Debug, Clone, SurrealValue)]
struct CandidateTaskRecord {
    id: RecordId,
    record_id: String,
    role: Option<String>,
    priority: i64,
    created_at: Datetime,
}
#[derive(Debug, Clone, SurrealValue)]
struct SettledTaskRecord {
    state: String,
    attempts: i64,
    tokens_in: i64,
    tokens_out: i64,
    cost_micros: i64,
}
#[derive(Debug, Clone, SurrealValue)]
struct EventRecord {
    record_id: String,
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
pub struct SwarmPlanRevisionRecord {
    record_id: String,
    swarm_id: RecordId,
    pub(super) version: i64,
    pub(super) base_version: i64,
    state: String,
    plan_json: String,
    rationale: String,
    proposer: String,
    reviewer: Option<String>,
    review_note: Option<String>,
    created_at: Datetime,
    reviewed_at: Option<Datetime>,
}
#[derive(Debug, Clone, SurrealValue)]
pub struct PlanVersionRecord {
    pub(super) version: i64,
}

#[derive(Clone)]
pub struct SurrealSwarmRepository {
    core: SurrealCoreStore,
    owner_id: String,
    tasks: Arc<dyn TaskRepository>,
}

const MAX_SWARM_MEMBERS: usize = 32;
const MAX_SWARM_CONCURRENCY: u32 = 16;

impl SurrealSwarmRepository {
    pub fn new(
        core: SurrealCoreStore,
        owner_id: impl Into<String>,
        tasks: Arc<dyn TaskRepository>,
    ) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
            tasks,
        }
    }
    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, RecordIdKey::String(key.to_owned()))
    }
    fn key(id: &RecordId) -> String {
        super::common::record_key_from_id(id)
    }
    fn error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
    fn row(record: SwarmRecord) -> SwarmRow {
        SwarmRow {
            id: record.record_id,
            goal_id: record.goal_id.as_ref().map(Self::key).unwrap_or_default(),
            name: record.name,
            state: record.state,
            strategy: record.strategy,
            max_concurrency: record.max_concurrency,
            budget: record.budget,
            plan_summary: record.plan_summary,
            result: record.result,
            error: record.error,
            terminal_reason: record.terminal_reason,
            created_at: record.created_at.to_string(),
            updated_at: Some(record.updated_at.to_string()),
            started_at: record.started_at.map(|value| value.to_string()),
            ended_at: record.ended_at.map(|value| value.to_string()),
        }
    }
    fn plan_row(record: SwarmPlanRevisionRecord) -> SwarmPlanRevisionRow {
        SwarmPlanRevisionRow {
            id: record.record_id,
            swarm_id: Self::key(&record.swarm_id),
            version: record.version,
            base_version: record.base_version,
            state: record.state,
            plan_json: record.plan_json,
            rationale: record.rationale,
            proposer: record.proposer,
            reviewer: record.reviewer,
            review_note: record.review_note,
            created_at: record.created_at.to_string(),
            reviewed_at: record.reviewed_at.map(|value| value.to_string()),
        }
    }
    async fn get_record(&self, id: &str) -> Result<Option<SwarmRecord>> {
        self.core
            .engine()
            .query_with(
                "SELECT * FROM swarm WHERE id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(Self::id("swarm", id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::error)
            .map(|rows: Vec<SwarmRecord>| rows.into_iter().next())
    }
    fn not_found(id: &str) -> PhoenixError {
        PhoenixError::NotFound {
            entity: "swarm",
            id: id.to_owned(),
        }
    }

    fn validate_role(role: &str) -> Result<()> {
        phoenix_core::SpecialistRole::parse(role)
            .map(|_| ())
            .ok_or_else(|| {
                PhoenixError::Invalid(format!(
                    "unknown specialist role `{role}`; query /api/agents for available roles"
                ))
            })
    }
}

#[async_trait]
impl SwarmRepository for SurrealSwarmRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository> {
        Arc::new(Self::new(
            self.core.clone(),
            owner_id.to_owned(),
            self.tasks.clone(),
        ))
    }

    async fn create_swarm(&self, spec: SwarmSpec<'_>) -> Result<SwarmRow> {
        let SwarmSpec {
            goal_id,
            strategy,
            name,
            max_concurrency,
            budget,
            plan_summary,
            members,
            actor,
        } = spec;
        if !(1..=MAX_SWARM_CONCURRENCY).contains(&max_concurrency)
            || members.is_empty()
            || members.len() > MAX_SWARM_MEMBERS
        {
            return Err(PhoenixError::Invalid(format!(
                "a swarm needs 1..={MAX_SWARM_CONCURRENCY} concurrency and 1..={MAX_SWARM_MEMBERS} member bots"
            )));
        }
        if max_concurrency > 16 || members.len() > 32 {
            return Err(PhoenixError::Invalid(
                "swarm max_concurrency must be 1..16 and a swarm may have at most 32 members"
                    .into(),
            ));
        }
        if name.is_some_and(|value| value.len() > 96)
            || plan_summary.is_some_and(|value| value.len() > 4096)
        {
            return Err(PhoenixError::Invalid(
                "swarm name or plan summary exceeds its size limit".into(),
            ));
        }
        if strategy == SwarmStrategy::SequentialWorkflow && max_concurrency != 1 {
            return Err(PhoenixError::Invalid(
                "sequential_workflow swarms require max_concurrency = 1".into(),
            ));
        }
        let mut seen = HashSet::new();
        for (bot_id, role) in members {
            if !seen.insert(bot_id.clone()) {
                return Err(PhoenixError::Invalid(
                    "a bot is listed more than once".into(),
                ));
            }
            if role
                .as_deref()
                .is_some_and(|role| SpecialistRole::parse(role).is_none())
            {
                return Err(PhoenixError::Invalid("unknown swarm member role".into()));
            }
        }
        for (_, role) in members {
            if let Some(role) = role {
                Self::validate_role(role)?;
            }
        }
        if self.tasks.get_goal(goal_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            });
        }
        for (bot_id, _) in members {
            if self.core.engine().query_with::<ExistsRecord>("SELECT record_id FROM bot WHERE id = $bot AND owner_id = $owner AND state != 'archived' LIMIT 1;", vec![("bot", value(Self::id("bot", bot_id))), ("owner", value(self.owner_id.clone()))]).await.map_err(Self::error)?.is_empty() { return Err(PhoenixError::NotFound { entity: "bot", id: bot_id.clone() }); }
        }
        let id = SwarmId::new().to_string();
        let budget = budget
            .map(|budget| {
                serde_json::to_string(&budget).map_err(|e| PhoenixError::Invalid(e.to_string()))
            })
            .transpose()?;
        let goal = Self::id("goal", &goal_id.to_string());
        let swarm = Self::id("swarm", &id);
        let owner = self.owner_id.clone();
        let record_id = id.clone();
        let name = name.map(str::to_owned);
        let summary = plan_summary.map(str::to_owned);
        let actor = actor.to_owned();
        let payload = serde_json::json!({"goal_id":goal_id.to_string(),"members":members.iter()
            .map(|(id, role)| serde_json::json!({"bot_id":id,"role":role})).collect::<Vec<_>>()})
        .to_string();
        let members: Vec<_> = members
            .iter()
            .map(|(id, role)| (Self::id("bot", id), role.clone()))
            .collect();
        self.core.engine().transaction(move |transaction| Box::pin(async move {
            let goals: Vec<ExistsRecord> = super::task_dispatch::query(transaction,
                "SELECT record_id FROM $goal WHERE owner_id = $owner;",
                vec![("goal", value(goal.clone())), ("owner", value(owner.clone()))],
            ).await?;
            if goals.is_empty() { return Err(crate::SurrealError::Record("swarm goal disappeared or changed owner".into())); }
            for (bot, _) in &members {
                let bots: Vec<ExistsRecord> = super::task_dispatch::query(transaction,
                    "SELECT record_id FROM $bot WHERE owner_id = $owner AND state != 'archived';",
                    vec![("bot", value(bot.clone())), ("owner", value(owner.clone()))],
                ).await?;
                if bots.is_empty() { return Err(crate::SurrealError::Record("swarm member disappeared or changed owner".into())); }
            }
            let _: Vec<ExistsRecord> = super::task_dispatch::query(transaction,
                "CREATE $swarm SET record_id = $id, owner_id = $owner, goal_id = $goal, name = $name, state = 'planning', strategy = $strategy, max_concurrency = $concurrency, budget = $budget, plan_summary = $summary, event_seq = 1, created_at = time::now(), updated_at = time::now() RETURN record_id;",
                vec![("swarm", value(swarm.clone())), ("id", value(record_id.clone())), ("owner", value(owner.clone())),
                    ("goal", value(goal)), ("name", crate::engine::optional(name)), ("strategy", value(strategy.as_str())),
                    ("concurrency", value(i64::from(max_concurrency))), ("budget", crate::engine::optional(budget)),
                    ("summary", crate::engine::optional(summary))],
            ).await?;
            let event_id = uuid::Uuid::new_v4().to_string();
            let _: Vec<ExistsRecord> = super::task_dispatch::query(transaction,
                "CREATE $event SET record_id = $id, owner_id = $owner, entity_kind = 'swarm', entity_id = $swarm_id, seq = 1, kind = 'swarm.created', to_state = 'planning', actor = $actor, payload = $payload, created_at = time::now() RETURN record_id;",
                vec![("event", value(Self::id("workforce_event", &event_id))), ("id", value(event_id)),
                    ("owner", value(owner.clone())), ("swarm_id", value(record_id)), ("actor", value(actor)), ("payload", value(payload))],
            ).await?;
            for (bot, role) in members {
                let _: Vec<surrealdb::types::Value> = super::task_dispatch::query(transaction,
                    "RELATE $swarm->swarm_member->$bot SET owner_id = $owner, kind = 'member', weight = 1, role = $role, state = 'active', created_at = time::now(), joined_at = time::now();",
                    vec![("swarm", value(swarm.clone())), ("bot", value(bot)), ("owner", value(owner.clone())), ("role", crate::engine::optional(role))],
                ).await?;
            }
            Ok(())
        })).await.map_err(Self::error)?;
        self.get_swarm(&id)
            .await?
            .ok_or_else(|| Self::not_found(&id))
    }

    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>> {
        self.get_record(id).await.map(|row| row.map(Self::row))
    }
    async fn list_swarms(
        &self,
        goal_id: Option<GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRow>> {
        if state.is_some_and(|state| SwarmState::parse(state).is_none()) {
            return Err(PhoenixError::Invalid("unknown swarm state".into()));
        }
        let rows: Vec<SwarmRecord> = self.core.engine().query_with("SELECT * FROM swarm WHERE owner_id = $owner AND ($goal = NONE OR goal_id = $goal) AND ($state = NONE OR state = $state) ORDER BY created_at DESC LIMIT $limit;", vec![("owner", value(self.owner_id.clone())), ("goal", value(goal_id.map(|id| Self::id("goal", &id.to_string())))), ("state", value(state.map(str::to_owned))), ("limit", value(limit.clamp(1, 500) as i64))]).await.map_err(Self::error)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }
    async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<SwarmMemberRow>> {
        if self.get_record(swarm_id).await?.is_none() {
            return Err(Self::not_found(swarm_id));
        }
        let rows: Vec<MemberRecord> = self.core.engine().query_with("SELECT in.record_id AS swarm_id, out.record_id AS bot_id, role, state, joined_at FROM swarm_member WHERE in = $swarm AND in.owner_id = $owner ORDER BY joined_at ASC, out.record_id ASC;", vec![("swarm", value(Self::id("swarm", swarm_id))), ("owner", value(self.owner_id.clone()))]).await.map_err(Self::error)?;
        Ok(rows
            .into_iter()
            .map(|row| SwarmMemberRow {
                swarm_id: row.swarm_id,
                bot_id: row.bot_id,
                role: row.role,
                state: row.state,
                joined_at: row.joined_at.to_string(),
            })
            .collect())
    }
    async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>> {
        if self.get_record(swarm_id).await?.is_none() {
            return Err(Self::not_found(swarm_id));
        }
        let rows: Vec<AssignmentRecord> = self.core.engine().query_with("SELECT out.record_id AS task_id, out.assigned_bot AS assigned_bot FROM task_swarm WHERE in = $swarm AND in.owner_id = $owner ORDER BY out.created_at ASC, out.record_id ASC LIMIT 500;", vec![("swarm", value(Self::id("swarm", swarm_id))), ("owner", value(self.owner_id.clone()))]).await.map_err(Self::error)?;
        let mut tasks = Vec::new();
        for row in rows {
            let id = TaskId::from_str(&row.task_id)
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            if let Some(task) = self.tasks.get_task(id).await? {
                tasks.push(SwarmTaskRow {
                    assigned_bot: row.assigned_bot.as_ref().map(Self::key),
                    task,
                });
            }
        }
        Ok(tasks)
    }

    async fn record_swarm_task_checkpoint(
        &self,
        swarm_id: &str,
        task_id: &str,
        actor: &str,
        summary: &str,
        artifacts: &serde_json::Value,
    ) -> Result<()> {
        let artifacts_array = artifacts
            .as_array()
            .ok_or_else(|| PhoenixError::Invalid("checkpoint artifacts must be an array".into()))?;
        let artifacts_json = serde_json::to_string(artifacts)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if actor.trim().is_empty()
            || actor.len() > 256
            || summary.trim().is_empty()
            || summary.len() > 8 * 1024
            || artifacts_array.len() > 32
            || artifacts_array
                .iter()
                .any(|item| !item.is_string() && !item.is_object())
            || artifacts_json.len() > 16 * 1024
        {
            return Err(PhoenixError::Invalid(
                "checkpoint actor, summary, or artifacts exceed their allowed bounds".into(),
            ));
        }
        let swarm = Self::id("swarm", swarm_id);
        let task = Self::id("task", task_id);
        let event = uuid::Uuid::new_v4().to_string();
        let summary = summary.trim().to_owned();
        let payload = serde_json::json!({
            "task_id": task_id,
            "summary": summary,
            "artifacts": artifacts,
        })
        .to_string();
        self.core
            .engine()
            .execute_with(
                "BEGIN TRANSACTION; LET $current = SELECT * FROM $swarm WHERE owner_id = $owner; IF array::len($current) = 0 { THROW 'swarm not found'; }; LET $assignment = SELECT * FROM task_swarm WHERE in = $swarm AND out = $task AND in.owner_id = $owner AND out.owner_id = $owner; IF array::len($assignment) = 0 { THROW 'task is not assigned to this swarm'; }; LET $updated = UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner RETURN AFTER; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $updated[0].event_seq, kind: 'task.checkpoint', from_state: NONE, to_state: NONE, actor: $actor, message: $summary, payload: $payload, created_at: time::now() }; COMMIT TRANSACTION;",
                vec![
                    ("swarm", value(swarm)),
                    ("task", value(task)),
                    ("swarm_key", value(swarm_id.to_owned())),
                    ("owner", value(self.owner_id.clone())),
                    ("actor", value(actor.to_owned())),
                    ("summary", value(summary)),
                    ("payload", value(payload)),
                    ("event", value(event)),
                ],
            )
            .await
            .map_err(Self::error)
    }

    async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> Result<Vec<SwarmPlanRevisionRow>> {
        if self.get_record(swarm_id).await?.is_none() {
            return Err(Self::not_found(swarm_id));
        }
        let rows: Vec<SwarmPlanRevisionRecord> = self.core.engine().query_with(
            "SELECT * FROM swarm_plan_revision WHERE owner_id = $owner AND swarm_id = $swarm ORDER BY version DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("swarm", value(Self::id("swarm", swarm_id))), ("limit", value(limit.clamp(1, 200) as i64))],
        ).await.map_err(Self::error)?;
        Ok(rows.into_iter().map(Self::plan_row).collect())
    }

    async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> Result<SwarmPlanRevisionRow> {
        if base_version < 0
            || plan_json.len() > 128 * 1024
            || rationale.trim().is_empty()
            || rationale.len() > 8 * 1024
            || proposer.trim().is_empty()
        {
            return Err(PhoenixError::Invalid(
                "invalid swarm plan proposal or its bounds".into(),
            ));
        }
        serde_json::from_str::<serde_json::Value>(plan_json).map_err(|error| {
            PhoenixError::Invalid(format!("plan_json must be valid JSON: {error}"))
        })?;
        let swarm = self
            .get_record(swarm_id)
            .await?
            .ok_or_else(|| Self::not_found(swarm_id))?;
        if swarm.state != "planning" {
            return Err(PhoenixError::Invalid(
                "shared plan proposals are only accepted while a swarm is planning".into(),
            ));
        }
        let swarm_record = Self::id("swarm", swarm_id);
        let approved: Vec<PlanVersionRecord> = self.core.engine().query_with("SELECT version FROM swarm_plan_revision WHERE owner_id = $owner AND swarm_id = $swarm AND state = 'approved' ORDER BY version DESC LIMIT 1;", vec![("owner", value(self.owner_id.clone())), ("swarm", value(swarm_record.clone()))]).await.map_err(Self::error)?;
        let current = approved.first().map_or(0, |row| row.version);
        if base_version != current {
            return Err(PhoenixError::Invalid(format!(
                "stale plan base version {base_version}; current approved version is {current}"
            )));
        }
        let all: Vec<PlanVersionRecord> = self.core.engine().query_with("SELECT version FROM swarm_plan_revision WHERE owner_id = $owner AND swarm_id = $swarm ORDER BY version DESC LIMIT 1;", vec![("owner", value(self.owner_id.clone())), ("swarm", value(swarm_record.clone()))]).await.map_err(Self::error)?;
        let version = all.first().map_or(1, |row| row.version + 1);
        let id = uuid::Uuid::now_v7().to_string();
        let event = uuid::Uuid::new_v4().to_string();
        let payload =
            serde_json::json!({"revision_id":id,"version":version,"base_version":base_version})
                .to_string();
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $current = SELECT * FROM swarm WHERE id = $swarm AND owner_id = $owner AND state = 'planning'; IF array::len($current) = 0 { THROW 'swarm is missing or no longer planning'; }; LET $approved = SELECT version FROM swarm_plan_revision WHERE owner_id = $owner AND swarm_id = $swarm AND state = 'approved' ORDER BY version DESC LIMIT 1; IF (IF array::len($approved) = 0 THEN 0 ELSE $approved[0].version END) != $base { THROW 'swarm plan base version changed'; }; LET $updated = UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner AND state = 'planning' RETURN AFTER; CREATE $revision CONTENT { record_id: $revision_key, owner_id: $owner, swarm_id: $swarm, version: $version, base_version: $base, state: 'pending', plan_json: $plan_json, rationale: $rationale, proposer: $proposer, reviewer: NONE, review_note: NONE, created_at: time::now(), reviewed_at: NONE }; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $updated[0].event_seq, kind: 'swarm.plan_proposed', from_state: NONE, to_state: NONE, actor: $proposer, message: NONE, payload: $payload, created_at: time::now() }; COMMIT TRANSACTION;",
            vec![("swarm", value(swarm_record)), ("swarm_key", value(swarm_id.to_owned())), ("owner", value(self.owner_id.clone())), ("revision", value(Self::id("swarm_plan_revision", &id))), ("revision_key", value(id.clone())), ("version", value(version)), ("base", value(base_version)), ("plan_json", value(plan_json.to_owned())), ("rationale", value(rationale.to_owned())), ("proposer", value(proposer.to_owned())), ("event", value(event)), ("payload", value(payload))],
        ).await.map_err(Self::error)?;
        let record: Vec<SwarmPlanRevisionRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM swarm_plan_revision WHERE id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(Self::id("swarm_plan_revision", &id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::error)?;
        record
            .into_iter()
            .next()
            .map(Self::plan_row)
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "swarm plan proposal was written but could not be read back".into(),
                )
            })
    }

    async fn review_swarm_plan(
        &self,
        swarm_id: &str,
        revision_id: &str,
        approve: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> Result<SwarmPlanRevisionRow> {
        if reviewer.trim().is_empty() || note.is_some_and(|note| note.len() > 8 * 1024) {
            return Err(PhoenixError::Invalid(
                "invalid reviewer or review note".into(),
            ));
        }
        let swarm = self
            .get_record(swarm_id)
            .await?
            .ok_or_else(|| Self::not_found(swarm_id))?;
        let revision: Vec<SwarmPlanRevisionRecord> = self.core.engine().query_with("SELECT * FROM swarm_plan_revision WHERE id = $id AND swarm_id = $swarm AND owner_id = $owner LIMIT 1;", vec![("id", value(Self::id("swarm_plan_revision", revision_id))), ("swarm", value(Self::id("swarm", swarm_id))), ("owner", value(self.owner_id.clone()))]).await.map_err(Self::error)?;
        let revision = revision
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm plan revision",
                id: revision_id.to_owned(),
            })?;
        if revision.state != "pending" {
            return Err(PhoenixError::Invalid(
                "only pending plan revisions can be reviewed".into(),
            ));
        }
        if approve && swarm.state != "planning" {
            return Err(PhoenixError::Invalid(
                "a plan can only be approved while the swarm is planning".into(),
            ));
        }
        let next = if approve { "approved" } else { "rejected" };
        let kind = if approve {
            "swarm.plan_approved"
        } else {
            "swarm.plan_rejected"
        };
        let event = uuid::Uuid::new_v4().to_string();
        let payload =
            serde_json::json!({"revision_id":revision_id,"version":revision.version}).to_string();
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $revision = SELECT * FROM $revision_id WHERE owner_id = $owner AND swarm_id = $swarm AND state = 'pending'; IF array::len($revision) = 0 { THROW 'plan revision is missing or no longer pending'; }; LET $swarm_row = SELECT * FROM $swarm WHERE owner_id = $owner; IF array::len($swarm_row) = 0 { THROW 'swarm not found'; }; IF $approve AND $swarm_row[0].state != 'planning' { THROW 'plan can only be approved while swarm is planning'; }; LET $approved = SELECT version FROM swarm_plan_revision WHERE owner_id = $owner AND swarm_id = $swarm AND state = 'approved' ORDER BY version DESC LIMIT 1; IF $approve AND $revision[0].base_version != (IF array::len($approved) = 0 THEN 0 ELSE $approved[0].version END) { THROW 'plan revision is stale'; }; UPDATE $revision_id SET state = $next, reviewer = $reviewer, review_note = $note, reviewed_at = time::now() WHERE owner_id = $owner AND state = 'pending'; LET $updated_swarm = UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner RETURN AFTER; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $updated_swarm[0].event_seq, kind: $kind, from_state: NONE, to_state: NONE, actor: $reviewer, message: $note, payload: $payload, created_at: time::now() }; COMMIT TRANSACTION;",
            vec![("revision_id", value(Self::id("swarm_plan_revision", revision_id))), ("swarm", value(Self::id("swarm", swarm_id))), ("swarm_key", value(swarm_id.to_owned())), ("owner", value(self.owner_id.clone())), ("approve", value(approve)), ("next", value(next.to_owned())), ("reviewer", value(reviewer.to_owned())), ("note", crate::engine::optional(note.map(str::to_owned))), ("event", value(event)), ("kind", value(kind.to_owned())), ("payload", value(payload))],
        ).await.map_err(Self::error)?;
        let row: Vec<SwarmPlanRevisionRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM swarm_plan_revision WHERE id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(Self::id("swarm_plan_revision", revision_id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::error)?;
        row.into_iter().next().map(Self::plan_row).ok_or_else(|| {
            PhoenixError::Storage("reviewed swarm plan could not be read back".into())
        })
    }

    async fn approve_swarm_plan_with_tasks(
        &self,
        swarm_id: &str,
        revision_id: &str,
        reviewer: &str,
        note: Option<&str>,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(TaskId, Vec<TaskId>)>,
    ) -> Result<SwarmPlanRevisionRow> {
        let swarm = self
            .get_record(swarm_id)
            .await?
            .ok_or_else(|| Self::not_found(swarm_id))?;
        let goal_id = swarm.goal_id.as_ref().map(Self::key).unwrap_or_default();
        let mut records = Vec::with_capacity(tasks.len());
        for task in &tasks {
            records.push(TaskRecord {
                id: Self::id("task", &task.id),
                record_id: task.id.clone(),
                owner_id: self.owner_id.clone(),
                goal_id: Some(Self::id("goal", &goal_id)),
                parent_id: task.parent_id.as_deref().map(|id| Self::id("task", id)),
                title: task.title.clone(),
                description: task.description.clone(),
                state: task.state.clone(),
                role: task.role.clone(),
                priority: task.priority,
                acceptance: task.acceptance.clone(),
                lease_owner: None,
                lease_expires: None,
                attempt: task.attempts,
                max_attempts: task.max_attempts,
                model: task.model.clone(),
                result: None,
                error: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                assigned_bot: None,
                cancel_requested: false,
                owner_agent: None,
                board_id: task.board_id.clone(),
                column_id: task.column_id.clone(),
                project_id: task.project_id.clone(),
                project_name: task.project_name.clone(),
                company_id: task.company_id.clone(),
                blocked_reason: task.blocked_reason.clone(),
                evidence: task.evidence.clone(),
                deadline: task.deadline.clone(),
                progress: task.progress,
                payload: task.payload.clone(),
                created_at: Datetime::now(),
                updated_at: Datetime::now(),
            });
        }
        let dependencies = dependencies
            .into_iter()
            .map(|(task, parents)| {
                (
                    task.to_string(),
                    parents
                        .into_iter()
                        .map(|parent| parent.to_string())
                        .collect(),
                )
            })
            .collect::<Vec<_>>();
        self.core
            .apply_goal_task_plan_and_approve_swarm_revision(GoalTaskPlanApproval {
                owner_id: &self.owner_id,
                goal_id: &goal_id,
                swarm_id,
                revision_id,
                reviewer,
                note,
                plan_json: &plan_json,
                tasks: &records,
                dependencies: &dependencies,
                routes: &[],
            })
            .await
            .map_err(Self::error)?;
        let rows: Vec<SwarmPlanRevisionRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM swarm_plan_revision WHERE id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(Self::id("swarm_plan_revision", revision_id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::error)?;
        rows.into_iter().next().map(Self::plan_row).ok_or_else(|| {
            PhoenixError::Storage("approved swarm plan could not be read back".into())
        })
    }

    async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> Result<SwarmMemberRow> {
        let swarm = self
            .get_record(swarm_id)
            .await?
            .ok_or_else(|| Self::not_found(swarm_id))?;
        if swarm.state != "planning" {
            return Err(PhoenixError::Invalid(
                "members can only be added while a swarm is planning".into(),
            ));
        }
        if role.is_some_and(|role| SpecialistRole::parse(role).is_none()) {
            return Err(PhoenixError::Invalid("unknown swarm member role".into()));
        }
        let bot = Self::id("bot", bot_id);
        if self.core.engine().query_with::<ExistsRecord>(
            "SELECT record_id FROM bot WHERE id = $bot AND owner_id = $owner AND state != 'archived' LIMIT 1;",
            vec![("bot", value(bot.clone())), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?.is_empty() {
            return Err(PhoenixError::NotFound { entity: "bot", id: bot_id.to_owned() });
        }
        let swarm_record = Self::id("swarm", swarm_id);
        let event_id = uuid::Uuid::new_v4().to_string();
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $current = SELECT * FROM swarm WHERE id = $swarm AND owner_id = $owner AND state = 'planning'; IF array::len($current) = 0 { THROW 'swarm is missing or no longer planning'; }; LET $existing = SELECT * FROM swarm_member WHERE in = $swarm AND out = $bot AND in.owner_id = $owner; IF array::len($existing) > 0 { THROW 'bot is already a swarm member'; }; LET $members = SELECT * FROM swarm_member WHERE in = $swarm AND in.owner_id = $owner; IF array::len($members) >= 32 { THROW 'swarm member limit reached'; }; LET $updated = UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner AND state = 'planning' RETURN AFTER; IF array::len($updated) = 0 { THROW 'swarm is no longer planning'; }; RELATE $swarm->swarm_member->$bot SET owner_id = $owner, kind = 'member', weight = 1, role = $role, state = 'active', created_at = time::now(), joined_at = time::now(); CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $updated[0].event_seq, kind: 'swarm.member_added', from_state: 'planning', to_state: 'planning', actor: $actor, message: NONE, payload: $payload, created_at: time::now() }; COMMIT TRANSACTION;",
            vec![
                ("swarm", value(swarm_record)), ("swarm_key", value(swarm_id.to_owned())),
                ("bot", value(bot)), ("owner", value(self.owner_id.clone())),
                ("role", crate::engine::optional(role.map(str::to_owned))), ("event", value(event_id)),
                ("actor", value(actor.to_owned())),
                ("payload", value(serde_json::json!({"bot_id":bot_id,"role":role}).to_string())),
            ],
        ).await.map_err(Self::error)?;
        self.list_swarm_members(swarm_id)
            .await?
            .into_iter()
            .find(|member| member.bot_id == bot_id)
            .ok_or_else(|| {
                PhoenixError::Storage("swarm member was created but could not be read back".into())
            })
    }
    async fn start_swarm(&self, id: &str, actor: &str) -> Result<(SwarmRow, usize)> {
        let swarm = self
            .get_record(id)
            .await?
            .ok_or_else(|| Self::not_found(id))?;
        let from = SwarmState::parse(&swarm.state).ok_or_else(|| {
            PhoenixError::Storage(format!("invalid persisted swarm state: {}", swarm.state))
        })?;
        from.transition_to(SwarmState::Running)?;
        let goal_id = swarm.goal_id.as_ref().map(Self::key).unwrap_or_default();
        let goal = self
            .tasks
            .get_goal(
                goal_id
                    .parse()
                    .map_err(|e| PhoenixError::Invalid(format!("invalid swarm goal id: {e}")))?,
            )
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.clone(),
            })?;
        if goal.state != "active" {
            return Err(PhoenixError::Invalid(format!(
                "goal is {}; only an active goal can start a swarm",
                goal.state
            )));
        }
        let strategy = match swarm.strategy.as_str() {
            "goal_dag" => SwarmStrategy::GoalDag,
            "sequential_workflow" => SwarmStrategy::SequentialWorkflow,
            "concurrent_workflow" => SwarmStrategy::ConcurrentWorkflow,
            "agent_rearrange" => SwarmStrategy::AgentRearrange,
            other => {
                return Err(PhoenixError::Storage(format!(
                    "unknown persisted swarm strategy `{other}`"
                )));
            }
        };
        let tasks = self
            .tasks
            .list_goal_task_graph_rows(
                goal_id
                    .parse()
                    .map_err(|e| PhoenixError::Invalid(format!("invalid swarm goal id: {e}")))?,
            )
            .await?;
        let dependencies = self
            .tasks
            .list_goal_task_dependency_edges(
                goal_id
                    .parse()
                    .map_err(|e| PhoenixError::Invalid(format!("invalid swarm goal id: {e}")))?,
            )
            .await?;
        let task_count = tasks.len();
        let dependency_count = dependencies.len();
        let root_count = tasks
            .iter()
            .filter(|task| {
                !dependencies
                    .iter()
                    .any(|(dependent, _)| dependent == &task.id)
            })
            .count();
        let branching = tasks.iter().any(|task| {
            dependencies
                .iter()
                .filter(|(dependent, _)| dependent == &task.id)
                .count()
                > 1
                || dependencies
                    .iter()
                    .filter(|(_, dependency)| dependency == &task.id)
                    .count()
                    > 1
        });
        match strategy {
            SwarmStrategy::SequentialWorkflow if swarm.max_concurrency != 1 || task_count == 0 || dependency_count != task_count - 1 || root_count != 1 || branching => return Err(PhoenixError::Invalid("sequential_workflow requires one non-branching task chain and max_concurrency = 1".into())),
            SwarmStrategy::ConcurrentWorkflow if dependency_count != 0 => return Err(PhoenixError::Invalid("concurrent_workflow requires independent tasks with no dependency edges".into())),
            _ => {}
        }
        let members: Vec<MemberDispatchRecord> = self.core.engine().query_with(
            "SELECT out.record_id AS bot_id, role, out.role AS bot_role, out.state AS state, out.paused_at AS paused_at FROM swarm_member WHERE in = $swarm AND in.owner_id = $owner AND state = 'active' ORDER BY joined_at ASC, out.record_id ASC;",
            vec![("swarm", value(Self::id("swarm", id))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let dispatchable: Vec<(String, String)> = members
            .into_iter()
            .filter(|m| matches!(m.state.as_str(), "active" | "sleeping") && m.paused_at.is_none())
            .map(|m| (m.bot_id, m.role.or(m.bot_role).unwrap_or_default()))
            .collect();
        if dispatchable.is_empty() {
            return Err(PhoenixError::Invalid(
                "no member bot is dispatchable (all paused, suspended or archived)".into(),
            ));
        }
        let candidates: Vec<CandidateTaskRecord> = self.core.engine().query_with(
            "SELECT id, record_id, role, priority, created_at FROM task WHERE owner_id = $owner AND goal_id = $goal AND cancel_requested = false AND state IN ['pending','ready','waiting_dependency','retrying'] AND assigned_bot = NONE AND (SELECT VALUE id FROM task_swarm WHERE out = id LIMIT 1) = [] ORDER BY priority DESC, created_at ASC LIMIT 500;",
            vec![("owner", value(self.owner_id.clone())), ("goal", value(Self::id("goal", &goal_id)))],
        ).await.map_err(Self::error)?;
        let mut loads: std::collections::HashMap<String, usize> =
            dispatchable.iter().map(|(id, _)| (id.clone(), 0)).collect();
        let mut assignment = Vec::new();
        for task in candidates {
            let match_bot = task
                .role
                .as_deref()
                .and_then(|role| {
                    dispatchable
                        .iter()
                        .find(|(_, member_role)| member_role == role)
                })
                .map(|(bot, _)| bot.clone());
            let bot = match_bot.or_else(|| {
                dispatchable
                    .iter()
                    .min_by_key(|(bot, _)| (loads.get(bot).copied().unwrap_or(0), bot.clone()))
                    .map(|(bot, _)| bot.clone())
            });
            if let Some(bot) = bot {
                *loads.entry(bot.clone()).or_default() += 1;
                assignment.push((task.id, task.record_id, bot));
            }
        }
        let event = uuid::Uuid::new_v4().to_string();
        let payload =
            serde_json::json!({"assigned_tasks":assignment.len(),"members":dispatchable.len()})
                .to_string();
        let assignment_json = assignment
            .iter()
            .map(|(task, _, bot)| serde_json::json!({"task_id":Self::key(task),"bot_id":bot}))
            .collect::<Vec<_>>();
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $current = SELECT * FROM swarm WHERE id = $swarm AND owner_id = $owner AND state = $from; IF array::len($current) = 0 { THROW 'swarm state changed concurrently'; }; LET $running = UPDATE $swarm SET state = 'running', started_at = time::now(), updated_at = time::now(), event_seq = event_seq + 1 WHERE owner_id = $owner AND state = $from RETURN AFTER; IF array::len($running) = 0 { THROW 'swarm state changed concurrently'; }; FOR $assignment IN $assignments { LET $task = type::record('task', $assignment.task_id); LET $bot = type::record('bot', $assignment.bot_id); UPDATE $task SET assigned_bot = $bot, updated_at = time::now() WHERE owner_id = $owner AND assigned_bot = NONE AND state IN ['pending','ready','waiting_dependency','retrying']; RELATE $swarm->task_swarm->$task SET kind = 'assigned', assigned_bot = $bot, assigned_at = time::now(); }; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $running[0].event_seq, kind: 'swarm.state_changed', from_state: $from, to_state: 'running', actor: $actor, message: NONE, payload: '{}', created_at: time::now() }; CREATE type::record('workforce_event', $started_event) CONTENT { record_id: $started_event, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $running[0].event_seq + 1, kind: 'swarm.started', from_state: NONE, to_state: NONE, actor: $actor, message: NONE, payload: $payload, created_at: time::now() }; UPDATE $swarm SET event_seq = event_seq + 1 WHERE owner_id = $owner AND state = 'running'; COMMIT TRANSACTION;",
            vec![("swarm", value(Self::id("swarm", id))), ("swarm_key", value(id.to_owned())), ("owner", value(self.owner_id.clone())), ("from", value(from.as_str().to_owned())), ("assignments", value(assignment_json)), ("event", value(event)), ("started_event", value(uuid::Uuid::new_v4().to_string())), ("actor", value(actor.to_owned())), ("payload", value(payload))],
        ).await.map_err(Self::error)?;
        self.get_swarm(id)
            .await?
            .map(|row| (row, assignment.len()))
            .ok_or_else(|| Self::not_found(id))
    }
    async fn transition_swarm_state(
        &self,
        id: &str,
        next: SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<SwarmRow> {
        let current = self
            .get_record(id)
            .await?
            .ok_or_else(|| Self::not_found(id))?;
        let from = SwarmState::parse(&current.state).ok_or_else(|| {
            PhoenixError::Storage(format!("invalid persisted swarm state: {}", current.state))
        })?;
        from.transition_to(next)?;
        let swarm = Self::id("swarm", id);
        let event = uuid::Uuid::new_v4().to_string();
        let terminal = next.is_terminal();
        let reason_owned = reason.map(str::to_owned);
        let payload = serde_json::json!({}).to_string();
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $updated = UPDATE $swarm SET state = $next, updated_at = time::now(), event_seq = event_seq + 1, ended_at = IF $terminal THEN time::now() ELSE ended_at END, terminal_reason = IF $terminal THEN $reason ELSE terminal_reason END WHERE owner_id = $owner AND state = $from RETURN AFTER; IF array::len($updated) = 0 { THROW 'swarm state changed concurrently'; }; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $id, seq: $updated[0].event_seq, kind: 'swarm.state_changed', from_state: $from, to_state: $next, actor: $actor, message: $reason, payload: $payload, created_at: time::now() }; SELECT * FROM swarm WHERE id = $swarm AND owner_id = $owner LIMIT 1; COMMIT TRANSACTION;",
            vec![
                ("swarm", value(swarm)), ("id", value(id.to_owned())),
                ("owner", value(self.owner_id.clone())), ("from", value(from.as_str().to_owned())),
                ("next", value(next.as_str().to_owned())), ("terminal", value(terminal)),
                ("reason", crate::engine::optional(reason_owned.clone())), ("event", value(event)),
                ("actor", value(actor.to_owned())), ("payload", value(payload)),
            ],
        ).await.map_err(Self::error)?;
        self.get_record(id)
            .await?
            .map(Self::row)
            .ok_or_else(|| Self::not_found(id))
    }
    async fn swarm_events(&self, id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        if self.get_record(id).await?.is_none() {
            return Err(Self::not_found(id));
        }
        let rows: Vec<EventRecord> = self.core.engine().query_with(
            "SELECT * FROM workforce_event WHERE owner_id = $owner AND entity_kind = 'swarm' AND entity_id = $id ORDER BY seq DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(id.to_owned())), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::error)?;
        Ok(rows
            .into_iter()
            .map(|row| WorkforceEventRow {
                id: row.record_id,
                entity_kind: row.entity_kind,
                entity_id: row.entity_id,
                seq: row.seq,
                kind: row.kind,
                from_state: row.from_state,
                to_state: row.to_state,
                actor: row.actor,
                message: row.message,
                payload: row.payload,
                created_at: row.created_at.to_string(),
            })
            .collect())
    }
    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()> {
        let swarm = self
            .get_record(swarm_id)
            .await?
            .ok_or_else(|| Self::not_found(swarm_id))?;
        if swarm.state != "planning" {
            return Err(PhoenixError::Invalid(
                "members can only be removed while a swarm is planning".into(),
            ));
        }
        let swarm_record = Self::id("swarm", swarm_id);
        let bot = Self::id("bot", bot_id);
        let event_id = uuid::Uuid::new_v4().to_string();
        let payload = serde_json::json!({"bot_id": bot_id}).to_string();
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; LET $current = SELECT * FROM swarm WHERE id = $swarm AND owner_id = $owner AND state = 'planning'; IF array::len($current) = 0 { THROW 'swarm is missing or no longer planning'; }; LET $deleted = DELETE swarm_member WHERE in = $swarm AND out = $bot AND in.owner_id = $owner RETURN BEFORE; IF array::len($deleted) = 0 { THROW 'bot is not a member of this swarm'; }; LET $updated = UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner AND state = 'planning' RETURN AFTER; IF array::len($updated) = 0 { THROW 'swarm is no longer planning'; }; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $updated[0].event_seq, kind: 'swarm.member_removed', from_state: 'planning', to_state: 'planning', actor: $actor, message: NONE, payload: $payload, created_at: time::now() }; COMMIT TRANSACTION;",
            vec![
                ("swarm", value(swarm_record)), ("swarm_key", value(swarm_id.to_owned())),
                ("bot", value(bot)), ("owner", value(self.owner_id.clone())),
                ("event", value(event_id)), ("actor", value("operator".to_owned())),
                ("payload", value(payload)),
            ],
        ).await.map_err(Self::error)
    }

    async fn reassign_swarm_task(
        &self,
        swarm_id: &str,
        task_id: &str,
        bot_id: &str,
        actor: &str,
        reason: &str,
        salvage_exhausted: bool,
    ) -> Result<crate::SwarmTaskHandoffRow> {
        let actor = actor.trim();
        let reason = reason.trim();
        if actor.is_empty() || actor.len() > 256 || reason.is_empty() || reason.len() > 2048 {
            return Err(PhoenixError::Invalid(
                "handoff actor must be 1..256 bytes and reason must be 1..2048 bytes".into(),
            ));
        }
        let swarm = Self::id("swarm", swarm_id);
        let task = Self::id("task", task_id);
        let bot = Self::id("bot", bot_id);
        let owner = self.owner_id.clone();
        let swarm_key = swarm_id.to_owned();
        let task_key = task_id.to_owned();
        let bot_key = bot_id.to_owned();
        let actor = actor.to_owned();
        let reason = reason.to_owned();
        let event_id = uuid::Uuid::now_v7().to_string();
        self.core.engine().transaction(move |transaction| {
            let swarm = swarm.clone(); let task = task.clone(); let bot = bot.clone();
            let owner = owner.clone(); let swarm_key = swarm_key.clone(); let task_key = task_key.clone();
            let bot_key = bot_key.clone(); let actor = actor.clone(); let reason = reason.clone(); let event_id = event_id.clone();
            Box::pin(async move {
                let mut swarms = transaction.query("SELECT * FROM $swarm WHERE owner_id = $owner AND state IN ['running','paused'] LIMIT 1;")
                    .bind(("swarm", value(swarm.clone()))).bind(("owner", value(owner.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let swarm_rows: Vec<SwarmRecord> = swarms.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                if swarm_rows.is_empty() { return Err(SurrealError::Record("swarm is missing or not running/paused".into())); }
                let mut memberships = transaction.query("SELECT in.record_id AS swarm_id, out.record_id AS bot_id, role, state, joined_at FROM swarm_member WHERE in = $swarm AND out = $bot AND in.owner_id = $owner LIMIT 1;")
                    .bind(("swarm", value(swarm.clone()))).bind(("bot", value(bot.clone()))).bind(("owner", value(owner.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let members: Vec<MemberRecord> = memberships.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                if members.first().is_none_or(|member| member.state != "active") { return Err(SurrealError::Record("target bot is not an active member of this swarm".into())); }
                let mut bots = transaction.query("SELECT state, paused_at FROM bot WHERE id = $bot AND owner_id = $owner LIMIT 1;")
                    .bind(("bot", value(bot.clone()))).bind(("owner", value(owner.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let available: Vec<HandoffBotRecord> = bots.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                if available.first().is_none_or(|row| !matches!(row.state.as_str(), "active" | "sleeping") || row.paused_at.is_some()) {
                    return Err(SurrealError::Record("target bot is not dispatchable".into()));
                }
                let mut assignments = transaction.query("SELECT out.record_id AS task_id, assigned_bot FROM task_swarm WHERE in = $swarm AND out = $task AND in.owner_id = $owner AND out.owner_id = $owner LIMIT 1;")
                    .bind(("swarm", value(swarm.clone()))).bind(("task", value(task.clone()))).bind(("owner", value(owner.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let assignment_rows: Vec<AssignmentRecord> = assignments.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                if assignment_rows.is_empty() { return Err(SurrealError::Record("task is not assigned to this swarm".into())); }
                let mut task_response = transaction.query("SELECT * FROM $task WHERE owner_id = $owner LIMIT 1;")
                    .bind(("task", value(task.clone()))).bind(("owner", value(owner.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let task_rows: Vec<TaskRecord> = task_response.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                let Some(task_row) = task_rows.first() else { return Err(SurrealError::Record("task not found".into())); };
                let from_bot = task_row.assigned_bot.as_ref().map(Self::key);
                if from_bot.as_deref() == Some(bot_key.as_str()) { return Err(SurrealError::Record("task is already assigned to the target bot".into())); }
                if task_row.cancel_requested || task_row.lease_expires.is_some_and(|expires| chrono::DateTime::<chrono::Utc>::from(expires) > chrono::Utc::now()) {
                    return Err(SurrealError::Record("task has a cancellation request or a live worker lease".into()));
                }
                let previous_state = task_row.state.clone();
                let attempts = task_row.attempt;
                let salvaged = previous_state == "failed" && attempts >= task_row.max_attempts && salvage_exhausted;
                if salvaged {
                    let mut salvage_count = transaction.query("SELECT count() AS total FROM task_event WHERE task_id = $task AND owner_id = $owner AND kind = 'task.salvaged' GROUP ALL;")
                        .bind(("task", value(task.clone()))).bind(("owner", value(owner.clone()))).await
                        .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    let prior_salvages: Vec<CountRecord> = salvage_count.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                    if prior_salvages.first().is_some_and(|count| count.total > 0) {
                        return Err(SurrealError::Record("this task has already used its one-time salvage attempt".into()));
                    }
                }
                let next_state = match previous_state.as_str() {
                    "pending" | "ready" | "waiting_dependency" | "retrying" => previous_state.clone(),
                    "failed" if attempts < task_row.max_attempts => "retrying".to_owned(),
                    "failed" if salvaged => "retrying".to_owned(),
                    "failed" => return Err(SurrealError::Record("task exhausted its retry allowance; use explicit salvage to grant one more attempt".into())),
                    "running" => return Err(SurrealError::Record("a running task cannot be handed off; stop or recover its worker first".into())),
                    _ => return Err(SurrealError::Record("only non-verified tasks can be handed off".into())),
                };
                let mut updated_tasks = transaction.query("UPDATE $task SET assigned_bot = $bot, state = $next, max_attempts = IF $salvaged THEN max_attempts + 1 ELSE max_attempts END, error = IF $next = 'retrying' THEN NONE ELSE error END, result = IF $next = 'retrying' THEN NONE ELSE result END, lease_owner = NONE, lease_expires = NONE, updated_at = time::now() WHERE owner_id = $owner AND state = $previous AND cancel_requested = false RETURN AFTER;")
                    .bind(("task", value(task.clone()))).bind(("bot", value(bot.clone()))).bind(("next", value(next_state.clone()))).bind(("salvaged", value(salvaged)))
                    .bind(("owner", value(owner.clone()))).bind(("previous", value(previous_state.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let changed: Vec<TaskRecord> = updated_tasks.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                if changed.is_empty() { return Err(SurrealError::Record("task changed while the handoff was being applied".into())); }
                let mut task_events = transaction.query("SELECT seq FROM task_event WHERE task_id = $task AND owner_id = $owner ORDER BY seq DESC LIMIT 1;")
                    .bind(("task", value(task.clone()))).bind(("owner", value(owner.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let task_event_rows: Vec<TaskEventSequenceRecord> = task_events.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                let task_event_seq = task_event_rows.first().map_or(1, |row| row.seq + 1);
                let task_event_id = uuid::Uuid::now_v7().to_string();
                let task_event_kind = if salvaged { "task.salvaged" } else { "task.handed_off" };
                let task_event_detail = serde_json::json!({"from_bot":from_bot,"to_bot":bot_key,"actor":actor,"reason":reason,"attempts":attempts,"salvaged":salvaged,"new_max_attempts":if salvaged { task_row.max_attempts + 1 } else { task_row.max_attempts }}).to_string();
                transaction.query("CREATE $event_id CONTENT { record_id: $event_key, owner_id: $owner, task_id: $task, seq: $seq, kind: $kind, from_state: $previous, to_state: $next, worker_id: NONE, detail: $detail, created_at: time::now() };")
                    .bind(("event_id", value(Self::id("task_event", &task_event_id)))).bind(("event_key", value(task_event_id)))
                    .bind(("kind", value(task_event_kind)))
                    .bind(("owner", value(owner.clone()))).bind(("task", value(task.clone()))).bind(("seq", value(task_event_seq)))
                    .bind(("previous", value(previous_state.clone()))).bind(("next", value(next_state.clone())))
                    .bind(("detail", value(task_event_detail))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                transaction.query("UPDATE task_swarm SET assigned_bot = $bot, assigned_at = time::now() WHERE in = $swarm AND out = $task AND in.owner_id = $owner;")
                    .bind(("bot", value(bot.clone()))).bind(("swarm", value(swarm.clone()))).bind(("task", value(task.clone()))).bind(("owner", value(owner.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let mut updated_swarms = transaction.query("UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner AND state IN ['running','paused'] RETURN AFTER;")
                    .bind(("swarm", value(swarm.clone()))).bind(("owner", value(owner.clone()))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                let updated_swarm_rows: Vec<SwarmRecord> = updated_swarms.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                let seq = updated_swarm_rows.first().map(|row| row.event_seq).ok_or_else(|| SurrealError::Record("swarm state changed during handoff".into()))?;
                let workforce_kind = if salvaged { "task.salvaged" } else { "task.handed_off" };
                let payload = serde_json::json!({"task_id":task_key,"from_bot":from_bot,"to_bot":bot_key,"attempts":attempts,"reason":reason,"salvaged":salvaged,"new_max_attempts":if salvaged { task_row.max_attempts + 1 } else { task_row.max_attempts }}).to_string();
                transaction.query("CREATE $event_id CONTENT { record_id: $event_key, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $seq, kind: $kind, from_state: $previous, to_state: $next, actor: $actor, message: $reason, payload: $payload, created_at: time::now() };")
                    .bind(("event_id", value(Self::id("workforce_event", &event_id)))).bind(("event_key", value(event_id)))
                    .bind(("kind", value(workforce_kind)))
                    .bind(("owner", value(owner))).bind(("swarm_key", value(swarm_key.clone()))).bind(("seq", value(seq)))
                    .bind(("previous", value(previous_state.clone()))).bind(("next", value(next_state.clone())))
                    .bind(("actor", value(actor))).bind(("reason", value(reason.clone()))).bind(("payload", value(payload))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?.check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                Ok(crate::SwarmTaskHandoffRow {
                    swarm_id: swarm_key, task_id: task_key, from_bot, to_bot: bot_key,
                    previous_state, state: next_state, attempts, reason,
                    handed_off_at: chrono::Utc::now().to_rfc3339(),
                })
            })
        }).await.map_err(|error| match error {
            SurrealError::Record(message) => PhoenixError::Invalid(message),
            other => Self::error(other),
        })
    }
    async fn settle_swarms_for_goal(&self, goal_id: GoalId) -> Result<Vec<(String, SwarmState)>> {
        let swarms: Vec<SwarmRecord> = self.core.engine().query_with(
            "SELECT * FROM swarm WHERE owner_id = $owner AND goal_id = $goal AND state = 'running' ORDER BY created_at ASC;",
            vec![("owner", value(self.owner_id.clone())), ("goal", value(Self::id("goal", &goal_id.to_string())))],
        ).await.map_err(Self::error)?;
        let mut settled = Vec::new();
        for swarm in swarms {
            let tasks: Vec<SettledTaskRecord> = self.core.engine().query_with(
                "SELECT out.state AS state, out.attempt AS attempts, out.tokens_in AS tokens_in, out.tokens_out AS tokens_out, out.cost_micros AS cost_micros FROM task_swarm WHERE in = $swarm AND in.owner_id = $owner ORDER BY assigned_at ASC;",
                vec![("swarm", value(Self::id("swarm", &swarm.record_id))), ("owner", value(self.owner_id.clone()))],
            ).await.map_err(Self::error)?;
            if tasks.is_empty() {
                continue;
            }
            let total = tasks.len();
            let completed = tasks
                .iter()
                .filter(|task| matches!(task.state.as_str(), "completed" | "skipped"))
                .count();
            let failed = tasks.iter().filter(|task| task.state == "failed").count();
            let cancelled = tasks
                .iter()
                .filter(|task| task.state == "cancelled")
                .count();
            let nonterminal = tasks
                .iter()
                .filter(|task| {
                    !matches!(
                        task.state.as_str(),
                        "completed" | "skipped" | "failed" | "cancelled"
                    )
                })
                .count();
            let states: Vec<&str> = tasks.iter().map(|task| task.state.as_str()).collect();
            let mut next = None;
            let mut reason = None;
            if let Some((state, terminal_reason)) = settlement_outcome(&states) {
                next = Some(state);
                reason = terminal_reason;
            } else if let Some(budget_json) = swarm.budget.as_deref() {
                let budget: SwarmBudget = serde_json::from_str(budget_json)
                    .map_err(|e| PhoenixError::Storage(format!("invalid swarm budget: {e}")))?;
                let input: i64 = tasks.iter().map(|task| task.tokens_in.max(0)).sum();
                let output: i64 = tasks.iter().map(|task| task.tokens_out.max(0)).sum();
                let cost: i64 = tasks.iter().map(|task| task.cost_micros.max(0)).sum();
                let claimed: i64 = tasks.iter().filter(|task| task.attempts > 0).count() as i64;
                let running = tasks.iter().filter(|task| task.state == "running").count();
                let elapsed = swarm
                    .started_at
                    .map(|started| {
                        chrono::Utc::now()
                            .signed_duration_since(chrono::DateTime::<chrono::Utc>::from(started))
                            .num_seconds()
                            .max(0) as u64
                    })
                    .unwrap_or(0);
                let exhaustion = if budget
                    .run
                    .max_wall_clock_secs
                    .is_some_and(|max| elapsed >= max)
                {
                    Some("wall_clock_budget_exhausted")
                } else if running == 0 && budget.max_tasks.is_some_and(|max| claimed >= max as i64)
                {
                    Some("max_tasks_budget_exhausted")
                } else if running == 0
                    && budget
                        .run
                        .max_input_tokens
                        .is_some_and(|max| input >= max as i64)
                {
                    Some("input_token_budget_exhausted")
                } else if running == 0
                    && budget
                        .run
                        .max_output_tokens
                        .is_some_and(|max| output >= max as i64)
                {
                    Some("output_token_budget_exhausted")
                } else if running == 0
                    && budget
                        .run
                        .max_total_tokens
                        .is_some_and(|max| input.saturating_add(output) >= max as i64)
                {
                    Some("token_budget_exhausted")
                } else if running == 0
                    && budget
                        .run
                        .max_cost_micros
                        .is_some_and(|max| cost >= max as i64)
                {
                    Some("cost_budget_exhausted")
                } else {
                    None
                };
                if let Some(exhaustion) = exhaustion {
                    next = Some(SwarmState::BudgetExhausted);
                    reason = Some(exhaustion.to_owned());
                }
            }
            let Some(next) = next else {
                continue;
            };
            SwarmState::Running.transition_to(next)?;
            let event = uuid::Uuid::new_v4().to_string();
            let result = serde_json::json!({"total":total,"completed":completed,"failed":failed,"cancelled":cancelled,"non_terminal":nonterminal}).to_string();
            self.core.engine().execute_with(
                "BEGIN TRANSACTION; LET $updated = UPDATE $swarm SET state = $next, updated_at = time::now(), ended_at = time::now(), terminal_reason = $reason, result = $result, event_seq = event_seq + 1 WHERE owner_id = $owner AND state = 'running' RETURN AFTER; IF array::len($updated) = 0 { THROW 'swarm state changed concurrently'; }; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $updated[0].event_seq, kind: 'swarm.settled', from_state: 'running', to_state: $next, actor: 'scheduler', message: $reason, payload: $result, created_at: time::now() }; COMMIT TRANSACTION;",
                vec![("swarm", value(Self::id("swarm", &swarm.record_id))), ("swarm_key", value(swarm.record_id.clone())), ("owner", value(self.owner_id.clone())), ("next", value(next.as_str().to_owned())), ("reason", crate::engine::optional(reason.clone())), ("result", value(result)), ("event", value(event))],
            ).await.map_err(Self::error)?;
            settled.push((swarm.record_id, next));
        }
        Ok(settled)
    }
}

/// Decides the terminal swarm state for a fully settled task set.
///
/// `None` means at least one task is still live (or there are no tasks), so
/// the caller keeps supervising. The counts mirror the aggregate result the
/// caller records on the settled swarm.
fn settlement_outcome(states: &[&str]) -> Option<(SwarmState, Option<String>)> {
    let total = states.len();
    if total == 0 {
        return None;
    }
    let completed = states
        .iter()
        .filter(|state| matches!(**state, "completed" | "skipped"))
        .count();
    let failed = states.iter().filter(|state| **state == "failed").count();
    let cancelled = states.iter().filter(|state| **state == "cancelled").count();
    let blocked = states.iter().filter(|state| **state == "blocked").count();
    let nonterminal = states
        .iter()
        .filter(|state| !task_state_is_terminal(state))
        .count();
    if nonterminal != 0 {
        return None;
    }
    if cancelled == total {
        Some((
            SwarmState::Cancelled,
            Some("all tasks cancelled".to_owned()),
        ))
    } else if completed == 0 {
        Some((SwarmState::Failed, Some("no task completed".to_owned())))
    } else if failed + cancelled + blocked > 0 {
        Some((
            SwarmState::PartialSuccess,
            Some(format!(
                "{completed} completed, {} not completed",
                failed + cancelled + blocked
            )),
        ))
    } else {
        Some((SwarmState::Completed, None))
    }
}

/// A task state is terminal when the kernel's task lifecycle says so: one
/// transition table, so a terminal state added there (such as `blocked`)
/// cannot strand a swarm here.
fn task_state_is_terminal(state: &str) -> bool {
    TaskState::parse(state).is_some_and(|state| state.is_terminal())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_settle_semantics_are_preserved() {
        assert_eq!(
            settlement_outcome(&["completed", "skipped"]),
            Some((SwarmState::Completed, None))
        );
        assert_eq!(
            settlement_outcome(&["cancelled", "cancelled"]),
            Some((
                SwarmState::Cancelled,
                Some("all tasks cancelled".to_owned())
            ))
        );
        assert_eq!(
            settlement_outcome(&["completed", "failed"]),
            Some((
                SwarmState::PartialSuccess,
                Some("1 completed, 1 not completed".to_owned())
            ))
        );
        assert_eq!(settlement_outcome(&[]), None);
    }

    #[test]
    fn a_live_task_keeps_the_swarm_running() {
        assert_eq!(settlement_outcome(&["completed", "running"]), None);
    }

    #[test]
    fn a_blocked_task_is_terminal_and_not_counted_as_completed() {
        assert_eq!(
            settlement_outcome(&["completed", "blocked"]),
            Some((
                SwarmState::PartialSuccess,
                Some("1 completed, 1 not completed".to_owned())
            )),
            "blocked is terminal (the kernel transition table says so) and is not a success"
        );
    }

    #[test]
    fn an_all_blocked_swarm_settles_as_failed() {
        assert_eq!(
            settlement_outcome(&["blocked"]),
            Some((SwarmState::Failed, Some("no task completed".to_owned())))
        );
    }

    #[test]
    fn the_projected_member_limit_is_the_enforced_one() {
        // The swarm projection renders
        // `phoenix_storage_records::records::workforce::MAX_SWARM_MEMBERS`;
        // this repository enforces a maximum of 32 members. They were two
        // different numbers (4096 advertised, 32 enforced), so the API told
        // operators a limit the store never honoured.
        assert_eq!(
            phoenix_storage_records::records::workforce::MAX_SWARM_MEMBERS,
            32,
            "the limit the swarm projection advertises is the limit this repository enforces"
        );
    }
}

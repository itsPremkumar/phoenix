//! Owner-scoped swarm records, membership, transitions, and assigned-task reads.

use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result, SwarmId, SwarmState, TaskId};
use phoenix_storage::{
    SwarmBudget, SwarmMemberRow, SwarmRepository, SwarmRow, SwarmStrategy, SwarmTaskRow,
    TaskRepository, WorkforceEventRow,
};
use std::{collections::HashSet, str::FromStr, sync::Arc};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::{SurrealCoreStore, engine::value};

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
}
#[derive(Debug, Clone, SurrealValue)]
struct ExistsRecord {
    record_id: String,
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

#[derive(Clone)]
pub struct SurrealSwarmRepository {
    core: SurrealCoreStore,
    owner_id: String,
    tasks: Arc<dyn TaskRepository>,
}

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
        match &id.key {
            RecordIdKey::String(value) => value.clone(),
            RecordIdKey::Uuid(value) => value.to_string(),
            RecordIdKey::Number(value) => value.to_string(),
            other => serde_json::to_string(other).unwrap_or_default(),
        }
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

    async fn create_swarm(
        &self,
        goal_id: GoalId,
        strategy: SwarmStrategy,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> Result<SwarmRow> {
        if max_concurrency == 0 || members.is_empty() || members.len() > 64 {
            return Err(PhoenixError::Invalid(
                "a swarm needs 1 to 64 member bots and positive concurrency".into(),
            ));
        }
        if strategy == SwarmStrategy::SequentialWorkflow && max_concurrency != 1 {
            return Err(PhoenixError::Invalid(
                "sequential_workflow swarms require max_concurrency = 1".into(),
            ));
        }
        let mut seen = HashSet::new();
        if members.iter().any(|(bot, _)| !seen.insert(bot.clone())) {
            return Err(PhoenixError::Invalid(
                "a bot is listed more than once".into(),
            ));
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
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; CREATE $swarm CONTENT { record_id: $id, owner_id: $owner, goal_id: $goal, name: $name, state: 'planning', strategy: $strategy, max_concurrency: $concurrency, budget: $budget, plan_summary: $summary, result: NONE, error: NONE, terminal_reason: NONE, event_seq: 1, created_at: time::now(), updated_at: time::now(), started_at: NONE, ended_at: NONE }; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $id, seq: 1, kind: 'swarm.created', from_state: NONE, to_state: 'planning', actor: $actor, message: NONE, payload: $payload, created_at: time::now() }; FOR $member IN $members { RELATE $swarm->swarm_member->type::record('bot', $member.bot_id) SET owner_id = $owner, kind = 'member', weight = 1, role = $member.role, state = 'active', created_at = time::now(), joined_at = time::now(); }; COMMIT TRANSACTION;",
            vec![("swarm", value(swarm)), ("id", value(id.clone())), ("owner", value(self.owner_id.clone())), ("goal", value(goal)), ("name", value(name.map(str::to_owned))), ("strategy", value(strategy.as_str().to_owned())), ("concurrency", value(max_concurrency as i64)), ("budget", value(budget)), ("summary", value(plan_summary.map(str::to_owned))), ("event", value(uuid::Uuid::new_v4().to_string())), ("actor", value(actor.to_owned())), ("payload", value(serde_json::json!({"goal_id":goal_id.to_string(),"members":members.iter().map(|(id,role)| serde_json::json!({"bot_id":id,"role":role})).collect::<Vec<_>>() }).to_string())), ("members", value(members.iter().map(|(bot_id, role)| serde_json::json!({"bot_id":bot_id,"role":role})).collect::<Vec<_>>()))],
        ).await.map_err(Self::error)?;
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
        let rows: Vec<AssignmentRecord> = self.core.engine().query_with("SELECT out.record_id AS task_id FROM swarm_task_assignment WHERE in = $swarm AND in.owner_id = $owner ORDER BY out.created_at ASC, out.record_id ASC LIMIT 500;", vec![("swarm", value(Self::id("swarm", swarm_id))), ("owner", value(self.owner_id.clone()))]).await.map_err(Self::error)?;
        let mut tasks = Vec::new();
        for row in rows {
            let id = TaskId::from_str(&row.task_id)
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            if let Some(task) = self.tasks.get_task(id).await? {
                tasks.push(SwarmTaskRow {
                    assigned_bot: task.assigned_bot.clone(),
                    task,
                });
            }
        }
        Ok(tasks)
    }
    async fn add_swarm_member(
        &self,
        _swarm_id: &str,
        _bot_id: &str,
        _role: Option<&str>,
        _actor: &str,
    ) -> Result<SwarmMemberRow> {
        Err(PhoenixError::Invalid(
            "SurrealDB swarm member writes are pending the task assignment parity implementation"
                .into(),
        ))
    }
    async fn start_swarm(&self, _id: &str, _actor: &str) -> Result<(SwarmRow, usize)> {
        Err(PhoenixError::Invalid("SurrealDB swarm start requires task assignment and strategy parity, which is not implemented".into()))
    }
    async fn transition_swarm_state(
        &self,
        _id: &str,
        _next: SwarmState,
        _actor: &str,
        _reason: Option<&str>,
    ) -> Result<SwarmRow> {
        Err(PhoenixError::Invalid(
            "SurrealDB swarm state transitions are not yet implemented".into(),
        ))
    }
    async fn swarm_events(&self, _id: &str, _limit: usize) -> Result<Vec<WorkforceEventRow>> {
        Err(PhoenixError::Invalid(
            "SurrealDB swarm event reads are not yet implemented".into(),
        ))
    }
    async fn remove_swarm_member(&self, _swarm_id: &str, _bot_id: &str) -> Result<()> {
        Err(PhoenixError::Invalid(
            "SurrealDB swarm member writes are pending the task assignment parity implementation"
                .into(),
        ))
    }
    async fn settle_swarms_for_goal(&self, _goal_id: GoalId) -> Result<Vec<(String, SwarmState)>> {
        Err(PhoenixError::Invalid(
            "SurrealDB swarm settlement is not yet implemented".into(),
        ))
    }
}

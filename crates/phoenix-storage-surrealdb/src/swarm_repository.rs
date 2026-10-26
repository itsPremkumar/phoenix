//! Owner-scoped swarm records, membership, transitions, and assigned-task reads.

use async_trait::async_trait;
use phoenix_core::{BotState, GoalId, PhoenixError, Result, SwarmId, SwarmState, TaskId};
use phoenix_storage::{
    SwarmBudget, SwarmMemberRow, SwarmRepository, SwarmRow, SwarmStrategy, SwarmTaskRow,
    TaskRepository, WorkforceEventRow,
};
use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
    sync::Arc,
};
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
struct MemberBotRecord {
    bot_id: String,
    role: Option<String>,
    state: String,
    paused_at: Option<Datetime>,
}
#[derive(Debug, Clone, SurrealValue)]
struct DependencyRecord {
    task_id: String,
    dependency_id: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct AssignedTaskRecord {
    task_id: String,
    assigned_bot: Option<RecordId>,
    role: Option<String>,
    state: String,
    cancel_requested: bool,
    priority: i64,
    created_at: Datetime,
}
#[derive(Debug, Clone, SurrealValue)]
struct SwarmSummaryRecord {
    record_id: String,
    max_concurrency: i64,
    budget: Option<String>,
    started_at: Option<Datetime>,
}
#[derive(Debug, Clone, SurrealValue)]
struct RunUsageRecord {
    steps: i64,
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

    fn validate_role(role: &str) -> Result<()> {
        phoenix_core::SpecialistRole::parse(role)
            .map(|_| ())
            .ok_or_else(|| {
                PhoenixError::Invalid(format!(
                    "unknown specialist role `{role}`; query /api/agents for available roles"
                ))
            })
    }

    async fn next_event_seq(&self, entity_id: &str) -> Result<i64> {
        let rows: Vec<EventRecord> = self.core.engine().query_with(
            "SELECT * FROM workforce_event WHERE owner_id = $owner AND entity_kind = 'swarm' AND entity_id = $id ORDER BY seq DESC LIMIT 1;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(entity_id.to_owned()))],
        ).await.map_err(Self::error)?;
        Ok(rows.first().map_or(1, |event| event.seq.saturating_add(1)))
    }

    async fn write_event(
        &self,
        entity_id: &str,
        seq: i64,
        kind: &str,
        from_state: Option<&str>,
        to_state: Option<&str>,
        actor: Option<&str>,
        message: Option<&str>,
        payload: serde_json::Value,
    ) -> Result<()> {
        let event_id = uuid::Uuid::new_v4().to_string();
        self.core.engine().execute_with(
            "CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'swarm', entity_id: $entity_id, seq: $seq, kind: $kind, from_state: $from_state, to_state: $to_state, actor: $actor, message: $message, payload: $payload, created_at: time::now() };",
            vec![
                ("event_id", value(event_id)), ("owner", value(self.owner_id.clone())),
                ("entity_id", value(entity_id.to_owned())), ("seq", value(seq)),
                ("kind", value(kind.to_owned())), ("from_state", value(from_state.map(str::to_owned))),
                ("to_state", value(to_state.map(str::to_owned))), ("actor", value(actor.map(str::to_owned))),
                ("message", value(message.map(str::to_owned))), ("payload", value(payload.to_string())),
            ],
        ).await.map_err(Self::error)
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
        if members.iter().any(|(bot, _)| !seen.insert(bot.clone())) {
            return Err(PhoenixError::Invalid(
                "a bot is listed more than once".into(),
            ));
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
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; CREATE $swarm CONTENT { record_id: $id, owner_id: $owner, goal_id: $goal, name: $name, state: 'planning', strategy: $strategy, max_concurrency: $concurrency, budget: $budget, plan_summary: $summary, result: NONE, error: NONE, terminal_reason: NONE, created_at: time::now(), updated_at: time::now(), started_at: NONE, ended_at: NONE }; CREATE type::record('workforce_event', $event) CONTENT { record_id: $event, owner_id: $owner, entity_kind: 'swarm', entity_id: $id, seq: 1, kind: 'swarm.created', from_state: NONE, to_state: 'planning', actor: $actor, message: NONE, payload: $payload, created_at: time::now() }; FOR $member IN $members { RELATE $swarm->swarm_member->type::record('bot', $member.bot_id) SET kind = 'member', weight = 1, role = $member.role, state = 'active', created_at = time::now(), joined_at = time::now(); }; COMMIT TRANSACTION;",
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
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> Result<SwarmMemberRow> {
        if let Some(role) = role {
            Self::validate_role(role)?;
        }
        let swarm = self
            .get_record(swarm_id)
            .await?
            .ok_or_else(|| Self::not_found(swarm_id))?;
        if swarm.state != SwarmState::Planning.as_str() {
            return Err(PhoenixError::Invalid(
                "members can only be added while a swarm is planning".into(),
            ));
        }
        let bots: Vec<MemberBotRecord> = self.core.engine().query_with(
            "SELECT record_id AS bot_id, role, state, paused_at FROM bot WHERE record_id = $bot AND owner_id = $owner LIMIT 1;",
            vec![("bot", value(bot_id.to_owned())), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let Some(bot) = bots.first() else {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: bot_id.to_owned(),
            });
        };
        if bot.state == BotState::Archived.as_str() {
            return Err(PhoenixError::Invalid(
                "archived bots cannot join a swarm".into(),
            ));
        }
        let existing: Vec<ExistsRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT out.record_id FROM swarm_member WHERE in = $swarm AND out = $bot LIMIT 1;",
                vec![
                    ("swarm", value(Self::id("swarm", swarm_id))),
                    ("bot", value(Self::id("bot", bot_id))),
                ],
            )
            .await
            .map_err(Self::error)?;
        if !existing.is_empty() {
            return Err(PhoenixError::Invalid(format!(
                "bot `{bot_id}` is already a member of this swarm"
            )));
        }
        let seq = self.next_event_seq(swarm_id).await?;
        let event_id = uuid::Uuid::new_v4().to_string();
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; RELATE $swarm->swarm_member->$bot SET kind = 'member', weight = 1, role = $role, state = 'active', created_at = time::now(), joined_at = time::now(); UPDATE $swarm SET updated_at = time::now() WHERE owner_id = $owner AND state = 'planning'; CREATE $event_id CONTENT { record_id: $event_record, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $seq, kind: 'swarm.member_added', from_state: NONE, to_state: NONE, actor: $actor, message: NONE, payload: $payload, created_at: time::now() }; COMMIT TRANSACTION;",
            vec![("swarm", value(Self::id("swarm", swarm_id))), ("bot", value(Self::id("bot", bot_id))), ("role", value(role.map(str::to_owned))), ("owner", value(self.owner_id.clone())), ("event_id", value(Self::id("workforce_event", &event_id))), ("event_record", value(event_id)), ("swarm_key", value(swarm_id.to_owned())), ("seq", value(seq)), ("actor", value(actor.to_owned())), ("payload", value(serde_json::json!({"bot_id":bot_id,"role":role}).to_string()))],
        ).await.map_err(Self::error)?;
        let rows: Vec<MemberRecord> = self.core.engine().query_with(
            "SELECT in.record_id AS swarm_id, out.record_id AS bot_id, role, state, joined_at FROM swarm_member WHERE in = $swarm AND out = $bot ORDER BY joined_at DESC LIMIT 1;",
            vec![("swarm", value(Self::id("swarm", swarm_id))), ("bot", value(Self::id("bot", bot_id)))],
        ).await.map_err(Self::error)?;
        let row = rows
            .into_iter()
            .next()
            .ok_or_else(|| Self::not_found(swarm_id))?;
        Ok(SwarmMemberRow {
            swarm_id: row.swarm_id,
            bot_id: row.bot_id,
            role: row.role,
            state: row.state,
            joined_at: row.joined_at.to_string(),
        })
    }

    async fn start_swarm(&self, id: &str, actor: &str) -> Result<(SwarmRow, usize)> {
        let swarm = self
            .get_record(id)
            .await?
            .ok_or_else(|| Self::not_found(id))?;
        let from = SwarmState::parse(&swarm.state)
            .ok_or_else(|| Self::error("invalid persisted swarm state"))?;
        from.transition_to(SwarmState::Running)?;
        let goal_record = swarm.goal_id.as_ref().map(Self::key).unwrap_or_default();
        let goal_id = GoalId::from_str(&goal_record).map_err(|error| Self::error(error))?;
        let goal = self
            .tasks
            .get_goal(goal_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_record.clone(),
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
                return Err(Self::error(format!(
                    "unknown persisted swarm strategy `{other}`"
                )));
            }
        };
        let tasks = self.tasks.list_tasks_by_goal(goal_id).await?;
        let mut deps: Vec<DependencyRecord> = self.core.engine().query_with(
            "SELECT in.record_id AS task_id, out.record_id AS dependency_id FROM task_dep WHERE in.goal_id = $goal AND in.owner_id = $owner;",
            vec![("goal", value(Self::id("goal", &goal_record))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let task_ids = tasks
            .iter()
            .map(|task| task.id.as_str())
            .collect::<HashSet<_>>();
        deps.retain(|edge| {
            task_ids.contains(edge.task_id.as_str())
                && task_ids.contains(edge.dependency_id.as_str())
        });
        let task_count = tasks.len();
        let dependency_count = deps.len();
        let root_count = tasks
            .iter()
            .filter(|task| !deps.iter().any(|edge| edge.task_id == task.id))
            .count();
        let branching = tasks
            .iter()
            .any(|task| deps.iter().filter(|edge| edge.task_id == task.id).count() > 1)
            || tasks.iter().any(|task| {
                deps.iter()
                    .filter(|edge| edge.dependency_id == task.id)
                    .count()
                    > 1
            });
        match strategy {
            SwarmStrategy::SequentialWorkflow if swarm.max_concurrency != 1 || task_count == 0 || dependency_count != task_count - 1 || root_count != 1 || branching => return Err(PhoenixError::Invalid("sequential_workflow requires one non-branching task chain and max_concurrency = 1".into())),
            SwarmStrategy::ConcurrentWorkflow if dependency_count != 0 => return Err(PhoenixError::Invalid("concurrent_workflow requires independent tasks with no dependency edges".into())),
            _ => {}
        }
        let members = self.list_swarm_members(id).await?;
        let bot_ids = members
            .iter()
            .map(|member| member.bot_id.clone())
            .collect::<Vec<_>>();
        let member_bots: Vec<MemberBotRecord> = self.core.engine().query_with(
            "SELECT record_id AS bot_id, role, state, paused_at FROM bot WHERE record_id IN $bots AND owner_id = $owner;",
            vec![("bots", value(bot_ids)), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let mut dispatchable = members
            .iter()
            .filter_map(|member| {
                member_bots
                    .iter()
                    .find(|bot| bot.bot_id == member.bot_id)
                    .filter(|bot| {
                        BotState::parse(&bot.state).is_some_and(|state| state.is_dispatchable())
                            && bot.paused_at.is_none()
                    })
                    .map(|bot| {
                        (
                            member.bot_id.clone(),
                            member
                                .role
                                .clone()
                                .or_else(|| bot.role.clone())
                                .unwrap_or_default(),
                        )
                    })
            })
            .collect::<Vec<_>>();
        dispatchable.sort_by(|a, b| a.0.cmp(&b.0));
        if dispatchable.is_empty() {
            return Err(PhoenixError::Invalid(
                "no member bot is dispatchable (all paused, suspended or archived)".into(),
            ));
        }
        let assigned: Vec<AssignmentRecord> = self.core.engine().query_with(
            "SELECT out.record_id AS task_id FROM task_swarm WHERE in = $swarm AND in.owner_id = $owner;",
            vec![("swarm", value(Self::id("swarm", id))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let existing = assigned
            .into_iter()
            .map(|row| row.task_id)
            .collect::<HashSet<_>>();
        let candidates: Vec<AssignedTaskRecord> = self.core.engine().query_with(
            "SELECT record_id AS task_id, assigned_bot, role, state, cancel_requested, priority, created_at FROM task WHERE goal_id = $goal AND owner_id = $owner AND assigned_bot = NONE AND cancel_requested = false AND state IN ['pending','ready','waiting_dependency','retrying'] ORDER BY priority DESC, created_at ASC, record_id ASC LIMIT 500;",
            vec![("goal", value(Self::id("goal", &goal_record))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let mut load = dispatchable
            .iter()
            .map(|(bot, _)| (bot.clone(), 0usize))
            .collect::<HashMap<_, _>>();
        let mut to_assign = Vec::new();
        for task in candidates
            .into_iter()
            .filter(|task| !existing.contains(&task.task_id))
        {
            let chosen = task
                .role
                .as_ref()
                .and_then(|role| {
                    dispatchable
                        .iter()
                        .find(|(_, member_role)| member_role == role)
                        .map(|(bot, _)| bot.clone())
                })
                .or_else(|| {
                    dispatchable
                        .iter()
                        .min_by_key(|(bot, _)| (load.get(bot).copied().unwrap_or(0), bot.clone()))
                        .map(|(bot, _)| bot.clone())
                });
            if let Some(bot_id) = chosen {
                *load.entry(bot_id.clone()).or_default() += 1;
                to_assign.push((task.task_id, bot_id));
            }
        }
        let next_seq = self.next_event_seq(id).await?;
        let event_id = uuid::Uuid::new_v4().to_string();
        let mut assignments = Vec::with_capacity(to_assign.len());
        for (task, bot) in &to_assign {
            let task_id = TaskId::from_str(task).map_err(Self::error)?;
            let events = self.tasks.list_task_events(task_id, 1).await?;
            assignments.push(serde_json::json!({
                "task": task,
                "bot": bot,
                "task_event": uuid::Uuid::new_v4().to_string(),
                "task_event_seq": events.first().map_or(1, |event| event.seq + 1),
                "task_event_detail": serde_json::json!({"bot_id":bot,"swarm_id":id}).to_string(),
            }));
        }
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; UPDATE $swarm SET state = 'running', started_at = time::now(), updated_at = time::now(), error = NONE WHERE owner_id = $owner AND state = $from; FOR $assignment IN $assignments { UPDATE type::record('task', $assignment.task) SET assigned_bot = type::record('bot', $assignment.bot), updated_at = time::now() WHERE owner_id = $owner AND assigned_bot = NONE; RELATE $swarm->task_swarm->type::record('task', $assignment.task) SET kind = 'assigned', assigned_at = time::now(); CREATE type::record('task_event', $assignment.task_event) CONTENT { record_id: $assignment.task_event, owner_id: $owner, task_id: type::record('task', $assignment.task), seq: $assignment.task_event_seq, kind: 'task.assigned', from_state: NONE, to_state: NONE, worker_id: NONE, detail: $assignment.task_event_detail, created_at: time::now() }; }; CREATE type::record('workforce_event', $event_id) CONTENT { record_id: $event_id, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $seq, kind: 'swarm.state_changed', from_state: $from, to_state: 'running', actor: $actor, message: NONE, payload: '{}', created_at: time::now() }; CREATE type::record('workforce_event', $started_id) CONTENT { record_id: $started_id, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $started_seq, kind: 'swarm.started', from_state: NONE, to_state: NONE, actor: $actor, message: NONE, payload: $started_payload, created_at: time::now() }; COMMIT TRANSACTION;",
            vec![("swarm", value(Self::id("swarm", id))), ("owner", value(self.owner_id.clone())), ("from", value(from.as_str().to_owned())), ("assignments", value(assignments)), ("event_id", value(event_id)), ("started_id", value(uuid::Uuid::new_v4().to_string())), ("swarm_key", value(id.to_owned())), ("seq", value(next_seq)), ("started_seq", value(next_seq + 1)), ("actor", value(actor.to_owned())), ("started_payload", value(serde_json::json!({"assigned_tasks":to_assign.len(),"members":dispatchable.len()}).to_string()))],
        ).await.map_err(Self::error)?;
        let updated = self
            .get_swarm(id)
            .await?
            .ok_or_else(|| Self::not_found(id))?;
        Ok((updated, to_assign.len()))
    }
    async fn transition_swarm_state(
        &self,
        id: &str,
        next: SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<SwarmRow> {
        let swarm = self
            .get_record(id)
            .await?
            .ok_or_else(|| Self::not_found(id))?;
        let from = SwarmState::parse(&swarm.state).ok_or_else(|| {
            Self::error(format!("invalid persisted swarm state: {}", swarm.state))
        })?;
        from.transition_to(next)?;
        let seq = self.next_event_seq(id).await?;
        let event_id = uuid::Uuid::new_v4().to_string();
        let reason = reason.map(str::to_owned);
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; UPDATE $swarm SET state = $next, updated_at = time::now(), ended_at = IF $terminal THEN time::now() ELSE ended_at END, terminal_reason = IF $terminal THEN $reason ELSE terminal_reason END WHERE owner_id = $owner AND state = $from; CREATE $event_id CONTENT { record_id: $event_record, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $seq, kind: 'swarm.state_changed', from_state: $from, to_state: $next, actor: $actor, message: $reason, payload: '{}', created_at: time::now() }; COMMIT TRANSACTION;",
            vec![("swarm", value(Self::id("swarm", id))), ("next", value(next.as_str().to_owned())), ("from", value(from.as_str().to_owned())), ("terminal", value(next.is_terminal())), ("reason", value(reason.clone())), ("owner", value(self.owner_id.clone())), ("event_id", value(Self::id("workforce_event", &event_id))), ("event_record", value(event_id)), ("swarm_key", value(id.to_owned())), ("seq", value(seq)), ("actor", value(actor.to_owned()))],
        ).await.map_err(Self::error)?;
        self.get_swarm(id).await?.ok_or_else(|| Self::not_found(id))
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
            .map(|event| WorkforceEventRow {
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
            })
            .collect())
    }
    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()> {
        let swarm = self
            .get_record(swarm_id)
            .await?
            .ok_or_else(|| Self::not_found(swarm_id))?;
        if swarm.state != SwarmState::Planning.as_str() {
            return Err(PhoenixError::Invalid(
                "members can only be removed while a swarm is planning".into(),
            ));
        }
        let existing: Vec<ExistsRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT out.record_id FROM swarm_member WHERE in = $swarm AND out = $bot LIMIT 1;",
                vec![
                    ("swarm", value(Self::id("swarm", swarm_id))),
                    ("bot", value(Self::id("bot", bot_id))),
                ],
            )
            .await
            .map_err(Self::error)?;
        if existing.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "swarm member",
                id: bot_id.to_owned(),
            });
        }
        self.core.engine().execute_with(
            "BEGIN TRANSACTION; DELETE swarm_member WHERE in = $swarm AND out = $bot; UPDATE $swarm SET updated_at = time::now() WHERE owner_id = $owner AND state = 'planning'; COMMIT TRANSACTION;",
            vec![("swarm", value(Self::id("swarm", swarm_id))), ("bot", value(Self::id("bot", bot_id))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)
    }
    async fn settle_swarms_for_goal(&self, goal_id: GoalId) -> Result<Vec<(String, SwarmState)>> {
        let goal_key = goal_id.to_string();
        let goal_record = Self::id("goal", &goal_key);
        let swarms: Vec<SwarmSummaryRecord> = self.core.engine().query_with(
            "SELECT record_id, max_concurrency, budget, started_at FROM swarm WHERE owner_id = $owner AND goal_id = $goal AND state = 'running';",
            vec![("owner", value(self.owner_id.clone())), ("goal", value(goal_record))],
        ).await.map_err(Self::error)?;
        let all_tasks = self.tasks.list_tasks_by_goal(goal_id).await?;
        let mut settled = Vec::new();
        for swarm in swarms {
            let links: Vec<AssignmentRecord> = self.core.engine().query_with(
                "SELECT out.record_id AS task_id FROM task_swarm WHERE in = $swarm AND in.owner_id = $owner;",
                vec![("swarm", value(Self::id("swarm", &swarm.record_id))), ("owner", value(self.owner_id.clone()))],
            ).await.map_err(Self::error)?;
            let linked = links
                .into_iter()
                .map(|link| link.task_id)
                .collect::<HashSet<_>>();
            let tasks = all_tasks
                .iter()
                .filter(|task| linked.contains(&task.id))
                .collect::<Vec<_>>();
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
            let running = tasks.iter().filter(|task| task.state == "running").count();
            let non_terminal = tasks
                .iter()
                .filter(|task| {
                    !matches!(
                        task.state.as_str(),
                        "completed" | "skipped" | "failed" | "cancelled"
                    )
                })
                .count();
            let budget: SwarmBudget = swarm
                .budget
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(|error| {
                    PhoenixError::Storage(format!("invalid persisted swarm budget: {error}"))
                })?
                .unwrap_or_default();
            let mut reason = None;
            let next = if non_terminal == 0 {
                if cancelled == total {
                    reason = Some("all tasks cancelled".to_owned());
                    SwarmState::Cancelled
                } else if completed == 0 {
                    reason = Some("no task completed".to_owned());
                    SwarmState::Failed
                } else if failed + cancelled > 0 {
                    reason = Some(format!(
                        "{completed} completed, {} not completed",
                        failed + cancelled
                    ));
                    SwarmState::PartialSuccess
                } else {
                    SwarmState::Completed
                }
            } else {
                let mut exhausted = None;
                if running == 0 {
                    if let (Some(limit), Some(started)) =
                        (budget.run.max_wall_clock_secs, swarm.started_at)
                    {
                        if chrono::Utc::now()
                            .signed_duration_since(started)
                            .num_seconds()
                            >= limit as i64
                        {
                            exhausted = Some("wall_clock_budget_exhausted");
                        }
                    }
                    let claimed = tasks.iter().filter(|task| task.attempts > 0).count();
                    if exhausted.is_none()
                        && budget
                            .max_tasks
                            .is_some_and(|limit| claimed >= limit as usize)
                    {
                        exhausted = Some("max_tasks_budget_exhausted");
                    }
                    let input = tasks
                        .iter()
                        .map(|task| task.tokens_in.max(0) as u64)
                        .sum::<u64>();
                    let output = tasks
                        .iter()
                        .map(|task| task.tokens_out.max(0) as u64)
                        .sum::<u64>();
                    let cost = tasks
                        .iter()
                        .map(|task| task.cost_micros.max(0) as u64)
                        .sum::<u64>();
                    let mut usage = RunUsageRecord {
                        steps: 0,
                        tokens_in: input as i64,
                        tokens_out: output as i64,
                        cost_micros: cost as i64,
                    };
                    for task in &tasks {
                        let runs: Vec<RunUsageRecord> = self.core.engine().query_with(
                            "SELECT out.steps AS steps, out.tokens_in AS tokens_in, out.tokens_out AS tokens_out, out.cost_micros AS cost_micros FROM task_run WHERE in = $task AND in.owner_id = $owner;",
                            vec![("task", value(Self::id("task", &task.id))), ("owner", value(self.owner_id.clone()))],
                        ).await.map_err(Self::error)?;
                        for run in runs {
                            usage.steps += run.steps;
                            usage.tokens_in = usage.tokens_in.max(run.tokens_in);
                            usage.tokens_out = usage.tokens_out.max(run.tokens_out);
                            usage.cost_micros = usage.cost_micros.max(run.cost_micros);
                        }
                    }
                    for (label, used, max) in [
                        (
                            "input_token_budget_exhausted",
                            usage.tokens_in.max(0) as u64,
                            budget.run.max_input_tokens,
                        ),
                        (
                            "output_token_budget_exhausted",
                            usage.tokens_out.max(0) as u64,
                            budget.run.max_output_tokens,
                        ),
                        (
                            "step_budget_exhausted",
                            usage.steps.max(0) as u64,
                            budget.run.max_steps,
                        ),
                    ] {
                        if exhausted.is_none() && max.is_some_and(|limit| used >= limit) {
                            exhausted = Some(label);
                        }
                    }
                    let total_tokens =
                        usage.tokens_in.saturating_add(usage.tokens_out).max(0) as u64;
                    if exhausted.is_none()
                        && budget
                            .run
                            .max_total_tokens
                            .is_some_and(|limit| total_tokens >= limit)
                    {
                        exhausted = Some("token_budget_exhausted");
                    }
                    if exhausted.is_none()
                        && budget
                            .run
                            .max_cost_micros
                            .is_some_and(|limit| usage.cost_micros.max(0) as u64 >= limit)
                    {
                        exhausted = Some("cost_budget_exhausted");
                    }
                }
                if let Some(exhausted) = exhausted {
                    reason = Some(exhausted.to_owned());
                    SwarmState::BudgetExhausted
                } else {
                    continue;
                }
            };
            SwarmState::Running.transition_to(next)?;
            let task_json = tasks.iter().take(100).map(|task| serde_json::json!({"task_id":task.id,"title":task.title,"state":task.state,"result":task.result,"error":task.error})).collect::<Vec<_>>();
            let result = serde_json::json!({"version":1,"summary":{"total_tasks":total,"reported_tasks":task_json.len(),"tasks_with_result":tasks.iter().filter(|task|task.result.as_deref().is_some_and(|value|!value.trim().is_empty())).count(),"tasks_with_error":tasks.iter().filter(|task|task.error.as_deref().is_some_and(|value|!value.trim().is_empty())).count(),"truncated":total>100},"tasks":task_json,"truncated":total>100}).to_string();
            let seq = self.next_event_seq(&swarm.record_id).await?;
            let event_id = uuid::Uuid::new_v4().to_string();
            self.core.engine().execute_with(
                "BEGIN TRANSACTION; UPDATE $swarm SET state = $state, updated_at = time::now(), ended_at = time::now(), terminal_reason = $reason, result = $result WHERE owner_id = $owner AND state = 'running'; CREATE $event_id CONTENT { record_id: $event_record, owner_id: $owner, entity_kind: 'swarm', entity_id: $swarm_key, seq: $seq, kind: 'swarm.settled', from_state: 'running', to_state: $state, actor: 'scheduler', message: $reason, payload: $payload, created_at: time::now() }; COMMIT TRANSACTION;",
                vec![("swarm", value(Self::id("swarm", &swarm.record_id))), ("owner", value(self.owner_id.clone())), ("state", value(next.as_str().to_owned())), ("reason", value(reason.clone())), ("result", value(result)), ("event_id", value(Self::id("workforce_event", &event_id))), ("event_record", value(event_id)), ("swarm_key", value(swarm.record_id.clone())), ("seq", value(seq)), ("payload", value(serde_json::json!({"total":total,"completed":completed,"failed":failed,"cancelled":cancelled,"non_terminal":non_terminal}).to_string()))],
            ).await.map_err(Self::error)?;
            settled.push((swarm.record_id, next));
        }
        Ok(settled)
    }
}

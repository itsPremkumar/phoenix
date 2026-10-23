//! The swarm repository over SurrealDB.
//!
//! Swarm lifecycle, membership (a record relation), explicit task assignment
//! (another relation) and the settling rules that decide when a running swarm
//! has finished its goal — all on the same engine as the task graph they read.

use async_trait::async_trait;
use phoenix_core::{BotState, EventId, PhoenixError, Result, SwarmState};
use phoenix_storage::{SwarmMemberRow, SwarmRepository, SwarmRow, SwarmTaskRow, TaskRow};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::{
    engine::value, SurrealCoreStore, SurrealEngine, SurrealError, SurrealResult, SwarmRecord,
    TaskRecord,
};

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

fn record_key(id: &RecordId) -> String {
    match &id.key {
        RecordIdKey::String(value) => value.clone(),
        RecordIdKey::Uuid(value) => value.to_string(),
        RecordIdKey::Number(value) => value.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn swarm_row(record: SwarmRecord) -> SwarmRow {
    SwarmRow {
        id: record.record_id,
        goal_id: record
            .goal_id
            .as_ref()
            .map(record_key)
            .unwrap_or_default(),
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
        started_at: record.started_at.map(|time| time.to_string()),
        ended_at: record.ended_at.map(|time| time.to_string()),
    }
}

fn swarm_record(row: &SwarmRow, owner_id: &str) -> SurrealResult<SwarmRecord> {
    Ok(SwarmRecord {
        id: RecordId::new("swarm", row.id.as_str()),
        record_id: row.id.clone(),
        owner_id: owner_id.to_string(),
        goal_id: (!row.goal_id.is_empty()).then(|| RecordId::new("goal", row.goal_id.as_str())),
        name: row.name.clone(),
        state: row.state.clone(),
        strategy: row.strategy.clone(),
        max_concurrency: row.max_concurrency,
        budget: row.budget.clone(),
        plan_summary: row.plan_summary.clone(),
        result: row.result.clone(),
        error: row.error.clone(),
        terminal_reason: row.terminal_reason.clone(),
        created_at: parse_datetime(&row.created_at, "created_at")?,
        updated_at: optional_datetime(row.updated_at.as_deref(), "updated_at")?
            .unwrap_or_else(Datetime::now),
        started_at: optional_datetime(row.started_at.as_deref(), "started_at")?,
        ended_at: optional_datetime(row.ended_at.as_deref(), "ended_at")?,
    })
}

fn task_row(record: TaskRecord) -> TaskRow {
    TaskRow {
        id: record.record_id,
        goal_id: record
            .goal_id
            .as_ref()
            .map(|id| record_key(id))
            .unwrap_or_default(),
        parent_id: record.parent_id.as_ref().map(|id| record_key(id)),
        title: record.title,
        description: record.description,
        role: record.role,
        state: record.state,
        priority: record.priority,
        acceptance: record.acceptance,
        result: record.result,
        error: record.error,
        attempts: record.attempt,
        max_attempts: record.max_attempts,
        model: record.model,
        created_at: record.created_at.to_string(),
        updated_at: Some(record.updated_at.to_string()),
        started_at: record.started_at.map(|time| time.to_string()),
        ended_at: record.ended_at.map(|time| time.to_string()),
        tokens_in: record.tokens_in,
        tokens_out: record.tokens_out,
        cost_micros: record.cost_micros,
        owner_agent: record.lease_owner,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SwarmMemberEdge {
    id: RecordId,
    #[serde(rename = "in")]
    swarm: RecordId,
    #[serde(rename = "out")]
    bot: RecordId,
    role: Option<String>,
    state: String,
    joined_at: Datetime,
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

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct MemberBot {
    id: RecordId,
    record_id: String,
    role: Option<String>,
    state: String,
    paused_at: Option<Datetime>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct Total {
    total: i64,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct GoalStateRow {
    state: String,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct TaskMeta {
    record_id: String,
    role: Option<String>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct DependencyEdge {
    #[serde(rename = "in")]
    source: RecordId,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct RunUsage {
    tokens_in: i64,
    tokens_out: i64,
    cost_micros: i64,
}

/// The SurrealDB swarm repository, bound to one owner.
#[derive(Clone)]
pub struct SurrealSwarmRepository {
    engine: SurrealEngine,
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealSwarmRepository {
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

    /// The exact task assignment edges of one swarm.
    async fn swarm_task_ids(&self, swarm_id: &str) -> SurrealResult<Vec<RecordId>> {
        self.engine
            .query_with(
                "SELECT VALUE out FROM task_swarm WHERE in = $swarm;",
                vec![("swarm", value(RecordId::new("swarm", swarm_id)))],
            )
            .await
    }
}

#[async_trait]
impl SwarmRepository for SurrealSwarmRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn create_swarm(&self, swarm: &SwarmRow) -> Result<()> {
        let record = swarm_record(swarm, &self.owner_id).map_err(storage)?;
        self.core.upsert_swarm(&record).await.map_err(storage)
    }

    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>> {
        let record = self.core.get_swarm(id).await.map_err(storage)?;
        Ok(record
            .filter(|record| Self::visible(&record.owner_id, &self.owner_id))
            .map(swarm_row))
    }

    async fn list_swarms(&self, limit: usize) -> Result<Vec<SwarmRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<SwarmRecord> = self
            .engine
            .query_with(
                "SELECT * FROM swarm WHERE owner_id = $owner OR owner_id = $legacy \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("legacy", value(LEGACY_OWNER.to_string())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records.into_iter().map(swarm_row).collect())
    }

    async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<SwarmMemberRow>> {
        let edges: Vec<SwarmMemberEdge> = self
            .engine
            .query_with(
                "SELECT * FROM swarm_member WHERE in = $swarm;",
                vec![("swarm", value(RecordId::new("swarm", swarm_id)))],
            )
            .await
            .map_err(storage)?;
        Ok(edges
            .into_iter()
            .map(|edge| SwarmMemberRow {
                swarm_id: swarm_id.to_string(),
                bot_id: record_key(&edge.bot),
                role: edge.role,
                state: edge.state,
                joined_at: edge.joined_at.to_string(),
            })
            .collect())
    }

    async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>> {
        let tasks: Vec<TaskRecord> = self
            .engine
            .query_with(
                "SELECT * FROM task WHERE id IN (SELECT VALUE out FROM task_swarm WHERE in = $swarm) \
                 ORDER BY created_at ASC LIMIT 500;",
                vec![("swarm", value(RecordId::new("swarm", swarm_id)))],
            )
            .await
            .map_err(storage)?;
        Ok(tasks
            .into_iter()
            .map(|record| {
                let assigned_bot = record
                    .assigned_bot
                    .as_ref()
                    .map(|bot| record_key(bot));
                SwarmTaskRow {
                    task: task_row(record),
                    assigned_bot,
                }
            })
            .collect())
    }

    async fn start_swarm(&self, id: &str, actor: &str) -> Result<()> {
        let swarm = self
            .core
            .get_swarm(id)
            .await
            .map_err(storage)?
            .filter(|record| Self::visible(&record.owner_id, &self.owner_id))
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id: id.to_string(),
            })?;
        let from = SwarmState::parse(&swarm.state).ok_or_else(|| {
            PhoenixError::Storage(format!("invalid persisted swarm state: {}", swarm.state))
        })?;
        from.transition_to(SwarmState::Running)
            .map_err(storage)?;

        let goal_id = swarm.goal_id.clone().ok_or_else(|| {
            PhoenixError::Invalid("swarm has no goal to work".into())
        })?;
        let goals: Vec<GoalStateRow> = self
            .engine
            .query_with(
                "SELECT state FROM $goal;",
                vec![("goal", value(goal_id.clone()))],
            )
            .await
            .map_err(storage)?;
        match goals.first().map(|goal| goal.state.as_str()) {
            Some("active") => {}
            Some(other) => {
                return Err(PhoenixError::Invalid(format!(
                    "goal is {other}; only an active goal can start a swarm"
                )))
            }
            None => {
                return Err(PhoenixError::NotFound {
                    entity: "goal",
                    id: record_key(&goal_id),
                })
            }
        }

        // Strategy shape validation over the goal's measured task graph.
        let tasks: Vec<TaskMeta> = self
            .engine
            .query_with(
                "SELECT record_id, role FROM task WHERE goal_id = $goal;",
                vec![("goal", value(goal_id.clone()))],
            )
            .await
            .map_err(storage)?;
        let task_ids: Vec<RecordId> = tasks
            .iter()
            .map(|task| RecordId::new("task", task.record_id.as_str()))
            .collect();
        let edges: Vec<DependencyEdge> = if task_ids.is_empty() {
            Vec::new()
        } else {
            self.engine
                .query_with(
                    "SELECT in FROM task_dep WHERE in IN $tasks;",
                    vec![("tasks", value(task_ids.clone()))],
                )
                .await
                .map_err(storage)?
        };
        let mut dependency_counts: HashMap<String, i64> = HashMap::new();
        for edge in &edges {
            *dependency_counts
                .entry(record_key(&edge.source))
                .or_insert(0) += 1;
        }
        let task_count = tasks.len() as i64;
        let dependency_count = edges.len() as i64;
        let root_count = tasks
            .iter()
            .filter(|task| !dependency_counts.contains_key(&task.record_id))
            .count() as i64;
        let branching = tasks.iter().any(|task| {
            dependency_counts.get(&task.record_id).copied().unwrap_or(0) > 1
        }) || dependency_counts.values().any(|count| *count > 1);
        match swarm.strategy.as_str() {
            "sequential_workflow" => {
                if swarm.max_concurrency != 1
                    || task_count == 0
                    || dependency_count != task_count - 1
                    || root_count != 1
                    || branching
                {
                    return Err(PhoenixError::Invalid(
                        "sequential_workflow requires one non-branching task chain and max_concurrency = 1".into(),
                    ));
                }
            }
            "concurrent_workflow" if dependency_count != 0 => {
                return Err(PhoenixError::Invalid(
                    "concurrent_workflow requires independent tasks with no dependency edges".into(),
                ));
            }
            "goal_dag" | "concurrent_workflow" | "agent_rearrange" => {}
            other => {
                return Err(PhoenixError::Storage(format!(
                    "unknown persisted swarm strategy `{other}`"
                )))
            }
        }

        // Member bots with their effective role; only dispatchable, unpaused members
        // may receive work.
        let member_ids: Vec<RecordId> = self
            .engine
            .query_with(
                "SELECT VALUE out FROM swarm_member WHERE in = $swarm;",
                vec![("swarm", value(RecordId::new("swarm", id)))],
            )
            .await
            .map_err(storage)?;
        let bots: Vec<MemberBot> = if member_ids.is_empty() {
            Vec::new()
        } else {
            self.engine
                .query_with(
                    "SELECT * FROM bot WHERE id IN $bots;",
                    vec![("bots", value(member_ids))],
                )
                .await
                .map_err(storage)?
        };
        let edges: Vec<SwarmMemberEdge> = self
            .engine
            .query_with(
                "SELECT * FROM swarm_member WHERE in = $swarm;",
                vec![("swarm", value(RecordId::new("swarm", id)))],
            )
            .await
            .map_err(storage)?;
        let member_roles: HashMap<String, Option<String>> = edges
            .iter()
            .map(|edge| (record_key(&edge.bot), edge.role.clone()))
            .collect();
        let dispatchable: Vec<(String, String)> = bots
            .iter()
            .filter(|bot| {
                BotState::parse(&bot.state).is_some_and(|state| state.is_dispatchable())
                    && bot.paused_at.is_none()
            })
            .map(|bot| {
                let role = member_roles
                    .get(&bot.record_id)
                    .cloned()
                    .flatten()
                    .or_else(|| bot.role.clone())
                    .unwrap_or_default();
                (bot.record_id.clone(), role)
            })
            .collect();
        if dispatchable.is_empty() {
            return Err(PhoenixError::Invalid(
                "no member bot is dispatchable (all paused, suspended or archived)".into(),
            ));
        }

        self.engine
            .execute_with(
                "UPDATE $id SET state = 'running', started_at = time::now(), \
                 updated_at = time::now(), error = NONE;",
                vec![("id", value(RecordId::new("swarm", id)))],
            )
            .await
            .map_err(storage)?;
        self.append_workforce_event(
            "swarm",
            id,
            "swarm.state_changed",
            Some(from.as_str()),
            Some("running"),
            Some(actor),
            None,
            &serde_json::json!({}),
        )
        .await
        .map_err(storage)?;

        // Assign unassigned eligible tasks: role matches win, otherwise the member
        // with the fewest assignments in this batch.
        let eligible: Vec<TaskMeta> = self
            .engine
            .query_with(
                "SELECT record_id, role FROM task \
                 WHERE goal_id = $goal AND assigned_bot = NONE AND cancel_requested = false \
                 AND state IN ['pending', 'ready', 'waiting_dependency', 'retrying'] \
                 AND id NOT IN (SELECT VALUE out FROM task_swarm WHERE in = $swarm) \
                 ORDER BY priority DESC, created_at ASC LIMIT 500;",
                vec![
                    ("goal", value(goal_id)),
                    ("swarm", value(RecordId::new("swarm", id))),
                ],
            )
            .await
            .map_err(storage)?;
        let mut load: HashMap<String, u64> = dispatchable
            .iter()
            .map(|(bot, _)| (bot.clone(), 0))
            .collect();
        let mut assigned = 0usize;
        for task in eligible {
            let role_match = task
                .role
                .as_deref()
                .and_then(|role| {
                    dispatchable
                        .iter()
                        .find(|(_, member_role)| member_role == role)
                })
                .map(|(bot, _)| bot.clone());
            let chosen = role_match.or_else(|| {
                dispatchable
                    .iter()
                    .min_by_key(|(bot, _)| (load.get(bot).copied().unwrap_or(0), bot.clone()))
                    .map(|(bot, _)| bot.clone())
            });
            let Some(bot_id) = chosen else {
                continue;
            };
            let task_id = RecordId::new("task", task.record_id.as_str());
            self.engine
                .execute_with(
                    "UPDATE $task SET assigned_bot = $bot, updated_at = time::now();",
                    vec![
                        ("task", value(task_id.clone())),
                        ("bot", value(RecordId::new("bot", bot_id.as_str()))),
                    ],
                )
                .await
                .map_err(storage)?;
            self.engine
                .execute_with(
                    "RELATE $swarm->task_swarm->$task SET assigned_at = time::now();",
                    vec![
                        ("swarm", value(RecordId::new("swarm", id))),
                        ("task", value(task_id)),
                    ],
                )
                .await
                .map_err(storage)?;
            *load.entry(bot_id.clone()).or_insert(0) += 1;
            assigned += 1;
        }
        self.append_workforce_event(
            "swarm",
            id,
            "swarm.started",
            None,
            None,
            Some(actor),
            None,
            &serde_json::json!({"assigned_tasks": assigned, "members": dispatchable.len()}),
        )
        .await
        .map_err(storage)?;
        Ok(())
    }

    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()> {
        self.engine
            .execute_with(
                "DELETE swarm_member WHERE in = $swarm AND out = $bot;",
                vec![
                    ("swarm", value(RecordId::new("swarm", swarm_id))),
                    ("bot", value(RecordId::new("bot", bot_id))),
                ],
            )
            .await
            .map_err(storage)
    }

    async fn settle_swarms_for_goal(&self, goal_id: &str) -> Result<()> {
        let goal = RecordId::new("goal", goal_id);
        let swarms: Vec<SwarmRecord> = self
            .engine
            .query_with(
                "SELECT * FROM swarm WHERE goal_id = $goal AND state = 'running';",
                vec![("goal", value(goal))],
            )
            .await
            .map_err(storage)?;
        for swarm in swarms {
            let task_ids = self
                .swarm_task_ids(&swarm.record_id)
                .await
                .map_err(storage)?;
            if task_ids.is_empty() {
                continue;
            }
            let tasks: Vec<TaskRecord> = self
                .engine
                .query_with(
                    "SELECT * FROM task WHERE id IN $tasks;",
                    vec![("tasks", value(task_ids.clone()))],
                )
                .await
                .map_err(storage)?;
            let total = tasks.len() as i64;
            let completed = tasks
                .iter()
                .filter(|task| matches!(task.state.as_str(), "completed" | "skipped"))
                .count() as i64;
            let failed = tasks
                .iter()
                .filter(|task| task.state == "failed")
                .count() as i64;
            let cancelled = tasks
                .iter()
                .filter(|task| task.state == "cancelled")
                .count() as i64;
            let running = tasks
                .iter()
                .filter(|task| task.state == "running")
                .count() as i64;
            let non_terminal = total - completed - failed - cancelled;

            let (next, terminal_reason): (SwarmState, Option<String>) = if non_terminal == 0 {
                if cancelled == total {
                    (SwarmState::Cancelled, Some("all tasks cancelled".into()))
                } else if completed == 0 {
                    (SwarmState::Failed, Some("no task completed".into()))
                } else if failed + cancelled > 0 {
                    (
                        SwarmState::PartialSuccess,
                        Some(format!(
                            "{completed} completed, {} not completed",
                            failed + cancelled
                        )),
                    )
                } else {
                    (SwarmState::Completed, None)
                }
            } else {
                // Budget facts while work is still outstanding.
                let budget: phoenix_storage::SwarmBudget = swarm
                    .budget
                    .as_deref()
                    .and_then(|raw| serde_json::from_str(raw).ok())
                    .unwrap_or_default();
                let mut exhaustion: Option<String> = None;
                if let (Some(wall_secs), Some(started_at)) =
                    (budget.run.max_wall_clock_secs, swarm.started_at)
                {
                    let elapsed = (Datetime::now().into_inner() - started_at.into_inner())
                        .num_seconds();
                    if elapsed >= wall_secs as i64 {
                        exhaustion = Some("wall_clock_budget_exhausted".into());
                    }
                }
                if exhaustion.is_none() {
                    if let Some(max_tasks) = budget.max_tasks {
                        let claimed = tasks.iter().filter(|task| task.attempt > 0).count() as i64;
                        if claimed >= max_tasks as i64 && running == 0 {
                            exhaustion = Some("max_tasks_budget_exhausted".into());
                        }
                    }
                }
                if exhaustion.is_none() && running == 0 {
                    let runs: Vec<RunUsage> = self
                        .engine
                        .query_with(
                            "SELECT tokens_in, tokens_out, cost_micros FROM run \
                             WHERE id IN (SELECT VALUE out FROM task_run WHERE in IN $tasks);",
                            vec![("tasks", value(task_ids))],
                        )
                        .await
                        .map_err(storage)?;
                    let input: i64 = runs.iter().map(|run| run.tokens_in).sum();
                    let output: i64 = runs.iter().map(|run| run.tokens_out).sum();
                    let cost: i64 = runs.iter().map(|run| run.cost_micros).sum();
                    for (dimension, used, limit) in [
                        ("input_token_budget_exhausted", input, budget.run.max_input_tokens),
                        ("output_token_budget_exhausted", output, budget.run.max_output_tokens),
                    ] {
                        if exhaustion.is_none() {
                            if let Some(limit) = limit {
                                if used >= limit as i64 {
                                    exhaustion = Some(dimension.into());
                                }
                            }
                        }
                    }
                    if exhaustion.is_none() {
                        if let Some(max_total) = budget.run.max_total_tokens {
                            if input.saturating_add(output) >= max_total as i64 {
                                exhaustion = Some("token_budget_exhausted".into());
                            }
                        }
                    }
                    if exhaustion.is_none() {
                        if let Some(max_cost) = budget.run.max_cost_micros {
                            if cost >= max_cost as i64 {
                                exhaustion = Some("cost_budget_exhausted".into());
                            }
                        }
                    }
                }
                match exhaustion {
                    Some(reason) => (SwarmState::BudgetExhausted, Some(reason)),
                    None => continue,
                }
            };

            SwarmState::Running
                .transition_to(next)
                .map_err(storage)?;
            self.engine
                .execute_with(
                    "UPDATE $id SET state = $state, updated_at = time::now(), \
                     ended_at = time::now(), terminal_reason = $reason;",
                    vec![
                        ("id", value(RecordId::new("swarm", swarm.record_id.as_str()))),
                        ("state", value(next.as_str().to_string())),
                        (
                            "reason",
                            value(terminal_reason.clone()),
                        ),
                    ],
                )
                .await
                .map_err(storage)?;
            self.append_workforce_event(
                "swarm",
                &swarm.record_id,
                "swarm.state_changed",
                Some("running"),
                Some(next.as_str()),
                None,
                terminal_reason.as_deref(),
                &serde_json::json!({}),
            )
            .await
            .map_err(storage)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn swarm_round_trip_with_members_and_tasks() {
        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let repository = SurrealSwarmRepository::new(engine.clone(), "owner-a");

        let bot = crate::BotRecord {
            id: RecordId::new("bot", "bot_sw_1"),
            record_id: "bot_sw_1".into(),
            owner_id: "owner-a".into(),
            name: "SwarmBot".into(),
            display_name: None,
            role: Some("engineer".into()),
            model: None,
            soul: None,
            department: "engineering".into(),
            capabilities: vec![],
            toolsets: vec![],
            skills: vec![],
            budget: None,
            max_concurrency: 1,
            paused_reason: None,
            paused_at: None,
            state: "active".into(),
            heartbeat_at: None,
            heartbeat_task_id: None,
            heartbeat_details: None,
            version: 1,
            metadata: None,
            created_at: Datetime::now(),
            updated_at: Datetime::now(),
            archived_at: None,
        };
        crate::SurrealCoreStore::new(engine.clone())
            .upsert_bot(&bot)
            .await
            .expect("bot is written");

        let swarm = SwarmRow {
            id: "swarm_1".into(),
            goal_id: "goal_1".into(),
            name: Some("Test Swarm".into()),
            state: "planning".into(),
            strategy: "goal_dag".into(),
            max_concurrency: 2,
            budget: None,
            plan_summary: None,
            result: None,
            error: None,
            terminal_reason: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            started_at: None,
            ended_at: None,
        };
        repository.create_swarm(&swarm).await.expect("swarm is created");

        let fetched = repository
            .get_swarm("swarm_1")
            .await
            .expect("swarm is readable")
            .expect("swarm exists");
        assert_eq!(fetched.goal_id, "goal_1");

        // The goal does not exist yet, so starting must fail with NotFound.
        let started = repository.start_swarm("swarm_1", "operator").await;
        assert!(started.is_err());

        let members = repository
            .list_swarm_members("swarm_1")
            .await
            .expect("members are readable");
        assert!(members.is_empty());

        let tasks = repository
            .list_swarm_tasks("swarm_1")
            .await
            .expect("swarm tasks are readable");
        assert!(tasks.is_empty());

        repository
            .settle_swarms_for_goal("goal_1")
            .await
            .expect("settle is a no-op without running swarms");
    }
}

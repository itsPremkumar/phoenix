//! Phoenix task worker contract backed by SurrealDB's transactional task graph.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, TaskId};
use phoenix_storage::{
    GoalRow, SwarmBudget, SwarmBudgetState, TaskCancellationStatus, TaskClaim, TaskDependencyResult,
    TaskEventRow, TaskGraphRow, TaskRepository, TaskReviewDecision, TaskRoute, TaskRouteCondition,
    TaskRouteRow, TaskRow,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::{SurrealCoreStore, TaskRecord, engine::value};

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct TaskRunReference {
    run_id: RecordId,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct ToolMessageCount {
    total: i64,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct DependencyTaskMeta {
    record_id: String,
    goal_id: Option<RecordId>,
    state: String,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct DependencyEdge {
    task: RecordId,
    dependency: RecordId,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct RouteCount {
    total: u64,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct DispatchBot {
    record_id: String,
    name: String,
    state: String,
    max_concurrency: i64,
    paused_at: Option<Datetime>,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct DispatchSwarm {
    swarm_id: String,
    state: String,
    max_concurrency: i64,
    budget: Option<String>,
    started_at: Option<Datetime>,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct DispatchCount {
    total: i64,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct DispatchKillSwitch {
    active: bool,
}

#[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
struct DispatchRoute {
    resolved: bool,
    taken: Option<bool>,
}

#[derive(Default, serde::Deserialize, surrealdb::types::SurrealValue)]
struct RunBudgetTotals {
    tokens_in: i64,
    tokens_out: i64,
    cost_micros: i64,
    steps: i64,
}

#[derive(Clone)]
pub struct SurrealTaskRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealTaskRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn key(id: &RecordId) -> String {
        match &id.key {
            RecordIdKey::String(value) => value.clone(),
            RecordIdKey::Uuid(value) => value.to_string(),
            RecordIdKey::Number(value) => value.to_string(),
            other => serde_json::to_string(other).unwrap_or_default(),
        }
    }

    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, RecordIdKey::String(key.to_owned()))
    }

    fn parse_time(raw: &str, field: &str) -> Result<Datetime> {
        raw.parse::<Datetime>()
            .map_err(|error| PhoenixError::Invalid(format!("invalid {field} timestamp: {error}")))
    }

    fn row(task: TaskRecord) -> TaskRow {
        TaskRow {
            id: task.record_id,
            goal_id: task.goal_id.as_ref().map(Self::key).unwrap_or_default(),
            parent_id: task.parent_id.as_ref().map(Self::key),
            title: task.title,
            description: task.description,
            role: task.role,
            state: task.state,
            priority: task.priority,
            acceptance: task.acceptance,
            result: task.result,
            error: task.error,
            attempts: task.attempt,
            max_attempts: task.max_attempts,
            model: task.model,
            created_at: task.created_at.to_string(),
            updated_at: Some(task.updated_at.to_string()),
            started_at: task.started_at.map(|time| time.to_string()),
            ended_at: task.ended_at.map(|time| time.to_string()),
            tokens_in: task.tokens_in,
            tokens_out: task.tokens_out,
            cost_micros: task.cost_micros,
            owner_agent: task.lease_owner,
        }
    }

    fn error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
}

#[async_trait]
impl TaskRepository for SurrealTaskRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn TaskRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn insert_goal(&self, goal: &GoalRow) -> Result<()> {
        let created_at = Self::parse_time(&goal.created_at, "created_at")?;
        let updated_at = goal
            .updated_at
            .as_deref()
            .map(|raw| Self::parse_time(raw, "updated_at"))
            .transpose()?
            .unwrap_or(created_at);
        let record = crate::GoalRecord {
            id: RecordId::new("goal", goal.id.as_str()),
            record_id: goal.id.clone(),
            owner_id: self.owner_id.clone(),
            title: goal.title.clone(),
            description: goal.description.clone(),
            state: goal.state.clone(),
            plan: goal.plan.clone(),
            completed_at: goal
                .completed_at
                .as_deref()
                .map(|raw| Self::parse_time(raw, "completed_at"))
                .transpose()?,
            budget: goal.budget.clone(),
            result: goal.result.clone(),
            created_at,
            updated_at,
        };
        self.core.create_goal(&record).await.map_err(Self::error)
    }

    async fn get_goal(&self, id: phoenix_core::GoalId) -> Result<Option<GoalRow>> {
        self.core
            .get_goal_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)
            .map(|goal| {
                goal.map(|goal| GoalRow {
                    id: goal.record_id,
                    title: goal.title,
                    description: goal.description,
                    state: goal.state,
                    plan: goal.plan,
                    created_at: goal.created_at.to_string(),
                    updated_at: Some(goal.updated_at.to_string()),
                    completed_at: goal.completed_at.map(|time| time.to_string()),
                    budget: goal.budget,
                    result: goal.result,
                })
            })
    }

    async fn list_goals(&self, limit: usize) -> Result<Vec<GoalRow>> {
        self.core
            .list_goals_for_owner(&self.owner_id, limit)
            .await
            .map_err(Self::error)
            .map(|goals| {
                goals
                    .into_iter()
                    .map(|goal| GoalRow {
                        id: goal.record_id,
                        title: goal.title,
                        description: goal.description,
                        state: goal.state,
                        plan: goal.plan,
                        created_at: goal.created_at.to_string(),
                        updated_at: Some(goal.updated_at.to_string()),
                        completed_at: goal.completed_at.map(|time| time.to_string()),
                        budget: goal.budget,
                        result: goal.result,
                    })
                    .collect()
            })
    }

    async fn update_goal_state(
        &self,
        id: phoenix_core::GoalId,
        state: phoenix_core::GoalState,
    ) -> Result<()> {
        let current = self
            .get_goal(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: id.to_string(),
            })?;
        let current_state = phoenix_core::GoalState::parse(&current.state)
            .ok_or_else(|| PhoenixError::Storage("invalid persisted goal state".into()))?;
        current_state
            .transition_to(state)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if !self
            .core
            .update_goal_state_for_owner(&id.to_string(), &self.owner_id, state.as_str())
            .await
            .map_err(Self::error)?
        {
            return Err(PhoenixError::NotFound {
                entity: "goal",
                id: id.to_string(),
            });
        }
        Ok(())
    }

    async fn list_tasks_by_goal(&self, goal_id: phoenix_core::GoalId) -> Result<Vec<TaskRow>> {
        self.core
            .list_tasks_for_goal_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)
            .map(|tasks| tasks.into_iter().map(Self::row).collect())
    }

    async fn list_tasks_by_state(
        &self,
        state: phoenix_core::TaskState,
        limit: usize,
    ) -> Result<Vec<TaskRow>> {
        self.core
            .list_tasks_for_owner_state(&self.owner_id, state.as_str(), limit)
            .await
            .map_err(Self::error)
            .map(|tasks| tasks.into_iter().map(Self::row).collect())
    }

    async fn list_task_events(&self, task_id: TaskId, limit: usize) -> Result<Vec<TaskEventRow>> {
        self.core
            .list_task_events_for_owner(&task_id.to_string(), &self.owner_id, limit)
            .await
            .map_err(Self::error)
            .map(|events| {
                events
                    .into_iter()
                    .map(|event| TaskEventRow {
                        id: event.record_id,
                        task_id: Self::key(&event.task_id),
                        seq: event.seq,
                        kind: event.kind,
                        from_state: event.from_state,
                        to_state: event.to_state,
                        worker_id: event.worker_id,
                        detail: event.detail,
                        created_at: event.created_at.to_string(),
                    })
                    .collect()
            })
    }

    async fn link_task_run_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        run_id: RunId,
    ) -> Result<()> {
        self.core
            .link_task_run_claim_for_owner(
                &task_id.to_string(),
                &self.owner_id,
                worker_id,
                &run_id.to_string(),
            )
            .await
            .map_err(|error| {
                let message = error.to_string();
                if message.contains("task lease is stale") {
                    PhoenixError::PermissionDenied(message)
                } else {
                    Self::error(error)
                }
            })
    }

    async fn list_task_run_ids(&self, task_id: TaskId) -> Result<Vec<RunId>> {
        self.core
            .list_task_run_ids_for_owner(&task_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)?
            .into_iter()
            .map(|raw| {
                raw.parse::<RunId>().map_err(|error| {
                    PhoenixError::Storage(format!("invalid linked run id: {error}"))
                })
            })
            .collect()
    }

    async fn list_task_dependencies(&self, task_id: TaskId) -> Result<Vec<TaskId>> {
        self.core
            .task_dependencies_for_owner(&task_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)?
            .into_iter()
            .map(|task| {
                task.record_id.parse::<TaskId>().map_err(|error| {
                    PhoenixError::Storage(format!("invalid dependency task id: {error}"))
                })
            })
            .collect()
    }

    async fn completed_task_dependency_results(
        &self,
        task_id: TaskId,
    ) -> Result<Vec<TaskDependencyResult>> {
        self.core
            .completed_task_dependency_results_for_owner(&task_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)?
            .into_iter()
            .map(|task| {
                let id = task.record_id.parse::<TaskId>().map_err(|error| {
                    PhoenixError::Storage(format!("invalid dependency task id: {error}"))
                })?;
                let result = task.result.ok_or_else(|| {
                    PhoenixError::Storage("completed dependency has no stored result".into())
                })?;
                Ok(TaskDependencyResult {
                    id,
                    title: task.title,
                    result,
                })
            })
            .collect()
    }

    async fn task_assigned_bot(&self, task_id: TaskId) -> Result<Option<String>> {
        self.core
            .get_task_for_owner(&task_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)
            .map(|task| task.and_then(|task| task.assigned_bot.as_ref().map(Self::key)))
    }

    async fn task_dispatch_blockers(&self, task_id: TaskId) -> Result<Vec<String>> {
        let task = self
            .core
            .get_task_for_owner(&task_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            })?;
        let mut blockers = Vec::new();
        let kill: Vec<DispatchKillSwitch> = self.core.engine().query_with(
            "SELECT active FROM kill_switch WHERE id = 'global' LIMIT 1;",
            vec![],
        ).await.map_err(Self::error)?;
        if kill.iter().any(|row| row.active) {
            blockers.push("global kill switch is engaged".to_owned());
        }
        if let Some(bot_id) = task.assigned_bot.as_ref() {
            let bots: Vec<DispatchBot> = self.core.engine().query_with(
                "SELECT record_id, name, state, max_concurrency, paused_at FROM bot WHERE id = $bot AND owner_id = $owner LIMIT 1;",
                vec![("bot", value(bot_id.clone())), ("owner", value(self.owner_id.clone()))],
            ).await.map_err(Self::error)?;
            let Some(bot) = bots.first() else {
                blockers.push(format!("assigned bot `{}` no longer exists", Self::key(bot_id)));
                return Ok(blockers);
            };
            if bot.state != "active" {
                blockers.push(format!("bot `{}` is {}", bot.name, bot.state));
            }
            if bot.paused_at.is_some() {
                blockers.push(format!("bot `{}` is paused", bot.name));
            }
            let bot_load: Vec<DispatchCount> = self.core.engine().query_with(
                "SELECT count() AS total FROM task WHERE owner_id = $owner AND assigned_bot = $bot AND state = 'running' AND lease_expires > time::now() GROUP ALL;",
                vec![("owner", value(self.owner_id.clone())), ("bot", value(bot_id.clone()))],
            ).await.map_err(Self::error)?;
            let active = bot_load.first().map_or(0, |count| count.total);
            if active >= bot.max_concurrency.max(1) {
                blockers.push(format!("bot `{}` concurrency cap reached ({active}/{})", bot.name, bot.max_concurrency.max(1)));
            }
        }

        let swarms: Vec<DispatchSwarm> = self.core.engine().query_with(
            "SELECT in.record_id AS swarm_id, in.state AS state, in.max_concurrency AS max_concurrency, in.budget AS budget, in.started_at AS started_at FROM task_swarm WHERE out = $task AND in.owner_id = $owner;",
            vec![("task", value(Self::id("task", &task_id.to_string()))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        for swarm in swarms {
            if !matches!(swarm.state.as_str(), "running" | "aggregating") {
                if matches!(swarm.state.as_str(), "planning" | "paused") {
                    blockers.push(format!("swarm `{}` is {}", swarm.swarm_id, swarm.state));
                }
                continue;
            }
            let active_rows: Vec<DispatchCount> = self.core.engine().query_with(
                "SELECT count() AS total FROM task_swarm WHERE in = type::record('swarm', $swarm) AND in.owner_id = $owner AND out.state = 'running' AND out.lease_expires > time::now() AND out.id != $task GROUP ALL;",
                vec![("swarm", value(swarm.swarm_id.clone())), ("owner", value(self.owner_id.clone())), ("task", value(Self::id("task", &task_id.to_string())))],
            ).await.map_err(Self::error)?;
            let active = active_rows.first().map_or(0, |count| count.total);
            if active >= swarm.max_concurrency.max(1) {
                blockers.push(format!("swarm `{}` concurrency cap reached ({active}/{})", swarm.swarm_id, swarm.max_concurrency.max(1)));
            }
            if let Some(raw) = swarm.budget.as_deref() {
                if let Ok(budget) = serde_json::from_str::<SwarmBudget>(raw) {
                    if let Some(max_tasks) = budget.max_tasks {
                        let spent: Vec<DispatchCount> = self.core.engine().query_with(
                            "SELECT count() AS total FROM task_swarm WHERE in = type::record('swarm', $swarm) AND in.owner_id = $owner AND out.attempt > 0 GROUP ALL;",
                            vec![("swarm", value(swarm.swarm_id.clone())), ("owner", value(self.owner_id.clone()))],
                        ).await.map_err(Self::error)?;
                        let count = spent.first().map_or(0, |row| row.total);
                        if count >= i64::from(max_tasks) {
                            blockers.push(format!("swarm `{}` task budget exhausted ({count}/{max_tasks})", swarm.swarm_id));
                        }
                    }
                    if let (Some(limit), Some(started)) = (budget.run.max_wall_clock_secs, swarm.started_at.as_ref()) {
                        if chrono::DateTime::parse_from_rfc3339(&started.to_string()).ok().is_some_and(|started| chrono::Utc::now().signed_duration_since(started.with_timezone(&chrono::Utc)).num_seconds() >= i64::try_from(limit).unwrap_or(i64::MAX)) {
                            blockers.push(format!("swarm `{}` wall-clock budget exhausted", swarm.swarm_id));
                        }
                    }
                }
            }
        }

        let routes: Vec<DispatchRoute> = self.core.engine().query_with(
            "SELECT resolved, taken FROM task_route WHERE owner_id = $owner AND target_task_id = $task;",
            vec![("owner", value(self.owner_id.clone())), ("task", value(Self::id("task", &task_id.to_string())))],
        ).await.map_err(Self::error)?;
        if !routes.is_empty() && (routes.iter().any(|route| !route.resolved) || !routes.iter().any(|route| route.taken == Some(true))) {
            blockers.push("conditional task routes are not resolved for dispatch".to_owned());
        }
        Ok(blockers)
    }

    async fn task_swarm_budget(&self, task_id: TaskId) -> Result<Option<SwarmBudgetState>> {
        if self.get_task(task_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            });
        }
        let rows: Vec<DispatchSwarm> = self.core.engine().query_with(
            "SELECT in.record_id AS swarm_id, in.state AS state, in.max_concurrency AS max_concurrency, in.budget AS budget, in.started_at AS started_at FROM task_swarm WHERE out = $task AND in.owner_id = $owner LIMIT 1;",
            vec![("task", value(Self::id("task", &task_id.to_string()))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let Some(swarm) = rows.into_iter().next() else { return Ok(None); };
        let budget = swarm.budget.as_deref().map(serde_json::from_str::<SwarmBudget>).transpose().map_err(Self::error)?.unwrap_or_default().run;
        let runs: Vec<RunBudgetTotals> = self.core.engine().query_with(
            "SELECT math::sum(tokens_in) AS tokens_in, math::sum(tokens_out) AS tokens_out, math::sum(cost_micros) AS cost_micros, math::sum(steps) AS steps FROM run WHERE owner_id = $owner AND id IN (SELECT VALUE out FROM task_run WHERE owner_id = $owner AND in IN (SELECT VALUE out FROM task_swarm WHERE owner_id = $owner AND in = $swarm));",
            vec![("swarm", value(Self::id("swarm", &swarm.swarm_id))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let totals = runs.into_iter().next().unwrap_or_default();
        let tools: Vec<DispatchCount> = self.core.engine().query_with(
            "SELECT count() AS total FROM tool_invocation WHERE owner_id = $owner AND status = 'succeeded' AND run_id IN (SELECT VALUE out FROM task_run WHERE owner_id = $owner AND in IN (SELECT VALUE out FROM task_swarm WHERE owner_id = $owner AND in = $swarm)) GROUP ALL;",
            vec![("swarm", value(Self::id("swarm", &swarm.swarm_id))), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::error)?;
        let elapsed_ms = swarm.started_at.as_ref().and_then(|started| chrono::DateTime::parse_from_rfc3339(&started.to_string()).ok()).map(|started| chrono::Utc::now().signed_duration_since(started.with_timezone(&chrono::Utc)).num_milliseconds().max(0) as u64).unwrap_or(0);
        Ok(Some(SwarmBudgetState {
            swarm_id: swarm.swarm_id,
            budget,
            snapshot: phoenix_core::BudgetSnapshot {
                input_tokens: totals.tokens_in.max(0) as u64,
                output_tokens: totals.tokens_out.max(0) as u64,
                cost_micros: totals.cost_micros.max(0) as u64,
                steps: totals.steps.max(0) as u64,
                tool_calls: tools.first().map_or(0, |row| row.total.max(0) as u64),
                elapsed_ms,
            },
        }))
    }

    async fn task_goal_budget(
        &self,
        task_id: TaskId,
    ) -> Result<Option<phoenix_storage::TaskGoalBudgetState>> {
        let Some(task) = self
            .core
            .get_task_for_owner(&task_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)?
        else {
            return Err(PhoenixError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            });
        };
        let Some(goal_id) = task.goal_id.clone() else {
            return Ok(None);
        };
        let Some(goal) = self
            .core
            .get_goal_for_owner(&Self::key(&goal_id), &self.owner_id)
            .await
            .map_err(Self::error)?
        else {
            return Err(PhoenixError::NotFound {
                entity: "goal",
                id: Self::key(&goal_id),
            });
        };
        let Some(budget) = goal
            .budget
            .as_deref()
            .map(serde_json::from_str::<phoenix_core::Budget>)
            .transpose()
            .map_err(|error| {
                PhoenixError::Storage(format!("goal execution budget is invalid: {error}"))
            })?
        else {
            return Ok(None);
        };
        if budget.is_unlimited() {
            return Ok(None);
        }

        let tasks = self
            .core
            .list_tasks_for_goal_owner(&Self::key(&goal_id), &self.owner_id)
            .await
            .map_err(Self::error)?;
        let mut snapshot = phoenix_core::BudgetSnapshot {
            input_tokens: 0,
            output_tokens: 0,
            cost_micros: 0,
            steps: 0,
            tool_calls: 0,
            elapsed_ms: 0,
        };
        for task in tasks {
            let run_links = self
                .core
                .engine()
                .query_with::<TaskRunReference>(
                    "SELECT out AS run_id FROM task_run WHERE in = $task AND owner_id = $owner;",
                    vec![
                        ("task", crate::engine::value(task.id.clone())),
                        ("owner", crate::engine::value(self.owner_id.clone())),
                    ],
                )
                .await
                .map_err(Self::error)?;
            for link in run_links {
                let Some(run) = self
                    .core
                    .engine()
                    .query_with::<crate::RunRecord>(
                        "SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;",
                        vec![
                            ("id", crate::engine::value(link.run_id)),
                            ("owner", crate::engine::value(self.owner_id.clone())),
                        ],
                    )
                    .await
                    .map_err(Self::error)?
                    .into_iter()
                    .next()
                else {
                    continue;
                };
                snapshot.input_tokens = snapshot
                    .input_tokens
                    .saturating_add(run.tokens_in.max(0) as u64);
                snapshot.output_tokens = snapshot
                    .output_tokens
                    .saturating_add(run.tokens_out.max(0) as u64);
                snapshot.cost_micros = snapshot
                    .cost_micros
                    .saturating_add(run.cost_micros.max(0) as u64);
                snapshot.steps = snapshot.steps.saturating_add(run.steps.max(0) as u64);
                let ended = run
                    .finished_at
                    .or(run.ended_at)
                    .unwrap_or_else(surrealdb::types::Datetime::now);
                if let (Ok(ended), Ok(started)) = (
                    chrono::DateTime::parse_from_rfc3339(&ended.to_string()),
                    chrono::DateTime::parse_from_rfc3339(&run.started_at.to_string()),
                ) {
                    snapshot.elapsed_ms = snapshot.elapsed_ms.saturating_add(
                        ended.signed_duration_since(started).num_milliseconds().max(0) as u64,
                    );
                }
                if let Some(thread_id) = run.thread_id {
                    let counts = self.core.engine().query_with::<ToolMessageCount>(
                        "SELECT count() AS total FROM message WHERE owner_id = $owner AND thread_id = $thread AND run_id = $run AND role = 'tool' GROUP ALL;",
                        vec![("owner", crate::engine::value(self.owner_id.clone())), ("thread", crate::engine::value(thread_id)), ("run", crate::engine::value(run.id))],
                    ).await.map_err(Self::error)?;
                    if let Some(count) = counts.first() {
                        snapshot.tool_calls = snapshot
                            .tool_calls
                            .saturating_add(count.total.max(0) as u64);
                    }
                }
            }
        }
        Ok(Some(phoenix_storage::TaskGoalBudgetState {
            goal_id: Self::key(&goal_id.key),
            budget,
            snapshot,
        }))
    }

    async fn list_goal_task_graph_rows(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> Result<Vec<TaskGraphRow>> {
        self.core
            .list_tasks_for_goal_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)
            .map(|tasks| {
                tasks
                    .into_iter()
                    .map(|task| TaskGraphRow {
                        id: task.record_id,
                        title: task.title,
                        role: task.role,
                        state: task.state,
                        assigned_bot: task.assigned_bot.as_ref().map(Self::key),
                        attempts: task.attempt,
                    })
                    .collect()
            })
    }

    async fn list_goal_task_dependency_edges(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> Result<Vec<(String, String)>> {
        self.core
            .list_goal_task_dependency_edges_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)
            .map(|edges| {
                let mut edges = edges
                    .into_iter()
                    .map(|edge| (Self::key(&edge.task), Self::key(&edge.dependency)))
                    .collect::<Vec<_>>();
                edges.sort();
                edges
            })
    }

    async fn list_goal_task_routes(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> Result<Vec<TaskRouteRow>> {
        self.core
            .list_goal_task_routes_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)
            .map(|routes| {
                let mut routes = routes
                    .into_iter()
                    .map(|route| TaskRouteRow {
                        source: Self::key(&route.source_task_id),
                        target: Self::key(&route.target_task_id),
                        condition: serde_json::from_str::<TaskRouteCondition>(
                            &route.condition_json,
                        )
                        .unwrap_or(TaskRouteCondition::Always),
                        resolved: route.resolved,
                        taken: route.taken,
                        evaluated_at: route.evaluated_at.map(|time| time.to_string()),
                    })
                    .collect::<Vec<_>>();
                routes.sort_by(|left, right| {
                    (&left.source, &left.target).cmp(&(&right.source, &right.target))
                });
                routes
            })
    }

    async fn get_task(&self, id: TaskId) -> Result<Option<TaskRow>> {
        self.core
            .get_task_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)
            .map(|row| row.map(Self::row))
    }

    async fn task_for_run(&self, run_id: RunId) -> Result<Option<TaskRow>> {
        self.core
            .task_for_run_for_owner(&run_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)
            .map(|row| row.map(Self::row))
    }

    async fn insert_task(&self, task: &TaskRow) -> Result<()> {
        let record = TaskRecord {
            id: RecordId::new("task", task.id.as_str()),
            record_id: task.id.clone(),
            owner_id: self.owner_id.clone(),
            goal_id: if task.goal_id.is_empty() {
                None
            } else {
                Some(RecordId::new("goal", task.goal_id.as_str()))
            },
            parent_id: task
                .parent_id
                .as_deref()
                .map(|id| RecordId::new("task", id)),
            title: task.title.clone(),
            description: task.description.clone(),
            state: task.state.clone(),
            role: task.role.clone(),
            priority: task.priority,
            acceptance: task.acceptance.clone(),
            lease_owner: task.owner_agent.clone(),
            lease_expires: None,
            attempt: task.attempts,
            max_attempts: task.max_attempts,
            model: task.model.clone(),
            result: task.result.clone(),
            error: task.error.clone(),
            started_at: task
                .started_at
                .as_deref()
                .map(|raw| Self::parse_time(raw, "started_at"))
                .transpose()?,
            ended_at: task
                .ended_at
                .as_deref()
                .map(|raw| Self::parse_time(raw, "ended_at"))
                .transpose()?,
            tokens_in: task.tokens_in,
            tokens_out: task.tokens_out,
            cost_micros: task.cost_micros,
            assigned_bot: None,
            cancel_requested: false,
            owner_agent: task.owner_agent.clone(),
            created_at: Self::parse_time(&task.created_at, "created_at")?,
            updated_at: task
                .updated_at
                .as_deref()
                .map(|raw| Self::parse_time(raw, "updated_at"))
                .transpose()?
                .unwrap_or_else(Datetime::now),
        };
        self.core.create_task(&record).await.map_err(Self::error)
    }

    async fn replace_task_dependencies(
        &self,
        task_id: TaskId,
        dependencies: Vec<TaskId>,
    ) -> Result<()> {
        if dependencies.len() > 50 {
            return Err(PhoenixError::Invalid(
                "a task may have at most 50 direct dependencies".into(),
            ));
        }
        let mut unique = HashSet::with_capacity(dependencies.len());
        if dependencies
            .iter()
            .any(|dependency| !unique.insert(*dependency))
        {
            return Err(PhoenixError::Invalid(
                "duplicate task dependencies are not allowed".into(),
            ));
        }
        if unique.contains(&task_id) {
            return Err(PhoenixError::Invalid(
                "a task cannot depend on itself".into(),
            ));
        }

        let owner = self.owner_id.clone();
        let task_key = task_id.to_string();
        let task_key_for_error = task_key.clone();
        let dependency_keys = dependencies
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        let result = self.core.engine().transaction(move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query(
                    "SELECT record_id, goal_id, state FROM task WHERE record_id = $task AND owner_id = $owner LIMIT 1;"
                ).bind(("task", task_key.clone())).bind(("owner", owner.clone())).await
                    .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                let rows: Vec<DependencyTaskMeta> = response.take(0)
                    .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                let task = rows.into_iter().next().ok_or_else(|| crate::SurrealError::Record(
                    format!("task {task_key} was not found for owner {owner}")))?;
                let goal_id = task.goal_id.ok_or_else(|| crate::SurrealError::Record(
                    "task dependencies require a task attached to a goal".into()))?;
                if !matches!(task.state.as_str(), "pending" | "waiting_dependency") {
                    return Err(crate::SurrealError::Record(
                        "dependencies can only change while a task is pending or waiting on dependencies".into()));
                }

                let mut response = transaction.query(
                    "SELECT count() AS total FROM task_route WHERE owner_id = $owner AND target_task_id = $task GROUP ALL;"
                ).bind(("owner", owner.clone())).bind(("task", crate::engine::value(RecordId::new("task", task_key.clone())))).await
                    .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                let route_counts: Vec<RouteCount> = response.take(0)
                    .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                if route_counts.first().is_some_and(|count| count.total > 0) {
                    return Err(crate::SurrealError::Record(
                        "dependencies for a conditional workflow task can only change by replacing its unstarted goal plan".into()));
                }

                let mut dependency_tasks = Vec::new();
                if !dependency_keys.is_empty() {
                    let mut response = transaction.query(
                        "SELECT record_id, goal_id, state FROM task WHERE record_id IN $ids AND owner_id = $owner AND goal_id = $goal;"
                    ).bind(("ids", crate::engine::value(dependency_keys.clone())))
                     .bind(("owner", owner.clone())).bind(("goal", crate::engine::value(goal_id.clone()))).await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check().map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    dependency_tasks = response.take::<Vec<DependencyTaskMeta>>(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let found = dependency_tasks.iter().map(|row| row.record_id.as_str()).collect::<HashSet<_>>();
                    if let Some(missing) = dependency_keys.iter().find(|id| !found.contains(id.as_str())) {
                        return Err(crate::SurrealError::Record(format!(
                            "dependency task {missing} was not found for this owner and goal")));
                    }
                }

                let mut response = transaction.query(
                    "SELECT in AS task, out AS dependency FROM task_dep WHERE in.goal_id = $goal AND in.owner_id = $owner;"
                ).bind(("goal", crate::engine::value(goal_id.clone()))).bind(("owner", owner.clone())).await
                    .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                let existing_edges: Vec<DependencyEdge> = response.take(0)
                    .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                let mut adjacency: HashMap<String, HashSet<String>> = HashMap::new();
                for edge in existing_edges {
                    let from = Self::key(&edge.task);
                    if from != task_key {
                        adjacency.entry(from).or_default().insert(Self::key(&edge.dependency));
                    }
                }
                for dependency in &dependency_keys {
                    let mut pending = vec![dependency.clone()];
                    let mut visited = HashSet::new();
                    while let Some(current) = pending.pop() {
                        if current == task_key {
                            return Err(crate::SurrealError::Record("task dependencies would create a cycle".into()));
                        }
                        if visited.insert(current.clone()) {
                            if let Some(next) = adjacency.get(&current) { pending.extend(next.iter().cloned()); }
                        }
                    }
                }

                transaction.query("DELETE task_dep WHERE in = $task;")
                    .bind(("task", crate::engine::value(RecordId::new("task", task_key.clone())))).await
                    .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                for dependency in &dependency_keys {
                    transaction.query("RELATE $task->task_dep->$dependency SET kind = 'depends_on', weight = 1, created_at = time::now();")
                        .bind(("task", crate::engine::value(RecordId::new("task", task_key.clone()))))
                        .bind(("dependency", crate::engine::value(RecordId::new("task", dependency.as_str())))).await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check().map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                }
                let waiting = dependency_tasks.iter().any(|dependency| !matches!(dependency.state.as_str(), "completed" | "skipped"));
                transaction.query("UPDATE $task SET state = $state, updated_at = time::now() WHERE owner_id = $owner;")
                    .bind(("task", crate::engine::value(RecordId::new("task", task_key))))
                    .bind(("state", crate::engine::value(if waiting { "waiting_dependency" } else { "pending" })))
                    .bind(("owner", crate::engine::value(owner))).await
                    .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                Ok(())
            })
        }).await;
        match result {
            Ok(()) => Ok(()),
            Err(crate::SurrealError::Record(message))
                if message.contains("was not found for owner") =>
            {
                Err(PhoenixError::NotFound {
                    entity: "task",
                    id: task_key_for_error,
                })
            }
            Err(crate::SurrealError::Record(message))
                if message.starts_with("dependency task ") =>
            {
                let id = message
                    .strip_prefix("dependency task ")
                    .and_then(|message| message.split_whitespace().next())
                    .unwrap_or_default()
                    .to_string();
                Err(PhoenixError::NotFound {
                    entity: "dependency task",
                    id,
                })
            }
            Err(crate::SurrealError::Record(message)) => Err(PhoenixError::Invalid(message)),
            Err(error) => Err(Self::error(error)),
        }
    }

    async fn update_task_state(&self, id: TaskId, state: phoenix_core::TaskState) -> Result<()> {
        self.core
            .update_task_state_for_owner(&id.to_string(), &self.owner_id, state.as_str())
            .await
            .map_err(Self::error)
    }

    async fn apply_goal_task_plan(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<TaskRow>,
        dependencies: Vec<(TaskId, Vec<TaskId>)>,
        routes: Vec<TaskRoute>,
    ) -> Result<()> {
        let mut records = Vec::with_capacity(tasks.len());
        for task in &tasks {
            records.push(TaskRecord {
                id: RecordId::new("task", task.id.as_str()),
                record_id: task.id.clone(),
                owner_id: self.owner_id.clone(),
                goal_id: Some(RecordId::new("goal", goal_id.to_string())),
                parent_id: task
                    .parent_id
                    .as_deref()
                    .map(|id| RecordId::new("task", id)),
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
                result: task.result.clone(),
                error: task.error.clone(),
                started_at: None,
                ended_at: None,
                tokens_in: task.tokens_in,
                tokens_out: task.tokens_out,
                cost_micros: task.cost_micros,
                assigned_bot: None,
                cancel_requested: false,
                owner_agent: task.owner_agent.clone(),
                created_at: Self::parse_time(&task.created_at, "created_at")?,
                updated_at: task
                    .updated_at
                    .as_deref()
                    .map(|raw| Self::parse_time(raw, "updated_at"))
                    .transpose()?
                    .unwrap_or_else(Datetime::now),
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
        let routes = routes
            .into_iter()
            .map(|route| {
                let condition = serde_json::to_string(&route.condition)
                    .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
                Ok((
                    route.source.to_string(),
                    route.target.to_string(),
                    condition,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        self.core
            .apply_goal_task_plan(
                &self.owner_id,
                &goal_id.to_string(),
                &plan_json,
                &records,
                &dependencies,
                &routes,
            )
            .await
            .map_err(Self::error)
    }

    async fn claim_next_task(
        &self,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> Result<Option<TaskClaim>> {
        let Some((task, lease)) = self
            .core
            .claim_next_unassigned_task(&self.owner_id, worker_id, max_concurrency, lease_seconds)
            .await
            .map_err(Self::error)?
        else {
            return Ok(None);
        };
        Ok(Some(TaskClaim {
            task: Self::row(task),
            lease_expires_at: lease.to_string(),
        }))
    }

    async fn renew_task_lease(
        &self,
        task_id: TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> Result<Option<String>> {
        self.core
            .renew_task_lease_for_owner(
                &task_id.to_string(),
                &self.owner_id,
                worker_id,
                lease_seconds,
            )
            .await
            .map_err(Self::error)
            .map(|lease| lease.map(|time| time.to_string()))
    }

    async fn recover_expired_task_leases(&self) -> Result<usize> {
        self.core
            .recover_expired_task_leases_for_owner(&self.owner_id)
            .await
            .map_err(Self::error)
    }

    async fn fail_task_claim(&self, task_id: TaskId, worker_id: &str, error: &str) -> Result<()> {
        self.core
            .fail_task_claim_for_owner(&task_id.to_string(), &self.owner_id, worker_id, error)
            .await
            .map_err(Self::error)
            .map(|_| ())
    }

    async fn park_task_claim_for_verification(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        report: &serde_json::Value,
    ) -> Result<()> {
        self.core
            .park_task_claim_for_verification_for_owner(
                &task_id.to_string(),
                &self.owner_id,
                worker_id,
                result,
                report,
            )
            .await
            .map_err(Self::error)
    }

    async fn complete_task_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        evidence: &serde_json::Value,
    ) -> Result<()> {
        self.core
            .complete_task_claim_for_owner(
                &task_id.to_string(),
                &self.owner_id,
                worker_id,
                result,
                evidence,
            )
            .await
            .map_err(Self::error)
    }

    async fn resolve_task_review(
        &self,
        task_id: TaskId,
        decision: TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> Result<phoenix_core::TaskState> {
        self.core
            .resolve_task_review_for_owner(
                &task_id.to_string(),
                &self.owner_id,
                decision,
                reviewer,
                reason,
                evidence,
            )
            .await
            .map_err(Self::error)
    }

    async fn request_task_cancellation(&self, task_id: TaskId) -> Result<TaskCancellationStatus> {
        match self
            .core
            .request_task_cancellation_for_owner(&task_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::error)?
            .as_str()
        {
            "requested" => Ok(TaskCancellationStatus::Requested),
            "cancelled" => Ok(TaskCancellationStatus::Cancelled),
            "already_cancelled" => Ok(TaskCancellationStatus::AlreadyCancelled),
            status => Err(PhoenixError::Storage(format!(
                "unexpected task cancellation status: {status}"
            ))),
        }
    }

    async fn task_cancellation_requested(
        &self,
        task_id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<bool> {
        self.core
            .task_cancellation_requested_for_owner(
                &task_id.to_string(),
                &self.owner_id,
                worker_id,
                attempt,
            )
            .await
            .map_err(Self::error)
    }

    async fn finish_task_cancellation(
        &self,
        task_id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<()> {
        self.core
            .finish_task_cancellation_for_owner(
                &task_id.to_string(),
                &self.owner_id,
                worker_id,
                attempt,
            )
            .await
            .map_err(Self::error)
    }
}

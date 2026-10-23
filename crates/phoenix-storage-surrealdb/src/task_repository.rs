//! Phoenix task worker contract backed by SurrealDB's transactional task graph.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, TaskId};
use phoenix_storage::{
    GoalRow, SwarmBudgetState, TaskCancellationStatus, TaskClaim, TaskDependencyResult,
    TaskEventRow, TaskGraphRow, TaskRepository, TaskReviewDecision, TaskRoute, TaskRouteCondition,
    TaskRouteRow, TaskRow,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey};

use crate::{SurrealCoreStore, TaskRecord};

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
        if task.assigned_bot.is_some() {
            return Ok(vec![
                "assigned-bot dispatch is not yet supported by the SurrealDB task repository"
                    .into(),
            ]);
        }
        Ok(Vec::new())
    }

    async fn task_swarm_budget(&self, task_id: TaskId) -> Result<Option<SwarmBudgetState>> {
        // SurrealDB claims currently exclude assigned tasks and the schema has no task/swarm
        // assignment relation, so there is no swarm budget to meter for a claimable task.
        if self.get_task(task_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "task",
                id: task_id.to_string(),
            });
        }
        Ok(None)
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

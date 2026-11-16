use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::Result as StorageResult;
use phoenix_core::{GoalId, GoalState};
use phoenix_storage_surrealdb::{
    records::goals::GoalState as GoalLoopState, GoalContractRepository, GoalIntegrity, GoalLoop,
    GoalLoopTurn, GoalRepository, GoalRow, Judgement, OwnedResource, OwnershipRepository,
    TaskRepository, TaskRoute, TaskRow,
};

pub const GOALS_SERVICE: &str = "phoenix.goals.service";

#[async_trait]
pub trait GoalsService: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn GoalsService>;

    async fn create_goal(
        &self,
        title: &str,
        description: Option<String>,
        plan: Option<String>,
        budget: Option<String>,
    ) -> StorageResult<GoalRow>;

    async fn goal(&self, id: GoalId) -> StorageResult<Option<GoalRow>>;

    async fn goals(&self, limit: usize) -> StorageResult<Vec<GoalRow>>;

    async fn transition_goal(&self, id: GoalId, next: GoalState) -> StorageResult<GoalRow>;

    async fn goal_tasks(&self, id: GoalId) -> StorageResult<Vec<TaskRow>>;

    async fn goal_integrity(&self, id: GoalId) -> StorageResult<GoalIntegrity>;

    async fn apply_plan(
        &self,
        id: GoalId,
        plan_json: String,
        tasks: Vec<TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
        routes: Vec<TaskRoute>,
    ) -> StorageResult<()>;

    async fn create_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
    ) -> StorageResult<String>;

    async fn active_loop(&self, thread_id: &str) -> StorageResult<Option<GoalLoop>>;

    async fn loop_by_id(&self, id: &str) -> StorageResult<Option<GoalLoop>>;

    async fn loops(&self, thread_id: &str) -> StorageResult<Vec<GoalLoop>>;

    async fn record_loop_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &Judgement,
        acceptance_met: bool,
    ) -> StorageResult<GoalLoopState>;

    async fn loop_turns(&self, goal_id: &str) -> StorageResult<Vec<GoalLoopTurn>>;
}

pub struct RepositoryGoalsService {
    owner: String,
    tasks: Arc<dyn TaskRepository>,
    goals: Arc<dyn GoalRepository>,
    contracts: Option<Arc<dyn GoalContractRepository>>,
    ownership: Option<Arc<dyn OwnershipRepository>>,
}

impl RepositoryGoalsService {
    pub fn new(
        owner: impl Into<String>,
        tasks: Arc<dyn TaskRepository>,
        goals: Arc<dyn GoalRepository>,
        contracts: Option<Arc<dyn GoalContractRepository>>,
        ownership: Option<Arc<dyn OwnershipRepository>>,
    ) -> Arc<Self> {
        Self::scoped_instance(&owner.into(), tasks, goals, contracts, ownership)
    }

    fn scoped_instance(
        owner: &str,
        tasks: Arc<dyn TaskRepository>,
        goals: Arc<dyn GoalRepository>,
        contracts: Option<Arc<dyn GoalContractRepository>>,
        ownership: Option<Arc<dyn OwnershipRepository>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            owner: owner.to_owned(),
            tasks,
            goals,
            contracts,
            ownership,
        })
    }
}

#[async_trait]
impl GoalsService for RepositoryGoalsService {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn GoalsService> {
        Self::scoped_instance(
            owner_id,
            self.tasks.scoped_to(owner_id),
            self.goals.scoped_to(owner_id),
            self.contracts
                .as_ref()
                .map(|contracts| contracts.scoped_to(owner_id)),
            self.ownership.clone(),
        )
    }

    async fn create_goal(
        &self,
        title: &str,
        description: Option<String>,
        plan: Option<String>,
        budget: Option<String>,
    ) -> StorageResult<GoalRow> {
        let goal = GoalRow {
            id: GoalId::new().to_string(),
            title: title.to_owned(),
            description,
            state: GoalState::Draft.as_str().into(),
            plan,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            completed_at: None,
            budget,
            result: None,
        };
        self.tasks.insert_goal(&goal).await?;
        if let Some(ownership) = &self.ownership {
            if let Err(error) = ownership
                .set_resource_owner(OwnedResource::Goals, &goal.id, &self.owner)
                .await
            {
                tracing::warn!(%error, goal = %goal.id, "failed to record goal ownership");
            }
        }
        Ok(goal)
    }

    async fn goal(&self, id: GoalId) -> StorageResult<Option<GoalRow>> {
        self.tasks.get_goal(id).await
    }

    async fn goals(&self, limit: usize) -> StorageResult<Vec<GoalRow>> {
        self.tasks.list_goals(limit).await
    }

    async fn transition_goal(&self, id: GoalId, next: GoalState) -> StorageResult<GoalRow> {
        let Some(goal) = self.tasks.get_goal(id).await? else {
            return Err(
                phoenix_core::PhoenixError::Invalid(format!("goal {id} does not exist")).into(),
            );
        };
        let current = GoalState::parse(&goal.state).ok_or_else(|| {
            phoenix_core::PhoenixError::Invalid(format!(
                "goal {id} carries unknown state `{}`",
                goal.state
            ))
        })?;
        current.transition_to(next)?;
        if next == GoalState::Completed {
            let Some(contracts) = &self.contracts else {
                return Err(phoenix_core::PhoenixError::Invalid(
                    "completing a goal requires the goal contract repository, which this \
                     storage backend does not provide"
                        .into(),
                )
                .into());
            };
            let integrity = contracts.check_goal_integrity(id).await?;
            if !integrity.complete {
                return Err(phoenix_core::PhoenixError::Invalid(format!(
                    "goal {id} cannot be completed: {} acceptance criteria are unmet",
                    integrity.unmet.len()
                ))
                .into());
            }
        }
        self.tasks.update_goal_state(id, next).await?;
        self.tasks.get_goal(id).await?.ok_or_else(|| {
            phoenix_core::PhoenixError::Invalid(format!(
                "goal {id} disappeared while transitioning"
            ))
            .into()
        })
    }

    async fn goal_tasks(&self, id: GoalId) -> StorageResult<Vec<TaskRow>> {
        self.tasks.list_tasks_by_goal(id).await
    }

    async fn goal_integrity(&self, id: GoalId) -> StorageResult<GoalIntegrity> {
        match &self.contracts {
            Some(contracts) => contracts.check_goal_integrity(id).await,
            None => Err(phoenix_core::PhoenixError::Invalid(
                "goal integrity checks are unavailable for the configured storage backend".into(),
            )
            .into()),
        }
    }

    async fn apply_plan(
        &self,
        id: GoalId,
        plan_json: String,
        tasks: Vec<TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
        routes: Vec<TaskRoute>,
    ) -> StorageResult<()> {
        self.tasks
            .apply_goal_task_plan(id, plan_json, tasks, dependencies, routes)
            .await
    }

    async fn create_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
    ) -> StorageResult<String> {
        self.goals
            .create_goal_loop(thread_id, objective, acceptance, max_turns, None)
            .await
    }

    async fn active_loop(&self, thread_id: &str) -> StorageResult<Option<GoalLoop>> {
        self.goals.active_goal_loop(thread_id).await
    }

    async fn loop_by_id(&self, id: &str) -> StorageResult<Option<GoalLoop>> {
        self.goals.get_goal_loop(id).await
    }

    async fn loops(&self, thread_id: &str) -> StorageResult<Vec<GoalLoop>> {
        self.goals.list_goal_loops(thread_id).await
    }

    async fn record_loop_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &Judgement,
        acceptance_met: bool,
    ) -> StorageResult<GoalLoopState> {
        self.goals
            .record_goal_turn(goal_id, turn, run_id, judgement, acceptance_met)
            .await
    }

    async fn loop_turns(&self, goal_id: &str) -> StorageResult<Vec<GoalLoopTurn>> {
        self.goals.list_goal_turns(goal_id).await
    }
}

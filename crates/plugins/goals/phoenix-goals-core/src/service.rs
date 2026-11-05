//! The `goals.core` service contract and its canonical repository-backed provider.
//!
//! One typed seam over Phoenix's two durable goal domains — the work-goal `goal` table
//! (state machine [`phoenix_core::GoalState`], written through `TaskRepository`) and the
//! per-thread `goal_loop` continuation loops (written through `GoalRepository`). The
//! service is a facade: every SurrealQL statement stays in `phoenix-storage-surrealdb`,
//! and owner scoping is reached through [`GoalsService::scoped_to`] exactly like the
//! repository contracts beneath it.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::Result as StorageResult;
use phoenix_core::{GoalId, GoalState};
use phoenix_storage_surrealdb::{
    records::goals::GoalState as GoalLoopState, GoalContractRepository, GoalIntegrity, GoalLoop,
    GoalLoopTurn, GoalRepository, GoalRow, Judgement, OwnedResource, OwnershipRepository,
    TaskRepository, TaskRoute, TaskRow,
};

/// The well-known name the canonical provider registers [`GoalsService`] under.
pub const GOALS_SERVICE: &str = "phoenix.goals.service";

/// The typed `goals.core` contract.
///
/// Consumers (API routes, model tools, proactive goal checks, the future
/// `goals.round-driver`) depend on this trait, never on a concrete repository or store.
/// Exactly one provider may register it per plugin host.
#[async_trait]
pub trait GoalsService: Send + Sync {
    /// Rebind every operation to one owner, mirroring the repository contracts.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn GoalsService>;

    // --- Work-goal lifecycle (`goal` table domain; `phoenix_core::GoalState`) ---

    /// Create a draft work goal and record its owner.
    async fn create_goal(
        &self,
        title: &str,
        description: Option<String>,
        plan: Option<String>,
        budget: Option<String>,
    ) -> StorageResult<GoalRow>;

    async fn goal(&self, id: GoalId) -> StorageResult<Option<GoalRow>>;

    async fn goals(&self, limit: usize) -> StorageResult<Vec<GoalRow>>;

    /// Apply the `GoalState` transition guard; completing a goal additionally requires a
    /// clean integrity check, so a goal whose acceptance work is unfinished cannot be
    /// certified done through this seam.
    async fn transition_goal(&self, id: GoalId, next: GoalState) -> StorageResult<GoalRow>;

    async fn goal_tasks(&self, id: GoalId) -> StorageResult<Vec<TaskRow>>;

    async fn goal_integrity(&self, id: GoalId) -> StorageResult<GoalIntegrity>;

    /// Persist one validated plan onto a draft/planning goal. Validation of the graph
    /// itself is the caller's duty, as it is for the repository today.
    async fn apply_plan(
        &self,
        id: GoalId,
        plan_json: String,
        tasks: Vec<TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
        routes: Vec<TaskRoute>,
    ) -> StorageResult<()>;

    // --- Thread goal loops (`goal_loop` domain; loop `GoalState`) ---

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

/// The canonical provider: delegates every operation to the durable repositories and
/// records goal ownership on creation. There is exactly one per plugin host; per-owner
/// views are reached through [`GoalsService::scoped_to`].
pub struct RepositoryGoalsService {
    owner: String,
    tasks: Arc<dyn TaskRepository>,
    goals: Arc<dyn GoalRepository>,
    contracts: Option<Arc<dyn GoalContractRepository>>,
    ownership: Option<Arc<dyn OwnershipRepository>>,
}

impl RepositoryGoalsService {
    /// Assemble the service from the host's already-open durable repositories. The
    /// ownership repository is optional: when present, created goals are recorded with
    /// their owner in the cross-cutting ownership ledger, as the host API does today.
    /// Per-owner instances come from [`GoalsService::scoped_to`].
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
            // The ownership ledger is installation-wide; scoping happens per record.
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
                // Ownership bookkeeping must never fail a goal creation that already
                // succeeded durably; the host API treats this the same way.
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
        // The state machine guard rejects illegal transitions before any write.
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
        // `owner_id: None` — the repository this service holds is already owner-scoped.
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

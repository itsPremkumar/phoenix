//! The goal-driven autopilot.
//!
//! Once a goal is enrolled, this engine drives it end to end: a tool-using
//! recon turn grounds a brief, a tool-less planner turn decomposes the goal
//! into a cycle-checked task DAG, staffing reuses or creates bots and starts
//! a swarm, and the supervision loop watches the scheduler — repairing
//! exhausted tasks with rotated strategy, completing the goal when its own
//! integrity contract is satisfied, and failing honestly when the repair
//! budget is spent.
//!
//! The engine never executes a task itself and never widens a tool or
//! permission surface. Execution stays with the task scheduler and the agent
//! runtime; the engine only feeds and watches them. Every loop is bounded.

pub mod capability;
pub mod intake;
pub mod staff;
pub mod supervise;

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use phoenix_config::Config;
use phoenix_core::{
    GoalId, GoalState, PhoenixError, Result, SpecialistRole, TaskId, ThreadId,
};
use phoenix_storage_surrealdb::{
    BotRepository, ConversationRepository, GoalContractRepository, Store, TaskRepository,
};

use capability::CapabilityManifest;
use phoenix_agent::AgentRunner;
use phoenix_storage_surrealdb::autopilot::{AutopilotGoalRow, stage_is_terminal};
use supervise::{GoalObservation, SupervisionAction, SupervisionPolicy, TaskObservation};

/// The most recon + planning rounds one goal may consume before it fails.
const MAX_INTAKE_ATTEMPTS: i64 = 4;
/// The most staffing retries before the engine continues without staffing.
const MAX_STAFFING_ATTEMPTS: i64 = 3;

/// Everything the engine needs, built once at serve time.
pub struct GoalEngineParams {
    pub config: Config,
    pub store: Arc<Store>,
    pub tasks: Arc<dyn TaskRepository>,
    pub bots: Arc<dyn BotRepository>,
    pub conversations: Arc<dyn ConversationRepository>,
    pub contracts: Option<Arc<dyn GoalContractRepository>>,
    pub agent: AgentRunner,
    /// The tool names the registry serves; captured at build time.
    pub tool_names: Vec<String>,
    pub toolsets: Vec<String>,
}

/// One goal's staffing outcome, for events and status.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct StaffingReport {
    pub reused_bots: Vec<String>,
    pub created_bots: Vec<String>,
    pub assigned_tasks: usize,
    pub swarm_id: Option<String>,
    pub note: Option<String>,
}

/// Rollup the API status route serves.
#[derive(Debug, Clone, serde::Serialize)]
pub struct EngineStatus {
    pub running: bool,
    pub ticks: u64,
    pub last_tick_at: Option<String>,
    pub last_tick_note: Option<String>,
    pub goals: Vec<AutopilotGoalRow>,
}

pub struct GoalEngine {
    config: Config,
    store: Arc<Store>,
    tasks: Arc<dyn TaskRepository>,
    bots: Arc<dyn BotRepository>,
    conversations: Arc<dyn ConversationRepository>,
    contracts: Option<Arc<dyn GoalContractRepository>>,
    agent: AgentRunner,
    tool_names: Vec<String>,
    toolsets: Vec<String>,
    manifest: Mutex<Option<(CapabilityManifest, std::time::Instant)>>,
    /// Consecutive same-observation ticks per goal, for stall detection.
    idle_ticks: Mutex<HashMap<String, (u32, String)>>,
    status: Mutex<EngineStatus>,
}

impl GoalEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(params: GoalEngineParams) -> Self {
        let GoalEngineParams {
            config,
            store,
            tasks,
            bots,
            conversations,
            contracts,
            agent,
            tool_names,
            toolsets,
        } = params;
        Self {
            config,
            store,
            tasks,
            bots,
            conversations,
            contracts,
            agent,
            tool_names,
            toolsets,
            manifest: Mutex::new(None),
            idle_ticks: Mutex::new(HashMap::new()),
            status: Mutex::new(EngineStatus {
                running: true,
                ticks: 0,
                last_tick_at: None,
                last_tick_note: None,
                goals: Vec::new(),
            }),
        }
    }

    /// Enroll an existing goal. The goal must be draft or planning with no
    /// tasks yet — the engine owns planning from a clean slate.
    pub async fn enroll(&self, goal_id: &str, owner_id: &str, mode: &str) -> Result<AutopilotGoalRow> {
        let id = GoalId::from_str(goal_id)
            .map_err(|_| PhoenixError::Invalid("invalid goal id".to_string()))?;
        let goal = self
            .tasks
            .get_goal(id)
            .await?
            .ok_or_else(|| PhoenixError::Invalid("goal not found".to_string()))?;
        if !matches!(goal.state.as_str(), "draft" | "planning") {
            return Err(PhoenixError::Invalid(
                "only draft or planning goals can be enrolled".to_string(),
            ));
        }
        if !self.tasks.list_tasks_by_goal(id).await?.is_empty() {
            return Err(PhoenixError::Invalid(
                "the goal already has tasks; the autopilot plans from scratch".to_string(),
            ));
        }
        self.store.autopilot_enroll(goal_id, owner_id, mode).await
    }

    /// Stop driving a goal. The goal itself is untouched.
    pub async fn unenroll(&self, goal_id: &str) -> Result<()> {
        self.store.autopilot_unenroll(goal_id).await
    }

    /// The current engine status and every enrollment row.
    pub async fn status(&self) -> EngineStatus {
        let mut status = self.status.lock().await.clone();
        status.goals = self
            .store
            .autopilot_list(200)
            .await
            .unwrap_or_default();
        status
    }

    /// The capability manifest, refreshed at most every 60 seconds.
    pub async fn capabilities(&self) -> Result<CapabilityManifest> {
        let mut cached = self.manifest.lock().await;
        if let Some((manifest, collected_at)) = cached.as_ref() {
            if collected_at.elapsed() < std::time::Duration::from_secs(60) {
                return Ok(manifest.clone());
            }
        }
        let bots = self.bots.list_bots(Some("active"), None, 200).await?;
        let manifest = CapabilityManifest::collect(
            &self.config,
            self.tool_names.clone(),
            self.toolsets.clone(),
            &bots,
        );
        *cached = Some((manifest.clone(), std::time::Instant::now()));
        Ok(manifest)
    }

    /// Run one supervision tick. Errors are logged and surfaced in the
    /// status, never fatal: the loop outlives a bad tick.
    pub async fn tick(&self) {
        let mut status = self.status.lock().await;
        status.ticks += 1;
        status.last_tick_at = Some(chrono::Utc::now().to_rfc3339());
        drop(status);

        // The fleet kill switch freezes the engine exactly like it freezes
        // task claims: no stage advances until it is disengaged.
        match self.store.kill_switch_active().await {
            Ok(true) => {
                let mut status = self.status.lock().await;
                status.last_tick_note = Some("the fleet kill switch is engaged".to_string());
                return;
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, "the autopilot could not read the kill switch; skipping tick");
                return;
            }
        }

        let rows = match self.store.autopilot_active(self.config.autonomy.max_goals_in_flight).await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error, "the autopilot could not list its goals");
                return;
            }
        };
        for row in rows {
            if stage_is_terminal(&row.stage) {
                continue;
            }
            if let Err(error) = self.drive_goal(&row).await {
                tracing::warn!(goal = %row.goal_id, %error, "the autopilot hit an error driving a goal");
                let _ = self
                    .store
                    .autopilot_set_stage(&row.goal_id, &row.stage, None, Some(&error.to_string()))
                    .await;
            }
        }
        let mut status = self.status.lock().await;
        status.last_tick_note = None;
    }

    /// Spawn the engine loop under a cancellation token.
    pub fn spawn(self: &Arc<Self>, cancellation: CancellationToken) -> tokio::task::JoinHandle<()> {
        let engine = Arc::clone(self);
        let tick_seconds = self.config.autonomy.tick_seconds.clamp(2, 600);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(tick_seconds));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = cancellation.cancelled() => break,
                    _ = ticker.tick() => {
                        engine.tick().await;
                    }
                }
            }
            let mut status = engine.status.lock().await;
            status.running = false;
            tracing::info!("the goal autopilot stopped");
        })
    }

    /// Advance one goal by at most one stage transition.
    async fn drive_goal(&self, row: &AutopilotGoalRow) -> Result<()> {
        match row.stage.as_str() {
            "enrolled" | "recon" => self.run_recon(row).await,
            "planning" => self.run_decomposition(row).await,
            "planned" => {
                if row.mode == "autonomous" {
                    self.staff_and_activate(row).await
                } else {
                    self.store
                        .autopilot_set_stage(
                            &row.goal_id,
                            "awaiting_activation",
                            Some("plan ready; waiting for operator activation"),
                            None,
                        )
                        .await
                }
            }
            "awaiting_activation" => {
                let goal = self.goal(row).await?;
                if goal.state == "active" {
                    self.staff_and_activate(row).await
                } else {
                    Ok(())
                }
            }
            "staffing" => self.staff_and_activate(row).await,
            "running" | "stalled" => self.supervise_goal(row).await,
            _ => Ok(()),
        }
    }

    async fn goal(&self, row: &AutopilotGoalRow) -> Result<phoenix_storage_surrealdb::GoalRow> {
        let id = GoalId::from_str(&row.goal_id)
            .map_err(|_| PhoenixError::Invalid("invalid goal id".to_string()))?;
        self.tasks.get_goal(id).await?.ok_or_else(|| {
            PhoenixError::Invalid(format!("goal `{}` no longer exists", row.goal_id))
        })
    }

    /// Run one agent turn on a fresh thread and return its text.
    async fn run_turn(
        &self,
        title: &str,
        prompt: &str,
        with_tools: bool,
    ) -> Result<String> {
        let thread_id = ThreadId::new();
        self.conversations
            .create_thread(thread_id, Some(title), None)
            .await?;
        let answer = if with_tools {
            self.agent.execute_turn(thread_id, prompt).await?
        } else {
            let planner = self.agent.without_tools()?;
            planner.execute_turn(thread_id, prompt).await?
        };
        Ok(intake::extract_text(&answer.parts))
    }

    /// Recon stage: ground the goal into a brief.
    async fn run_recon(&self, row: &AutopilotGoalRow) -> Result<()> {
        let goal = self.goal(row).await?;
        let manifest = self.capabilities().await?;
        let prompt = intake::recon_prompt(
            &goal.title,
            goal.description.as_deref(),
            &manifest,
            self.config.autonomy.allow_web_research,
        );
        self.store
            .autopilot_set_stage(&row.goal_id, "recon", Some("recon turn started"), None)
            .await?;
        match self
            .run_turn("Autopilot recon", &prompt, true)
            .await
            .and_then(|text| {
                intake::parse_brief(&text).map_err(|defect| {
                    PhoenixError::Internal(format!("the recon brief was rejected: {defect}"))
                })
            }) {
            Ok(brief) => {
                let brief_json = serde_json::to_string(&brief)
                    .unwrap_or_else(|_| "{}".to_string());
                self.store
                    .autopilot_set_brief(&row.goal_id, Some(&brief_json))
                    .await?;
                self.store
                    .autopilot_bump(&row.goal_id, true, false)
                    .await?;
                self.store
                    .autopilot_set_stage(
                        &row.goal_id,
                        "planning",
                        Some("recon brief grounded; decomposing the goal"),
                        None,
                    )
                    .await
            }
            Err(error) => {
                self.note_intake_failure(row, "recon", &error.to_string())
                    .await
            }
        }
    }

    /// Decomposition stage: plan, prove acyclicity, persist.
    async fn run_decomposition(&self, row: &AutopilotGoalRow) -> Result<()> {
        let goal = self.goal(row).await?;
        let manifest = self.capabilities().await?;
        let brief = row
            .recon_notes
            .as_deref()
            .and_then(|json| serde_json::from_str::<intake::GoalBrief>(json).ok())
            .unwrap_or_default();
        let prompt = intake::plan_prompt(&goal.title, goal.description.as_deref(), &brief, &manifest);
        match self
            .run_turn("Autopilot planning", &prompt, false)
            .await
            .and_then(|text| {
                let plan = intake::parse_plan(&text).map_err(|defect| {
                    PhoenixError::Internal(format!("the plan was rejected: {defect}"))
                })?;
                intake::validate_plan(&plan).map_err(|defect| {
                    PhoenixError::Internal(format!("the plan was rejected: {defect}"))
                })?;
                Ok(plan)
            }) {
            Ok(plan) => {
                let goal_id = GoalId::from_str(&row.goal_id)
                    .map_err(|_| PhoenixError::Invalid("invalid goal id".to_string()))?;
                self.persist_plan(goal_id, &plan).await?;
                self.store
                    .autopilot_bump(&row.goal_id, true, false)
                    .await?;
                self.store
                    .autopilot_set_stage(
                        &row.goal_id,
                        "planned",
                        Some(&format!(
                            "plan persisted: {} tasks — {}",
                            plan.tasks.len(),
                            plan.summary
                        )),
                        None,
                    )
                    .await
            }
            Err(error) => {
                self.note_intake_failure(row, "planning", &error.to_string())
                    .await
            }
        }
    }

    /// Persist a validated plan as task rows and dependency edges.
    async fn persist_plan(
        &self,
        goal_id: GoalId,
        plan: &intake::PlannerOutput,
    ) -> Result<()> {
        let now = chrono::Utc::now().to_rfc3339();
        let mut key_to_id: HashMap<&str, TaskId> = HashMap::new();
        for task in &plan.tasks {
            key_to_id.insert(task.key.as_str(), TaskId::new());
        }
        let mut rows = Vec::with_capacity(plan.tasks.len());
        for task in &plan.tasks {
            let id = key_to_id[task.key.as_str()];
            rows.push(phoenix_storage_surrealdb::TaskRow {
                id: id.to_string(),
                goal_id: goal_id.to_string(),
                parent_id: task
                    .parent
                    .as_deref()
                    .and_then(|parent| key_to_id.get(parent).map(|parent_id| parent_id.to_string())),
                title: task.title.clone(),
                description: (!task.description.is_empty()).then(|| task.description.clone()),
                role: Some(task.role.clone()),
                state: "pending".to_string(),
                priority: task.priority,
                acceptance: (!task.acceptance.is_empty()).then(|| task.acceptance.clone()),
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 2,
                model: None,
                created_at: now.clone(),
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
            });
        }
        let dependencies = plan
            .tasks
            .iter()
            .map(|task| {
                let deps = task
                    .depends_on
                    .iter()
                    .filter_map(|dep| key_to_id.get(dep.as_str()).copied())
                    .collect::<Vec<_>>();
                (key_to_id[task.key.as_str()], deps)
            })
            .collect::<Vec<_>>();
        let plan_json = intake::plan_json(plan)?;
        self.tasks
            .apply_goal_task_plan(goal_id, plan_json, rows, dependencies, Vec::new())
            .await
    }

    /// An intake stage failure: count it, retry or fail the goal.
    async fn note_intake_failure(
        &self,
        row: &AutopilotGoalRow,
        stage: &str,
        error: &str,
    ) -> Result<()> {
        let (attempts, _) = self
            .store
            .autopilot_bump(&row.goal_id, true, false)
            .await?;
        if attempts >= MAX_INTAKE_ATTEMPTS {
            self.store
                .autopilot_set_stage(
                    &row.goal_id,
                    "failed",
                    None,
                    Some(&format!("{stage} failed {attempts} times: {error}")),
                )
                .await
        } else {
            self.store
                .autopilot_set_stage(
                    &row.goal_id,
                    "enrolled",
                    Some(&format!("{stage} will retry")),
                    Some(error),
                )
                .await
        }
    }

    /// Staffing: reuse or create bots for the plan's roles, start a swarm,
    /// and (in autonomous mode) activate the goal.
    async fn staff_and_activate(&self, row: &AutopilotGoalRow) -> Result<()> {
        let goal_id = GoalId::from_str(&row.goal_id)
            .map_err(|_| PhoenixError::Invalid("invalid goal id".to_string()))?;
        let goal = self.goal(row).await?;
        let plan_summary = goal
            .plan
            .as_deref()
            .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
            .and_then(|plan| plan.get("summary").and_then(|item| item.as_str()).map(str::to_string));
        if self.config.autonomy.auto_staff {
            self.store
                .autopilot_set_stage(&row.goal_id, "staffing", Some("staffing the plan"), None)
                .await?;
            let report = self.staff_goal(row, &goal, plan_summary.as_deref()).await;
            tracing::info!(goal = %row.goal_id, report = ?report, "autopilot staffing");
        }
        // In supervised mode the operator activates; only autonomous mode
        // crosses the activation line itself.
        if row.mode == "autonomous" && goal.state != "active" {
            self.tasks
                .update_goal_state(goal_id, GoalState::Active)
                .await?;
        }
        self.store
            .autopilot_set_stage(
                &row.goal_id,
                "running",
                Some(if row.mode == "autonomous" {
                    "goal activated; supervising execution"
                } else {
                    "goal is active; supervising execution"
                }),
                None,
            )
            .await
    }

    /// Build the staffing report for one goal.
    async fn staff_goal(
        &self,
        row: &AutopilotGoalRow,
        goal: &phoenix_storage_surrealdb::GoalRow,
        plan_summary: Option<&str>,
    ) -> StaffingReport {
        match self.try_staff_goal(row, goal, plan_summary).await {
            Ok(report) => report,
            Err(error) => StaffingReport {
                note: Some(error.to_string()),
                ..Default::default()
            },
        }
    }

    async fn try_staff_goal(
        &self,
        row: &AutopilotGoalRow,
        goal: &phoenix_storage_surrealdb::GoalRow,
        plan_summary: Option<&str>,
    ) -> Result<StaffingReport> {
        let goal_id = GoalId::from_str(&row.goal_id)
            .map_err(|_| PhoenixError::Invalid("invalid goal id".to_string()))?;
        let graph = self.tasks.list_goal_task_graph_rows(goal_id).await?;
        let mut required: HashMap<String, usize> = HashMap::new();
        for task in &graph {
            let role = task
                .role
                .clone()
                .unwrap_or_else(|| "general".to_string());
            *required.entry(role).or_default() += 1;
        }
        let active_bots = self.bots.list_bots(Some("active"), None, 200).await?;
        let deficits = staff::staffing_deficits(
            &required,
            &active_bots
                .iter()
                .map(|bot| (bot.id.as_str(), bot.role.as_str()))
                .collect::<Vec<_>>(),
            self.config.autonomy.max_bots_per_goal,
        );
        let mut created = Vec::new();
        for (role, count) in deficits {
            for index in 0..count {
                let bot = self
                    .bots
                    .create_bot(
                        &staff::autopilot_bot_name(&role, &row.goal_id, index),
                        None,
                        &role,
                        Some(SpecialistRole::parse(&role)
                            .map(SpecialistRole::instruction)
                            .unwrap_or_default()),
                        None,
                        Some("engineering"),
                        &[],
                        &[],
                        &[],
                        None,
                        2,
                        Some(&serde_json::json!({
                            "source": "autopilot",
                            "goal_id": row.goal_id,
                        })),
                        "autopilot",
                    )
                    .await?;
                created.push(bot.id.clone());
            }
        }
        // The swarm members are the active bots that cover the plan's roles.
        let mut members: Vec<(String, Option<String>)> = active_bots
            .iter()
            .filter(|bot| required.contains_key(&bot.role))
            .map(|bot| (bot.id.clone(), None))
            .collect();
        for bot in &created {
            members.push((bot.clone(), None));
        }
        members.dedup_by(|a, b| a.0 == b.0);
        if members.is_empty() {
            return Ok(StaffingReport {
                created_bots: created,
                note: Some("no member bots could be staffed; tasks stay claimable by the worker".into()),
                ..Default::default()
            });
        }
        let max_concurrency = self
            .config
            .orchestrator
            .max_concurrency
            .clamp(1, members.len().max(1))
            .min(16) as u32;
        let plan_summary: String = plan_summary
            .unwrap_or_default()
            .chars()
            .take(4096)
            .collect();
        let swarm = self
            .store
            .create_swarm(
                goal_id,
                Some(&staff::autopilot_swarm_name(&goal.title)),
                max_concurrency,
                None,
                (!plan_summary.is_empty()).then(|| plan_summary.as_str()),
                &members,
                "autopilot",
            )
            .await?;
        let (_, assigned) = self.store.start_swarm(&swarm.id, "autopilot").await?;
        Ok(StaffingReport {
            reused_bots: members
                .iter()
                .filter(|(id, _)| !created.contains(id))
                .map(|(id, _)| id.clone())
                .collect(),
            created_bots: created,
            assigned_tasks: assigned,
            swarm_id: Some(swarm.id),
            note: None,
        })
    }

    /// The supervision stage: watch the graph and act on the decision.
    async fn supervise_goal(&self, row: &AutopilotGoalRow) -> Result<()> {
        let goal_id = GoalId::from_str(&row.goal_id)
            .map_err(|_| PhoenixError::Invalid("invalid goal id".to_string()))?;
        let graph = self.tasks.list_goal_task_graph_rows(goal_id).await?;
        let edges = self.tasks.list_goal_task_dependency_edges(goal_id).await?;
        let tasks: Vec<TaskObservation> = graph
            .iter()
            .map(|task| TaskObservation {
                id: task.id.clone(),
                title: task.title.clone(),
                state: phoenix_core::TaskState::parse(&task.state)
                    .unwrap_or(phoenix_core::TaskState::Blocked),
                attempts: task.attempts,
                max_attempts: 2,
                error: None,
            })
            .collect();
        let (_, replans) = self
            .store
            .autopilot_bump(&row.goal_id, false, false)
            .await?;
        let policy = SupervisionPolicy {
            allow_replan: self.config.autonomy.allow_replan,
            replans_left: self
                .config
                .autonomy
                .max_replans_per_goal
                .saturating_sub(replans.max(0) as u32),
            max_repair_tasks: self.config.autonomy.max_repair_tasks_per_replan,
        };
        let observation = GoalObservation {
            dependencies: edges,
            tasks,
        };
        match supervise::decide_actions(&observation, &policy) {
            SupervisionAction::Wait => {
                self.track_idle(row, &observation).await?;
                Ok(())
            }
            SupervisionAction::Complete => self.complete_goal(row, goal_id).await,
            SupervisionAction::Repair {
                failed_task_ids,
                reason,
            } => self.repair(row, goal_id, &failed_task_ids, &reason).await,
            SupervisionAction::Fail { reason } => {
                let goal = self.goal(row).await?;
                if goal.state == "active" {
                    self.tasks
                        .update_goal_state(goal_id, GoalState::Failed)
                        .await?;
                }
                self.store
                    .autopilot_set_stage(&row.goal_id, "failed", None, Some(&reason))
                    .await
            }
        }
    }

    /// Mark a goal complete, gated by its own integrity contract.
    async fn complete_goal(&self, row: &AutopilotGoalRow, goal_id: GoalId) -> Result<()> {
        if let Some(contracts) = &self.contracts {
            let integrity = contracts.check_goal_integrity(goal_id).await?;
            if !integrity.complete {
                let reason = format!(
                    "the goal's integrity contract is unmet: {} criteria without a task result, {} tasks without any result",
                    integrity.unmet.len(),
                    integrity.tasks_without_result.len()
                );
                self.store
                    .autopilot_set_stage(&row.goal_id, "failed", None, Some(&reason))
                    .await?;
                return Ok(());
            }
        }
        self.tasks
            .update_goal_state(goal_id, GoalState::Completed)
            .await?;
        self.store
            .autopilot_set_stage(
                &row.goal_id,
                "done",
                Some("every task settled and the goal is verified complete"),
                None,
            )
            .await
    }

    /// One repair round: insert rotated-strategy repair tasks and re-route
    /// dependents around the dead tasks.
    async fn repair(
        &self,
        row: &AutopilotGoalRow,
        goal_id: GoalId,
        failed_task_ids: &[String],
        reason: &str,
    ) -> Result<()> {
        let (_, replans) = self
            .store
            .autopilot_bump(&row.goal_id, false, true)
            .await?;
        let edges = self.tasks.list_goal_task_dependency_edges(goal_id).await?;
        let mut rerouted = 0usize;
        for failed_id in failed_task_ids {
            let failed = match TaskId::from_str(failed_id) {
                Ok(id) => self.tasks.get_task(id).await?,
                Err(_) => None,
            };
            let Some(failed) = failed else { continue };
            // Strategy rotation: the repair tries the next discipline in line,
            // and runs as a fresh pending task the scheduler can claim.
            let repair_role = staff::rotate_role(
                failed
                    .role
                    .as_deref()
                    .unwrap_or("general"),
            );
            let repair_id = TaskId::new();
            let now = chrono::Utc::now().to_rfc3339();
            let repair = phoenix_storage_surrealdb::TaskRow {
                id: repair_id.to_string(),
                goal_id: goal_id.to_string(),
                parent_id: None,
                title: format!("Repair: {}", failed.title),
                description: Some(format!(
                    "Autopilot repair round {}. A previous attempt of this work \
                     failed and must be redone with a different approach.\n\
                     Failed task: {} ({})\nFailure: {}\nPrior result: {}\n\
                     Diagnose the failure, redo the work, and produce the same \
                     observable outcome.",
                    replans.max(1),
                    failed.id,
                    failed.role.as_deref().unwrap_or("general"),
                    failed.error.as_deref().unwrap_or("(no error recorded)"),
                    failed.result.as_deref().unwrap_or("(no result recorded)"),
                )),
                role: Some(repair_role.to_string()),
                state: "pending".to_string(),
                priority: failed.priority.max(50),
                acceptance: failed.acceptance.clone(),
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 2,
                model: None,
                created_at: now,
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
            };
            self.tasks.insert_task(&repair).await?;
            // Everything that waited on the dead task now waits on the repair.
            for (dependent, depends_on) in &edges {
                if depends_on != failed_id {
                    continue;
                }
                let Ok(dependent_id) = TaskId::from_str(dependent) else {
                    continue;
                };
                let mut deps = self.tasks.list_task_dependencies(dependent_id).await?;
                if deps.iter().any(|dep| dep.to_string() == *failed_id) {
                    deps.retain(|dep| dep.to_string() != *failed_id);
                    deps.push(repair_id);
                    self.tasks
                        .replace_task_dependencies(dependent_id, deps)
                        .await?;
                    rerouted += 1;
                }
            }
        }
        self.idle_ticks.lock().await.remove(&row.goal_id);
        self.store
            .autopilot_set_stage(
                &row.goal_id,
                "running",
                Some(&format!(
                    "repair round {replans}: {} repair task(s) inserted, {rerouted} dependent(s) rerouted — {reason}",
                    failed_task_ids.len()
                )),
                None,
            )
            .await
    }

    /// Stall detection: an unchanged task-graph observation for too long gets
    /// flagged; the first change clears the flag.
    async fn track_idle(
        &self,
        row: &AutopilotGoalRow,
        observation: &GoalObservation,
    ) -> Result<()> {
        let signature = observation
            .tasks
            .iter()
            .map(|task| format!("{}={:?}", task.id, task.state))
            .collect::<Vec<_>>()
            .join(",");
        let threshold = self.config.autonomy.stalled_ticks_before_flag.max(2);
        let (idle_count, changed) = {
            let mut idle = self.idle_ticks.lock().await;
            let state = idle.entry(row.goal_id.clone()).or_insert((0u32, signature.clone()));
            if state.1 != signature {
                *state = (0, signature.clone());
                (0, true)
            } else {
                state.0 += 1;
                (state.0, false)
            }
        };
        if changed {
            // Progress resumed: clear a stall flag if one is showing.
            if row.stage == "stalled" {
                return self
                    .store
                    .autopilot_set_stage(
                        &row.goal_id,
                        "running",
                        Some("task progress resumed"),
                        None,
                    )
                    .await;
            }
            return Ok(());
        }
        if observation.tasks.iter().all(TaskObservation::is_terminal) {
            return Ok(());
        }
        if idle_count == threshold && row.stage != "stalled" {
            self.store
                .autopilot_set_stage(
                    &row.goal_id,
                    "stalled",
                    Some(&format!(
                        "no task progress for {threshold} ticks; if no worker is \
                         running, enable [orchestrator] enable_subagents"
                    )),
                    None,
                )
                .await
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staffing_deficits_respect_existing_bots_and_caps() {
        // Two coder tasks, one active coder bot: deficit one.
        let required = [("coder".to_string(), 2usize)].into_iter().collect();
        let active = vec![("bot-1", "coder"), ("bot-2", "reviewer")];
        let deficits = staff::staffing_deficits(&required, &active, 8);
        assert_eq!(deficits, vec![("coder".to_string(), 1)]);

        // No active bots at all: deficit equals demand.
        let deficits = staff::staffing_deficits(&required, &[], 8);
        assert_eq!(deficits, vec![("coder".to_string(), 2)]);

        // Surplus bots: nothing to create.
        let active = vec![("bot-1", "coder"), ("bot-2", "coder"), ("bot-3", "coder")];
        let deficits = staff::staffing_deficits(&required, &active, 8);
        assert!(deficits.is_empty());

        // The per-goal creation cap bounds the deficit.
        let deficits = staff::staffing_deficits(&required, &[], 1);
        assert_eq!(deficits, vec![("coder".to_string(), 1)]);
    }

    #[test]
    fn role_rotation_changes_discipline() {
        assert_eq!(staff::rotate_role("coder"), "architect");
        assert_eq!(staff::rotate_role("architect"), "coder");
        assert_eq!(staff::rotate_role("researcher"), "planner");
        assert_eq!(staff::rotate_role("wizard"), "general");
    }

    #[tokio::test]
    async fn status_roundtrip_defaults() {
        // The pure-status path without a store: engine internals only.
        let status = EngineStatus {
            running: true,
            ticks: 0,
            last_tick_at: None,
            last_tick_note: None,
            goals: Vec::new(),
        };
        assert!(status.goals.is_empty());
    }
}

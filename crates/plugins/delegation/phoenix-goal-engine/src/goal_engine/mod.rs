pub mod capability;
pub mod intake;
pub mod staff;
pub mod supervise;

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::Arc;

use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use phoenix_config::Config;
use phoenix_core::{GoalId, GoalState, PhoenixError, Result, SpecialistRole, TaskId, ThreadId};
use phoenix_storage_surrealdb::{
    BotRepository, ConversationRepository, GoalContractRepository, Store, TaskRepository,
};

use capability::CapabilityManifest;
use phoenix_agent::{AgentRunner, AgentTurnRequest, RunnerProfile};
use phoenix_storage_surrealdb::autopilot::{stage_is_terminal, AutopilotGoalRow};
use supervise::{GoalObservation, SupervisionAction, SupervisionPolicy, TaskObservation};

const MAX_INTAKE_ATTEMPTS: i64 = 4;

/// The store's KV table is owner-scoped (`Store::kv_get`/`kv_set` delegate to
/// the scoped identity repository), so it is a safe place to persist which
/// failed task ids have already had a repair round.
const REPAIR_DEDUPE_KEY_PREFIX: &str = "autopilot.repaired.v1:";

fn repair_dedupe_key(goal_id: &str) -> String {
    format!("{REPAIR_DEDUPE_KEY_PREFIX}{goal_id}")
}

fn goal_brief_from_notes(notes: Option<&str>) -> Result<intake::GoalBrief> {
    notes.map_or_else(
        || Ok(intake::GoalBrief::default()),
        |raw| {
            serde_json::from_str(raw).map_err(|error| {
                PhoenixError::Storage(format!("stored autopilot recon brief is invalid: {error}"))
            })
        },
    )
}

async fn create_thread_for_owner(
    conversations: &dyn ConversationRepository,
    owner_id: &str,
    thread_id: ThreadId,
    title: &str,
) -> Result<()> {
    conversations
        .scoped_to(owner_id)
        .create_thread(thread_id, Some(title), None)
        .await
}

/// Read the durable dedupe set. A corrupt record fails closed rather than
/// pretending nothing was ever repaired.
async fn load_repaired_ids(store: &Store, goal_id: &str) -> Result<HashSet<String>> {
    let Some(raw) = store.kv_get(&repair_dedupe_key(goal_id)).await? else {
        return Ok(HashSet::new());
    };
    let ids: Vec<String> = serde_json::from_str(&raw)
        .map_err(|error| PhoenixError::Storage(format!("repair dedupe: {error}")))?;
    Ok(ids.into_iter().collect())
}

async fn persist_repaired_ids(store: &Store, goal_id: &str, ids: &HashSet<String>) -> Result<()> {
    let mut ordered: Vec<&String> = ids.iter().collect();
    ordered.sort();
    let raw = serde_json::to_string(&ordered)
        .map_err(|error| PhoenixError::Internal(format!("repair dedupe: {error}")))?;
    store.kv_set(&repair_dedupe_key(goal_id), &raw).await
}

pub struct GoalEngineParams {
    pub config: Config,
    pub store: Arc<Store>,
    pub tasks: Arc<dyn TaskRepository>,
    pub bots: Arc<dyn BotRepository>,
    pub conversations: Arc<dyn ConversationRepository>,
    pub contracts: Option<Arc<dyn GoalContractRepository>>,
    pub agent: AgentRunner,
    pub tool_names: Vec<String>,
    pub toolsets: Vec<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct StaffingReport {
    pub reused_bots: Vec<String>,
    pub created_bots: Vec<String>,
    pub assigned_tasks: usize,
    pub swarm_id: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct EngineStatus {
    pub running: bool,
    pub ticks: u64,
    pub last_tick_at: Option<String>,
    pub last_tick_note: Option<String>,
    /// True while the fleet kill switch suppresses autopilot ticks. Surfaced
    /// in health so suppression is observable instead of only a tick note.
    pub autopilot_suppressed: bool,
    /// True when the supervised tick loop has not advanced within its staleness
    /// window (a crashed loop must not look healthy).
    pub stale: bool,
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
    idle_ticks: Mutex<HashMap<String, (u32, String)>>,
    /// Failed task ids for which a repair round has already been issued, so a
    /// still-failed item is not recreated on every subsequent tick.
    repaired: Mutex<HashMap<String, std::collections::HashSet<String>>>,
    status: Mutex<EngineStatus>,
}

impl GoalEngine {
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
            repaired: Mutex::new(HashMap::new()),
            status: Mutex::new(EngineStatus {
                running: true,
                ticks: 0,
                last_tick_at: None,
                last_tick_note: None,
                autopilot_suppressed: false,
                stale: true,
                goals: Vec::new(),
            }),
        }
    }

    pub async fn enroll(
        &self,
        goal_id: &str,
        owner_id: &str,
        mode: &str,
    ) -> Result<AutopilotGoalRow> {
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

    pub async fn unenroll(&self, goal_id: &str) -> Result<()> {
        self.store.autopilot_unenroll(goal_id).await
    }

    fn staleness_window(&self) -> std::time::Duration {
        std::time::Duration::from_secs(
            self.config
                .autonomy
                .tick_seconds
                .clamp(2, 600)
                .saturating_mul(3)
                .max(30),
        )
    }

    pub async fn status(&self) -> EngineStatus {
        let mut status = self.status.lock().await.clone();
        let last =
            status.last_tick_at.as_deref().and_then(
                |at| match chrono::DateTime::parse_from_rfc3339(at) {
                    Ok(parsed) => Some(parsed.with_timezone(&chrono::Utc)),
                    Err(error) => {
                        tracing::warn!(%error, "the autopilot heartbeat timestamp is invalid");
                        None
                    }
                },
            );
        status.stale = status.running
            && match last {
                Some(at) => {
                    chrono::Utc::now().signed_duration_since(at)
                        > chrono::Duration::from_std(self.staleness_window()).unwrap_or_else(|_| {
                            chrono::Duration::seconds(self.staleness_window().as_secs() as i64)
                        })
                }
                None => true,
            };
        match self.store.autopilot_list(200).await {
            Ok(goals) => status.goals = goals,
            Err(error) => {
                // Keep the last known goals and disclose the failure instead of
                // reporting an empty fleet as if the store had answered.
                status.last_tick_note = Some(format!("goal list unavailable: {error}"));
                tracing::warn!(%error, "the autopilot goal list could not be read");
            }
        }
        status
    }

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

    pub async fn tick(&self) {
        let mut status = self.status.lock().await;
        status.ticks += 1;
        status.last_tick_at = Some(chrono::Utc::now().to_rfc3339());
        drop(status);

        match self.store.kill_switch_active().await {
            Ok(true) => {
                let mut status = self.status.lock().await;
                status.autopilot_suppressed = true;
                status.last_tick_note = Some("the fleet kill switch is engaged".to_string());
                return;
            }
            Ok(false) => {
                let mut status = self.status.lock().await;
                status.autopilot_suppressed = false;
            }
            Err(error) => {
                tracing::warn!(%error, "the autopilot could not read the kill switch; skipping tick");
                return;
            }
        }

        let rows = match self
            .store
            .autopilot_active(self.config.autonomy.max_goals_in_flight)
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error, "the autopilot could not list its goals");
                return;
            }
        };
        // Bound the bookkeeping maps: entries for goals that reached a terminal
        // stage must not accumulate across months of unattended operation.
        let active_ids: std::collections::HashSet<String> = rows
            .iter()
            .filter(|row| !stage_is_terminal(&row.stage))
            .map(|row| row.goal_id.clone())
            .collect();
        self.idle_ticks
            .lock()
            .await
            .retain(|goal_id, _| active_ids.contains(goal_id));
        self.repaired
            .lock()
            .await
            .retain(|goal_id, _| active_ids.contains(goal_id));
        for row in rows {
            if stage_is_terminal(&row.stage) {
                continue;
            }
            if let Err(error) = self.drive_goal(&row).await {
                tracing::warn!(goal = %row.goal_id, %error, "the autopilot hit an error driving a goal");
                if let Err(record_error) = self
                    .store
                    .autopilot_set_stage(&row.goal_id, &row.stage, None, Some(&error.to_string()))
                    .await
                {
                    tracing::error!(
                        goal = %row.goal_id,
                        %error,
                        %record_error,
                        "the autopilot could not persist the goal failure"
                    );
                }
            }
        }
        let mut status = self.status.lock().await;
        status.last_tick_note = None;
    }

    /// Supervised autopilot loop. The ticker runs in a child task so a panic in
    /// one tick cannot permanently kill autopilot; the supervisor restarts it
    /// with bounded backoff and reports staleness through `EngineStatus`.
    pub fn spawn(self: &Arc<Self>, cancellation: CancellationToken) -> tokio::task::JoinHandle<()> {
        let engine = Arc::clone(self);
        let tick_seconds = self.config.autonomy.tick_seconds.clamp(2, 600);
        tokio::spawn(async move {
            let mut restarts = 0u32;
            loop {
                let tick_engine = Arc::clone(&engine);
                let worker_cancel = cancellation.child_token();
                let mut worker = tokio::spawn(async move {
                    let mut ticker =
                        tokio::time::interval(std::time::Duration::from_secs(tick_seconds));
                    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    loop {
                        tokio::select! {
                            _ = worker_cancel.cancelled() => break,
                            _ = ticker.tick() => {
                                tick_engine.tick().await;
                            }
                        }
                    }
                });
                tokio::select! {
                    _ = cancellation.cancelled() => {
                        worker.abort();
                        break;
                    }
                    result = &mut worker => {
                        match result {
                            Ok(()) => break,
                            Err(error) => {
                                restarts = restarts.saturating_add(1);
                                let backoff = std::time::Duration::from_millis(
                                    250_u64.saturating_mul(1_u64 << restarts.min(5)),
                                );
                                tracing::error!(
                                    %error,
                                    restarts,
                                    backoff_ms = backoff.as_millis(),
                                    "the goal autopilot tick task panicked; restarting"
                                );
                                let mut status = engine.status.lock().await;
                                status.last_tick_note = Some(format!(
                                    "autopilot tick task restarted after a panic ({restarts})"
                                ));
                                drop(status);
                                tokio::select! {
                                    _ = cancellation.cancelled() => break,
                                    _ = tokio::time::sleep(backoff) => {}
                                }
                            }
                        }
                    }
                }
            }
            let mut status = engine.status.lock().await;
            status.running = false;
            status.stale = true;
            tracing::info!("the goal autopilot stopped");
        })
    }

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

    async fn run_turn(
        &self,
        title: &str,
        prompt: &str,
        with_tools: bool,
        owner_id: &str,
    ) -> Result<String> {
        let thread_id = ThreadId::new();
        create_thread_for_owner(self.conversations.as_ref(), owner_id, thread_id, title).await?;
        // Autopilot turns are background work owned by the goal's owner: the
        // envelope sets `Origin::Automation` and the owner's memory scope
        // instead of running as the operator under `Origin::LoopRun`.
        let request = AgentTurnRequest {
            thread_id,
            content: prompt.to_string(),
            owner_id: Some(owner_id.to_string()),
            profile: RunnerProfile::BackgroundWorker,
            ..AgentTurnRequest::default()
        };
        let agent = self.agent.apply_turn_envelope(&request).await?;
        let answer = if with_tools {
            agent.execute_turn(thread_id, prompt).await?
        } else {
            let planner = agent.without_tools()?;
            planner.execute_turn(thread_id, prompt).await?
        };
        Ok(intake::extract_text(&answer.parts))
    }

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
            .run_turn("Autopilot recon", &prompt, true, &row.owner_id)
            .await
            .and_then(|text| {
                intake::parse_brief(&text).map_err(|defect| {
                    PhoenixError::Internal(format!("the recon brief was rejected: {defect}"))
                })
            }) {
            Ok(brief) => {
                let brief_json = serde_json::to_string(&brief).map_err(|error| {
                    PhoenixError::Internal(format!(
                        "could not serialize autopilot recon brief: {error}"
                    ))
                })?;
                self.store
                    .autopilot_set_brief(&row.goal_id, Some(&brief_json))
                    .await?;
                self.store.autopilot_bump(&row.goal_id, true, false).await?;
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

    async fn run_decomposition(&self, row: &AutopilotGoalRow) -> Result<()> {
        let goal = self.goal(row).await?;
        let manifest = self.capabilities().await?;
        let brief = goal_brief_from_notes(row.recon_notes.as_deref())?;
        let prompt =
            intake::plan_prompt(&goal.title, goal.description.as_deref(), &brief, &manifest);
        match self
            .run_turn("Autopilot planning", &prompt, false, &row.owner_id)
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
                self.store.autopilot_bump(&row.goal_id, true, false).await?;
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

    async fn persist_plan(&self, goal_id: GoalId, plan: &intake::PlannerOutput) -> Result<()> {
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
                parent_id: task.parent.as_deref().and_then(|parent| {
                    key_to_id.get(parent).map(|parent_id| parent_id.to_string())
                }),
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
                ..Default::default()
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

    async fn note_intake_failure(
        &self,
        row: &AutopilotGoalRow,
        stage: &str,
        error: &str,
    ) -> Result<()> {
        let (attempts, _) = self.store.autopilot_bump(&row.goal_id, true, false).await?;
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

    async fn staff_and_activate(&self, row: &AutopilotGoalRow) -> Result<()> {
        let goal_id = GoalId::from_str(&row.goal_id)
            .map_err(|_| PhoenixError::Invalid("invalid goal id".to_string()))?;
        let goal = self.goal(row).await?;
        let plan_summary = match goal.plan.as_deref() {
            Some(raw) => {
                let plan: serde_json::Value = serde_json::from_str(raw).map_err(|error| {
                    PhoenixError::Storage(format!("stored goal plan is invalid JSON: {error}"))
                })?;
                plan.get("summary")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            }
            None => None,
        };
        if self.config.autonomy.auto_staff {
            self.store
                .autopilot_set_stage(&row.goal_id, "staffing", Some("staffing the plan"), None)
                .await?;
            let report = self.staff_goal(row, &goal, plan_summary.as_deref()).await;
            tracing::info!(goal = %row.goal_id, report = ?report, "autopilot staffing");
        }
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
            let role = task.role.clone().unwrap_or_else(|| "general".to_string());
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
                let specialist_role = match SpecialistRole::parse(&role) {
                    Some(role) => role,
                    None => SpecialistRole::General,
                };
                let bot = self
                    .bots
                    .create_bot(phoenix_storage_surrealdb::BotSpec {
                        name: &staff::autopilot_bot_name(&role, &row.goal_id, index),
                        display_name: None,
                        role: &role,
                        soul: Some(specialist_role.instruction()),
                        model: None,
                        department: Some("engineering"),
                        capabilities: &[],
                        toolsets: &[],
                        skills: &[],
                        budget: None,
                        max_concurrency: 2,
                        metadata: Some(&serde_json::json!({
                            "source": "autopilot",
                            "goal_id": row.goal_id,
                        })),
                        actor: "autopilot",
                    })
                    .await?;
                created.push(bot.id.clone());
            }
        }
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
                note: Some(
                    "no member bots could be staffed; tasks stay claimable by the worker".into(),
                ),
                ..Default::default()
            });
        }
        let max_concurrency = self
            .config
            .orchestrator
            .max_concurrency
            .clamp(1, members.len().max(1))
            .min(16) as u32;
        let plan_summary: String =
            plan_summary.map_or_else(String::new, |summary| summary.chars().take(4096).collect());
        let swarm = self
            .store
            .create_swarm(
                goal_id,
                Some(&staff::autopilot_swarm_name(&goal.title)),
                max_concurrency,
                None,
                (!plan_summary.is_empty()).then_some(plan_summary.as_str()),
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

    async fn supervise_goal(&self, row: &AutopilotGoalRow) -> Result<()> {
        let goal_id = GoalId::from_str(&row.goal_id)
            .map_err(|_| PhoenixError::Invalid("invalid goal id".to_string()))?;
        let graph = self.tasks.list_goal_task_graph_rows(goal_id).await?;
        let edges = self.tasks.list_goal_task_dependency_edges(goal_id).await?;
        let mut tasks: Vec<TaskObservation> = Vec::with_capacity(graph.len());
        for task in &graph {
            // The graph projection carries neither `max_attempts` nor `error`.
            // Reading them from the stored task for failures is what makes
            // `is_exhausted()` and the repair reason reflect reality; the
            // previous literals made every task look like a 2-attempt task
            // with no recorded cause.
            let (max_attempts, error) = if task.state.eq_ignore_ascii_case("failed") {
                match TaskId::from_str(&task.id) {
                    Ok(id) => match self.tasks.get_task(id).await {
                        Ok(Some(row)) => (row.max_attempts, row.error.clone()),
                        Ok(None) => (2, None),
                        Err(error) => {
                            tracing::warn!(task = %task.id, %error,
                                "the failed task's retry budget could not be read");
                            (2, None)
                        }
                    },
                    Err(_) => (2, None),
                }
            } else {
                (2, None)
            };
            tasks.push(TaskObservation {
                id: task.id.clone(),
                title: task.title.clone(),
                state: phoenix_core::TaskState::parse(&task.state)
                    .unwrap_or(phoenix_core::TaskState::Blocked),
                attempts: task.attempts,
                max_attempts,
                error,
            });
        }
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

    async fn repair(
        &self,
        row: &AutopilotGoalRow,
        goal_id: GoalId,
        failed_task_ids: &[String],
        reason: &str,
    ) -> Result<()> {
        // Never recreate a repair for a task that was already repaired in an
        // earlier round and is still failing: that would loop forever. The
        // owner-scoped KV record is authoritative — the RAM map is only a cache
        // and is empty again after a restart. A failed KV read fails closed.
        let durable = load_repaired_ids(&self.store, &row.goal_id).await?;
        let mut handled = self.repaired.lock().await;
        let entry = handled.entry(row.goal_id.clone()).or_default();
        let new_failed: Vec<String> = failed_task_ids
            .iter()
            .filter(|id| !durable.contains(*id) && entry.insert((*id).clone()))
            .cloned()
            .collect();
        if new_failed.is_empty() {
            drop(handled);
            self.store
                .autopilot_set_stage(
                    &row.goal_id,
                    "running",
                    Some(&format!(
                        "no new failed items to repair; {reason} — waiting for existing repair tasks"
                    )),
                    None,
                )
                .await?;
            return Ok(());
        }
        // Persist the intent before creating repair tasks: a crash between the
        // two writes must not let a restarted engine issue a second round. A
        // failed write aborts the repair (fail closed) and unlocks the cache so
        // a later tick can retry the durable write.
        let mut next_handled = durable;
        next_handled.extend(new_failed.iter().cloned());
        if let Err(error) = persist_repaired_ids(&self.store, &row.goal_id, &next_handled).await {
            for id in &new_failed {
                entry.remove(id);
            }
            drop(handled);
            return Err(error);
        }
        drop(handled);
        let (_, replans) = self.store.autopilot_bump(&row.goal_id, false, true).await?;
        let edges = self.tasks.list_goal_task_dependency_edges(goal_id).await?;
        let mut rerouted = 0usize;
        for failed_id in &new_failed {
            let failed = match TaskId::from_str(failed_id) {
                Ok(id) => self.tasks.get_task(id).await?,
                Err(_) => None,
            };
            let Some(failed) = failed else { continue };
            let repair_role = staff::rotate_role(failed.role.as_deref().unwrap_or("general"));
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
                ..Default::default()
            };
            self.tasks.insert_task(&repair).await?;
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
                    new_failed.len()
                )),
                None,
            )
            .await
    }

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
            let state = idle
                .entry(row.goal_id.clone())
                .or_insert((0u32, signature.clone()));
            if state.1 != signature {
                *state = (0, signature.clone());
                (0, true)
            } else {
                state.0 += 1;
                (state.0, false)
            }
        };
        if changed {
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
    fn missing_autopilot_recon_notes_use_an_empty_brief() {
        let brief = goal_brief_from_notes(None);

        assert!(brief.is_ok());
        assert!(brief.is_ok_and(|brief| brief.summary.is_empty()));
    }

    #[test]
    fn malformed_autopilot_recon_notes_are_reported() {
        assert!(goal_brief_from_notes(Some("not-json")).is_err());
    }

    #[tokio::test]
    async fn autopilot_thread_is_created_in_the_goal_owners_scope() -> Result<()> {
        let owner_id = "autopilot-thread-owner";
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(owner_id)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let conversations = repositories.conversations.clone();
        let thread_id = ThreadId::new();

        create_thread_for_owner(
            conversations.as_ref(),
            owner_id,
            thread_id,
            "autopilot test",
        )
        .await?;

        assert!(conversations
            .scoped_to(owner_id)
            .get_thread(thread_id)
            .await?
            .is_some());
        assert!(conversations
            .scoped_to(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
            .get_thread(thread_id)
            .await?
            .is_none());
        Ok(())
    }

    #[test]
    fn staffing_deficits_respect_existing_bots_and_caps() {
        let required = [("coder".to_string(), 2usize)].into_iter().collect();
        let active = vec![("bot-1", "coder"), ("bot-2", "reviewer")];
        let deficits = staff::staffing_deficits(&required, &active, 8);
        assert_eq!(deficits, vec![("coder".to_string(), 1)]);

        let deficits = staff::staffing_deficits(&required, &[], 8);
        assert_eq!(deficits, vec![("coder".to_string(), 2)]);

        let active = vec![("bot-1", "coder"), ("bot-2", "coder"), ("bot-3", "coder")];
        let deficits = staff::staffing_deficits(&required, &active, 8);
        assert!(deficits.is_empty());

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
        let status = EngineStatus {
            running: true,
            ticks: 0,
            last_tick_at: None,
            last_tick_note: None,
            autopilot_suppressed: false,
            stale: true,
            goals: Vec::new(),
        };
        assert!(status.goals.is_empty());
    }

    #[tokio::test]
    async fn repair_dedupe_survives_a_fresh_store_facade() -> Result<()> {
        let owner_id = "autopilot-dedupe-owner";
        let goal_id = "goal_dedupe_regression";
        let attempted: HashSet<String> = ["task-a".into(), "task-b".into()].into_iter().collect();
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(owner_id)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let store = repositories.store_for_owner(owner_id);
        persist_repaired_ids(&store, goal_id, &attempted).await?;

        // A new Store facade uses the same isolated external database.
        let reopened_store = repositories.store_for_owner(owner_id);
        let loaded = load_repaired_ids(&reopened_store, goal_id).await?;
        assert_eq!(loaded, attempted);
        assert!(
            loaded.contains("task-a"),
            "a still-failed task must not get a second repair round"
        );
        assert!(
            load_repaired_ids(&reopened_store, "another_goal")
                .await?
                .is_empty(),
            "dedupe is scoped per goal"
        );
        Ok(())
    }
}

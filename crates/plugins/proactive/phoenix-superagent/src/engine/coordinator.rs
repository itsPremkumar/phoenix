//! Single-Writer Superagent Coordinator and Pass Loop Engine.

use chrono::Utc;
use std::sync::Arc;
use tracing::{info, warn};

use crate::domain::{
    model::{Assignment, AssignmentReport, AssignmentStatus, Attention, Ticket, TicketDomain},
    stage::{compute_ticket_stage, ReportStatus, TicketStage},
};
use crate::engine::{
    dispatch::SlotManager,
    eval::EvalEngine,
    intake::{IntakeOutcome, TriggerIntake},
    watchdog::WatchdogSupervisor,
    worktree::WorktreeManager,
};
use crate::storage::SuperagentRepository;

#[async_trait::async_trait]
pub trait AssignmentExecutor: Send + Sync {
    async fn execute_assignment(
        &self,
        ticket: &Ticket,
        assignment: &Assignment,
    ) -> AssignmentReport;
}

#[derive(Clone)]
pub struct SuperagentCoordinator {
    repo: SuperagentRepository,
    intake: Arc<TriggerIntake>,
    eval: Arc<EvalEngine>,
    slots: Arc<SlotManager>,
    worktree: Arc<WorktreeManager>,
    watchdog: Arc<WatchdogSupervisor>,
    executor: Option<Arc<dyn AssignmentExecutor>>,
}

impl SuperagentCoordinator {
    pub fn new(
        repo: SuperagentRepository,
        worktree_base: impl Into<std::path::PathBuf>,
        repo_root: impl Into<std::path::PathBuf>,
        eval: Arc<EvalEngine>,
    ) -> Self {
        let intake = Arc::new(TriggerIntake::new(repo.clone()));
        let slots = Arc::new(SlotManager::default());
        let worktree = Arc::new(WorktreeManager::new(repo_root, worktree_base));
        let watchdog = Arc::new(WatchdogSupervisor::new());

        Self {
            repo,
            intake,
            eval,
            slots,
            worktree,
            watchdog,
            executor: None,
        }
    }

    pub fn with_executor(mut self, executor: Arc<dyn AssignmentExecutor>) -> Self {
        self.executor = Some(executor);
        self
    }

    pub fn repo(&self) -> &SuperagentRepository {
        &self.repo
    }

    pub fn slots(&self) -> &Arc<SlotManager> {
        &self.slots
    }

    pub fn watchdog(&self) -> &Arc<WatchdogSupervisor> {
        &self.watchdog
    }

    pub fn worktree(&self) -> &Arc<WorktreeManager> {
        &self.worktree
    }

    /// Primary event entry point for all sources (GitHub, Feishu, Webhooks, A2A).
    pub async fn process_event(
        &self,
        source_id: &str,
        external_thread_id: &str,
        external_event_id: &str,
        sender_id: &str,
        sender_name: &str,
        is_bot: bool,
        addresses_agent: bool,
        payload: serde_json::Value,
        thread_title: Option<String>,
    ) -> Result<Option<String>, String> {
        let outcome = self
            .intake
            .ingest(
                source_id,
                external_thread_id,
                external_event_id,
                sender_id,
                sender_name,
                is_bot,
                addresses_agent,
                payload,
                thread_title,
            )
            .await?;

        match outcome {
            IntakeOutcome::DeliveredToSubscribedTickets(tickets) => {
                info!(
                    count = tickets.len(),
                    "delivered event to subscribed tickets"
                );
                Ok(None)
            }
            IntakeOutcome::DuplicateDropped => Ok(None),
            IntakeOutcome::ReadyForEval { trigger, thread } => {
                let policy = self.repo.get_active_policy().await?.unwrap_or_default();

                match self
                    .eval
                    .evaluate_trigger(&trigger, source_id, &policy)
                    .await
                {
                    Ok(Some(mandate)) => {
                        let slug = format!(
                            "{}-{}",
                            trigger.sender_name.to_lowercase().replace(' ', "-"),
                            &trigger.id[..6]
                        );
                        let ticket_id = self
                            .accept_work(
                                &trigger.id,
                                &slug,
                                &format!("Task from {}", trigger.sender_name),
                                mandate,
                                &thread.id,
                            )
                            .await?;
                        Ok(Some(ticket_id))
                    }
                    Ok(None) => Ok(None),
                    Err(reason) => {
                        info!(code = %reason.code.as_str(), reason = %reason.description, "trigger not accepted into work");
                        Ok(None)
                    }
                }
            }
        }
    }

    /// Accepts authorized work, creates isolated worktree, subscribes to thread, and creates ticket.
    pub async fn accept_work(
        &self,
        origin_trigger_id: &str,
        short_slug: &str,
        title: &str,
        mandate: crate::domain::policy::Mandate,
        thread_id: &str,
    ) -> Result<String, String> {
        let ticket_id = uuid::Uuid::new_v4().to_string();

        // 1. Prepare isolated worktree
        let work_dir = self.worktree.prepare_worktree(short_slug)?;
        let work_dir_str = work_dir.to_string_lossy().to_string();

        // 2. Create Ticket
        let ticket = Ticket {
            id: ticket_id.clone(),
            short_slug: short_slug.to_string(),
            title: title.to_string(),
            domain_kind: TicketDomain::Coding,
            stage: TicketStage::Queued,
            mandate,
            origin_trigger_id: origin_trigger_id.to_string(),
            work_directory: work_dir_str,
            channels: vec![thread_id.to_string()],
            active_attention: None,
            latest_report: None,
            ended_at: None,
            end_reason: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };

        self.repo.create_ticket(&ticket).await?;

        // 3. Subscribe ticket to originating thread
        self.repo
            .add_subscription(&ticket_id, thread_id, false)
            .await?;

        // 4. Try slot allocation and launch assignment
        let has_slot = self.slots.try_acquire_slot(&ticket_id, false).await;
        if has_slot {
            self.launch_assignment(&ticket_id).await?;
        }

        Ok(ticket_id)
    }

    /// Launches an execution assignment for a ticket.
    pub async fn launch_assignment(&self, ticket_id: &str) -> Result<String, String> {
        let assignment_id = uuid::Uuid::new_v4().to_string();
        let assignment = Assignment {
            id: assignment_id.clone(),
            ticket_id: ticket_id.to_string(),
            worker_session_id: format!("worker-{ticket_id}"),
            worker_role: "coder".into(),
            status: AssignmentStatus::Running,
            interrupted: false,
            started_at: Utc::now(),
            completed_at: None,
            latest_report: None,
        };

        self.repo.create_assignment(&assignment).await?;
        self.repo
            .update_ticket_stage(ticket_id, TicketStage::Working)
            .await?;

        if let Some(executor) = self.executor.clone() {
            let coord = self.clone();
            let tid = ticket_id.to_string();
            let aid = assignment_id.clone();
            let assignment_clone = assignment.clone();
            tokio::spawn(async move {
                if let Ok(tickets) = coord.repo.list_open_tickets().await {
                    if let Some(ticket) = tickets.into_iter().find(|t| t.id == tid) {
                        let report = executor
                            .execute_assignment(&ticket, &assignment_clone)
                            .await;
                        if let Err(err) = coord.handle_worker_report(&tid, &aid, report).await {
                            warn!(ticket_id = %tid, assignment_id = %aid, %err, "failed to record superagent worker report");
                        }
                    }
                }
            });
        }

        info!(ticket_id = %ticket_id, assignment_id = %assignment_id, "launched worker assignment");
        Ok(assignment_id)
    }

    /// Handles a report from an active worker assignment.
    pub async fn handle_worker_report(
        &self,
        ticket_id: &str,
        assignment_id: &str,
        report: AssignmentReport,
    ) -> Result<(), String> {
        self.repo
            .update_ticket_report(ticket_id, report.clone())
            .await?;

        let stage = compute_ticket_stage(false, false, Some(report.status), true);
        self.repo.update_ticket_stage(ticket_id, stage).await?;

        // If completed or blocked, release the worker slot
        if !stage.holds_worker_slot() {
            self.slots.release_slot(ticket_id).await;
        }

        if report.status == ReportStatus::Ready {
            self.repo
                .end_assignment(assignment_id, Some(report))
                .await?;
        }

        Ok(())
    }

    /// Poses an attention question to a human, pausing the ticket.
    pub async fn ask_human_attention(
        &self,
        ticket_id: &str,
        prompt: &str,
        options: Vec<String>,
    ) -> Result<(), String> {
        let attention = Attention {
            question_id: uuid::Uuid::new_v4().to_string(),
            prompt: prompt.to_string(),
            options,
            posed_at: Utc::now(),
        };

        // Update ticket in database
        let stmt = format!(
            "UPDATE superagent_ticket:`{}` SET active_attention = {}, stage = 'awaiting_answer', updated_at = time::now();",
            ticket_id,
            serde_json::to_string(&attention).map_err(|e| e.to_string())?
        );
        self.repo
            .engine()
            .execute(&stmt)
            .await
            .map_err(|e| e.to_string())?;

        // Release slot immediately while waiting for human
        self.slots.release_slot(ticket_id).await;
        info!(ticket_id = %ticket_id, question = %prompt, "posed structured attention question to human, freed slot");

        Ok(())
    }

    /// Runs the 2-second periodic evaluation and watchdog pass cycle.
    pub async fn run_pass_cycle(&self) {
        // 1. Reap watchdog background jobs exceeding 30 minutes
        let expired = self.watchdog.reap_expired_jobs().await;
        for job in expired {
            warn!(job_id = %job.job_id, ticket_id = %job.ticket_id, "reporting timed-out job failure");
            let _ = self
                .repo
                .update_ticket_report(
                    &job.ticket_id,
                    AssignmentReport {
                        status: ReportStatus::Failed,
                        summary: format!("Command timed out after 30 minutes: {}", job.command),
                        pull_request_url: None,
                        details: Some("Terminated by watchdog hard ceiling".into()),
                        reported_at: Utc::now(),
                    },
                )
                .await;
            let _ = self
                .repo
                .update_ticket_stage(&job.ticket_id, TicketStage::Failed)
                .await;
            self.slots.release_slot(&job.ticket_id).await;
        }

        // 2. Check queued tickets and launch if slots are available
        if let Ok(tickets) = self.repo.list_open_tickets().await {
            for ticket in tickets {
                if ticket.stage == TicketStage::Queued {
                    if self.slots.try_acquire_slot(&ticket.id, false).await {
                        let _ = self.launch_assignment(&ticket.id).await;
                    }
                }
            }
        }
    }
}

impl SuperagentCoordinator {
    pub fn engine(&self) -> &Arc<phoenix_storage_surrealdb::SurrealEngine> {
        self.repo.engine()
    }
}

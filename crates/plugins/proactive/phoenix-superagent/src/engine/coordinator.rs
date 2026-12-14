use chrono::Utc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tracing::{info, warn};

use crate::delegation::DelegationExecution;
use crate::domain::{
    limits::RESERVED_HUMAN_SLOT_COUNT,
    model::{Assignment, AssignmentReport, AssignmentStatus, Attention, Ticket, TicketDomain},
    stage::{compute_ticket_stage, ReportStatus, TicketStage},
};
use crate::durable_store::DurableStore;
use crate::effects::{EffectError, EffectRow, Effects, DEFAULT_BACKOFF};
use crate::engine::worker::{InputDelivery, WorkerContext};
use crate::engine::{
    dispatch::SlotManager,
    eval::{mandate_view_from_domain, policy_snapshot_from_domain, EvalEngine, EvalOutcome},
    intake::{IntakeOutcome, TriggerIntake},
    watchdog::WatchdogSupervisor,
    worktree::WorktreeManager,
};
use crate::ids;
use crate::mandate::Capabilities;
use crate::policy::{revalidate, Revalidation, RevocationReason};
use crate::prompts::{PromptAssembler, PromptRole};
use crate::realtime::RealtimeHubs;
use crate::receipts::{Outbox, OutboxReceipt, ReceiptStatus};
use crate::slots::{MAX_WORKERS_CEILING, MIN_WORKERS};
use crate::storage::repository::TicketApproval;
use crate::storage::repository::{DecisionRecord, TicketAuthorityRecord, WorkerInputRecord};
use crate::storage::SuperagentRepository;

pub const EFFECT_KINDS: &[&str] = &["launch", "delivery", "relay", "notice", "reply"];

const EFFECTS_PER_KIND_PER_PASS: usize = 16;

const HOST_HANDLER_RETRY_MS: i64 = 60_000;

/// A missing live pass signal must not turn the fallback into a 2-second poll
/// of every effect kind; keep it at the live cadence.
pub const PASS_INTERVAL_FALLBACK_SECS: u64 = 30;

pub const PASS_INTERVAL_LIVE_SECS: u64 = 30;

fn same_spine_store(a: &DurableStore, b: &DurableStore) -> bool {
    Arc::ptr_eq(a.engine(), b.engine()) && a.scope() == b.scope()
}

#[async_trait::async_trait]
pub trait AssignmentExecutor: Send + Sync {
    fn is_ready(&self) -> bool {
        true
    }

    fn requires_isolated_worktree(&self) -> bool {
        false
    }

    async fn cancel_assignment(&self, _assignment: &Assignment) -> Result<(), String> {
        Ok(())
    }

    async fn execute_assignment(
        &self,
        ticket: &Ticket,
        assignment: &Assignment,
    ) -> AssignmentReport;

    async fn execute_assignment_with_context(
        &self,
        ticket: &Ticket,
        assignment: &Assignment,
        context: &WorkerContext,
    ) -> AssignmentReport {
        if context.request_from_trigger {
            AssignmentReport { status: ReportStatus::Blocked,
                summary: "Worker execution is blocked: the host executor must implement the prompt-preserving context interface.".into(),
                pull_request_url: None, details: Some("The original user request remains durable; no generic completion summary is accepted as execution evidence.".into()),
                reported_at: Utc::now() }
        } else {
            tokio::select! {
                report = self.execute_assignment(ticket, assignment) => report,
                _ = context.cancellation.cancelled() => AssignmentReport {
                    status: ReportStatus::Blocked, summary: "Worker execution was cancelled by the host.".into(),
                    pull_request_url: None, details: None, reported_at: Utc::now(),
                },
            }
        }
    }

    async fn deliver_worker_input(
        &self,
        _ticket: &Ticket,
        _assignment: &Assignment,
        _input: &WorkerInputRecord,
    ) -> Result<InputDelivery, String> {
        Ok(InputDelivery::Unavailable)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EffectExecution {
    Completed,
    Deferred,
    Retried,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeOutcome {
    Resumed {
        assignment_id: String,
    },
    Queued,
    Revoked {
        reason: RevocationReason,
    },
    NotOpen,
    AlreadyRunning,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunPassSummary {
    pub claimed: usize,
    pub completed: usize,
    pub deferred: usize,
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
    worker_tasks: tokio_util::task::TaskTracker,
    worker_aborts: Arc<Mutex<std::collections::HashMap<String, tokio::task::AbortHandle>>>,
    worker_cancellation: tokio_util::sync::CancellationToken,
    worker_tokens: Arc<
        Mutex<std::collections::HashMap<String, (String, tokio_util::sync::CancellationToken)>>,
    >,
    runtime_read_model: Arc<OnceLock<Arc<dyn crate::engine::runtime::RuntimeReadModel>>>,
    context_provider: Arc<OnceLock<Arc<dyn crate::engine::runtime::ContextProvider>>>,
    effects: Arc<OnceLock<Effects>>,
    outbox: Arc<OnceLock<Outbox>>,
    spine_attach: Arc<Mutex<()>>,
    prompts: Arc<OnceLock<PromptAssembler>>,
    policy_max_capabilities: Capabilities,
    max_workers: usize,
    eval_timeout_ms: i64,
    delegation: crate::delegation::DelegationHandles,
    realtime_hubs: RealtimeHubs,
    realtime_live: Arc<AtomicBool>,
    push_pass_in_flight: Arc<AtomicBool>,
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
        let realtime_hubs = RealtimeHubs::new(repo.engine().clone(), repo.scope().owner_id.clone());

        Self {
            repo,
            intake,
            eval,
            slots,
            worktree,
            watchdog,
            executor: None,
            worker_tasks: tokio_util::task::TaskTracker::new(),
            worker_aborts: Arc::default(),
            worker_cancellation: tokio_util::sync::CancellationToken::new(),
            worker_tokens: Arc::default(),
            runtime_read_model: Arc::new(OnceLock::new()),
            context_provider: Arc::new(OnceLock::new()),
            effects: Arc::new(OnceLock::new()),
            outbox: Arc::new(OnceLock::new()),
            spine_attach: Arc::new(Mutex::new(())),
            prompts: Arc::new(OnceLock::new()),
            policy_max_capabilities: Capabilities::default(),
            max_workers: crate::config::DEFAULT_MAX_WORKERS,
            eval_timeout_ms: crate::config::DEFAULT_EVAL_TIMEOUT_MS,
            delegation: crate::delegation::DelegationHandles::new(),
            realtime_hubs,
            realtime_live: Arc::new(AtomicBool::new(false)),
            push_pass_in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn with_executor(mut self, executor: Arc<dyn AssignmentExecutor>) -> Self {
        self.executor = Some(executor);
        self
    }

    pub fn attach_admission_reuse(
        &self,
        provider: Arc<dyn crate::engine::intake::AdmissionReuse>,
    ) -> Result<(), String> {
        self.intake.attach_reuse(provider)
    }

    pub fn attach_context_provider(
        &self,
        provider: Arc<dyn crate::engine::runtime::ContextProvider>,
    ) -> Result<(), String> {
        self.context_provider
            .set(provider)
            .map_err(|_| "context provider is already attached".into())
    }

    pub async fn contextual_evidence(
        &self,
        query: &str,
    ) -> Result<crate::engine::runtime::ContextEvidence, String> {
        match self.context_provider.get() {
            Some(provider) => tokio::time::timeout(
                std::time::Duration::from_secs(2),
                provider.recall(self.repo.scope(), query, 4096),
            )
            .await
            .map_err(|_| "context retrieval exceeded its two-second budget".to_string())?,
            None => Ok(crate::engine::runtime::ContextEvidence::default()),
        }
    }

    pub async fn record_rule_feedback(
        &self,
        audit: &crate::storage::repository::ShadowAuditRecord,
    ) -> Result<(), String> {
        if let Some(provider) = self.context_provider.get() {
            provider
                .record_rule_feedback(self.repo.scope(), audit)
                .await?;
        }
        Ok(())
    }

    pub async fn rule_suggestions(&self) -> Result<serde_json::Value, String> {
        match self.context_provider.get() {
            Some(provider) => {
                provider
                    .rule_suggestions(
                        self.repo.scope(),
                        &self.repo.list_shadow_audits(None, 500).await?,
                    )
                    .await
            }
            None => Ok(serde_json::json!([])),
        }
    }

    pub async fn reconcile_retrospective_projections(&self) -> Result<usize, String> {
        let Some(provider) = self
            .context_provider
            .get()
            .filter(|provider| provider.memory_ready())
        else {
            return Ok(0);
        };
        let mut indexed = 0;
        for record in self.repo.pending_retrospective_projections().await? {
            provider
                .index_retrospective(self.repo.scope(), &record)
                .await?;
            self.repo.mark_retrospective_projected(&record.id).await?;
            indexed += 1;
        }
        Ok(indexed)
    }

    pub fn runtime_ready(&self) -> bool {
        !self.worker_cancellation.is_cancelled()
            && self
                .executor
                .as_ref()
                .is_some_and(|executor| executor.is_ready())
    }

    pub fn executor_requires_isolation(&self) -> bool {
        self.executor
            .as_ref()
            .is_some_and(|executor| executor.requires_isolated_worktree())
    }

    pub fn attach_runtime_read_model(
        &self,
        provider: Arc<dyn crate::engine::runtime::RuntimeReadModel>,
    ) -> Result<(), String> {
        self.runtime_read_model
            .set(provider)
            .map_err(|_| "runtime read-model provider is already attached".into())
    }

    pub async fn ticket_usage(
        &self,
        ticket_id: &str,
    ) -> Result<crate::engine::runtime::TicketUsage, String> {
        self.runtime_read_model
            .get()
            .ok_or_else(|| "canonical runtime usage provider is unavailable".to_string())?
            .ticket_usage(ticket_id)
            .await
    }

    pub fn cancel_worker(&self, ticket_id: &str) {
        if let Ok(tokens) = self.worker_tokens.lock() {
            if let Some((_, cancellation)) = tokens.get(ticket_id) {
                cancellation.cancel();
            }
        }
    }

    pub async fn shutdown_workers(&self) {
        self.worker_cancellation.cancel();
        self.worker_tasks.close();
        if tokio::time::timeout(std::time::Duration::from_secs(5), self.worker_tasks.wait())
            .await
            .is_err()
        {
            if let Ok(aborts) = self.worker_aborts.lock() {
                for handle in aborts.values() {
                    handle.abort();
                }
            }
            let _ =
                tokio::time::timeout(std::time::Duration::from_secs(1), self.worker_tasks.wait())
                    .await;
        }
    }

    pub async fn recover_interrupted_assignments(&self) -> Result<usize, String> {
        if !self.worker_tasks.is_empty() {
            return Err("cannot recover assignments while this host has live workers".into());
        }
        let interrupted = self.repo.interrupted_assignments().await?;
        let mut recovered = 0;
        for assignment in interrupted {
            if let Some(executor) = &self.executor {
                executor.cancel_assignment(&assignment).await?;
            }
            self.repo
                .mark_assignment_interrupted(&assignment.id)
                .await?;
            if let Some(ticket) = self.repo.get_ticket(&assignment.ticket_id).await? {
                if ticket.is_open() {
                    self.repo.save_worker_input(&WorkerInputRecord {
                        id: ids::key(&["recovery-input", &assignment.id]), ticket_id: ticket.id.clone(),
                        event: "runtime.recovery".into(),
                        text: "Phoenix restarted during the previous assignment. Inspect the directory, Git history, recorded run/tool outcomes and remote artifact state before repeating any action. Interrupted tool effects may be indeterminate; this note supplies context, never new authority.".into(),
                        is_human: false, trigger_id: None, at: assignment.started_at.to_rfc3339(), consumed_at: None,
                    }).await?;
                    if ticket.active_attention.is_none()
                        && self
                            .repo
                            .get_pending_ticket_approval(&ticket.id)
                            .await?
                            .is_none()
                    {
                        self.repo
                            .update_ticket_stage(&ticket.id, TicketStage::Queued)
                            .await?;
                    }
                }
            }
            recovered += 1;
        }
        Ok(recovered)
    }

    pub fn attach_prompts(&self, assembler: PromptAssembler) -> Result<(), String> {
        match self.prompts.set(assembler) {
            Ok(()) => Ok(()),
            Err(assembler)
                if self
                    .prompts
                    .get()
                    .is_some_and(|old| old.custom_sections() == assembler.custom_sections()) =>
            {
                Ok(())
            }
            Err(_) => Err("different prompt sections are already attached".into()),
        }
    }

    pub fn prompt_assembler(&self) -> PromptAssembler {
        self.prompts.get().cloned().unwrap_or_default()
    }
    pub fn policy_max_capabilities(&self) -> &Capabilities {
        &self.policy_max_capabilities
    }

    pub async fn worker_context(&self, ticket: &Ticket) -> Result<WorkerContext, String> {
        let trigger = self.repo.get_trigger(&ticket.origin_trigger_id).await?;
        let original_request = trigger
            .as_ref()
            .and_then(|t| crate::prompts::assembler::request_text_from_payload(&t.payload))
            .unwrap_or(&ticket.title)
            .to_string();
        let request_trust = match trigger.as_ref() {
            Some(t) if t.is_bot => crate::sources::Trust::Machine,
            Some(_) => crate::sources::Trust::External,
            None => crate::sources::Trust::Quoted,
        };
        let authority = self.repo.get_ticket_authority(&ticket.id).await?;
        let mandate = authority
            .as_ref()
            .map(|a| a.mandate.clone())
            .unwrap_or_else(|| mandate_view_from_domain(&ticket.mandate));
        let instructions = authority
            .as_ref()
            .map(|a| a.rule_instructions.as_slice())
            .unwrap_or_default();
        let mut recalled_context = match self.repo.list_retrospectives(8, None).await {
            Ok(records) => crate::retrospective::recall_context(&records, 1_500),
            Err(error) => {
                warn!(ticket_id = %ticket.id, %error, "retrospective recall unavailable");
                String::new()
            }
        };
        match self.contextual_evidence(&original_request).await {
            Ok(evidence) if !evidence.text.is_empty() => {
                recalled_context.push('\n');
                recalled_context.push_str(&evidence.text);
            }
            Ok(_) => {}
            Err(_) => {
                warn!(ticket_id = %ticket.id, "scoped memory/graph context is unavailable; no authority changed")
            }
        }
        let env = [(
            "PHOENIX_TICKET_DIRECTORY".to_string(),
            ticket.work_directory.clone(),
        )]
        .into_iter()
        .collect();
        let system_prompt = self.prompt_assembler().assemble_with_request(
            PromptRole::Worker,
            &env,
            None,
            &original_request,
            request_trust,
            instructions,
            &recalled_context,
        )?;
        Ok(WorkerContext {
            original_request,
            request_from_trigger: trigger.is_some(),
            request_trust,
            system_prompt,
            mandate,
            pending_inputs: self.repo.pending_worker_inputs(&ticket.id, 20).await?,
            recalled_context,
            scope: self.repo.scope().clone(),
            cancellation: tokio_util::sync::CancellationToken::new(),
        })
    }

    pub fn with_effects(self, effects: Effects) -> Self {
        let _ = self.effects.set(effects);
        self
    }

    pub fn with_outbox(self, outbox: Outbox) -> Self {
        let _ = self.outbox.set(outbox);
        self
    }

    pub fn attach_spine(&self, effects: Effects, outbox: Outbox) -> Result<(), String> {
        let _lock = self
            .spine_attach
            .lock()
            .map_err(|_| "durable spine attachment lock poisoned".to_string())?;
        if !same_spine_store(effects.store(), outbox.store())
            || !same_spine_store(effects.store(), outbox.effects().store())
            || !Arc::ptr_eq(effects.store().engine(), self.repo.engine())
            || effects.store().scope() != self.repo.scope()
        {
            return Err("durable spine handles must use the coordinator's shared engine".into());
        }
        if let Some(existing) = self.effects.get() {
            if !same_spine_store(existing.store(), effects.store()) {
                return Err(
                    "a different durable effect queue is already attached to the coordinator"
                        .to_string(),
                );
            }
        }
        if let Some(existing) = self.outbox.get() {
            if !same_spine_store(existing.store(), outbox.store()) {
                return Err(
                    "a different durable outbox is already attached to the coordinator".to_string(),
                );
            }
        }
        let _ = self.effects.set(effects);
        let _ = self.outbox.set(outbox);
        Ok(())
    }

    pub fn with_policy_max_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.policy_max_capabilities = capabilities;
        self
    }

    pub fn with_max_workers(mut self, max_workers: usize) -> Self {
        self.max_workers = max_workers;
        self.slots = Arc::new(SlotManager::new(
            max_workers.clamp(MIN_WORKERS, MAX_WORKERS_CEILING),
            RESERVED_HUMAN_SLOT_COUNT,
        ));
        self
    }

    pub fn with_eval_timeout_ms(mut self, eval_timeout_ms: i64) -> Self {
        self.eval_timeout_ms = eval_timeout_ms;
        self
    }

    pub fn with_delegation_handles(
        mut self,
        handles: crate::delegation::DelegationHandles,
    ) -> Self {
        self.delegation = handles;
        self
    }

    pub fn delegation_handles(&self) -> &crate::delegation::DelegationHandles {
        &self.delegation
    }

    pub fn cost_ledger(&self) -> crate::cost_ledger::CostLedger {
        crate::cost_ledger::CostLedger::new(self.repo.clone())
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

    pub fn max_workers(&self) -> usize {
        self.max_workers
    }

    pub fn eval_timeout_ms(&self) -> i64 {
        self.eval_timeout_ms
    }

    pub fn effects(&self) -> Option<&Effects> {
        self.effects.get()
    }

    pub fn outbox(&self) -> Option<&Outbox> {
        self.outbox.get()
    }

    async fn record_decision(
        &self,
        trigger_id: &str,
        source_id: &str,
        admission: &crate::gate::Admission,
        outcome: &str,
        rules: Vec<String>,
    ) -> Result<(), String> {
        let policy = self.repo.get_active_policy().await?.unwrap_or_default();
        let version = policy_snapshot_from_domain(&policy).version.0;
        let record = DecisionRecord {
            id: ids::key(&["decision", source_id, trigger_id, &version]),
            trigger_id: trigger_id.into(),
            source_id: source_id.into(),
            policy_version: version,
            outcome: outcome.into(),
            rule_ids: rules,
            admission: serde_json::to_value(admission).map_err(|e| e.to_string())?,
            at: Utc::now().to_rfc3339(),
        };
        self.repo.save_decision(&record).await
    }

    pub async fn route_existing_trigger(&self, trigger_id: &str) -> Result<Option<String>, String> {
        let trigger = self
            .repo
            .get_trigger(trigger_id)
            .await?
            .ok_or_else(|| "trigger not found".to_string())?;
        let thread = self
            .repo
            .get_thread(&trigger.thread_id)
            .await?
            .ok_or_else(|| "trigger thread not found".to_string())?;
        let policy = self.repo.get_active_policy().await?.unwrap_or_default();
        let admission = self
            .intake
            .admission_for_trigger(&trigger, &thread.source_id)
            .await?;
        match self
            .eval
            .evaluate_admitted_trigger(
                &trigger,
                &thread.source_id,
                &policy,
                &admission,
                &self.policy_max_capabilities,
            )
            .await
        {
            Ok(EvalOutcome::Accept(mandate)) => {
                let slug = format!("task-{}", &trigger.id[..trigger.id.len().min(8)]);
                let id = self
                    .accept_mandated_work(
                        &trigger.id,
                        &slug,
                        thread.title.as_deref().unwrap_or("Authorized user request"),
                        &mandate,
                        &thread.source_id,
                        &thread.id,
                    )
                    .await?;
                self.record_decision(
                    &trigger.id,
                    &thread.source_id,
                    &admission,
                    "accept",
                    mandate.rules,
                )
                .await?;
                Ok(Some(id))
            }
            Ok(EvalOutcome::Observed(audit)) => {
                let record = crate::storage::repository::ShadowAuditRecord {
                    id: ids::key(&["shadow-audit", &audit.decision_id, &audit.rule_id]),
                    decision_id: audit.decision_id,
                    rule_id: audit.rule_id.clone(),
                    would_accept: audit.would_accept,
                    evaluated_at: Utc::now().to_rfc3339(),
                    ticket_title: thread.title,
                    scope_summary: Some(format!("rule:{}", audit.rule_id)),
                    precision_signals: audit.precision_signals,
                };
                if let Err(error) = self.repo.save_shadow_audit(&record).await {
                    warn!(%error, "shadow audit write failed");
                }
                self.record_decision(
                    &trigger.id,
                    &thread.source_id,
                    &admission,
                    "observed",
                    vec![audit.rule_id],
                )
                .await?;
                Ok(None)
            }
            Ok(EvalOutcome::Ignore(reason)) => {
                self.record_decision(
                    &trigger.id,
                    &thread.source_id,
                    &admission,
                    &format!("ignore:{}", reason.code.as_str()),
                    Vec::new(),
                )
                .await?;
                Ok(None)
            }
            Err(reason) => Err(reason.description),
        }
    }

    pub async fn stop_from_trigger(
        &self,
        ticket_id: &str,
        trigger_id: &str,
        reason: &str,
    ) -> Result<(), String> {
        let trigger = self
            .repo
            .get_trigger(trigger_id)
            .await?
            .ok_or_else(|| "stop requires a stored human trigger".to_string())?;
        if trigger.is_bot {
            return Err("bots cannot stop or withdraw mandates".into());
        }
        let ticket = self
            .repo
            .get_ticket(ticket_id)
            .await?
            .ok_or_else(|| "ticket not found".to_string())?;
        let thread = self
            .repo
            .get_thread(&trigger.thread_id)
            .await?
            .ok_or_else(|| "trigger thread not found".to_string())?;
        let policy = self.repo.get_active_policy().await?.unwrap_or_default();
        if ticket.mandate.source_id != thread.source_id
            || !policy.is_allowed_member(&thread.source_id, &trigger.sender_id)
            || !ticket.channels.contains(&trigger.thread_id)
        {
            return Err("stop is outside the human sender's source/thread authority".into());
        }
        self.repo
            .end_ticket_with_outcome(ticket_id, crate::stage::Outcome::Stopped, reason)
            .await?;
        if let Some(assignment) = self
            .repo
            .get_active_assignment_for_ticket(ticket_id)
            .await?
        {
            self.repo.end_assignment(&assignment.id, None).await?;
        }
        self.slots.release_slot(ticket_id).await;
        Ok(())
    }

    pub async fn apply_assessed_accept(
        &self,
        trigger_id: &str,
        matched_rules: &[String],
        scope: &str,
        slug: &str,
    ) -> Result<Option<String>, String> {
        let trigger = self
            .repo
            .get_trigger(trigger_id)
            .await?
            .ok_or_else(|| "trigger not found".to_string())?;
        let thread = self
            .repo
            .get_thread(&trigger.thread_id)
            .await?
            .ok_or_else(|| "trigger thread not found".to_string())?;
        let policy = self.repo.get_active_policy().await?.unwrap_or_default();
        let snapshot = policy_snapshot_from_domain(&policy);
        let admission = self
            .intake
            .admission_for_trigger(&trigger, &thread.source_id)
            .await?;
        if matches!(admission, crate::gate::Admission::NotAdmitted { .. }) {
            return Err("the stored source/actor is not admitted by the current gate".into());
        }
        if matched_rules
            .iter()
            .any(|id| !policy.rules.iter().any(|r| r.enabled && &r.id == id))
        {
            return Err("assessment references a missing or disabled current rule".into());
        }
        let auto: Vec<String> = matched_rules
            .iter()
            .filter(|id| policy.mode_for_rule(id) == crate::domain::policy::AcceptMode::Auto)
            .cloned()
            .collect();
        let observed: Vec<String> = matched_rules
            .iter()
            .filter(|id| policy.mode_for_rule(id) == crate::domain::policy::AcceptMode::Observe)
            .cloned()
            .collect();
        let decision_id = ids::key(&[
            "decision",
            &thread.source_id,
            trigger_id,
            &snapshot.version.0,
        ]);
        if admission.is_inferred() {
            for rule_id in &observed {
                let audit = crate::storage::repository::ShadowAuditRecord {
                    id: ids::key(&["shadow-audit", &decision_id, rule_id]),
                    decision_id: decision_id.clone(),
                    rule_id: rule_id.clone(),
                    would_accept: true,
                    evaluated_at: Utc::now().to_rfc3339(),
                    ticket_title: thread.title.clone(),
                    scope_summary: Some(scope.into()),
                    precision_signals: Default::default(),
                };
                if self.repo.save_shadow_audit(&audit).await.is_err() {
                    warn!(%trigger_id, "observe assessment audit persistence failed");
                }
            }
            if auto.is_empty() {
                self.record_decision(
                    trigger_id,
                    &thread.source_id,
                    &admission,
                    if observed.is_empty() {
                        "ignore:mode_off"
                    } else {
                        "observed"
                    },
                    observed,
                )
                .await?;
                return Ok(None);
            }
        }
        let mandate = crate::mandate::Mandate {
            version: snapshot.version.0,
            strength: if admission.is_explicit() {
                crate::mandate::Strength::Explicit
            } else {
                crate::mandate::Strength::Inferred
            },
            basis: admission.basis().expect("admitted basis"),
            scope: scope.into(),
            rules: if admission.is_explicit() {
                Vec::new()
            } else {
                auto
            },
            actor: trigger.sender_id,
            capabilities: Capabilities::clamp(
                self.eval.proposed_capabilities().clone(),
                &self.policy_max_capabilities,
            ),
        };
        let id = self
            .accept_mandated_work(
                trigger_id,
                slug,
                thread.title.as_deref().unwrap_or("Authorized user request"),
                &mandate,
                &thread.source_id,
                &thread.id,
            )
            .await?;
        self.record_decision(
            trigger_id,
            &thread.source_id,
            &admission,
            "accept",
            mandate.rules,
        )
        .await?;
        Ok(Some(id))
    }

    #[allow(clippy::too_many_arguments)]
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
                let id = ids::key(&["trigger", source_id, external_event_id]);
                if let Some(trigger) = self.repo.get_trigger(&id).await? {
                    for ticket_id in &tickets {
                        self.deliver_trigger_context(ticket_id, &trigger).await?;
                    }
                }
                info!(
                    count = tickets.len(),
                    "stored event context for subscribed tickets"
                );
                Ok(None)
            }
            IntakeOutcome::DuplicateDropped => Ok(None),
            IntakeOutcome::NotAdmitted {
                trigger_id, code, ..
            } => {
                info!(
                    %trigger_id,
                    gate_code = %code,
                    "trigger filtered by the deterministic gate"
                );
                self.record_decision(
                    &trigger_id,
                    source_id,
                    &crate::gate::Admission::NotAdmitted { code },
                    &format!("gate:{}", code.as_str()),
                    Vec::new(),
                )
                .await?;
                Ok(None)
            }
            IntakeOutcome::Admitted {
                trigger,
                thread,
                admission,
            } => {
                let policy = self.repo.get_active_policy().await?.unwrap_or_default();
                match self
                    .eval
                    .evaluate_admitted_trigger(
                        &trigger,
                        source_id,
                        &policy,
                        &admission,
                        &self.policy_max_capabilities,
                    )
                    .await
                {
                    Ok(EvalOutcome::Accept(mandate)) => {
                        let slug = format!(
                            "{}-{}",
                            trigger.sender_name.to_lowercase().replace(' ', "-"),
                            &trigger.id[..6]
                        );
                        let ticket_id = self
                            .accept_mandated_work(
                                &trigger.id,
                                &slug,
                                &format!("Task from {}", trigger.sender_name),
                                &mandate,
                                source_id,
                                &thread.id,
                            )
                            .await?;
                        self.record_decision(
                            &trigger.id,
                            source_id,
                            &admission,
                            "accept",
                            mandate.rules.clone(),
                        )
                        .await?;
                        Ok(Some(ticket_id))
                    }
                    Ok(EvalOutcome::Observed(audit)) => {
                        let evaluated_at =
                            chrono::DateTime::from_timestamp_millis(audit.evaluated_at)
                                .unwrap_or_else(Utc::now)
                                .to_rfc3339();
                        let record = crate::storage::repository::ShadowAuditRecord {
                            id: ids::key(&["shadow-audit", &audit.decision_id, &audit.rule_id]),
                            decision_id: audit.decision_id.clone(),
                            rule_id: audit.rule_id.clone(),
                            would_accept: audit.would_accept,
                            evaluated_at,
                            ticket_title: thread
                                .title
                                .clone()
                                .or_else(|| Some(format!("Task from {}", trigger.sender_name))),
                            scope_summary: Some(format!("rule:{}", audit.rule_id)),
                            precision_signals: crate::shadow::PrecisionSignals::default(),
                        };
                        if let Err(err) = self.repo.save_shadow_audit(&record).await {
                            warn!(
                                trigger_id = %trigger.id,
                                decision_id = %audit.decision_id,
                                %err,
                                "failed to persist the observe-mode shadow audit"
                            );
                        }
                        info!(
                            trigger_id = %trigger.id,
                            decision_id = %audit.decision_id,
                            rule_id = %audit.rule_id,
                            would_accept = audit.would_accept,
                            "observe-mode assessment recorded a would-accept audit"
                        );
                        self.record_decision(
                            &trigger.id,
                            source_id,
                            &admission,
                            "observed",
                            vec![audit.rule_id],
                        )
                        .await?;
                        Ok(None)
                    }
                    Ok(EvalOutcome::Ignore(reason)) => {
                        info!(
                            trigger_id = %trigger.id,
                            code = %reason.code.as_str(),
                            reason = %reason.description,
                            "trigger ignored by the eval layer"
                        );
                        self.record_decision(
                            &trigger.id,
                            source_id,
                            &admission,
                            &format!("ignore:{}", reason.code.as_str()),
                            Vec::new(),
                        )
                        .await?;
                        Ok(None)
                    }
                    Err(reason) => {
                        info!(
                            trigger_id = %trigger.id,
                            code = %reason.code.as_str(),
                            reason = %reason.description,
                            "trigger not accepted into work"
                        );
                        self.record_decision(
                            &trigger.id,
                            source_id,
                            &admission,
                            "unavailable",
                            Vec::new(),
                        )
                        .await?;
                        Ok(None)
                    }
                }
            }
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

    pub async fn accept_work(
        &self,
        origin_trigger_id: &str,
        short_slug: &str,
        title: &str,
        mandate: crate::domain::policy::Mandate,
        thread_id: &str,
    ) -> Result<String, String> {
        let authority = mandate_view_from_domain(&mandate);
        self.accept_work_inner(
            origin_trigger_id,
            short_slug,
            title,
            mandate,
            authority,
            thread_id,
        )
        .await
    }

    pub async fn accept_mandated_work(
        &self,
        origin_trigger_id: &str,
        short_slug: &str,
        title: &str,
        mandate: &crate::mandate::Mandate,
        source_id: &str,
        thread_id: &str,
    ) -> Result<String, String> {
        let mut mandate = mandate.clone();
        mandate.capabilities =
            Capabilities::clamp(mandate.capabilities, &self.policy_max_capabilities);
        let domain = crate::engine::eval::to_domain_mandate(&mandate, source_id);
        self.accept_work_inner(
            origin_trigger_id,
            short_slug,
            title,
            domain,
            mandate,
            thread_id,
        )
        .await
    }

    async fn accept_work_inner(
        &self,
        origin_trigger_id: &str,
        short_slug: &str,
        title: &str,
        mandate: crate::domain::policy::Mandate,
        authority: crate::mandate::Mandate,
        thread_id: &str,
    ) -> Result<String, String> {
        if origin_trigger_id.trim().is_empty() || thread_id.trim().is_empty() {
            return Err("trigger and thread ids are required".into());
        }
        let ticket_id = ids::key(&["ticket", &mandate.source_id, origin_trigger_id]);
        if let Some(existing) = self
            .repo
            .ticket_for_origin(&mandate.source_id, origin_trigger_id)
            .await?
        {
            return Ok(existing.id);
        }
        if self.repo.get_ticket(&ticket_id).await?.is_some() {
            return Ok(ticket_id);
        }
        let short_slug = crate::tools::router_tools::sanitize_slug(short_slug);
        let short_slug = if self.executor_requires_isolation() {
            format!("{}-{}", short_slug, &ticket_id[..8])
        } else {
            short_slug
        };

        let work_dir = if self
            .executor
            .as_ref()
            .is_some_and(|executor| executor.requires_isolated_worktree())
        {
            self.worktree.planned_worktree_path(&short_slug)?
        } else {
            self.worktree.prepare_worktree(&short_slug)?
        };
        let work_dir_str = work_dir.to_string_lossy().to_string();

        let ticket = Ticket {
            id: ticket_id.clone(),
            short_slug,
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

        let policy = self.repo.get_active_policy().await?.unwrap_or_default();
        let authority = TicketAuthorityRecord {
            id: ids::key(&["ticket-authority", &ticket_id]),
            ticket_id: ticket_id.clone(),
            rule_instructions: authority
                .rules
                .iter()
                .filter_map(|id| policy.rules.iter().find(|r| &r.id == id))
                .map(|r| r.prompt_instruction.clone())
                .collect(),
            mandate: authority,
            at: ticket.created_at.to_rfc3339(),
        };
        if !self
            .repo
            .create_ticket_with_authority(&ticket, &authority)
            .await?
        {
            return Ok(ticket_id);
        }

        self.repo
            .add_subscription(&ticket_id, thread_id, false)
            .await?;

        if let Some(effects) = self.effects.get() {
            let payload = serde_json::json!({
                "ticket_id": ticket_id,
                "origin_trigger_id": origin_trigger_id,
            });
            effects
                .enqueue("launch", &ids::effect_key("launch", &ticket_id), payload)
                .await
                .map_err(|e| format!("failed to store the durable launch effect: {e}"))?;
        }

        let has_slot = self.slots.try_acquire_slot(&ticket_id, false).await;
        if has_slot {
            self.launch_assignment(&ticket_id).await?;
        }

        Ok(ticket_id)
    }

    async fn consult_delegation_ladder(
        &self,
        ticket: &Ticket,
    ) -> crate::delegation::DelegationExecution {
        let marker_key = ids::effect_key("notice", &format!("delegation:{}", ticket.id));
        if let Some(effects) = self.effects.get() {
            if let Ok(Some(row)) = effects.store().get_effect(&marker_key).await {
                let run_id = row
                    .payload
                    .get("run_id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                return crate::delegation::DelegationExecution::AlreadyDelegated { run_id };
            }
        }
        let scope_chars = crate::engine::eval::decode_scope(&ticket.mandate.authorized_scope)
            .chars()
            .count()
            + ticket.title.chars().count();
        let (budget_remaining, turns_used) = self.ticket_budget_state(&ticket.id).await;
        let decision = crate::delegation::plan(scope_chars, budget_remaining, turns_used);
        info!(
            ticket_id = %ticket.id,
            scope_chars,
            budget_remaining,
            turns_used,
            decision = ?decision,
            "E5 delegation ladder consulted"
        );
        self.delegation
            .execute(
                &decision,
                &ticket.id,
                &ticket.title,
                &ticket.mandate.authorized_scope,
            )
            .await
    }

    async fn ticket_budget_state(&self, ticket_id: &str) -> (u64, u32) {
        let usage = match self.ticket_usage(ticket_id).await {
            Ok(usage) => usage,
            Err(_) => return (100, 0),
        };
        let turns_used = usage.model_steps.min(u32::MAX as u64) as u32;
        let Ok(Some(authority)) = self.repo.get_ticket_authority(ticket_id).await else {
            return (100, turns_used);
        };
        let capabilities = &authority.mandate.capabilities;
        if let (Some(cap), true) = (capabilities.spend_cap, usage.cost_is_known) {
            if cap == 0 {
                return (0, turns_used);
            }
            let spent = usage.cost_micros.min(cap);
            return (((cap - spent) * 100) / cap, turns_used);
        }
        if capabilities.max_turns > 0 {
            let used = usage.model_steps.min(capabilities.max_turns as u64);
            return (
                ((capabilities.max_turns as u64 - used) * 100) / capabilities.max_turns as u64,
                turns_used,
            );
        }
        (100, turns_used)
    }

    pub async fn launch_assignment(&self, ticket_id: &str) -> Result<String, String> {
        if self.worker_cancellation.is_cancelled()
            || self
                .executor
                .as_ref()
                .is_some_and(|executor| !executor.is_ready())
        {
            self.slots.release_slot(ticket_id).await;
            return Err("host worker runtime is unavailable; ticket remains queued".into());
        }
        let ticket = self
            .repo
            .get_ticket(ticket_id)
            .await?
            .ok_or_else(|| format!("ticket {ticket_id} not found"))?;
        if !ticket.is_open() {
            return Err("an ended ticket cannot be launched".into());
        }
        if self
            .repo
            .get_pending_ticket_approval(ticket_id)
            .await?
            .is_some()
        {
            self.slots.release_slot(ticket_id).await;
            return Err("ticket is waiting for a person's approval".into());
        }
        if let Some(assignment) = self
            .repo
            .get_active_assignment_for_ticket(ticket_id)
            .await?
        {
            return Ok(assignment.id);
        }

        match self.consult_delegation_ladder(&ticket).await {
            DelegationExecution::Delegated { rung, run_id } => {
                info!(
                    ticket_id = %ticket_id,
                    rung,
                    run_id = %run_id,
                    "ticket delegated by the E5 ladder; the rung's own service owns the run"
                );
                self.repo
                    .update_ticket_stage(ticket_id, TicketStage::Working)
                    .await?;
                if let Some(effects) = self.effects.get() {
                    let payload = serde_json::json!({
                        "ticket_id": ticket_id,
                        "rung": rung,
                        "run_id": run_id,
                    });
                    if let Err(err) = effects
                        .enqueue(
                            "notice",
                            &ids::effect_key("notice", &format!("delegation:{ticket_id}")),
                            payload,
                        )
                        .await
                    {
                        warn!(ticket_id = %ticket_id, %err, "delegation marker effect not stored");
                    }
                }
                self.slots.release_slot(ticket_id).await;
                return Ok(run_id);
            }
            DelegationExecution::AlreadyDelegated { run_id } if !run_id.is_empty() => {
                info!(
                    ticket_id = %ticket_id,
                    run_id = %run_id,
                    "ticket is already delegated; no second child run is spawned"
                );
                self.slots.release_slot(ticket_id).await;
                return Ok(run_id);
            }
            DelegationExecution::AlreadyDelegated { .. } => {
                warn!(
                    ticket_id = %ticket_id,
                    "delegation marker carries no run id; falling back to SelfRun"
                );
            }
            DelegationExecution::Degraded { rung, reason } => {
                warn!(
                    ticket_id = %ticket_id,
                    rung,
                    %reason,
                    "delegation rung degraded to SelfRun; the coordinator runs the ticket"
                );
            }
            DelegationExecution::SelfRun => {}
        }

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

        if !self.repo.try_create_assignment(&assignment).await? {
            if let Some(existing) = self
                .repo
                .get_active_assignment_for_ticket(ticket_id)
                .await?
            {
                return Ok(existing.id);
            }
            self.slots.release_slot(ticket_id).await;
            return Err("ticket is no longer claimable for execution".into());
        }

        if let Err(err) = self
            .cost_ledger()
            .record(crate::cost_ledger::CostRecord {
                ticket_id: ticket_id.to_string(),
                role: crate::cost_ledger::CostRole::Worker,
                request_id: assignment_id.clone(),
                at: Utc::now().to_rfc3339(),
                ..Default::default()
            })
            .await
        {
            warn!(ticket_id = %ticket_id, %err, "worker cost row not recorded");
        }

        self.repo
            .update_ticket_stage(ticket_id, TicketStage::Working)
            .await?;

        if let Some(executor) = self.executor.clone() {
            let coord = self.clone();
            let tid = ticket_id.to_string();
            let aid = assignment_id.clone();
            let assignment_clone = assignment.clone();
            let cancellation = self.worker_cancellation.child_token();
            self.worker_tokens
                .lock()
                .map_err(|_| "worker supervision lock poisoned".to_string())?
                .insert(tid.clone(), (aid.clone(), cancellation.clone()));
            let abort_id = aid.clone();
            let task = self.worker_tasks.spawn(async move {
                use futures_util::FutureExt;
                let execute = async {
                    let ticket = coord.repo.get_ticket(&tid).await?.ok_or_else(|| "ticket disappeared before execution".to_string())?;
                    let mut context = coord.worker_context(&ticket).await?;
                    context.cancellation = cancellation.clone();
                    Ok::<_, String>(executor.execute_assignment_with_context(&ticket, &assignment_clone, &context).await)
                };
                let report = tokio::select! {
                    result = std::panic::AssertUnwindSafe(execute).catch_unwind() => match result {
                        Ok(Ok(report)) => report,
                        Ok(Err(error)) => AssignmentReport { status: ReportStatus::Blocked, summary: "Worker input context is unavailable; execution was not started.".into(), pull_request_url: None, details: Some(error), reported_at: Utc::now() },
                        Err(_) => AssignmentReport { status: ReportStatus::Failed, summary: "Host worker failed; no completion is claimed.".into(), pull_request_url: None, details: None, reported_at: Utc::now() },
                    },
                    _ = cancellation.cancelled() => {
                        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), executor.cancel_assignment(&assignment_clone)).await;
                        AssignmentReport { status: ReportStatus::Blocked, summary: "Worker execution was cancelled by the host.".into(), pull_request_url: None, details: None, reported_at: Utc::now() }
                    }
                };
                let terminal = matches!(report.status, ReportStatus::Ready | ReportStatus::Blocked | ReportStatus::Failed | ReportStatus::Dropped);
                if let Err(err) = coord.handle_worker_report(&tid, &aid, report).await {
                    let _ = coord.repo.end_assignment(&aid, None).await;
                    warn!(ticket_id = %tid, assignment_id = %aid, %err, "worker ended without advertising completion");
                }
                let removed = if let Ok(mut tokens) = coord.worker_tokens.lock() {
                    if tokens.get(&tid).is_some_and(|(assignment, _)| assignment == &aid) {
                        tokens.remove(&tid); true
                    } else { false }
                } else { false };
                if removed && terminal { coord.slots.release_slot(&tid).await; }
                if let Ok(mut aborts) = coord.worker_aborts.lock() { aborts.remove(&aid); }
            });
            let abort = task.abort_handle();
            if let Ok(mut aborts) = self.worker_aborts.lock() {
                aborts.retain(|_, handle| !handle.is_finished());
                if !abort.is_finished() {
                    aborts.insert(abort_id, abort);
                }
            }
        }

        info!(ticket_id = %ticket_id, assignment_id = %assignment_id, "launched worker assignment");
        Ok(assignment_id)
    }

    pub async fn handle_worker_report(
        &self,
        ticket_id: &str,
        assignment_id: &str,
        report: AssignmentReport,
    ) -> Result<(), String> {
        let ticket = self
            .repo
            .get_ticket(ticket_id)
            .await?
            .ok_or_else(|| "ticket not found".to_string())?;
        if !ticket.is_open() {
            return Err("cannot report on an ended ticket".into());
        }
        let assignment = self
            .repo
            .get_active_assignment_for_ticket(ticket_id)
            .await?
            .ok_or_else(|| "ticket has no active assignment".to_string())?;
        if assignment.id != assignment_id {
            return Err("report assignment does not own this ticket".into());
        }
        self.repo
            .update_ticket_report(ticket_id, report.clone())
            .await?;

        let stage = compute_ticket_stage(
            false,
            ticket.active_attention.is_some(),
            Some(report.status),
            true,
        );
        self.repo.update_ticket_stage(ticket_id, stage).await?;

        if !stage.holds_worker_slot()
            || self
                .repo
                .get_pending_ticket_approval(ticket_id)
                .await?
                .is_some()
        {
            self.slots.release_slot(ticket_id).await;
        }

        if matches!(
            report.status,
            ReportStatus::Ready
                | ReportStatus::Blocked
                | ReportStatus::Failed
                | ReportStatus::Dropped
        ) {
            self.repo
                .end_assignment(assignment_id, Some(report))
                .await?;
        }

        Ok(())
    }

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

        self.repo
            .set_ticket_attention(ticket_id, &attention)
            .await?;

        self.slots.release_slot(ticket_id).await;
        info!(ticket_id = %ticket_id, question = %prompt, "posed structured attention question to human, freed slot");

        let destination = self
            .repo
            .get_ticket(ticket_id)
            .await
            .ok()
            .flatten()
            .and_then(|ticket| ticket.channels.first().cloned())
            .unwrap_or_else(|| format!("ticket:{ticket_id}"));
        if let Some(outbox) = self.outbox.get() {
            let receipt = OutboxReceipt {
                id: ids::receipt_key(&destination, "notice", &attention.question_id),
                ticket_id: ticket_id.to_string(),
                destination: destination.clone(),
                purpose: "notice".into(),
                status: ReceiptStatus::Pending,
                seq: 0,
                attempts: 0,
                drop_reason: None,
            };
            if let Err(err) = outbox.send(&receipt).await {
                warn!(ticket_id = %ticket_id, %err, "failed to store the durable attention receipt");
            }
        } else if let Some(effects) = self.effects.get() {
            let payload = serde_json::json!({
                "ticket_id": ticket_id,
                "destination": destination,
                "question_id": attention.question_id,
                "prompt": prompt,
            });
            if let Err(err) = effects
                .enqueue(
                    "notice",
                    &ids::effect_key("notice", &attention.question_id),
                    payload,
                )
                .await
            {
                warn!(ticket_id = %ticket_id, %err, "failed to store the durable notice effect");
            }
        }

        self.cancel_worker(ticket_id);
        Ok(())
    }

    pub async fn send_outbound(
        &self,
        ticket_id: &str,
        destination: &str,
        purpose: &str,
        domain: &str,
        kind: &str,
        native_id: &str,
        seq: i64,
    ) -> Result<String, String> {
        let outbox = self
            .outbox
            .get()
            .ok_or_else(|| "no durable outbox configured on the coordinator".to_string())?;
        let receipt = OutboxReceipt {
            id: ids::receipt_key(domain, kind, native_id),
            ticket_id: ticket_id.to_string(),
            destination: destination.to_string(),
            purpose: purpose.to_string(),
            status: ReceiptStatus::Pending,
            seq,
            attempts: 0,
            drop_reason: None,
        };
        outbox.send(&receipt).await.map_err(|e| e.to_string())?;
        info!(
            receipt_id = %receipt.id,
            ticket_id = %ticket_id,
            destination = %destination,
            purpose = %purpose,
            "outbound message stored as a durable receipt"
        );
        Ok(receipt.id)
    }

    pub async fn resume_ticket(
        &self,
        ticket_id: &str,
        source_id: &str,
    ) -> Result<ResumeOutcome, String> {
        let ticket = self
            .repo
            .get_ticket(ticket_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("ticket {ticket_id} not found"))?;
        if !ticket.is_open() {
            return Ok(ResumeOutcome::NotOpen);
        }
        if ticket.mandate.source_id != source_id {
            return Err("ticket mandate belongs to a different source".into());
        }
        if self
            .repo
            .get_active_assignment_for_ticket(ticket_id)
            .await
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Ok(ResumeOutcome::AlreadyRunning);
        }

        let policy = self.repo.get_active_policy().await?.unwrap_or_default();
        let snapshot = policy_snapshot_from_domain(&policy);
        let mandate = mandate_view_from_domain(&ticket.mandate);

        let source = self.repo.get_source(source_id).await?;
        let source_still_listens = match source.as_ref() {
            Some(source) => source.enabled,
            None => true,
        };
        let sender_still_listed = policy.is_allowed_member(source_id, &mandate.actor);
        let bot_still_listed = policy.is_whitelisted_bot(source_id, &mandate.actor)
            || source
                .as_ref()
                .is_some_and(|source| source.bot_identities.contains(&mandate.actor));

        match revalidate(
            &mandate,
            &snapshot,
            source_still_listens,
            sender_still_listed,
            bot_still_listed,
        ) {
            Revalidation::Revoked { reason } => {
                info!(
                    ticket_id = %ticket_id,
                    reason = %reason,
                    "mandate revoked on resume; notifying instead of resuming"
                );
                Ok(ResumeOutcome::Revoked { reason })
            }
            Revalidation::Holds => {
                if self.slots.try_acquire_slot(ticket_id, true).await {
                    let assignment_id = self.launch_assignment(ticket_id).await?;
                    Ok(ResumeOutcome::Resumed { assignment_id })
                } else {
                    let _ = self
                        .repo
                        .update_ticket_stage(ticket_id, TicketStage::Queued)
                        .await;
                    Ok(ResumeOutcome::Queued)
                }
            }
        }
    }

    pub async fn request_approval(
        &self,
        ticket_id: &str,
        requested_by: &str,
        capability: &str,
        reason: &str,
    ) -> Result<(), String> {
        let ticket = self
            .repo
            .get_ticket(ticket_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("ticket {ticket_id} not found"))?;
        if !ticket.is_open() {
            return Err(format!("ticket {ticket_id} has ended; nothing to approve"));
        }
        let approval = TicketApproval {
            id: ids::key(&["ticket-approval", ticket_id]),
            ticket_id: ticket_id.to_string(),
            capability: capability.to_string(),
            requested_by: requested_by.to_string(),
            reason: reason.to_string(),
            requested_at: Utc::now().to_rfc3339(),
            resolved: false,
            approval: None,
        };
        self.repo.save_ticket_approval(&approval).await?;
        self.slots.release_slot(ticket_id).await;
        info!(
            ticket_id = %ticket_id,
            capability = %capability,
            "ticket awaits a person's approval decision (person/approval)"
        );
        Ok(())
    }

    pub async fn deliver_input(
        &self,
        ticket_id: &str,
        input: &str,
        event: &str,
    ) -> Result<(), String> {
        if input.trim().is_empty() || input.chars().count() > 4_000 {
            return Err("worker input must contain 1..=4000 characters".into());
        }
        let ticket = self
            .repo
            .get_ticket(ticket_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("ticket {ticket_id} not found"))?;
        if !ticket.is_open() {
            return Err(format!("ticket {ticket_id} has ended; input not delivered"));
        }

        let input_id = ids::key(&["worker-input", ticket_id, event, input]);
        self.repo
            .save_worker_input(&WorkerInputRecord {
                id: input_id.clone(),
                ticket_id: ticket_id.into(),
                event: event.into(),
                text: input.into(),
                is_human: event == "capability.granted",
                trigger_id: None,
                at: Utc::now().to_rfc3339(),
                consumed_at: None,
            })
            .await?;

        if let Some(effects) = self.effects.get() {
            let payload = serde_json::json!({
                "ticket_id": ticket_id,
                "event": event,
                "input": input,
                "input_id": input_id,
            });
            let key = ids::effect_key("delivery", &format!("{ticket_id}:{event}"));
            if let Err(err) = effects.enqueue("delivery", &key, payload).await {
                warn!(ticket_id = %ticket_id, %err, "failed to store the durable delivery effect");
                return Err(err.to_string());
            }
        }
        info!(ticket_id = %ticket_id, event = %event, "durable input stored for the worker");

        if self
            .repo
            .get_active_assignment_for_ticket(ticket_id)
            .await
            .map_err(|e| e.to_string())?
            .is_none()
        {
            if self.slots.try_acquire_slot(ticket_id, true).await {
                self.launch_assignment(ticket_id).await?;
            } else {
                let _ = self
                    .repo
                    .update_ticket_stage(ticket_id, TicketStage::Queued)
                    .await;
            }
        }
        Ok(())
    }

    async fn deliver_trigger_context(
        &self,
        ticket_id: &str,
        trigger: &crate::domain::model::Trigger,
    ) -> Result<(), String> {
        let Some(ticket) = self.repo.get_ticket(ticket_id).await? else {
            return Ok(());
        };
        if !ticket.is_open() {
            return Ok(());
        }
        let input = WorkerInputRecord {
            id: ids::key(&["worker-input", ticket_id, &trigger.id]),
            ticket_id: ticket_id.into(),
            event: "follow_up.context".into(),
            text: crate::prompts::assembler::request_text_from_payload(&trigger.payload)
                .unwrap_or_default()
                .into(),
            is_human: !trigger.is_bot,
            trigger_id: Some(trigger.id.clone()),
            at: trigger.received_at.to_rfc3339(),
            consumed_at: None,
        };
        self.repo.save_worker_input(&input).await?;
        if let Some(effects) = self.effects.get() {
            effects
                .enqueue(
                    "delivery",
                    &input.id,
                    serde_json::json!({"ticket_id":ticket_id, "input_id":input.id}),
                )
                .await
                .map_err(|e| e.to_string())?;
        }
        if input.is_human
            && ticket.active_attention.is_none()
            && self
                .repo
                .get_pending_ticket_approval(ticket_id)
                .await?
                .is_none()
        {
            let _ = self
                .resume_ticket(ticket_id, &ticket.mandate.source_id)
                .await?;
        }
        Ok(())
    }

    pub async fn run_pass(&self) -> Result<RunPassSummary, String> {
        let effects = match self.effects.get() {
            Some(effects) => effects,
            None => return Ok(RunPassSummary::default()),
        };
        let now = Utc::now().timestamp_millis();
        let mut summary = RunPassSummary::default();
        for kind in EFFECT_KINDS {
            let claimed = effects
                .claim(kind, EFFECTS_PER_KIND_PER_PASS, now)
                .await
                .map_err(|e| e.to_string())?;
            summary.claimed += claimed.len();
            for row in claimed {
                match self.execute_effect(effects, &row).await {
                    EffectExecution::Completed => summary.completed += 1,
                    EffectExecution::Deferred => summary.deferred += 1,
                    EffectExecution::Retried => {}
                }
            }
        }
        Ok(summary)
    }

    async fn execute_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        match row.kind.as_str() {
            "launch" => self.execute_launch_effect(effects, row).await,
            "reply" => self.execute_reply_effect(effects, row).await,
            "delivery" => self.execute_delivery_effect(effects, row).await,
            _ => self.defer_effect(effects, row).await,
        }
    }

    async fn execute_delivery_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        let Some(ticket_id) = row
            .payload
            .get("ticket_id")
            .and_then(serde_json::Value::as_str)
        else {
            return self.complete_effect(effects, row).await;
        };
        let Some(input_id) = row
            .payload
            .get("input_id")
            .and_then(serde_json::Value::as_str)
        else {
            return self.defer_effect(effects, row).await;
        };
        let ticket = match self.repo.get_ticket(ticket_id).await {
            Ok(Some(ticket)) if ticket.is_open() => ticket,
            Ok(_) => return self.complete_effect(effects, row).await,
            Err(error) => {
                return self
                    .fail_effect(effects, row, EffectError::Retry(error))
                    .await
            }
        };
        let input = match self.repo.get_worker_input(input_id).await {
            Ok(Some(input)) if input.consumed_at.is_none() && input.ticket_id == ticket_id => input,
            Ok(_) => return self.complete_effect(effects, row).await,
            Err(error) => {
                return self
                    .fail_effect(effects, row, EffectError::Retry(error))
                    .await
            }
        };
        let Some(executor) = self.executor.as_ref() else {
            return self.defer_effect(effects, row).await;
        };
        let assignment = match self.repo.get_active_assignment_for_ticket(ticket_id).await {
            Ok(Some(assignment)) => assignment,
            Ok(None) => return self.defer_effect(effects, row).await,
            Err(error) => {
                return self
                    .fail_effect(effects, row, EffectError::Retry(error))
                    .await
            }
        };
        match executor
            .deliver_worker_input(&ticket, &assignment, &input)
            .await
        {
            Ok(InputDelivery::Taken) => {
                if let Err(error) = self.repo.mark_worker_input_consumed(input_id).await {
                    return self
                        .fail_effect(effects, row, EffectError::Retry(error))
                        .await;
                }
                self.complete_effect(effects, row).await
            }
            Ok(InputDelivery::Queued | InputDelivery::Unavailable) => {
                self.defer_effect(effects, row).await
            }
            Err(error) => {
                self.fail_effect(effects, row, EffectError::Retry(error))
                    .await
            }
        }
    }

    async fn execute_launch_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        let ticket_id = row
            .payload
            .get("ticket_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if ticket_id.is_empty() {
            return self.complete_effect(effects, row).await;
        }
        let ticket = match self.repo.get_ticket(ticket_id).await {
            Ok(None) => return self.complete_effect(effects, row).await,
            Ok(Some(ticket)) if !ticket.is_open() => {
                return self.complete_effect(effects, row).await
            }
            Ok(Some(ticket)) => ticket,
            Err(err) => {
                return self
                    .fail_effect(effects, row, EffectError::Retry(err))
                    .await
            }
        };

        match self.repo.get_active_assignment_for_ticket(ticket_id).await {
            Ok(Some(_)) => return self.complete_effect(effects, row).await,
            Ok(None) => {}
            Err(err) => {
                return self
                    .fail_effect(effects, row, EffectError::Retry(err))
                    .await
            }
        }

        if ticket.stage.is_waiting_for_person() {
            return self.defer_effect(effects, row).await;
        }
        match self.repo.get_pending_ticket_approval(ticket_id).await {
            Ok(Some(_)) => return self.defer_effect(effects, row).await,
            Ok(None) => {}
            Err(error) => {
                return self
                    .fail_effect(effects, row, EffectError::Retry(error))
                    .await
            }
        }

        if self
            .executor
            .as_ref()
            .is_some_and(|executor| !executor.is_ready())
        {
            return self
                .fail_effect(effects, row, EffectError::Later(2_000))
                .await;
        }
        if !self.slots.try_acquire_slot(ticket_id, false).await {
            return self
                .fail_effect(effects, row, EffectError::Later(2_000))
                .await;
        }
        match self.launch_assignment(ticket_id).await {
            Ok(_) => self.complete_effect(effects, row).await,
            Err(err) => {
                self.fail_effect(effects, row, EffectError::Retry(err))
                    .await
            }
        }
    }

    async fn execute_reply_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        let Some(outbox) = self.outbox.get() else {
            warn!(key = %row.key, "reply effect claimed but no outbox is wired; deferring");
            return self.defer_effect(effects, row).await;
        };
        match outbox.get_receipt(&row.key).await {
            Ok(None) => {
                self.complete_effect(effects, row).await
            }
            Ok(Some(receipt)) => match receipt.status {
                ReceiptStatus::Pending => {
                    info!(
                        receipt_id = %receipt.id,
                        "pending receipt awaits the host delivery worker; deferring"
                    );
                    self.defer_effect(effects, row).await
                }
                ReceiptStatus::Sent | ReceiptStatus::Dropped | ReceiptStatus::Withdrawn => {
                    self.complete_effect(effects, row).await
                }
            },
            Err(err) => {
                self.fail_effect(effects, row, EffectError::Retry(err))
                    .await
            }
        }
    }

    async fn complete_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        match effects.complete(&row.key, row.generation).await {
            Ok(true) => EffectExecution::Completed,
            Ok(false) => EffectExecution::Retried,
            Err(err) => {
                warn!(key = %row.key, %err, "failed to complete effect");
                EffectExecution::Retried
            }
        }
    }

    async fn defer_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        match effects
            .fail(
                &row.key,
                row.generation,
                &EffectError::Later(HOST_HANDLER_RETRY_MS),
                Utc::now().timestamp_millis(),
                DEFAULT_BACKOFF,
            )
            .await
        {
            Ok(_) => EffectExecution::Deferred,
            Err(err) => {
                warn!(key = %row.key, %err, "failed to defer effect");
                EffectExecution::Deferred
            }
        }
    }

    async fn fail_effect(
        &self,
        effects: &Effects,
        row: &EffectRow,
        error: EffectError,
    ) -> EffectExecution {
        match effects
            .fail(
                &row.key,
                row.generation,
                &error,
                Utc::now().timestamp_millis(),
                DEFAULT_BACKOFF,
            )
            .await
        {
            Ok(_) => match error {
                EffectError::Later(_) => EffectExecution::Deferred,
                EffectError::Retry(_) => EffectExecution::Retried,
            },
            Err(err) => {
                warn!(key = %row.key, %err, "failed to record effect failure");
                EffectExecution::Retried
            }
        }
    }

    pub async fn run_pass_cycle(&self) {
        if self.reconcile_retrospective_projections().await.is_err() {
            warn!(
                "retrospective memory projection failed; durable pending records remain for retry"
            );
        }
        let expired = self.watchdog.reap_expired_jobs().await;
        for job in expired {
            self.cancel_worker(&job.ticket_id);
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

        if let Ok(tickets) = self.repo.list_open_tickets().await {
            for ticket in tickets {
                if ticket.stage == TicketStage::Queued {
                    if self.slots.try_acquire_slot(&ticket.id, false).await {
                        let _ = self.launch_assignment(&ticket.id).await;
                    }
                }
            }
        }

        if self.effects.get().is_some() {
            if let Err(err) = self.run_pass().await {
                warn!(%err, "durable effect pass failed");
            }
        }
    }

    pub fn pass_interval_secs(&self) -> u64 {
        if self.realtime_live.load(Ordering::Relaxed) {
            PASS_INTERVAL_LIVE_SECS
        } else {
            PASS_INTERVAL_FALLBACK_SECS
        }
    }

    pub fn realtime_live_flag(&self) -> Arc<AtomicBool> {
        self.realtime_live.clone()
    }

    /// The instance's shared live hubs. The pass-loop watcher and every SSE
    /// ticket stream consume the same hubs, so each table has one upstream
    /// LIVE SELECT per owner instead of one per consumer.
    pub fn realtime_hubs(&self) -> RealtimeHubs {
        self.realtime_hubs.clone()
    }

    pub fn request_pass(&self) {
        if self.push_pass_in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        let this = self.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move {
                    this.run_pass_cycle().await;
                    this.push_pass_in_flight.store(false, Ordering::Release);
                });
            }
            Err(_) => {
                this.push_pass_in_flight.store(false, Ordering::Release);
                warn!("superagent push pass wakeup fired outside a tokio runtime; ignored");
            }
        }
    }
}

impl SuperagentCoordinator {
    pub fn engine(&self) -> &Arc<phoenix_storage_surrealdb::SurrealEngine> {
        self.repo.engine()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::EffectState;
    use chrono::Utc;
    use phoenix_storage_surrealdb::SurrealEngine;
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Duration;

    async fn test_repo() -> SuperagentRepository {
        let engine = Arc::new(
            SurrealEngine::open_isolated()
                .await
                .expect("isolated surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine.clone());
        repo.initialize_schema().await.expect("superagent schema");
        crate::durable_store::DurableStore::new(engine)
            .apply_schema()
            .await
            .expect("durable spine schema");
        repo
    }

    async fn save_active_policy(
        repo: &SuperagentRepository,
        policy: &crate::domain::policy::Policy,
    ) {
        repo.save_policy(policy).await.expect("save policy");
        let _ = repo
            .engine()
            .execute("UPDATE superagent_policy SET is_active = true;")
            .await;
    }

    fn policy_for(
        mode: crate::domain::policy::AcceptMode,
        members: &[&str],
    ) -> crate::domain::policy::Policy {
        use std::collections::BTreeSet;
        let mut policy = crate::domain::policy::Policy::default();
        policy.accept_mode = mode;
        policy.allowed_members.insert(
            "github".into(),
            members
                .iter()
                .map(|m| (*m).to_string())
                .collect::<BTreeSet<String>>(),
        );
        policy
    }

    fn tempdirs() -> (tempfile::TempDir, tempfile::TempDir) {
        (
            tempfile::tempdir().expect("tempdir"),
            tempfile::tempdir().expect("tempdir"),
        )
    }

    fn explicit_mandate(requester: &str) -> crate::domain::policy::Mandate {
        crate::domain::policy::Mandate {
            policy_version: "test-v1".into(),
            strength: crate::domain::policy::AdmissionStrength::Explicit,
            authorized_scope: "explicit_request".into(),
            matched_rule_ids: vec![],
            requester_id: requester.into(),
            source_id: "github".into(),
        }
    }

    #[tokio::test]
    async fn effect_enqueue_on_accept_and_idempotent_pass() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let engine = repo.engine().clone();
        let store = crate::durable_store::DurableStore::new(engine);
        let effects = Effects::new(store);
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        )
        .with_effects(effects.clone());

        let thread = repo
            .get_or_create_thread("github", "issue:500", Some("Bug 500".into()))
            .await
            .expect("thread");
        let ticket_id = coordinator
            .accept_work(
                "trigger-1",
                "alice-0001",
                "Test work",
                explicit_mandate("alice"),
                &thread.id,
            )
            .await
            .expect("accept work");

        let key = ids::effect_key("launch", &ticket_id);
        let row = effects
            .store()
            .get_effect(&key)
            .await
            .expect("read effect")
            .expect("launch effect stored on accept");
        assert_eq!(row.kind, "launch");
        assert_eq!(row.state, EffectState::Pending);
        assert_eq!(row.payload["ticket_id"], json!(ticket_id));

        let summary = coordinator.run_pass().await.expect("run pass");
        assert_eq!(summary.claimed, 1);
        assert_eq!(summary.completed, 1);
        assert_eq!(summary.deferred, 0);
        let row = effects
            .store()
            .get_effect(&key)
            .await
            .expect("read effect")
            .expect("row exists");
        assert_eq!(row.state, EffectState::Done, "settled idempotently");

        let summary = coordinator.run_pass().await.expect("second pass");
        assert_eq!(summary.claimed, 0);
    }

    #[tokio::test]
    async fn launch_effect_recovers_an_unlaunched_ticket() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let engine = repo.engine().clone();
        let store = crate::durable_store::DurableStore::new(engine);
        let effects = Effects::new(store);
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        )
        .with_effects(effects.clone());

        let thread = repo
            .get_or_create_thread("github", "issue:501", None)
            .await
            .expect("thread");
        let ticket_id = coordinator
            .accept_work(
                "trigger-2",
                "bob-0002",
                "Recovered work",
                explicit_mandate("bob"),
                &thread.id,
            )
            .await
            .expect("accept work");

        let assignment = repo
            .get_active_assignment_for_ticket(&ticket_id)
            .await
            .expect("assignment lookup")
            .expect("direct launch created one");
        repo.end_assignment(&assignment.id, None)
            .await
            .expect("end assignment");
        coordinator.slots.release_slot(&ticket_id).await;

        let summary = coordinator.run_pass().await.expect("run pass");
        assert_eq!(summary.claimed, 1);
        assert_eq!(summary.completed, 1, "the handler launched the work");
        let resumed = repo
            .get_active_assignment_for_ticket(&ticket_id)
            .await
            .expect("assignment lookup")
            .expect("recovered assignment");
        assert_ne!(resumed.id, assignment.id, "a fresh assignment launched");
        let ticket = repo
            .get_ticket(&ticket_id)
            .await
            .expect("ticket")
            .expect("exists");
        assert_eq!(ticket.stage, TicketStage::Working);
    }

    #[tokio::test]
    async fn attention_question_enqueues_a_notice_effect() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let engine = repo.engine().clone();
        let store = crate::durable_store::DurableStore::new(engine);
        let effects = Effects::new(store);
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        )
        .with_effects(effects.clone());

        let thread = repo
            .get_or_create_thread("github", "issue:502", None)
            .await
            .expect("thread");
        let ticket_id = coordinator
            .accept_work(
                "trigger-3",
                "carol-0003",
                "Attention work",
                explicit_mandate("carol"),
                &thread.id,
            )
            .await
            .expect("accept work");

        coordinator
            .ask_human_attention(&ticket_id, "Which database?", vec!["surreal".into()])
            .await
            .expect("attention");

        let notice = effects
            .store()
            .select_pending_effects("notice", 10, None)
            .await
            .expect("pending notices");
        assert_eq!(notice.len(), 1);
        assert_eq!(
            notice[0].key,
            ids::effect_key(
                "notice",
                notice[0].payload["question_id"].as_str().expect("qid")
            ),
            "notice keyed by the question id"
        );

        let summary = coordinator.run_pass().await.expect("run pass");
        assert_eq!(summary.deferred, 1, "notice deferred without a failure");
        let after = effects
            .store()
            .select_pending_effects("notice", 10, None)
            .await
            .expect("pending notices");
        assert_eq!(after.len(), 1, "deferred rows stay pending");
        assert_eq!(after[0].attempts, 0, "Later never counts a failure");
    }

    #[tokio::test]
    async fn outbound_messages_are_receipted_deterministically() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let engine = repo.engine().clone();
        let store = crate::durable_store::DurableStore::new(engine);
        let effects = Effects::new(store.clone());
        let outbox = Outbox::new(store, effects.clone());
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        )
        .with_effects(effects.clone())
        .with_outbox(outbox.clone());

        let receipt_id = coordinator
            .send_outbound(
                "t1",
                "github:issue/7",
                "reply",
                "github",
                "reply",
                "msg:1",
                1,
            )
            .await
            .expect("send outbound");
        assert_eq!(
            receipt_id,
            ids::receipt_key("github", "reply", "msg:1"),
            "receipt ids are deterministic via crate::ids"
        );
        let again = coordinator
            .send_outbound(
                "t1",
                "github:issue/7",
                "reply",
                "github",
                "reply",
                "msg:1",
                2,
            )
            .await
            .expect("resend");
        assert_eq!(again, receipt_id);

        let receipt = outbox
            .get_receipt(&receipt_id)
            .await
            .expect("read")
            .expect("exists");
        assert_eq!(receipt.status, ReceiptStatus::Pending);
        assert_eq!(receipt.seq, 1, "the first writer's seq wins");

        let pending = effects
            .store()
            .select_pending_effects("reply", 10, None)
            .await
            .expect("pending replies");
        assert_eq!(pending.len(), 1, "re-sends never duplicate the effect");
        assert_eq!(pending[0].key, receipt_id);

        let summary = coordinator.run_pass().await.expect("run pass");
        assert_eq!(summary.claimed, 1);
        assert_eq!(
            summary.deferred, 1,
            "pending receipts await the host worker"
        );
        let pending = effects
            .store()
            .select_pending_effects("reply", 10, None)
            .await
            .expect("pending replies");
        assert_eq!(pending.len(), 1, "deferred rows stay pending");
        assert_eq!(pending[0].attempts, 0, "Later never counts a failure");

        let (work2, root2) = tempdirs();
        let bare = SuperagentCoordinator::new(
            repo.clone(),
            work2.path(),
            root2.path(),
            Arc::new(EvalEngine::default()),
        );
        assert!(
            bare.send_outbound("t1", "d", "reply", "github", "reply", "msg:2", 1)
                .await
                .is_err(),
            "no silent message loss without a receipted outbox"
        );
    }

    #[tokio::test]
    async fn resume_revalidates_the_mandate_against_the_current_policy() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        );
        save_active_policy(
            &repo,
            &policy_for(crate::domain::policy::AcceptMode::Auto, &["alice"]),
        )
        .await;

        let thread = repo
            .get_or_create_thread("github", "issue:503", None)
            .await
            .expect("thread");
        let ticket_id = coordinator
            .accept_work(
                "trigger-4",
                "alice-0004",
                "Resume work",
                explicit_mandate("alice"),
                &thread.id,
            )
            .await
            .expect("accept work");

        assert_eq!(
            coordinator
                .resume_ticket(&ticket_id, "github")
                .await
                .expect("resume"),
            ResumeOutcome::AlreadyRunning
        );

        let assignment = repo
            .get_active_assignment_for_ticket(&ticket_id)
            .await
            .expect("lookup")
            .expect("active");
        repo.end_assignment(&assignment.id, None)
            .await
            .expect("end");
        coordinator.slots.release_slot(&ticket_id).await;
        match coordinator
            .resume_ticket(&ticket_id, "github")
            .await
            .expect("resume")
        {
            ResumeOutcome::Resumed { assignment_id } => {
                assert!(!assignment_id.is_empty());
            }
            other => panic!("expected a resumed ticket, got {other:?}"),
        }

        let assignment = repo
            .get_active_assignment_for_ticket(&ticket_id)
            .await
            .expect("lookup")
            .expect("active");
        repo.end_assignment(&assignment.id, None)
            .await
            .expect("end");
        coordinator.slots.release_slot(&ticket_id).await;
        save_active_policy(
            &repo,
            &policy_for(crate::domain::policy::AcceptMode::Auto, &[]),
        )
        .await;
        assert_eq!(
            coordinator
                .resume_ticket(&ticket_id, "github")
                .await
                .expect("resume"),
            ResumeOutcome::Revoked {
                reason: RevocationReason::SenderUnlisted
            }
        );

        repo.end_ticket(&ticket_id, "stopped")
            .await
            .expect("end ticket");
        assert_eq!(
            coordinator
                .resume_ticket(&ticket_id, "github")
                .await
                .expect("resume"),
            ResumeOutcome::NotOpen
        );
        assert!(coordinator
            .resume_ticket("no-such-ticket", "github")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn process_event_gates_then_applies_the_accept_mode() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        );

        save_active_policy(
            &repo,
            &policy_for(crate::domain::policy::AcceptMode::Observe, &[]),
        )
        .await;
        let ticket = coordinator
            .process_event(
                "github",
                "issue:600",
                "evt:observe",
                "bob",
                "Bob Unlisted",
                false,
                true,
                json!({ "comment": "please fix this" }),
                None,
            )
            .await
            .expect("process event");
        assert!(ticket.is_none(), "observe mode never accepts");

        save_active_policy(
            &repo,
            &policy_for(crate::domain::policy::AcceptMode::Off, &["alice"]),
        )
        .await;
        let ticket = coordinator
            .process_event(
                "github",
                "issue:601",
                "evt:off",
                "bob",
                "Bob Unlisted",
                false,
                true,
                json!({ "comment": "please fix this" }),
                None,
            )
            .await
            .expect("process event");
        assert!(ticket.is_none(), "off mode ignores inferred candidates");

        let ticket = coordinator
            .process_event(
                "github",
                "issue:602",
                "evt:explicit",
                "alice",
                "Alice Listed",
                false,
                true,
                json!({ "comment": "please fix this" }),
                None,
            )
            .await
            .expect("process event");
        assert!(ticket.is_some(), "explicit accepts in every mode");

        let ticket = coordinator
            .process_event(
                "github",
                "issue:603",
                "evt:refused",
                "bob",
                "Bob Unlisted",
                false,
                false,
                json!({ "comment": "nothing addressed" }),
                None,
            )
            .await
            .expect("process event");
        assert!(ticket.is_none(), "not-admitted triggers are filtered");
    }

    #[tokio::test]
    async fn builders_apply_the_config_values() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        )
        .with_max_workers(0)
        .with_eval_timeout_ms(5_000)
        .with_policy_max_capabilities(Capabilities {
            max_turns: 25,
            ..Capabilities::default()
        });

        assert_eq!(
            coordinator.slots().max_workers(),
            1,
            "0 clamps to the floor"
        );
        assert_eq!(coordinator.eval_timeout_ms(), 5_000);
        assert_eq!(
            coordinator.max_workers(),
            0,
            "the raw config value is carried"
        );

        let coordinator = coordinator.clone().with_max_workers(99);
        assert_eq!(
            coordinator.slots().max_workers(),
            16,
            "99 clamps to the ceiling"
        );

        assert_eq!(
            coordinator.policy_max_capabilities.max_turns, 25,
            "the policy maximum rides with the coordinator"
        );
        assert!(
            coordinator.effects().is_none(),
            "no durable queue by default"
        );
        assert!(coordinator.outbox().is_none(), "no outbox by default");
    }

    #[tokio::test]
    async fn run_pass_on_an_empty_queue_is_a_fast_noop() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let engine = repo.engine().clone();
        let store = crate::durable_store::DurableStore::new(engine);
        let effects = Effects::new(store);
        let coordinator = SuperagentCoordinator::new(
            repo,
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        )
        .with_effects(effects);
        let summary = tokio::time::timeout(Duration::from_secs(5), coordinator.run_pass())
            .await
            .expect("pass completes")
            .expect("pass ok");
        assert_eq!(summary, RunPassSummary::default());
    }

    #[tokio::test]
    async fn attach_spine_wires_the_pass_cycle_to_the_real_queue() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let engine = repo.engine().clone();
        let store = crate::durable_store::DurableStore::new(engine);
        let effects = Effects::new(store.clone());
        let outbox = Outbox::new(store, effects.clone());
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        );
        assert!(coordinator.effects().is_none(), "no spine before attach");
        assert!(coordinator.outbox().is_none(), "no outbox before attach");

        coordinator
            .attach_spine(effects.clone(), outbox.clone())
            .expect("attach spine");
        assert!(coordinator.effects().is_some(), "spine attached");
        assert!(coordinator.outbox().is_some(), "outbox attached");

        coordinator
            .attach_spine(effects.clone(), outbox.clone())
            .expect("same-spine re-attach is idempotent");
        let other_engine = Arc::new(
            SurrealEngine::open_isolated()
                .await
                .expect("second engine open"),
        );
        let other_effects = Effects::new(crate::durable_store::DurableStore::new(other_engine));
        assert!(
            coordinator
                .attach_spine(other_effects, outbox.clone())
                .is_err(),
            "attaching a different spine must fail"
        );

        let thread = repo
            .get_or_create_thread("github", "issue:700", None)
            .await
            .expect("thread");
        let ticket_id = coordinator
            .accept_work(
                "trigger-7",
                "dave-0007",
                "Attached work",
                explicit_mandate("dave"),
                &thread.id,
            )
            .await
            .expect("accept work");
        let key = ids::effect_key("launch", &ticket_id);
        let row = effects
            .store()
            .get_effect(&key)
            .await
            .expect("read effect")
            .expect("launch effect stored through the attached queue");
        assert_eq!(row.state, EffectState::Pending);

        coordinator.run_pass_cycle().await;
        let row = effects
            .store()
            .get_effect(&key)
            .await
            .expect("read effect")
            .expect("row exists");
        assert_eq!(
            row.state,
            EffectState::Done,
            "the pass cycle drained the attached queue"
        );
        assert!(
            repo.get_active_assignment_for_ticket(&ticket_id)
                .await
                .expect("lookup")
                .is_some(),
            "the launch effect did the work"
        );
    }

    #[tokio::test]
    async fn observe_mode_persists_shadow_audits() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        );
        save_active_policy(
            &repo,
            &policy_for(crate::domain::policy::AcceptMode::Observe, &[]),
        )
        .await;

        let ticket = coordinator
            .process_event(
                "github",
                "issue:800",
                "evt:shadow",
                "bob",
                "Bob Unlisted",
                false,
                true,
                json!({ "comment": "please fix the flaky test" }),
                Some("Flaky 800".into()),
            )
            .await
            .expect("process event");
        assert!(ticket.is_none(), "observe mode never accepts");

        let audits = repo
            .list_shadow_audits(None, 10)
            .await
            .expect("list audits");
        assert_eq!(audits.len(), 1, "the would-accept audit was persisted");
        let audit = &audits[0];
        assert!(audit.would_accept);
        assert!(!audit.decision_id.is_empty());
        assert!(!audit.rule_id.is_empty());
        assert!(!audit.evaluated_at.is_empty());
        assert_eq!(
            audit.id,
            ids::key(&["shadow-audit", &audit.decision_id, &audit.rule_id]),
            "deterministic record id from (decision_id, rule_id)"
        );
        assert_eq!(audit.ticket_title.as_deref(), Some("Flaky 800"));
        assert_eq!(
            audit.scope_summary.as_deref(),
            Some(format!("rule:{}", audit.rule_id).as_str())
        );
    }

    #[tokio::test]
    async fn worker_launch_records_a_turn_level_cost_row() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        );
        let ledger = coordinator.cost_ledger();

        let thread = repo
            .get_or_create_thread("github", "issue:900", None)
            .await
            .expect("thread");
        let ticket_id = coordinator
            .accept_work(
                "trigger-9",
                "erin-0009",
                "Costed work",
                explicit_mandate("erin"),
                &thread.id,
            )
            .await
            .expect("accept work");

        let rows = ledger.costs_for_ticket(&ticket_id).await.expect("rows");
        assert_eq!(rows.len(), 1, "one worker row for the launch");
        assert_eq!(rows[0].role, crate::cost_ledger::CostRole::Worker);
        assert_eq!(rows[0].ticket_id, ticket_id);
        assert_eq!(rows[0].input_tokens, 0, "turn-level seam: no usage yet");
        assert_eq!(
            rows[0].id,
            crate::cost_ledger::CostLedger::record_id(
                &ticket_id,
                crate::cost_ledger::CostRole::Worker,
                &rows[0].request_id,
            ),
            "deterministic id from (ticket, role, request)"
        );

        coordinator
            .launch_assignment(&ticket_id)
            .await
            .expect("relaunch is idempotent");
        let rows = ledger.costs_for_ticket(&ticket_id).await.expect("rows");
        assert_eq!(rows.len(), 1, "no double count for the same assignment");
    }

    #[tokio::test]
    async fn the_ladder_degrades_to_selfrun_without_handles() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        );
        assert!(
            coordinator.delegation_handles().all_degraded(),
            "no handles by default"
        );

        let thread = repo
            .get_or_create_thread("github", "issue:901", None)
            .await
            .expect("thread");
        let wide_scope = "x".repeat(30_000);
        let mut mandate = explicit_mandate("frank");
        mandate.authorized_scope = wide_scope;
        let ticket_id = coordinator
            .accept_work("trigger-10", "frank-0010", "Wide work", mandate, &thread.id)
            .await
            .expect("accept work");

        assert!(
            repo.get_active_assignment_for_ticket(&ticket_id)
                .await
                .expect("lookup")
                .is_some(),
            "the coordinator self-ran the ticket (historical behavior)"
        );
    }

    #[tokio::test]
    async fn the_ladder_delegates_a_wide_ticket_through_the_wired_handle() {
        let repo = test_repo().await;
        let (work, root) = tempdirs();
        let store = Arc::new(phoenix_subagents::InMemorySubagentStore::new());
        let runtime = phoenix_subagents::SubagentRuntime::new(
            phoenix_subagents::SubagentsConfig::default(),
            store.clone(),
            Arc::new(phoenix_subagents::InMemoryEventSink::new(256)),
            Arc::new(phoenix_subagents::ClosureExecutor::new("fake", |ctx| {
                Box::pin(async move {
                    Ok(phoenix_subagents::ChildResult::simple(
                        &ctx.run_id,
                        "fake child done",
                    ))
                })
            })),
        )
        .expect("fake subagent runtime");
        let coordinator = SuperagentCoordinator::new(
            repo.clone(),
            work.path(),
            root.path(),
            Arc::new(EvalEngine::default()),
        )
        .with_delegation_handles(
            crate::delegation::DelegationHandles::new().with_subagents(runtime),
        );

        let thread = repo
            .get_or_create_thread("github", "issue:902", None)
            .await
            .expect("thread");
        let wide_scope = "y".repeat(30_000);
        let mut mandate = explicit_mandate("gina");
        mandate.authorized_scope = wide_scope;
        let ticket_id = coordinator
            .accept_work(
                "trigger-11",
                "gina-0011",
                "Delegated work",
                mandate,
                &thread.id,
            )
            .await
            .expect("accept work");

        assert!(
            repo.get_active_assignment_for_ticket(&ticket_id)
                .await
                .expect("lookup")
                .is_none(),
            "no local assignment: the rung owns the run (V1 boundary)"
        );
        let ticket = repo
            .get_ticket(&ticket_id)
            .await
            .expect("ticket")
            .expect("exists");
        assert_eq!(ticket.stage, TicketStage::Working, "the work is not lost");

        use phoenix_subagents::SubagentRunStore;
        let runs = store
            .list_by_owner(
                &phoenix_subagents::SubagentsConfig::default().default_owner,
                10,
            )
            .await
            .expect("store read");
        assert_eq!(runs.len(), 1, "one bounded child run was created");
        assert_eq!(
            runs[0].metadata.get("group").and_then(|v| v.as_str()),
            Some(format!("superagent:{ticket_id}").as_str()),
            "the child's fan-out group carries the ticket correlation"
        );
        assert_eq!(
            runs[0]
                .spawn_request
                .as_ref()
                .expect("verbatim request")
                .metadata
                .get("ticket_id")
                .and_then(|v| v.as_str()),
            Some(ticket_id.as_str()),
            "the request metadata carries the ticket id"
        );
    }
}

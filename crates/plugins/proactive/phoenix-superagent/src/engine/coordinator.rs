//! Single-Writer Superagent Coordinator and Pass Loop Engine.
//!
//! Wave-2 (plan §5.C C1+C2, §5.A A4): post-decision work is **stored first,
//! executed after commit**. Wherever the coordinator performs a post-decision
//! action it now also records a durable effect row through
//! [`crate::effects::Effects::enqueue`] (`launch`, `notice`, `reply`, `relay`,
//! `delivery`), and outbound messages get durable receipts through
//! [`crate::receipts::Outbox::send`] with deterministic ids from
//! [`crate::ids`]. The durable handles are **optional** (`with_effects` /
//! `with_outbox` builders): without them the coordinator behaves exactly as
//! before, so host construction sites stay unchanged.
//!
//! [`SuperagentCoordinator::run_pass`] claims due effects (ordered kinds
//! `relay`/`notice`/`reply` are single-flighted by the effect queue itself)
//! and executes the handlers the engine owns today:
//!
//! * `launch` — the real handler: re-acquires a slot and launches the
//!   assignment (crash recovery for an accept that died between the stored
//!   effect and the direct launch); a ticket that already has an active
//!   assignment, is gone, or has ended settles the row idempotently.
//! * `reply` — consults the outbox receipt: terminal receipts complete the
//!   row (never re-deliver); a pending receipt is **deferred** (`Later`, no
//!   failure counted) because the coordinator owns no channel transport —
//!   sending and `mark_sent` remain for the host's delivery worker.
//! * `notice` / `relay` / `delivery` — no in-engine handler yet; deferred
//!   (`Later`) so a host-configured worker can claim them without the rows
//!   rotting into failures.
//!
//! [`SuperagentCoordinator::resume_ticket`] is the §5.A A4 resume path: a
//! human message resumes work on a live thread only after
//! [`crate::policy::revalidate`] holds against the current policy.
//!
//! **Spine activation (A7).** The spine handles are set-once
//! interior-mutable fields: `with_effects` / `with_outbox` wire them at
//! construction (host composition), and [`SuperagentCoordinator::attach_spine`]
//! wires them after activation when the plugin builds them itself over the
//! shared engine. Attaching the same spine twice is idempotent; attaching a
//! different spine (a different underlying store) is refused. Once attached,
//! the periodic [`SuperagentCoordinator::run_pass_cycle`] drains the real
//! durable queue — no host composition change is required.
//!
//! **A5 shadow persistence.** The observe path persists every would-accept
//! audit as a `superagent_shadow_audit` row
//! ([`SuperagentRepository::save_shadow_audit`]); a persistence failure logs
//! and never fails the decision.
//!
//! **A7 approval delivery.** [`SuperagentCoordinator::request_approval`]
//! stores the durable pending approval, and
//! [`SuperagentCoordinator::deliver_input`] records the granted input as a
//! `delivery` effect (stored first, §5.C C1) and resumes the work when no
//! assignment is active.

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
use crate::receipts::{Outbox, OutboxReceipt, ReceiptStatus};
use crate::slots::{MAX_WORKERS_CEILING, MIN_WORKERS};
use crate::storage::repository::TicketApproval;
use crate::storage::repository::{DecisionRecord, TicketAuthorityRecord, WorkerInputRecord};
use crate::storage::SuperagentRepository;

/// The effect kinds the coordinator enqueues and drains (plan §5.C C1).
/// `relay`, `notice`, and `reply` are ordered kinds in the durable queue
/// ([`crate::effects::ORDERED_KINDS`]); `launch` and `delivery` process
/// independently.
pub const EFFECT_KINDS: &[&str] = &["launch", "delivery", "relay", "notice", "reply"];

/// How many due effects of one kind a single pass claims at most.
const EFFECTS_PER_KIND_PER_PASS: usize = 16;

/// Deferral window for effects with no in-engine handler (`Later` does not
/// count a failure — the row stays pending for a host-configured worker).
const HOST_HANDLER_RETRY_MS: i64 = 60_000;

/// The pass loop's fallback tick when no realtime watcher is live: the
/// historical 2-second cycle. Unchanged behavior whenever the watcher is not
/// attached (U3 realtime, plan §4 Play 3).
pub const PASS_INTERVAL_FALLBACK_SECS: u64 = 2;

/// The pass loop's tick while a realtime watcher delivers push wakeups
/// (plan §4 Play 3: the loop "stays as the safety net (slowed to 30 s)").
pub const PASS_INTERVAL_LIVE_SECS: u64 = 30;

/// Whether two spine handles wrap the same underlying store (the shared
/// engine is the spine identity — `attach_spine` idempotence check).
fn same_spine_store(a: &DurableStore, b: &DurableStore) -> bool {
    Arc::ptr_eq(a.engine(), b.engine()) && a.scope() == b.scope()
}

#[async_trait::async_trait]
pub trait AssignmentExecutor: Send + Sync {
    fn is_ready(&self) -> bool {
        true
    }

    /// Production adapters require verified Git isolation instead of the
    /// historical standalone-directory compatibility preparation path.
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

    /// Context-capable adapters receive the original request on EVERY worker
    /// role. Old implementations still compile, but cannot silently claim to
    /// have executed a source request they were never given.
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

/// What one claimed effect did in a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EffectExecution {
    /// The effect's work is done (or provably moot): the row is settled.
    Completed,
    /// The effect was deferred without counting a failure (`Later`).
    Deferred,
    /// The attempt failed retryably: the row is pending again with backoff
    /// (counted in `claimed` but neither completed nor deferred).
    Retried,
}

/// The outcome of resuming a ticket on a live thread (§5.A A4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeOutcome {
    /// Revalidation held; the assignment (re)launched.
    Resumed {
        /// The fresh assignment id.
        assignment_id: String,
    },
    /// Revalidation held but no slot was available (even the human-priority
    /// lane); the ticket is parked back in `queued`.
    Queued,
    /// The mandate was revoked; the work is NOT resumed and the person is
    /// notified instead (a policy change never cancels live work).
    Revoked {
        /// Why the mandate no longer holds.
        reason: RevocationReason,
    },
    /// The ticket has ended; nothing to resume.
    NotOpen,
    /// The ticket already has an active assignment.
    AlreadyRunning,
}

/// What a single [`SuperagentCoordinator::run_pass`] drained.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunPassSummary {
    /// Effect rows claimed across all kinds.
    pub claimed: usize,
    /// Rows settled as done (work executed or provably moot).
    pub completed: usize,
    /// Rows deferred without a failure (`Later`) — host handlers pending.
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
    /// Durable effect queue (plan §5.C C1). Unset → no durable record is
    /// written and post-decision work runs directly, as before. Set-once
    /// interior-mutable: `with_effects` (construction) or `attach_spine`
    /// (activation) wires it without any host composition change.
    effects: Arc<OnceLock<Effects>>,
    /// Durable outbox with receipts (plan §5.C C2). Unset → outbound
    /// messages are not receipted; `send_outbound` reports the gap. Same
    /// set-once semantics as the effect queue.
    outbox: Arc<OnceLock<Outbox>>,
    /// Attaching the pair is atomic with respect to other attach calls. The
    /// shared cells also make attachment visible to coordinator clones made
    /// before activation (e.g. executor/task adapters).
    spine_attach: Arc<Mutex<()>>,
    prompts: Arc<OnceLock<PromptAssembler>>,
    /// Policy-maximum capabilities every accepted mandate is clamped against
    /// (§5.A A6, config `policy_max_capabilities`).
    policy_max_capabilities: Capabilities,
    /// Configured worker maximum (config `max_workers`, plan §5.B B4 default
    /// 3, bounds 1–16). Consumed by [`SuperagentCoordinator::with_max_workers`].
    max_workers: usize,
    /// Eval deadline budget in milliseconds (§5.C C4, config
    /// `eval_timeout_ms`). The deadline starts when the candidate reaches the
    /// router session; the router session host reads this via
    /// [`SuperagentCoordinator::eval_timeout_ms`].
    eval_timeout_ms: i64,
    /// E5 delegation-ladder handles (plan §5.E E5). Every rung's handle
    /// defaults to absent: without them the planner still runs but every rung
    /// degrades to SelfRun with a documented log, so existing construction
    /// sites compile and behave unchanged.
    delegation: crate::delegation::DelegationHandles,
    /// U3 realtime (plan §4 Play 3): flipped by a live
    /// [`crate::realtime::RealtimeWatcher`] (via `with_live_flag`, so the
    /// watcher and this flag are one cell) to stretch the pass loop's
    /// fallback tick from [`PASS_INTERVAL_FALLBACK_SECS`] to
    /// [`PASS_INTERVAL_LIVE_SECS`]. Default `false` — unchanged 2s behavior
    /// whenever no watcher is attached.
    realtime_live: Arc<AtomicBool>,
    /// Coalescing flag for push wakeups: at most one push-triggered pass in
    /// flight at a time (see [`SuperagentCoordinator::request_pass`]).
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

    /// Restart recovery is oldest-first. No live process assignment is touched;
    /// the caller must invoke this before admission starts on a fresh host.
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

    /// Build the context at the runtime boundary from immutable durable
    /// inputs, not a router-created title. Missing recall is not authority.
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

    /// Wire the durable effect queue (plan §5.C C1). Additive builder; without
    /// it the coordinator stays a direct executor. Set-once: if the spine was
    /// already attached the existing queue is kept.
    pub fn with_effects(self, effects: Effects) -> Self {
        let _ = self.effects.set(effects);
        self
    }

    /// Wire the durable outbox with receipts (plan §5.C C2). Additive builder.
    /// Set-once: if the spine was already attached the existing outbox is
    /// kept.
    pub fn with_outbox(self, outbox: Outbox) -> Self {
        let _ = self.outbox.set(outbox);
        self
    }

    /// Attach the durable spine (effect queue + outbox, §5.C C1+C2) after
    /// activation built it over the shared engine (A7 spine activation). This
    /// is the activation path for hosts that never call `with_effects` /
    /// `with_outbox`: once attached, the periodic `run_pass_cycle` drains the
    /// real durable queue.
    ///
    /// Idempotent when the handles wrap the same underlying store; an error
    /// when a different spine (different store) was already attached.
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
        // Validate BOTH existing handles before publishing either. A failed
        // reattachment must not leave a half-attached or mixed-engine spine.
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

    /// Set the policy-maximum capability ceiling accepted mandates are
    /// clamped against (§5.A A6; config `policy_max_capabilities`).
    pub fn with_policy_max_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.policy_max_capabilities = capabilities;
        self
    }

    /// Apply config `max_workers` (plan §5.B B4: default 3, bounds 1–16).
    /// Rebuilds the slot manager over the single slot semantics with the
    /// clamped value; call before activation.
    pub fn with_max_workers(mut self, max_workers: usize) -> Self {
        self.max_workers = max_workers;
        self.slots = Arc::new(SlotManager::new(
            max_workers.clamp(MIN_WORKERS, MAX_WORKERS_CEILING),
            RESERVED_HUMAN_SLOT_COUNT,
        ));
        self
    }

    /// Apply config `eval_timeout_ms` (§5.C C4). Additive builder.
    pub fn with_eval_timeout_ms(mut self, eval_timeout_ms: i64) -> Self {
        self.eval_timeout_ms = eval_timeout_ms;
        self
    }

    /// Wire the E5 delegation-ladder handles (plan §5.E E5). Additive builder;
    /// without it every rung degrades to [`DelegationExecution::SelfRun`] and
    /// launches behave exactly as before. Hosts construct the rungs they have
    /// (a `phoenix-subagents` runtime, swarm store + config, a workforce
    /// council registry) via the handle builders.
    pub fn with_delegation_handles(
        mut self,
        handles: crate::delegation::DelegationHandles,
    ) -> Self {
        self.delegation = handles;
        self
    }

    /// The wired E5 delegation handles (absent rungs degrade to SelfRun).
    pub fn delegation_handles(&self) -> &crate::delegation::DelegationHandles {
        &self.delegation
    }

    /// The E1 cost ledger over this coordinator's repository (plan §5.E E1:
    /// per-ticket / per-role / per-day model cost). Host adapters record
    /// `router`-role rows through it; the eval engine's assessor rows persist
    /// via [`crate::cost_ledger::CostLedgerObserver`] and worker rows
    /// are written by the launch path.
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

    /// The configured (not clamped) `max_workers` config value.
    pub fn max_workers(&self) -> usize {
        self.max_workers
    }

    /// The eval deadline budget in milliseconds (§5.C C4).
    pub fn eval_timeout_ms(&self) -> i64 {
        self.eval_timeout_ms
    }

    /// The durable effect queue, when wired.
    pub fn effects(&self) -> Option<&Effects> {
        self.effects.get()
    }

    /// The durable outbox, when wired.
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

    /// Re-route an existing trigger using its stored actor/source and the
    /// current gate and policy. No tool argument can grant explicit strength.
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

    /// Apply a router's validated semantic verdict WITHOUT letting the model
    /// choose its admission strength or accept mode. The current stored gate
    /// remains the authority; observe/off rules cannot create work.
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

    /// Primary event entry point for all sources (GitHub, Feishu, Webhooks, A2A).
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
            // Refused at the front door: filtered with its stable gate code.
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
            // Gated flow (§5.A): the admission strength rides with the trigger.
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
                        // §5.A A5: nothing accepted; the would-accept audit is
                        // the record. Persist it for the panel's
                        // would-have-done feed and the per-rule promotion
                        // card; a persistence failure logs and never fails
                        // the decision.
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
                            // No ticket exists in observe mode; the thread
                            // title (or the would-be title) is the display
                            // summary, and the scope is the matched rule.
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
            // Legacy pre-gate outcome, kept for backward compatibility with
            // older callers of `ingest`: the eval engine's own gate decides.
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

    /// Accepts authorized work, creates isolated worktree, subscribes to
    /// thread, and creates ticket. The launch is **stored first** (§5.C C1):
    /// when the durable effect queue is wired, a `launch` effect row is
    /// enqueued before any slot attempt, so a crash between accept and launch
    /// is recovered by [`SuperagentCoordinator::run_pass`].
    pub async fn accept_work(
        &self,
        origin_trigger_id: &str,
        short_slug: &str,
        title: &str,
        mandate: crate::domain::policy::Mandate,
        thread_id: &str,
    ) -> Result<String, String> {
        // Compatibility API: a pre-capability mandate receives no ambient
        // rights. Typed callers use accept_mandated_work with clamped grants.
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

        // 1. Prepare isolated worktree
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

        // 2. Create Ticket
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

        // 3. Subscribe ticket to originating thread
        self.repo
            .add_subscription(&ticket_id, thread_id, false)
            .await?;

        // 4. Stored-first launch record (§5.C C1). The row's key is the
        //    deterministic effect key of the ticket id, so re-accepting the
        //    same ticket coalesces instead of duplicating.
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

        // 5. Try slot allocation and launch assignment
        let has_slot = self.slots.try_acquire_slot(&ticket_id, false).await;
        if has_slot {
            self.launch_assignment(&ticket_id).await?;
        }

        Ok(ticket_id)
    }

    /// The E5 ladder consultation for a ticket about to launch: plan from the
    /// ticket's scope and budget state, then execute through the wired
    /// handles. Purely additive — without handles every rung degrades. The
    /// durable per-ticket delegation marker (stored by the delegated path)
    /// makes repeat consultations idempotent.
    async fn consult_delegation_ladder(
        &self,
        ticket: &Ticket,
    ) -> crate::delegation::DelegationExecution {
        // Idempotency: the direct launch, the crash-recovery launch effect,
        // and a person's resume all consult the same planner. A marker row
        // (deterministic per-ticket effect key, carrying the delegated run
        // id) means the ticket was already handed to a rung — never spawn a
        // second child run.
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

    /// The delegation planner's budget inputs for a ticket: the remaining
    /// budget as a percent (0–100) and the model turns already used. Derived
    /// from the canonical runtime read model when the host wired one, capped
    /// by the ticket's stored authority; without either, the defaults (full
    /// budget, zero turns) keep the planner's self-run lane open — the
    /// historical behavior.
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

    /// Launches an execution assignment for a ticket.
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

        // E5 delegation ladder (plan §5.E E5): consult the planner before
        // self-running. Without wired handles every rung degrades to SelfRun
        // and the launch proceeds exactly as before — no behavior change for
        // existing callers. The delegated path is idempotent through the
        // durable per-ticket marker, so the crash-recovery launch effect and
        // a person's resume never spawn a second child run.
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
                // Durable per-ticket delegation marker (deterministic effect
                // key) recording the delegated run — the run state itself
                // lives in the rung's store (V1 boundary, no duplicate run
                // records). Deferral semantics match the other notices.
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
                // No local assignment holds a slot for a delegated run.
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

        // E1 cost ledger: one turn-level worker row per assignment (request
        // id = the assignment id, so a relaunched ticket is a new row but a
        // retried write of the same launch is not). Tokens are unknown at
        // this seam — the host executor's model layer reports real usage;
        // see the cost-ledger module docs. Accounting only: a failure logs.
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

    /// Handles a report from an active worker assignment.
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

        // If completed or blocked, release the worker slot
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

    /// Poses an attention question to a human, pausing the ticket. When the
    /// durable outbox is wired, the question is recorded as a receipted
    /// outbound notice first (§5.C C2, deterministic receipt id); otherwise a
    /// `notice` effect records the durable intent; without either handle the
    /// behavior is unchanged.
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

        // Release slot immediately while waiting for human
        self.slots.release_slot(ticket_id).await;
        info!(ticket_id = %ticket_id, question = %prompt, "posed structured attention question to human, freed slot");

        // Durable record of the outbound question (§5.C C2). The outbox is
        // the outbound-message path; the bare effect queue is the fallback
        // when no outbox is wired.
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

    /// Record an outbound message as a durable receipt and queue its delivery
    /// effect (§5.C C2). The receipt id is deterministic
    /// (`crate::ids::receipt_key(domain, kind, native_id)`), so re-sending the
    /// same logical message is first-writer-wins and never spams. Requires
    /// [`SuperagentCoordinator::with_outbox`]; without it this reports an
    /// error rather than silently dropping the message.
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

    /// Resume a ticket's work after a human message on its live thread
    /// (§5.A A4). The ticket's stored mandate is revalidated against the
    /// **current** policy first: only a holding mandate resumes; a revoked one
    /// notifies instead of resuming (a policy change never cancels live work —
    /// withdrawal is a person's stop).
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
            // Hosts without a stored source row keep resuming (mirrors
            // intake's default).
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
                // A person's message resumes the work: the wake maps to the
                // human-priority lane (plan §5.B B4 — people never queue
                // behind new work).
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

    /// Open a durable approval request on a ticket (§5.A A7): rights too
    /// dangerous for `auto` (merge, deploy, spend) wait for a person's
    /// durable decision instead of a chat question. The pending
    /// [`TicketApproval`] row (record id derived from the ticket id, so
    /// re-requesting coalesces) is what puts the ticket in the panel's
    /// `person/approval` stage — the stage is derived from this record, never
    /// stored on the ticket.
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

    /// Deliver a durable input to a ticket's worker (§5.C C1 `delivery`
    /// effect: stored first, claimed by the host delivery worker) and resume
    /// the work when no assignment is active (the human-priority lane, B4 —
    /// a person's decision never queues behind new work). This is the A7
    /// approve path: the granted input (e.g. `approved: <note>`) and the
    /// `capability.granted` fact ride the effect payload.
    pub async fn deliver_input(
        &self,
        ticket_id: &str,
        input: &str,
        event: &str,
    ) -> Result<(), String> {
        if input.trim().is_empty() || input.chars().count() > 4_000 {
            return Err("worker input must contain 1..=4000 characters".into());
        }
        // The ticket must exist; delivery to an ended ticket is moot.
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
            // Deterministic key: re-granting the same capability for the same
            // ticket coalesces onto one delivery row (done rows never
            // resurrect, so a re-grant after a delivered grant is a no-op).
            let key = ids::effect_key("delivery", &format!("{ticket_id}:{event}"));
            if let Err(err) = effects.enqueue("delivery", &key, payload).await {
                warn!(ticket_id = %ticket_id, %err, "failed to store the durable delivery effect");
                return Err(err.to_string());
            }
        }
        info!(ticket_id = %ticket_id, event = %event, "durable input stored for the worker");

        // Resume when nothing is running (mirrors the launch recovery
        // handler): an active assignment will observe the delivered input
        // through its session; a ticket between assignments gets a fresh one.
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
        } // Bots never wake ended work.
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
        // Context delivery does not mutate the mandate. Human wakes are
        // separate from bot/CI input and revalidate the existing authority.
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

    /// Drain due durable effects (plan §5.C C1): claim per kind (ordered kinds
    /// are single-flighted by the queue itself), execute the handler, settle
    /// or defer. A no-op when no effect queue is wired. Returns the summary of
    /// what this pass drained.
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

    /// Execute one claimed effect row under its lease generation.
    async fn execute_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        match row.kind.as_str() {
            "launch" => self.execute_launch_effect(effects, row).await,
            "reply" => self.execute_reply_effect(effects, row).await,
            "delivery" => self.execute_delivery_effect(effects, row).await,
            // `notice` / `relay` / `delivery`: the coordinator owns no channel
            // transport today. Defer without counting a failure so a
            // host-configured worker can pick the work up; the rows stay
            // pending instead of rotting into a health error.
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

    /// The `launch` handler — real work today: re-acquire a slot and launch
    /// the assignment. Crash recovery for an accept that died between storing
    /// the effect and the direct launch; idempotent when the direct launch
    /// already ran.
    async fn execute_launch_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        let ticket_id = row
            .payload
            .get("ticket_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if ticket_id.is_empty() {
            // Malformed payload: nothing recoverable; settle it.
            return self.complete_effect(effects, row).await;
        }
        let ticket = match self.repo.get_ticket(ticket_id).await {
            // Ticket gone or ended: the launch is moot; settle the row.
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

        // Idempotency: the direct launch may already have run.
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

        // Launches wait for a normal slot (never the human lane).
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

    /// The `reply` handler — consults the outbox receipt. Terminal receipts
    /// complete the row (never re-deliver). A pending receipt is deferred:
    /// the coordinator owns no channel transport, so the actual send,
    /// `mark_sent`, and failure accounting stay with the host's delivery
    /// worker (documented in the module docs).
    async fn execute_reply_effect(&self, effects: &Effects, row: &EffectRow) -> EffectExecution {
        let Some(outbox) = self.outbox.get() else {
            warn!(key = %row.key, "reply effect claimed but no outbox is wired; deferring");
            return self.defer_effect(effects, row).await;
        };
        match outbox.get_receipt(&row.key).await {
            Ok(None) => {
                // No receipt under this key: nothing to deliver.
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

    /// Runs the periodic evaluation and watchdog pass cycle. The activation
    /// loop drives it on [`SuperagentCoordinator::pass_interval_secs`] (2s
    /// fallback, 30s while a realtime watcher is live) and pushes it early
    /// through [`SuperagentCoordinator::request_pass`] on every LIVE SELECT
    /// change (U3 realtime, plan §4 Play 3).
    pub async fn run_pass_cycle(&self) {
        if self.reconcile_retrospective_projections().await.is_err() {
            warn!(
                "retrospective memory projection failed; durable pending records remain for retry"
            );
        }
        // 1. Reap watchdog background jobs exceeding 30 minutes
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

        // 3. Drain due durable effects (no-op without a wired effect queue).
        if self.effects.get().is_some() {
            if let Err(err) = self.run_pass().await {
                warn!(%err, "durable effect pass failed");
            }
        }
    }

    /// The pass-loop tick the activation loop should use *right now* (U3
    /// realtime, plan §4 Play 3): the historical 2-second fallback while no
    /// realtime watcher is live, 30 seconds once one is (the push wakeups
    /// make the tick a safety net). Reading it per iteration is what lets the
    /// loop stretch and shrink as the watcher's liveness flag changes.
    pub fn pass_interval_secs(&self) -> u64 {
        if self.realtime_live.load(Ordering::Relaxed) {
            PASS_INTERVAL_LIVE_SECS
        } else {
            PASS_INTERVAL_FALLBACK_SECS
        }
    }

    /// The liveness flag a [`crate::realtime::RealtimeWatcher`] owns and
    /// flips: the activation wiring passes it to the watcher with
    /// `with_live_flag`, so the pass loop (through
    /// [`SuperagentCoordinator::pass_interval_secs`]) and the watcher share
    /// one bit. Starts `false`.
    pub fn realtime_live_flag(&self) -> Arc<AtomicBool> {
        self.realtime_live.clone()
    }

    /// Push wakeup path (U3 Play 3): the realtime watcher's callback runs
    /// this pass now, exactly as the fallback tick would. Coalesces — while a
    /// push-triggered pass is in flight, further notifications do not stack
    /// concurrent cycles; anything the coalesced pass misses is picked up by
    /// the next tick or the next notification after it settles. No-op
    /// outside a tokio runtime (logged), so host threads cannot panic.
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

    /// In-memory SurrealDB repo with both the superagent schema and the
    /// durable-spine (effect/outbox receipt) schema applied.
    async fn test_repo() -> SuperagentRepository {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine.clone());
        repo.initialize_schema().await.expect("superagent schema");
        crate::durable_store::DurableStore::new(engine)
            .apply_schema()
            .await
            .expect("durable spine schema");
        repo
    }

    /// Save a policy AND make it active (save_policy leaves `is_active` to the
    /// schema default; the test activates it explicitly so the flow under
    /// test is deterministic either way).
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

    /// Accepting work stores a durable `launch` effect first (§5.C C1), and
    /// `run_pass` settles it idempotently because the direct launch already
    /// created the assignment.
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

        // Stored first: the launch effect row exists in pending state with a
        // deterministic key.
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

        // The direct launch already created the assignment, so the pass
        // settles the row idempotently.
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

        // The done row is never re-claimed.
        let summary = coordinator.run_pass().await.expect("second pass");
        assert_eq!(summary.claimed, 0);
    }

    /// The `launch` handler is crash recovery: with no active assignment it
    /// acquires a slot and launches for real.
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

        // Simulate a crash between the stored effect and the direct launch:
        // end the assignment the direct launch created.
        let assignment = repo
            .get_active_assignment_for_ticket(&ticket_id)
            .await
            .expect("assignment lookup")
            .expect("direct launch created one");
        repo.end_assignment(&assignment.id, None)
            .await
            .expect("end assignment");
        // Free the slot the direct launch held so the recovery can launch.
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

    /// An attention question stores a durable `notice` effect when only the
    /// effect queue is wired (the receipted path is the outbox's).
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

        // The launch effect (from the accept) and the notice effect are both
        // queued; the notice is keyed by the deterministic effect key.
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

        // run_pass defers the notice (no in-engine handler; host's job).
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

    /// Outbound messages get deterministic receipt ids and exactly one
    /// delivery effect; without an outbox the coordinator reports the gap.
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
        // Re-sending the same logical message is first-writer-wins.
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

        // Exactly one delivery effect (re-sends coalesce), keyed by the
        // receipt id; the pass defers it — the host worker owns the actual
        // transport.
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

        // Without an outbox, sending reports the gap instead of dropping.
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

    /// The resume path revalidates before resuming (§5.A A4): a delisted
    /// sender's explicit mandate is revoked; a listed sender resumes; ended
    /// tickets are not open.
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

        // A live assignment means nothing to resume.
        assert_eq!(
            coordinator
                .resume_ticket(&ticket_id, "github")
                .await
                .expect("resume"),
            ResumeOutcome::AlreadyRunning
        );

        // End the assignment and free the slot: the mandate still holds
        // (alice listed, source listening), so the work resumes.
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

        // De-listing the sender revokes an explicit addressed mandate: notify,
        // never resume (§5.A A4 — de-listing a sender revokes).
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

        // An ended ticket is not open; a missing ticket is an error.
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

    /// End-to-end gate→eval wiring through `process_event`: observe mode
    /// records a would-accept audit without creating a ticket, `off` ignores
    /// inferred candidates while explicit requests still accept, and
    /// unadmitted triggers are filtered with their gate code.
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

        // Observe mode: an unlisted sender's mention is an inferred candidate;
        // the assessment matches ("fix") and the would-accept audit is
        // recorded — no ticket, no work.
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

        // Off mode: inferred candidates ignore without assessment, but an
        // explicit (listed) request accepts in every mode (§5.A A5).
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

        // Unaddressed from an unlisted sender in the default settings is
        // refused at the front door (cell ignore → not_a_member).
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

    /// Builders apply config values: max workers clamp into the plan bounds,
    /// the eval timeout is carried, and the capability ceiling reaches the
    /// accepted mandates.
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

        // The ceiling reaches the eval layer through process_event's accept
        // path; here we pin the wiring points directly.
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

    /// Duration sanity for the pass loop: a pass over an empty queue returns
    /// promptly and claims nothing.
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

    /// Spine activation (A7): `attach_spine` wires the set-once handles after
    /// construction with no builder and no host change. Once attached, the
    /// pass cycle drains the real durable queue: an accept enqueues the
    /// `launch` effect through the attached queue and `run_pass_cycle`
    /// claims and completes it. Same-engine re-attach is idempotent; a
    /// different spine is refused.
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

        // Idempotent: re-attaching the same spine (same engine) is a no-op.
        coordinator
            .attach_spine(effects.clone(), outbox.clone())
            .expect("same-spine re-attach is idempotent");
        // A different spine (different engine) is refused.
        let other_engine = Arc::new(
            SurrealEngine::open_in_memory()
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

        // Accept work through the attached queue: the launch effect row is
        // stored (deterministic key), then the pass cycle drains it.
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

    /// A5 shadow persistence: the observe path stores the would-accept audit
    /// as a queryable `superagent_shadow_audit` row with a deterministic id;
    /// observe mode still accepts nothing.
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

    // ------------------------------------------------------------------
    // E1 cost ledger wiring
    // ------------------------------------------------------------------

    /// Every worker assignment launch records one turn-level cost row
    /// (request id = the assignment id; tokens zero at this seam), and a
    /// relaunch of the same ticket does not duplicate it.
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

        // The direct launch already created the assignment, so a resume that
        // finds it active adds no second row.
        coordinator
            .launch_assignment(&ticket_id)
            .await
            .expect("relaunch is idempotent");
        let rows = ledger.costs_for_ticket(&ticket_id).await.expect("rows");
        assert_eq!(rows.len(), 1, "no double count for the same assignment");
    }

    // ------------------------------------------------------------------
    // E5 delegation ladder wiring
    // ------------------------------------------------------------------

    /// Without wired handles (the default) the ladder consult is a no-op:
    /// the ticket self-runs exactly as before, with a local assignment.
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

    /// With a wired subagent handle, a wide-scope ticket delegates instead of
    /// self-running: the bounded child run is created in the rung's own
    /// store, no local assignment is created, and the ticket is Working.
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

        // Exactly one bounded child run, recorded in the subagent runtime's
        // own store with the ticket correlation (live or already completed —
        // the record persists either way).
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

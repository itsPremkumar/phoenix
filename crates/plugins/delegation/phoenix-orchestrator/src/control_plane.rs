//! End-to-end control plane wiring for the JCode-inspired feature set.
//!
//! [`ControlPlane`] is the orchestrator-side coordinator that binds the eight
//! durable repositories (plan evolution, assessment, scope, worktree, session
//! snapshots, provider diagnostics, run recovery, overnight runs) into the agent
//! runtime lifecycle. It is constructed once at server start with the
//! owner-scoped repository views, then drives:
//!
//! * a supervisor interval that enforces background/overnight run budgets and
//!   reconciles interrupted runs (run recovery), and
//! * lifecycle hooks the scheduler calls when a plan must evolve, a provider
//!   degrades, a scope must be enforced, or a session must be snapshotted.
//!
//! Every method fails closed when the relevant repository is absent, so the
//! control plane is a safe no-op on the SQLite compatibility path where the
//! JCode adapters are not bound.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::{
    AmbiguousOutcome, AssessmentIteration, AssessmentRepository, FailureClass,
    OvernightRunRepository, PlanChangeSet, PlanEvolutionRepository, PlanRevision,
    ProviderDiagnosticsRepository, RecoveryStatus, RunControlState, RunRecoveryRepository,
    ScopeGrant, ScopeRepository, SessionSnapshot, SessionSnapshotRepository, WorktreeRepository,
};
use tokio_util::sync::CancellationToken;

/// Summary of a single run-recovery reconciliation pass.
#[derive(Debug, Clone)]
pub struct ReconciliationSummary {
    /// The run that was reconciled.
    pub run_id: String,
    /// The recovery status observed/produced, if any recovery exists.
    pub recovery_status: Option<String>,
    /// Ambiguous tool outcomes still awaiting operator resolution.
    pub pending_ambiguous: i64,
    /// Ambiguous outcomes auto-reconciled this pass (always 0 here; the
    /// supervisor never auto-applies a crashed tool).
    pub reconciled: i64,
    /// Operator-facing note, e.g. when a stuck recovery was reset.
    pub note: Option<String>,
}

impl ReconciliationSummary {
    fn skipped(run_id: &str) -> Self {
        Self {
            run_id: run_id.to_string(),
            recovery_status: None,
            pending_ambiguous: 0,
            reconciled: 0,
            note: Some("run recovery repository unavailable".into()),
        }
    }
}

/// Owning-scope coordinator for the durable control-plane features.
#[derive(Clone)]
pub struct ControlPlane {
    owner_id: String,
    plan_evolution: Option<Arc<dyn PlanEvolutionRepository>>,
    assessments: Option<Arc<dyn AssessmentRepository>>,
    scopes: Option<Arc<dyn ScopeRepository>>,
    worktrees: Option<Arc<dyn WorktreeRepository>>,
    session_snapshots: Option<Arc<dyn SessionSnapshotRepository>>,
    provider_diagnostics: Option<Arc<dyn ProviderDiagnosticsRepository>>,
    run_recovery: Option<Arc<dyn RunRecoveryRepository>>,
    overnight_runs: Option<Arc<dyn OvernightRunRepository>>,
    /// Background/overnight run ids the supervisor must budget-enforce.
    managed_background_runs: Arc<Mutex<Vec<String>>>,
    /// Run ids the supervisor must reconcile on startup and each tick.
    managed_recoveries: Arc<Mutex<Vec<String>>>,
}

impl ControlPlane {
    /// Build an empty control plane bound to an owning scope. The owner id is
    /// recorded for auditing; repository views are assumed already owner-scoped
    /// by the caller (the SurrealDB engine binds them on open).
    pub fn new(owner_id: impl Into<String>) -> Self {
        Self {
            owner_id: owner_id.into(),
            plan_evolution: None,
            assessments: None,
            scopes: None,
            worktrees: None,
            session_snapshots: None,
            provider_diagnostics: None,
            run_recovery: None,
            overnight_runs: None,
            managed_background_runs: Arc::default(),
            managed_recoveries: Arc::default(),
        }
    }

    /// Bind the plan-evolution repository (owner-scoped). No-op when `None`.
    pub fn with_plan_evolution(mut self, repo: Option<Arc<dyn PlanEvolutionRepository>>) -> Self {
        self.plan_evolution = repo;
        self
    }

    /// Bind the assessment (hill-climbing) repository.
    pub fn with_assessments(mut self, repo: Option<Arc<dyn AssessmentRepository>>) -> Self {
        self.assessments = repo;
        self
    }

    /// Bind the scope/permission repository.
    pub fn with_scopes(mut self, repo: Option<Arc<dyn ScopeRepository>>) -> Self {
        self.scopes = repo;
        self
    }

    /// Bind the worktree/integration repository.
    pub fn with_worktrees(mut self, repo: Option<Arc<dyn WorktreeRepository>>) -> Self {
        self.worktrees = repo;
        self
    }

    /// Bind the session-snapshot repository.
    pub fn with_session_snapshots(
        mut self,
        repo: Option<Arc<dyn SessionSnapshotRepository>>,
    ) -> Self {
        self.session_snapshots = repo;
        self
    }

    /// Bind the provider-diagnostics/routing repository.
    pub fn with_provider_diagnostics(
        mut self,
        repo: Option<Arc<dyn ProviderDiagnosticsRepository>>,
    ) -> Self {
        self.provider_diagnostics = repo;
        self
    }

    /// Bind the run-recovery repository.
    pub fn with_run_recovery(mut self, repo: Option<Arc<dyn RunRecoveryRepository>>) -> Self {
        self.run_recovery = repo;
        self
    }

    /// Bind the overnight/background-run repository.
    pub fn with_overnight_runs(mut self, repo: Option<Arc<dyn OvernightRunRepository>>) -> Self {
        self.overnight_runs = repo;
        self
    }

    /// The owning scope this control plane is bound to.
    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }

    fn unavailable(repo: &str) -> PhoenixError {
        PhoenixError::Unavailable(format!("{repo} repository is not configured"))
    }

    // ---- Plan evolution (Area 1) -------------------------------------------

    /// Propose and immediately apply a plan change for a goal, validating that
    /// the resulting DAG stays acyclic. This is the hook the scheduler invokes
    /// when execution learns the plan must change mid-flight.
    pub async fn evolve_plan(&self, goal_id: &str, changes: PlanChangeSet) -> Result<PlanRevision> {
        let repo = self
            .plan_evolution
            .as_ref()
            .ok_or_else(|| Self::unavailable("plan_evolution"))?;
        if changes.is_empty() {
            return Err(PhoenixError::Invalid("plan change set is empty".into()));
        }
        let revision = repo.propose_revision(goal_id, None, &changes).await?;
        repo.apply_revision(&revision.record_id).await
    }

    // ---- Run recovery (Area 7) ---------------------------------------------

    /// Begin tracking recovery for a run so the supervisor reconciles it.
    pub fn track_recovery(&self, run_id: &str) {
        let mut recoveries = self
            .managed_recoveries
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !recoveries.contains(&run_id.to_string()) {
            recoveries.push(run_id.to_string());
        }
    }

    /// Reconcile a single interrupted run: reset a stuck `restoring` recovery to
    /// `pending` so work can resume, and report the count of ambiguous tool
    /// outcomes still awaiting operator resolution. Ambiguous outcomes are NOT
    /// auto-applied — re-running a crashed tool blindly (e.g. a side-effecting
    /// API call) is unsafe, so they stay pending for an explicit decision.
    pub async fn reconcile_run(&self, run_id: &str) -> Result<ReconciliationSummary> {
        let Some(repo) = &self.run_recovery else {
            return Ok(ReconciliationSummary::skipped(run_id));
        };
        let latest = repo.latest(run_id).await?;
        let (status, pending, note) = match latest {
            None => (None, 0i64, None),
            Some(recovery) => {
                let mut note = None;
                let mut status = recovery.status.clone();
                if status == RecoveryStatus::Restoring.as_str() {
                    let updated = repo
                        .set_status(
                            &recovery.record_id,
                            RecoveryStatus::Pending,
                            Some("reset stuck recovery on startup"),
                        )
                        .await?;
                    status = updated.status.clone();
                    note = Some("recovery was stuck in restoring; reset to pending".into());
                }
                let pending = repo.pending_ambiguous(run_id).await?.len() as i64;
                (Some(status), pending, note)
            }
        };
        Ok(ReconciliationSummary {
            run_id: run_id.to_string(),
            recovery_status: status,
            pending_ambiguous: pending,
            reconciled: 0,
            note,
        })
    }

    /// Explicitly resolve an ambiguous tool outcome. Operators opt in per
    /// outcome; the supervisor never calls this automatically.
    pub async fn resolve_ambiguous_outcome(
        &self,
        outcome_id: &str,
        resolution: &str,
    ) -> Result<AmbiguousOutcome> {
        let repo = self
            .run_recovery
            .as_ref()
            .ok_or_else(|| Self::unavailable("run_recovery"))?;
        if !phoenix_storage_surrealdb::run_recovery::is_valid_resolution(resolution) {
            return Err(PhoenixError::Invalid(format!(
                "resolution {resolution:?} must be applied|discarded"
            )));
        }
        repo.resolve_ambiguous(outcome_id, resolution).await
    }

    // ---- Overnight / background runs (Area 8) ------------------------------

    /// Begin tracking a background run so the supervisor enforces its budget.
    pub fn track_background_run(&self, background_run_id: &str) {
        let mut runs = self
            .managed_background_runs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !runs.contains(&background_run_id.to_string()) {
            runs.push(background_run_id.to_string());
        }
    }

    /// Enforce a background run's budgets; if a ceiling is breached the run is
    /// transitioned to the terminal state the repository computed and that state
    /// is returned. A breached run cannot keep consuming tokens or wall-clock
    /// time past the operator's configured limits.
    pub async fn enforce_overnight(
        &self,
        background_run_id: &str,
    ) -> Result<Option<RunControlState>> {
        let Some(repo) = &self.overnight_runs else {
            return Ok(None);
        };
        if let Some(terminal) = repo.enforce_budget(background_run_id).await? {
            repo.set_state(background_run_id, terminal).await?;
            return Ok(Some(terminal));
        }
        Ok(None)
    }

    // ---- Provider diagnostics & routing (Area 6) ----------------------------

    /// Record a provider/model observation (e.g. a failed call) for the health
    /// dashboard and downstream routing decisions.
    pub async fn record_provider_failure(
        &self,
        provider: &str,
        model: &str,
        failure_class: FailureClass,
        latency_ms: i64,
        attempt: i64,
        detail: Option<&str>,
    ) -> Result<()> {
        let repo = self
            .provider_diagnostics
            .as_ref()
            .ok_or_else(|| Self::unavailable("provider_diagnostics"))?;
        repo.record(
            provider,
            model,
            Some(failure_class),
            None,
            latency_ms,
            attempt,
            false,
            detail,
        )
        .await?;
        Ok(())
    }

    /// Choose the next provider for a capability after a failure, honouring the
    /// configured route order and the failure class (non-retryable classes
    /// return `None` so the caller stops rather than looping).
    pub async fn route_provider(
        &self,
        capability: &str,
        failed_provider: &str,
        failure_class: FailureClass,
    ) -> Result<Option<String>> {
        let repo = self
            .provider_diagnostics
            .as_ref()
            .ok_or_else(|| Self::unavailable("provider_diagnostics"))?;
        repo.next_provider(capability, failed_provider, failure_class)
            .await
    }

    // ---- Scope enforcement (Area 3) ----------------------------------------

    /// Enforce a requested path access against the scope's grants. Returns the
    /// matching grant, or a [`phoenix_storage_surrealdb::ScopeViolation`] error describing
    /// the denial. Tools route every read/write through this check.
    pub async fn check_path_access(
        &self,
        scope_id: &str,
        path: &str,
        access: &str,
    ) -> std::result::Result<ScopeGrant, phoenix_storage_surrealdb::ScopeViolation> {
        let repo =
            self.scopes
                .as_ref()
                .ok_or_else(|| phoenix_storage_surrealdb::ScopeViolation {
                    target: path.to_string(),
                    access: access.to_string(),
                    reason: "scope repository unavailable".into(),
                })?;
        repo.check_path(scope_id, path, access).await
    }

    // ---- Session snapshots (Area 5) ----------------------------------------

    /// Persist a resumable session snapshot (marks it current).
    pub async fn save_session_snapshot(
        &self,
        session_id: &str,
        goal_id: Option<&str>,
        state: &str,
    ) -> Result<SessionSnapshot> {
        let repo = self
            .session_snapshots
            .as_ref()
            .ok_or_else(|| Self::unavailable("session_snapshots"))?;
        repo.save_snapshot(
            session_id,
            goal_id,
            phoenix_storage_surrealdb::SNAPSHOT_FORMAT_VERSION,
            state,
        )
        .await
    }

    /// Load the current resume point for a session.
    pub async fn resume_session(&self, session_id: &str) -> Result<Option<SessionSnapshot>> {
        let repo = self
            .session_snapshots
            .as_ref()
            .ok_or_else(|| Self::unavailable("session_snapshots"))?;
        repo.current_snapshot(session_id).await
    }

    // ---- Assessment / hill climbing (Area 2) -------------------------------

    /// Record a hill-climbing iteration and converge the assessment automatically
    /// when the supplied stop rule fires. Keeps the assessment ledger and the
    /// free-function stop-rule evaluator in lockstep.
    pub async fn climb_assessment(
        &self,
        goal_id: &str,
        baseline: f64,
        target: f64,
        evidence: &str,
        action: &str,
        measured: f64,
        stop_rule: &str,
    ) -> Result<AssessmentIteration> {
        let repo = self
            .assessments
            .as_ref()
            .ok_or_else(|| Self::unavailable("assessments"))?;
        let iteration = repo
            .record_iteration(goal_id, baseline, target, evidence, action, measured)
            .await?;
        if phoenix_storage_surrealdb::assessment::evaluate_stop_rule(
            stop_rule,
            iteration.step,
            iteration.delta,
            measured,
            target,
        ) {
            let _ = repo.mark_converged(goal_id, Some("stop rule fired")).await;
        }
        Ok(iteration)
    }

    // ---- Worktrees (Area 4) ------------------------------------------------

    /// Provision an isolated worktree for a scope and begin tracking it.
    pub async fn provision_worktree(
        &self,
        scope_id: &str,
        base_branch: &str,
        branch: &str,
        path: &str,
        assignee: Option<&str>,
    ) -> Result<phoenix_storage_surrealdb::Worktree> {
        let repo = self
            .worktrees
            .as_ref()
            .ok_or_else(|| Self::unavailable("worktrees"))?;
        repo.provision(scope_id, base_branch, branch, path, assignee)
            .await
    }

    // ---- Supervisor ---------------------------------------------------------

    /// Run one supervisor pass over all tracked runs.
    pub async fn supervise_tick(&self) {
        let background_runs = self
            .managed_background_runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for background_run_id in background_runs {
            match self.enforce_overnight(&background_run_id).await {
                Ok(Some(state)) => tracing::warn!(
                    background_run_id,
                    state = state.as_str(),
                    "background run halted: budget breached"
                ),
                Ok(None) => {}
                Err(error) => tracing::warn!(
                    background_run_id,
                    %error,
                    "background run budget enforcement failed"
                ),
            }
        }

        let recoveries = self
            .managed_recoveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for run_id in recoveries {
            match self.reconcile_run(&run_id).await {
                Ok(summary) if summary.pending_ambiguous > 0 => tracing::info!(
                    run_id,
                    pending = summary.pending_ambiguous,
                    "run recovery has ambiguous outcomes awaiting operator resolution"
                ),
                Ok(_) => {}
                Err(error) => tracing::warn!(
                    run_id,
                    %error,
                    "run recovery reconciliation failed"
                ),
            }
        }
    }

    /// Spawn the long-running supervisor that periodically enforces budgets and
    /// reconciles interrupted runs until `shutdown` is cancelled.
    pub fn spawn_supervisor(
        self: Arc<Self>,
        interval: Duration,
        shutdown: CancellationToken,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            tracing::info!("control plane supervisor started");
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => {
                        tracing::info!("control plane supervisor shutting down");
                        break;
                    }
                    _ = ticker.tick() => {
                        self.supervise_tick().await;
                    }
                }
            }
        })
    }
}

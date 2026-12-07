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

#[derive(Debug, Clone)]
pub struct ReconciliationSummary {
    pub run_id: String,
    pub recovery_status: Option<String>,
    pub pending_ambiguous: i64,
    pub reconciled: i64,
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
    managed_background_runs: Arc<Mutex<Vec<String>>>,
    managed_recoveries: Arc<Mutex<Vec<String>>>,
}

impl ControlPlane {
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

    pub fn with_plan_evolution(mut self, repo: Option<Arc<dyn PlanEvolutionRepository>>) -> Self {
        self.plan_evolution = repo;
        self
    }

    pub fn with_assessments(mut self, repo: Option<Arc<dyn AssessmentRepository>>) -> Self {
        self.assessments = repo;
        self
    }

    pub fn with_scopes(mut self, repo: Option<Arc<dyn ScopeRepository>>) -> Self {
        self.scopes = repo;
        self
    }

    pub fn with_worktrees(mut self, repo: Option<Arc<dyn WorktreeRepository>>) -> Self {
        self.worktrees = repo;
        self
    }

    pub fn with_session_snapshots(
        mut self,
        repo: Option<Arc<dyn SessionSnapshotRepository>>,
    ) -> Self {
        self.session_snapshots = repo;
        self
    }

    pub fn with_provider_diagnostics(
        mut self,
        repo: Option<Arc<dyn ProviderDiagnosticsRepository>>,
    ) -> Self {
        self.provider_diagnostics = repo;
        self
    }

    pub fn with_run_recovery(mut self, repo: Option<Arc<dyn RunRecoveryRepository>>) -> Self {
        self.run_recovery = repo;
        self
    }

    pub fn with_overnight_runs(mut self, repo: Option<Arc<dyn OvernightRunRepository>>) -> Self {
        self.overnight_runs = repo;
        self
    }

    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }

    fn unavailable(repo: &str) -> PhoenixError {
        PhoenixError::Unavailable(format!("{repo} repository is not configured"))
    }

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

    pub fn track_recovery(&self, run_id: &str) {
        let mut recoveries = self
            .managed_recoveries
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !recoveries.contains(&run_id.to_string()) {
            recoveries.push(run_id.to_string());
        }
    }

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

    pub fn track_background_run(&self, background_run_id: &str) {
        let mut runs = self
            .managed_background_runs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !runs.contains(&background_run_id.to_string()) {
            runs.push(background_run_id.to_string());
        }
    }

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
        repo.record(phoenix_storage_surrealdb::ProviderDiagnosticEntry {
            provider,
            model,
            failure_class: Some(failure_class),
            status: None,
            latency_ms,
            attempt,
            recovered: false,
            detail,
        })
        .await?;
        Ok(())
    }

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

    pub async fn resume_session(&self, session_id: &str) -> Result<Option<SessionSnapshot>> {
        let repo = self
            .session_snapshots
            .as_ref()
            .ok_or_else(|| Self::unavailable("session_snapshots"))?;
        repo.current_snapshot(session_id).await
    }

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

// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use phoenix_core::PhoenixError;

impl Store {
    pub async fn insert_automation(
        &self,
        job: &crate::automations::AutomationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.automations.insert_automation(job).await
    }

    pub async fn update_automation(
        &self,
        job: &crate::automations::AutomationRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories.automations.update_automation(job).await
    }

    pub async fn get_automation(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationRow>> {
        self.repositories.automations.get_automation(id).await
    }

    pub async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRow>> {
        self.repositories
            .automations
            .list_automations(owner, include_disabled, limit)
            .await
    }

    pub async fn delete_automation(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.automations.delete_automation(id).await
    }

    pub async fn list_due_automations(
        &self,
        now: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRow>> {
        self.repositories
            .automations
            .list_due_automations(now, limit)
            .await
    }

    pub async fn claim_automation_occurrence(
        &self,
        request: crate::automations::AutomationClaimRequest<'_>,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationClaim>> {
        self.repositories
            .automations
            .claim_automation_occurrence(request)
            .await
    }

    pub async fn recover_automation_occurrences(
        &self,
        now: &str,
        older_than: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::ClaimedAutomationOccurrence>> {
        self.repositories
            .automations
            .recover_automation_occurrences(now, older_than, limit)
            .await
    }

    pub async fn renew_automation_occurrence(
        &self,
        run_id: &str,
        receipt_id: &str,
        fence: &str,
        now: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .renew_automation_occurrence(run_id, receipt_id, fence, now)
            .await
    }

    pub async fn complete_automation_occurrence(
        &self,
        completion: &crate::automations::AutomationRunCompletion,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .complete_automation_occurrence(completion)
            .await
    }

    pub async fn find_in_flight_automation_run(
        &self,
        job_id: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .find_in_flight_automation_run(job_id)
            .await
    }

    pub async fn insert_automation_run(
        &self,
        run: &crate::automations::AutomationRunRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .automations
            .insert_automation_run(run)
            .await
    }

    pub async fn update_automation_run(
        &self,
        run: &crate::automations::AutomationRunRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .update_automation_run(run)
            .await
    }

    pub async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .list_automation_runs(job_id, limit)
            .await
    }

    pub async fn list_automation_runs_recent(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .list_automation_runs_recent(limit)
            .await
    }

    pub async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> phoenix_core::Result<crate::automations::AutomationReceiptRow> {
        self.repositories
            .automations
            .take_automation_receipt(job_id, occurrence_at)
            .await
    }

    pub async fn complete_automation_receipt(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .complete_automation_receipt(id)
            .await
    }

    pub async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationReceiptRow>> {
        self.repositories
            .automations
            .get_automation_receipt(job_id, occurrence_at)
            .await
    }

    pub async fn autopilot_enroll(
        &self,
        goal_id: &str,
        owner_id: &str,
        mode: &str,
    ) -> phoenix_core::Result<crate::autopilot::AutopilotGoalRow> {
        if owner_id != self.owner_id {
            return Err(PhoenixError::PermissionDenied(
                "autopilot enrollment owner does not match the repository".into(),
            ));
        }
        self.repositories.autopilot.enroll(goal_id, mode).await
    }

    pub async fn autopilot_unenroll(&self, goal_id: &str) -> phoenix_core::Result<()> {
        self.repositories.autopilot.unenroll(goal_id).await
    }

    pub async fn autopilot_get(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Option<crate::autopilot::AutopilotGoalRow>> {
        self.repositories.autopilot.get(goal_id).await
    }

    pub async fn autopilot_list(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::autopilot::AutopilotGoalRow>> {
        self.repositories.autopilot.list(false, limit).await
    }

    pub async fn autopilot_active(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::autopilot::AutopilotGoalRow>> {
        self.repositories.autopilot.list(true, limit).await
    }

    pub async fn autopilot_set_stage(
        &self,
        goal_id: &str,
        stage: &str,
        event: Option<&str>,
        error: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .autopilot
            .set_stage(goal_id, stage, event, error)
            .await
    }

    pub async fn autopilot_set_brief(
        &self,
        goal_id: &str,
        brief: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories.autopilot.set_brief(goal_id, brief).await
    }

    pub async fn autopilot_bump(
        &self,
        goal_id: &str,
        attempts: bool,
        replans: bool,
    ) -> phoenix_core::Result<(i64, i64)> {
        self.repositories
            .autopilot
            .bump(goal_id, attempts, replans)
            .await
    }

    pub async fn create_cron_job(
        &self,
        job: crate::cron::NewCronJob,
    ) -> phoenix_core::Result<crate::cron::CronJobRow> {
        self.repositories.cron.create_cron_job(job).await
    }

    pub async fn list_cron_jobs(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRow>> {
        self.repositories.cron.list_cron_jobs(limit).await
    }

    pub async fn list_cron_jobs_for_owner(
        &self,
        _owner_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRow>> {
        unavailable("list_cron_jobs_for_owner")
    }

    pub async fn get_cron_job(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::cron::CronJobRow>> {
        self.repositories.cron.get_cron_job(id).await
    }

    pub async fn update_cron_job(
        &self,
        id: &str,
        update: crate::cron::CronJobUpdate,
    ) -> phoenix_core::Result<crate::cron::CronJobRow> {
        self.repositories.cron.update_cron_job(id, update).await
    }

    pub async fn delete_cron_job(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.cron.delete_cron_job(id).await
    }

    pub async fn due_cron_jobs(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRow>> {
        self.repositories.cron.due_cron_jobs(now, limit).await
    }

    pub async fn due_cron_jobs_for_owner(
        &self,
        _owner_id: &str,
        _now: chrono::DateTime<chrono::Utc>,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRow>> {
        unavailable("due_cron_jobs_for_owner")
    }

    pub async fn record_cron_run(
        &self,
        job_id: &str,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<String>,
        status: &str,
        error: Option<&str>,
        next_run_at: Option<String>,
    ) -> phoenix_core::Result<crate::cron::CronJobRunRow> {
        self.repositories
            .cron
            .record_cron_run(job_id, thread_id, run_id, status, error, next_run_at)
            .await
    }

    pub async fn list_cron_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRunRow>> {
        self.repositories.cron.list_cron_runs(job_id, limit).await
    }

    pub async fn create_scheduled_job(
        &self,
        job: &crate::scheduled::NewScheduledJob,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .create_scheduled_job(job)
            .await
    }

    pub async fn list_scheduled_jobs(
        &self,
        limit: usize,
        offset: usize,
    ) -> phoenix_core::Result<Vec<crate::scheduled::ScheduledJob>> {
        self.repositories
            .scheduled_jobs
            .list_scheduled_jobs(limit, offset)
            .await
    }

    pub async fn get_scheduled_job(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::scheduled::ScheduledJob>> {
        self.repositories.scheduled_jobs.get_scheduled_job(id).await
    }

    pub async fn set_scheduled_job_state(
        &self,
        id: &str,
        state: crate::scheduled::JobState,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .set_scheduled_job_state(id, state)
            .await
    }

    pub async fn queue_scheduled_job_now(&self, id: &str, now: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .scheduled_jobs
            .queue_scheduled_job_now(id, now)
            .await
    }

    pub async fn remove_scheduled_job(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .scheduled_jobs
            .remove_scheduled_job(id)
            .await
    }

    pub async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::scheduled::ClaimedOccurrence>> {
        self.repositories
            .scheduled_jobs
            .claim_due_occurrence(job_id, now, next_run_at)
            .await
    }

    pub async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .finish_scheduled_run(job_id, instant, status, run_id, detail)
            .await
    }

    pub async fn list_scheduled_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::scheduled::ScheduledRun>> {
        self.repositories
            .scheduled_jobs
            .list_scheduled_runs(job_id, limit)
            .await
    }

    pub async fn insert_workflow(
        &self,
        workflow: &crate::workflow::WorkflowRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow(workflow).await
    }

    pub async fn get_workflow(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowRow>> {
        self.repositories.workflows.get_workflow(id).await
    }

    pub async fn list_workflows(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowRow>> {
        self.repositories.workflows.list_workflows(limit).await
    }

    pub async fn delete_workflow(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.workflows.delete_workflow(id).await
    }

    pub async fn insert_workflow_plan(
        &self,
        plan: &crate::workflow::WorkflowPlanRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow_plan(plan).await
    }

    pub async fn list_workflow_plans(
        &self,
        workflow_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowPlanRow>> {
        self.repositories
            .workflows
            .list_workflow_plans(workflow_id)
            .await
    }

    pub async fn get_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowPlanRow>> {
        self.repositories
            .workflows
            .get_workflow_plan(workflow_id, version)
            .await
    }

    pub async fn insert_workflow_run(
        &self,
        run: &crate::workflow::WorkflowRunRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow_run(run).await
    }

    pub async fn get_workflow_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowRunRow>> {
        self.repositories.workflows.get_workflow_run(id).await
    }

    pub async fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowRunRow>> {
        self.repositories
            .workflows
            .list_workflow_runs(workflow_id, limit)
            .await
    }

    pub async fn update_workflow_run(
        &self,
        id: &str,
        state: Option<&str>,
        current_node: Option<&str>,
        results: Option<&str>,
        signals: Option<&str>,
        events: Option<&str>,
        drift: Option<&str>,
        error: Option<Option<&str>>,
        ended_at: Option<Option<&str>>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .update_workflow_run(crate::WorkflowRunUpdate {
                id,
                state,
                current_node,
                results,
                signals,
                events,
                drift,
                error,
                ended_at,
                expected_updated_at: None,
            })
            .await
    }

    pub async fn bind_run_project(&self, id: &str, project_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .bind_run_project(id, project_id)
            .await
    }

    pub async fn append_workflow_run_event(
        &self,
        event: &crate::workflow::WorkflowRunEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .workflows
            .append_workflow_run_event(event)
            .await
    }

    pub async fn list_workflow_run_events(
        &self,
        run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowRunEventRow>> {
        self.repositories
            .workflows
            .list_workflow_run_events(run_id, limit)
            .await
    }

    pub async fn insert_workflow_trigger(
        &self,
        trigger: &crate::workflow::WorkflowTriggerRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_trigger(trigger)
            .await
    }

    pub async fn list_workflow_triggers(
        &self,
        workflow_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowTriggerRow>> {
        self.repositories
            .workflows
            .list_workflow_triggers(workflow_id)
            .await
    }

    pub async fn get_workflow_trigger(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowTriggerRow>> {
        self.repositories.workflows.get_workflow_trigger(id).await
    }

    pub async fn set_workflow_trigger_state(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .set_workflow_trigger_state(id, state)
            .await
    }

    pub async fn mark_workflow_trigger_fired(
        &self,
        id: &str,
        due_at: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .mark_workflow_trigger_fired(id, due_at)
            .await
    }

    pub async fn delete_workflow_trigger(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .delete_workflow_trigger(id)
            .await
    }

    pub async fn insert_workflow_quarantine(
        &self,
        record: &crate::workflow::WorkflowQuarantineRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_quarantine(record)
            .await
    }

    pub async fn list_workflow_quarantine(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowQuarantineRow>> {
        self.repositories
            .workflows
            .list_workflow_quarantine(limit)
            .await
    }

    pub async fn get_workflow_quarantine(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowQuarantineRow>> {
        self.repositories
            .workflows
            .get_workflow_quarantine(id)
            .await
    }

    pub async fn resolve_workflow_quarantine(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .resolve_workflow_quarantine(id, state)
            .await
    }

    pub async fn insert_workflow_worktree(
        &self,
        worktree: &crate::workflow::WorkflowWorktreeRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_worktree(worktree)
            .await
    }

    pub async fn list_workflow_worktrees(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowWorktreeRow>> {
        self.repositories
            .workflows
            .list_workflow_worktrees(run_id)
            .await
    }

    pub async fn release_workflow_worktree(
        &self,
        run_id: &str,
        node: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .release_workflow_worktree(run_id, node)
            .await
    }
}

#[async_trait::async_trait]
impl crate::AutomationRepository for Store {
    async fn insert_automation(
        &self,
        job: &crate::automations::AutomationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.automations.insert_automation(job).await
    }
    async fn get_automation(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationRow>> {
        self.repositories.automations.get_automation(id).await
    }
    async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRow>> {
        self.repositories
            .automations
            .list_automations(owner, include_disabled, limit)
            .await
    }
    async fn update_automation(
        &self,
        job: &crate::automations::AutomationRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories.automations.update_automation(job).await
    }
    async fn delete_automation(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.automations.delete_automation(id).await
    }
    async fn list_due_automations(
        &self,
        now: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRow>> {
        self.repositories
            .automations
            .list_due_automations(now, limit)
            .await
    }
    async fn claim_automation_occurrence(
        &self,
        request: crate::automations::AutomationClaimRequest<'_>,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationClaim>> {
        self.repositories
            .automations
            .claim_automation_occurrence(request)
            .await
    }
    async fn recover_automation_occurrences(
        &self,
        now: &str,
        older_than: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::ClaimedAutomationOccurrence>> {
        self.repositories
            .automations
            .recover_automation_occurrences(now, older_than, limit)
            .await
    }
    async fn renew_automation_occurrence(
        &self,
        run_id: &str,
        receipt_id: &str,
        fence: &str,
        now: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .renew_automation_occurrence(run_id, receipt_id, fence, now)
            .await
    }
    async fn complete_automation_occurrence(
        &self,
        completion: &crate::automations::AutomationRunCompletion,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .complete_automation_occurrence(completion)
            .await
    }
    async fn find_in_flight_automation_run(
        &self,
        job_id: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .find_in_flight_automation_run(job_id)
            .await
    }
    async fn insert_automation_run(
        &self,
        run: &crate::automations::AutomationRunRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .automations
            .insert_automation_run(run)
            .await
    }
    async fn update_automation_run(
        &self,
        run: &crate::automations::AutomationRunRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .update_automation_run(run)
            .await
    }
    async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .list_automation_runs(job_id, limit)
            .await
    }
    async fn list_automation_runs_recent(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .list_automation_runs_recent(limit)
            .await
    }
    async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> phoenix_core::Result<crate::automations::AutomationReceiptRow> {
        self.repositories
            .automations
            .take_automation_receipt(job_id, occurrence_at)
            .await
    }
    async fn complete_automation_receipt(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .complete_automation_receipt(id)
            .await
    }
    async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationReceiptRow>> {
        self.repositories
            .automations
            .get_automation_receipt(job_id, occurrence_at)
            .await
    }
}

#[async_trait::async_trait]
impl crate::CronRepository for Store {
    forward_scoped_to!(cron, CronRepository);
    async fn create_cron_job(
        &self,
        job: crate::NewCronJob,
    ) -> phoenix_core::Result<crate::CronJobRow> {
        self.repositories.cron.create_cron_job(job).await
    }
    async fn list_cron_jobs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::CronJobRow>> {
        self.repositories.cron.list_cron_jobs(limit).await
    }
    async fn get_cron_job(&self, id: &str) -> phoenix_core::Result<Option<crate::CronJobRow>> {
        self.repositories.cron.get_cron_job(id).await
    }
    async fn update_cron_job(
        &self,
        id: &str,
        update: crate::CronJobUpdate,
    ) -> phoenix_core::Result<crate::CronJobRow> {
        self.repositories.cron.update_cron_job(id, update).await
    }
    async fn delete_cron_job(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.cron.delete_cron_job(id).await
    }
    async fn due_cron_jobs(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::CronJobRow>> {
        self.repositories.cron.due_cron_jobs(now, limit).await
    }
    async fn record_cron_run(
        &self,
        job_id: &str,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<String>,
        status: &str,
        error: Option<&str>,
        next_run_at: Option<String>,
    ) -> phoenix_core::Result<crate::CronJobRunRow> {
        self.repositories
            .cron
            .record_cron_run(job_id, thread_id, run_id, status, error, next_run_at)
            .await
    }
    async fn list_cron_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::CronJobRunRow>> {
        self.repositories.cron.list_cron_runs(job_id, limit).await
    }
}

#[async_trait::async_trait]
impl crate::ScheduledJobRepository for Store {
    forward_scoped_to!(scheduled_jobs, crate::ScheduledJobRepository);

    async fn create_scheduled_job(
        &self,
        job: &crate::scheduled::NewScheduledJob,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .create_scheduled_job(job)
            .await
    }
    async fn list_scheduled_jobs(
        &self,
        limit: usize,
        offset: usize,
    ) -> phoenix_core::Result<Vec<crate::scheduled::ScheduledJob>> {
        self.repositories
            .scheduled_jobs
            .list_scheduled_jobs(limit, offset)
            .await
    }
    async fn list_scheduled_jobs_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
        state: Option<&str>,
    ) -> phoenix_core::Result<crate::scheduled::ScheduledJobPage> {
        self.repositories
            .scheduled_jobs
            .list_scheduled_jobs_page(cursor, limit, state)
            .await
    }
    async fn get_scheduled_job(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::scheduled::ScheduledJob>> {
        self.repositories.scheduled_jobs.get_scheduled_job(id).await
    }
    async fn set_scheduled_job_state(
        &self,
        id: &str,
        state: crate::scheduled::JobState,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .set_scheduled_job_state(id, state)
            .await
    }
    async fn queue_scheduled_job_now(&self, id: &str, now: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .scheduled_jobs
            .queue_scheduled_job_now(id, now)
            .await
    }
    async fn remove_scheduled_job(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .scheduled_jobs
            .remove_scheduled_job(id)
            .await
    }
    async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::scheduled::ClaimedOccurrence>> {
        self.repositories
            .scheduled_jobs
            .claim_due_occurrence(job_id, now, next_run_at)
            .await
    }
    async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .finish_scheduled_run(job_id, instant, status, run_id, detail)
            .await
    }
    async fn interrupt_stale_scheduled_runs(
        &self,
        older_than: &str,
        detail: &str,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .scheduled_jobs
            .interrupt_stale_scheduled_runs(older_than, detail)
            .await
    }
    async fn list_scheduled_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::scheduled::ScheduledRun>> {
        self.repositories
            .scheduled_jobs
            .list_scheduled_runs(job_id, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::WorkflowRepository for Store {
    async fn insert_workflow(&self, row: &crate::WorkflowRow) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow(row).await
    }
    async fn get_workflow(&self, id: &str) -> phoenix_core::Result<Option<crate::WorkflowRow>> {
        self.repositories.workflows.get_workflow(id).await
    }
    async fn list_workflows(&self, limit: usize) -> phoenix_core::Result<Vec<crate::WorkflowRow>> {
        self.repositories.workflows.list_workflows(limit).await
    }
    async fn delete_workflow(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.workflows.delete_workflow(id).await
    }
    async fn insert_workflow_plan(&self, row: &crate::WorkflowPlanRow) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow_plan(row).await
    }
    async fn list_workflow_plans(
        &self,
        workflow_id: &str,
    ) -> phoenix_core::Result<Vec<crate::WorkflowPlanRow>> {
        self.repositories
            .workflows
            .list_workflow_plans(workflow_id)
            .await
    }
    async fn get_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> phoenix_core::Result<Option<crate::WorkflowPlanRow>> {
        self.repositories
            .workflows
            .get_workflow_plan(workflow_id, version)
            .await
    }
    async fn approve_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
        approved_at: &str,
    ) -> phoenix_core::Result<crate::WorkflowPlanApprovalOutcome> {
        self.repositories
            .workflows
            .approve_workflow_plan(workflow_id, version, approved_at)
            .await
    }
    async fn insert_workflow_run(&self, row: &crate::WorkflowRunRow) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow_run(row).await
    }
    async fn get_workflow_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::WorkflowRunRow>> {
        self.repositories.workflows.get_workflow_run(id).await
    }
    async fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkflowRunRow>> {
        self.repositories
            .workflows
            .list_workflow_runs(workflow_id, limit)
            .await
    }
    async fn update_workflow_run(
        &self,
        update: crate::WorkflowRunUpdate<'_>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .update_workflow_run(update)
            .await
    }
    async fn commit_workflow_approval(
        &self,
        commit: crate::WorkflowApprovalCommit<'_>,
    ) -> phoenix_core::Result<crate::WorkflowApprovalCommitOutcome> {
        self.repositories
            .workflows
            .commit_workflow_approval(commit)
            .await
    }
    async fn bind_run_project(&self, id: &str, project_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .bind_run_project(id, project_id)
            .await
    }
    async fn append_workflow_run_event(
        &self,
        event: &crate::WorkflowRunEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .workflows
            .append_workflow_run_event(event)
            .await
    }
    async fn list_workflow_run_events(
        &self,
        run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkflowRunEventRow>> {
        self.repositories
            .workflows
            .list_workflow_run_events(run_id, limit)
            .await
    }
    async fn insert_workflow_trigger(
        &self,
        row: &crate::WorkflowTriggerRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_trigger(row)
            .await
    }
    async fn list_workflow_triggers(
        &self,
        workflow_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::WorkflowTriggerRow>> {
        self.repositories
            .workflows
            .list_workflow_triggers(workflow_id)
            .await
    }
    async fn get_workflow_trigger(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::WorkflowTriggerRow>> {
        self.repositories.workflows.get_workflow_trigger(id).await
    }
    async fn set_workflow_trigger_state(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .set_workflow_trigger_state(id, state)
            .await
    }
    async fn mark_workflow_trigger_fired(
        &self,
        id: &str,
        due_at: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .mark_workflow_trigger_fired(id, due_at)
            .await
    }
    async fn admit_trigger_occurrence(
        &self,
        trigger_id: &str,
        run: &crate::WorkflowRunRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .admit_trigger_occurrence(trigger_id, run)
            .await
    }
    async fn delete_workflow_trigger(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .delete_workflow_trigger(id)
            .await
    }
    async fn insert_workflow_quarantine(
        &self,
        row: &crate::WorkflowQuarantineRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_quarantine(row)
            .await
    }
    async fn list_workflow_quarantine(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkflowQuarantineRow>> {
        self.repositories
            .workflows
            .list_workflow_quarantine(limit)
            .await
    }
    async fn get_workflow_quarantine(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::WorkflowQuarantineRow>> {
        self.repositories
            .workflows
            .get_workflow_quarantine(id)
            .await
    }
    async fn resolve_workflow_quarantine(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .resolve_workflow_quarantine(id, state)
            .await
    }
    async fn insert_workflow_worktree(
        &self,
        row: &crate::WorkflowWorktreeRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_worktree(row)
            .await
    }
    async fn list_workflow_worktrees(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::WorkflowWorktreeRow>> {
        self.repositories
            .workflows
            .list_workflow_worktrees(run_id)
            .await
    }
    async fn release_workflow_worktree(
        &self,
        run_id: &str,
        node: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .release_workflow_worktree(run_id, node)
            .await
    }
}

// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

    #[allow(unused_variables)]
    pub async fn list_subagent_batch_tasks(
        &self,
        batch_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::batches::SubagentBatchTask>> {
        self.repositories.batches.tasks(batch_id, limit).await
    }

    #[allow(unused_variables)]
    pub async fn set_subagent_batch_task_running(
        &self,
        id: &str,
        batch_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories.batches.start_task(id, batch_id).await
    }

    #[allow(unused_variables)]
    pub async fn complete_subagent_batch_task(
        &self,
        id: &str,
        batch_id: &str,
        result: &str,
        failed: bool,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .batches
            .finish_task(id, batch_id, result, failed, error)
            .await
    }

    #[allow(unused_variables)]
    pub async fn set_goal_contract(
        &self,
        goal_id: phoenix_core::GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> phoenix_core::Result<crate::contracts::GoalContract> {
        self.repositories
            .goal_contracts
            .set_goal_contract(goal_id, criteria, verification)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_goal_contracts(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::contracts::GoalContract>> {
        self.repositories
            .goal_contracts
            .list_goal_contracts(goal_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn check_goal_integrity(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<crate::contracts::GoalIntegrity> {
        self.repositories
            .goal_contracts
            .check_goal_integrity(goal_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn create_job(
        &self,
        kind: &str,
        run_id: Option<phoenix_core::RunId>,
        thread_id: Option<phoenix_core::ThreadId>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<crate::contracts::Job> {
        self.repositories
            .jobs
            .create(kind, run_id, thread_id, detail)
            .await
    }

    #[allow(unused_variables)]
    pub async fn update_job_state(
        &self,
        id: &str,
        state: &str,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories.jobs.set_state(id, state, error).await
    }

    #[allow(unused_variables)]
    pub async fn list_jobs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::contracts::Job>> {
        self.repositories.jobs.list(state_filter, limit).await
    }

    #[allow(unused_variables)]
    pub async fn create_goal_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .goals
            .create_goal_loop(thread_id, objective, acceptance, max_turns, owner_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn active_goal_loop(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Option<crate::goals::GoalLoop>> {
        self.repositories.goals.active_goal_loop(thread_id).await
    }

    #[allow(unused_variables)]
    pub async fn get_goal_loop(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::goals::GoalLoop>> {
        self.repositories.goals.get_goal_loop(id).await
    }

    #[allow(unused_variables)]
    pub async fn list_goal_loops(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::goals::GoalLoop>> {
        self.repositories.goals.list_goal_loops(thread_id).await
    }

    #[allow(unused_variables)]
    pub async fn record_goal_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &crate::goals::Judgement,
        acceptance_met: bool,
    ) -> phoenix_core::Result<crate::goals::GoalState> {
        self.repositories
            .goals
            .record_goal_turn(goal_id, turn, run_id, judgement, acceptance_met)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_goal_turns(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Vec<crate::goals::GoalLoopTurn>> {
        self.repositories.goals.list_goal_turns(goal_id).await
    }

    #[allow(unused_variables)]
    pub async fn insert_group_goal(
        &self,
        goal: &crate::groups::GroupGoalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_goal(goal).await
    }

    #[allow(unused_variables)]
    pub async fn list_group_goals(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupGoalRow>> {
        self.repositories
            .group_graph
            .list_group_goals(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn update_group_goal_state(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_goal_state(id, state)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_task(&self, task: &crate::store::TaskRow) -> phoenix_core::Result<()> {
        self.repositories.tasks.insert_task(task).await
    }

    #[allow(unused_variables)]
    pub async fn update_task_state(
        &self,
        id: phoenix_core::TaskId,
        state: phoenix_core::TaskState,
    ) -> phoenix_core::Result<()> {
        self.repositories.tasks.update_task_state(id, state).await
    }

    #[allow(unused_variables)]
    pub async fn request_task_cancellation(
        &self,
        id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<crate::store::TaskCancellationStatus> {
        self.repositories.tasks.request_task_cancellation(id).await
    }

    #[allow(unused_variables)]
    pub async fn task_cancellation_requested(
        &self,
        id: phoenix_core::TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .tasks
            .task_cancellation_requested(id, worker_id, attempt)
            .await
    }

    #[allow(unused_variables)]
    pub async fn finish_task_cancellation(
        &self,
        id: phoenix_core::TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .finish_task_cancellation(id, worker_id, attempt)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_task(
        &self,
        id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::store::TaskRow>> {
        self.repositories.tasks.get_task(id).await
    }

    #[allow(unused_variables)]
    pub async fn set_task_dependencies(
        &self,
        task_id: phoenix_core::TaskId,
        dependencies: Vec<phoenix_core::TaskId>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .replace_task_dependencies(task_id, dependencies)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_task_dependencies(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<phoenix_core::TaskId>> {
        self.repositories
            .tasks
            .list_task_dependencies(task_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn completed_task_dependency_results(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskDependencyResult>> {
        self.repositories
            .tasks
            .completed_task_dependency_results(task_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn claim_next_task(
        &self,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> phoenix_core::Result<Option<crate::store::TaskClaim>> {
        self.repositories
            .tasks
            .claim_next_task(worker_id, max_concurrency, lease_seconds)
            .await
    }

    #[allow(unused_variables)]
    pub async fn renew_task_lease(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .tasks
            .renew_task_lease(task_id, worker_id, lease_seconds)
            .await
    }

    #[allow(unused_variables)]
    pub async fn recover_expired_task_leases(&self) -> phoenix_core::Result<usize> {
        self.repositories.tasks.recover_expired_task_leases().await
    }

    #[allow(unused_variables)]
    pub async fn fail_task_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        reason: &str,
    ) -> phoenix_core::Result<phoenix_core::TaskState> {
        self.repositories
            .tasks
            .fail_task_claim(task_id, worker_id, reason)
            .await
    }

    #[allow(unused_variables)]
    pub async fn park_task_claim_for_verification(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        result: &str,
        verification_report: serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .park_task_claim_for_verification(task_id, worker_id, result, &verification_report)
            .await
    }

    #[allow(unused_variables)]
    pub async fn complete_task_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        result: &str,
        verification_evidence: serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .complete_task_claim(task_id, worker_id, result, &verification_evidence)
            .await
    }

    #[allow(unused_variables)]
    pub async fn resolve_task_review(
        &self,
        task_id: phoenix_core::TaskId,
        decision: crate::store::TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: serde_json::Value,
    ) -> phoenix_core::Result<phoenix_core::TaskState> {
        self.repositories
            .tasks
            .resolve_task_review(task_id, decision, reviewer, reason, &evidence)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_task_events(
        &self,
        task_id: phoenix_core::TaskId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::TaskEventRow>> {
        self.repositories
            .tasks
            .list_task_events(task_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn add_task_comment(
        &self,
        task_id: phoenix_core::TaskId,
        author: &str,
        kind: &str,
        body: &str,
    ) -> phoenix_core::Result<crate::store::TaskCommentRow> {
        unavailable("add_task_comment")
    }

    #[allow(unused_variables)]
    pub async fn list_task_comments(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskCommentRow>> {
        unavailable("list_task_comments")
    }

    #[allow(unused_variables)]
    pub async fn add_task_attachment(
        &self,
        task_id: phoenix_core::TaskId,
        kind: &str,
        reference: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::store::TaskAttachmentRow> {
        unavailable("add_task_attachment")
    }

    #[allow(unused_variables)]
    pub async fn list_task_attachments(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskAttachmentRow>> {
        unavailable("list_task_attachments")
    }

    #[allow(unused_variables)]
    pub async fn unblock_task(
        &self,
        id: phoenix_core::TaskId,
        reason: &str,
        author: &str,
    ) -> phoenix_core::Result<()> {
        unavailable("unblock_task")
    }

    #[allow(unused_variables)]
    pub async fn list_tasks_by_goal(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskRow>> {
        self.repositories.tasks.list_tasks_by_goal(goal_id).await
    }

    #[allow(unused_variables)]
    pub async fn list_tasks(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::TaskRow>> {
        self.repositories
            .tasks
            .list_tasks_by_state(phoenix_core::TaskState::Pending, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn assign_task_owner(
        &self,
        id: phoenix_core::TaskId,
        owner: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        unavailable("assign_task_owner")
    }

    #[allow(unused_variables)]
    pub async fn list_goal_task_dependency_edges(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        self.repositories
            .tasks
            .list_goal_task_dependency_edges(goal_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_goal_task_routes(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskRouteRow>> {
        self.repositories.tasks.list_goal_task_routes(goal_id).await
    }

    #[allow(unused_variables)]
    pub async fn list_goal_task_graph_rows(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskGraphRow>> {
        self.repositories
            .tasks
            .list_goal_task_graph_rows(goal_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_tasks_by_state(
        &self,
        state: phoenix_core::TaskState,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::TaskRow>> {
        self.repositories
            .tasks
            .list_tasks_by_state(state, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn apply_goal_task_plan(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<crate::store::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .apply_goal_task_plan(goal_id, plan_json, tasks, dependencies, Vec::new())
            .await
    }

    #[allow(unused_variables)]
    pub async fn apply_goal_task_plan_with_routes(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<crate::store::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
        routes: Vec<crate::store::TaskRoute>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .apply_goal_task_plan(goal_id, plan_json, tasks, dependencies, routes)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_goal(&self, goal: &crate::store::GoalRow) -> phoenix_core::Result<()> {
        self.repositories.tasks.insert_goal(goal).await
    }

    #[allow(unused_variables)]
    pub async fn update_goal_state(
        &self,
        id: phoenix_core::GoalId,
        state: phoenix_core::GoalState,
    ) -> phoenix_core::Result<()> {
        self.repositories.tasks.update_goal_state(id, state).await
    }

    #[allow(unused_variables)]
    pub async fn get_goal(
        &self,
        id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Option<crate::store::GoalRow>> {
        self.repositories.tasks.get_goal(id).await
    }

    #[allow(unused_variables)]
    pub async fn list_goals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::GoalRow>> {
        self.repositories.tasks.list_goals(limit).await
    }

    #[allow(unused_variables)]
    pub async fn task_assigned_bot(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories.tasks.task_assigned_bot(task_id).await
    }

    #[allow(unused_variables)]
    pub async fn goal_task_assignments(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, Option<String>)>> {
        unavailable("goal_task_assignments")
    }

    #[allow(unused_variables)]
    pub async fn task_dispatch_blockers(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .tasks
            .task_dispatch_blockers(task_id)
            .await
    }

#[async_trait::async_trait]
impl crate::GoalContractRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn GoalContractRepository> {
        self.repositories.goal_contracts.scoped_to(owner_id)
    }
    async fn set_goal_contract(
        &self,
        goal_id: phoenix_core::GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> phoenix_core::Result<crate::GoalContract> {
        self.repositories
            .goal_contracts
            .set_goal_contract(goal_id, criteria, verification)
            .await
    }
    async fn list_goal_contracts(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::GoalContract>> {
        self.repositories
            .goal_contracts
            .list_goal_contracts(goal_id)
            .await
    }
    async fn check_goal_integrity(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<crate::GoalIntegrity> {
        self.repositories
            .goal_contracts
            .check_goal_integrity(goal_id)
            .await
    }
    async fn create_goal_assessment(
        &self,
        _goal_id: phoenix_core::GoalId,
        _name: &str,
        _metric: &str,
        _direction: &str,
        _baseline: f64,
        _target: f64,
        _tolerance: f64,
        _min_improvement: f64,
        _max_iterations: u32,
        _patience: u32,
    ) -> phoenix_core::Result<crate::GoalAssessment> {
        self.repositories
            .goal_contracts
            .create_goal_assessment(
                _goal_id,
                _name,
                _metric,
                _direction,
                _baseline,
                _target,
                _tolerance,
                _min_improvement,
                _max_iterations,
                _patience,
            )
            .await
    }
    async fn list_goal_assessments(
        &self,
        _goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::GoalAssessment>> {
        self.repositories
            .goal_contracts
            .list_goal_assessments(_goal_id)
            .await
    }
    async fn goal_assessment_belongs_to(
        &self,
        _goal_id: phoenix_core::GoalId,
        _assessment_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .goal_contracts
            .goal_assessment_belongs_to(_goal_id, _assessment_id)
            .await
    }
    async fn record_goal_assessment_iteration(
        &self,
        _assessment_id: &str,
        _value: f64,
        _evidence: &serde_json::Value,
    ) -> phoenix_core::Result<crate::GoalAssessmentIteration> {
        self.repositories
            .goal_contracts
            .record_goal_assessment_iteration(_assessment_id, _value, _evidence)
            .await
    }
    async fn list_goal_assessment_iterations(
        &self,
        _assessment_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::GoalAssessmentIteration>> {
        self.repositories
            .goal_contracts
            .list_goal_assessment_iterations(_assessment_id, _limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::GoalRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn GoalRepository> {
        self.repositories.goals.scoped_to(owner_id)
    }
    async fn create_goal_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .goals
            .create_goal_loop(thread_id, objective, acceptance, max_turns, owner_id)
            .await
    }
    async fn active_goal_loop(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Option<crate::GoalLoop>> {
        self.repositories.goals.active_goal_loop(thread_id).await
    }
    async fn get_goal_loop(&self, id: &str) -> phoenix_core::Result<Option<crate::GoalLoop>> {
        self.repositories.goals.get_goal_loop(id).await
    }
    async fn list_goal_loops(&self, thread_id: &str) -> phoenix_core::Result<Vec<crate::GoalLoop>> {
        self.repositories.goals.list_goal_loops(thread_id).await
    }
    async fn record_goal_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &crate::Judgement,
        acceptance_met: bool,
    ) -> phoenix_core::Result<crate::GoalState> {
        self.repositories
            .goals
            .record_goal_turn(goal_id, turn, run_id, judgement, acceptance_met)
            .await
    }
    async fn set_goal_state(
        &self,
        goal_id: &str,
        state: crate::GoalState,
    ) -> phoenix_core::Result<crate::GoalState> {
        self.repositories.goals.set_goal_state(goal_id, state).await
    }
    async fn list_goal_turns(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Vec<crate::GoalLoopTurn>> {
        self.repositories.goals.list_goal_turns(goal_id).await
    }
}

#[async_trait::async_trait]
impl crate::McpTaskRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn McpTaskRepository> {
        self.repositories.mcp_tasks.scoped_to(owner_id)
    }
    async fn list_worker_owners(&self) -> phoenix_core::Result<Vec<String>> {
        self.repositories.mcp_tasks.list_worker_owners().await
    }
    async fn insert(
        &self,
        task: &crate::mcp_task_repository::McpTaskRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.mcp_tasks.insert(task).await
    }
    async fn get(
        &self,
        thread_id: &str,
        task_id: &str,
    ) -> phoenix_core::Result<Option<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories.mcp_tasks.get(thread_id, task_id).await
    }
    async fn list(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories.mcp_tasks.list(thread_id, limit).await
    }
    async fn update_status(
        &self,
        thread_id: &str,
        task_id: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .update_status(thread_id, task_id, status, result_json, error)
            .await
    }
    async fn request_cancel(&self, thread_id: &str, task_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .request_cancel(thread_id, task_id)
            .await
    }
    async fn list_pollable(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories.mcp_tasks.list_pollable(limit).await
    }
    async fn claim_notification_work(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories
            .mcp_tasks
            .claim_notification_work(now, lease_owner, lease_expires_at, limit)
            .await
    }
    async fn mark_notification_dispatched(
        &self,
        task_id: &str,
        lease_owner: &str,
        run_id: &str,
        next_notification_at: &str,
        dispatched_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .mark_notification_dispatched(
                task_id,
                lease_owner,
                run_id,
                next_notification_at,
                dispatched_at,
            )
            .await
    }
    async fn finish_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        delivered: bool,
        next_notification_at: Option<&str>,
        error: Option<&str>,
        observed_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .finish_notification_run(
                task_id,
                lease_owner,
                delivered,
                next_notification_at,
                error,
                observed_at,
            )
            .await
    }
    async fn defer_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        observed_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .defer_notification_run(task_id, lease_owner, next_notification_at, observed_at)
            .await
    }
    async fn release_notification_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: Option<&str>,
        count_failure: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .release_notification_claim(
                task_id,
                lease_owner,
                next_notification_at,
                error,
                count_failure,
            )
            .await
    }
    async fn defer_notification_capacity(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: &str,
        deferred_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .defer_notification_capacity(
                task_id,
                lease_owner,
                next_notification_at,
                error,
                deferred_at,
            )
            .await
    }
    async fn dead_letter_notification(
        &self,
        task_id: &str,
        lease_owner: &str,
        error: &str,
        count_failure: bool,
        dead_lettered_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .dead_letter_notification(task_id, lease_owner, error, count_failure, dead_lettered_at)
            .await
    }
    async fn claim_due_tasks(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories
            .mcp_tasks
            .claim_due_tasks(now, lease_owner, lease_expires_at, limit)
            .await
    }
    async fn apply_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        result_preview: Option<&str>,
        result_truncated: bool,
        result_artifact_json: Option<&str>,
        input_required_json: Option<&str>,
        error: Option<&str>,
        next_poll_at: Option<&str>,
        polled_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .apply_snapshot(
                task_id,
                lease_owner,
                status,
                result_json,
                result_preview,
                result_truncated,
                result_artifact_json,
                input_required_json,
                error,
                next_poll_at,
                polled_at,
            )
            .await
    }
    async fn release_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_poll_at: &str,
        error: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .release_claim(task_id, lease_owner, next_poll_at, error)
            .await
    }
    async fn claim_cancel_requests(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories
            .mcp_tasks
            .claim_cancel_requests(now, lease_owner, lease_expires_at, limit)
            .await
    }
    async fn apply_cancel_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
        completed_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .apply_cancel_snapshot(
                task_id,
                lease_owner,
                status,
                result_json,
                error,
                completed_at,
            )
            .await
    }
    async fn release_cancel_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_cancel_at: &str,
        error: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .release_cancel_claim(task_id, lease_owner, next_cancel_at, error)
            .await
    }
}

#[async_trait::async_trait]
impl crate::PlanEvolutionRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn PlanEvolutionRepository> {
        self.repositories.plan_evolution.scoped_to(owner_id)
    }
    async fn propose_revision(
        &self,
        goal_id: &str,
        parent_revision_id: Option<&str>,
        changes: &crate::plan_evolution::PlanChangeSet,
    ) -> phoenix_core::Result<crate::plan_evolution::PlanRevision> {
        self.repositories
            .plan_evolution
            .propose_revision(goal_id, parent_revision_id, changes)
            .await
    }
    async fn apply_revision(
        &self,
        revision_id: &str,
    ) -> phoenix_core::Result<crate::plan_evolution::PlanRevision> {
        self.repositories
            .plan_evolution
            .apply_revision(revision_id)
            .await
    }
    async fn reject_revision(
        &self,
        revision_id: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::plan_evolution::PlanRevision> {
        self.repositories
            .plan_evolution
            .reject_revision(revision_id, reason)
            .await
    }
    async fn get_revision(
        &self,
        revision_id: &str,
    ) -> phoenix_core::Result<Option<crate::plan_evolution::PlanRevision>> {
        self.repositories
            .plan_evolution
            .get_revision(revision_id)
            .await
    }
    async fn list_revisions(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::plan_evolution::PlanRevision>> {
        self.repositories
            .plan_evolution
            .list_revisions(goal_id, limit)
            .await
    }
    async fn history(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::plan_evolution::PlanRevision>> {
        self.repositories
            .plan_evolution
            .history(goal_id, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::TaskRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn TaskRepository> {
        self.repositories.tasks.scoped_to(owner_id)
    }
    async fn insert_goal(&self, goal: &crate::GoalRow) -> phoenix_core::Result<()> {
        self.repositories.tasks.insert_goal(goal).await
    }
    async fn get_goal(
        &self,
        id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Option<crate::GoalRow>> {
        self.repositories.tasks.get_goal(id).await
    }
    async fn list_goals(&self, limit: usize) -> phoenix_core::Result<Vec<crate::GoalRow>> {
        self.repositories.tasks.list_goals(limit).await
    }
    async fn update_goal_state(
        &self,
        id: phoenix_core::GoalId,
        state: phoenix_core::GoalState,
    ) -> phoenix_core::Result<()> {
        self.repositories.tasks.update_goal_state(id, state).await
    }
    async fn list_tasks_by_goal(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::TaskRow>> {
        self.repositories.tasks.list_tasks_by_goal(goal_id).await
    }
    async fn delete_task(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.tasks.delete_task(id).await
    }
    async fn get_task_by_record_id(
        &self,
        record_id: &str,
    ) -> phoenix_core::Result<Option<crate::TaskRow>> {
        self.repositories.tasks.get_task_by_record_id(record_id).await
    }
    async fn list_owner_task_events(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::TaskEventRow>> {
        self.repositories.tasks.list_owner_task_events(limit).await
    }
    async fn append_task_event(
        &self,
        event: &crate::TaskEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories.tasks.append_task_event(event).await
    }
    async fn list_tasks_by_board(
        &self,
        board_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::TaskRow>> {
        self.repositories
            .tasks
            .list_tasks_by_board(board_id, limit)
            .await
    }
    async fn list_tasks_by_state(
        &self,
        state: phoenix_core::TaskState,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::TaskRow>> {
        self.repositories
            .tasks
            .list_tasks_by_state(state, limit)
            .await
    }
    async fn list_task_events(
        &self,
        task_id: phoenix_core::TaskId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::TaskEventRow>> {
        self.repositories
            .tasks
            .list_task_events(task_id, limit)
            .await
    }
    async fn link_task_run_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .link_task_run_claim(task_id, worker_id, run_id)
            .await
    }
    async fn list_task_run_ids(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<phoenix_core::RunId>> {
        self.repositories.tasks.list_task_run_ids(task_id).await
    }
    async fn list_task_dependencies(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<phoenix_core::TaskId>> {
        self.repositories
            .tasks
            .list_task_dependencies(task_id)
            .await
    }
    async fn completed_task_dependency_results(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<crate::TaskDependencyResult>> {
        self.repositories
            .tasks
            .completed_task_dependency_results(task_id)
            .await
    }
    async fn task_assigned_bot(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories.tasks.task_assigned_bot(task_id).await
    }
    async fn task_dispatch_blockers(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .tasks
            .task_dispatch_blockers(task_id)
            .await
    }
    async fn task_swarm_budget(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::SwarmBudgetState>> {
        self.repositories.tasks.task_swarm_budget(task_id).await
    }
    async fn task_goal_budget(
        &self,
        _task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::task_repository::TaskGoalBudgetState>> {
        self.repositories.tasks.task_goal_budget(_task_id).await
    }
    async fn list_goal_task_graph_rows(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::TaskGraphRow>> {
        self.repositories
            .tasks
            .list_goal_task_graph_rows(goal_id)
            .await
    }
    async fn list_goal_task_dependency_edges(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        self.repositories
            .tasks
            .list_goal_task_dependency_edges(goal_id)
            .await
    }
    async fn list_goal_task_routes(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::TaskRouteRow>> {
        self.repositories.tasks.list_goal_task_routes(goal_id).await
    }
    async fn get_task(
        &self,
        id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::TaskRow>> {
        self.repositories.tasks.get_task(id).await
    }
    async fn task_for_run(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<crate::TaskRow>> {
        self.repositories.tasks.task_for_run(run_id).await
    }
    async fn insert_task(&self, task: &crate::TaskRow) -> phoenix_core::Result<()> {
        self.repositories.tasks.insert_task(task).await
    }
    async fn replace_task_dependencies(
        &self,
        task_id: phoenix_core::TaskId,
        dependencies: Vec<phoenix_core::TaskId>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .replace_task_dependencies(task_id, dependencies)
            .await
    }
    async fn update_task_state(
        &self,
        id: phoenix_core::TaskId,
        state: phoenix_core::TaskState,
    ) -> phoenix_core::Result<()> {
        self.repositories.tasks.update_task_state(id, state).await
    }
    async fn apply_goal_task_plan(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
        routes: Vec<crate::TaskRoute>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .apply_goal_task_plan(goal_id, plan_json, tasks, dependencies, routes)
            .await
    }
    async fn claim_next_task(
        &self,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> phoenix_core::Result<Option<crate::TaskClaim>> {
        self.repositories
            .tasks
            .claim_next_task(worker_id, max_concurrency, lease_seconds)
            .await
    }
    async fn renew_task_lease(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .tasks
            .renew_task_lease(task_id, worker_id, lease_seconds)
            .await
    }
    async fn recover_expired_task_leases(&self) -> phoenix_core::Result<usize> {
        self.repositories.tasks.recover_expired_task_leases().await
    }
    async fn fail_task_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        error: &str,
    ) -> phoenix_core::Result<phoenix_core::TaskState> {
        self.repositories
            .tasks
            .fail_task_claim(task_id, worker_id, error)
            .await
    }
    async fn park_task_claim_for_verification(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        result: &str,
        report: &serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .park_task_claim_for_verification(task_id, worker_id, result, report)
            .await
    }
    async fn resolve_task_review(
        &self,
        task_id: phoenix_core::TaskId,
        decision: crate::TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> phoenix_core::Result<phoenix_core::TaskState> {
        self.repositories
            .tasks
            .resolve_task_review(task_id, decision, reviewer, reason, evidence)
            .await
    }
    async fn complete_task_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        result: &str,
        evidence: &serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .complete_task_claim(task_id, worker_id, result, evidence)
            .await
    }
    async fn request_task_cancellation(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<crate::TaskCancellationStatus> {
        self.repositories
            .tasks
            .request_task_cancellation(task_id)
            .await
    }
    async fn task_cancellation_requested(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .tasks
            .task_cancellation_requested(task_id, worker_id, attempt)
            .await
    }
    async fn finish_task_cancellation(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .finish_task_cancellation(task_id, worker_id, attempt)
            .await
    }
}

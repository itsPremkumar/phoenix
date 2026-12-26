// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use phoenix_core::PhoenixError;

/// One pending tool approval to persist together with the run checkpoint it
/// resumes from.
#[derive(Debug, Clone)]
pub struct ToolApprovalSpec<'a> {
    pub id: phoenix_core::ApprovalId,
    pub run_id: phoenix_core::RunId,
    pub thread_id: phoenix_core::ThreadId,
    pub call_id: &'a str,
    pub tool: &'a str,
    pub args_json: &'a str,
    pub argument_digest: &'a str,
    pub risk: &'a str,
    pub reason: &'a str,
    pub expires_at: &'a str,
    pub checkpoint_json: &'a str,
}

impl Store {
    pub async fn set_thread_bot(
        &self,
        thread_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_bot(parse_key(thread_id)?, bot_id)
            .await
    }

    pub async fn thread_bot(&self, thread_id: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .conversations
            .thread_bot(parse_key(thread_id)?)
            .await
    }

    pub async fn list_bot_scoped_threads(
        &self,
        _bot_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<(String, String, String)>> {
        unavailable("list_bot_scoped_threads")
    }

    pub async fn prepare_browser_resume(
        &self,
        _approval: phoenix_core::ApprovalId,
    ) -> phoenix_core::Result<(phoenix_core::RunId, bool)> {
        unavailable("prepare_browser_resume")
    }

    pub async fn prepare_browser_run(
        &self,
        _run: phoenix_core::RunId,
        _thread: phoenix_core::ThreadId,
        _content: &str,
        _model: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("prepare_browser_run")
    }

    pub async fn set_run_model(
        &self,
        run: phoenix_core::RunId,
        model: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.set_run_model(run, model).await
    }

    pub async fn latest_run_event_kind(
        &self,
        run: phoenix_core::RunId,
        kind: &str,
    ) -> phoenix_core::Result<Option<crate::EventRow>> {
        self.repositories.runs.latest_event_kind(run, kind).await
    }

    pub async fn task_for_run(
        &self,
        run: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<crate::TaskRow>> {
        self.repositories.tasks.task_for_run(run).await
    }

    pub async fn list_resumable_approvals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ApprovalRow>> {
        self.repositories
            .approvals
            .list_resumable_approvals(limit)
            .await
    }

    pub async fn count_thread_messages(&self, thread_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .count_thread_messages(thread_id)
            .await
    }

    pub async fn classify_run_failure(
        &self,
        _run_id: &str,
        _kind: &str,
        _detail: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        unavailable("classify_run_failure")
    }

    pub async fn failure_counts(&self) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories.memory.failure_counts().await
    }

    pub async fn create_recipe_run(
        &self,
        id: &str,
        recipe_name: &str,
        thread_id: &str,
        plan: &str,
        max_attempts: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .create_recipe_run(id, recipe_name, thread_id, plan, max_attempts)
            .await
    }

    pub async fn get_recipe_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::recipes::RecipeRunRow>> {
        self.repositories.runs.get_recipe_run(id).await
    }

    pub async fn update_recipe_run(
        &self,
        id: &str,
        state: Option<&str>,
        steps: Option<&str>,
        output: Option<&str>,
        error: Option<&str>,
        ended: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .update_recipe_run(id, state, steps, output, error, ended)
            .await
    }

    pub async fn list_recipe_runs_for_thread(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::recipes::RecipeRunRow>> {
        self.repositories
            .runs
            .list_recipe_runs_for_thread(thread_id, limit)
            .await
    }

    pub async fn list_resumable_recipe_runs(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::recipes::RecipeRunRow>> {
        self.repositories
            .runs
            .list_resumable_recipe_runs(limit)
            .await
    }

    pub async fn count_run_outcomes(&self) -> phoenix_core::Result<(i64, i64)> {
        self.repositories.runs.count_run_outcomes().await
    }

    pub async fn count_run_outcomes_for_owner(
        &self,
        owner_id: &str,
    ) -> phoenix_core::Result<(i64, i64)> {
        self.repositories
            .runs
            .scoped_to(owner_id)
            .count_run_outcomes()
            .await
    }

    pub async fn create_thread(
        &self,
        id: phoenix_core::ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .create_thread(id, title, workspace)
            .await
    }

    pub async fn get_thread(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Option<crate::store::ThreadRow>> {
        self.repositories.conversations.get_thread(id).await
    }

    pub async fn list_threads(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::ThreadRow>> {
        self.repositories.conversations.list_threads(limit).await
    }

    pub async fn archive_thread(&self, _id: phoenix_core::ThreadId) -> phoenix_core::Result<bool> {
        unavailable("archive_thread")
    }

    pub async fn unarchive_thread(
        &self,
        _id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<bool> {
        unavailable("unarchive_thread")
    }

    pub async fn delete_thread(&self, id: phoenix_core::ThreadId) -> phoenix_core::Result<bool> {
        self.repositories.conversations.delete_thread(id).await
    }

    pub async fn insert_message(&self, msg: &crate::store::MessageRow) -> phoenix_core::Result<()> {
        self.repositories.conversations.insert_message(msg).await
    }

    pub async fn list_messages(
        &self,
        thread_id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MessageRow>> {
        self.repositories
            .conversations
            .list_messages(thread_id, limit)
            .await
    }

    pub async fn list_messages_for_run(
        &self,
        run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MessageRow>> {
        self.repositories
            .conversations
            .list_run_messages(run_id, limit)
            .await
    }

    pub async fn create_run(
        &self,
        id: phoenix_core::RunId,
        thread_id: phoenix_core::ThreadId,
        input: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .create_run_with_parent(id, thread_id, input, None)
            .await
    }

    pub async fn create_run_with_parent(
        &self,
        id: phoenix_core::RunId,
        thread_id: phoenix_core::ThreadId,
        input: &str,
        parent_run_id: Option<phoenix_core::RunId>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .create_run_with_parent(id, thread_id, input, parent_run_id)
            .await
    }

    pub async fn create_tool_approval(
        &self,
        spec: ToolApprovalSpec<'_>,
    ) -> phoenix_core::Result<crate::store::ApprovalRow> {
        let row = crate::ApprovalRow {
            id: spec.id.to_string(),
            run_id: spec.run_id.to_string(),
            thread_id: Some(spec.thread_id.to_string()),
            call_id: Some(spec.call_id.into()),
            tool: spec.tool.into(),
            args_json: Some(spec.args_json.into()),
            argument_digest: Some(spec.argument_digest.into()),
            risk: spec.risk.into(),
            reason: Some(spec.reason.into()),
            state: "pending".into(),
            decision_scope: None,
            created_at: Some(chrono::Utc::now().to_rfc3339()),
            expires_at: Some(spec.expires_at.into()),
            decided_at: None,
            actor: None,
            consumed_at: None,
            note: None,
        };
        self.repositories
            .approvals
            .create_tool_approval(&row, spec.checkpoint_json)
            .await?;
        self.repositories
            .approvals
            .get_approval_for_call(&spec.run_id.to_string(), spec.call_id)
            .await?
            .ok_or_else(|| {
                PhoenixError::Storage("persisted tool approval was not found after creation".into())
            })
    }

    pub async fn get_approval(
        &self,
        id: phoenix_core::ApprovalId,
    ) -> phoenix_core::Result<Option<crate::store::ApprovalRow>> {
        self.repositories
            .approvals
            .get_approval(&id.to_string())
            .await
    }

    pub async fn get_approval_for_call(
        &self,
        run_id: &phoenix_core::RunId,
        call_id: &str,
    ) -> phoenix_core::Result<Option<crate::store::ApprovalRow>> {
        self.repositories
            .approvals
            .get_approval_for_call(&run_id.to_string(), call_id)
            .await
    }

    pub async fn list_pending_approvals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::ApprovalRow>> {
        self.repositories
            .approvals
            .list_pending_approvals(limit)
            .await
    }

    pub async fn decide_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> phoenix_core::Result<crate::store::ApprovalRow> {
        self.repositories
            .approvals
            .decide_tool_approval(&id.to_string(), allow, actor, note, scope)
            .await
    }

    pub async fn consume_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
    ) -> phoenix_core::Result<crate::store::ApprovalRow> {
        self.repositories
            .approvals
            .consume_tool_approval(&id.to_string())
            .await
    }

    pub async fn revoke_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
        reason: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .approvals
            .revoke_tool_approval(&id.to_string(), reason)
            .await
    }

    pub async fn expire_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .approvals
            .expire_tool_approval(&id.to_string())
            .await
    }

    pub async fn link_task_run_claim(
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

    pub async fn list_task_run_ids(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<phoenix_core::RunId>> {
        self.repositories.tasks.list_task_run_ids(task_id).await
    }

    pub async fn latest_turn_diff(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .runs
            .latest_event_kind(run_id, "turn.diff")
            .await
            .map(|event| event.map(|event| event.payload))
    }

    pub async fn update_run_state(
        &self,
        id: phoenix_core::RunId,
        state: phoenix_core::RunState,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .transition_state(id, state, None)
            .await
    }

    pub async fn transition_run_state(
        &self,
        id: phoenix_core::RunId,
        next: phoenix_core::RunState,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .transition_state(id, next, None)
            .await
    }

    pub async fn complete_run_with_output(
        &self,
        id: phoenix_core::RunId,
        output: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .complete_run_with_output(id, output)
            .await
    }

    pub async fn transition_run_state_with_error(
        &self,
        id: phoenix_core::RunId,
        next: phoenix_core::RunState,
        error: Option<String>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .transition_state(id, next, error.as_deref())
            .await
    }

    pub async fn request_run_cancellation(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.request_run_cancellation(id).await
    }

    pub async fn recover_in_flight_runs(
        &self,
    ) -> phoenix_core::Result<crate::store::RunRecoverySummary> {
        self.repositories.runs.recover_in_flight_runs().await
    }

    pub async fn get_run(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<crate::store::RunRow>> {
        self.repositories.runs.get_run(id).await
    }

    pub async fn set_run_failure_class(
        &self,
        id: phoenix_core::RunId,
        class: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories.runs.classify_run_failure(id, class).await
    }

    pub async fn subtree_tool_call_count(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<u64> {
        self.repositories.runs.subtree_tool_call_count(id).await
    }

    pub async fn is_resumable_root_chat(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<bool> {
        self.repositories.runs.is_resumable_root_chat(id).await
    }

    pub async fn is_resumable_subagent(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<bool> {
        self.repositories.runs.is_resumable_subagent(id).await
    }

    pub async fn list_child_runs(
        &self,
        parent_run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::RunRow>> {
        self.repositories
            .runs
            .list_child_run_activity(parent_run_id, limit)
            .await
            .map(|children| children.into_iter().map(|child| child.run).collect())
    }

    pub async fn list_child_run_activity(
        &self,
        parent_run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::ChildRunActivity>> {
        self.repositories
            .runs
            .list_child_run_activity(parent_run_id, limit)
            .await
    }

    pub async fn list_child_run_activity_page(
        &self,
        parent_run_id: phoenix_core::RunId,
        after: Option<(&str, &str)>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::ChildRunActivity>> {
        self.repositories
            .runs
            .list_child_run_activity_page(parent_run_id, after, limit)
            .await
    }

    pub async fn list_runs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::store::RunRow>> {
        self.repositories.runs.list_runs(limit).await
    }

    pub async fn list_active_runs(&self) -> phoenix_core::Result<Vec<crate::store::RunRow>> {
        self.repositories.runs.list_active_runs().await
    }

    pub async fn list_runs_for_thread(
        &self,
        thread_id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::RunRow>> {
        self.repositories
            .runs
            .list_runs_for_thread(thread_id, limit)
            .await
    }

    pub async fn insert_event(&self, _event: &crate::store::EventRow) -> phoenix_core::Result<()> {
        unavailable("insert_event")
    }

    pub async fn append_event(&self, event: &crate::store::EventRow) -> phoenix_core::Result<i64> {
        self.repositories.runs.append_event(event).await
    }

    pub async fn append_agent_progress(
        &self,
        run_id: phoenix_core::RunId,
        note: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .append_agent_progress(run_id, note)
            .await
    }

    pub async fn list_events(
        &self,
        run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::EventRow>> {
        self.repositories
            .runs
            .list_events_after(run_id, -1, limit)
            .await
    }

    pub async fn list_events_after(
        &self,
        run_id: phoenix_core::RunId,
        after_seq: i64,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::EventRow>> {
        self.repositories
            .runs
            .list_events_after(run_id, after_seq, limit)
            .await
    }

    pub async fn latest_event_seq(&self, run_id: phoenix_core::RunId) -> phoenix_core::Result<i64> {
        self.repositories.runs.latest_event_seq(run_id).await
    }

    pub async fn next_event_seq(&self, _run_id: phoenix_core::RunId) -> phoenix_core::Result<i64> {
        unavailable("next_event_seq")
    }

    pub async fn update_thread(
        &self,
        id: phoenix_core::ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .update_thread(id, title, workspace)
            .await
    }

    pub async fn set_thread_state(
        &self,
        thread_id: &str,
        key: &str,
        value: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .set_thread_state(parse_key(thread_id)?, key, value)
            .await
    }

    pub async fn list_thread_state(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadStateRow>> {
        self.repositories
            .conversations
            .list_thread_state(parse_key(thread_id)?)
            .await
    }

    pub async fn append_thread_history(
        &self,
        entry: &crate::threads::ThreadHistoryRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .conversations
            .append_thread_history(entry)
            .await
    }

    pub async fn list_thread_history(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadHistoryRow>> {
        self.repositories
            .conversations
            .list_thread_history(parse_key(thread_id)?, limit)
            .await
    }

    pub async fn insert_thread_branch(
        &self,
        branch: &crate::threads::ThreadBranchRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_branch(branch)
            .await
    }

    pub async fn list_thread_branches(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadBranchRow>> {
        self.repositories
            .conversations
            .list_thread_branches(parse_key(thread_id)?)
            .await
    }

    pub async fn insert_thread_feedback(
        &self,
        feedback: &crate::threads::ThreadFeedbackRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_feedback(feedback)
            .await
    }

    pub async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadFeedbackRow>> {
        self.repositories
            .conversations
            .list_thread_feedback(thread_id, run_id)
            .await
    }

    pub async fn delete_thread_feedback(&self, _id: &str) -> phoenix_core::Result<bool> {
        unavailable("delete_thread_feedback")
    }

    pub async fn delete_thread_feedback_for_thread(
        &self,
        thread_id: &str,
        id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .delete_thread_feedback(thread_id, id)
            .await
    }

    pub async fn insert_thread_upload(
        &self,
        upload: &crate::threads::ThreadUploadRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_upload(upload)
            .await
    }

    pub async fn list_thread_uploads(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadUploadRow>> {
        self.repositories
            .conversations
            .list_thread_uploads(thread_id)
            .await
    }

    pub async fn delete_thread_upload(
        &self,
        thread_id: &str,
        filename: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .delete_thread_upload(thread_id, filename)
            .await
    }

    pub async fn insert_thread_artifact(
        &self,
        artifact: &crate::threads::ThreadArtifactRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_artifact(artifact)
            .await
    }

    pub async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadArtifactRow>> {
        self.repositories
            .conversations
            .list_thread_artifacts(thread_id, run_id)
            .await
    }

    pub async fn insert_thread_suggestion(
        &self,
        _suggestion: &crate::threads::ThreadSuggestionRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_thread_suggestion")
    }

    pub async fn list_thread_suggestions(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadSuggestionRow>> {
        self.repositories
            .conversations
            .list_thread_suggestions(thread_id)
            .await
    }

    pub async fn insert_thread_scheduled_task(
        &self,
        task: &crate::threads::ThreadScheduledTaskRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_scheduled_task(task)
            .await
    }

    pub async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadScheduledTaskRow>> {
        self.repositories
            .conversations
            .list_thread_scheduled_tasks(thread_id)
            .await
    }

    pub async fn insert_thread_agent_message(
        &self,
        message: &crate::threads::ThreadAgentMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_agent_message(message)
            .await
    }

    pub async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        to_agent: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadAgentMessageRow>> {
        self.repositories
            .conversations
            .list_thread_agent_messages(thread_id, to_agent)
            .await
    }

    pub async fn set_thread_agent_message_status(
        &self,
        _id: &str,
        _status: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("set_thread_agent_message_status")
    }

    pub async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .upsert_thread_agent_roster(thread_id, agent_name, role, status)
            .await
    }

    pub async fn list_thread_agent_roster(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadAgentRosterRow>> {
        self.repositories
            .conversations
            .list_thread_agent_roster(thread_id)
            .await
    }

    pub async fn thread_mode(&self, thread_id: &str) -> phoenix_core::Result<String> {
        self.repositories
            .conversations
            .thread_mode(parse_key(thread_id)?)
            .await
    }

    pub async fn set_thread_mode(&self, thread_id: &str, mode: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_mode(parse_key(thread_id)?, mode)
            .await
    }

    pub async fn thread_session_name(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .conversations
            .thread_session_name(parse_key(thread_id)?)
            .await
    }

    pub async fn set_thread_session_name(
        &self,
        thread_id: &str,
        name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_session_name(parse_key(thread_id)?, name)
            .await
    }

    pub async fn fork_thread(
        &self,
        source: &str,
        new_id: &str,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .fork_thread(parse_key(source)?, parse_key(new_id)?, name, at_message_id)
            .await
    }

    pub async fn begin_tool_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .tool_ledger
            .begin_tool_invocation(run_id, call_id, tool, args_digest, retry_safe)
            .await
    }

    pub async fn finish_tool_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        status: crate::tool_ledger::ToolInvocationStatus,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tool_ledger
            .finish_tool_invocation(run_id, call_id, status)
            .await
    }

    pub async fn find_indeterminate_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        tool: &str,
        args_digest: &str,
    ) -> phoenix_core::Result<Option<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .find_indeterminate_invocation(run_id, tool, args_digest)
            .await
    }

    pub async fn latest_invocation_for_digest(
        &self,
        run_id: phoenix_core::ids::RunId,
        tool: &str,
        args_digest: &str,
    ) -> phoenix_core::Result<Option<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .latest_invocation_for_digest(run_id, tool, args_digest)
            .await
    }

    pub async fn mark_pending_tool_invocations_indeterminate(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .tool_ledger
            .mark_pending_tool_invocations_indeterminate()
            .await
    }

    pub async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: phoenix_core::ids::RunId,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .tool_ledger
            .mark_pending_tool_invocations_indeterminate_for_run(run_id)
            .await
    }

    pub async fn list_tool_invocations(
        &self,
        run_id: phoenix_core::ids::RunId,
    ) -> phoenix_core::Result<Vec<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .list_tool_invocations(run_id)
            .await
    }

    pub async fn set_tool_permission(
        &self,
        _row: &crate::tool_permissions::ToolPermissionRow,
    ) -> phoenix_core::Result<()> {
        unavailable("set_tool_permission")
    }

    pub async fn get_tool_permission(
        &self,
        _owner_id: &str,
        _capability: &str,
    ) -> phoenix_core::Result<Option<crate::tool_permissions::ToolPermissionRow>> {
        unavailable("get_tool_permission")
    }

    pub async fn list_tool_permissions(
        &self,
        _owner_id: &str,
    ) -> phoenix_core::Result<Vec<crate::tool_permissions::ToolPermissionRow>> {
        unavailable("list_tool_permissions")
    }

    pub async fn remove_tool_permission(
        &self,
        _owner_id: &str,
        _capability: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("remove_tool_permission")
    }

    pub async fn set_run_agent(
        &self,
        run_id: phoenix_core::RunId,
        agent_id: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.set_run_agent(run_id, agent_id).await
    }
}

#[async_trait::async_trait]
impl crate::ApprovalRepository for Store {
    forward_scoped_to!(approvals, ApprovalRepository);
    async fn create_approval(&self, approval: &crate::ApprovalRow) -> phoenix_core::Result<()> {
        self.repositories.approvals.create_approval(approval).await
    }
    async fn get_approval(&self, id: &str) -> phoenix_core::Result<Option<crate::ApprovalRow>> {
        self.repositories.approvals.get_approval(id).await
    }
    async fn get_approval_for_call(
        &self,
        run_id: &str,
        call_id: &str,
    ) -> phoenix_core::Result<Option<crate::ApprovalRow>> {
        self.repositories
            .approvals
            .get_approval_for_call(run_id, call_id)
            .await
    }
    async fn list_pending_approvals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ApprovalRow>> {
        self.repositories
            .approvals
            .list_pending_approvals(limit)
            .await
    }

    async fn list_resumable_approvals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ApprovalRow>> {
        self.repositories
            .approvals
            .list_resumable_approvals(limit)
            .await
    }
    async fn decide_tool_approval(
        &self,
        approval_id: &str,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> phoenix_core::Result<crate::ApprovalRow> {
        self.repositories
            .approvals
            .decide_tool_approval(approval_id, allow, actor, note, scope)
            .await
    }
    async fn consume_tool_approval(
        &self,
        approval_id: &str,
    ) -> phoenix_core::Result<crate::ApprovalRow> {
        self.repositories
            .approvals
            .consume_tool_approval(approval_id)
            .await
    }
    async fn expire_tool_approval(&self, approval_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .approvals
            .expire_tool_approval(approval_id)
            .await
    }
    async fn revoke_tool_approval(
        &self,
        approval_id: &str,
        reason: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .approvals
            .revoke_tool_approval(approval_id, reason)
            .await
    }
    async fn create_tool_approval(
        &self,
        approval: &crate::ApprovalRow,
        checkpoint_json: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .approvals
            .create_tool_approval(approval, checkpoint_json)
            .await
    }
}

#[async_trait::async_trait]
impl crate::OvernightRunRepository for Store {
    forward_scoped_to!(overnight_runs, OvernightRunRepository);
    async fn register(
        &self,
        run_id: &str,
        goal_id: Option<&str>,
        budget: &crate::overnight::RunBudget,
    ) -> phoenix_core::Result<crate::overnight::BackgroundRun> {
        self.repositories
            .overnight_runs
            .register(run_id, goal_id, budget)
            .await
    }
    async fn set_state(
        &self,
        background_run_id: &str,
        state: crate::overnight::RunControlState,
    ) -> phoenix_core::Result<crate::overnight::BackgroundRun> {
        self.repositories
            .overnight_runs
            .set_state(background_run_id, state)
            .await
    }
    async fn report_progress(
        &self,
        background_run_id: &str,
        steps: i64,
        tokens: i64,
        cost_micros: i64,
        message: Option<&str>,
    ) -> phoenix_core::Result<crate::overnight::ProgressReport> {
        self.repositories
            .overnight_runs
            .report_progress(background_run_id, steps, tokens, cost_micros, message)
            .await
    }
    async fn enforce_budget(
        &self,
        background_run_id: &str,
    ) -> phoenix_core::Result<Option<crate::overnight::RunControlState>> {
        self.repositories
            .overnight_runs
            .enforce_budget(background_run_id)
            .await
    }
    async fn get(
        &self,
        background_run_id: &str,
    ) -> phoenix_core::Result<Option<crate::overnight::BackgroundRun>> {
        self.repositories
            .overnight_runs
            .get(background_run_id)
            .await
    }
    async fn progress(
        &self,
        background_run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::overnight::ProgressReport>> {
        self.repositories
            .overnight_runs
            .progress(background_run_id, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RunRecoveryRepository for Store {
    forward_scoped_to!(run_recovery, RunRecoveryRepository);
    async fn begin(
        &self,
        run_id: &str,
        checkpoint_id: Option<&str>,
    ) -> phoenix_core::Result<crate::run_recovery::RunRecovery> {
        self.repositories
            .run_recovery
            .begin(run_id, checkpoint_id)
            .await
    }
    async fn set_status(
        &self,
        recovery_id: &str,
        status: crate::run_recovery::RecoveryStatus,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::run_recovery::RunRecovery> {
        self.repositories
            .run_recovery
            .set_status(recovery_id, status, note)
            .await
    }
    async fn record_ambiguous(
        &self,
        run_id: &str,
        tool: &str,
        call_id: &str,
        observed: &str,
    ) -> phoenix_core::Result<crate::run_recovery::AmbiguousOutcome> {
        self.repositories
            .run_recovery
            .record_ambiguous(run_id, tool, call_id, observed)
            .await
    }
    async fn resolve_ambiguous(
        &self,
        outcome_id: &str,
        resolution: &str,
    ) -> phoenix_core::Result<crate::run_recovery::AmbiguousOutcome> {
        self.repositories
            .run_recovery
            .resolve_ambiguous(outcome_id, resolution)
            .await
    }
    async fn latest(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Option<crate::run_recovery::RunRecovery>> {
        self.repositories.run_recovery.latest(run_id).await
    }
    async fn pending_ambiguous(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::run_recovery::AmbiguousOutcome>> {
        self.repositories
            .run_recovery
            .pending_ambiguous(run_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RunRepository for Store {
    forward_scoped_to!(runs, RunRepository);
    async fn recover_in_flight_runs(&self) -> phoenix_core::Result<crate::RunRecoverySummary> {
        self.repositories.runs.recover_in_flight_runs().await
    }
    async fn claim_run_lease(
        &self,
        id: phoenix_core::RunId,
        lease_owner: &str,
        ttl: std::time::Duration,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .claim_run_lease(id, lease_owner, ttl)
            .await
    }
    async fn renew_run_lease(
        &self,
        id: phoenix_core::RunId,
        lease_owner: &str,
        ttl: std::time::Duration,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .renew_run_lease(id, lease_owner, ttl)
            .await
    }
    async fn release_run_lease(
        &self,
        id: phoenix_core::RunId,
        lease_owner: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .release_run_lease(id, lease_owner)
            .await
    }
    async fn create_run_with_parent(
        &self,
        id: phoenix_core::RunId,
        thread_id: phoenix_core::ThreadId,
        input: &str,
        parent_run_id: Option<phoenix_core::RunId>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .create_run_with_parent(id, thread_id, input, parent_run_id)
            .await
    }
    async fn get_run(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<crate::RunRow>> {
        self.repositories.runs.get_run(id).await
    }
    async fn list_runs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::RunRow>> {
        self.repositories.runs.list_runs(limit).await
    }
    async fn list_runs_for_thread(
        &self,
        thread_id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RunRow>> {
        self.repositories
            .runs
            .list_runs_for_thread(thread_id, limit)
            .await
    }
    async fn list_active_runs(&self) -> phoenix_core::Result<Vec<crate::RunRow>> {
        self.repositories.runs.list_active_runs().await
    }
    async fn count_run_outcomes(&self) -> phoenix_core::Result<(i64, i64)> {
        self.repositories.runs.count_run_outcomes().await
    }
    async fn count_runs(&self) -> phoenix_core::Result<usize> {
        self.repositories.runs.count_runs().await
    }
    async fn set_run_agent(
        &self,
        id: phoenix_core::RunId,
        agent_id: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.set_run_agent(id, agent_id).await
    }
    async fn set_run_model(
        &self,
        id: phoenix_core::RunId,
        model: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.set_run_model(id, model).await
    }
    async fn classify_run_failure(
        &self,
        id: phoenix_core::RunId,
        class: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories.runs.classify_run_failure(id, class).await
    }
    async fn transition_state(
        &self,
        id: phoenix_core::RunId,
        next_state: phoenix_core::RunState,
        error: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .transition_state(id, next_state, error)
            .await
    }
    async fn complete_run_with_output(
        &self,
        id: phoenix_core::RunId,
        output: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .complete_run_with_output(id, output)
            .await
    }
    async fn request_run_cancellation(&self, id: phoenix_core::RunId) -> phoenix_core::Result<()> {
        self.repositories.runs.request_run_cancellation(id).await
    }
    async fn append_event(&self, event: &crate::EventRow) -> phoenix_core::Result<i64> {
        self.repositories.runs.append_event(event).await
    }
    async fn list_events_after(
        &self,
        id: phoenix_core::RunId,
        after_seq: i64,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::EventRow>> {
        self.repositories
            .runs
            .list_events_after(id, after_seq, limit)
            .await
    }
    async fn latest_event_seq(&self, id: phoenix_core::RunId) -> phoenix_core::Result<i64> {
        self.repositories.runs.latest_event_seq(id).await
    }
    async fn latest_event_kind(
        &self,
        id: phoenix_core::RunId,
        kind: &str,
    ) -> phoenix_core::Result<Option<crate::EventRow>> {
        self.repositories.runs.latest_event_kind(id, kind).await
    }
    async fn is_resumable_root_chat(&self, id: phoenix_core::RunId) -> phoenix_core::Result<bool> {
        self.repositories.runs.is_resumable_root_chat(id).await
    }
    async fn is_resumable_subagent(&self, id: phoenix_core::RunId) -> phoenix_core::Result<bool> {
        self.repositories.runs.is_resumable_subagent(id).await
    }
    async fn list_child_run_activity(
        &self,
        id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ChildRunActivity>> {
        self.repositories
            .runs
            .list_child_run_activity(id, limit)
            .await
    }
    async fn list_child_run_activity_page(
        &self,
        id: phoenix_core::RunId,
        after: Option<(&str, &str)>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ChildRunActivity>> {
        self.repositories
            .runs
            .list_child_run_activity_page(id, after, limit)
            .await
    }
    async fn subtree_tool_call_count(&self, id: phoenix_core::RunId) -> phoenix_core::Result<u64> {
        self.repositories.runs.subtree_tool_call_count(id).await
    }
    async fn append_agent_progress(
        &self,
        id: phoenix_core::RunId,
        note: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories.runs.append_agent_progress(id, note).await
    }
    async fn append_agent_heartbeat(
        &self,
        id: phoenix_core::RunId,
        note: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .append_agent_heartbeat(id, note)
            .await
    }
    async fn create_recipe_run(
        &self,
        id: &str,
        recipe_name: &str,
        thread_id: &str,
        plan: &str,
        max_attempts: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .create_recipe_run(id, recipe_name, thread_id, plan, max_attempts)
            .await
    }
    async fn get_recipe_run(&self, id: &str) -> phoenix_core::Result<Option<crate::RecipeRunRow>> {
        self.repositories.runs.get_recipe_run(id).await
    }
    async fn update_recipe_run(
        &self,
        id: &str,
        state: Option<&str>,
        steps: Option<&str>,
        output: Option<&str>,
        error: Option<&str>,
        ended: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .update_recipe_run(id, state, steps, output, error, ended)
            .await
    }
    async fn list_recipe_runs_for_thread(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RecipeRunRow>> {
        self.repositories
            .runs
            .list_recipe_runs_for_thread(thread_id, limit)
            .await
    }
    async fn list_resumable_recipe_runs(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RecipeRunRow>> {
        self.repositories
            .runs
            .list_resumable_recipe_runs(limit)
            .await
    }
}

use crate::{ChildRunActivity, EventRow, RecipeRunRow, RunRecoverySummary, RunRow};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, RunState, ThreadId};
use std::sync::Arc;

#[async_trait]
pub trait RunRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRepository>;
    async fn recover_in_flight_runs(&self) -> Result<RunRecoverySummary>;
    /// Claims the executor lease for an in-flight run.
    ///
    /// The lease marks the process driving the run so periodic recovery never
    /// settles a run whose executor is still alive. Backends without lease
    /// support report the operation as unavailable; recovery then keeps its
    /// pre-lease behavior for their runs.
    ///
    /// Callers must claim only after winning the run's transition into an
    /// active state (or consuming its tool approval): a claim takes over any
    /// previous lease, which is safe only because the run state machine
    /// admits one executor at a time.
    async fn claim_run_lease(
        &self,
        _id: RunId,
        _lease_owner: &str,
        _ttl: std::time::Duration,
    ) -> Result<bool> {
        Err(PhoenixError::Unavailable(
            "run leases are not implemented by this backend".into(),
        ))
    }
    /// Extends a lease this executor still holds. `Ok(false)` means the lease
    /// is no longer ours (the run settled or another executor took over).
    async fn renew_run_lease(
        &self,
        _id: RunId,
        _lease_owner: &str,
        _ttl: std::time::Duration,
    ) -> Result<bool> {
        Err(PhoenixError::Unavailable(
            "run leases are not implemented by this backend".into(),
        ))
    }
    /// Clears the lease only when `lease_owner` still holds it.
    async fn release_run_lease(&self, _id: RunId, _lease_owner: &str) -> Result<()> {
        Err(PhoenixError::Unavailable(
            "run leases are not implemented by this backend".into(),
        ))
    }
    async fn create_run_with_parent(
        &self,
        id: RunId,
        thread_id: ThreadId,
        input: &str,
        parent_run_id: Option<RunId>,
    ) -> Result<()>;
    async fn get_run(&self, id: RunId) -> Result<Option<RunRow>>;
    async fn list_runs(&self, limit: usize) -> Result<Vec<RunRow>>;
    async fn list_runs_for_thread(&self, thread_id: ThreadId, limit: usize) -> Result<Vec<RunRow>>;
    async fn list_active_runs(&self) -> Result<Vec<RunRow>>;
    async fn count_run_outcomes(&self) -> Result<(i64, i64)>;
    /// How many runs this scope holds in total.
    ///
    /// The default reports the operation as unavailable instead of reading
    /// every row through [`Self::list_runs`]; a backend that can answer with a
    /// COUNT query overrides it.
    async fn count_runs(&self) -> Result<usize> {
        Err(PhoenixError::Unavailable(
            "run counting is not implemented by this backend".into(),
        ))
    }
    async fn set_run_agent(&self, id: RunId, agent_id: &str) -> Result<()>;
    async fn set_run_model(&self, id: RunId, model: &str) -> Result<()>;
    async fn classify_run_failure(&self, id: RunId, class: &str) -> Result<bool>;
    async fn transition_state(
        &self,
        id: RunId,
        next_state: RunState,
        error: Option<&str>,
    ) -> Result<()>;
    async fn complete_run_with_output(&self, id: RunId, output: &str) -> Result<()>;
    async fn request_run_cancellation(&self, id: RunId) -> Result<()>;
    async fn append_event(&self, event: &EventRow) -> Result<i64>;
    async fn list_events_after(
        &self,
        id: RunId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<EventRow>>;
    async fn latest_event_seq(&self, id: RunId) -> Result<i64>;
    async fn latest_event_kind(&self, id: RunId, kind: &str) -> Result<Option<EventRow>>;
    /// Whether a paused root-chat run still satisfies the safe-resume rules
    /// (originating user message, no task link, no blocking approval, ...).
    async fn is_resumable_root_chat(&self, id: RunId) -> Result<bool>;
    /// Whether a paused subagent run and every persisted ancestor can resume
    /// together (whole chain paused, bot identities dispatchable, ...).
    async fn is_resumable_subagent(&self, id: RunId) -> Result<bool>;
    async fn list_child_run_activity(
        &self,
        id: RunId,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>>;
    async fn list_child_run_activity_page(
        &self,
        id: RunId,
        after: Option<(&str, &str)>,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>> {
        let bounded_limit = limit.clamp(1, 128);
        if after.is_some() {
            return Err(PhoenixError::Unavailable(
                "run repository does not support child-run cursor pagination".into(),
            ));
        }
        let children = self.list_child_run_activity(id, bounded_limit).await?;
        if children.len() >= bounded_limit {
            return Err (PhoenixError :: Unavailable (format ! ("run `{id}` may have more than {bounded_limit} children and its repository does not support cursor pagination"))) ;
        }
        Ok(children)
    }
    async fn subtree_tool_call_count(&self, id: RunId) -> Result<u64> {
        count_subtree_tool_calls(self, id).await
    }
    async fn append_agent_progress(&self, id: RunId, note: &str) -> Result<bool>;
    async fn append_agent_heartbeat(&self, id: RunId, note: &str) -> Result<bool> {
        self.append_agent_progress(id, note).await
    }

    // Durable recipe runs. These share the run repository because a recipe run
    // is a run-like record and every implementation already owns a store handle.
    async fn create_recipe_run(
        &self,
        id: &str,
        recipe_name: &str,
        thread_id: &str,
        plan: &str,
        max_attempts: i64,
    ) -> Result<()>;
    async fn get_recipe_run(&self, id: &str) -> Result<Option<RecipeRunRow>>;
    async fn update_recipe_run(
        &self,
        id: &str,
        state: Option<&str>,
        steps: Option<&str>,
        output: Option<&str>,
        error: Option<&str>,
        ended: bool,
    ) -> Result<bool>;
    async fn list_recipe_runs_for_thread(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<RecipeRunRow>>;
    async fn list_resumable_recipe_runs(&self, limit: usize) -> Result<Vec<RecipeRunRow>>;
}

async fn count_subtree_tool_calls<R>(repository: &R, root: RunId) -> Result<u64>
where
    R: RunRepository + ?Sized,
{
    const MAX_RUNS: usize = 10_000;
    const CHILD_PAGE_LIMIT: usize = 128;
    const EVENT_PAGE_LIMIT: usize = 1_000;
    if repository.get_run(root).await?.is_none() {
        return Err(PhoenixError::NotFound {
            entity: "run",
            id: root.to_string(),
        });
    }
    let mut pending = vec![root];
    let mut visited = std::collections::HashSet::new();
    let mut count = 0_u64;
    while let Some(run_id) = pending.pop() {
        if !visited.insert(run_id) {
            return Err(PhoenixError::Storage(
                "persisted run ancestry contains a cycle or duplicate child".into(),
            ));
        }
        if visited.len() > MAX_RUNS {
            return Err(PhoenixError::Unavailable(format!(
                "run subtree exceeds the {MAX_RUNS}-run budget accounting limit"
            )));
        }
        let mut after_seq = 0_i64;
        loop {
            let events = repository
                .list_events_after(run_id, after_seq, EVENT_PAGE_LIMIT)
                .await?;
            if events.is_empty() {
                break;
            }
            let last_seq = events.last().map(|event| event.seq).unwrap_or(after_seq);
            if last_seq <= after_seq {
                return Err(PhoenixError::Storage(
                    "run event pagination did not advance its cursor".into(),
                ));
            }
            for event in &events {
                if event.kind == "tool.requested" {
                    count = count.checked_add(1).ok_or_else(|| {
                        PhoenixError::Storage("subtree tool-call count overflowed".into())
                    })?;
                }
            }
            after_seq = last_seq;
            if events.len() < EVENT_PAGE_LIMIT {
                break;
            }
        }
        let mut cursor: Option<(String, String)> = None;
        loop {
            let children = repository
                .list_child_run_activity_page(
                    run_id,
                    cursor
                        .as_ref()
                        .map(|(created_at, id)| (created_at.as_str(), id.as_str())),
                    CHILD_PAGE_LIMIT,
                )
                .await?;
            if children.is_empty() {
                break;
            }
            let next = children
                .last()
                .map(|child| (child.run.created_at.clone(), child.run.id.clone()));
            if next.as_ref() == cursor.as_ref() {
                return Err(PhoenixError::Storage(
                    "child run pagination did not advance its cursor".into(),
                ));
            }
            for child in children.into_iter().rev() {
                let child_id =
                    child
                        .run
                        .id
                        .parse()
                        .map_err(|error: phoenix_core::ids::IdParseError| {
                            PhoenixError::Storage(format!("child run has an invalid id: {error}"))
                        })?;
                pending.push(child_id);
            }
            cursor = next;
            if cursor.is_none() {
                return Err(PhoenixError::Storage(
                    "child run page was missing its cursor row".into(),
                ));
            }
        }
    }
    Ok(count)
}

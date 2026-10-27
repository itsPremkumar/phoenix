//! Backend-neutral run status and event replay contract.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, RunState, ThreadId};
use std::sync::Arc;

use crate::{
    ChildRunActivity, EventRow, OwnedResource, RunRecoverySummary, RunRow, Store, LEGACY_OWNER,
};

#[async_trait]
pub trait RunRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRepository>;

    /// Reconcile non-terminal runs left behind by a stopped process before accepting work.
    async fn recover_in_flight_runs(&self) -> Result<RunRecoverySummary>;

    async fn create_run_with_parent(
        &self,
        id: RunId,
        thread_id: ThreadId,
        input: &str,
        parent_run_id: Option<RunId>,
    ) -> Result<()>;
    async fn get_run(&self, id: RunId) -> Result<Option<RunRow>>;
    /// List recent runs visible to this repository owner, newest first.
    async fn list_runs(&self, limit: usize) -> Result<Vec<RunRow>>;
    /// List runs in an owned thread, newest first, with a bounded result size.
    async fn list_runs_for_thread(&self, thread_id: ThreadId, limit: usize) -> Result<Vec<RunRow>>;
    /// List non-terminal runs, newest first, visible to this repository owner.
    async fn list_active_runs(&self) -> Result<Vec<RunRow>>;
    /// Count completed and unsuccessful runs visible to this repository owner.
    async fn count_run_outcomes(&self) -> Result<(i64, i64)>;
    async fn set_run_agent(&self, id: RunId, agent_id: &str) -> Result<()>;
    /// Record Phoenix's coarse failure classification on a terminal run.
    async fn classify_run_failure(&self, id: RunId, class: &str) -> Result<bool>;
    async fn transition_state(
        &self,
        id: RunId,
        next_state: RunState,
        error: Option<&str>,
    ) -> Result<()>;
    /// Complete a run and persist its bounded final response in one transaction.
    async fn complete_run_with_output(&self, id: RunId, output: &str) -> Result<()>;
    /// Persist an idempotent cancellation request.
    async fn request_run_cancellation(&self, id: RunId) -> Result<()>;
    async fn append_event(&self, event: &EventRow) -> Result<i64>;
    async fn list_events_after(
        &self,
        id: RunId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<EventRow>>;
    async fn latest_event_seq(&self, id: RunId) -> Result<i64>;
    /// Read the newest journal event of one kind, if present.
    async fn latest_event_kind(&self, id: RunId, kind: &str) -> Result<Option<EventRow>>;
    /// List direct child runs and each child's latest bounded progress event.
    async fn list_child_run_activity(
        &self,
        id: RunId,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>>;
    /// Append a bounded, rate-limited delegated-agent progress note.
    async fn append_agent_progress(&self, id: RunId, note: &str) -> Result<bool>;
    /// Append an alive heartbeat independently of the bounded progress-note budget.
    /// Implementations that do not distinguish heartbeat events retain a compatible default.
    async fn append_agent_heartbeat(&self, id: RunId, note: &str) -> Result<bool> {
        self.append_agent_progress(id, note).await
    }
}

#[async_trait]
impl RunRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRepository> {
        Arc::new(ScopedSqliteRunRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn recover_in_flight_runs(&self) -> Result<RunRecoverySummary> {
        Store::recover_in_flight_runs(self).await
    }

    async fn create_run_with_parent(
        &self,
        id: RunId,
        thread_id: ThreadId,
        input: &str,
        parent_run_id: Option<RunId>,
    ) -> Result<()> {
        Store::create_run_with_parent(self, id, thread_id, input, parent_run_id).await
    }

    async fn get_run(&self, id: RunId) -> Result<Option<RunRow>> {
        Store::get_run(self, id).await
    }

    async fn list_runs(&self, limit: usize) -> Result<Vec<RunRow>> {
        Store::list_runs(self, limit).await
    }

    async fn list_runs_for_thread(&self, thread_id: ThreadId, limit: usize) -> Result<Vec<RunRow>> {
        Store::list_runs_for_thread(self, thread_id, limit).await
    }

    async fn list_active_runs(&self) -> Result<Vec<RunRow>> {
        Store::list_active_runs(self).await
    }

    async fn count_run_outcomes(&self) -> Result<(i64, i64)> {
        Store::count_run_outcomes(self).await
    }

    async fn set_run_agent(&self, id: RunId, agent_id: &str) -> Result<()> {
        Store::set_run_agent(self, id, agent_id).await
    }

    async fn classify_run_failure(&self, id: RunId, class: &str) -> Result<bool> {
        let changed = Store::set_run_failure_class(self, id, class).await?;
        // Keep the older failure-kind projection in step so failure_counts and the run
        // detail surface agree on why the run stopped.
        Store::classify_run_failure(self, &id.to_string(), class, None).await?;
        Ok(changed)
    }

    async fn transition_state(
        &self,
        id: RunId,
        next_state: RunState,
        error: Option<&str>,
    ) -> Result<()> {
        Store::transition_run_state_with_error(self, id, next_state, error.map(str::to_string))
            .await
    }

    async fn complete_run_with_output(&self, id: RunId, output: &str) -> Result<()> {
        Store::complete_run_with_output(self, id, output).await
    }

    async fn request_run_cancellation(&self, id: RunId) -> Result<()> {
        Store::request_run_cancellation(self, id).await
    }

    async fn append_event(&self, event: &EventRow) -> Result<i64> {
        Store::append_event(self, event).await
    }

    async fn list_events_after(
        &self,
        id: RunId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<EventRow>> {
        Store::list_events_after(self, id, after_seq, limit).await
    }

    async fn latest_event_seq(&self, id: RunId) -> Result<i64> {
        Store::latest_event_seq(self, id).await
    }

    async fn latest_event_kind(&self, id: RunId, kind: &str) -> Result<Option<EventRow>> {
        Store::latest_run_event_kind(self, id, kind).await
    }

    async fn list_child_run_activity(
        &self,
        id: RunId,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>> {
        Store::list_child_run_activity(self, id, limit).await
    }

    async fn append_agent_progress(&self, id: RunId, note: &str) -> Result<bool> {
        Store::append_agent_progress(self, id, note).await
    }

    async fn append_agent_heartbeat(&self, id: RunId, note: &str) -> Result<bool> {
        Store::append_agent_heartbeat(self, id, note).await
    }
}

struct ScopedSqliteRunRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteRunRepository {
    async fn can_read(&self, id: RunId) -> Result<bool> {
        Ok(matches!(
            self.store
                .resource_owner(OwnedResource::Runs, &id.to_string())
                .await?,
            Some(owner) if owner == LEGACY_OWNER || owner == self.owner_id
        ))
    }
}

#[async_trait]
impl RunRepository for ScopedSqliteRunRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn recover_in_flight_runs(&self) -> Result<RunRecoverySummary> {
        // Startup recovery is installation-wide, not request-scoped. Keep the
        // SQLite compatibility behavior until the runtime has one recovery owner.
        Store::recover_in_flight_runs(&self.store).await
    }

    async fn create_run_with_parent(
        &self,
        id: RunId,
        thread_id: ThreadId,
        input: &str,
        parent_run_id: Option<RunId>,
    ) -> Result<()> {
        let thread_owner = self
            .store
            .resource_owner(OwnedResource::Threads, &thread_id.to_string())
            .await?;
        let can_create = thread_owner
            .as_deref()
            .is_some_and(|owner| owner == LEGACY_OWNER || owner == self.owner_id);
        if !can_create {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        if let Some(parent_run_id) = parent_run_id {
            if !self.can_read(parent_run_id).await? {
                return Err(PhoenixError::NotFound {
                    entity: "run",
                    id: parent_run_id.to_string(),
                });
            }
        }
        Store::create_run_with_parent(&self.store, id, thread_id, input, parent_run_id).await
    }

    async fn get_run(&self, id: RunId) -> Result<Option<RunRow>> {
        if self.can_read(id).await? {
            self.store.get_run(id).await
        } else {
            Ok(None)
        }
    }

    async fn list_runs(&self, limit: usize) -> Result<Vec<RunRow>> {
        let mut visible = Vec::new();
        for run in self.store.list_runs(10_000).await? {
            let Ok(run_id) = run.id.parse::<RunId>() else {
                continue;
            };
            if self.can_read(run_id).await? {
                visible.push(run);
                if visible.len() >= limit.clamp(1, 10_000) {
                    break;
                }
            }
        }
        Ok(visible)
    }

    async fn list_runs_for_thread(&self, thread_id: ThreadId, limit: usize) -> Result<Vec<RunRow>> {
        let thread_id_string = thread_id.to_string();
        match self
            .store
            .resource_owner(OwnedResource::Threads, &thread_id_string)
            .await?
        {
            Some(owner) if owner == LEGACY_OWNER || owner == self.owner_id => {}
            Some(_) | None => {
                return Err(PhoenixError::NotFound {
                    entity: "thread",
                    id: thread_id_string,
                });
            }
        }

        let mut visible = Vec::new();
        for run in self.store.list_runs_for_thread(thread_id, limit).await? {
            let Ok(run_id) = run.id.parse::<RunId>() else {
                continue;
            };
            if self.can_read(run_id).await? {
                visible.push(run);
            }
        }
        Ok(visible)
    }

    async fn list_active_runs(&self) -> Result<Vec<RunRow>> {
        let mut visible = Vec::new();
        for run in self.store.list_active_runs().await? {
            let Ok(run_id) = run.id.parse::<RunId>() else {
                continue;
            };
            if self.can_read(run_id).await? {
                visible.push(run);
            }
        }
        Ok(visible)
    }

    async fn count_run_outcomes(&self) -> Result<(i64, i64)> {
        self.store
            .count_run_outcomes_for_owner(&self.owner_id)
            .await
    }

    async fn set_run_agent(&self, id: RunId, agent_id: &str) -> Result<()> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store.set_run_agent(id, agent_id).await
    }

    async fn classify_run_failure(&self, id: RunId, class: &str) -> Result<bool> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        let changed = Store::set_run_failure_class(&self.store, id, class).await?;
        Store::classify_run_failure(&self.store, &id.to_string(), class, None).await?;
        Ok(changed)
    }

    async fn transition_state(
        &self,
        id: RunId,
        next_state: RunState,
        error: Option<&str>,
    ) -> Result<()> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store
            .transition_run_state_with_error(id, next_state, error.map(str::to_string))
            .await
    }

    async fn complete_run_with_output(&self, id: RunId, output: &str) -> Result<()> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store.complete_run_with_output(id, output).await
    }

    async fn request_run_cancellation(&self, id: RunId) -> Result<()> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store.request_run_cancellation(id).await
    }

    async fn append_event(&self, event: &EventRow) -> Result<i64> {
        let run_id = event
            .run_id
            .parse::<RunId>()
            .map_err(|_| PhoenixError::Invalid("invalid run id".into()))?;
        if !self.can_read(run_id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: event.run_id.clone(),
            });
        }
        self.store.append_event(event).await
    }

    async fn list_events_after(
        &self,
        id: RunId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<EventRow>> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store.list_events_after(id, after_seq, limit).await
    }

    async fn latest_event_seq(&self, id: RunId) -> Result<i64> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store.latest_event_seq(id).await
    }

    async fn latest_event_kind(&self, id: RunId, kind: &str) -> Result<Option<EventRow>> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store.latest_run_event_kind(id, kind).await
    }

    async fn list_child_run_activity(
        &self,
        id: RunId,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        let mut children = self.store.list_child_run_activity(id, limit).await?;
        let mut visible = Vec::with_capacity(children.len());
        for child in children.drain(..) {
            let Ok(child_id) = child.run.id.parse::<RunId>() else {
                continue;
            };
            if self.can_read(child_id).await? {
                visible.push(child);
            }
        }
        Ok(visible)
    }

    async fn append_agent_progress(&self, id: RunId, note: &str) -> Result<bool> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store.append_agent_progress(id, note).await
    }

    async fn append_agent_heartbeat(&self, id: RunId, note: &str) -> Result<bool> {
        if !self.can_read(id).await? {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        self.store.append_agent_heartbeat(id, note).await
    }
}

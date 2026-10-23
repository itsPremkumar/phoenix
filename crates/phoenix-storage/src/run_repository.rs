//! Backend-neutral run status and event replay contract.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, RunState, ThreadId};
use std::sync::Arc;

use crate::{EventRow, OwnedResource, RunRow, Store, LEGACY_OWNER};

#[async_trait]
pub trait RunRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRepository>;

    async fn create_run_with_parent(
        &self,
        id: RunId,
        thread_id: ThreadId,
        input: &str,
        parent_run_id: Option<RunId>,
    ) -> Result<()>;
    async fn get_run(&self, id: RunId) -> Result<Option<RunRow>>;
    async fn transition_state(
        &self,
        id: RunId,
        next_state: RunState,
        error: Option<&str>,
    ) -> Result<()>;
    async fn append_event(&self, event: &EventRow) -> Result<i64>;
    async fn list_events_after(
        &self,
        id: RunId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<EventRow>>;
    async fn latest_event_seq(&self, id: RunId) -> Result<i64>;
}

#[async_trait]
impl RunRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRepository> {
        Arc::new(ScopedSqliteRunRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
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

    async fn transition_state(
        &self,
        id: RunId,
        next_state: RunState,
        error: Option<&str>,
    ) -> Result<()> {
        Store::transition_run_state_with_error(self, id, next_state, error.map(str::to_string))
            .await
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
}

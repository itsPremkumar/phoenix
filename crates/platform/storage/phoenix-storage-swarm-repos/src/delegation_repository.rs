use crate::{DelegationRecord, DelegationRepository, DelegationStatus};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::Deserialize;
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue, Value};

use crate::repositories::common::storage_error;
use crate::SurrealEngine;

const TABLE: &str = "delegation_route";

// The link columns are declared `string`/`option<string>` by migration 0022,
// so the repository writes the record id's string form (`run:<key>`) and matches
// that same form in its queries. Stored rows therefore keep the table prefix and
// older rows written the same way still match.
#[derive(Debug, Deserialize, SurrealValue)]
struct RouteRow {
    record_id: String,
    owner_id: String,
    run_id: String,
    thread_id: String,
    child_run_id: Option<String>,
    backend: String,
    label: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    reasoning_effort: Option<String>,
    service_tier: Option<String>,
    fallback_providers: Option<Vec<String>>,
    task: String,
    status: String,
    error: Option<String>,
    duration_ms: Option<i64>,
    created_at: Datetime,
}

impl RouteRow {
    fn into_record(self) -> DelegationRecord {
        DelegationRecord {
            id: Some(self.record_id),
            run_id: link_key(&self.run_id),
            thread_id: link_key(&self.thread_id),
            child_run_id: self.child_run_id.map(|id| link_key(&id)),
            backend: self.backend,
            label: self.label,
            provider: self.provider,
            model: self.model,
            reasoning_effort: self.reasoning_effort,
            service_tier: self.service_tier,
            fallback_providers: self.fallback_providers.unwrap_or_default(),
            task: self.task,
            status: DelegationStatus::parse(&self.status).unwrap_or(DelegationStatus::Dispatched),
            error: self.error,
            duration_ms: self.duration_ms.unwrap_or_default().max(0) as u64,
            created_at: Some(self.created_at.to_string()),
        }
    }
}

/// The domain id of a stored link: the key after the table prefix
/// (`run:abc` -> `abc`), or the whole value when it carries no prefix.
fn link_key(stored: &str) -> String {
    match stored.split_once(':') {
        Some((_, key)) => key.to_owned(),
        None => stored.to_owned(),
    }
}

fn link(table: &str, key: &str) -> Result<String> {
    if key.trim().is_empty() {
        return Err(PhoenixError::Storage(format!(
            "a delegation route needs a non-empty {table} id"
        )));
    }
    // The schema declares the link columns as strings, so the stored form is
    // the record id's textual form (`table:key`).
    Ok(format!("{table}:{key}"))
}

#[derive(Clone)]
pub struct SurrealDelegationRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealDelegationRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }
}

#[async_trait]
impl DelegationRepository for SurrealDelegationRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn DelegationRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn record_delegation(&self, record: &DelegationRecord) -> Result<String> {
        let record_id = record
            .id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
        let run = link("run", &record.run_id)?;
        let thread = link("thread", &record.thread_id)?;
        let child = match &record.child_run_id {
            Some(child) => Some(link("run", child)?),
            None => None,
        };
        let rows: Vec<RecordIdRow> = self
            .engine
            .query_with(
                "CREATE type::record('delegation_route', $record_id) \
                 SET record_id = $record_id, owner_id = $owner, run_id = $run, \
                 thread_id = $thread, child_run_id = $child, backend = $backend, \
                 label = $label, provider = $provider, model = $model, \
                 reasoning_effort = $effort, service_tier = $tier, \
                 fallback_providers = $fallbacks, task = $task, status = $status, \
                 error = $error, duration_ms = $duration, created_at = time::now() \
                 RETURN record_id;",
                vec![
                    ("record_id", Value::from_t(record_id.clone())),
                    ("owner", Value::from_t(self.owner_id.clone())),
                    ("run", Value::from_t(run)),
                    ("thread", Value::from_t(thread)),
                    (
                        "child",
                        match child {
                            Some(child) => Value::from_t(child),
                            None => Value::None,
                        },
                    ),
                    ("backend", Value::from_t(record.backend.clone())),
                    ("label", optional_text(record.label.as_deref())),
                    ("provider", optional_text(record.provider.as_deref())),
                    ("model", optional_text(record.model.as_deref())),
                    ("effort", optional_text(record.reasoning_effort.as_deref())),
                    ("tier", optional_text(record.service_tier.as_deref())),
                    (
                        "fallbacks",
                        Value::from_t(record.fallback_providers.clone()),
                    ),
                    (
                        "task",
                        Value::from_t(bounded_task(&record.task).to_string()),
                    ),
                    ("status", Value::from_t(record.status.as_str().to_string())),
                    ("error", optional_text(record.error.as_deref())),
                    (
                        "duration",
                        Value::from_t(record.duration_ms.min(i64::MAX as u64) as i64),
                    ),
                ],
            )
            .await
            .map_err(storage_error)?;
        let written = rows
            .first()
            .map(|row| row.record_id.clone())
            .unwrap_or(record_id);
        Ok(written)
    }

    async fn update_delegation(
        &self,
        id: &str,
        status: DelegationStatus,
        error: Option<&str>,
        duration_ms: u64,
    ) -> Result<()> {
        if id.trim().is_empty() {
            return Err(PhoenixError::Storage(
                "a delegation route id must not be empty".into(),
            ));
        }
        let rows: Vec<RecordIdRow> = self
            .engine
            .query_with(
                "UPDATE $id SET status = $status, error = $error, duration_ms = $duration \
                 WHERE owner_id = $owner RETURN record_id;",
                vec![
                    ("id", Value::from_t(RecordId::new(TABLE, id))),
                    ("status", Value::from_t(status.as_str().to_string())),
                    ("error", optional_text(error)),
                    (
                        "duration",
                        Value::from_t(duration_ms.min(i64::MAX as u64) as i64),
                    ),
                    ("owner", Value::from_t(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage_error)?;
        if rows.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "delegation_route",
                id: id.to_string(),
            });
        }
        Ok(())
    }

    async fn list_delegations(&self, run_id: &str) -> Result<Vec<DelegationRecord>> {
        let rows: Vec<RouteRow> = self
            .engine
            .query_with(
                "SELECT * FROM delegation_route WHERE owner_id = $owner AND run_id = $run \
                 ORDER BY created_at ASC, record_id ASC;",
                vec![
                    ("owner", Value::from_t(self.owner_id.clone())),
                    ("run", Value::from_t(link("run", run_id)?)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(RouteRow::into_record).collect())
    }

    async fn list_thread_delegations(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<DelegationRecord>> {
        let rows: Vec<RouteRow> = self
            .engine
            .query_with(
                "SELECT * FROM delegation_route WHERE owner_id = $owner AND thread_id = $thread \
                 ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
                vec![
                    ("owner", Value::from_t(self.owner_id.clone())),
                    ("thread", Value::from_t(link("thread", thread_id)?)),
                    ("limit", Value::from_t(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        let mut records: Vec<DelegationRecord> = rows
            .into_iter()
            .map(RouteRow::into_record)
            .collect();
        records.reverse();
        Ok(records)
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
struct RecordIdRow {
    record_id: String,
}

fn optional_text(value: Option<&str>) -> Value {
    crate::repositories::common::optional_text(value)
}

fn bounded_task(task: &str) -> &str {
    if task.len() <= 8 * 1024 {
        return task;
    }
    let mut end = 8 * 1024;
    while !task.is_char_boundary(end) {
        end -= 1;
    }
    &task[..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DelegationRecord;

    fn record(run: &str, thread: &str, backend: &str) -> DelegationRecord {
        DelegationRecord {
            id: None,
            run_id: run.into(),
            thread_id: thread.into(),
            child_run_id: Some("run-child".into()),
            backend: backend.into(),
            label: Some("deep run".into()),
            provider: Some("openai-compatible".into()),
            model: Some("gpt-4o-mini".into()),
            reasoning_effort: Some("high".into()),
            service_tier: Some("fast".into()),
            fallback_providers: vec!["anthropic".into()],
            task: "summarise the diff".into(),
            status: DelegationStatus::Dispatched,
            error: None,
            duration_ms: 0,
            created_at: None,
        }
    }

    #[tokio::test]
    async fn delegation_routes_round_trip_and_settle() {
        let engine = crate::SurrealEngine::open_isolated().await.expect("engine");
        engine
            .execute(
                "CREATE thread SET record_id = 'thread-1', owner_id = 'owner-a', title = 't', \
                 created_at = time::now(), updated_at = time::now();",
            )
            .await
            .expect("thread row");
        engine
            .execute(
                "CREATE run SET record_id = 'run-1', owner_id = 'owner-a', state = 'running', \
                 started_at = time::now(), steps = 0, created_at = time::now();",
            )
            .await
            .expect("run row");
        engine
            .execute(
                "CREATE run SET record_id = 'run-child', owner_id = 'owner-a', state = 'running', \
                 started_at = time::now(), steps = 0, created_at = time::now();",
            )
            .await
            .expect("child run row");

        let repository = SurrealDelegationRepository::new(engine, "owner-a");
        let id = repository
            .record_delegation(&record("run-1", "thread-1", "advanced"))
            .await
            .expect("route recorded");

        let listed = repository.list_delegations("run-1").await.expect("listed");
        assert_eq!(listed.len(), 1);
        let row = &listed[0];
        assert_eq!(row.backend, "advanced");
        assert_eq!(row.model.as_deref(), Some("gpt-4o-mini"));
        assert_eq!(row.service_tier.as_deref(), Some("fast"));
        assert_eq!(row.status, DelegationStatus::Dispatched);
        assert_eq!(row.child_run_id.as_deref(), Some("run-child"));

        repository
            .update_delegation(&id, DelegationStatus::Completed, None, 12_345)
            .await
            .expect("settled");
        let listed = repository.list_delegations("run-1").await.expect("listed");
        assert_eq!(listed[0].status, DelegationStatus::Completed);
        assert_eq!(listed[0].duration_ms, 12_345);

        let other = SurrealDelegationRepository::new(
            crate::SurrealEngine::open_isolated().await.expect("engine"),
            "owner-b",
        );
        assert!(other.list_delegations("run-1").await.unwrap().is_empty());

        let scoped = repository.scoped_to("owner-a");
        assert_eq!(scoped.list_delegations("run-1").await.unwrap().len(), 1);
    }
}

use std::sync::Arc;

use crate::contracts::{Delivery, Job, JobRepository};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use sha2::{Digest, Sha256};
use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::{optional, value};
use crate::{SurrealEngine, SurrealError};

#[derive(Clone, SurrealValue)]
struct JobRecord {
    record_id: String,
    owner_id: String,
    kind: String,
    state: String,
    run_id: Option<String>,
    thread_id: Option<String>,
    detail: Option<String>,
    error: Option<String>,
    created_at: String,
    started_at: Option<String>,
    ended_at: Option<String>,
}

impl JobRecord {
    fn row(self) -> Job {
        Job {
            id: self.record_id,
            kind: self.kind,
            state: self.state,
            run_id: self.run_id,
            thread_id: self.thread_id,
            detail: self.detail,
            error: self.error,
            created_at: self.created_at,
            started_at: self.started_at,
            ended_at: self.ended_at,
        }
    }
}

#[derive(Clone, SurrealValue)]
struct Receipt {
    record_id: String,
    owner_id: String,
    run_id: String,
    kind: String,
    target: Option<String>,
    detail: Option<String>,
    created_at: String,
}

impl Receipt {
    fn row(self) -> Delivery {
        Delivery {
            id: self.record_id,
            run_id: self.run_id,
            kind: self.kind,
            target: self.target,
            detail: self.detail,
            created_at: self.created_at,
        }
    }
}

fn query_error(error: impl std::fmt::Display) -> SurrealError {
    SurrealError::Query(error.to_string())
}

/// A receipt write may be retried on a write conflict or on SurrealDB's
/// duplicate-key race (`already exists`): the second attempt reads the row the
/// competing writer committed instead of creating it again.
fn is_retryable_receipt(error: &SurrealError) -> bool {
    error.is_conflict()
        || error
            .to_string()
            .to_ascii_lowercase()
            .contains("already exists")
}

#[derive(Clone)]
pub struct SurrealJobRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealJobRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);
    fn kind(kind: &str, detail: Option<&str>) -> Result<()> {
        if kind.trim().is_empty()
            || kind.len() > 64
            || detail.is_some_and(|text| text.len() > 64 * 1024)
        {
            return Err(PhoenixError::Invalid(
                "job/delivery kind or detail exceeds its size limit".into(),
            ));
        }
        Ok(())
    }

    async fn receipt_once(
        &self,
        receipt: Receipt,
        id: RecordId,
    ) -> std::result::Result<(Delivery, bool), SurrealError> {
        self.engine
            .transaction(move |tx| {
                Box::pin(async move {
                    crate::repositories::references::verify_run_thread(
                        tx,
                        &receipt.owner_id,
                        Some(&receipt.run_id),
                        None,
                    )
                    .await?;
                    let mut response = tx
                        .query("SELECT * FROM $id WHERE owner_id = $owner;")
                        .bind(("id", value(id.clone())))
                        .bind(("owner", value(receipt.owner_id.clone())))
                        .await
                        .map_err(query_error)?
                        .check()
                        .map_err(query_error)?;
                    if let Some(existing) = response
                        .take::<Vec<Receipt>>(0)
                        .map_err(query_error)?
                        .into_iter()
                        .next()
                    {
                        return Ok((existing.row(), true));
                    }
                    tx.query("CREATE $id CONTENT $receipt;")
                        .bind(("id", value(id)))
                        .bind(("receipt", value(receipt.clone())))
                        .await
                        .map_err(query_error)?
                        .check()
                        .map_err(query_error)?;
                    Ok((receipt.row(), false))
                })
            })
            .await
    }
}

#[async_trait]
impl JobRepository for SurrealJobRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn JobRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn create(
        &self,
        kind: &str,
        run_id: Option<RunId>,
        thread_id: Option<ThreadId>,
        detail: Option<&str>,
    ) -> Result<Job> {
        Self::kind(kind, detail)?;
        let row = JobRecord {
            record_id: phoenix_core::EventId::new().to_string(),
            owner_id: self.owner_id.clone(),
            kind: kind.trim().into(),
            state: "pending".into(),
            run_id: run_id.map(|id| id.to_string()),
            thread_id: thread_id.map(|id| id.to_string()),
            detail: detail.map(str::to_owned),
            error: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            started_at: None,
            ended_at: None,
        };
        let saved = row.clone();
        self.engine
            .transaction(move |tx| {
                Box::pin(async move {
                    crate::repositories::references::verify_run_thread(
                        tx,
                        &saved.owner_id,
                        saved.run_id.as_deref(),
                        saved.thread_id.as_deref(),
                    )
                    .await?;
                    tx.query("CREATE $id CONTENT $job;")
                        .bind((
                            "id",
                            value(RecordId::new("execution_job", saved.record_id.as_str())),
                        ))
                        .bind(("job", value(saved)))
                        .await
                        .map_err(query_error)?
                        .check()
                        .map_err(query_error)?;
                    Ok(())
                })
            })
            .await?;
        Ok(row.row())
    }

    async fn set_state(&self, id: &str, state: &str, error: Option<&str>) -> Result<bool> {
        if !matches!(
            state,
            "pending" | "running" | "completed" | "failed" | "cancelled"
        ) || error.is_some_and(|text| text.len() > 4096)
        {
            return Err(PhoenixError::Invalid(
                "invalid job state or oversized error".into(),
            ));
        }
        let rows: Vec<JobRecord> = self.engine.query_with(
            "UPDATE execution_job SET state = $state, error = $error, started_at = IF $state = 'running' { started_at ?? $now } ELSE { started_at }, ended_at = IF $state IN ['completed','failed','cancelled'] { ended_at ?? $now } ELSE { ended_at } WHERE record_id = $id AND owner_id = $owner AND (state IN ['pending','running'] OR state = $state) RETURN AFTER;",
            vec![("state", value(state)), ("error", optional(error.map(str::to_owned))), ("now", value(chrono::Utc::now().to_rfc3339())),
                ("id", value(id)), ("owner", value(self.owner_id.clone()))]).await?;
        Ok(!rows.is_empty())
    }

    async fn list(&self, state: Option<&str>, limit: usize) -> Result<Vec<Job>> {
        let rows: Vec<JobRecord> = self.engine.query_with(
            "SELECT * FROM execution_job WHERE owner_id = $owner AND ($state = NONE OR state = $state) ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("state", optional(state.map(str::to_owned))), ("limit", value(limit.clamp(1, 500) as i64))]).await?;
        Ok(rows.into_iter().map(JobRecord::row).collect())
    }

    async fn record_delivery(
        &self,
        run_id: RunId,
        kind: &str,
        target: Option<&str>,
        detail: Option<&str>,
    ) -> Result<(Delivery, bool)> {
        Self::kind(kind, detail)?;
        if target.is_some_and(|text| text.len() > 4096) {
            return Err(PhoenixError::Invalid(
                "delivery target exceeds 4096 bytes".into(),
            ));
        }
        let receipt = Receipt {
            record_id: phoenix_core::EventId::new().to_string(),
            owner_id: self.owner_id.clone(),
            run_id: run_id.to_string(),
            kind: kind.trim().into(),
            target: target.map(str::to_owned),
            detail: detail.map(str::to_owned),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let identity = serde_json::to_vec(&(&receipt.owner_id, &receipt.run_id, &receipt.kind))
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let id = RecordId::new(
            "execution_delivery",
            format!("{:x}", Sha256::digest(identity)),
        );
        let mut attempt = 0;
        loop {
            match self.receipt_once(receipt.clone(), id.clone()).await {
                Ok(outcome) => return Ok(outcome),
                Err(error) if attempt < 3 && is_retryable_receipt(&error) => {
                    tokio::time::sleep(std::time::Duration::from_millis(10 << attempt)).await;
                    attempt += 1;
                }
                Err(error) if is_retryable_receipt(&error) => {
                    return Err(SurrealError::Transaction(
                        "retry budget exhausted for execution delivery receipt".into(),
                    )
                    .into());
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    async fn deliveries(&self, run_id: RunId) -> Result<Vec<Delivery>> {
        let rows: Vec<Receipt> = self.engine.query_with(
            "SELECT * FROM execution_delivery WHERE owner_id = $owner AND run_id = $run ORDER BY created_at ASC, record_id ASC LIMIT 501;",
            vec![("owner", value(self.owner_id.clone())), ("run", value(run_id.to_string()))]).await?;
        if rows.len() > 500 {
            return Err(PhoenixError::Invalid(
                "delivery history exceeds this read's 500-receipt limit".into(),
            ));
        }
        Ok(rows.into_iter().map(Receipt::row).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bounded receipt retry used to end in `unreachable!`: if every
    /// attempt conflicted, the process panicked instead of reporting the
    /// exhausted budget. An always-conflicting write drives all four attempts;
    /// the call must return the typed exhaustion error.
    #[tokio::test]
    async fn an_exhausted_retry_returns_an_error_instead_of_panicking() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let repository = SurrealJobRepository::new(engine.clone(), "retry-owner");
        let run_id = RunId::new();
        engine
            .execute_with(
                "CREATE $id SET record_id = $key, owner_id = $owner, thread_id = NONE, \
                 state = 'running', created_at = time::now(), started_at = time::now();",
                vec![
                    ("id", value(RecordId::new("run", run_id.to_string()))),
                    ("key", value(run_id.to_string())),
                    ("owner", value("retry-owner".to_string())),
                ],
            )
            .await
            .expect("seed the referenced run");
        engine
            .execute(
                "DEFINE EVENT IF NOT EXISTS injected_delivery_conflict \
                 ON TABLE execution_delivery WHEN $event = 'CREATE' \
                 THEN { THROW 'injected transaction conflict: can be retried'; };",
            )
            .await
            .expect("define the injecting event");
        let error = repository
            .record_delivery(run_id, "notification", None, None)
            .await
            .expect_err("an exhausted retry returns an error");
        assert!(
            error
                .to_string()
                .contains("retry budget exhausted for execution delivery receipt"),
            "the terminal is a typed error, not a panic: {error}"
        );
    }
}

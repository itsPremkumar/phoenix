use surrealdb::engine::any::Any;
use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::value;
use crate::{SurrealError, SurrealResult};

#[derive(SurrealValue)]
struct RunContext {
    thread_id: Option<RecordId>,
}
#[derive(SurrealValue)]
struct ThreadContext {
    record_id: String,
}

/// Verify that a referenced run exists and is owned by the given owner.
async fn verify_run_exists(
    tx: &mut surrealdb::method::Transaction<Any>,
    owner: &str,
    run_id: &str,
) -> SurrealResult<()> {
    let mut response = tx
        .query("SELECT thread_id FROM $run WHERE owner_id = $owner;")
        .bind(("run", value(RecordId::new("run", run_id))))
        .bind(("owner", value(owner)))
        .await
        .map_err(|e| SurrealError::Query(e.to_string()))?
        .check()
        .map_err(|e| SurrealError::Query(e.to_string()))?;
    let row = response
        .take::<Vec<RunContext>>(0)
        .map_err(|e| SurrealError::Record(e.to_string()))?
        .into_iter()
        .next();
    if row.is_none() {
        return Err(SurrealError::Record(
            "referenced run does not exist for owner".into(),
        ));
    }
    Ok(())
}

/// Verify that a referenced thread exists and is owned by the given owner.
async fn verify_thread_exists(
    tx: &mut surrealdb::method::Transaction<Any>,
    owner: &str,
    thread_id: &str,
) -> SurrealResult<()> {
    let mut response = tx
        .query("SELECT record_id FROM $thread WHERE owner_id = $owner;")
        .bind(("thread", value(RecordId::new("thread", thread_id))))
        .bind(("owner", value(owner)))
        .await
        .map_err(|e| SurrealError::Query(e.to_string()))?
        .check()
        .map_err(|e| SurrealError::Query(e.to_string()))?;
    if response
        .take::<Vec<ThreadContext>>(0)
        .map_err(|e| SurrealError::Record(e.to_string()))?
        .is_empty()
    {
        return Err(SurrealError::Record(
            "referenced thread does not exist for owner".into(),
        ));
    }
    Ok(())
}

pub async fn verify_run_thread(
    tx: &mut surrealdb::method::Transaction<Any>,
    owner: &str,
    run_id: Option<&str>,
    thread_id: Option<&str>,
) -> SurrealResult<()> {
    if let Some(run) = run_id {
        verify_run_exists(tx, owner, run).await?;
    }
    if let Some(thread) = thread_id {
        verify_thread_exists(tx, owner, thread).await?;
    }
    Ok(())
}

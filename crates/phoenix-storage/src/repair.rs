//! The repair queue.
//!
//! A self-healing loop that cannot fix something writes down what it tried and what it
//! could not fix, and a human picks it up. The queue is durable so a handoff survives the
//! restart that follows a crash, and it is explicit so a loop cannot quietly give up.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{Row, params};

/// The outcome of one attempt.
pub const OUTCOME_PASSED: &str = "passed";

/// The outcome of an attempt that failed but failed in a way the loop understands.
pub const OUTCOME_FAILED: &str = "failed";

/// The outcome of an attempt that could not be run at all.
pub const OUTCOME_ERROR: &str = "error";

/// The state of a handoff nobody has taken yet.
pub const HANDOFF_OPEN: &str = "open";

/// The state of a handoff somebody has closed.
pub const HANDOFF_RESOLVED: &str = "resolved";

const ATTEMPT_COLUMNS: &str =
    "id, loop_id, iteration, command, outcome, failure_class, detail, created_at";

const HANDOFF_COLUMNS: &str =
    "id, loop_id, reason, summary, attempts, state, owner_id, created_at, resolved_at, resolution";

/// One attempt the loop made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairAttempt {
    /// The attempt's identifier.
    pub id: String,
    /// The loop the attempt belongs to.
    pub loop_id: String,
    /// The attempt number, starting at one.
    pub iteration: i64,
    /// The command the attempt ran.
    pub command: String,
    /// `passed`, `failed` or `error`.
    pub outcome: String,
    /// The class the failure was given, when the attempt failed.
    pub failure_class: Option<String>,
    /// What the attempt saw.
    pub detail: String,
    /// When the attempt was made.
    pub created_at: String,
}

/// One item in the human's queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairHandoff {
    /// The handoff's identifier.
    pub id: String,
    /// The loop that gave up.
    pub loop_id: String,
    /// Why the loop stopped trying.
    pub reason: String,
    /// What the loop saw, in the operator's terms.
    pub summary: String,
    /// How many attempts were made.
    pub attempts: i64,
    /// `open` or `resolved`.
    pub state: String,
    /// Who took it, once somebody does.
    pub owner_id: Option<String>,
    /// When it was opened.
    pub created_at: String,
    /// When it was closed.
    pub resolved_at: Option<String>,
    /// How it was closed.
    pub resolution: Option<String>,
}

/// Read one attempt.
fn attempt_row(row: &Row<'_>) -> rusqlite::Result<RepairAttempt> {
    Ok(RepairAttempt {
        id: row.get(0)?,
        loop_id: row.get(1)?,
        iteration: row.get(2)?,
        command: row.get(3)?,
        outcome: row.get(4)?,
        failure_class: row.get(5)?,
        detail: row.get(6)?,
        created_at: row.get(7)?,
    })
}

/// Read one handoff.
fn handoff_row(row: &Row<'_>) -> rusqlite::Result<RepairHandoff> {
    Ok(RepairHandoff {
        id: row.get(0)?,
        loop_id: row.get(1)?,
        reason: row.get(2)?,
        summary: row.get(3)?,
        attempts: row.get(4)?,
        state: row.get(5)?,
        owner_id: row.get(6)?,
        created_at: row.get(7)?,
        resolved_at: row.get(8)?,
        resolution: row.get(9)?,
    })
}

impl crate::Store {
    /// Record one attempt the loop made.
    pub async fn record_repair_attempt(
        &self,
        loop_id: &str,
        iteration: i64,
        command: &str,
        outcome: &str,
        failure_class: Option<&str>,
        detail: &str,
    ) -> Result<RepairAttempt> {
        if loop_id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a repair attempt needs a loop".into(),
            ));
        }
        if iteration < 1 {
            return Err(PhoenixError::Invalid(
                "a repair attempt is numbered from one".into(),
            ));
        }
        if !matches!(outcome, OUTCOME_PASSED | OUTCOME_FAILED | OUTCOME_ERROR) {
            return Err(PhoenixError::Invalid(format!(
                "a repair attempt outcome must be `{OUTCOME_PASSED}`, `{OUTCOME_FAILED}` or `{OUTCOME_ERROR}`"
            )));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_loop = loop_id.trim().to_string();
        let stored_command = command.to_string();
        let stored_outcome = outcome.to_string();
        let stored_failure_class = failure_class.map(|value| value.to_string());
        let stored_detail = detail.to_string();
        let stored_created_at = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO repair_attempts (id, loop_id, iteration, command, outcome, failure_class, detail, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![
                            stored_id,
                            stored_loop,
                            iteration,
                            stored_command,
                            stored_outcome,
                            stored_failure_class,
                            stored_detail,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(RepairAttempt {
            id,
            loop_id: loop_id.trim().to_string(),
            iteration,
            command: command.to_string(),
            outcome: outcome.to_string(),
            failure_class: failure_class.map(|value| value.to_string()),
            detail: detail.to_string(),
            created_at,
        })
    }

    /// The attempts of one loop, oldest first.
    pub async fn list_repair_attempts(
        &self,
        loop_id: &str,
        limit: usize,
    ) -> Result<Vec<RepairAttempt>> {
        let pool = self.pool.clone();
        let loop_id = loop_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ATTEMPT_COLUMNS} FROM repair_attempts WHERE loop_id = ?1 ORDER BY iteration ASC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![loop_id, limit.clamp(1, 500) as i64], attempt_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Open a handoff for a human.
    pub async fn open_repair_handoff(
        &self,
        loop_id: &str,
        reason: &str,
        summary: &str,
        attempts: i64,
    ) -> Result<RepairHandoff> {
        if loop_id.trim().is_empty() {
            return Err(PhoenixError::Invalid("a handoff needs a loop".into()));
        }
        if reason.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a handoff needs a reason: without one nobody can tell what to do with it".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_loop = loop_id.trim().to_string();
        let stored_reason = reason.trim().to_string();
        let stored_summary = summary.to_string();
        let stored_created_at = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO repair_handoffs (id, loop_id, reason, summary, attempts, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6)",
                        params![
                            stored_id,
                            stored_loop,
                            stored_reason,
                            stored_summary,
                            attempts,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(RepairHandoff {
            id,
            loop_id: loop_id.trim().to_string(),
            reason: reason.trim().to_string(),
            summary: summary.to_string(),
            attempts,
            state: HANDOFF_OPEN.to_string(),
            owner_id: None,
            created_at,
            resolved_at: None,
            resolution: None,
        })
    }

    /// The handoffs, newest first.
    pub async fn list_repair_handoffs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RepairHandoff>> {
        let pool = self.pool.clone();
        let state_filter = state_filter.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {HANDOFF_COLUMNS} FROM repair_handoffs WHERE (?1 IS NULL OR state = ?1) ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![state_filter, limit.clamp(1, 500) as i64],
                        handoff_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Take a handoff and close it.
    pub async fn resolve_repair_handoff(
        &self,
        id: &str,
        owner_id: &str,
        resolution: &str,
    ) -> Result<Option<RepairHandoff>> {
        if resolution.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a handoff needs a resolution: closing it without saying what was done hides the work".into(),
            ));
        }
        let pool = self.pool.clone();
        let id = id.trim().to_string();
        let owner_id = owner_id.trim().to_string();
        let resolution = resolution.trim().to_string();
        let resolved_at = chrono::Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE repair_handoffs SET state = 'resolved', owner_id = ?2, resolution = ?3, resolved_at = ?4 WHERE id = ?1 AND state = 'open'",
                        params![id, owner_id, resolution, resolved_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Ok(None);
                }
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {HANDOFF_COLUMNS} FROM repair_handoffs WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(Some(
                        handoff_row(row).map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    )),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn an_attempt_is_recorded_and_a_handoff_is_opened_and_closed() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("repair.db")).unwrap();
        store
            .record_repair_attempt(
                "loop-1",
                1,
                "cargo test",
                OUTCOME_FAILED,
                Some("test_failed"),
                "assertion failed",
            )
            .await
            .unwrap();
        let attempts = store.list_repair_attempts("loop-1", 10).await.unwrap();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].failure_class.as_deref(), Some("test_failed"));

        let handoff = store
            .open_repair_handoff(
                "loop-1",
                "the budget ran out",
                "the loop tried three times",
                3,
            )
            .await
            .unwrap();
        assert_eq!(handoff.state, HANDOFF_OPEN);
        let closed = store
            .resolve_repair_handoff(&handoff.id, "operator", "fixed by hand")
            .await
            .unwrap()
            .expect("the handoff is there to close");
        assert_eq!(closed.state, HANDOFF_RESOLVED);
        assert_eq!(closed.resolution.as_deref(), Some("fixed by hand"));
        assert!(
            store
                .list_repair_handoffs(Some(HANDOFF_OPEN), 10)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_handoff_without_a_reason_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("repair.db")).unwrap();
        assert!(
            store
                .open_repair_handoff("loop-1", "  ", "summary", 1)
                .await
                .is_err()
        );
    }
}

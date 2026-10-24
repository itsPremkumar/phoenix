//! Browser runs reuse the normal run/event journal, without a second execution engine.

use phoenix_core::{EventId, PhoenixError, Result, RunId, Severity, TaskId, ThreadId};
use rusqlite::{OptionalExtension, params};

use crate::{EventRow, Store, TaskRow};

impl Store {
    /// Claim an approval continuation once across HTTP retries and concurrent callers.
    /// The journal marker is durable; restarting the server never replays an unknown tool.
    pub async fn prepare_browser_resume(
        &self,
        approval: phoenix_core::ApprovalId,
    ) -> Result<(RunId, bool)> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let row = tx
                    .query_row(
                        "SELECT run_id, state, consumed_at FROM approvals WHERE id = ?1",
                        params![approval.to_string()],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, Option<String>>(2)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "approval",
                        id: approval.to_string(),
                    })?;
                let run = row
                    .0
                    .parse::<RunId>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let event_id = EventId::from_uuid(approval.as_uuid());
                let claimed = tx
                    .query_row(
                        "SELECT 1 FROM run_events WHERE id = ?1",
                        params![event_id.to_string()],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .is_some();
                if claimed || row.2.is_some() {
                    return Ok((run, false));
                }
                if !matches!(row.1.as_str(), "approved" | "denied") {
                    return Err(PhoenixError::PermissionDenied(
                        "decide this tool approval before resuming it".into(),
                    ));
                }
                let (state, cancelled) = tx
                    .query_row(
                        "SELECT state, cancel_requested FROM runs WHERE id = ?1",
                        params![run.to_string()],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if state != "ready" || cancelled {
                    return Err(PhoenixError::PermissionDenied(
                        "this run is not ready for approval continuation".into(),
                    ));
                }
                super::store::append_event_in_conn(
                    &tx,
                    &EventRow {
                        id: event_id.to_string(),
                        run_id: run.to_string(),
                        seq: 0,
                        kind: "chat.resuming".into(),
                        severity: Severity::Info.as_str().into(),
                        message: "Continuing the decided tool call on the same run".into(),
                        payload: serde_json::json!({"approval_id":approval,"segment_id":approval})
                            .to_string(),
                        created_at: chrono::Utc::now().to_rfc3339(),
                    },
                )?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok((run, true))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
    /// Accept a client-generated run ID once. An ambiguous HTTP retry must not repeat work.
    /// A reused ID is accepted only for exactly the same thread, input and model.
    pub async fn prepare_browser_run(
        &self,
        run: RunId,
        thread: ThreadId,
        content: &str,
        model: &str,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let content = content.to_owned();
        let model = model.to_owned();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let existing = tx.query_row(
                    "SELECT thread_id, input, model FROM runs WHERE id = ?1",
                    params![run.to_string()],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?)),
                ).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if let Some((existing_thread, input, existing_model)) = existing {
                    if existing_thread != thread.to_string() || input != content || existing_model.as_deref() != Some(&model) {
                        return Err(PhoenixError::Invalid("run ID is already bound to a different request".into()));
                    }
                    return Ok(false);
                }
                let exists = tx.query_row("SELECT 1 FROM threads WHERE id = ?1", params![thread.to_string()], |_| Ok(()))
                    .optional().map_err(|error| PhoenixError::Storage(error.to_string()))?.is_some();
                if !exists {
                    return Err(PhoenixError::NotFound { entity: "thread", id: thread.to_string() });
                }
                let active: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM runs WHERE thread_id = ?1 AND state NOT IN ('completed','failed','cancelled')",
                    params![thread.to_string()], |row| row.get(0),
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if active > 0 {
                    return Err(PhoenixError::Invalid("this thread already has an unfinished run; resume or stop it before sending another turn".into()));
                }
                let total: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM runs WHERE state NOT IN ('completed','failed','cancelled','paused')", [], |row| row.get(0),
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if total >= 128 {
                    return Err(PhoenixError::Unavailable("the local run admission limit has been reached".into()));
                }
                tx.execute(
                    "INSERT INTO runs(id, thread_id, state, input, model, created_at) VALUES (?1, ?2, 'created', ?3, ?4, datetime('now'))",
                    params![run.to_string(), thread.to_string(), content, model],
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                super::store::append_event_in_conn(&tx, &EventRow {
                    id: EventId::new().to_string(), run_id: run.to_string(), seq: 0,
                    kind: "chat.accepted".into(), severity: Severity::Info.as_str().into(),
                    message: "Browser turn accepted; reconnecting watches this same run".into(),
                    payload: serde_json::json!({"model": model, "thread_id": thread, "segment_id":run}).to_string(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })?;
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(true)
            })
        }).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the chosen catalog model so approval continuation does not switch to the default.
    pub async fn set_run_model(&self, run: RunId, model: &str) -> Result<()> {
        let pool = self.pool.clone();
        let model = model.to_owned();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE runs SET model = ?2 WHERE id = ?1",
                        params![run.to_string(), model],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::NotFound {
                        entity: "run",
                        id: run.to_string(),
                    });
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn latest_run_event_kind(&self, run: RunId, kind: &str) -> Result<Option<EventRow>> {
        let pool = self.pool.clone();
        let kind = kind.to_owned();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            connection.query_row(
                "SELECT id, run_id, seq, kind, severity, message, payload, created_at FROM run_events WHERE run_id = ?1 AND kind = ?2 ORDER BY seq DESC LIMIT 1",
                params![run.to_string(), kind],
                |row| Ok(EventRow { id: row.get(0)?, run_id: row.get(1)?, seq: row.get(2)?, kind: row.get(3)?, severity: row.get(4)?, message: row.get(5)?, payload: row.get(6)?, created_at: row.get(7)? }),
            ).optional().map_err(|error| PhoenixError::Storage(error.to_string()))
        })).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn task_for_run(&self, run: RunId) -> Result<Option<TaskRow>> {
        let pool = self.pool.clone();
        let task: Option<String> = tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT task_id FROM task_runs WHERE run_id = ?1 LIMIT 1",
                        params![run.to_string()],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        match task {
            Some(raw) => {
                self.get_task(
                    raw.parse::<TaskId>()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                )
                .await
            }
            None => Ok(None),
        }
    }

    /// Include decisions not yet consumed, allowing a refreshed browser to resume safely.
    pub async fn list_resumable_approvals(&self, limit: usize) -> Result<Vec<crate::ApprovalRow>> {
        self.list_pending_approvals(1).await?; // Expire stale decisions through the existing transaction.
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, run_id, thread_id, call_id, tool, args_json, argument_digest, risk, reason, state, created_at_rfc3339, expires_at, decided_at_rfc3339, actor, consumed_at, decision_scope FROM approvals WHERE state IN ('pending','approved','denied') AND consumed_at IS NULL AND julianday(expires_at) > julianday('now') ORDER BY created_at_rfc3339 LIMIT ?1",
            ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let rows = statement.query_map(params![limit.clamp(1, 200) as i64], super::store::approval_row_from_sql)
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            rows.collect::<std::result::Result<Vec<_>, _>>().map_err(|error| PhoenixError::Storage(error.to_string()))
        })).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_run_id_is_bound_once_and_unfinished_threads_reject_new_work() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("browser.db")).unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        let (a, b) = tokio::join!(
            store.prepare_browser_run(run, thread, "hi", "model"),
            store.prepare_browser_run(run, thread, "hi", "model")
        );
        assert_ne!(a.unwrap(), b.unwrap());
        assert!(
            store
                .prepare_browser_run(RunId::new(), thread, "hi", "model")
                .await
                .is_err()
        );
        assert!(
            store
                .prepare_browser_run(run, thread, "changed", "model")
                .await
                .is_err()
        );
        let events = store.list_events(run, 100).await.unwrap();
        assert_eq!(events.len(), 1);
    }

    #[tokio::test]
    async fn approval_resume_is_fenced_by_a_durable_journal_marker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("browser.db");
        let store = Store::new(&path).unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        store.create_run(run, thread, "hi").await.unwrap();
        store
            .transition_run_state(run, phoenix_core::RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run, phoenix_core::RunState::Running)
            .await
            .unwrap();
        let id = phoenix_core::ApprovalId::new();
        store
            .create_tool_approval(
                id,
                run,
                thread,
                "call",
                "fs_write",
                "{}",
                &"a".repeat(64),
                "mutating",
                "review",
                &(chrono::Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
                "{}",
            )
            .await
            .unwrap();
        store
            .decide_tool_approval(id, true, "operator", None, None)
            .await
            .unwrap();
        let (a, b) = tokio::join!(
            store.prepare_browser_resume(id),
            store.prepare_browser_resume(id)
        );
        assert_ne!(a.unwrap().1, b.unwrap().1);
        let reopened = Store::new(&path).unwrap();
        assert!(!reopened.prepare_browser_resume(id).await.unwrap().1);
    }
}

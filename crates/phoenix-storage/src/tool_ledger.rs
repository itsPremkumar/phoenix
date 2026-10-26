//! Write-ahead ledger for tool invocations.
//!
//! Phoenix dispatches tools that can change the world outside the process (writing files,
//! running shell commands, calling MCP servers). If the process stops between the side effect
//! and the transcript write, nothing in the transcript records that the call was attempted, so a
//! naive recovery would happily run it again and duplicate the effect.
//!
//! This module keeps a small, durable ledger that is committed *before* the tool runs:
//!
//! 1. [`Store::begin_tool_invocation`] inserts a `pending` row.
//! 2. The tool runs.
//! 3. [`Store::finish_tool_invocation`] records the terminal status.
//!
//! A `pending` row that survives a restart means the process stopped while the call was in
//! flight. [`Store::mark_pending_tool_invocations_indeterminate`] converts those rows to
//! `indeterminate` during startup recovery, and
//! [`Store::find_indeterminate_invocation`] then lets the agent refuse to replay the exact same
//! non-idempotent call.
//!
//! The ledger stores a digest of the arguments, never the arguments themselves, so it cannot leak
//! file contents, shell commands or secrets into a second copy of the transcript.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::ids::RunId;
use phoenix_core::{PhoenixError, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::store::Store;

/// Lifecycle status of one journaled tool invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolInvocationStatus {
    /// Committed before the tool ran; the process stopped before a terminal status was written.
    Pending,
    /// The tool ran and produced a successful result.
    Completed,
    /// The tool ran and reported an error.
    Failed,
    /// Policy, approval or a hook refused the call before it ran.
    Denied,
    /// The call was cancelled while it was running.
    Aborted,
    /// The process stopped while the call was in flight; the side effect is unknown.
    Indeterminate,
}

impl ToolInvocationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Denied => "denied",
            Self::Aborted => "aborted",
            Self::Indeterminate => "indeterminate",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => Self::Pending,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "denied" => Self::Denied,
            "aborted" => Self::Aborted,
            "indeterminate" => Self::Indeterminate,
            _ => return None,
        })
    }

    /// Whether the status is terminal for crash-recovery purposes.
    pub fn is_terminal(self) -> bool {
        !matches!(self, Self::Pending)
    }
}

/// One durable row of the tool invocation ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolInvocationRow {
    pub id: String,
    pub run_id: String,
    pub call_id: String,
    pub tool: String,
    pub args_digest: String,
    /// Whether the tool declares that it can be retried without duplicating side effects.
    pub retry_safe: bool,
    pub status: ToolInvocationStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
}

/// Append-only human review of an invocation whose external effect is uncertain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolEffectReconciliation {
    pub id: String,
    pub run_id: String,
    pub call_id: String,
    /// `applied`, `not_applied`, or `still_uncertain`.
    pub disposition: String,
    pub reviewer: String,
    pub reason: String,
    pub evidence: serde_json::Value,
    pub created_at: String,
}

/// Canonical, order-independent serialization of tool arguments.
///
/// `serde_json::Value` preserves insertion order when the `preserve_order` feature is enabled by
/// another crate in the workspace, so the digest is computed over an explicitly sorted encoding
/// instead of the raw value text.
pub fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(object) => {
            let sorted: BTreeMap<&String, &serde_json::Value> = object.iter().collect();
            let mut out = String::from("{");
            for (index, (key, item)) in sorted.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".into()));
                out.push(':');
                out.push_str(&canonical_json(item));
            }
            out.push('}');
            out
        }
        serde_json::Value::Array(items) => {
            let mut out = String::from("[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&canonical_json(item));
            }
            out.push(']');
            out
        }
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".into()),
    }
}

/// Stable digest of a tool's arguments, used to detect an exact replay after a crash.
pub fn args_digest(arguments: &serde_json::Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_json(arguments).as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn row_from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<ToolInvocationRow> {
    let status: String = row.get(6)?;
    Ok(ToolInvocationRow {
        id: row.get(0)?,
        run_id: row.get(1)?,
        call_id: row.get(2)?,
        tool: row.get(3)?,
        args_digest: row.get(4)?,
        retry_safe: row.get(5)?,
        status: ToolInvocationStatus::parse(&status).unwrap_or(ToolInvocationStatus::Pending),
        started_at: row.get(7)?,
        finished_at: row.get(8)?,
    })
}

const SELECT_COLUMNS: &str =
    "id, run_id, call_id, tool, args_digest, retry_safe, status, started_at, finished_at";

/// Backend-neutral write-ahead ledger for tool invocations.
///
/// Implementations must make the intent durable before the tool body runs, so an
/// interrupted call can never disappear from recovery.
#[async_trait]
pub trait ToolLedgerRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ToolLedgerRepository>;

    async fn begin_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> Result<String>;
    async fn finish_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        status: ToolInvocationStatus,
    ) -> Result<()>;
    async fn find_indeterminate_invocation(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>>;
    async fn latest_invocation_for_digest(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>>;
    async fn mark_pending_tool_invocations_indeterminate(&self) -> Result<usize>;
    async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: RunId,
    ) -> Result<usize>;
    async fn list_tool_invocations(&self, run_id: RunId) -> Result<Vec<ToolInvocationRow>>;
    async fn reconcile_indeterminate_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        disposition: &str,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> Result<ToolEffectReconciliation>;
    async fn list_tool_effect_reconciliations(
        &self,
        run_id: RunId,
        call_id: &str,
    ) -> Result<Vec<ToolEffectReconciliation>>;
}

#[async_trait]
impl ToolLedgerRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn ToolLedgerRepository> {
        Arc::new(self.clone())
    }

    async fn begin_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> Result<String> {
        Store::begin_tool_invocation(self, run_id, call_id, tool, args_digest, retry_safe).await
    }

    async fn finish_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        status: ToolInvocationStatus,
    ) -> Result<()> {
        Store::finish_tool_invocation(self, run_id, call_id, status).await
    }

    async fn find_indeterminate_invocation(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>> {
        Store::find_indeterminate_invocation(self, run_id, tool, args_digest).await
    }

    async fn latest_invocation_for_digest(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>> {
        Store::latest_invocation_for_digest(self, run_id, tool, args_digest).await
    }

    async fn mark_pending_tool_invocations_indeterminate(&self) -> Result<usize> {
        Store::mark_pending_tool_invocations_indeterminate(self).await
    }

    async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: RunId,
    ) -> Result<usize> {
        Store::mark_pending_tool_invocations_indeterminate_for_run(self, run_id).await
    }

    async fn list_tool_invocations(&self, run_id: RunId) -> Result<Vec<ToolInvocationRow>> {
        Store::list_tool_invocations(self, run_id).await
    }

    async fn reconcile_indeterminate_invocation(
        &self,
        _run_id: RunId,
        _call_id: &str,
        _disposition: &str,
        _reviewer: &str,
        _reason: &str,
        _evidence: &serde_json::Value,
    ) -> Result<ToolEffectReconciliation> {
        Err(PhoenixError::Storage(
            "tool-effect reconciliation requires the SurrealDB primary backend".into(),
        ))
    }

    async fn list_tool_effect_reconciliations(
        &self,
        _run_id: RunId,
        _call_id: &str,
    ) -> Result<Vec<ToolEffectReconciliation>> {
        Err(PhoenixError::Storage(
            "tool-effect reconciliation requires the SurrealDB primary backend".into(),
        ))
    }
}

impl Store {
    /// Commit the intent to run a tool before the tool is allowed to touch anything.
    ///
    /// The insert is idempotent for a given `(run_id, call_id)` pair: a retried dispatch of the
    /// same call id reuses the existing row rather than creating a second ledger entry.
    pub async fn begin_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> Result<String> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        let call_id = call_id.to_string();
        let tool = tool.to_string();
        let args_digest = args_digest.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let id = format!("ti_{run_id}_{call_id}");
                connection
                    .execute(
                        "INSERT INTO tool_invocations (id, run_id, call_id, tool, args_digest, retry_safe, status, started_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', datetime('now')) ON CONFLICT(run_id, call_id) DO NOTHING",
                        params![id, run_id, call_id, tool, args_digest, retry_safe],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let existing: String = connection
                    .query_row(
                        "SELECT id FROM tool_invocations WHERE run_id = ?1 AND call_id = ?2",
                        params![run_id, call_id],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(existing)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Record the terminal status of a journaled invocation.
    pub async fn finish_tool_invocation(
        &self,
        run_id: RunId,
        call_id: &str,
        status: ToolInvocationStatus,
    ) -> Result<()> {
        if !status.is_terminal() {
            return Err(PhoenixError::Invalid(
                "tool invocation finish requires a terminal status".into(),
            ));
        }
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        let call_id = call_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE tool_invocations SET status = ?1, finished_at = datetime('now') WHERE run_id = ?2 AND call_id = ?3",
                        params![status.as_str(), run_id, call_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Find a previous invocation of the exact same call whose side effect is unknown.
    ///
    /// Only non-retry-safe tools are reported: a tool that declares itself idempotent may be
    /// replayed safely, so suppressing it would only reduce the agent's options.
    pub async fn find_indeterminate_invocation(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        let tool = tool.to_string();
        let args_digest = args_digest.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {SELECT_COLUMNS} FROM tool_invocations WHERE run_id = ?1 AND tool = ?2 AND args_digest = ?3 AND status = 'indeterminate' AND retry_safe = 0 ORDER BY started_at DESC LIMIT 1"
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let mut rows = statement
                    .query_map(params![run_id, tool, args_digest], row_from_sql)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let row = rows
                    .next()
                    .transpose()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Find the most recent invocation of one exact call, whatever its status.
    ///
    /// The agent uses this to decide whether an identical call was interrupted by a restart. The
    /// newest row wins, so a recorded refusal supersedes the earlier interrupted attempt and an
    /// informed retry is allowed.
    pub async fn latest_invocation_for_digest(
        &self,
        run_id: RunId,
        tool: &str,
        args_digest: &str,
    ) -> Result<Option<ToolInvocationRow>> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        let tool = tool.to_string();
        let args_digest = args_digest.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {SELECT_COLUMNS} FROM tool_invocations WHERE run_id = ?1 AND tool = ?2 AND args_digest = ?3 ORDER BY started_at DESC, rowid DESC LIMIT 1"
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let mut rows = statement
                    .query_map(params![run_id, tool, args_digest], row_from_sql)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let row = rows
                    .next()
                    .transpose()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Mark every still-pending invocation as indeterminate.
    ///
    /// This runs during startup recovery, where no tool can possibly be in flight, so a surviving
    /// `pending` row can only mean that the previous process stopped mid-call.
    pub async fn mark_pending_tool_invocations_indeterminate(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE tool_invocations SET status = 'indeterminate', finished_at = datetime('now') WHERE status = 'pending'",
                        [],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(changed)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Mark every still-pending invocation of one run as indeterminate.
    ///
    /// Used before an interrupted run is resumed: at that point no tool of the run can be in
    /// flight, so a surviving `pending` row means the earlier attempt was cut short.
    pub async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: RunId,
    ) -> Result<usize> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE tool_invocations SET status = 'indeterminate', finished_at = datetime('now') WHERE run_id = ?1 AND status = 'pending'",
                        params![run_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(changed)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// List the ledger entries of one run, oldest first.
    pub async fn list_tool_invocations(&self, run_id: RunId) -> Result<Vec<ToolInvocationRow>> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {SELECT_COLUMNS} FROM tool_invocations WHERE run_id = ?1 ORDER BY started_at ASC, call_id ASC"
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement
                    .query_map(params![run_id], row_from_sql)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use phoenix_core::RunState;
    use phoenix_core::ids::ThreadId;

    async fn store_with_run() -> (Store, RunId) {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(&directory.path().join("ledger.db")).unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run_id = RunId::new();
        store.create_run(run_id, thread, "run").await.unwrap();
        store
            .transition_run_state(run_id, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run_id, RunState::Running)
            .await
            .unwrap();
        (store, run_id)
    }

    #[test]
    fn canonical_json_is_order_independent() {
        let left: serde_json::Value =
            serde_json::from_str(r#"{"b":1,"a":{"z":true,"y":[1,2]}}"#).unwrap();
        let right: serde_json::Value =
            serde_json::from_str(r#"{"a":{"y":[1,2],"z":true},"b":1}"#).unwrap();
        assert_eq!(canonical_json(&left), canonical_json(&right));
        assert_eq!(args_digest(&left), args_digest(&right));
    }

    #[test]
    fn canonical_json_keeps_array_order_significant() {
        let left: serde_json::Value = serde_json::from_str(r#"{"a":[1,2]}"#).unwrap();
        let right: serde_json::Value = serde_json::from_str(r#"{"a":[2,1]}"#).unwrap();
        assert_ne!(args_digest(&left), args_digest(&right));
    }

    #[test]
    fn status_round_trips() {
        for status in [
            ToolInvocationStatus::Pending,
            ToolInvocationStatus::Completed,
            ToolInvocationStatus::Failed,
            ToolInvocationStatus::Denied,
            ToolInvocationStatus::Aborted,
            ToolInvocationStatus::Indeterminate,
        ] {
            assert_eq!(ToolInvocationStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(ToolInvocationStatus::parse("bogus"), None);
        assert!(!ToolInvocationStatus::Pending.is_terminal());
        assert!(ToolInvocationStatus::Indeterminate.is_terminal());
    }

    #[tokio::test]
    async fn the_intent_is_committed_before_the_tool_runs() {
        let (store, run_id) = store_with_run().await;
        let digest = args_digest(&serde_json::json!({"value":"payload"}));
        store
            .begin_tool_invocation(run_id, "call-1", "write_marker", &digest, false)
            .await
            .unwrap();
        let rows = store.list_tool_invocations(run_id).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, ToolInvocationStatus::Pending);
        assert!(!rows[0].retry_safe);
        assert_eq!(rows[0].args_digest, digest);

        store
            .finish_tool_invocation(run_id, "call-1", ToolInvocationStatus::Completed)
            .await
            .unwrap();
        let rows = store.list_tool_invocations(run_id).await.unwrap();
        assert_eq!(rows[0].status, ToolInvocationStatus::Completed);
        assert!(rows[0].finished_at.is_some());
    }

    #[tokio::test]
    async fn a_restart_turns_a_pending_intent_into_an_indeterminate_effect() {
        let (store, run_id) = store_with_run().await;
        let digest = args_digest(&serde_json::json!({"value":"payload"}));
        store
            .begin_tool_invocation(run_id, "call-1", "write_marker", &digest, false)
            .await
            .unwrap();
        assert_eq!(
            store
                .mark_pending_tool_invocations_indeterminate()
                .await
                .unwrap(),
            1
        );
        let rows = store.list_tool_invocations(run_id).await.unwrap();
        assert_eq!(rows[0].status, ToolInvocationStatus::Indeterminate);
        assert_eq!(
            store
                .mark_pending_tool_invocations_indeterminate()
                .await
                .unwrap(),
            0,
            "a second recovery pass finds nothing pending"
        );
    }

    #[tokio::test]
    async fn the_newest_row_for_a_digest_wins() {
        let (store, run_id) = store_with_run().await;
        let digest = args_digest(&serde_json::json!({"value":"payload"}));
        assert!(
            store
                .latest_invocation_for_digest(run_id, "write_marker", &digest)
                .await
                .unwrap()
                .is_none()
        );
        store
            .begin_tool_invocation(run_id, "call-1", "write_marker", &digest, false)
            .await
            .unwrap();
        store
            .finish_tool_invocation(run_id, "call-1", ToolInvocationStatus::Indeterminate)
            .await
            .unwrap();
        let latest = store
            .latest_invocation_for_digest(run_id, "write_marker", &digest)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(latest.status, ToolInvocationStatus::Indeterminate);
        store
            .begin_tool_invocation(run_id, "call-2", "write_marker", &digest, false)
            .await
            .unwrap();
        store
            .finish_tool_invocation(run_id, "call-2", ToolInvocationStatus::Denied)
            .await
            .unwrap();
        let latest = store
            .latest_invocation_for_digest(run_id, "write_marker", &digest)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            latest.status,
            ToolInvocationStatus::Denied,
            "a recorded refusal supersedes the interrupted attempt"
        );
    }

    #[tokio::test]
    async fn a_finished_invocation_cannot_be_marked_terminal_twice() {
        let (store, run_id) = store_with_run().await;
        let digest = args_digest(&serde_json::json!({}));
        store
            .begin_tool_invocation(run_id, "call-1", "read_file", &digest, true)
            .await
            .unwrap();
        assert!(
            store
                .finish_tool_invocation(run_id, "call-1", ToolInvocationStatus::Pending)
                .await
                .is_err()
        );
    }
}

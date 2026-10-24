//! The side-effect journal.
//!
//! A side effect is a call that may have changed something outside the process: a file
//! write, a shell command, a network call. The journal records the call *before* it runs,
//! accounts for it when it returns, and marks it `unknown` when the process died in
//! between.
//!
//! An unknown effect is never retried automatically. It stays in the journal until a human
//! records a verdict, because a call whose outcome is unknown may already have taken
//! effect: retrying it could apply it twice.

use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use rusqlite::{Row, params};
use sha2::{Digest, Sha256};

/// The state of a recorded effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectStatus {
    /// The call was recorded and has not finished yet.
    Pending,
    /// The call returned and its outcome is known.
    Accounted,
    /// The process died while the call was in flight.
    Unknown,
    /// A human recorded a verdict.
    Reconciled,
}

impl EffectStatus {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            EffectStatus::Pending => "pending",
            EffectStatus::Accounted => "accounted",
            EffectStatus::Unknown => "unknown",
            EffectStatus::Reconciled => "reconciled",
        }
    }

    /// Parse a stored status.
    pub fn parse(raw: &str) -> Option<EffectStatus> {
        match raw {
            "pending" => Some(EffectStatus::Pending),
            "accounted" => Some(EffectStatus::Accounted),
            "unknown" => Some(EffectStatus::Unknown),
            "reconciled" => Some(EffectStatus::Reconciled),
            _ => None,
        }
    }
}

/// The verdict a human recorded for an effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectVerdict {
    /// The effect happened and is fine.
    Ok,
    /// The effect did not happen, or happened badly.
    Failed,
    /// The outcome stays unknown.
    Unknown,
}

impl EffectVerdict {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            EffectVerdict::Ok => "ok",
            EffectVerdict::Failed => "failed",
            EffectVerdict::Unknown => "unknown",
        }
    }

    /// Parse a verdict name.
    pub fn parse(raw: &str) -> Option<EffectVerdict> {
        match raw.trim() {
            "ok" => Some(EffectVerdict::Ok),
            "failed" => Some(EffectVerdict::Failed),
            "unknown" => Some(EffectVerdict::Unknown),
            _ => None,
        }
    }
}

/// One recorded effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideEffect {
    /// The effect's identifier.
    pub id: String,
    /// The run the call belongs to.
    pub run_id: Option<String>,
    /// The thread the call belongs to.
    pub thread_id: Option<String>,
    /// The tool call the effect came from.
    pub call_id: Option<String>,
    /// The tool that was called.
    pub tool: String,
    /// The level of the effect.
    pub level: String,
    /// The state of the effect.
    pub status: String,
    /// The verdict a human recorded.
    pub verdict: Option<String>,
    /// The note a human recorded with the verdict.
    pub verdict_note: Option<String>,
    /// A digest of the arguments, never the arguments themselves.
    pub payload_digest: String,
    /// When the call was recorded.
    pub created_at: String,
    /// When the call returned.
    pub accounted_at: Option<String>,
    /// When a human reconciled the effect.
    pub reconciled_at: Option<String>,
}

/// The summary of the journal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectSummary {
    /// The number of effects in each status.
    pub by_status: Vec<(String, i64)>,
    /// The number of effects in each level.
    pub by_level: Vec<(String, i64)>,
    /// The number of effects that are not accounted for.
    pub unaccounted: i64,
    /// The age of the oldest unaccounted effect in seconds, when there is one.
    pub oldest_unaccounted_seconds: Option<i64>,
}

const EFFECT_COLUMNS: &str = "id, run_id, thread_id, call_id, tool, level, status, verdict, verdict_note, payload_digest, created_at, accounted_at, reconciled_at";

fn effect_row(row: &Row<'_>) -> rusqlite::Result<SideEffect> {
    Ok(SideEffect {
        id: row.get(0)?,
        run_id: row.get(1)?,
        thread_id: row.get(2)?,
        call_id: row.get(3)?,
        tool: row.get(4)?,
        level: row.get(5)?,
        status: row.get(6)?,
        verdict: row.get(7)?,
        verdict_note: row.get(8)?,
        payload_digest: row.get(9)?,
        created_at: row.get(10)?,
        accounted_at: row.get(11)?,
        reconciled_at: row.get(12)?,
    })
}

/// The digest of a tool's arguments.
///
/// Only the digest is stored: the arguments of a side effect can hold a secret, and the
/// journal is read by operators.
pub fn payload_digest(tool: &str, arguments: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(tool.as_bytes());
    hasher.update(b"\n");
    hasher.update(arguments.as_bytes());
    let digest = hasher.finalize();
    digest
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl crate::Store {
    /// Record a side effect before the call runs.
    pub async fn begin_side_effect(
        &self,
        run_id: Option<RunId>,
        thread_id: Option<ThreadId>,
        call_id: Option<&str>,
        tool: &str,
        level: &str,
        arguments: &str,
    ) -> Result<SideEffect> {
        if tool.trim().is_empty() {
            return Err(PhoenixError::Invalid("a side effect needs a tool".into()));
        }
        if level.trim().is_empty() || level.len() > 32 {
            return Err(PhoenixError::Invalid(
                "a side effect level must be 1-32 bytes".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let digest = payload_digest(tool, arguments);
        let run = run_id.map(|id| id.to_string());
        let thread = thread_id.map(|id| id.to_string());
        let call = call_id.map(|call| call.to_string());
        let tool = tool.to_string();
        let level = level.to_string();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_tool = tool.clone();
        let stored_level = level.clone();
        let stored_digest = digest.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO side_effects (id, run_id, thread_id, call_id, tool, level, status, payload_digest, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7, ?8)",
                        params![
                            stored_id,
                            run,
                            thread,
                            call,
                            stored_tool,
                            stored_level,
                            stored_digest,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(SideEffect {
            id,
            run_id: run_id.map(|id| id.to_string()),
            thread_id: thread_id.map(|id| id.to_string()),
            call_id: call_id.map(|call| call.to_string()),
            tool,
            level: level.to_string(),
            status: EffectStatus::Pending.as_str().to_string(),
            verdict: None,
            verdict_note: None,
            payload_digest: digest,
            created_at,
            accounted_at: None,
            reconciled_at: None,
        })
    }

    /// Account for a side effect: the call returned and its outcome is known.
    pub async fn account_side_effect(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE side_effects SET status = 'accounted', accounted_at = datetime('now') WHERE id = ?1 AND status = 'pending'",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark the pending effects of a run as unknown.
    ///
    /// This is what the startup recovery calls: the process died while the call was in
    /// flight, so nobody knows whether it took effect.
    pub async fn mark_run_effects_unknown(&self, run_id: RunId) -> Result<i64> {
        let pool = self.pool.clone();
        let run = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE side_effects SET status = 'unknown' WHERE run_id = ?1 AND status = 'pending'",
                        params![run],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed as i64)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a human verdict for an effect.
    pub async fn reconcile_side_effect(
        &self,
        id: &str,
        verdict: EffectVerdict,
        note: Option<&str>,
    ) -> Result<Option<SideEffect>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let verdict = verdict.as_str().to_string();
        let note = note.map(|note| note.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE side_effects SET status = 'reconciled', verdict = ?2, verdict_note = ?3, reconciled_at = datetime('now') WHERE id = ?1 AND verdict IS NULL",
                        params![id, verdict, note],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Ok(None);
                }
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {EFFECT_COLUMNS} FROM side_effects WHERE id = ?1"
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
                        effect_row(row).map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    )),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read one effect.
    pub async fn get_side_effect(&self, id: &str) -> Result<Option<SideEffect>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {EFFECT_COLUMNS} FROM side_effects WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => {
                        Ok(Some(effect_row(row).map_err(|error| {
                            PhoenixError::Storage(error.to_string())
                        })?))
                    }
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The effects of a run, newest first.
    pub async fn list_run_side_effects(
        &self,
        run_id: RunId,
        limit: usize,
    ) -> Result<Vec<SideEffect>> {
        let pool = self.pool.clone();
        let run = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {EFFECT_COLUMNS} FROM side_effects WHERE run_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![run, limit.clamp(1, 500) as i64], effect_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The effects that are not accounted for, oldest first.
    pub async fn list_unaccounted_side_effects(&self, limit: usize) -> Result<Vec<SideEffect>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {EFFECT_COLUMNS} FROM side_effects WHERE status IN ('pending','unknown') ORDER BY created_at ASC, rowid ASC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.clamp(1, 500) as i64], effect_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// A summary of the journal: the counts by status and level, and the age of the oldest
    /// effect that is not accounted for.
    pub async fn side_effect_summary(&self) -> Result<EffectSummary> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut summary = EffectSummary::default();
                {
                    let mut statement = connection
                        .prepare("SELECT status, COUNT(*) FROM side_effects GROUP BY status ORDER BY status")
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let rows = statement
                        .query_map([], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                        })
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    for row in rows {
                        summary
                            .by_status
                            .push(row.map_err(|error| PhoenixError::Storage(error.to_string()))?);
                    }
                }
                {
                    let mut statement = connection
                        .prepare("SELECT level, COUNT(*) FROM side_effects GROUP BY level ORDER BY level")
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let rows = statement
                        .query_map([], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                        })
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    for row in rows {
                        summary
                            .by_level
                            .push(row.map_err(|error| PhoenixError::Storage(error.to_string()))?);
                    }
                }
                let oldest: Option<String> = connection
                    .query_row(
                        "SELECT MIN(created_at) FROM side_effects WHERE status IN ('pending','unknown')",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                summary.unaccounted = connection
                    .query_row(
                        "SELECT COUNT(*) FROM side_effects WHERE status IN ('pending','unknown')",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                summary.oldest_unaccounted_seconds = oldest
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
                    .map(|value| (chrono::Utc::now() - value.with_timezone(&chrono::Utc)).num_seconds());
                Ok(summary)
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
    async fn an_effect_is_recorded_accounted_and_reconciled() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("effects.db")).unwrap();
        let run = RunId::new();
        let thread = ThreadId::new();

        let effect = store
            .begin_side_effect(
                Some(run),
                Some(thread),
                Some("call-1"),
                "fs_write",
                "mutating",
                r#"{"path":"note.txt"}"#,
            )
            .await
            .unwrap();
        assert_eq!(effect.status, "pending");
        // Only the digest is stored, never the arguments.
        assert!(!effect.payload_digest.contains("note.txt"));

        let summary = store.side_effect_summary().await.unwrap();
        assert_eq!(summary.unaccounted, 1);
        assert!(summary.oldest_unaccounted_seconds.is_some());

        assert!(store.account_side_effect(&effect.id).await.unwrap());
        let summary = store.side_effect_summary().await.unwrap();
        assert_eq!(summary.unaccounted, 0);

        // A reconciled effect records the verdict and the note.
        let reconciled = store
            .reconcile_side_effect(&effect.id, EffectVerdict::Ok, Some("checked"))
            .await
            .unwrap()
            .expect("the effect is reconciled");
        assert_eq!(reconciled.status, "reconciled");
        assert_eq!(reconciled.verdict.as_deref(), Some("ok"));
        assert_eq!(reconciled.verdict_note.as_deref(), Some("checked"));
    }

    #[tokio::test]
    async fn an_interrupted_call_becomes_unknown_and_waits_for_a_verdict() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("effects.db")).unwrap();
        let run = RunId::new();
        store
            .begin_side_effect(
                Some(run),
                None,
                Some("call-1"),
                "shell_exec",
                "destructive",
                "{}",
            )
            .await
            .unwrap();

        assert_eq!(store.mark_run_effects_unknown(run).await.unwrap(), 1);
        let unaccounted = store.list_unaccounted_side_effects(10).await.unwrap();
        assert_eq!(unaccounted.len(), 1);
        assert_eq!(unaccounted[0].status, "unknown");

        // The verdict is recorded against the unknown effect.
        let reconciled = store
            .reconcile_side_effect(&unaccounted[0].id, EffectVerdict::Failed, None)
            .await
            .unwrap()
            .expect("the effect is reconciled");
        assert_eq!(reconciled.verdict.as_deref(), Some("failed"));
        assert!(
            store
                .list_unaccounted_side_effects(10)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn an_effect_without_a_tool_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("effects.db")).unwrap();
        assert!(
            store
                .begin_side_effect(None, None, None, "  ", "mutating", "{}")
                .await
                .is_err()
        );
    }
}

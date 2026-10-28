//! Goal-autopilot persistence: one bookkeeping row per enrolled goal.
//!
//! The row records which goals the goal engine drives, which pipeline stage
//! each is in, and how much of the engine's bounded repair budget has been
//! spent. It is engine bookkeeping, not a source of truth about the goal
//! itself: goals, tasks and their states stay in their own tables. This lives
//! on the Store alongside the workforce family the engine drives (swarms,
//! bots, kill switch) per the documented runtime-family exception to the
//! storage rule.

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use phoenix_core::{PhoenixError, Result};

use crate::store::Store;

/// The largest recon brief the engine persists, in bytes.
pub const MAX_BRIEF_BYTES: usize = 32 * 1024;
/// The largest single event or error note, in bytes.
const MAX_NOTE_BYTES: usize = 2 * 1024;

/// The stages an autopilot goal moves through.
///
/// `enrolled → recon → planning → planned → staffing → running → done`, with
/// `awaiting_activation` inserted between `planned` and `staffing` in
/// supervised mode, and `failed` or `cancelled` reachable from anywhere. A
/// `running` goal may be flagged `stalled` without leaving the stage.
pub const STAGES: &[&str] = &[
    "enrolled",
    "recon",
    "planning",
    "planned",
    "awaiting_activation",
    "staffing",
    "running",
    "stalled",
    "done",
    "failed",
    "cancelled",
];

/// Whether a stage still needs the engine's attention.
pub fn stage_is_terminal(stage: &str) -> bool {
    matches!(stage, "done" | "failed" | "cancelled")
}

/// The durable engine state for one enrolled goal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutopilotGoalRow {
    pub goal_id: String,
    pub owner_id: String,
    pub mode: String,
    pub stage: String,
    pub recon_notes: Option<String>,
    pub attempts: i64,
    pub replans: i64,
    pub last_event: Option<String>,
    pub last_error: Option<String>,
    pub enrolled_at: String,
    pub updated_at: String,
}

const AUTOPLOT_COLUMNS: &str = "goal_id, owner_id, mode, stage, recon_notes, attempts, replans, last_event, last_error, enrolled_at, updated_at";

fn autopilot_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AutopilotGoalRow> {
    Ok(AutopilotGoalRow {
        goal_id: row.get(0)?,
        owner_id: row.get(1)?,
        mode: row.get(2)?,
        stage: row.get(3)?,
        recon_notes: row.get(4)?,
        attempts: row.get(5)?,
        replans: row.get(6)?,
        last_event: row.get(7)?,
        last_error: row.get(8)?,
        enrolled_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn validate_stage(stage: &str) -> Result<()> {
    if STAGES.contains(&stage) {
        Ok(())
    } else {
        Err(PhoenixError::Invalid(format!(
            "unknown autopilot stage `{stage}`"
        )))
    }
}

fn validate_mode(mode: &str) -> Result<()> {
    match mode {
        "supervised" | "autonomous" => Ok(()),
        other => Err(PhoenixError::Invalid(format!(
            "autopilot mode must be `supervised` or `autonomous`, got `{other}`"
        ))),
    }
}

fn bounded_note(note: Option<&str>, what: &str, max: usize) -> Result<Option<String>> {
    match note.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => {
            if text.len() > max {
                return Err(PhoenixError::Invalid(format!(
                    "autopilot {what} exceeds {max} bytes"
                )));
            }
            Ok(Some(text.to_string()))
        }
        None => Ok(None),
    }
}

impl Store {
    /// Enroll a goal with the autopilot. Rejects a duplicate enrollment.
    pub async fn autopilot_enroll(
        &self,
        goal_id: &str,
        owner_id: &str,
        mode: &str,
    ) -> Result<AutopilotGoalRow> {
        let goal_id = goal_id.to_string();
        let owner_id = owner_id.to_string();
        validate_mode(mode)?;
        let mode = mode.to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(move |connection| {
                let existing: Option<String> = connection
                    .query_row(
                        "SELECT goal_id FROM autopilot_goals WHERE goal_id = ?1",
                        params![goal_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if existing.is_some() {
                    return Err(PhoenixError::Invalid(format!(
                        "goal `{goal_id}` is already enrolled with the autopilot"
                    )));
                }
                connection
                    .execute(
                        "INSERT INTO autopilot_goals (goal_id, owner_id, mode, stage, \
                         enrolled_at, updated_at) VALUES (?1, ?2, ?3, 'enrolled', ?4, ?4)",
                        params![goal_id, owner_id, mode, now],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(AutopilotGoalRow {
                    goal_id,
                    owner_id,
                    mode,
                    stage: "enrolled".to_string(),
                    recon_notes: None,
                    attempts: 0,
                    replans: 0,
                    last_event: None,
                    last_error: None,
                    enrolled_at: now.clone(),
                    updated_at: now,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Remove the enrollment row. The goal itself is untouched.
    pub async fn autopilot_unenroll(&self, goal_id: &str) -> Result<()> {
        let goal_id = goal_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(move |connection| {
                connection
                    .execute(
                        "DELETE FROM autopilot_goals WHERE goal_id = ?1",
                        params![goal_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Fetch one enrollment row.
    pub async fn autopilot_get(&self, goal_id: &str) -> Result<Option<AutopilotGoalRow>> {
        let goal_id = goal_id.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(move |connection| {
                connection
                    .query_row(
                        &format!(
                            "SELECT {AUTOPLOT_COLUMNS} FROM autopilot_goals WHERE goal_id = ?1"
                        ),
                        params![goal_id],
                        autopilot_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Every enrollment row, newest enrollment first.
    pub async fn autopilot_list(&self, limit: usize) -> Result<Vec<AutopilotGoalRow>> {
        let limit = limit.clamp(1, 500);
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(move |connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {AUTOPLOT_COLUMNS} FROM autopilot_goals \
                         ORDER BY enrolled_at DESC, goal_id ASC LIMIT ?1"
                    ))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement
                    .query_map(params![limit as i64], autopilot_from_row)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rows)
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Every non-terminal enrollment row the engine still owes work on.
    pub async fn autopilot_active(&self, limit: usize) -> Result<Vec<AutopilotGoalRow>> {
        let rows = self.autopilot_list(limit).await?;
        Ok(rows
            .into_iter()
            .filter(|row| !stage_is_terminal(&row.stage))
            .collect())
    }

    /// Move a goal to a new stage and record the engine note that caused it.
    pub async fn autopilot_set_stage(
        &self,
        goal_id: &str,
        stage: &str,
        event: Option<&str>,
        error: Option<&str>,
    ) -> Result<()> {
        validate_stage(stage)?;
        let goal_id = goal_id.to_string();
        let stage = stage.to_string();
        let event = bounded_note(event, "event note", MAX_NOTE_BYTES)?;
        let error = bounded_note(error, "error note", MAX_NOTE_BYTES)?;
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(move |connection| {
                let changed = connection
                    .execute(
                        "UPDATE autopilot_goals SET stage = ?2, last_event = ?3, \
                         last_error = ?4, updated_at = ?5 WHERE goal_id = ?1",
                        params![goal_id, stage, event, error, now],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::Invalid(format!(
                        "goal `{goal_id}` is not enrolled with the autopilot"
                    )));
                }
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Store the recon brief for a goal.
    pub async fn autopilot_set_brief(&self, goal_id: &str, brief: Option<&str>) -> Result<()> {
        let goal_id = goal_id.to_string();
        let brief = bounded_note(brief, "recon brief", MAX_BRIEF_BYTES)?;
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(move |connection| {
                let changed = connection
                    .execute(
                        "UPDATE autopilot_goals SET recon_notes = ?2, updated_at = ?3 \
                         WHERE goal_id = ?1",
                        params![goal_id, brief, now],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::Invalid(format!(
                        "goal `{goal_id}` is not enrolled with the autopilot"
                    )));
                }
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }

    /// Bump the engine's bounded counters. `attempts` counts intake attempts
    /// (recon + planning rounds); `replans` counts repair rounds.
    pub async fn autopilot_bump(
        &self,
        goal_id: &str,
        attempts: bool,
        replans: bool,
    ) -> Result<(i64, i64)> {
        let goal_id = goal_id.to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(move |connection| {
                connection
                    .execute(
                        "UPDATE autopilot_goals SET \
                         attempts = attempts + ?2, replans = replans + ?3, updated_at = ?4 \
                         WHERE goal_id = ?1",
                        params![goal_id, i64::from(attempts), i64::from(replans), now],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let (attempts, replans): (i64, i64) = connection
                    .query_row(
                        "SELECT attempts, replans FROM autopilot_goals WHERE goal_id = ?1",
                        params![goal_id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok((attempts, replans))
            })
        })
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store() -> Store {
        let path = std::env::temp_dir().join(format!(
            "phoenix-autopilot-test-{}.db",
            uuid::Uuid::now_v7()
        ));
        Store::new(&path).expect("open store")
    }

    #[tokio::test]
    async fn enroll_list_stage_roundtrip() {
        let store = store().await;
        let row = store
            .autopilot_enroll("goal-1", "local", "autonomous")
            .await
            .expect("enroll");
        assert_eq!(row.stage, "enrolled");
        assert!(store
            .autopilot_enroll("goal-1", "local", "autonomous")
            .await
            .is_err());

        store
            .autopilot_set_stage("goal-1", "recon", Some("recon started"), None)
            .await
            .expect("stage");
        store
            .autopilot_set_brief("goal-1", Some("the goal needs a web dashboard"))
            .await
            .expect("brief");
        let (attempts, replans) = store
            .autopilot_bump("goal-1", true, false)
            .await
            .expect("bump");
        assert_eq!((attempts, replans), (1, 0));

        let active = store.autopilot_active(10).await.expect("active");
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].stage, "recon");
        assert_eq!(active[0].attempts, 1);

        store
            .autopilot_set_stage("goal-1", "done", None, None)
            .await
            .expect("done");
        assert!(store.autopilot_active(10).await.expect("active").is_empty());
        assert!(store.autopilot_get("goal-1").await.expect("get").is_some());
        store.autopilot_unenroll("goal-1").await.expect("unenroll");
        assert!(store.autopilot_get("goal-1").await.expect("get").is_none());
    }

    #[tokio::test]
    async fn rejects_unknown_stage_and_mode() {
        let store = store().await;
        store
            .autopilot_enroll("goal-2", "local", "supervised")
            .await
            .expect("enroll");
        assert!(store
            .autopilot_set_stage("goal-2", "flying", None, None)
            .await
            .is_err());
        assert!(store
            .autopilot_enroll("goal-3", "local", "reckless")
            .await
            .is_err());
    }
}

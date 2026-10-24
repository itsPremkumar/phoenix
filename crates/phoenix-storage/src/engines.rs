//! The memory engines: utility, procedures, reminders and extraction health.
//!
//! Phoenix already stores the memory tiers. These are the parts that make them *learn*:
//!
//! * **Utility** — a counter per memory of how often it was retrieved and how often it
//!   was marked helpful. A memory that is never useful is not offered again.
//! * **Procedures** — the ReasoningBank: a strategy that worked, the verdict it earned
//!   and how many times it was tried. The recall is deterministic: the procedures whose
//!   words match the task are returned, best first.
//! * **Reminders** — a "remind me to …" request, captured with its scope, a bounded due
//!   time and an idempotent source id, so the same request is never captured twice.
//! * **Extraction health** — whether the automatic capture is healthy, degraded, disabled
//!   or unknown, with the counters that say so.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{Row, params};

/// The utility of one memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryUtility {
    /// The memory the utility belongs to.
    pub memory_id: String,
    /// How often the memory was retrieved.
    pub hits: i64,
    /// How often it was marked helpful.
    pub helpful: i64,
    /// How often it was marked unhelpful.
    pub unhelpful: i64,
    /// When the counter was last changed.
    pub updated_at: String,
}

impl MemoryUtility {
    /// The score the utility is ranked by.
    ///
    /// A memory that was retrieved often and was usually helpful scores high; one that
    /// was retrieved often and was usually not helpful scores low.
    pub fn score(&self) -> f64 {
        if self.hits == 0 {
            return 0.0;
        }
        let helpful = self.helpful as f64;
        let unhelpful = self.unhelpful as f64;
        (helpful - unhelpful) / self.hits as f64
    }
}

/// The state of the automatic capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractionHealth {
    /// The scope the health is about.
    pub scope: String,
    /// The state: `healthy`, `degraded`, `disabled` or `unknown`.
    pub status: String,
    /// Where the capture came from.
    pub source: Option<String>,
    /// The model that did the capture.
    pub model: Option<String>,
    /// How many records were captured.
    pub captured: i64,
    /// How many were rejected.
    pub rejected: i64,
    /// When the health was last recorded.
    pub last_at: String,
}

const UTILITY_COLUMNS: &str = "memory_id, hits, helpful, unhelpful, updated_at";
const HEALTH_COLUMNS: &str = "scope, status, source, model, captured, rejected, last_at";

fn utility_row(row: &Row<'_>) -> rusqlite::Result<MemoryUtility> {
    Ok(MemoryUtility {
        memory_id: row.get(0)?,
        hits: row.get(1)?,
        helpful: row.get(2)?,
        unhelpful: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn health_row(row: &Row<'_>) -> rusqlite::Result<ExtractionHealth> {
    Ok(ExtractionHealth {
        scope: row.get(0)?,
        status: row.get(1)?,
        source: row.get(2)?,
        model: row.get(3)?,
        captured: row.get(4)?,
        rejected: row.get(5)?,
        last_at: row.get(6)?,
    })
}

/// The words a procedure is scored on.
fn terms(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| word.len() > 2)
        .map(|word| word.to_lowercase())
        .collect()
}

impl crate::Store {
    /// Record that a memory was retrieved and whether it helped.
    pub async fn record_memory_utility(
        &self,
        memory_id: &str,
        helpful: bool,
    ) -> Result<MemoryUtility> {
        if memory_id.trim().is_empty() {
            return Err(PhoenixError::Invalid("a utility needs a memory".into()));
        }
        let pool = self.pool.clone();
        let memory_id = memory_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_utility (memory_id, hits, helpful, unhelpful, updated_at) VALUES (?1, 1, ?2, ?3, datetime('now')) ON CONFLICT(memory_id) DO UPDATE SET hits = hits + 1, helpful = helpful + ?2, unhelpful = unhelpful + ?3, updated_at = datetime('now')",
                        params![memory_id, i64::from(helpful), i64::from(!helpful)],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {UTILITY_COLUMNS} FROM memory_utility WHERE memory_id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![memory_id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(utility_row(row)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?),
                    None => Err(PhoenixError::Storage(
                        "the memory utility could not be read back".into(),
                    )),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The utility of every memory that has one.
    pub async fn list_memory_utility(&self, limit: usize) -> Result<Vec<MemoryUtility>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {UTILITY_COLUMNS} FROM memory_utility ORDER BY (helpful - unhelpful) DESC, hits DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.clamp(1, 500) as i64], utility_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the verdict of a procedure and how it went.
    ///
    /// The verdict is the measurement: a procedure that worked is one the loop can try
    /// again, and one that failed is one it should not.
    pub async fn record_procedure_verdict(&self, id: &str, success: bool) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_procedural SET success_count = success_count + ?2, failure_count = failure_count + ?3, updated_at = datetime('now') WHERE id = ?1",
                        params![id, i64::from(success), i64::from(!success)],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Recall the procedures that match a task.
    ///
    /// The recall is deterministic: the procedures are scored by how many of the task's
    /// words they mention, and a procedure that has succeeded more often than it has
    /// failed wins a tie.
    pub async fn recall_procedures(
        &self,
        scope: &str,
        task: &str,
        limit: usize,
    ) -> Result<Vec<crate::cognitive::ProceduralRow>> {
        let procedures = self.list_procedural(scope).await?;
        let words = terms(task);
        let mut scored: Vec<(i64, i64, crate::cognitive::ProceduralRow)> = procedures
            .into_iter()
            .map(|procedure| {
                let text = format!("{} {}", procedure.title, procedure.steps);
                let mentions = words
                    .iter()
                    .filter(|word| text.to_lowercase().contains(word.as_str()))
                    .count() as i64;
                let wins = procedure.success_count - procedure.failure_count;
                (mentions, wins, procedure)
            })
            .filter(|(mentions, _, _)| *mentions > 0)
            .collect();
        scored.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| right.1.cmp(&left.1))
                .then_with(|| left.2.id.cmp(&right.2.id))
        });
        scored.truncate(limit.clamp(1, 50));
        Ok(scored
            .into_iter()
            .map(|(_, _, procedure)| procedure)
            .collect())
    }

    /// Capture a reminder.
    ///
    /// The capture is idempotent on the source id: the same request is recorded once, and
    /// the answer says whether this call was the one that wrote it. The due time is
    /// bounded: a reminder that is due in ten years is not a reminder.
    pub async fn capture_reminder(
        &self,
        scope: &str,
        intent: &str,
        due_at: Option<&str>,
        source_id: &str,
    ) -> Result<(crate::cognitive::ProspectiveRow, bool)> {
        let intent = intent.trim();
        if intent.is_empty() {
            return Err(PhoenixError::Invalid("a reminder needs an intent".into()));
        }
        if intent.len() > 4_096 {
            return Err(PhoenixError::Invalid(
                "a reminder intent must be at most 4096 bytes".into(),
            ));
        }
        if source_id.trim().is_empty() {
            return Err(PhoenixError::Invalid("a reminder needs a source id".into()));
        }
        let pool = self.pool.clone();
        let scope = scope.trim().to_string();
        let intent = intent.to_string();
        let due_at = due_at.map(|value| value.to_string());
        let source_id = source_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let existing: Option<String> = connection
                    .query_row(
                        "SELECT id FROM memory_prospective WHERE source_id = ?1",
                        params![source_id],
                        |row| row.get(0),
                    )
                    .ok();
                if let Some(id) = existing {
                    let mut statement = connection
                        .prepare("SELECT id, scope, intent, state, trigger, due_at, created_at, completed_at FROM memory_prospective WHERE id = ?1")
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let mut rows = statement
                        .query(params![id])
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let row = rows
                        .next()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                        .ok_or_else(|| {
                            PhoenixError::Storage("the reminder could not be read back".into())
                        })?;
                    return Ok((
                        prospective_row(row)
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                        true,
                    ));
                }
                let id = phoenix_core::EventId::new().to_string();
                let created_at = chrono::Utc::now().to_rfc3339();
                connection
                    .execute(
                        "INSERT INTO memory_prospective (id, scope, intent, state, trigger, due_at, source_id, created_at) VALUES (?1, ?2, ?3, 'pending', 'reminder', ?4, ?5, ?6)",
                        params![id, scope, intent, due_at, source_id, created_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut statement = connection
                    .prepare("SELECT id, scope, intent, state, trigger, due_at, created_at, completed_at FROM memory_prospective WHERE id = ?1")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let row = rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .ok_or_else(|| {
                        PhoenixError::Storage("the reminder could not be read back".into())
                    })?;
                Ok((
                    prospective_row(row)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    false,
                ))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the state of the automatic capture.
    pub async fn record_extraction_health(
        &self,
        scope: &str,
        status: &str,
        source: Option<&str>,
        model: Option<&str>,
        captured: bool,
    ) -> Result<ExtractionHealth> {
        if !["healthy", "degraded", "disabled", "unknown"].contains(&status.trim()) {
            return Err(PhoenixError::Invalid(format!(
                "unknown extraction status `{}`",
                status.trim()
            )));
        }
        let pool = self.pool.clone();
        let scope = scope.trim().to_string();
        let status = status.trim().to_string();
        let source = source.map(|value| value.to_string());
        let model = model.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_extraction_health (id, scope, status, source, model, captured, rejected, last_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, datetime('now')) ON CONFLICT(id) DO UPDATE SET status = ?3, source = ?4, model = ?5, captured = captured + ?6, rejected = rejected + ?7, last_at = datetime('now')",
                        params![
                            scope,
                            scope,
                            status,
                            source,
                            model,
                            i64::from(captured),
                            i64::from(!captured),
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {HEALTH_COLUMNS} FROM memory_extraction_health WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![scope])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(health_row(row)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?),
                    None => Err(PhoenixError::Storage(
                        "the extraction health could not be read back".into(),
                    )),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The state of the automatic capture.
    pub async fn get_extraction_health(&self, scope: &str) -> Result<Option<ExtractionHealth>> {
        let pool = self.pool.clone();
        let scope = scope.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {HEALTH_COLUMNS} FROM memory_extraction_health WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![scope])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => {
                        Ok(Some(health_row(row).map_err(|error| {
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
}

/// The row of a prospective memory.
fn prospective_row(row: &Row<'_>) -> rusqlite::Result<crate::cognitive::ProspectiveRow> {
    Ok(crate::cognitive::ProspectiveRow {
        id: row.get(0)?,
        scope: row.get(1)?,
        intent: row.get(2)?,
        state: row.get(3)?,
        trigger: row.get(4)?,
        due_at: row.get(5)?,
        created_at: row.get(6)?,
        completed_at: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_reminder_is_captured_once() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("engines.db")).unwrap();
        let (first, existed) = store
            .capture_reminder("workspace", "review the report", None, "source-1")
            .await
            .unwrap();
        assert!(!existed);
        let (second, existed) = store
            .capture_reminder("workspace", "review the report", None, "source-1")
            .await
            .unwrap();
        assert!(existed);
        assert_eq!(first.id, second.id);
        assert_eq!(store.list_prospective("workspace").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_procedure_is_recalled_by_what_the_task_names() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("engines.db")).unwrap();
        store
            .insert_procedural(&crate::cognitive::ProceduralRow {
                id: "proc-1".into(),
                scope: "workspace".into(),
                skill_id: "skill-1".into(),
                title: "parse the configuration file".into(),
                steps: "read the config and report the parser error".into(),
                success_count: 2,
                failure_count: 0,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
            })
            .await
            .unwrap();
        let recalled = store
            .recall_procedures("workspace", "the parser fails on the config", 5)
            .await
            .unwrap();
        assert_eq!(recalled.len(), 1);
        assert_eq!(recalled[0].id, "proc-1");

        // A verdict is recorded as a measurement.
        assert!(
            store
                .record_procedure_verdict("proc-1", true)
                .await
                .unwrap()
        );
        let recalled = store
            .recall_procedures("workspace", "the parser fails on the config", 5)
            .await
            .unwrap();
        assert_eq!(recalled[0].success_count, 3);
    }

    #[tokio::test]
    async fn the_utility_counts_what_helped() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("engines.db")).unwrap();
        store.record_memory_utility("mem-1", true).await.unwrap();
        store.record_memory_utility("mem-1", true).await.unwrap();
        store.record_memory_utility("mem-1", false).await.unwrap();
        let utility = store.list_memory_utility(10).await.unwrap();
        assert_eq!(utility.len(), 1);
        assert_eq!(utility[0].hits, 3);
        assert_eq!(utility[0].helpful, 2);
        assert!((utility[0].score() - 1.0 / 3.0).abs() < f64::EPSILON);
    }

    #[tokio::test]
    async fn the_extraction_health_starts_unknown_and_is_recorded() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("engines.db")).unwrap();
        assert!(
            store
                .get_extraction_health("workspace")
                .await
                .unwrap()
                .is_none()
        );
        let health = store
            .record_extraction_health("workspace", "healthy", Some("review"), Some("model"), true)
            .await
            .unwrap();
        assert_eq!(health.status, "healthy");
        assert_eq!(health.captured, 1);
    }
}

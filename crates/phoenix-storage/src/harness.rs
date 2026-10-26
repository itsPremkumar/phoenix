//! Recursive agent harnessing: the runs, the selections they committed to, and the lessons
//! they distilled.
//!
//! The harness *tree* lives on disk, under the run directory: a harness is a tree of files,
//! and a database row is the wrong shape for it. What the database holds is the record of
//! **which** tree was adopted and **why** -- so a later reader can find the run, open the
//! tree it names, and read the lesson that came out of it.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{params, OptionalExtension};

use crate::store::Store;

/// One harnessing run: one task, one mode, one `k`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessRunRow {
    /// The run's id.
    pub id: String,
    /// The task.
    pub task_id: String,
    /// The domain the task belongs to.
    pub domain: String,
    /// The recursion mode.
    pub mode: String,
    /// The width or the depth.
    pub k: i64,
    /// The run namespace.
    pub namespace: String,
    /// The status: `running`, `ok` or `partial`.
    pub status: String,
    /// The budget ledger.
    pub ledger_json: Option<String>,
    /// The whole mode record.
    pub record_json: Option<String>,
    /// When the run was recorded.
    pub created_at: String,
}

/// One selection: the output that was chosen, and the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessSelectionRow {
    /// The selection's id.
    pub id: String,
    /// The run it belongs to.
    pub run_id: String,
    /// The task.
    pub task_id: String,
    /// The recursion mode.
    pub mode: String,
    /// The label of the chosen output.
    pub chosen_label: String,
    /// The run id of the chosen output.
    pub chosen_run_id: String,
    /// Whether the chosen output was a base rollout.
    pub chosen_is_base: bool,
    /// The chooser's reasoning.
    pub why: String,
    /// The lesson the reflection produced.
    pub experience_json: Option<String>,
    /// The whole selection record.
    pub record_json: Option<String>,
    /// When the selection was recorded.
    pub created_at: String,
}

/// One transferable lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessLessonRow {
    /// The lesson's id.
    pub id: String,
    /// The domain it applies to.
    pub domain: String,
    /// The mode that produced it.
    pub mode: String,
    /// The task it came from.
    pub task_id: String,
    /// The shape of situation the lesson applies to.
    pub cue: String,
    /// The operation to perform on a harness.
    pub lesson: String,
    /// The evidence the lesson rests on.
    pub evidence: String,
    /// How sure the lesson is.
    pub confidence: String,
    /// The adopted harness tree, as JSON.
    pub harness_json: Option<String>,
    /// When the lesson was recorded.
    pub created_at: String,
}

impl Store {
    /// Record a harnessing run.
    pub async fn insert_harness_run(&self, run: &HarnessRunRow) -> Result<()> {
        let pool = self.pool.clone();
        let run = run.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO harness_runs
                        (id, task_id, domain, mode, k, namespace, status, ledger_json, \
                         record_json, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                     ON CONFLICT (id) DO UPDATE SET
                        status = excluded.status,
                        ledger_json = excluded.ledger_json,
                        record_json = excluded.record_json",
                    params![
                        run.id,
                        run.task_id,
                        run.domain,
                        run.mode,
                        run.k,
                        run.namespace,
                        run.status,
                        run.ledger_json,
                        run.record_json,
                        run.created_at,
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// One harnessing run.
    pub async fn get_harness_run(&self, id: &str) -> Result<Option<HarnessRunRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, task_id, domain, mode, k, namespace, status, ledger_json, \
                         record_json, created_at
                         FROM harness_runs WHERE id = ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let row = stmt
                    .query_row(params![id], |row| {
                        Ok(HarnessRunRow {
                            id: row.get(0)?,
                            task_id: row.get(1)?,
                            domain: row.get(2)?,
                            mode: row.get(3)?,
                            k: row.get(4)?,
                            namespace: row.get(5)?,
                            status: row.get(6)?,
                            ledger_json: row.get(7)?,
                            record_json: row.get(8)?,
                            created_at: row.get(9)?,
                        })
                    })
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The harnessing runs, newest first.
    pub async fn list_harness_runs(
        &self,
        task_id: Option<&str>,
        mode: Option<&str>,
        limit: usize,
    ) -> Result<Vec<HarnessRunRow>> {
        let pool = self.pool.clone();
        let task_id = task_id.map(str::to_string);
        let mode = mode.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, task_id, domain, mode, k, namespace, status, ledger_json, \
                         record_json, created_at
                         FROM harness_runs
                         WHERE (?1 IS NULL OR task_id = ?1)
                           AND (?2 IS NULL OR mode = ?2)
                         ORDER BY created_at DESC, id DESC
                         LIMIT ?3",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![task_id, mode, limit as i64], |row| {
                        Ok(HarnessRunRow {
                            id: row.get(0)?,
                            task_id: row.get(1)?,
                            domain: row.get(2)?,
                            mode: row.get(3)?,
                            k: row.get(4)?,
                            namespace: row.get(5)?,
                            status: row.get(6)?,
                            ledger_json: row.get(7)?,
                            record_json: row.get(8)?,
                            created_at: row.get(9)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a selection.
    pub async fn insert_harness_selection(&self, selection: &HarnessSelectionRow) -> Result<()> {
        let pool = self.pool.clone();
        let selection = selection.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO harness_selections
                        (id, run_id, task_id, mode, chosen_label, chosen_run_id, \
                         chosen_is_base, why, experience_json, record_json, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT (id) DO UPDATE SET
                        chosen_label = excluded.chosen_label,
                        chosen_run_id = excluded.chosen_run_id,
                        chosen_is_base = excluded.chosen_is_base,
                        why = excluded.why,
                        experience_json = excluded.experience_json,
                        record_json = excluded.record_json",
                    params![
                        selection.id,
                        selection.run_id,
                        selection.task_id,
                        selection.mode,
                        selection.chosen_label,
                        selection.chosen_run_id,
                        i64::from(selection.chosen_is_base),
                        selection.why,
                        selection.experience_json,
                        selection.record_json,
                        selection.created_at,
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The selections of one run.
    pub async fn list_harness_selections(&self, run_id: &str) -> Result<Vec<HarnessSelectionRow>> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, run_id, task_id, mode, chosen_label, chosen_run_id, \
                         chosen_is_base, why, experience_json, record_json, created_at
                         FROM harness_selections WHERE run_id = ?1 ORDER BY mode ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![run_id], |row| {
                        Ok(HarnessSelectionRow {
                            id: row.get(0)?,
                            run_id: row.get(1)?,
                            task_id: row.get(2)?,
                            mode: row.get(3)?,
                            chosen_label: row.get(4)?,
                            chosen_run_id: row.get(5)?,
                            chosen_is_base: row.get::<_, i64>(6)? != 0,
                            why: row.get(7)?,
                            experience_json: row.get(8)?,
                            record_json: row.get(9)?,
                            created_at: row.get(10)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .filter_map(|row| row.ok())
                    .collect();
                Ok(rows)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a lesson. One lesson per `(domain, mode, task)`: a later lesson for the same
    /// task replaces the earlier one rather than accumulating.
    pub async fn insert_harness_lesson(&self, lesson: &HarnessLessonRow) -> Result<()> {
        let pool = self.pool.clone();
        let lesson = lesson.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO harness_lessons
                        (id, domain, mode, task_id, cue, lesson, evidence, confidence, \
                         harness_json, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                     ON CONFLICT (domain, mode, task_id) DO UPDATE SET
                        cue = excluded.cue,
                        lesson = excluded.lesson,
                        evidence = excluded.evidence,
                        confidence = excluded.confidence,
                        harness_json = excluded.harness_json,
                        created_at = excluded.created_at",
                    params![
                        lesson.id,
                        lesson.domain,
                        lesson.mode,
                        lesson.task_id,
                        lesson.cue,
                        lesson.lesson,
                        lesson.evidence,
                        lesson.confidence,
                        lesson.harness_json,
                        lesson.created_at,
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The lessons of one domain and mode.
    pub async fn list_harness_lessons(
        &self,
        domain: &str,
        mode: &str,
    ) -> Result<Vec<HarnessLessonRow>> {
        let pool = self.pool.clone();
        let domain = domain.to_string();
        let mode = mode.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, domain, mode, task_id, cue, lesson, evidence, confidence, \
                         harness_json, created_at
                         FROM harness_lessons
                         WHERE domain = ?1 AND mode = ?2
                         ORDER BY created_at ASC, task_id ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![domain, mode], |row| {
                        Ok(HarnessLessonRow {
                            id: row.get(0)?,
                            domain: row.get(1)?,
                            mode: row.get(2)?,
                            task_id: row.get(3)?,
                            cue: row.get(4)?,
                            lesson: row.get(5)?,
                            evidence: row.get(6)?,
                            confidence: row.get(7)?,
                            harness_json: row.get(8)?,
                            created_at: row.get(9)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn store() -> Store {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("phoenix.db");
        // The directory must outlive the store, so it is leaked deliberately.
        std::mem::forget(dir);
        Store::new(Path::new(&path)).expect("a store")
    }

    #[tokio::test]
    async fn a_run_and_its_selection_round_trip() {
        let store = store();
        let run = HarnessRunRow {
            id: "run-1".to_string(),
            task_id: "legal/task-1".to_string(),
            domain: "legal".to_string(),
            mode: "agg".to_string(),
            k: 2,
            namespace: "demo-phoenix-agg2".to_string(),
            status: "ok".to_string(),
            ledger_json: Some("{\"R\":8}".to_string()),
            record_json: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        store.insert_harness_run(&run).await.unwrap();
        let loaded = store.get_harness_run("run-1").await.unwrap().unwrap();
        assert_eq!(loaded.task_id, "legal/task-1");
        assert_eq!(loaded.k, 2);

        let selection = HarnessSelectionRow {
            id: "sel-1".to_string(),
            run_id: "run-1".to_string(),
            task_id: "legal/task-1".to_string(),
            mode: "agg".to_string(),
            chosen_label: "agg1".to_string(),
            chosen_run_id: "demo/agg1".to_string(),
            chosen_is_base: false,
            why: "the complete review names every section".to_string(),
            experience_json: Some("{\"cue\":\"c\"}".to_string()),
            record_json: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        store.insert_harness_selection(&selection).await.unwrap();
        let selections = store.list_harness_selections("run-1").await.unwrap();
        assert_eq!(selections.len(), 1);
        assert_eq!(selections[0].chosen_label, "agg1");
        assert!(!selections[0].chosen_is_base);
    }

    #[tokio::test]
    async fn a_lesson_is_replaced_not_accumulated() {
        let store = store();
        let mut lesson = HarnessLessonRow {
            id: "lesson-1".to_string(),
            domain: "legal".to_string(),
            mode: "agg".to_string(),
            task_id: "legal/task-1".to_string(),
            cue: "the first cue".to_string(),
            lesson: "the first lesson".to_string(),
            evidence: "the first evidence".to_string(),
            confidence: "low".to_string(),
            harness_json: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        store.insert_harness_lesson(&lesson).await.unwrap();
        lesson.id = "lesson-2".to_string();
        lesson.cue = "the second cue".to_string();
        store.insert_harness_lesson(&lesson).await.unwrap();
        let lessons = store.list_harness_lessons("legal", "agg").await.unwrap();
        assert_eq!(lessons.len(), 1);
        assert_eq!(lessons[0].cue, "the second cue");
    }
}

//! Recipe run storage: the durable progress of one execution of a recipe's plan.
//!
//! A recipe run is a sequence of steps, and each step may take several attempts. The
//! progress is written down as it happens, so an interrupted run can be resumed from the
//! step it reached rather than started over.
//!
//! Two properties matter more than the shape of the record:
//!
//! * **The attempt counter is durable.** It lives in this table, not in the process, so a
//!   resume cannot reset a failing step into an infinite retry loop.
//! * **A resumed run does not repeat a finished step.** The step state records which
//!   steps succeeded, and a resume starts at the first one that has not.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, Row, params};
use serde_json::Value;

use crate::store::Store;

/// The state of one step within a recipe run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeStepState {
    /// The step's id.
    pub id: String,
    /// How many attempts the step has taken.
    pub attempts: u32,
    /// Whether the step met its criteria.
    pub succeeded: bool,
    /// The step's last output.
    pub output: String,
    /// Why the step failed, when it did.
    pub error: Option<String>,
}

/// One execution of a recipe's plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeRunRow {
    pub id: String,
    pub recipe_name: String,
    pub thread_id: String,
    /// The compiled plan, as JSON.
    pub plan: String,
    /// The per-step progress, as JSON.
    pub steps: String,
    /// `created`, `running`, `completed`, `failed` or `cancelled`.
    pub state: String,
    pub output: Option<String>,
    pub error: Option<String>,
    pub max_attempts: i64,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub ended_at: Option<String>,
}

impl RecipeRunRow {
    /// The step progress, decoded.
    ///
    /// A payload that cannot be read yields an empty map rather than an error: a run whose
    /// progress is unreadable is a run that starts over, which is safer than a run that
    /// refuses to start.
    pub fn step_states(&self) -> Vec<RecipeStepState> {
        let Ok(value) = serde_json::from_str::<Value>(&self.steps) else {
            return Vec::new();
        };
        let Some(map) = value.as_object() else {
            return Vec::new();
        };
        map.iter()
            .map(|(id, state)| RecipeStepState {
                id: id.clone(),
                attempts: state
                    .get("attempts")
                    .and_then(Value::as_u64)
                    .unwrap_or_default() as u32,
                succeeded: state
                    .get("succeeded")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                output: state
                    .get("output")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                error: state
                    .get("error")
                    .and_then(Value::as_str)
                    .map(|error| error.to_string()),
            })
            .collect()
    }
}

impl Store {
    /// Create a recipe run.
    pub async fn create_recipe_run(
        &self,
        id: &str,
        recipe_name: &str,
        thread_id: &str,
        plan: &str,
        max_attempts: i64,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let recipe_name = recipe_name.to_string();
        let thread_id = thread_id.to_string();
        let plan = plan.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO recipe_runs (id, recipe_name, thread_id, plan, state, max_attempts, created_at) \
                         VALUES (?1, ?2, ?3, ?4, 'created', ?5, datetime('now'))",
                        params![id, recipe_name, thread_id, plan, max_attempts],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Get a recipe run.
    pub async fn get_recipe_run(&self, id: &str) -> Result<Option<RecipeRunRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, recipe_name, thread_id, plan, steps, state, output, error, \
                         max_attempts, created_at, updated_at, ended_at FROM recipe_runs WHERE id = ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows.next().map_err(|error| PhoenixError::Storage(error.to_string()))? {
                    Some(row) => Ok(Some(recipe_run_from_row(row)?)),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a recipe run's progress.
    pub async fn update_recipe_run(
        &self,
        id: &str,
        state: Option<&str>,
        steps: Option<&str>,
        output: Option<&str>,
        error: Option<&str>,
        ended: bool,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.map(|value| value.to_string());
        let steps = steps.map(|value| value.to_string());
        let output = output.map(|value| value.to_string());
        let error = error.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "UPDATE recipe_runs SET \
                           state = COALESCE(?2, state), \
                           steps = COALESCE(?3, steps), \
                           output = COALESCE(?4, output), \
                           error = COALESCE(?5, error), \
                           updated_at = datetime('now'), \
                           ended_at = CASE WHEN ?6 THEN datetime('now') ELSE ended_at END \
                         WHERE id = ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let changed = statement
                    .execute(params![id, state, steps, output, error, ended])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the recipe runs of a thread, newest first.
    pub async fn list_recipe_runs_for_thread(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<RecipeRunRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, recipe_name, thread_id, plan, steps, state, output, error, \
                         max_attempts, created_at, updated_at, ended_at FROM recipe_runs \
                         WHERE thread_id = ?1 ORDER BY created_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![thread_id, limit as i64])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut out = Vec::new();
                while let Some(row) = rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    out.push(recipe_run_from_row(row)?);
                }
                Ok(out)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the recipe runs that are not in a terminal state.
    ///
    /// A run left `running` by a process that stopped is *not* finished: it is resumable.
    pub async fn list_resumable_recipe_runs(&self, limit: usize) -> Result<Vec<RecipeRunRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, recipe_name, thread_id, plan, steps, state, output, error, \
                         max_attempts, created_at, updated_at, ended_at FROM recipe_runs \
                         WHERE state IN ('created', 'running') ORDER BY created_at ASC LIMIT ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![limit as i64])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut out = Vec::new();
                while let Some(row) = rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    out.push(recipe_run_from_row(row)?);
                }
                Ok(out)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// Decode a recipe run row.
fn recipe_run_from_row(row: &Row) -> Result<RecipeRunRow> {
    Ok(RecipeRunRow {
        id: row
            .get(0)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        recipe_name: row
            .get(1)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        thread_id: row
            .get(2)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        plan: row
            .get(3)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        steps: row
            .get(4)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        state: row
            .get(5)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        output: row
            .get(6)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        error: row
            .get(7)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        max_attempts: row
            .get(8)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        created_at: row
            .get(9)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        updated_at: row
            .get(10)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
        ended_at: row
            .get(11)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    async fn store() -> (Store, tempfile::TempDir) {
        let directory = tempdir().expect("tempdir");
        let store = Store::new(&directory.path().join("phoenix.db")).expect("store");
        (store, directory)
    }

    #[tokio::test]
    async fn a_recipe_run_is_recorded_and_read_back() {
        let (store, _directory) = store().await;
        store
            .create_recipe_run("rr_1", "review", "thr_1", "{\"steps\":[]}", 3)
            .await
            .expect("creates");
        let run = store
            .get_recipe_run("rr_1")
            .await
            .expect("reads")
            .expect("exists");
        assert_eq!(run.recipe_name, "review");
        assert_eq!(run.state, "created");
        assert_eq!(run.max_attempts, 3);
    }

    #[tokio::test]
    async fn progress_is_recorded() {
        let (store, _directory) = store().await;
        store
            .create_recipe_run("rr_1", "review", "thr_1", "{}", 3)
            .await
            .expect("creates");
        let steps = serde_json::json!({
            "collect": {"attempts": 2, "succeeded": true, "output": "done", "error": null}
        });
        store
            .update_recipe_run(
                "rr_1",
                Some("running"),
                Some(&steps.to_string()),
                None,
                None,
                false,
            )
            .await
            .expect("updates");
        let run = store
            .get_recipe_run("rr_1")
            .await
            .expect("reads")
            .expect("exists");
        assert_eq!(run.state, "running");
        let states = run.step_states();
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].id, "collect");
        assert_eq!(states[0].attempts, 2);
        assert!(states[0].succeeded);
    }

    #[tokio::test]
    async fn a_finished_run_is_not_resumable() {
        let (store, _directory) = store().await;
        store
            .create_recipe_run("rr_1", "review", "thr_1", "{}", 1)
            .await
            .expect("creates");
        store
            .update_recipe_run("rr_1", Some("running"), None, None, None, false)
            .await
            .expect("updates");
        assert_eq!(
            store
                .list_resumable_recipe_runs(10)
                .await
                .expect("lists")
                .len(),
            1
        );
        store
            .update_recipe_run("rr_1", Some("completed"), None, Some("out"), None, true)
            .await
            .expect("updates");
        assert!(
            store
                .list_resumable_recipe_runs(10)
                .await
                .expect("lists")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn the_runs_of_a_thread_are_listed() {
        let (store, _directory) = store().await;
        store
            .create_recipe_run("rr_1", "review", "thr_1", "{}", 1)
            .await
            .expect("creates");
        store
            .create_recipe_run("rr_2", "report", "thr_1", "{}", 1)
            .await
            .expect("creates");
        store
            .create_recipe_run("rr_3", "other", "thr_2", "{}", 1)
            .await
            .expect("creates");
        let runs = store
            .list_recipe_runs_for_thread("thr_1", 10)
            .await
            .expect("lists");
        assert_eq!(runs.len(), 2);
    }
}

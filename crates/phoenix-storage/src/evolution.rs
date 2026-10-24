//! Persistence for the self-evolution subsystem.
//!
//! The records here are an immutable history: a candidate's body, the score it earned and
//! the evaluation behind the score are written once and never edited. A promotion decision can
//! therefore always be reconstructed from the database alone.
//!
//! The types here are plain storage rows. `phoenix-evolution` converts them into its own
//! domain types, so the storage crate never has to depend on the evolution crate.

use rusqlite::{Row, params};

use phoenix_core::{PhoenixError, Result};

/// One evolution experiment.
#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionExperimentRow {
    pub id: String,
    pub target_kind: String,
    pub target_name: String,
    pub status: String,
    pub stage: String,
    pub iteration: i64,
    pub config_json: String,
    pub dataset_source: Option<String>,
    pub baseline_score: Option<f64>,
    pub best_score: Option<f64>,
    pub owner_id: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

const EXPERIMENT_COLUMNS: &str = "id, target_kind, target_name, status, stage, iteration, \
     config_json, dataset_source, baseline_score, best_score, owner_id, error, created_at, \
     updated_at";

fn experiment_row(row: &Row<'_>) -> rusqlite::Result<EvolutionExperimentRow> {
    Ok(EvolutionExperimentRow {
        id: row.get(0)?,
        target_kind: row.get(1)?,
        target_name: row.get(2)?,
        status: row.get(3)?,
        stage: row.get(4)?,
        iteration: row.get(5)?,
        config_json: row.get(6)?,
        dataset_source: row.get(7)?,
        baseline_score: row.get(8)?,
        best_score: row.get(9)?,
        owner_id: row.get(10)?,
        error: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
    })
}

/// One candidate version.
#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionCandidateRow {
    pub id: String,
    pub experiment_id: String,
    pub iteration: i64,
    pub target_kind: String,
    pub target_name: String,
    pub body: String,
    pub parent_id: Option<String>,
    pub state: String,
    pub score_json: Option<String>,
    pub composite: Option<f64>,
    pub constraints_json: String,
    pub rejection_reason: Option<String>,
    pub rationale: Option<String>,
    pub created_at: String,
}

const CANDIDATE_COLUMNS: &str = "id, experiment_id, iteration, target_kind, target_name, body, \
     parent_id, state, score_json, composite, constraints_json, rejection_reason, rationale, \
     created_at";

fn candidate_row(row: &Row<'_>) -> rusqlite::Result<EvolutionCandidateRow> {
    Ok(EvolutionCandidateRow {
        id: row.get(0)?,
        experiment_id: row.get(1)?,
        iteration: row.get(2)?,
        target_kind: row.get(3)?,
        target_name: row.get(4)?,
        body: row.get(5)?,
        parent_id: row.get(6)?,
        state: row.get(7)?,
        score_json: row.get(8)?,
        composite: row.get(9)?,
        constraints_json: row.get(10)?,
        rejection_reason: row.get(11)?,
        rationale: row.get(12)?,
        created_at: row.get(13)?,
    })
}

/// One evaluation result.
#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionEvaluationRow {
    pub id: String,
    pub experiment_id: String,
    pub candidate_id: Option<String>,
    pub dataset_name: String,
    pub split: String,
    pub examples: i64,
    pub score: f64,
    pub metrics_json: String,
    pub report_json: Option<String>,
    pub created_at: String,
}

const EVALUATION_COLUMNS: &str = "id, experiment_id, candidate_id, dataset_name, split, examples, \
     score, metrics_json, report_json, created_at";

fn evaluation_row(row: &Row<'_>) -> rusqlite::Result<EvolutionEvaluationRow> {
    Ok(EvolutionEvaluationRow {
        id: row.get(0)?,
        experiment_id: row.get(1)?,
        candidate_id: row.get(2)?,
        dataset_name: row.get(3)?,
        split: row.get(4)?,
        examples: row.get(5)?,
        score: row.get(6)?,
        metrics_json: row.get(7)?,
        report_json: row.get(8)?,
        created_at: row.get(9)?,
    })
}

/// One stored version of a live artifact.
#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionVersionRow {
    pub id: String,
    pub target_kind: String,
    pub target_name: String,
    pub version: i64,
    pub body: String,
    pub live: bool,
    pub source_candidate_id: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
}

const VERSION_COLUMNS: &str = "id, target_kind, target_name, version, body, live, \
     source_candidate_id, note, created_at";

fn version_row(row: &Row<'_>) -> rusqlite::Result<EvolutionVersionRow> {
    Ok(EvolutionVersionRow {
        id: row.get(0)?,
        target_kind: row.get(1)?,
        target_name: row.get(2)?,
        version: row.get(3)?,
        body: row.get(4)?,
        live: row.get::<_, i64>(5)? != 0,
        source_candidate_id: row.get(6)?,
        note: row.get(7)?,
        created_at: row.get(8)?,
    })
}

/// One recorded decision about a candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionDecisionRow {
    pub id: String,
    pub experiment_id: String,
    pub candidate_id: Option<String>,
    pub decision: String,
    pub reason: Option<String>,
    pub decided_by: Option<String>,
    pub created_at: String,
}

const DECISION_COLUMNS: &str =
    "id, experiment_id, candidate_id, decision, reason, decided_by, created_at";

fn decision_row(row: &Row<'_>) -> rusqlite::Result<EvolutionDecisionRow> {
    Ok(EvolutionDecisionRow {
        id: row.get(0)?,
        experiment_id: row.get(1)?,
        candidate_id: row.get(2)?,
        decision: row.get(3)?,
        reason: row.get(4)?,
        decided_by: row.get(5)?,
        created_at: row.get(6)?,
    })
}

/// One stored evaluation example.
#[derive(Debug, Clone, PartialEq)]
pub struct EvolutionExampleRow {
    pub id: String,
    pub experiment_id: String,
    pub dataset_name: String,
    pub split: String,
    pub source: String,
    pub task_input: String,
    pub expected_behavior: String,
    pub created_at: String,
}

const EXAMPLE_COLUMNS: &str =
    "id, experiment_id, dataset_name, split, source, task_input, expected_behavior, created_at";

fn example_row(row: &Row<'_>) -> rusqlite::Result<EvolutionExampleRow> {
    Ok(EvolutionExampleRow {
        id: row.get(0)?,
        experiment_id: row.get(1)?,
        dataset_name: row.get(2)?,
        split: row.get(3)?,
        source: row.get(4)?,
        task_input: row.get(5)?,
        expected_behavior: row.get(6)?,
        created_at: row.get(7)?,
    })
}

impl crate::Store {
    /// Create an experiment.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_evolution_experiment(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        config_json: &str,
        dataset_source: Option<&str>,
        owner_id: Option<&str>,
    ) -> Result<EvolutionExperimentRow> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let target_kind = target_kind.to_string();
        let target_name = target_name.to_string();
        let config_json = config_json.to_string();
        let dataset_source = dataset_source.map(str::to_string);
        let owner_id = owner_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO evolution_experiments(id, target_kind, target_name, status, stage, iteration, config_json, dataset_source, owner_id) \
                         VALUES (?1, ?2, ?3, 'running', 'starting', 0, ?4, ?5, ?6)",
                        params![id, target_kind, target_name, config_json, dataset_source, owner_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        &format!("SELECT {EXPERIMENT_COLUMNS} FROM evolution_experiments WHERE id = ?1"),
                        params![id],
                        experiment_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read an experiment.
    pub async fn get_evolution_experiment(
        &self,
        id: &str,
    ) -> Result<Option<EvolutionExperimentRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {EXPERIMENT_COLUMNS} FROM evolution_experiments WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query_map(params![id], experiment_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows.next() {
                    Some(row) => row
                        .map(Some)
                        .map_err(|error| PhoenixError::Storage(error.to_string())),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the stage an experiment has reached.
    pub async fn set_evolution_experiment_stage(
        &self,
        id: &str,
        stage: &str,
        iteration: i64,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let stage = stage.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE evolution_experiments SET stage = ?2, iteration = ?3, updated_at = datetime('now') WHERE id = ?1",
                        params![id, stage, iteration],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Close an experiment.
    pub async fn finish_evolution_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline_score: Option<f64>,
        best_score: Option<f64>,
        error: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let status = status.to_string();
        let stage = stage.to_string();
        let error = error.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE evolution_experiments SET status = ?2, stage = ?3, baseline_score = ?4, best_score = ?5, error = ?6, updated_at = datetime('now') WHERE id = ?1",
                        params![id, status, stage, baseline_score, best_score, error],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List experiments, newest first.
    pub async fn list_evolution_experiments(
        &self,
        target_kind: Option<&str>,
        target_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EvolutionExperimentRow>> {
        let pool = self.pool.clone();
        let target_kind = target_kind.map(str::to_string);
        let target_name = target_name.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {EXPERIMENT_COLUMNS} FROM evolution_experiments \
                         WHERE (?1 IS NULL OR target_kind = ?1) AND (?2 IS NULL OR target_name = ?2) \
                         ORDER BY created_at DESC, id DESC LIMIT ?3"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![target_kind, target_name, limit.clamp(1, 200) as i64],
                        experiment_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Store a candidate.
    #[allow(clippy::too_many_arguments)]
    pub async fn insert_evolution_candidate(
        &self,
        id: &str,
        experiment_id: &str,
        iteration: i64,
        target_kind: &str,
        target_name: &str,
        body: &str,
        parent_id: Option<&str>,
        state: &str,
        score_json: Option<&str>,
        composite: Option<f64>,
        constraints_json: &str,
        rejection_reason: Option<&str>,
        rationale: Option<&str>,
    ) -> Result<EvolutionCandidateRow> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let experiment_id = experiment_id.to_string();
        let target_kind = target_kind.to_string();
        let target_name = target_name.to_string();
        let body = body.to_string();
        let parent_id = parent_id.map(str::to_string);
        let state = state.to_string();
        let score_json = score_json.map(str::to_string);
        let constraints_json = constraints_json.to_string();
        let rejection_reason = rejection_reason.map(str::to_string);
        let rationale = rationale.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO evolution_candidates(id, experiment_id, iteration, target_kind, target_name, body, parent_id, state, score_json, composite, constraints_json, rejection_reason, rationale) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                        params![
                            id,
                            experiment_id,
                            iteration,
                            target_kind,
                            target_name,
                            body,
                            parent_id,
                            state,
                            score_json,
                            composite,
                            constraints_json,
                            rejection_reason,
                            rationale
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        &format!(
                            "SELECT {CANDIDATE_COLUMNS} FROM evolution_candidates WHERE id = ?1"
                        ),
                        params![id],
                        candidate_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List an experiment's candidates, oldest first.
    pub async fn list_evolution_candidates(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionCandidateRow>> {
        let pool = self.pool.clone();
        let experiment_id = experiment_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {CANDIDATE_COLUMNS} FROM evolution_candidates WHERE experiment_id = ?1 \
                         ORDER BY iteration ASC, created_at ASC, id ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![experiment_id], candidate_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Update a candidate's state.
    ///
    /// Only the fields that are supplied are changed: a state change never erases the score
    /// a candidate already earned.
    pub async fn set_evolution_candidate_state(
        &self,
        id: &str,
        state: &str,
        composite: Option<f64>,
        score_json: Option<&str>,
        rejection_reason: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        let score_json = score_json.map(str::to_string);
        let rejection_reason = rejection_reason.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE evolution_candidates SET state = ?2, composite = COALESCE(?3, composite), score_json = COALESCE(?4, score_json), rejection_reason = COALESCE(?5, rejection_reason) WHERE id = ?1",
                        params![id, state, composite, score_json, rejection_reason],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Store an evaluation result.
    #[allow(clippy::too_many_arguments)]
    pub async fn insert_evolution_evaluation(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        dataset_name: &str,
        split: &str,
        examples: i64,
        score: f64,
        metrics_json: &str,
        report_json: Option<&str>,
    ) -> Result<EvolutionEvaluationRow> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let experiment_id = experiment_id.to_string();
        let candidate_id = candidate_id.map(str::to_string);
        let dataset_name = dataset_name.to_string();
        let split = split.to_string();
        let metrics_json = metrics_json.to_string();
        let report_json = report_json.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO evolution_evaluations(id, experiment_id, candidate_id, dataset_name, split, examples, score, metrics_json, report_json) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            id,
                            experiment_id,
                            candidate_id,
                            dataset_name,
                            split,
                            examples,
                            score,
                            metrics_json,
                            report_json
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        &format!(
                            "SELECT {EVALUATION_COLUMNS} FROM evolution_evaluations WHERE id = ?1"
                        ),
                        params![id],
                        evaluation_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List an experiment's evaluations.
    pub async fn list_evolution_evaluations(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionEvaluationRow>> {
        let pool = self.pool.clone();
        let experiment_id = experiment_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {EVALUATION_COLUMNS} FROM evolution_evaluations WHERE experiment_id = ?1 \
                         ORDER BY created_at ASC, id ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![experiment_id], evaluation_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Store the examples an experiment was measured against.
    pub async fn insert_evolution_examples(
        &self,
        experiment_id: &str,
        dataset_name: &str,
        examples: &[(String, String, String, String, String)],
    ) -> Result<()> {
        let pool = self.pool.clone();
        let experiment_id = experiment_id.to_string();
        let dataset_name = dataset_name.to_string();
        let examples = examples.to_vec();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                for (id, split, source, task_input, expected_behavior) in &examples {
                    connection
                        .execute(
                            "INSERT OR REPLACE INTO evolution_examples(id, experiment_id, dataset_name, split, source, task_input, expected_behavior) \
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                            params![
                                id,
                                experiment_id,
                                dataset_name,
                                split,
                                source,
                                task_input,
                                expected_behavior
                            ],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List an experiment's stored examples.
    pub async fn list_evolution_examples(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionExampleRow>> {
        let pool = self.pool.clone();
        let experiment_id = experiment_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {EXAMPLE_COLUMNS} FROM evolution_examples WHERE experiment_id = ?1 \
                         ORDER BY id ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![experiment_id], example_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Store the traces an experiment produced.
    pub async fn insert_evolution_traces(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> Result<()> {
        let pool = self.pool.clone();
        let experiment_id = experiment_id.to_string();
        let candidate_id = candidate_id.map(str::to_string);
        let traces = traces.to_vec();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                for (id, example_id, success, score, duration_ms, trace_json) in &traces {
                    connection
                        .execute(
                            "INSERT OR REPLACE INTO evolution_traces(id, experiment_id, candidate_id, example_id, success, score, duration_ms, retries, trace_json) \
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8)",
                            params![
                                id,
                                experiment_id,
                                candidate_id,
                                example_id,
                                if *success { 1 } else { 0 },
                                score,
                                *duration_ms as i64,
                                trace_json
                            ],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List an experiment's traces.
    pub async fn list_evolution_traces(
        &self,
        experiment_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, Option<String>, bool, f64, u64, String)>> {
        let pool = self.pool.clone();
        let experiment_id = experiment_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, example_id, success, score, duration_ms, trace_json \
                         FROM evolution_traces WHERE experiment_id = ?1 ORDER BY created_at ASC, id ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![experiment_id, limit.clamp(1, 5_000) as i64],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, Option<String>>(1)?,
                                row.get::<_, i64>(2)? != 0,
                                row.get::<_, f64>(3)?,
                                row.get::<_, i64>(4)? as u64,
                                row.get::<_, String>(5)?,
                            ))
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a new version of an artifact and make it live.
    ///
    /// The previous version is kept: the history is append-only, so a promotion can always be
    /// undone.
    pub async fn push_evolution_version(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        body: &str,
        source_candidate_id: Option<&str>,
        note: Option<&str>,
    ) -> Result<EvolutionVersionRow> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let target_kind = target_kind.to_string();
        let target_name = target_name.to_string();
        let body = body.to_string();
        let source_candidate_id = source_candidate_id.map(str::to_string);
        let note = note.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let next: i64 = connection
                    .query_row(
                        "SELECT COALESCE(MAX(version), 0) + 1 FROM evolution_versions WHERE target_kind = ?1 AND target_name = ?2",
                        params![target_kind, target_name],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .execute(
                        "UPDATE evolution_versions SET live = 0 WHERE target_kind = ?1 AND target_name = ?2",
                        params![target_kind, target_name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .execute(
                        "INSERT INTO evolution_versions(id, target_kind, target_name, version, body, live, source_candidate_id, note) \
                         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7)",
                        params![id, target_kind, target_name, next, body, source_candidate_id, note],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        &format!("SELECT {VERSION_COLUMNS} FROM evolution_versions WHERE id = ?1"),
                        params![id],
                        version_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List an artifact's versions, oldest first.
    pub async fn list_evolution_versions(
        &self,
        target_kind: &str,
        target_name: &str,
    ) -> Result<Vec<EvolutionVersionRow>> {
        let pool = self.pool.clone();
        let target_kind = target_kind.to_string();
        let target_name = target_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {VERSION_COLUMNS} FROM evolution_versions WHERE target_kind = ?1 AND target_name = ?2 \
                         ORDER BY version ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![target_kind, target_name], version_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Make an existing version live again.
    ///
    /// The version it replaces is kept and marked superseded; the history is never rewritten.
    pub async fn set_evolution_live_version(
        &self,
        target_kind: &str,
        target_name: &str,
        version: i64,
    ) -> Result<Option<EvolutionVersionRow>> {
        let pool = self.pool.clone();
        let target_kind = target_kind.to_string();
        let target_name = target_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE evolution_versions SET live = 1 WHERE target_kind = ?1 AND target_name = ?2 AND version = ?3",
                        params![target_kind, target_name, version],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Ok(None);
                }
                connection
                    .execute(
                        "UPDATE evolution_versions SET live = 0 WHERE target_kind = ?1 AND target_name = ?2 AND version != ?3",
                        params![target_kind, target_name, version],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        &format!(
                            "SELECT {VERSION_COLUMNS} FROM evolution_versions WHERE target_kind = ?1 AND target_name = ?2 AND version = ?3"
                        ),
                        params![target_kind, target_name, version],
                        version_row,
                    )
                    .map(Some)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a decision about a candidate.
    pub async fn insert_evolution_decision(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        decision: &str,
        reason: Option<&str>,
        decided_by: Option<&str>,
    ) -> Result<EvolutionDecisionRow> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let experiment_id = experiment_id.to_string();
        let candidate_id = candidate_id.map(str::to_string);
        let decision = decision.to_string();
        let reason = reason.map(str::to_string);
        let decided_by = decided_by.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO evolution_decisions(id, experiment_id, candidate_id, decision, reason, decided_by) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![id, experiment_id, candidate_id, decision, reason, decided_by],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        &format!("SELECT {DECISION_COLUMNS} FROM evolution_decisions WHERE id = ?1"),
                        params![id],
                        decision_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List an experiment's decisions, oldest first.
    pub async fn list_evolution_decisions(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionDecisionRow>> {
        let pool = self.pool.clone();
        let experiment_id = experiment_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {DECISION_COLUMNS} FROM evolution_decisions WHERE experiment_id = ?1 \
                         ORDER BY created_at ASC, id ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![experiment_id], decision_row)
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
    use tempfile::tempdir;

    fn store() -> (tempfile::TempDir, crate::Store) {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("evolution.db")).unwrap();
        (dir, store)
    }

    #[tokio::test]
    async fn an_experiment_round_trips() {
        let (_dir, store) = store();
        let row = store
            .create_evolution_experiment(
                "exp-1",
                "skill",
                "release",
                "{\"iterations\":3}",
                Some("synthetic"),
                Some("owner-1"),
            )
            .await
            .unwrap();
        assert_eq!(row.id, "exp-1");
        assert_eq!(row.stage, "starting");
        assert_eq!(row.iteration, 0);

        store
            .set_evolution_experiment_stage("exp-1", "generating", 2)
            .await
            .unwrap();
        let row = store
            .get_evolution_experiment("exp-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.stage, "generating");
        assert_eq!(row.iteration, 2);

        store
            .finish_evolution_experiment(
                "exp-1",
                "completed",
                "awaiting_approval",
                Some(0.4),
                Some(0.6),
                None,
            )
            .await
            .unwrap();
        let row = store
            .get_evolution_experiment("exp-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "completed");
        assert_eq!(row.baseline_score, Some(0.4));
        assert_eq!(row.best_score, Some(0.6));
    }

    #[tokio::test]
    async fn candidates_round_trip_and_keep_their_order() {
        let (_dir, store) = store();
        store
            .create_evolution_experiment("exp-1", "skill", "release", "{}", None, None)
            .await
            .unwrap();
        for index in 0..3 {
            store
                .insert_evolution_candidate(
                    &format!("cand-{index}"),
                    "exp-1",
                    index,
                    "skill",
                    "release",
                    "the body",
                    None,
                    "evaluated",
                    Some("{}"),
                    Some(0.5),
                    "[]",
                    None,
                    Some("because"),
                )
                .await
                .unwrap();
        }
        let candidates = store.list_evolution_candidates("exp-1").await.unwrap();
        assert_eq!(candidates.len(), 3);
        assert_eq!(candidates[0].id, "cand-0");
        assert_eq!(candidates[2].composite, Some(0.5));
    }

    #[tokio::test]
    async fn a_candidate_state_can_be_updated() {
        let (_dir, store) = store();
        store
            .insert_evolution_candidate(
                "cand-1", "exp-1", 0, "skill", "release", "body", None, "proposed", None, None,
                "[]", None, None,
            )
            .await
            .unwrap();
        store
            .set_evolution_candidate_state("cand-1", "rejected", None, None, Some("it regressed"))
            .await
            .unwrap();
        let candidates = store.list_evolution_candidates("exp-1").await.unwrap();
        assert_eq!(candidates[0].state, "rejected");
        assert_eq!(
            candidates[0].rejection_reason.as_deref(),
            Some("it regressed")
        );
    }

    #[tokio::test]
    async fn versions_are_append_only_and_a_rollback_keeps_the_history() {
        let (_dir, store) = store();
        let first = store
            .push_evolution_version("v-1", "skill", "release", "body one", None, Some("initial"))
            .await
            .unwrap();
        assert_eq!(first.version, 1);
        assert!(first.live);

        let second = store
            .push_evolution_version("v-2", "skill", "release", "body two", Some("cand-1"), None)
            .await
            .unwrap();
        assert_eq!(second.version, 2);
        assert!(second.live);

        let versions = store
            .list_evolution_versions("skill", "release")
            .await
            .unwrap();
        assert_eq!(versions.len(), 2);
        assert!(!versions[0].live);
        assert!(versions[1].live);

        let restored = store
            .set_evolution_live_version("skill", "release", 1)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(restored.body, "body one");
        let versions = store
            .list_evolution_versions("skill", "release")
            .await
            .unwrap();
        assert_eq!(versions.len(), 2);
        assert!(versions[0].live);
        assert!(!versions[1].live);
    }

    #[tokio::test]
    async fn rolling_back_to_a_missing_version_reports_nothing() {
        let (_dir, store) = store();
        let restored = store
            .set_evolution_live_version("skill", "release", 9)
            .await
            .unwrap();
        assert!(restored.is_none());
    }

    #[tokio::test]
    async fn evaluations_traces_and_decisions_round_trip() {
        let (_dir, store) = store();
        store
            .insert_evolution_evaluation(
                "eval-1",
                "exp-1",
                Some("cand-1"),
                "default",
                "holdout",
                4,
                0.75,
                "{}",
                None,
            )
            .await
            .unwrap();
        let evaluations = store.list_evolution_evaluations("exp-1").await.unwrap();
        assert_eq!(evaluations.len(), 1);
        assert_eq!(evaluations[0].score, 0.75);

        store
            .insert_evolution_traces(
                "exp-1",
                Some("cand-1"),
                &[(
                    "trace-1".to_string(),
                    Some("ex-1".to_string()),
                    false,
                    0.2,
                    42,
                    "{}".to_string(),
                )],
            )
            .await
            .unwrap();
        let traces = store.list_evolution_traces("exp-1", 10).await.unwrap();
        assert_eq!(traces.len(), 1);
        assert!(!traces[0].2);
        assert_eq!(traces[0].4, 42);

        store
            .insert_evolution_decision(
                "dec-1",
                "exp-1",
                Some("cand-1"),
                "approved",
                Some("it improved"),
                Some("operator"),
            )
            .await
            .unwrap();
        let decisions = store.list_evolution_decisions("exp-1").await.unwrap();
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].decision, "approved");
    }

    #[tokio::test]
    async fn experiments_are_listed_newest_first_and_filtered_by_target() {
        let (_dir, store) = store();
        store
            .create_evolution_experiment("exp-1", "skill", "release", "{}", None, None)
            .await
            .unwrap();
        store
            .create_evolution_experiment("exp-2", "skill", "other", "{}", None, None)
            .await
            .unwrap();
        let all = store
            .list_evolution_experiments(None, None, 10)
            .await
            .unwrap();
        assert_eq!(all.len(), 2);
        let filtered = store
            .list_evolution_experiments(Some("skill"), Some("release"), 10)
            .await
            .unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, "exp-1");
    }

    #[tokio::test]
    async fn examples_round_trip() {
        let (_dir, store) = store();
        store
            .insert_evolution_examples(
                "exp-1",
                "default",
                &[(
                    "ex-1".to_string(),
                    "train".to_string(),
                    "synthetic".to_string(),
                    "do the thing".to_string(),
                    "it is done".to_string(),
                )],
            )
            .await
            .unwrap();
        let examples = store.list_evolution_examples("exp-1").await.unwrap();
        assert_eq!(examples.len(), 1);
        assert_eq!(examples[0].task_input, "do the thing");
    }

    #[tokio::test]
    async fn the_data_survives_a_restart() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("evolution.db");
        {
            let store = crate::Store::new(&path).unwrap();
            store
                .create_evolution_experiment("exp-1", "skill", "release", "{}", None, None)
                .await
                .unwrap();
            store
                .push_evolution_version("v-1", "skill", "release", "body one", None, None)
                .await
                .unwrap();
        }
        let store = crate::Store::new(&path).unwrap();
        let experiment = store
            .get_evolution_experiment("exp-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(experiment.target_name, "release");
        let versions = store
            .list_evolution_versions("skill", "release")
            .await
            .unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].body, "body one");
    }
}

use super::common::storage_error;
use crate::{
    evolution::{
        EvolutionCandidateRow, EvolutionDecisionRow, EvolutionEvaluationRow, EvolutionExampleRow,
        EvolutionExperimentRow, EvolutionVersionRow,
    },
    EvolutionCandidateSpec, EvolutionCommitOutcome, EvolutionCommitSpec, EvolutionEvaluationSpec,
    EvolutionRepository, EvolutionVersionChange,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{RecordId, SurrealValue};

use crate::{
    engine::{optional, value},
    SurrealEngine, SurrealError,
};

#[derive(Debug, Clone, SurrealValue)]
struct Experiment {
    record_id: String,
    target_kind: String,
    target_name: String,
    status: String,
    stage: String,
    iteration: i64,
    config_json: String,
    dataset_source: Option<String>,
    baseline_score: Option<f64>,
    best_score: Option<f64>,
    owner_id: Option<String>,
    error: Option<String>,
    created_at: String,
    updated_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct Candidate {
    record_id: String,
    experiment_id: String,
    owner_id: Option<String>,
    iteration: i64,
    target_kind: String,
    target_name: String,
    body: String,
    parent_id: Option<String>,
    state: String,
    score_json: Option<String>,
    composite: Option<f64>,
    constraints_json: String,
    rejection_reason: Option<String>,
    rationale: Option<String>,
    created_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct Evaluation {
    record_id: String,
    experiment_id: String,
    owner_id: Option<String>,
    candidate_id: Option<String>,
    dataset_name: String,
    split: String,
    examples: i64,
    score: f64,
    metrics_json: String,
    report_json: Option<String>,
    created_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct Example {
    record_id: String,
    experiment_id: String,
    owner_id: Option<String>,
    dataset_name: String,
    split: String,
    source: String,
    task_input: String,
    expected_behavior: String,
    created_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct Trace {
    record_id: String,
    experiment_id: String,
    owner_id: Option<String>,
    candidate_id: Option<String>,
    example_id: Option<String>,
    success: bool,
    score: f64,
    duration_ms: i64,
    retries: i64,
    trace_json: String,
    created_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct Version {
    record_id: String,
    owner_id: Option<String>,
    target_kind: String,
    target_name: String,
    version: i64,
    body: String,
    live: bool,
    source_candidate_id: Option<String>,
    note: Option<String>,
    created_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct Decision {
    record_id: String,
    experiment_id: String,
    owner_id: Option<String>,
    candidate_id: Option<String>,
    decision: String,
    reason: Option<String>,
    decided_by: Option<String>,
    actor_role: Option<String>,
    baseline_version: Option<i64>,
    candidate_digest: Option<String>,
    result_version: Option<i64>,
    created_at: String,
}

impl From<Experiment> for EvolutionExperimentRow {
    fn from(r: Experiment) -> Self {
        Self {
            id: r.record_id,
            target_kind: r.target_kind,
            target_name: r.target_name,
            status: r.status,
            stage: r.stage,
            iteration: r.iteration,
            config_json: r.config_json,
            dataset_source: r.dataset_source,
            baseline_score: r.baseline_score,
            best_score: r.best_score,
            owner_id: r.owner_id,
            error: r.error,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}
impl From<Candidate> for EvolutionCandidateRow {
    fn from(r: Candidate) -> Self {
        Self {
            id: r.record_id,
            experiment_id: r.experiment_id,
            iteration: r.iteration,
            target_kind: r.target_kind,
            target_name: r.target_name,
            body: r.body,
            parent_id: r.parent_id,
            state: r.state,
            score_json: r.score_json,
            composite: r.composite,
            constraints_json: r.constraints_json,
            rejection_reason: r.rejection_reason,
            rationale: r.rationale,
            created_at: r.created_at,
        }
    }
}
impl From<Evaluation> for EvolutionEvaluationRow {
    fn from(r: Evaluation) -> Self {
        Self {
            id: r.record_id,
            experiment_id: r.experiment_id,
            candidate_id: r.candidate_id,
            dataset_name: r.dataset_name,
            split: r.split,
            examples: r.examples,
            score: r.score,
            metrics_json: r.metrics_json,
            report_json: r.report_json,
            created_at: r.created_at,
        }
    }
}
impl From<Example> for EvolutionExampleRow {
    fn from(r: Example) -> Self {
        Self {
            id: r.record_id,
            experiment_id: r.experiment_id,
            dataset_name: r.dataset_name,
            split: r.split,
            source: r.source,
            task_input: r.task_input,
            expected_behavior: r.expected_behavior,
            created_at: r.created_at,
        }
    }
}
impl From<Version> for EvolutionVersionRow {
    fn from(r: Version) -> Self {
        Self {
            id: r.record_id,
            target_kind: r.target_kind,
            target_name: r.target_name,
            version: r.version,
            body: r.body,
            live: r.live,
            source_candidate_id: r.source_candidate_id,
            note: r.note,
            created_at: r.created_at,
        }
    }
}
impl From<Decision> for EvolutionDecisionRow {
    fn from(r: Decision) -> Self {
        Self {
            id: r.record_id,
            experiment_id: r.experiment_id,
            candidate_id: r.candidate_id,
            decision: r.decision,
            reason: r.reason,
            decided_by: r.decided_by,
            actor_role: r.actor_role,
            baseline_version: r.baseline_version,
            candidate_digest: r.candidate_digest,
            result_version: r.result_version,
            created_at: r.created_at,
        }
    }
}

#[derive(Clone)]
pub struct SurrealEvolutionRepository {
    engine: SurrealEngine,
    owner_id: Option<String>,
}

impl SurrealEvolutionRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine,
            owner_id: None,
        }
    }
    fn owner(&self) -> surrealdb::types::Value {
        optional(self.owner_id.clone())
    }
    async fn require_owned_experiment(&self, experiment_id: &str) -> Result<()> {
        if self
            .get_evolution_experiment(experiment_id)
            .await?
            .is_some()
        {
            Ok(())
        } else {
            Err(PhoenixError::NotFound {
                entity: "evolution experiment",
                id: experiment_id.to_owned(),
            })
        }
    }
    async fn create_for_experiment<T, R>(
        &self,
        experiment_id: &str,
        table: &'static str,
        id: &str,
        record: T,
    ) -> Result<R>
    where
        T: SurrealValue + Clone + Into<R>,
    {
        self.require_owned_experiment(experiment_id).await?;
        self.create(table, id, record.clone()).await?;
        Ok(record.into())
    }
    async fn create<T: SurrealValue>(&self, table: &'static str, id: &str, row: T) -> Result<()> {
        let _: Option<T> = self
            .engine
            .db()
            .create(RecordId::new(table, id.to_owned()))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
}

#[async_trait]
impl EvolutionRepository for SurrealEvolutionRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn EvolutionRepository> {
        Arc::new(Self {
            engine: self.engine.clone(),
            owner_id: Some(owner_id.to_owned()),
        })
    }

    async fn create_evolution_experiment(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        config_json: &str,
        dataset_source: Option<&str>,
        owner_id: Option<&str>,
    ) -> Result<EvolutionExperimentRow> {
        let now = chrono::Utc::now().to_rfc3339();
        let r = Experiment {
            record_id: id.into(),
            target_kind: target_kind.into(),
            target_name: target_name.into(),
            status: "running".into(),
            stage: "starting".into(),
            iteration: 0,
            config_json: config_json.into(),
            dataset_source: dataset_source.map(str::to_owned),
            baseline_score: None,
            best_score: None,
            owner_id: Some(
                self.owner_id
                    .clone()
                    .or_else(|| owner_id.map(str::to_owned))
                    // A created experiment always carries an owner: 0110 asserts
                    // owner_id is a non-empty string. The configured local owner
                    // is the documented fallback for unscoped plugin stores.
                    .unwrap_or_else(phoenix_surreal_engine::configured_owner),
            ),
            error: None,
            created_at: now.clone(),
            updated_at: now,
        };
        self.create("evolution_experiment", id, r.clone()).await?;
        Ok(r.into())
    }
    async fn get_evolution_experiment(&self, id: &str) -> Result<Option<EvolutionExperimentRow>> {
        let rows: Vec<Experiment> = self
            .engine
            .query_with(
                "SELECT * FROM evolution_experiment WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) LIMIT 1;",
                vec![("id", value(id.to_owned())), ("owner", self.owner())],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Into::into))
    }
    async fn set_evolution_experiment_stage(
        &self,
        id: &str,
        stage: &str,
        iteration: i64,
    ) -> Result<()> {
        self.engine.query_with::<Experiment>("UPDATE evolution_experiment SET stage = $stage, iteration = $iteration, updated_at = $now WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) RETURN AFTER;",vec![("stage",value(stage.to_owned())),("iteration",value(iteration)),("now",value(chrono::Utc::now().to_rfc3339())),("id",value(id.to_owned())),("owner",self.owner())]).await.map_err(storage_error)?;
        Ok(())
    }
    async fn finish_evolution_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline_score: Option<f64>,
        best_score: Option<f64>,
        error: Option<&str>,
    ) -> Result<()> {
        self.engine.query_with::<Experiment>("UPDATE evolution_experiment SET status = $status, stage = $stage, baseline_score = $baseline, best_score = $best, error = $error, updated_at = $now WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) RETURN AFTER;",vec![("status",value(status.to_owned())),("stage",value(stage.to_owned())),("baseline",optional(baseline_score)),("best",optional(best_score)),("error",optional(error.map(str::to_owned))),("now",value(chrono::Utc::now().to_rfc3339())),("id",value(id.to_owned())),("owner",self.owner())]).await.map_err(storage_error)?;
        Ok(())
    }
    async fn list_evolution_experiments(
        &self,
        kind: Option<&str>,
        name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EvolutionExperimentRow>> {
        let rows:Vec<Experiment>=self.engine.query_with("SELECT * FROM evolution_experiment WHERE ($owner = NONE OR owner_id = $owner) AND ($kind = NONE OR target_kind = $kind) AND ($name = NONE OR target_name = $name) ORDER BY created_at DESC, record_id DESC LIMIT $limit;",vec![("owner",self.owner()),("kind",optional(kind.map(str::to_owned))),("name",optional(name.map(str::to_owned))),("limit",value(limit.clamp(1,200) as i64))]).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
    async fn insert_evolution_candidate(
        &self,
        spec: EvolutionCandidateSpec<'_>,
    ) -> Result<EvolutionCandidateRow> {
        let record = Candidate {
            record_id: spec.id.into(),
            experiment_id: spec.experiment_id.into(),
            owner_id: self.owner_id.clone(),
            iteration: spec.iteration,
            target_kind: spec.target_kind.into(),
            target_name: spec.target_name.into(),
            body: spec.body.into(),
            parent_id: spec.parent_id.map(str::to_owned),
            state: spec.state.into(),
            score_json: spec.score_json.map(str::to_owned),
            composite: spec.composite,
            constraints_json: spec.constraints_json.into(),
            rejection_reason: spec.rejection_reason.map(str::to_owned),
            rationale: spec.rationale.map(str::to_owned),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.create_for_experiment(spec.experiment_id, "evolution_candidate", spec.id, record)
            .await
    }
    async fn list_evolution_candidates(&self, exp: &str) -> Result<Vec<EvolutionCandidateRow>> {
        let rows:Vec<Candidate>=self.engine.query_with("SELECT * FROM evolution_candidate WHERE experiment_id = $id AND ($owner = NONE OR owner_id = $owner) ORDER BY iteration ASC, created_at ASC, record_id ASC;",vec![("id",value(exp.to_owned())),("owner",self.owner())]).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
    async fn set_evolution_candidate_state(
        &self,
        id: &str,
        state: &str,
        composite: Option<f64>,
        score: Option<&str>,
        reason: Option<&str>,
    ) -> Result<()> {
        let mut q = String::from("UPDATE evolution_candidate SET state = $state");
        let mut p = vec![
            ("state", value(state.to_owned())),
            ("id", value(id.to_owned())),
            ("owner", self.owner()),
        ];
        if let Some(v) = composite {
            q.push_str(", composite = $composite");
            p.push(("composite", value(v)));
        }
        if let Some(v) = score {
            q.push_str(", score_json = $score");
            p.push(("score", value(v.to_owned())));
        }
        if let Some(v) = reason {
            q.push_str(", rejection_reason = $reason");
            p.push(("reason", value(v.to_owned())));
        }
        q.push_str(" WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) RETURN AFTER;");
        self.engine
            .query_with::<Candidate>(&q, p)
            .await
            .map_err(storage_error)?;
        Ok(())
    }
    async fn insert_evolution_evaluation(
        &self,
        spec: EvolutionEvaluationSpec<'_>,
    ) -> Result<EvolutionEvaluationRow> {
        let record = Evaluation {
            record_id: spec.id.into(),
            experiment_id: spec.experiment_id.into(),
            owner_id: self.owner_id.clone(),
            candidate_id: spec.candidate_id.map(str::to_owned),
            dataset_name: spec.dataset_name.into(),
            split: spec.split.into(),
            examples: spec.examples,
            score: spec.score,
            metrics_json: spec.metrics_json.into(),
            report_json: spec.report_json.map(str::to_owned),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.create_for_experiment(spec.experiment_id, "evolution_evaluation", spec.id, record)
            .await
    }
    async fn list_evolution_evaluations(&self, exp: &str) -> Result<Vec<EvolutionEvaluationRow>> {
        let rows:Vec<Evaluation>=self.engine.query_with("SELECT * FROM evolution_evaluation WHERE experiment_id = $id AND ($owner = NONE OR owner_id = $owner) ORDER BY created_at ASC, record_id ASC;",vec![("id",value(exp.to_owned())),("owner",self.owner())]).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
    async fn insert_evolution_examples(
        &self,
        exp: &str,
        dataset: &str,
        examples: &[(String, String, String, String, String)],
    ) -> Result<()> {
        self.require_owned_experiment(exp).await?;
        for (id, split, source, input, expected) in examples {
            let r = Example {
                record_id: id.clone(),
                experiment_id: exp.into(),
                owner_id: self.owner_id.clone(),
                dataset_name: dataset.into(),
                split: split.clone(),
                source: source.clone(),
                task_input: input.clone(),
                expected_behavior: expected.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            let rows: Vec<Example> = self.engine.query_with(
                "SELECT * FROM evolution_example WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) LIMIT 1;",
                vec![("id", value(id.clone())), ("owner", self.owner())],
            ).await.map_err(storage_error)?;
            if rows.is_empty() {
                self.create("evolution_example", id, r).await?;
            } else {
                let _: Option<Example> = self
                    .engine
                    .db()
                    .upsert(RecordId::new("evolution_example", id.clone()))
                    .content(r)
                    .await
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            }
        }
        Ok(())
    }
    async fn list_evolution_examples(&self, exp: &str) -> Result<Vec<EvolutionExampleRow>> {
        let rows: Vec<Example> = self
            .engine
            .query_with(
                "SELECT * FROM evolution_example WHERE experiment_id = $id AND ($owner = NONE OR owner_id = $owner) ORDER BY record_id ASC;",
                vec![("id", value(exp.to_owned())), ("owner", self.owner())],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
    async fn insert_evolution_traces(
        &self,
        exp: &str,
        candidate: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> Result<()> {
        self.require_owned_experiment(exp).await?;
        for (id, example, success, score, duration, json) in traces {
            let r = Trace {
                record_id: id.clone(),
                experiment_id: exp.into(),
                owner_id: self.owner_id.clone(),
                candidate_id: candidate.map(str::to_owned),
                example_id: example.clone(),
                success: *success,
                score: *score,
                duration_ms: *duration as i64,
                retries: 0,
                trace_json: json.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            let rows: Vec<Trace> = self.engine.query_with(
                "SELECT * FROM evolution_trace WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) LIMIT 1;",
                vec![("id", value(id.clone())), ("owner", self.owner())],
            ).await.map_err(storage_error)?;
            if rows.is_empty() {
                self.create("evolution_trace", id, r).await?;
            } else {
                let _: Option<Trace> = self
                    .engine
                    .db()
                    .upsert(RecordId::new("evolution_trace", id.clone()))
                    .content(r)
                    .await
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            }
        }
        Ok(())
    }
    async fn list_evolution_traces(
        &self,
        exp: &str,
        limit: usize,
    ) -> Result<Vec<(String, Option<String>, bool, f64, u64, String)>> {
        let rows:Vec<Trace>=self.engine.query_with("SELECT * FROM evolution_trace WHERE experiment_id = $id AND ($owner = NONE OR owner_id = $owner) ORDER BY created_at ASC, record_id ASC LIMIT $limit;",vec![("id",value(exp.to_owned())),("owner",self.owner()),("limit",value(limit.clamp(1,5000) as i64))]).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.record_id,
                    r.example_id,
                    r.success,
                    r.score,
                    r.duration_ms as u64,
                    r.trace_json,
                )
            })
            .collect())
    }
    async fn push_evolution_version(
        &self,
        id: &str,
        kind: &str,
        name: &str,
        body: &str,
        candidate: Option<&str>,
        note: Option<&str>,
    ) -> Result<EvolutionVersionRow> {
        if let Some(candidate_id) = candidate {
            let rows: Vec<Candidate> = self
                .engine
                .query_with(
                    "SELECT * FROM evolution_candidate WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) LIMIT 1;",
                    vec![("id", value(candidate_id.to_owned())), ("owner", self.owner())],
                )
                .await
                .map_err(storage_error)?;
            if rows.is_empty() {
                return Err(PhoenixError::NotFound {
                    entity: "evolution candidate",
                    id: candidate_id.to_owned(),
                });
            }
        }
        let rows:Vec<Version>=self.engine.query_with_at("BEGIN TRANSACTION; LET $next = (SELECT VALUE version FROM evolution_version WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name ORDER BY version DESC LIMIT 1)[0] ?? 0; UPDATE evolution_version SET live = false WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name; LET $created = CREATE type::record('evolution_version', $id) CONTENT { record_id: $id, owner_id: $owner, target_kind: $kind, target_name: $name, version: $next + 1, body: $body, live: true, source_candidate_id: $candidate, note: $note, created_at: $now }; RETURN $created; COMMIT TRANSACTION;",vec![("id",value(id.to_owned())),("owner",self.owner()),("kind",value(kind.to_owned())),("name",value(name.to_owned())),("body",value(body.to_owned())),("candidate",optional(candidate.map(str::to_owned))),("note",optional(note.map(str::to_owned))),("now",value(chrono::Utc::now().to_rfc3339()))],4).await.map_err(storage_error)?;
        rows.into_iter()
            .next()
            .map(Into::into)
            .ok_or_else(|| PhoenixError::Storage("version insert returned no row".to_string()))
    }
    async fn list_evolution_versions(
        &self,
        kind: &str,
        name: &str,
    ) -> Result<Vec<EvolutionVersionRow>> {
        let rows:Vec<Version>=self.engine.query_with("SELECT * FROM evolution_version WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name ORDER BY version ASC;",vec![("owner",self.owner()),("kind",value(kind.to_owned())),("name",value(name.to_owned()))]).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
    async fn set_evolution_live_version(
        &self,
        kind: &str,
        name: &str,
        version: i64,
    ) -> Result<Option<EvolutionVersionRow>> {
        let rows: Vec<Version> = self
            .engine
            .query_with_at(
                "BEGIN TRANSACTION; \
                 LET $selected = SELECT VALUE record_id FROM evolution_version \
                    WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name AND version = $version LIMIT 1; \
                 IF array::len($selected) > 0 { \
                    UPDATE evolution_version SET live = false WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name; \
                    UPDATE evolution_version SET live = true WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name AND version = $version; \
                 }; \
                 LET $row = SELECT * FROM evolution_version WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name AND version = $version; \
                 RETURN $row; \
                 COMMIT TRANSACTION;",
                vec![
                    ("kind", value(kind.to_owned())),
                    ("name", value(name.to_owned())),
                    ("owner", self.owner()),
                    ("version", value(version)),
                ],
                4,
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Into::into))
    }
    async fn commit_evolution_decision(
        &self,
        spec: EvolutionCommitSpec,
    ) -> Result<EvolutionCommitOutcome> {
        self.require_owned_experiment(&spec.decision.experiment_id)
            .await?;
        let owner_id = self.owner_id.clone();
        let attempt = self
            .engine
            .transaction_with_retry(move || {
                let spec = spec.clone();
                let owner_id = owner_id.clone();
                move |transaction| {
                    let spec = spec.clone();
                    let owner_id = owner_id.clone();
                    Box::pin(async move {
                        commit_in_transaction(transaction, &spec, owner_id.as_deref()).await
                    })
                }
            })
            .await
            .map_err(storage_error)?;
        match attempt {
            CommitAttempt::Committed(outcome) => Ok(*outcome),
            CommitAttempt::Conflict(reason) => Err(PhoenixError::Conflict(reason)),
        }
    }
    async fn list_evolution_decisions(&self, exp: &str) -> Result<Vec<EvolutionDecisionRow>> {
        let rows:Vec<Decision>=self.engine.query_with("SELECT * FROM evolution_decision WHERE experiment_id = $id AND ($owner = NONE OR owner_id = $owner) ORDER BY created_at ASC, record_id ASC;",vec![("id",value(exp.to_owned())),("owner",self.owner())]).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
}

/// The live-version pointer as read inside a commit transaction.
#[derive(Debug, Clone, SurrealValue)]
struct VersionPointer {
    version: i64,
    live: bool,
}

/// One attempt of a commit transaction. A refused guard is a committed no-op,
/// not an error, so the engine's retry wrapper can re-run it after a write
/// conflict and the caller receives a typed conflict instead of a storage fault.
enum CommitAttempt {
    Committed(Box<EvolutionCommitOutcome>),
    Conflict(String),
}

fn query_error(error: impl std::fmt::Display) -> SurrealError {
    SurrealError::Query(error.to_string())
}

/// The guarded read of the live-version pointer before a version change.
enum VersionGuard {
    Ready {
        next_version: i64,
        result_version: Option<i64>,
    },
    Conflict(String),
}

/// The target of an experiment, read when an audit-only decision guards the
/// live-version pointer.
#[derive(Debug, Clone, SurrealValue)]
struct ExperimentTarget {
    target_kind: String,
    target_name: String,
}

/// The body of [`EvolutionRepository::commit_evolution_decision`], run inside
/// one retrying SurrealDB transaction. Nothing is written before every guard
/// passes, and the guards re-run on retry, so a concurrent promotion is either
/// retried into a clean conflict or rejected by the unique version index.
async fn commit_in_transaction(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    spec: &EvolutionCommitSpec,
    owner_id: Option<&str>,
) -> crate::SurrealResult<CommitAttempt> {
    let owner = optional(owner_id.map(str::to_owned));
    let (next_version, result_version) = match guard_version(transaction, spec, &owner).await? {
        VersionGuard::Ready {
            next_version,
            result_version,
        } => (next_version, result_version),
        VersionGuard::Conflict(reason) => return Ok(CommitAttempt::Conflict(reason)),
    };
    if let Some(reason) = guard_candidate(transaction, spec, &owner).await? {
        return Ok(CommitAttempt::Conflict(reason));
    }
    let record = write_decision(transaction, spec, owner_id, result_version).await?;
    let version = write_version(transaction, spec, owner_id, next_version).await?;
    write_candidate_state(transaction, spec, &owner).await?;
    Ok(CommitAttempt::Committed(Box::new(EvolutionCommitOutcome {
        decision: record.into(),
        version,
    })))
}

async fn guard_version(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    spec: &EvolutionCommitSpec,
    owner: &surrealdb::types::Value,
) -> crate::SurrealResult<VersionGuard> {
    // The target whose live pointer is guarded: the version change's target
    // when there is one, else the experiment's target for an audit-only
    // decision that still supplied an expected baseline.
    let (kind, name) = match &spec.version_change {
        Some(change) => match change {
            EvolutionVersionChange::Publish {
                target_kind,
                target_name,
                ..
            }
            | EvolutionVersionChange::Activate {
                target_kind,
                target_name,
                ..
            } => (target_kind.clone(), target_name.clone()),
        },
        None if spec.expected_live_version.is_some() => {
            let mut response = transaction
                .query(
                    "SELECT target_kind, target_name FROM evolution_experiment \
                     WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) LIMIT 1;",
                )
                .bind(("id", value(spec.decision.experiment_id.clone())))
                .bind(("owner", owner.clone()))
                .await
                .map_err(query_error)?
                .check()
                .map_err(query_error)?;
            let rows: Vec<ExperimentTarget> = response.take(0).map_err(query_error)?;
            match rows.into_iter().next() {
                Some(row) => (row.target_kind, row.target_name),
                None => {
                    return Ok(VersionGuard::Conflict(format!(
                        "the experiment `{}` has no target to guard",
                        spec.decision.experiment_id
                    )))
                }
            }
        }
        None => {
            return Ok(VersionGuard::Ready {
                next_version: 0,
                result_version: None,
            });
        }
    };
    let mut response = transaction
        .query(
            "SELECT version, live FROM evolution_version \
             WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name \
             ORDER BY version DESC;",
        )
        .bind(("owner", owner.clone()))
        .bind(("kind", value(kind.clone())))
        .bind(("name", value(name.clone())))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    let versions: Vec<VersionPointer> = response.take(0).map_err(query_error)?;
    let live = versions
        .iter()
        .find(|row| row.live)
        .map(|row| row.version)
        .unwrap_or(0);
    if let Some(expected) = spec.expected_live_version {
        if expected != live {
            return Ok(VersionGuard::Conflict(format!(
                "the live version of `{kind}/{name}` moved from {expected} to {live}; \
                 re-read the target and review again"
            )));
        }
    }
    let Some(change) = &spec.version_change else {
        return Ok(VersionGuard::Ready {
            next_version: 0,
            result_version: None,
        });
    };
    let next_version = versions.iter().map(|row| row.version).max().unwrap_or(0) + 1;
    let result_version = match change {
        EvolutionVersionChange::Publish { .. } => Some(next_version),
        EvolutionVersionChange::Activate { version, .. } => {
            if !versions.iter().any(|row| row.version == *version) {
                return Ok(VersionGuard::Conflict(format!(
                    "there is no version {version} of `{kind}/{name}` to restore"
                )));
            }
            Some(*version)
        }
    };
    Ok(VersionGuard::Ready {
        next_version,
        result_version,
    })
}

/// Returns a conflict message when the candidate moved since the caller read it.
async fn guard_candidate(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    spec: &EvolutionCommitSpec,
    owner: &surrealdb::types::Value,
) -> crate::SurrealResult<Option<String>> {
    let Some(transition) = &spec.candidate else {
        return Ok(None);
    };
    let mut response = transaction
        .query(
            "SELECT VALUE state FROM evolution_candidate \
             WHERE record_id = $id AND ($owner = NONE OR owner_id = $owner) LIMIT 1;",
        )
        .bind(("id", value(transition.candidate_id.to_owned())))
        .bind(("owner", owner.clone()))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    let states: Vec<String> = response.take(0).map_err(query_error)?;
    if states.first().map(String::as_str) != Some(transition.expected_state.as_str()) {
        return Ok(Some(format!(
            "the candidate `{}` is no longer in state `{}`",
            transition.candidate_id, transition.expected_state
        )));
    }
    Ok(None)
}

async fn write_decision(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    spec: &EvolutionCommitSpec,
    owner_id: Option<&str>,
    result_version: Option<i64>,
) -> crate::SurrealResult<Decision> {
    let decision = &spec.decision;
    let record = Decision {
        record_id: decision.id.clone(),
        experiment_id: decision.experiment_id.clone(),
        owner_id: owner_id.map(str::to_owned),
        candidate_id: decision.candidate_id.clone(),
        decision: decision.decision.clone(),
        reason: decision.reason.clone(),
        decided_by: decision.decided_by.clone(),
        actor_role: decision.actor_role.clone(),
        baseline_version: decision.baseline_version,
        candidate_digest: decision.candidate_digest.clone(),
        result_version,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    transaction
        .query("CREATE type::record('evolution_decision', $id) CONTENT $record;")
        .bind(("id", value(decision.id.clone())))
        .bind(("record", value(record.clone())))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    Ok(record)
}

async fn write_version(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    spec: &EvolutionCommitSpec,
    owner_id: Option<&str>,
    next_version: i64,
) -> crate::SurrealResult<Option<EvolutionVersionRow>> {
    let now = chrono::Utc::now().to_rfc3339();
    match &spec.version_change {
        Some(EvolutionVersionChange::Publish {
            id,
            target_kind,
            target_name,
            body,
            note,
        }) => {
            clear_live_version(transaction, target_kind, target_name, owner_id).await?;
            let row = Version {
                record_id: id.clone(),
                owner_id: owner_id.map(str::to_owned),
                target_kind: target_kind.clone(),
                target_name: target_name.clone(),
                version: next_version,
                body: body.clone(),
                live: true,
                source_candidate_id: spec.decision.candidate_id.clone(),
                note: note.clone(),
                created_at: now,
            };
            transaction
                .query("CREATE type::record('evolution_version', $id) CONTENT $record;")
                .bind(("id", value(id.clone())))
                .bind(("record", value(row.clone())))
                .await
                .map_err(query_error)?
                .check()
                .map_err(query_error)?;
            Ok(Some(row.into()))
        }
        Some(EvolutionVersionChange::Activate {
            target_kind,
            target_name,
            version,
        }) => {
            clear_live_version(transaction, target_kind, target_name, owner_id).await?;
            let _: Vec<surrealdb::types::Value> = query_version_stmt(
                transaction,
                "UPDATE evolution_version SET live = true \
                 WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name \
                 AND version = $version;",
                owner_id,
                target_kind,
                target_name,
                *version,
            )
            .await?;
            let rows: Vec<Version> = query_version_stmt(
                transaction,
                "SELECT * FROM evolution_version \
                 WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name \
                 AND version = $version LIMIT 1;",
                owner_id,
                target_kind,
                target_name,
                *version,
            )
            .await?;
            Ok(rows.into_iter().next().map(Into::into))
        }
        None => Ok(None),
    }
}

fn bind_version_target<'q>(
    query: surrealdb::method::Query<'q, surrealdb::engine::any::Any>,
    owner_id: Option<&str>,
    target_kind: &str,
    target_name: &str,
) -> surrealdb::method::Query<'q, surrealdb::engine::any::Any> {
    query
        .bind(("owner", optional(owner_id.map(str::to_owned))))
        .bind(("kind", value(target_kind.to_owned())))
        .bind(("name", value(target_name.to_owned())))
}

async fn query_version_stmt<T: SurrealValue>(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    sql: &'static str,
    owner_id: Option<&str>,
    target_kind: &str,
    target_name: &str,
    version: i64,
) -> crate::SurrealResult<Vec<T>> {
    let mut response =
        bind_version_target(transaction.query(sql), owner_id, target_kind, target_name)
            .bind(("version", value(version)))
            .await
            .map_err(query_error)?
            .check()
            .map_err(query_error)?;
    response.take(0).map_err(query_error)
}

async fn clear_live_version(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    target_kind: &str,
    target_name: &str,
    owner_id: Option<&str>,
) -> crate::SurrealResult<()> {
    bind_version_target(
        transaction.query(
            "UPDATE evolution_version SET live = false \
             WHERE owner_id = $owner AND target_kind = $kind AND target_name = $name;",
        ),
        owner_id,
        target_kind,
        target_name,
    )
    .await
    .map_err(query_error)?
    .check()
    .map_err(query_error)?;
    Ok(())
}

async fn write_candidate_state(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    spec: &EvolutionCommitSpec,
    owner: &surrealdb::types::Value,
) -> crate::SurrealResult<()> {
    let Some(transition) = &spec.candidate else {
        return Ok(());
    };
    // The guarded update runs in the same transaction as the state guard, so a
    // rejection reason is committed with the decision that recorded it.
    let query = if transition.rejection_reason.is_some() {
        "UPDATE evolution_candidate SET state = $next, rejection_reason = $reason \
         WHERE record_id = $id AND state = $expected \
         AND ($owner = NONE OR owner_id = $owner);"
    } else {
        "UPDATE evolution_candidate SET state = $next \
         WHERE record_id = $id AND state = $expected \
         AND ($owner = NONE OR owner_id = $owner);"
    };
    let mut request = transaction
        .query(query)
        .bind(("next", value(transition.next_state.to_owned())))
        .bind(("id", value(transition.candidate_id.to_owned())))
        .bind(("expected", value(transition.expected_state.to_owned())))
        .bind(("owner", owner.clone()));
    if let Some(reason) = &transition.rejection_reason {
        request = request.bind(("reason", value(reason.clone())));
    }
    request
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    Ok(())
}

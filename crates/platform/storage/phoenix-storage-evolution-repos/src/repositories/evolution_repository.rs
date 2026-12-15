use super::common::storage_error;
use crate::{
    evolution::{
        EvolutionCandidateRow, EvolutionDecisionRow, EvolutionEvaluationRow, EvolutionExampleRow,
        EvolutionExperimentRow, EvolutionVersionRow,
    },
    EvolutionCandidateSpec, EvolutionEvaluationSpec, EvolutionRepository,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::{RecordId, SurrealValue};

use crate::{
    engine::{optional, value},
    SurrealEngine,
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
        let EvolutionCandidateSpec {
            id,
            experiment_id: exp,
            iteration,
            target_kind: kind,
            target_name: name,
            body,
            parent_id: parent,
            state,
            score_json: score,
            composite,
            constraints_json: constraints,
            rejection_reason: rejection,
            rationale,
        } = spec;
        self.require_owned_experiment(exp).await?;
        let r = Candidate {
            record_id: id.into(),
            experiment_id: exp.into(),
            owner_id: self.owner_id.clone(),
            iteration,
            target_kind: kind.into(),
            target_name: name.into(),
            body: body.into(),
            parent_id: parent.map(str::to_owned),
            state: state.into(),
            score_json: score.map(str::to_owned),
            composite,
            constraints_json: constraints.into(),
            rejection_reason: rejection.map(str::to_owned),
            rationale: rationale.map(str::to_owned),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.create("evolution_candidate", id, r.clone()).await?;
        Ok(r.into())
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
        let EvolutionEvaluationSpec {
            id,
            experiment_id: exp,
            candidate_id: candidate,
            dataset_name: dataset,
            split,
            examples,
            score,
            metrics_json: metrics,
            report_json: report,
        } = spec;
        self.require_owned_experiment(exp).await?;
        let r = Evaluation {
            record_id: id.into(),
            experiment_id: exp.into(),
            owner_id: self.owner_id.clone(),
            candidate_id: candidate.map(str::to_owned),
            dataset_name: dataset.into(),
            split: split.into(),
            examples,
            score,
            metrics_json: metrics.into(),
            report_json: report.map(str::to_owned),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.create("evolution_evaluation", id, r.clone()).await?;
        Ok(r.into())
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
    async fn insert_evolution_decision(
        &self,
        id: &str,
        exp: &str,
        candidate: Option<&str>,
        decision: &str,
        reason: Option<&str>,
        actor: Option<&str>,
    ) -> Result<EvolutionDecisionRow> {
        self.require_owned_experiment(exp).await?;
        let r = Decision {
            record_id: id.into(),
            experiment_id: exp.into(),
            owner_id: self.owner_id.clone(),
            candidate_id: candidate.map(str::to_owned),
            decision: decision.into(),
            reason: reason.map(str::to_owned),
            decided_by: actor.map(str::to_owned),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.create("evolution_decision", id, r.clone()).await?;
        Ok(r.into())
    }
    async fn list_evolution_decisions(&self, exp: &str) -> Result<Vec<EvolutionDecisionRow>> {
        let rows:Vec<Decision>=self.engine.query_with("SELECT * FROM evolution_decision WHERE experiment_id = $id AND ($owner = NONE OR owner_id = $owner) ORDER BY created_at ASC, record_id ASC;",vec![("id",value(exp.to_owned())),("owner",self.owner())]).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }
}

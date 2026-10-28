//! SurrealDB adapter for goal assessment and hill climbing.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::assessment::{
    evaluate_stop_rule, validate_assessment, Assessment, AssessmentIteration, AssessmentRepository,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct AssessmentRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: String,
    metric: String,
    direction: String,
    baseline: f64,
    target: f64,
    stop_rule: String,
    iterations: i64,
    converged: bool,
    last_measured: Option<f64>,
    updated_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct AssessmentIterationRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: String,
    step: i64,
    baseline: f64,
    target: f64,
    evidence: String,
    action: String,
    measured: f64,
    delta: f64,
    stopped: bool,
    reason: Option<String>,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealAssessmentRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealAssessmentRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: AssessmentRecord) -> Assessment {
        Assessment {
            record_id: record.record_id,
            goal_id: record.goal_id,
            metric: record.metric,
            direction: record.direction,
            baseline: record.baseline,
            target: record.target,
            stop_rule: record.stop_rule,
            iterations: record.iterations,
            converged: record.converged,
            last_measured: record.last_measured,
            updated_at: record.updated_at.to_string(),
        }
    }

    fn iter_row(record: AssessmentIterationRecord) -> AssessmentIteration {
        AssessmentIteration {
            record_id: record.record_id,
            goal_id: record.goal_id,
            step: record.step,
            baseline: record.baseline,
            target: record.target,
            evidence: record.evidence,
            action: record.action,
            measured: record.measured,
            delta: record.delta,
            stopped: record.stopped,
            reason: record.reason,
            created_at: record.created_at.to_string(),
        }
    }
}

#[async_trait]
impl AssessmentRepository for SurrealAssessmentRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AssessmentRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn upsert_assessment(
        &self,
        goal_id: &str,
        metric: &str,
        direction: &str,
        baseline: f64,
        target: f64,
        stop_rule: &str,
    ) -> Result<Assessment> {
        validate_assessment(metric, direction, baseline, target)?;
        let statement = r#"
            UPSERT type::record('assessment', $goal) CONTENT {
                record_id: $goal,
                owner_id: $owner,
                goal_id: $goal,
                metric: $metric,
                direction: $direction,
                baseline: $baseline,
                target: $target,
                stop_rule: $stop_rule,
                iterations: 0,
                converged: false,
                last_measured: NONE,
                updated_at: time::now()
            } RETURN AFTER;
        "#;
        let records: Vec<AssessmentRecord> = self
            .engine
            .query_with::<AssessmentRecord>(
                statement,
                vec![
                    ("goal", value(goal_id.to_owned())),
                    ("owner", value(self.owner_id.clone())),
                    ("metric", value(metric.to_owned())),
                    ("direction", value(direction.to_owned())),
                    ("baseline", value(baseline)),
                    ("target", value(target)),
                    ("stop_rule", value(stop_rule.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("assessment upsert returned no record".into()))
    }

    async fn get_assessment(&self, goal_id: &str) -> Result<Option<Assessment>> {
        let rows: Vec<AssessmentRecord> = self
            .engine
            .query_with(
                "SELECT * FROM assessment WHERE owner_id = $owner AND record_id = $goal LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(goal_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn record_iteration(
        &self,
        goal_id: &str,
        baseline: f64,
        target: f64,
        evidence: &str,
        action: &str,
        measured: f64,
    ) -> Result<AssessmentIteration> {
        let existing: Vec<AssessmentRecord> = self
            .engine
            .query_with(
                "SELECT * FROM assessment WHERE owner_id = $owner AND record_id = $goal LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(goal_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let assessment = existing
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Invalid(format!("no assessment for goal {goal_id}")))?;
        let step = assessment.iterations + 1;
        let delta = measured - baseline;
        let stopped = evaluate_stop_rule(
            &assessment.stop_rule,
            step,
            delta,
            measured,
            assessment.target,
        );

        let id = phoenix_core::EventId::new().to_string();
        let iter: Vec<AssessmentIterationRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('assessment_iteration', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    goal_id: $goal,
                    step: $step,
                    baseline: $baseline,
                    target: $target,
                    evidence: $evidence,
                    action: $action,
                    measured: $measured,
                    delta: $delta,
                    stopped: $stopped,
                    reason: NONE,
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(goal_id.to_owned())),
                    ("step", value(step)),
                    ("baseline", value(baseline)),
                    ("target", value(target)),
                    ("evidence", value(evidence.to_owned())),
                    ("action", value(action.to_owned())),
                    ("measured", value(measured)),
                    ("delta", value(delta)),
                    ("stopped", value(stopped)),
                ],
            )
            .await
            .map_err(Self::storage)?;

        self.engine
            .query_with::<serde_json::Value>(
                "UPDATE type::record('assessment', $goal) SET iterations = $step, last_measured = $measured, converged = $stopped, updated_at = time::now() RETURN AFTER;",
                vec![
                    ("goal", value(goal_id.to_owned())),
                    ("step", value(step)),
                    ("measured", value(measured)),
                    ("stopped", value(stopped)),
                ],
            )
            .await
            .map_err(Self::storage)?;

        iter.into_iter()
            .next()
            .map(Self::iter_row)
            .ok_or_else(|| PhoenixError::Storage("iteration insert returned no record".into()))
    }

    async fn mark_converged(&self, goal_id: &str, reason: Option<&str>) -> Result<Assessment> {
        let updated: Vec<AssessmentRecord> = self
            .engine
            .query_with(
                "UPDATE type::record('assessment', $goal) SET converged = true, updated_at = time::now() RETURN AFTER;",
                vec![("goal", value(goal_id.to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        let _ = reason;
        updated
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("mark_converged returned no record".into()))
    }

    async fn list_iterations(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> Result<Vec<AssessmentIteration>> {
        let limit = limit.clamp(1, 1000) as i64;
        let rows: Vec<AssessmentIterationRecord> = self
            .engine
            .query_with(
                "SELECT * FROM assessment_iteration WHERE owner_id = $owner AND goal_id = $goal ORDER BY step ASC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("goal", value(goal_id.to_owned())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::iter_row).collect())
    }

    async fn recover_state(&self, goal_id: &str) -> Result<Option<Assessment>> {
        self.get_assessment(goal_id).await
    }
}

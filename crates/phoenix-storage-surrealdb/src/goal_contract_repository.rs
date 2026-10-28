//! Goal contracts and evidence checks stored in native SurrealDB records.

use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result};
use phoenix_storage::{
    GoalAssessment, GoalAssessmentIteration, GoalContract, GoalContractRepository, GoalIntegrity,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::SurrealCoreStore;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct GoalContractRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: RecordId,
    criteria: String,
    verification: Option<String>,
    state: String,
    created_at: Datetime,
    updated_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct GoalAssessmentRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: RecordId,
    name: String,
    metric: String,
    direction: String,
    baseline: f64,
    target: f64,
    tolerance: f64,
    min_improvement: f64,
    max_iterations: i64,
    patience: i64,
    iteration_count: i64,
    stale_iterations: i64,
    best_value: f64,
    state: String,
    stop_reason: Option<String>,
    created_at: Datetime,
    updated_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct GoalAssessmentIterationRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    assessment_id: String,
    sequence: i64,
    value: f64,
    improved: bool,
    best_value: f64,
    state: String,
    stop_reason: Option<String>,
    evidence_json: String,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealGoalContractRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealGoalContractRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: GoalContractRecord) -> GoalContract {
        GoalContract {
            id: record.record_id,
            goal_id: match record.goal_id.key {
                surrealdb::types::RecordIdKey::String(value) => value,
                surrealdb::types::RecordIdKey::Uuid(value) => value.to_string(),
                surrealdb::types::RecordIdKey::Number(value) => value.to_string(),
                other => serde_json::to_string(&other).unwrap_or_default(),
            },
            criteria: record.criteria,
            verification: record.verification,
            state: record.state,
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.map(|value| value.to_string()),
        }
    }

    fn assessment_row(record: GoalAssessmentRecord) -> GoalAssessment {
        GoalAssessment {
            id: record.record_id,
            goal_id: match record.goal_id.key {
                surrealdb::types::RecordIdKey::String(value) => value,
                surrealdb::types::RecordIdKey::Uuid(value) => value.to_string(),
                surrealdb::types::RecordIdKey::Number(value) => value.to_string(),
                other => serde_json::to_string(&other).unwrap_or_default(),
            },
            name: record.name,
            metric: record.metric,
            direction: record.direction,
            baseline: record.baseline,
            target: record.target,
            tolerance: record.tolerance,
            min_improvement: record.min_improvement,
            max_iterations: record.max_iterations as u32,
            patience: record.patience as u32,
            iteration_count: record.iteration_count as u32,
            stale_iterations: record.stale_iterations as u32,
            best_value: record.best_value,
            state: record.state,
            stop_reason: record.stop_reason,
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.map(|value| value.to_string()),
        }
    }

    fn assessment_iteration_row(
        record: GoalAssessmentIterationRecord,
    ) -> Result<GoalAssessmentIteration> {
        let evidence = serde_json::from_str(&record.evidence_json).map_err(|error| {
            PhoenixError::Storage(format!("assessment evidence is corrupt: {error}"))
        })?;
        Ok(GoalAssessmentIteration {
            id: record.record_id,
            assessment_id: record.assessment_id,
            sequence: record.sequence as u32,
            value: record.value,
            improved: record.improved,
            best_value: record.best_value,
            state: record.state,
            stop_reason: record.stop_reason,
            evidence,
            created_at: record.created_at.to_string(),
        })
    }
}

#[async_trait]
impl GoalContractRepository for SurrealGoalContractRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn GoalContractRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn set_goal_contract(
        &self,
        goal_id: GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> Result<GoalContract> {
        let criteria = criteria.trim();
        if criteria.is_empty() || criteria.len() > 4096 {
            return Err(PhoenixError::Invalid(
                "a goal contract criterion must contain 1..=4096 bytes".into(),
            ));
        }
        let goal = self
            .core
            .get_goal_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            })?;
        let now = Datetime::now();
        let record_id = phoenix_core::EventId::new().to_string();
        let record = GoalContractRecord {
            id: RecordId::new("goal_contract", record_id.as_str()),
            record_id: record_id.clone(),
            owner_id: self.owner_id.clone(),
            goal_id: goal.id,
            criteria: criteria.to_string(),
            verification: verification.map(str::to_string),
            state: "open".into(),
            created_at: now,
            updated_at: None,
        };
        let _: Option<GoalContractRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(GoalContract {
            id: record_id,
            goal_id: goal_id.to_string(),
            criteria: criteria.to_string(),
            verification: verification.map(str::to_string),
            state: "open".into(),
            created_at: now.to_string(),
            updated_at: None,
        })
    }

    async fn list_goal_contracts(&self, goal_id: GoalId) -> Result<Vec<GoalContract>> {
        let goal = self
            .core
            .get_goal_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            })?;
        let records: Vec<GoalContractRecord> = self.core.engine().query_with(
            "SELECT * FROM goal_contract WHERE goal_id = $goal AND owner_id = $owner ORDER BY created_at ASC;",
            vec![
                ("goal", surrealdb::types::Value::from_t(goal.id)),
                ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
            ],
        ).await.map_err(Self::storage)?;
        Ok(records.into_iter().map(Self::row).collect())
    }

    async fn check_goal_integrity(&self, goal_id: GoalId) -> Result<GoalIntegrity> {
        let contracts = self.list_goal_contracts(goal_id).await?;
        let tasks = self
            .core
            .list_tasks_for_goal_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?;
        let results = tasks
            .iter()
            .filter_map(|task| task.result.as_deref())
            .collect::<Vec<_>>();
        let mut met = Vec::new();
        let mut unmet = Vec::new();
        for contract in contracts {
            let criteria = contract.criteria.trim().to_lowercase();
            let verification = contract
                .verification
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if results.iter().any(|result| {
                let result = result.to_lowercase();
                !criteria.is_empty() && result.contains(&criteria)
                    || !verification.is_empty() && result.contains(&verification)
            }) {
                met.push(contract.criteria);
            } else {
                unmet.push(contract.criteria);
            }
        }
        let tasks_without_result = tasks
            .iter()
            .filter(|task| {
                task.result
                    .as_deref()
                    .is_none_or(|result| result.trim().is_empty())
            })
            .map(|task| task.title.clone())
            .collect::<Vec<_>>();
        let complete = unmet.is_empty() && tasks_without_result.is_empty();
        Ok(GoalIntegrity {
            goal_id: goal_id.to_string(),
            met,
            unmet,
            tasks_without_result,
            complete,
        })
    }

    async fn create_goal_assessment(
        &self,
        goal_id: GoalId,
        name: &str,
        metric: &str,
        direction: &str,
        baseline: f64,
        target: f64,
        tolerance: f64,
        min_improvement: f64,
        max_iterations: u32,
        patience: u32,
    ) -> Result<GoalAssessment> {
        let name = name.trim();
        let metric = metric.trim();
        if name.is_empty()
            || name.len() > 200
            || metric.is_empty()
            || metric.len() > 200
            || !matches!(direction, "maximize" | "minimize" | "target")
            || !baseline.is_finite()
            || !target.is_finite()
            || !tolerance.is_finite()
            || tolerance < 0.0
            || !min_improvement.is_finite()
            || min_improvement < 0.0
            || !(1..=100).contains(&max_iterations)
            || !(1..=100).contains(&patience)
        {
            return Err(PhoenixError::Invalid(
                "invalid measurable assessment definition or bounds".into(),
            ));
        }
        let goal = self
            .core
            .get_goal_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            })?;
        let id = phoenix_core::EventId::new().to_string();
        let now = Datetime::now();
        let record = GoalAssessmentRecord {
            id: RecordId::new("goal_assessment", id.as_str()),
            record_id: id.clone(),
            owner_id: self.owner_id.clone(),
            goal_id: goal.id,
            name: name.into(),
            metric: metric.into(),
            direction: direction.into(),
            baseline,
            target,
            tolerance,
            min_improvement,
            max_iterations: max_iterations as i64,
            patience: patience as i64,
            iteration_count: 0,
            stale_iterations: 0,
            best_value: baseline,
            state: "active".into(),
            stop_reason: None,
            created_at: now,
            updated_at: None,
        };
        let _: Option<GoalAssessmentRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record.clone())
            .await
            .map_err(Self::storage)?;
        Ok(Self::assessment_row(record))
    }

    async fn list_goal_assessments(&self, goal_id: GoalId) -> Result<Vec<GoalAssessment>> {
        let goal = self
            .core
            .get_goal_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            })?;
        let records: Vec<GoalAssessmentRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM goal_assessment WHERE goal_id = $goal AND owner_id = $owner ORDER BY created_at DESC LIMIT 100;",
                vec![
                    ("goal", surrealdb::types::Value::from_t(goal.id)),
                    ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(records.into_iter().map(Self::assessment_row).collect())
    }

    async fn goal_assessment_belongs_to(
        &self,
        goal_id: GoalId,
        assessment_id: &str,
    ) -> Result<bool> {
        let goal = self
            .core
            .get_goal_for_owner(&goal_id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "goal",
                id: goal_id.to_string(),
            })?;
        let records: Vec<GoalAssessmentRecord> = self.core.engine().query_with(
            "SELECT * FROM goal_assessment WHERE record_id = $id AND goal_id = $goal AND owner_id = $owner LIMIT 1;",
            vec![
                ("id", surrealdb::types::Value::from_t(assessment_id)),
                ("goal", surrealdb::types::Value::from_t(goal.id)),
                ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
            ],
        ).await.map_err(Self::storage)?;
        Ok(!records.is_empty())
    }

    async fn record_goal_assessment_iteration(
        &self,
        assessment_id: &str,
        value: f64,
        evidence: &serde_json::Value,
    ) -> Result<GoalAssessmentIteration> {
        let evidence_json = serde_json::to_string(evidence)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if !value.is_finite() || evidence.is_null() || evidence_json.len() > 16 * 1024 {
            return Err(PhoenixError::Invalid(
                "assessment iteration requires a finite measurement and bounded evidence".into(),
            ));
        }
        let iteration_id = phoenix_core::EventId::new().to_string();
        let query = "BEGIN TRANSACTION; LET $assessment = SELECT * FROM goal_assessment WHERE record_id = $assessment_id AND owner_id = $owner LIMIT 1; IF array::len($assessment) = 0 { THROW 'assessment not found'; }; IF $assessment[0].state != 'active' { THROW 'assessment is no longer active'; }; LET $sequence = $assessment[0].iteration_count + 1; IF $sequence > $assessment[0].max_iterations { THROW 'assessment iteration limit reached'; }; LET $improved = IF $assessment[0].direction = 'maximize' THEN $value >= $assessment[0].best_value + $assessment[0].min_improvement ELSE IF $assessment[0].direction = 'minimize' THEN $value <= $assessment[0].best_value - $assessment[0].min_improvement ELSE math::abs($value - $assessment[0].target) + $assessment[0].min_improvement < math::abs($assessment[0].best_value - $assessment[0].target) END END; LET $best = IF $improved THEN $value ELSE $assessment[0].best_value END; LET $stale = IF $improved THEN 0 ELSE $assessment[0].stale_iterations + 1 END; LET $target_met = IF $assessment[0].direction = 'maximize' THEN $value >= $assessment[0].target ELSE IF $assessment[0].direction = 'minimize' THEN $value <= $assessment[0].target ELSE math::abs($value - $assessment[0].target) <= $assessment[0].tolerance END END; LET $reason = IF $target_met THEN 'target_reached' ELSE IF $sequence >= $assessment[0].max_iterations THEN 'max_iterations' ELSE IF $stale >= $assessment[0].patience THEN 'stalled' ELSE NONE END END END; LET $state = IF $reason = NONE THEN 'active' ELSE IF $reason = 'target_reached' THEN 'succeeded' ELSE IF $reason = 'stalled' THEN 'stalled' ELSE 'exhausted' END END END; UPDATE $assessment[0].id SET iteration_count = $sequence, stale_iterations = $stale, best_value = $best, state = $state, stop_reason = $reason, updated_at = time::now() WHERE owner_id = $owner; CREATE type::record('goal_assessment_iteration', $iteration_id) CONTENT { record_id: $iteration_id, owner_id: $owner, assessment_id: $assessment_id, sequence: $sequence, value: $value, improved: $improved, best_value: $best, state: $state, stop_reason: $reason, evidence_json: $evidence, created_at: time::now() }; COMMIT TRANSACTION;";
        self.core
            .engine()
            .execute_with(
                query,
                vec![
                    (
                        "assessment_id",
                        surrealdb::types::Value::from_t(assessment_id),
                    ),
                    (
                        "owner",
                        surrealdb::types::Value::from_t(self.owner_id.clone()),
                    ),
                    (
                        "iteration_id",
                        surrealdb::types::Value::from_t(iteration_id.clone()),
                    ),
                    ("value", surrealdb::types::Value::from_t(value)),
                    ("evidence", surrealdb::types::Value::from_t(evidence_json)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let rows: Vec<GoalAssessmentIterationRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM goal_assessment_iteration WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", surrealdb::types::Value::from_t(iteration_id)),
                    ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("assessment iteration was not persisted".into()))
            .and_then(Self::assessment_iteration_row)
    }

    async fn list_goal_assessment_iterations(
        &self,
        assessment_id: &str,
        limit: usize,
    ) -> Result<Vec<GoalAssessmentIteration>> {
        let assessment: Vec<GoalAssessmentRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM goal_assessment WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", surrealdb::types::Value::from_t(assessment_id)),
                    ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        if assessment.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "goal assessment",
                id: assessment_id.into(),
            });
        }
        let records: Vec<GoalAssessmentIterationRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM goal_assessment_iteration WHERE assessment_id = $id AND owner_id = $owner ORDER BY sequence ASC LIMIT $limit;",
                vec![
                    ("id", surrealdb::types::Value::from_t(assessment_id)),
                    ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
                    ("limit", surrealdb::types::Value::from_t(limit.clamp(1, 100) as i64)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .map(Self::assessment_iteration_row)
            .collect()
    }
}

use crate::{
    GoalAssessment, GoalAssessmentIteration, GoalAssessmentSpec, GoalContract,
    GoalContractRepository, GoalIntegrity,
};
use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result};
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

/// Normalizes human-written evidence for an exact comparison: surrounding
/// whitespace removed, internal whitespace collapsed and case folded. This is
/// deliberately not a substring test: quoting a criterion is not evidence.
fn normalize_evidence(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn task_succeeded(state: &str) -> bool {
    phoenix_core::TaskState::parse(state).is_some_and(|state| state.is_success())
}

/// Whether a structured JSON value carries `expected` as an exact string leaf.
fn json_has_exact_string(value: &serde_json::Value, expected: &str) -> bool {
    match value {
        serde_json::Value::String(text) => normalize_evidence(text) == expected,
        serde_json::Value::Array(items) => items
            .iter()
            .any(|item| json_has_exact_string(item, expected)),
        serde_json::Value::Object(fields) => fields
            .values()
            .any(|field| json_has_exact_string(field, expected)),
        _ => false,
    }
}

/// A contract criterion is met only by exact evidence: the whole task result
/// or an exact string leaf of a JSON result. A criterion quoted inside
/// unrelated prose does not count.
fn result_verifies_criterion(result: &str, criteria: &str, verification: Option<&str>) -> bool {
    let criterion = normalize_evidence(criteria);
    if criterion.is_empty() {
        return false;
    }
    let verification = verification
        .map(normalize_evidence)
        .filter(|value| !value.is_empty());
    let matches =
        |candidate: &str| candidate == criterion || verification.as_deref() == Some(candidate);
    if matches(&normalize_evidence(result)) {
        return true;
    }
    match serde_json::from_str::<serde_json::Value>(result) {
        Ok(value) => {
            json_has_exact_string(&value, &criterion)
                || verification
                    .as_deref()
                    .is_some_and(|verification| json_has_exact_string(&value, verification))
        }
        Err(_) => false,
    }
}

#[derive(Clone)]
pub struct SurrealGoalContractRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealGoalContractRepository {
    phoenix_storage_contracts::storage_repo_new!(core, SurrealCoreStore);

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
        let mut met = Vec::new();
        let mut unmet = Vec::new();
        for contract in &contracts {
            let verified = tasks.iter().any(|task| {
                task_succeeded(&task.state)
                    && task.result.as_deref().is_some_and(|result| {
                        result_verifies_criterion(
                            result,
                            &contract.criteria,
                            contract.verification.as_deref(),
                        )
                    })
            });
            if verified {
                met.push(contract.criteria.clone());
            } else {
                unmet.push(contract.criteria.clone());
            }
        }
        // A task that can still produce a result blocks completion; a task that
        // is terminally failed/cancelled/skipped never will, so it must not
        // block forever. A completed task without a result is a data-integrity
        // anomaly and stays visible here.
        let tasks_without_result = tasks
            .iter()
            .filter(|task| {
                task.result
                    .as_deref()
                    .is_none_or(|result| result.trim().is_empty())
                    && !matches!(
                        phoenix_core::TaskState::parse(&task.state),
                        Some(
                            phoenix_core::TaskState::Failed
                                | phoenix_core::TaskState::Cancelled
                                | phoenix_core::TaskState::Skipped
                        )
                    )
            })
            .map(|task| task.title.clone())
            .collect::<Vec<_>>();
        // An empty goal has verified nothing. Without a contract, the tasks
        // themselves are the only evidence, so every one of them must have
        // succeeded; with contracts, the contract verdicts are the authority.
        let has_task_evidence =
            !tasks.is_empty() && tasks.iter().all(|task| task_succeeded(&task.state));
        let verified = !contracts.is_empty() || has_task_evidence;
        let complete = verified && unmet.is_empty() && tasks_without_result.is_empty();
        Ok(GoalIntegrity {
            goal_id: goal_id.to_string(),
            met,
            unmet,
            tasks_without_result,
            complete,
        })
    }

    async fn create_goal_assessment(&self, spec: GoalAssessmentSpec<'_>) -> Result<GoalAssessment> {
        let GoalAssessmentSpec {
            goal_id,
            name,
            metric,
            direction,
            baseline,
            target,
            tolerance,
            min_improvement,
            max_iterations,
            patience,
        } = spec;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repositories::task_repository::SurrealTaskRepository;
    use crate::{GoalRow, TaskRepository, TaskRow};
    use phoenix_core::TaskId;

    async fn open_goal(owner: &str) -> (SurrealCoreStore, SurrealTaskRepository, GoalId) {
        let engine = crate::SurrealEngine::open_isolated()
            .await
            .expect("an isolated external SurrealDB test store");
        let core = SurrealCoreStore::new(engine);
        let goal_id = GoalId::new();
        let tasks = SurrealTaskRepository::new(core.clone(), owner);
        tasks
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "integrity goal".into(),
                description: None,
                state: "active".into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .expect("the goal is created");
        (core, tasks, goal_id)
    }

    fn task_row(goal_id: GoalId, state: &str, result: Option<&str>) -> TaskRow {
        TaskRow {
            id: TaskId::new().to_string(),
            goal_id: goal_id.to_string(),
            title: format!("{state} task"),
            state: state.into(),
            result: result.map(str::to_string),
            created_at: chrono::Utc::now().to_rfc3339(),
            ..TaskRow::default()
        }
    }

    #[tokio::test]
    async fn an_empty_goal_is_not_reported_complete() {
        let owner = "integrity-empty-owner";
        let (core, _, goal_id) = open_goal(owner).await;
        let integrity = SurrealGoalContractRepository::new(core, owner)
            .check_goal_integrity(goal_id)
            .await
            .expect("integrity is checked");
        assert!(!integrity.complete, "an empty goal verified nothing");
    }

    #[tokio::test]
    async fn exact_task_evidence_meets_a_contract_and_a_quoted_criterion_does_not() {
        let owner = "integrity-match-owner";
        let (core, tasks, goal_id) = open_goal(owner).await;
        tasks
            .insert_task(&task_row(
                goal_id,
                "completed",
                Some("The contract says \"parser is fixed\"."),
            ))
            .await
            .expect("the quoting task is inserted");
        let contracts = SurrealGoalContractRepository::new(core.clone(), owner);
        contracts
            .set_goal_contract(goal_id, "parser is fixed", None)
            .await
            .expect("the contract is set");

        let integrity = contracts
            .check_goal_integrity(goal_id)
            .await
            .expect("integrity is checked");
        assert!(integrity.met.is_empty(), "quoting is not evidence");
        assert_eq!(integrity.unmet, vec!["parser is fixed"]);
        assert!(!integrity.complete);

        tasks
            .insert_task(&task_row(goal_id, "completed", Some("parser is fixed")))
            .await
            .expect("the exact-evidence task is inserted");
        let integrity = contracts
            .check_goal_integrity(goal_id)
            .await
            .expect("integrity is checked");
        assert_eq!(integrity.met, vec!["parser is fixed"]);
        assert!(integrity.complete);
    }

    #[tokio::test]
    async fn a_failed_task_without_a_result_does_not_block_a_met_contract() {
        let owner = "integrity-failed-owner";
        let (core, tasks, goal_id) = open_goal(owner).await;
        tasks
            .insert_task(&task_row(goal_id, "completed", Some("parser is fixed")))
            .await
            .expect("the successful task is inserted");
        tasks
            .insert_task(&task_row(goal_id, "failed", None))
            .await
            .expect("the failed task is inserted");
        let contracts = SurrealGoalContractRepository::new(core, owner);
        contracts
            .set_goal_contract(goal_id, "parser is fixed", None)
            .await
            .expect("the contract is set");

        let integrity = contracts
            .check_goal_integrity(goal_id)
            .await
            .expect("integrity is checked");
        assert!(
            integrity.tasks_without_result.is_empty(),
            "{:?}",
            integrity.tasks_without_result
        );
        assert!(
            integrity.complete,
            "a terminally failed task never yields a result"
        );
    }

    #[test]
    fn a_quoted_criterion_inside_prose_is_not_evidence() {
        // The old substring check accepted this: the criterion appears word
        // for word inside a sentence that merely quotes it.
        assert!(!result_verifies_criterion(
            "The contract says \"parser is fixed\" but nothing was changed.",
            "parser is fixed",
            None,
        ));
        assert!(!result_verifies_criterion(
            "covered by the report, allegedly",
            "parser is fixed",
            Some("covered"),
        ));
    }

    #[test]
    fn exact_result_text_is_evidence_with_case_and_whitespace_folded() {
        assert!(result_verifies_criterion(
            "  Parser   is FIXED ",
            "parser is fixed",
            None,
        ));
        assert!(result_verifies_criterion(
            "parser is fixed",
            "parser is fixed",
            None,
        ));
        assert!(!result_verifies_criterion(
            "parser is fixed and covered",
            "parser is fixed",
            None,
        ));
        assert!(!result_verifies_criterion("anything at all", "  ", None));
    }

    #[test]
    fn exact_verification_text_is_evidence() {
        assert!(result_verifies_criterion(
            "covered",
            "parser is fixed",
            Some("covered")
        ));
        assert!(!result_verifies_criterion(
            "coverage report attached",
            "parser is fixed",
            Some("covered"),
        ));
    }

    #[test]
    fn structured_json_results_match_only_exact_string_leaves() {
        let result = r#"{"status":"done","checks":["parser is fixed",{"note":"all tests pass"}]}"#;
        assert!(json_has_exact_string(
            &serde_json::from_str(result).expect("json"),
            &normalize_evidence("parser is fixed"),
        ));
        assert!(json_has_exact_string(
            &serde_json::from_str(result).expect("json"),
            &normalize_evidence("All tests  pass"),
        ));
        assert!(!json_has_exact_string(
            &serde_json::from_str(result).expect("json"),
            &normalize_evidence("parser is"),
        ));
        assert!(result_verifies_criterion(result, "parser is fixed", None));
        assert!(!result_verifies_criterion(
            r#"{"note":"the parser is fixed and covered"}"#,
            "parser is fixed",
            None,
        ));
    }

    #[test]
    fn only_successful_task_states_can_provide_evidence() {
        assert!(task_succeeded("completed"));
        assert!(task_succeeded("skipped"));
        assert!(!task_succeeded("failed"));
        assert!(!task_succeeded("cancelled"));
        assert!(!task_succeeded("running"));
        assert!(!task_succeeded("not-a-state"));
    }
}

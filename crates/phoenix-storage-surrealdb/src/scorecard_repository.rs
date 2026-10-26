//! Owner-scoped turn scorecards backed by SurrealDB.
//!
//! One `review_scorecard` row per reviewed turn: the self-review verdict, the
//! three efficacy scores, and the improvement note the next turn should
//! attempt. Plain string run/thread ids plus an owner index keep the rows
//! telemetry-shaped (a scorecard survives even when its run is pruned), while
//! the FULLTEXT-free aggregate queries stay index-only.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{ScorecardAverages, ScorecardRepository, ScorecardVerdict, TurnScorecard};
use serde::Deserialize;
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordIdKey, SurrealValue, Value};

use crate::SurrealEngine;

#[derive(Debug, Deserialize, SurrealValue)]
struct ScorecardRow {
    record_id: String,
    run_id: String,
    thread_id: String,
    turn: Option<i64>,
    verdict: String,
    goal_adherence: Option<i64>,
    tool_efficiency: Option<i64>,
    verification_evidence: Option<i64>,
    what_worked: Option<String>,
    what_failed: Option<String>,
    next_turn_improvement: Option<String>,
    proposals: Option<Vec<String>>,
    model: Option<String>,
    duration_ms: Option<i64>,
    created_at: Datetime,
}

impl ScorecardRow {
    fn to_record(self) -> TurnScorecard {
        TurnScorecard {
            id: Some(self.record_id),
            run_id: self.run_id,
            thread_id: self.thread_id,
            turn: self.turn.unwrap_or_default().max(0) as u32,
            verdict: ScorecardVerdict::parse(&self.verdict).unwrap_or(ScorecardVerdict::Partial),
            goal_adherence: self.goal_adherence.unwrap_or_default().clamp(0, 100) as u8,
            tool_efficiency: self.tool_efficiency.unwrap_or_default().clamp(0, 100) as u8,
            verification_evidence: self.verification_evidence.unwrap_or_default().clamp(0, 100)
                as u8,
            what_worked: self.what_worked.unwrap_or_default(),
            what_failed: self.what_failed.unwrap_or_default(),
            next_turn_improvement: self.next_turn_improvement.unwrap_or_default(),
            proposals: self.proposals.unwrap_or_default(),
            model: self.model,
            duration_ms: self.duration_ms.unwrap_or_default().max(0) as u64,
            created_at: Some(self.created_at.to_string()),
        }
    }
}

/// The turn scorecard rows over one SurrealDB engine.
#[derive(Clone)]
pub struct SurrealScorecardRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealScorecardRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
}

fn optional_text(value: Option<&str>) -> Value {
    match value.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => Value::from_t(text.to_string()),
        None => Value::None,
    }
}

#[async_trait]
impl ScorecardRepository for SurrealScorecardRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ScorecardRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn record_scorecard(&self, scorecard: &TurnScorecard) -> Result<String> {
        let record_id = scorecard
            .id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
        let rows: Vec<RecordIdRow> = self
            .engine
            .query_with(
                "CREATE review_scorecard SET record_id = $record_id, owner_id = $owner, \
                 run_id = $run, thread_id = $thread, turn = $turn, verdict = $verdict, \
                 goal_adherence = $goal, tool_efficiency = $tools, \
                 verification_evidence = $verify, what_worked = $worked, \
                 what_failed = $failed, next_turn_improvement = $next, \
                 proposals = $proposals, model = $model, duration_ms = $duration, \
                 created_at = time::now() RETURN record_id;",
                vec![
                    ("record_id", Value::from_t(record_id.clone())),
                    ("owner", Value::from_t(self.owner_id.clone())),
                    ("run", Value::from_t(scorecard.run_id.clone())),
                    ("thread", Value::from_t(scorecard.thread_id.clone())),
                    ("turn", Value::from_t(scorecard.turn as i64)),
                    (
                        "verdict",
                        Value::from_t(scorecard.verdict.as_str().to_string()),
                    ),
                    ("goal", Value::from_t(scorecard.goal_adherence as i64)),
                    ("tools", Value::from_t(scorecard.tool_efficiency as i64)),
                    (
                        "verify",
                        Value::from_t(scorecard.verification_evidence as i64),
                    ),
                    (
                        "worked",
                        optional_text(Some(scorecard.what_worked.as_str())),
                    ),
                    (
                        "failed",
                        optional_text(Some(scorecard.what_failed.as_str())),
                    ),
                    (
                        "next",
                        optional_text(Some(scorecard.next_turn_improvement.as_str())),
                    ),
                    ("proposals", Value::from_t(scorecard.proposals.clone())),
                    ("model", optional_text(scorecard.model.as_deref())),
                    (
                        "duration",
                        Value::from_t(scorecard.duration_ms.min(i64::MAX as u64) as i64),
                    ),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows
            .first()
            .map(|row| row.record_id.clone())
            .unwrap_or(record_id))
    }

    async fn list_thread_scorecards(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<TurnScorecard>> {
        let rows: Vec<ScorecardRow> = self
            .engine
            .query_with(
                "SELECT record_id, run_id, thread_id, turn, verdict, goal_adherence, \
                 tool_efficiency, verification_evidence, what_worked, what_failed, \
                 next_turn_improvement, proposals, model, duration_ms, created_at \
                 FROM review_scorecard WHERE owner_id = $owner AND thread_id = $thread \
                 ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
                vec![
                    ("owner", Value::from_t(self.owner_id.clone())),
                    ("thread", Value::from_t(thread_id.to_string())),
                    ("limit", Value::from_t(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(ScorecardRow::to_record).collect())
    }

    async fn recent_scorecards(&self, limit: usize) -> Result<Vec<TurnScorecard>> {
        let rows: Vec<ScorecardRow> = self
            .engine
            .query_with(
                "SELECT record_id, run_id, thread_id, turn, verdict, goal_adherence, \
                 tool_efficiency, verification_evidence, what_worked, what_failed, \
                 next_turn_improvement, proposals, model, duration_ms, created_at \
                 FROM review_scorecard WHERE owner_id = $owner \
                 ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
                vec![
                    ("owner", Value::from_t(self.owner_id.clone())),
                    ("limit", Value::from_t(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        let mut records: Vec<TurnScorecard> =
            rows.into_iter().map(ScorecardRow::to_record).collect();
        records.reverse();
        Ok(records)
    }

    async fn average_scores(&self, limit: usize) -> Result<ScorecardAverages> {
        let recent = self.recent_scorecards(limit).await?;
        let turns = recent.len() as u64;
        if turns == 0 {
            return Ok(ScorecardAverages::default());
        }
        let sum =
            |pick: fn(&TurnScorecard) -> u8| recent.iter().map(|row| pick(row) as f64).sum::<f64>();
        let effective = recent
            .iter()
            .filter(|row| row.verdict == ScorecardVerdict::Effective)
            .count() as f64;
        Ok(ScorecardAverages {
            turns,
            goal_adherence: sum(|row| row.goal_adherence) / turns as f64,
            tool_efficiency: sum(|row| row.tool_efficiency) / turns as f64,
            verification_evidence: sum(|row| row.verification_evidence) / turns as f64,
            effective_rate_bp: effective / turns as f64 * 10_000.0,
        })
    }
}

#[derive(Debug, Deserialize, SurrealValue)]
struct RecordIdRow {
    record_id: String,
}

fn record_key(key: RecordIdKey) -> String {
    match key {
        RecordIdKey::String(value) => value,
        other => serde_json::to_string(&other).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scorecard() -> TurnScorecard {
        TurnScorecard {
            id: None,
            run_id: "run-1".into(),
            thread_id: "thread-1".into(),
            turn: 2,
            verdict: ScorecardVerdict::Effective,
            goal_adherence: 90,
            tool_efficiency: 70,
            verification_evidence: 85,
            what_worked: "the patch applied first try".into(),
            what_failed: "one stale test needed a second run".into(),
            next_turn_improvement: "run the suite before claiming done".into(),
            proposals: vec!["verify-before-done".into()],
            model: Some("gpt-4o-mini".into()),
            duration_ms: 1_500,
            created_at: None,
        }
    }

    #[tokio::test]
    async fn scorecards_round_trip_and_aggregate() {
        let engine = crate::SurrealEngine::open_in_memory()
            .await
            .expect("engine");
        let repository = SurrealScorecardRepository::new(engine, "owner-a");

        let id = repository
            .record_scorecard(&scorecard())
            .await
            .expect("recorded");
        let mut second = scorecard();
        second.turn = 3;
        second.verdict = ScorecardVerdict::Ineffective;
        repository
            .record_scorecard(&second)
            .await
            .expect("recorded");

        let listed = repository
            .list_thread_scorecards("thread-1", 10)
            .await
            .expect("listed");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].turn, 2, "oldest first");
        assert_eq!(listed[0].verdict, ScorecardVerdict::Effective);
        assert_eq!(listed[0].proposals, vec!["verify-before-done".to_string()]);

        let averages = repository.average_scores(10).await.expect("averaged");
        assert_eq!(averages.turns, 2);
        assert_eq!(averages.effective_rate_bp, 5_000.0);
        assert_eq!(averages.goal_adherence, 90.0);

        // Another owner sees nothing.
        let other_engine = crate::SurrealEngine::open_in_memory()
            .await
            .expect("engine");
        let other = SurrealScorecardRepository::new(other_engine, "owner-b");
        assert!(other.recent_scorecards(10).await.unwrap().is_empty());

        // A scoped copy reads the original owner's rows.
        assert_eq!(
            repository
                .scoped_to("owner-a")
                .recent_scorecards(10)
                .await
                .unwrap()
                .len(),
            2
        );
        let _ = id;
    }
}

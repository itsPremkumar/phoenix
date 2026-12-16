use super::common::storage_error;
use crate::{
    feedback::{FeedbackEvent, FeedbackOpportunity, FeedbackStats, StoredBelief, StoredDecision},
    FeedbackSubmission, LearningRepository,
};
use async_trait::async_trait;
use chrono::{Duration, Utc};
use phoenix_core::{PhoenixError, Result};
use surrealdb::types::SurrealValue;

use crate::{
    engine::{optional, value},
    SurrealEngine,
};

/// Read shape of `learning_feedback`.
///
/// The domain id is read from `record_id`, never from `id`: SurrealDB reserves
/// `id` for the record id itself, so the historical `SET id = $id` write never
/// created a data field. Rows written before the rename therefore carry no
/// `record_id`; their domain id is the hex-encoded record key, so an upgrade
/// backfill must decode it (`record_id = <hex decode of id>`).
#[derive(Debug, Clone, SurrealValue)]
struct FeedbackRecord {
    record_id: String,
    kind: String,
    tool: Option<String>,
    success: Option<bool>,
    error_kind: Option<String>,
    message: Option<String>,
    run_id: Option<String>,
    thread_id: Option<String>,
    digest: Option<String>,
    created_at: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct DecisionRecord {
    digest: String,
    tool: String,
    canonical: String,
    output: String,
    is_error: bool,
    saved_tokens: i64,
    recorded_at: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct BeliefRecord {
    key: String,
    value: String,
    confidence: String,
    origin: String,
    recorded_at: String,
    last_verified: String,
    hits: i64,
    last_used: Option<String>,
    notes: Option<String>,
}

#[derive(Clone)]
pub struct SurrealLearningRepository {
    engine: SurrealEngine,
}

impl SurrealLearningRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
    fn key(value: &str) -> String {
        super::common::hex_encode(value)
    }
    fn feedback(row: FeedbackRecord) -> FeedbackEvent {
        FeedbackEvent {
            id: row.record_id,
            kind: row.kind,
            tool: row.tool,
            success: row.success,
            error_kind: row.error_kind,
            message: row.message,
            run_id: row.run_id,
            thread_id: row.thread_id,
            digest: row.digest,
            created_at: row.created_at,
        }
    }
    fn decision(row: DecisionRecord) -> StoredDecision {
        StoredDecision {
            digest: row.digest,
            tool: row.tool,
            canonical: row.canonical,
            output: row.output,
            is_error: row.is_error,
            saved_tokens: row.saved_tokens,
            recorded_at: row.recorded_at,
        }
    }
    fn belief(row: BeliefRecord) -> StoredBelief {
        StoredBelief {
            key: row.key,
            value: row.value,
            confidence: row.confidence,
            origin: row.origin,
            recorded_at: row.recorded_at,
            last_verified: row.last_verified,
            hits: row.hits,
            last_used: row.last_used,
            notes: row.notes,
        }
    }
}

#[async_trait]
impl LearningRepository for SurrealLearningRepository {
    async fn record_feedback(&self, feedback: FeedbackSubmission<'_>) -> Result<FeedbackEvent> {
        let FeedbackSubmission {
            kind,
            tool,
            success,
            error_kind,
            message,
            run_id,
            thread_id,
            digest,
        } = feedback;
        let id = phoenix_core::EventId::new().to_string();
        let now = Utc::now().to_rfc3339();
        let key = Self::key(&id);
        let rows: Vec<FeedbackRecord> = self.engine.query_with(
            "CREATE type::record(\"learning_feedback\", $key) SET record_id = $id, kind = $kind, tool = $tool, success = $success, error_kind = $error_kind, message = $message, run_id = $run_id, thread_id = $thread_id, digest = $digest, created_at = $now RETURN AFTER;",
            vec![("key", value(key)), ("id", value(id)), ("kind", value(kind.as_str().to_owned())),
                ("tool", optional(tool.map(str::to_owned))), ("success", optional(success)),
                ("error_kind", optional(error_kind.map(str::to_owned))), ("message", optional(message.map(str::to_owned))),
                ("run_id", optional(run_id.map(str::to_owned))), ("thread_id", optional(thread_id.map(str::to_owned))),
                ("digest", optional(digest.map(str::to_owned))), ("now", value(now))],
        ).await.map_err(storage_error)?;
        rows.into_iter().next().map(Self::feedback).ok_or_else(|| {
            PhoenixError::Storage("SurrealDB did not return the learning feedback record".into())
        })
    }

    async fn list_feedback(&self, kind: Option<&str>, limit: usize) -> Result<Vec<FeedbackEvent>> {
        let rows: Vec<FeedbackRecord> = self.engine.query_with(
            "SELECT * FROM learning_feedback WHERE $kind = NONE OR kind = $kind ORDER BY created_at DESC, id DESC LIMIT $limit;",
            vec![("kind", optional(kind.map(str::to_owned))), ("limit", value(limit.clamp(1, 1000) as i64))],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::feedback).collect())
    }

    async fn feedback_stats(&self, since_days: u64) -> Result<FeedbackStats> {
        let since =
            (Utc::now() - Duration::days(since_days.min(i64::MAX as u64) as i64)).to_rfc3339();
        let rows: Vec<FeedbackRecord> = self
            .engine
            .query_with(
                "SELECT * FROM learning_feedback WHERE created_at >= $since;",
                vec![("since", value(since))],
            )
            .await
            .map_err(storage_error)?;
        let mut stats = FeedbackStats::default();
        for row in rows {
            match row.kind.as_str() {
                "tool_exec" => {
                    stats.tool_executions += 1;
                    if row.success == Some(false) {
                        stats.tool_failures += 1;
                    }
                }
                "user_correction" => stats.user_corrections += 1,
                "provider_error" => stats.provider_errors += 1,
                "self_heal" => stats.self_heals += 1,
                _ => {}
            }
        }
        Ok(stats)
    }

    async fn feedback_opportunities(&self, since_days: u64) -> Result<Vec<FeedbackOpportunity>> {
        let stats = self.feedback_stats(since_days).await?;
        let events = self.list_feedback(None, 500).await?;
        let mut opportunities = Vec::new();
        if stats.tool_failure_rate() > 0.4 && stats.tool_executions >= 5 {
            let mut by_tool: std::collections::HashMap<String, (u64, u64)> =
                std::collections::HashMap::new();
            for event in &events {
                if event.kind != "tool_exec" {
                    continue;
                }
                let counts = by_tool
                    .entry(event.tool.clone().unwrap_or_else(|| "unknown".into()))
                    .or_insert((0, 0));
                counts.0 += 1;
                if event.success == Some(false) {
                    counts.1 += 1;
                }
            }
            for (tool, (total, failures)) in by_tool {
                if failures * 5 > total * 2 {
                    opportunities.push(FeedbackOpportunity {
                        kind: "tool_failure_rate".into(),
                        subject: tool.clone(),
                        detail: format!("{failures} of {total} calls failed"),
                        evidence: events
                            .iter()
                            .filter(|event| event.tool.as_deref() == Some(tool.as_str()))
                            .map(|event| event.id.clone())
                            .collect(),
                        confidence: (failures as f64 / total as f64).min(1.0),
                    });
                }
            }
        }
        if stats.user_corrections >= 3 {
            opportunities.push(FeedbackOpportunity {
                kind: "user_corrections".into(),
                subject: "user".into(),
                detail: format!("{} user corrections were recorded", stats.user_corrections),
                evidence: events
                    .iter()
                    .filter(|event| event.kind == "user_correction")
                    .map(|event| event.id.clone())
                    .collect(),
                confidence: (stats.user_corrections as f64 / 3.0).min(1.0),
            });
        }
        if stats.provider_errors >= 3 {
            opportunities.push(FeedbackOpportunity {
                kind: "provider_errors".into(),
                subject: "provider".into(),
                detail: format!("{} provider errors were recorded", stats.provider_errors),
                evidence: events
                    .iter()
                    .filter(|event| event.kind == "provider_error")
                    .map(|event| event.id.clone())
                    .collect(),
                confidence: (stats.provider_errors as f64 / 3.0).min(1.0),
            });
        }
        Ok(opportunities)
    }

    async fn store_decision(&self, decision: &StoredDecision) -> Result<()> {
        let key = Self::key(&decision.digest);
        let _: Vec<DecisionRecord> = self.engine.query_with(
            "UPSERT type::record(\"learning_decision\", $key) SET record_id = $key, digest = digest ?? $digest, tool = tool ?? $tool, canonical = canonical ?? $canonical, output = $output, is_error = $is_error, saved_tokens = $saved_tokens, recorded_at = $recorded_at RETURN AFTER;",
            vec![("key", value(key)), ("digest", value(decision.digest.clone())), ("tool", value(decision.tool.clone())),
                ("canonical", value(decision.canonical.clone())), ("output", value(decision.output.clone())),
                ("is_error", value(decision.is_error)), ("saved_tokens", value(decision.saved_tokens)),
                ("recorded_at", value(decision.recorded_at.clone()))],
        ).await.map_err(storage_error)?;
        Ok(())
    }

    async fn list_decisions(&self, limit: usize) -> Result<Vec<StoredDecision>> {
        let rows: Vec<DecisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM learning_decision ORDER BY recorded_at DESC LIMIT $limit;",
                vec![("limit", value(limit.clamp(1, 1000) as i64))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::decision).collect())
    }

    async fn clear_decisions(&self) -> Result<usize> {
        let rows: Vec<DecisionRecord> = self
            .engine
            .query_with("DELETE learning_decision RETURN BEFORE;", vec![])
            .await
            .map_err(storage_error)?;
        Ok(rows.len())
    }

    async fn store_belief(&self, belief: &StoredBelief) -> Result<()> {
        let key = Self::key(&belief.key);
        let _: Vec<BeliefRecord> = self.engine.query_with(
            "UPSERT type::record(\"learning_belief\", $record_key) SET record_id = $record_key, key = $key, value = $value, confidence = $confidence, origin = origin ?? $origin, recorded_at = recorded_at ?? $recorded_at, last_verified = $last_verified, hits = $hits, last_used = $last_used, notes = $notes RETURN AFTER;",
            vec![("record_key", value(key)), ("key", value(belief.key.clone())),
                ("value", value(belief.value.clone())), ("confidence", value(belief.confidence.clone())),
                ("origin", value(belief.origin.clone())), ("recorded_at", value(belief.recorded_at.clone())),
                ("last_verified", value(belief.last_verified.clone())), ("hits", value(belief.hits)),
                ("last_used", optional(belief.last_used.clone())), ("notes", optional(belief.notes.clone()))],
        ).await.map_err(storage_error)?;
        Ok(())
    }

    async fn list_stored_beliefs(
        &self,
        confidence: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredBelief>> {
        let rows: Vec<BeliefRecord> = self.engine.query_with(
            "SELECT * FROM learning_belief WHERE $confidence = NONE OR confidence = $confidence ORDER BY key ASC LIMIT $limit;",
            vec![("confidence", optional(confidence.map(str::to_owned))), ("limit", value(limit.clamp(1, 1000) as i64))],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::belief).collect())
    }

    async fn touch_belief(&self, key: &str) -> Result<bool> {
        let rows: Vec<BeliefRecord> = self.engine.query_with(
            "UPDATE learning_belief SET hits += 1, last_used = $now WHERE key = $key RETURN AFTER;",
            vec![("key", value(key.to_owned())), ("now", value(Utc::now().to_rfc3339()))],
        ).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
}

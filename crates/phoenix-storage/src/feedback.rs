//! The feedback ledger, the persisted decision cache and the belief store.
//!
//! These three live together because they answer the same question from three
//! directions: **what has this runtime learned?**
//!
//! * The **feedback ledger** records events: a tool failed, the user corrected the
//!   agent, a provider errored. It is evidence, and nothing else. The self-evolution
//!   subsystem reads it to decide what to improve; the ledger itself never changes
//!   anything.
//! * The **decision cache** remembers deterministic answers so they are not recomputed.
//! * The **belief store** holds what the agent believes to be true, with a confidence
//!   level and a source.

use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result};

/// What a feedback event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackKind {
    /// A tool call.
    ToolExec,
    /// The user corrected the agent.
    UserCorrection,
    /// A provider request failed.
    ProviderError,
    /// A self-heal action was taken.
    SelfHeal,
}

impl FeedbackKind {
    /// The stored name.
    pub fn as_str(&self) -> &'static str {
        match self {
            FeedbackKind::ToolExec => "tool_exec",
            FeedbackKind::UserCorrection => "user_correction",
            FeedbackKind::ProviderError => "provider_error",
            FeedbackKind::SelfHeal => "self_heal",
        }
    }

    /// The name, parsed back.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "tool_exec" => FeedbackKind::ToolExec,
            "user_correction" => FeedbackKind::UserCorrection,
            "provider_error" => FeedbackKind::ProviderError,
            "self_heal" => FeedbackKind::SelfHeal,
            _ => return None,
        })
    }
}

/// One ledger entry.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FeedbackEvent {
    pub id: String,
    pub kind: String,
    pub tool: Option<String>,
    pub success: Option<bool>,
    pub error_kind: Option<String>,
    pub message: Option<String>,
    pub run_id: Option<String>,
    pub thread_id: Option<String>,
    /// A stable digest of the context, used to dedupe repeated events.
    pub digest: Option<String>,
    pub created_at: String,
}

/// The counts the evolution subsystem looks at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedbackStats {
    /// The tool executions recorded.
    pub tool_executions: u64,
    /// The tool executions that failed.
    pub tool_failures: u64,
    /// The user corrections recorded.
    pub user_corrections: u64,
    /// The provider errors recorded.
    pub provider_errors: u64,
    /// The self-heal actions recorded.
    pub self_heals: u64,
}

impl FeedbackStats {
    /// The share of the tool executions that failed.
    pub fn tool_failure_rate(&self) -> f64 {
        if self.tool_executions == 0 {
            0.0
        } else {
            self.tool_failures as f64 / self.tool_executions as f64
        }
    }
}

/// A decision, as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredDecision {
    pub digest: String,
    pub tool: String,
    pub canonical: String,
    pub output: String,
    pub is_error: bool,
    pub saved_tokens: i64,
    pub recorded_at: String,
}

/// A belief, as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBelief {
    pub key: String,
    pub value: String,
    pub confidence: String,
    pub origin: String,
    pub recorded_at: String,
    pub last_verified: String,
    pub hits: i64,
    pub last_used: Option<String>,
    pub notes: Option<String>,
}

impl crate::Store {
    /// Record a feedback event.
    ///
    /// The message is expected to be redacted by the caller: the ledger is a durable
    /// record and must not become a place where a secret survives.
    pub async fn record_feedback(
        &self,
        kind: FeedbackKind,
        tool: Option<&str>,
        success: Option<bool>,
        error_kind: Option<&str>,
        message: Option<&str>,
        run_id: Option<&str>,
        thread_id: Option<&str>,
        digest: Option<&str>,
    ) -> Result<FeedbackEvent> {
        let id = phoenix_core::EventId::new().to_string();
        let kind = kind.as_str().to_string();
        let tool = tool.map(|value| value.to_string());
        let success = success.map(|value| if value { 1i64 } else { 0i64 });
        let error_kind = error_kind.map(|value| value.to_string());
        let message = message.map(|value| value.to_string());
        let run_id = run_id.map(|value| value.to_string());
        let thread_id = thread_id.map(|value| value.to_string());
        let digest = digest.map(|value| value.to_string());
        let pool = self.pool.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO feedback_events(id, kind, tool, success, error_kind, \
                         message, run_id, thread_id, digest, created_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, datetime('now'))",
                        rusqlite::params![
                            id,
                            kind,
                            tool,
                            success,
                            error_kind,
                            message,
                            run_id,
                            thread_id,
                            digest
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, kind, tool, success, error_kind, message, run_id, thread_id, \
                         digest, created_at FROM feedback_events WHERE id = ?1",
                        rusqlite::params![id],
                        |row| {
                            Ok(FeedbackEvent {
                                id: row.get(0)?,
                                kind: row.get(1)?,
                                tool: row.get(2)?,
                                success: row.get::<_, Option<i64>>(3)?.map(|value| value != 0),
                                error_kind: row.get(4)?,
                                message: row.get(5)?,
                                run_id: row.get(6)?,
                                thread_id: row.get(7)?,
                                digest: row.get(8)?,
                                created_at: row.get(9)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The ledger entries, newest first.
    pub async fn list_feedback(
        &self,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<FeedbackEvent>> {
        let pool = self.pool.clone();
        let kind = kind.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, kind, tool, success, error_kind, message, run_id, thread_id, \
                         digest, created_at FROM feedback_events \
                         WHERE (?1 IS NULL OR kind = ?1) ORDER BY created_at DESC, id DESC \
                         LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![kind, limit.clamp(1, 1000) as i64],
                        |row| {
                            Ok(FeedbackEvent {
                                id: row.get(0)?,
                                kind: row.get(1)?,
                                tool: row.get(2)?,
                                success: row.get::<_, Option<i64>>(3)?.map(|value| value != 0),
                                error_kind: row.get(4)?,
                                message: row.get(5)?,
                                run_id: row.get(6)?,
                                thread_id: row.get(7)?,
                                digest: row.get(8)?,
                                created_at: row.get(9)?,
                            })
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

    /// The counts the evolution subsystem looks at.
    pub async fn feedback_stats(&self, since_days: u64) -> Result<FeedbackStats> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let since = (Utc::now() - chrono::Duration::days(since_days as i64))
                    .to_rfc3339();
                let mut statement = connection
                    .prepare(
                        "SELECT kind, COUNT(*), SUM(CASE WHEN success = 0 THEN 1 ELSE 0 END) \
                         FROM feedback_events WHERE created_at >= ?1 GROUP BY kind",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params![since], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, Option<i64>>(2)?,
                        ))
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut stats = FeedbackStats::default();
                for row in rows {
                    let (kind, count, failures) = row.map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    match kind.as_str() {
                        "tool_exec" => {
                            stats.tool_executions = count as u64;
                            stats.tool_failures = failures.unwrap_or(0) as u64;
                        }
                        "user_correction" => stats.user_corrections = count as u64,
                        "provider_error" => stats.provider_errors = count as u64,
                        "self_heal" => stats.self_heals = count as u64,
                        _ => {}
                    }
                }
                Ok(stats)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The opportunities the evolution subsystem looks for.
    ///
    /// The thresholds are the ones the subsystem uses: a tool that fails often, a user
    /// that corrects often, a provider that errs often. Each opportunity carries the
    /// evidence it rests on, so a proposal can point at the events that produced it.
    pub async fn feedback_opportunities(
        &self,
        since_days: u64,
    ) -> Result<Vec<FeedbackOpportunity>> {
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
                let tool = event.tool.clone().unwrap_or_else(|| "unknown".into());
                let entry = by_tool.entry(tool).or_insert((0, 0));
                entry.0 += 1;
                if event.success == Some(false) {
                    entry.1 += 1;
                }
            }
            for (tool, (total, failures)) in by_tool {
                let tool_name = tool.clone();
                if failures * 5 > total * 2 {
                    opportunities.push(FeedbackOpportunity {
                        kind: "tool_failure_rate".into(),
                        subject: tool,
                        detail: format!("{failures} of {total} calls failed"),
                        evidence: events
                            .iter()
                            .filter(|event| event.tool.as_deref() == Some(tool_name.as_str()))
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

    /// Store a decision.
    pub async fn store_decision(&self, decision: &StoredDecision) -> Result<()> {
        let pool = self.pool.clone();
        let decision = decision.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO decision_cache(digest, tool, canonical, output, is_error, \
                         saved_tokens, recorded_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                         ON CONFLICT(digest) DO UPDATE SET output = ?4, is_error = ?5, \
                         saved_tokens = ?6, recorded_at = ?7",
                        rusqlite::params![
                            decision.digest,
                            decision.tool,
                            decision.canonical,
                            decision.output,
                            if decision.is_error { 1i64 } else { 0i64 },
                            decision.saved_tokens,
                            decision.recorded_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The stored decisions.
    pub async fn list_decisions(&self, limit: usize) -> Result<Vec<StoredDecision>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT digest, tool, canonical, output, is_error, saved_tokens, \
                         recorded_at FROM decision_cache ORDER BY recorded_at DESC LIMIT ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params![limit.clamp(1, 1000) as i64], |row| {
                        Ok(StoredDecision {
                            digest: row.get(0)?,
                            tool: row.get(1)?,
                            canonical: row.get(2)?,
                            output: row.get(3)?,
                            is_error: row.get::<_, i64>(4)? != 0,
                            saved_tokens: row.get(5)?,
                            recorded_at: row.get(6)?,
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

    /// Forget every stored decision.
    pub async fn clear_decisions(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute("DELETE FROM decision_cache", [])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Store a belief.
    pub async fn store_belief(&self, belief: &StoredBelief) -> Result<()> {
        let pool = self.pool.clone();
        let belief = belief.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO beliefs(key, value, confidence, origin, recorded_at, \
                         last_verified, hits, last_used, notes) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                         ON CONFLICT(key) DO UPDATE SET value = ?2, confidence = ?3, \
                         last_verified = ?6, hits = ?7, last_used = ?8, notes = ?9",
                        rusqlite::params![
                            belief.key,
                            belief.value,
                            belief.confidence,
                            belief.origin,
                            belief.recorded_at,
                            belief.last_verified,
                            belief.hits,
                            belief.last_used,
                            belief.notes
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The stored beliefs.
    pub async fn list_stored_beliefs(
        &self,
        confidence: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredBelief>> {
        let pool = self.pool.clone();
        let confidence = confidence.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT key, value, confidence, origin, recorded_at, last_verified, hits, \
                         last_used, notes FROM beliefs WHERE (?1 IS NULL OR confidence = ?1) \
                         ORDER BY key ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![confidence, limit.clamp(1, 1000) as i64],
                        |row| {
                            Ok(StoredBelief {
                                key: row.get(0)?,
                                value: row.get(1)?,
                                confidence: row.get(2)?,
                                origin: row.get(3)?,
                                recorded_at: row.get(4)?,
                                last_verified: row.get(5)?,
                                hits: row.get(6)?,
                                last_used: row.get(7)?,
                                notes: row.get(8)?,
                            })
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

    /// Record that a belief was recalled.
    pub async fn touch_belief(&self, key: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let key = key.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE beliefs SET hits = hits + 1, last_used = datetime('now') \
                         WHERE key = ?1",
                        rusqlite::params![key],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Forget every belief.
    pub async fn clear_beliefs(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute("DELETE FROM beliefs", [])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// A pattern the evolution subsystem should look at.
#[derive(Debug, Clone, PartialEq)]
pub struct FeedbackOpportunity {
    /// What kind of pattern this is.
    pub kind: String,
    /// What the pattern is about.
    pub subject: String,
    /// A human-readable description.
    pub detail: String,
    /// The feedback events the pattern rests on.
    pub evidence: Vec<String>,
    /// How strongly the evidence supports the pattern, between 0 and 1.
    pub confidence: f64,
}

/// The instant a stored record was written, parsed back.
pub fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_feedback_event_is_recorded_and_counted() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("feedback.db")).unwrap();
        store
            .record_feedback(
                FeedbackKind::ToolExec,
                Some("fs_read"),
                Some(false),
                Some("not_found"),
                Some("the file is missing"),
                None,
                None,
                None,
            )
            .await
            .unwrap();

        let stats = store.feedback_stats(30).await.unwrap();
        assert_eq!(stats.tool_executions, 1);
        assert_eq!(stats.tool_failures, 1);
        assert!((stats.tool_failure_rate() - 1.0).abs() < f64::EPSILON);

        let events = store.list_feedback(Some("tool_exec"), 10).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].tool.as_deref(), Some("fs_read"));
        assert_eq!(events[0].success, Some(false));
    }

    #[tokio::test]
    async fn the_opportunities_follow_the_thresholds() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("feedback.db")).unwrap();
        for _ in 0..5 {
            store
                .record_feedback(
                    FeedbackKind::ToolExec,
                    Some("fs_read"),
                    Some(false),
                    Some("not_found"),
                    None,
                    None,
                    None,
                    None,
                )
                .await
                .unwrap();
        }
        let opportunities = store.feedback_opportunities(30).await.unwrap();
        assert!(opportunities
            .iter()
            .any(|opportunity| opportunity.kind == "tool_failure_rate"
                && opportunity.subject == "fs_read"));
    }

    #[tokio::test]
    async fn a_decision_is_stored_and_read_back() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("decisions.db")).unwrap();
        store
            .store_decision(&StoredDecision {
                digest: "abc".into(),
                tool: "fs_read".into(),
                canonical: "{}".into(),
                output: "the contents".into(),
                is_error: false,
                saved_tokens: 42,
                recorded_at: Utc::now().to_rfc3339(),
            })
            .await
            .unwrap();
        let decisions = store.list_decisions(10).await.unwrap();
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].output, "the contents");
        assert_eq!(store.clear_decisions().await.unwrap(), 1);
        assert!(store.list_decisions(10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_belief_is_stored_and_touched() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("beliefs.db")).unwrap();
        store
            .store_belief(&StoredBelief {
                key: "project:acme".into(),
                value: "the staging host".into(),
                confidence: "verified".into(),
                origin: "user:test".into(),
                recorded_at: Utc::now().to_rfc3339(),
                last_verified: Utc::now().to_rfc3339(),
                hits: 0,
                last_used: None,
                notes: None,
            })
            .await
            .unwrap();
        assert!(store.touch_belief("project:acme").await.unwrap());
        let beliefs = store.list_stored_beliefs(Some("verified"), 10).await.unwrap();
        assert_eq!(beliefs.len(), 1);
        assert_eq!(beliefs[0].hits, 1);
    }
}

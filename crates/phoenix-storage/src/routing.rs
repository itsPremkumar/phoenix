//! Routing decision telemetry.
//!
//! The capability-aware router decides which specialist profile should handle a task. This
//! module records what it decided, which candidates it weighed and whether a deterministic score
//! or model arbitration made the choice. Operators use the record to review route quality.
//!
//! Only a digest of the task is stored. The task text stays in the run transcript, so the
//! routing review never becomes a second copy of potentially sensitive content.

use phoenix_core::ids::RunId;
use phoenix_core::{PhoenixError, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::store::Store;

/// How a routing decision was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingMethod {
    /// The deterministic token score separated the candidates clearly.
    Deterministic,
    /// A model arbitrated between candidates the deterministic score could not separate.
    Model,
    /// No candidate could be selected reliably; the caller was told to pick explicitly.
    Ambiguous,
    /// No candidate matched the request.
    Rejected,
}

impl RoutingMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deterministic => "deterministic",
            Self::Model => "model",
            Self::Ambiguous => "ambiguous",
            Self::Rejected => "rejected",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "deterministic" => Self::Deterministic,
            "model" => Self::Model,
            "ambiguous" => Self::Ambiguous,
            "rejected" => Self::Rejected,
            _ => return None,
        })
    }
}

/// One candidate considered by the router.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingCandidate {
    pub bot_id: String,
    pub bot_name: String,
    pub role: String,
    /// Deterministic overlap score. Negative for candidates that were only eligible because a
    /// capability filter was supplied.
    pub score: i64,
}

/// One recorded routing decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingDecisionRow {
    pub id: String,
    pub run_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub task_digest: String,
    pub required_capabilities: Vec<String>,
    pub candidates: Vec<RoutingCandidate>,
    pub selected_bot_id: Option<String>,
    pub selected_bot_name: Option<String>,
    pub method: RoutingMethod,
    pub reason: Option<String>,
    pub created_at: String,
}

/// A routing decision to persist.
#[derive(Debug, Clone)]
pub struct RoutingDecision {
    pub run_id: Option<RunId>,
    pub parent_run_id: Option<RunId>,
    pub task_digest: String,
    pub required_capabilities: Vec<String>,
    pub candidates: Vec<RoutingCandidate>,
    pub selected_bot_id: Option<String>,
    pub selected_bot_name: Option<String>,
    pub method: RoutingMethod,
    pub reason: Option<String>,
}

fn row_from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<RoutingDecisionRow> {
    let method: String = row.get(8)?;
    let capabilities_json: String = row.get(4)?;
    let candidates_json: String = row.get(5)?;
    Ok(RoutingDecisionRow {
        id: row.get(0)?,
        run_id: row.get(1)?,
        parent_run_id: row.get(2)?,
        task_digest: row.get(3)?,
        required_capabilities: serde_json::from_str(&capabilities_json).unwrap_or_default(),
        candidates: serde_json::from_str(&candidates_json).unwrap_or_default(),
        selected_bot_id: row.get(6)?,
        selected_bot_name: row.get(7)?,
        method: RoutingMethod::parse(&method).unwrap_or(RoutingMethod::Rejected),
        reason: row.get(9)?,
        created_at: row.get(10)?,
    })
}

impl Store {
    /// Record one routing decision.
    pub async fn record_routing_decision(&self, decision: RoutingDecision) -> Result<String> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let id = format!("rd_{}", phoenix_core::ids::EventId::new());
                connection
                    .execute(
                        "INSERT INTO routing_decisions (id, run_id, parent_run_id, task_digest, required_capabilities, candidates_json, selected_bot_id, selected_bot_name, method, reason, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, datetime('now'))",
                        params![
                            id,
                            decision.run_id.map(|id| id.to_string()),
                            decision.parent_run_id.map(|id| id.to_string()),
                            decision.task_digest,
                            serde_json::to_string(&decision.required_capabilities)
                                .unwrap_or_else(|_| "[]".into()),
                            serde_json::to_string(&decision.candidates)
                                .unwrap_or_else(|_| "[]".into()),
                            decision.selected_bot_id,
                            decision.selected_bot_name,
                            decision.method.as_str(),
                            decision.reason,
                        ],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(id)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// List the most recent routing decisions, newest first.
    pub async fn list_routing_decisions(&self, limit: usize) -> Result<Vec<RoutingDecisionRow>> {
        let pool = self.pool.clone();
        let limit = limit.clamp(1, 500) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, run_id, parent_run_id, task_digest, required_capabilities, candidates_json, selected_bot_id, selected_bot_name, method, reason, created_at FROM routing_decisions ORDER BY created_at DESC, id DESC LIMIT ?1",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement
                    .query_map(params![limit], row_from_sql)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use phoenix_core::RunState;
    use phoenix_core::ids::ThreadId;

    #[test]
    fn routing_method_round_trips() {
        for method in [
            RoutingMethod::Deterministic,
            RoutingMethod::Model,
            RoutingMethod::Ambiguous,
            RoutingMethod::Rejected,
        ] {
            assert_eq!(RoutingMethod::parse(method.as_str()), Some(method));
        }
        assert_eq!(RoutingMethod::parse("guessed"), None);
    }

    #[tokio::test]
    async fn routing_decisions_are_recorded_for_operator_review() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(&directory.path().join("routing.db")).unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run_id = RunId::new();
        store.create_run(run_id, thread, "run").await.unwrap();
        store
            .transition_run_state(run_id, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run_id, RunState::Running)
            .await
            .unwrap();

        store
            .record_routing_decision(RoutingDecision {
                run_id: Some(run_id),
                parent_run_id: None,
                task_digest: "digest-1".into(),
                required_capabilities: vec!["domain".into()],
                candidates: vec![RoutingCandidate {
                    bot_id: "bot-1".into(),
                    bot_name: "helper".into(),
                    role: "general".into(),
                    score: 12,
                }],
                selected_bot_id: Some("bot-1".into()),
                selected_bot_name: Some("helper".into()),
                method: RoutingMethod::Model,
                reason: Some("closest role".into()),
            })
            .await
            .unwrap();

        let decisions = store.list_routing_decisions(10).await.unwrap();
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].method, RoutingMethod::Model);
        assert_eq!(
            decisions[0].required_capabilities,
            vec!["domain".to_string()]
        );
        assert_eq!(decisions[0].candidates.len(), 1);
        assert_eq!(decisions[0].candidates[0].score, 12);
        assert_eq!(decisions[0].selected_bot_name.as_deref(), Some("helper"));
        assert_eq!(
            decisions[0].run_id.as_deref(),
            Some(run_id.to_string().as_str())
        );
    }
}

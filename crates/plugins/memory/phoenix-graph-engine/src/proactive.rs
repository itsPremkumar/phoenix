//! Proactive Changefeed Engine & Autonomous Graph Watcher.
//!
//! Subscribes to SurrealDB changefeeds and graph mutations, evaluates proactive
//! rules, checks 2-hop neighborhood impacts, and issues autonomous suggestions
//! or human attention tickets within bounded mandates.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProactiveTriggerType {
    ClaimContradicted,
    SourceContentDrift,
    WorkflowDependencyUnblocked,
    DeadlineApproaching,
    AnomalyDetected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangefeedEvent {
    pub sequence_id: u64,
    pub table_name: String,
    pub action: String, // "CREATE", "UPDATE", "DELETE"
    pub record_id: String,
    pub data: Value,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProactiveSuggestion {
    pub id: String,
    pub trigger_type: ProactiveTriggerType,
    pub target_entity_id: String,
    pub explanation: String,
    pub suggested_action: String,
    pub requires_human_approval: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Default)]
pub struct ProactiveChangefeedWatcher {
    last_processed_seq: u64,
    suggestions: Vec<ProactiveSuggestion>,
}

impl ProactiveChangefeedWatcher {
    pub fn new(initial_seq: u64) -> Self {
        Self {
            last_processed_seq: initial_seq,
            suggestions: Vec::new(),
        }
    }

    pub fn last_sequence(&self) -> u64 {
        self.last_processed_seq
    }

    /// Evaluates a batch of changefeed events from SurrealDB.
    pub fn process_events(&mut self, events: Vec<ChangefeedEvent>) -> Vec<ProactiveSuggestion> {
        let mut emitted = Vec::new();

        for event in events {
            if event.sequence_id <= self.last_processed_seq {
                continue;
            }

            self.last_processed_seq = event.sequence_id;

            // 1. Contradiction Detection Trigger
            if event.table_name == "graph_claim" && event.action == "UPDATE" {
                if let Some(status) = event.data.get("status").and_then(|s| s.as_str()) {
                    if status == "contradicted" {
                        let suggestion = ProactiveSuggestion {
                            id: format!("proact_{}", uuid::Uuid::new_v4().simple()),
                            trigger_type: ProactiveTriggerType::ClaimContradicted,
                            target_entity_id: event.record_id.clone(),
                            explanation: "New ingested evidence directly contradicts an existing verified fact in the knowledge graph.".into(),
                            suggested_action: "Review contradiction in Graph Explorer and resolve conflicting claims.".into(),
                            requires_human_approval: true,
                            created_at: Utc::now(),
                        };
                        emitted.push(suggestion.clone());
                        self.suggestions.push(suggestion);
                    }
                }
            }

            // 2. Unblocked Workflow Dependency Trigger
            if event.table_name == "task" && event.action == "UPDATE" {
                if let Some(status) = event.data.get("status").and_then(|s| s.as_str()) {
                    if status == "completed" {
                        let suggestion = ProactiveSuggestion {
                            id: format!("proact_{}", uuid::Uuid::new_v4().simple()),
                            trigger_type: ProactiveTriggerType::WorkflowDependencyUnblocked,
                            target_entity_id: event.record_id.clone(),
                            explanation: format!(
                                "Prerequisite task '{}' completed successfully.",
                                event.record_id
                            ),
                            suggested_action:
                                "Dispatch downstream dependent tasks to active worker slots.".into(),
                            requires_human_approval: false,
                            created_at: Utc::now(),
                        };
                        emitted.push(suggestion.clone());
                        self.suggestions.push(suggestion);
                    }
                }
            }
        }

        emitted
    }

    pub fn pending_suggestions(&self) -> &[ProactiveSuggestion] {
        &self.suggestions
    }
}

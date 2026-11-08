//! Shared multi-agent memory: what the agents agree on, and where they differ.
//!
//! The `shared` scope lets several agents write to the same memory. That is only
//! half of multi-agent memory: the other half is finding out whether they *agree*.
//!
//! Two agents that both believe the database is SQLite agree. Two agents that believe
//! it is SQLite and Postgres do not, and the difference matters more than either
//! belief does. This module groups the records of a shared scope by subject, works out
//! which statements several agents made and which they did not, and reports the
//! divergences.
//!
//! A divergence is also a *conflict*, so it is written into the same conflict table
//! the single-agent detector uses. The operator then resolves it the same way: one
//! record survives and the other is refuted. The machinery is not duplicated for the
//! multi-agent case, because the question — "can these both be true?" — is the same
//! question.

use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::consolidation::{similarity, subject_of};
use crate::service::{MemoryItem, MemoryService};
use crate::types::MemoryType;

/// One subject the agents have written about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubjectConsensus {
    pub subject: String,
    /// The agents that wrote about the subject. A single agent is not a consensus.
    pub agents: Vec<String>,
    /// The statements every agent agrees on.
    pub agreed: Vec<String>,
    /// The statements the agents do not agree on.
    pub divergent: Vec<DivergentStatement>,
}

impl SubjectConsensus {
    /// Whether the agents disagree about this subject.
    pub fn has_divergence(&self) -> bool {
        !self.divergent.is_empty()
    }
}

/// One statement the agents do not agree on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DivergentStatement {
    pub record_id: String,
    /// The agent that wrote it.
    pub agent_id: String,
    pub content: String,
    /// The records it does not agree with.
    pub disagrees_with: Vec<String>,
}

/// Finds the consensus and the divergences in a shared scope.
#[derive(Clone)]
pub struct ConsensusService {
    service: MemoryService,
    /// Two statements agree when their significant words overlap by at least this much.
    pub agreement_threshold: f64,
}

impl ConsensusService {
    pub fn new(service: MemoryService) -> Self {
        ConsensusService {
            service,
            // The same threshold the single-agent conflict detector uses: below it,
            // two statements about the same subject disagree. "The engine is sqlite"
            // and "the engine is postgres" share two words of four, so they disagree.
            agreement_threshold: 0.6,
        }
    }

    /// The statement about one subject that every agent made.
    ///
    /// A statement counts as agreed when every agent that wrote about the subject made
    /// a statement that overlaps it. A subject only one agent wrote about has no
    /// agreement to speak of, and is not reported.
    pub async fn report(&self, scope: &str) -> Result<Vec<SubjectConsensus>> {
        let records = self.subject_records(scope).await?;
        let mut reports: Vec<SubjectConsensus> = Vec::new();
        for (subject, members) in records {
            let mut agents: Vec<String> = Vec::new();
            for member in &members {
                let agent = member.agent_id.clone().unwrap_or_else(|| "unknown".into());
                if !agents.contains(&agent) {
                    agents.push(agent);
                }
            }
            if agents.len() < 2 {
                // One agent's account is not a consensus.
                continue;
            }
            let mut agreed: Vec<String> = Vec::new();
            let mut divergent: Vec<DivergentStatement> = Vec::new();
            // The agreed groups already reported, so a group of agents that all say
            // the same thing is listed once rather than once per agent.
            let mut reported_groups: std::collections::HashSet<Vec<usize>> =
                std::collections::HashSet::new();
            for (index, member) in members.iter().enumerate() {
                let agent = member.agent_id.clone().unwrap_or_else(|| "unknown".into());
                // The statements this one agrees with, and the ones it does not.
                let mut agrees_with: Vec<usize> = Vec::new();
                let mut disagrees_with: Vec<String> = Vec::new();
                for (other_index, other) in members.iter().enumerate() {
                    if other_index == index {
                        continue;
                    }
                    if other.agent_id == member.agent_id {
                        continue;
                    }
                    if similarity(&member.content, &other.content) >= self.agreement_threshold {
                        agrees_with.push(other_index);
                    } else {
                        disagrees_with.push(other.id.clone());
                    }
                }
                if agrees_with.is_empty() && !disagrees_with.is_empty() {
                    // It agrees with nobody and contradicts somebody.
                    divergent.push(DivergentStatement {
                        record_id: member.id.clone(),
                        agent_id: agent,
                        content: member.content.clone(),
                        disagrees_with,
                    });
                } else if !agrees_with.is_empty() && disagrees_with.is_empty() {
                    // It agrees with every other statement about the subject, so the
                    // group is agreed. It is reported once.
                    let mut group = agrees_with;
                    group.push(index);
                    group.sort_unstable();
                    if reported_groups.insert(group) {
                        agreed.push(member.content.clone());
                    }
                }
            }
            reports.push(SubjectConsensus {
                subject,
                agents,
                agreed,
                divergent,
            });
        }
        Ok(reports)
    }

    /// Record the divergences as conflicts, so the operator resolves them the same way
    /// they resolve a single agent's contradiction.
    ///
    /// The number of conflicts recorded is returned.
    pub async fn record_divergences(&self, scope: &str) -> Result<usize> {
        let reports = self.report(scope).await?;
        // The same pair of records is one conflict, however many agents disagree about
        // it, so the pairs are collected and de-duplicated before they are recorded.
        let mut pairs: std::collections::BTreeMap<(String, String), String> = Default::default();
        for report in &reports {
            for statement in &report.divergent {
                for other in &statement.disagrees_with {
                    let pair = if statement.record_id <= *other {
                        (statement.record_id.clone(), other.clone())
                    } else {
                        (other.clone(), statement.record_id.clone())
                    };
                    pairs.insert(pair, report.subject.clone());
                }
            }
        }
        let mut recorded = 0usize;
        for ((record_a, record_b), subject) in pairs {
            let id = phoenix_core::MemoryId::new().to_string();
            self.service
                .store()
                .insert_memory_conflict(&phoenix_storage_surrealdb::MemoryConflictRow {
                    id: id.clone(),
                    scope: scope.to_string(),
                    subject,
                    predicate: None,
                    record_a,
                    record_b,
                    detail: serde_json::json!({
                        "kind": "multi_agent_divergence",
                    })
                    .to_string(),
                    status: "open".to_string(),
                    resolution: None,
                    created_at: chrono::Utc::now().to_rfc3339(),
                    resolved_at: None,
                })
                .await?;
            recorded += 1;
        }
        Ok(recorded)
    }

    /// The live records of a scope, grouped by subject.
    async fn subject_records(&self, scope: &str) -> Result<Vec<(String, Vec<MemoryItem>)>> {
        let mut grouped: std::collections::BTreeMap<String, Vec<MemoryItem>> =
            std::collections::BTreeMap::new();
        for memory_type in [
            MemoryType::Semantic,
            MemoryType::LongTerm,
            MemoryType::Preference,
            MemoryType::Temporal,
        ] {
            let filter = phoenix_storage_surrealdb::MemoryRecordFilter {
                kind: Some(memory_type.as_str().to_string()),
                scope: Some(scope.to_string()),
                state: Some(crate::policy::MemoryState::Active.as_str().to_string()),
                ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
            };
            for row in self
                .service
                .store()
                .list_memory_records(&filter, 500)
                .await?
            {
                let item = crate::service::try_row_to_item(row)?;
                grouped.entry(subject_of(&item)).or_default().push(item);
            }
        }
        Ok(grouped.into_iter().collect())
    }
}

impl crate::MemoryServiceBinding for ConsensusService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        let mut bound = self.clone();
        bound.service = service;
        bound
    }
}

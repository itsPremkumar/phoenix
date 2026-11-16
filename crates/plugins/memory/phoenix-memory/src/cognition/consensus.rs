use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::consolidation::{similarity, subject_of};
use crate::service::{MemoryItem, MemoryService};
use crate::types::MemoryType;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubjectConsensus {
    pub subject: String,
    pub agents: Vec<String>,
    pub agreed: Vec<String>,
    pub divergent: Vec<DivergentStatement>,
}

impl SubjectConsensus {
    pub fn has_divergence(&self) -> bool {
        !self.divergent.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DivergentStatement {
    pub record_id: String,
    pub agent_id: String,
    pub content: String,
    pub disagrees_with: Vec<String>,
}

#[derive(Clone)]
pub struct ConsensusService {
    service: MemoryService,
    pub agreement_threshold: f64,
}

impl ConsensusService {
    pub fn new(service: MemoryService) -> Self {
        ConsensusService {
            service,
            agreement_threshold: 0.6,
        }
    }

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
                continue;
            }
            let mut agreed: Vec<String> = Vec::new();
            let mut divergent: Vec<DivergentStatement> = Vec::new();
            let mut reported_groups: std::collections::HashSet<Vec<usize>> =
                std::collections::HashSet::new();
            for (index, member) in members.iter().enumerate() {
                let agent = member.agent_id.clone().unwrap_or_else(|| "unknown".into());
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
                    divergent.push(DivergentStatement {
                        record_id: member.id.clone(),
                        agent_id: agent,
                        content: member.content.clone(),
                        disagrees_with,
                    });
                } else if !agrees_with.is_empty() && disagrees_with.is_empty() {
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

    pub async fn record_divergences(&self, scope: &str) -> Result<usize> {
        let reports = self.report(scope).await?;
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

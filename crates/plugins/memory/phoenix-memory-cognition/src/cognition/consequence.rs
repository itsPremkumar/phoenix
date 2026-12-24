use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::confidence::{self, ScoredConfidence};
use crate::epistemic::EpistemicService;
use crate::service::MemoryService;
use crate::types::MemoryType;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Consequences {
    pub goals: Vec<Consequence>,
    pub procedures: Vec<Consequence>,
    pub facts: Vec<Consequence>,
    pub failed_experiences: Vec<Consequence>,
    pub contested_beliefs: Vec<Consequence>,
    pub considered: usize,
    pub empty: bool,
}

impl Consequences {
    pub fn is_empty(&self) -> bool {
        self.goals.is_empty()
            && self.procedures.is_empty()
            && self.facts.is_empty()
            && self.failed_experiences.is_empty()
            && self.contested_beliefs.is_empty()
    }

    pub fn summary(&self) -> String {
        if self.is_empty() {
            return "The memory holds nothing relevant to this action.".to_string();
        }
        let mut parts = Vec::new();
        if !self.goals.is_empty() {
            parts.push(format!("{} goal(s)", self.goals.len()));
        }
        if !self.procedures.is_empty() {
            parts.push(format!("{} procedure(s)", self.procedures.len()));
        }
        if !self.facts.is_empty() {
            parts.push(format!("{} fact(s)", self.facts.len()));
        }
        if !self.failed_experiences.is_empty() {
            parts.push(format!(
                "{} earlier failure(s)",
                self.failed_experiences.len()
            ));
        }
        if !self.contested_beliefs.is_empty() {
            parts.push(format!("{} belief(s)", self.contested_beliefs.len()));
        }
        format!(
            "This action touches {} (out of {} records considered).",
            parts.join(", "),
            self.considered
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Consequence {
    pub id: String,
    pub content: String,
    pub relevance: String,
    /// `None` when no measurement backs the consequence; the old fabricated
    /// `0.5` for a failed experience is never invented (DL-05).
    #[serde(default)]
    pub confidence: Option<f64>,
    /// Why `confidence` has this value.
    #[serde(default = "confidence::basis::unmeasured")]
    pub confidence_basis: String,
}

const RELEVANCE_THRESHOLD: f64 = 0.25;

fn relevance(first: &str, second: &str) -> f64 {
    let a: std::collections::HashSet<String> = crate::consolidation::significant_words(first)
        .into_iter()
        .collect();
    let b: std::collections::HashSet<String> = crate::consolidation::significant_words(second)
        .into_iter()
        .collect();
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(&b).count() as f64;
    shared / (a.len().min(b.len()) as f64)
}

#[derive(Clone)]
pub struct ConsequenceSimulator {
    service: MemoryService,
}

impl ConsequenceSimulator {
    pub fn new(service: MemoryService) -> Self {
        ConsequenceSimulator { service }
    }

    pub async fn simulate(&self, scope: &str, action: &str) -> Result<Consequences> {
        let action = action.trim();
        if action.is_empty() {
            return Ok(Consequences::default());
        }
        let mut consequences = Consequences::default();
        // DL-05: a heuristic similarity match is not measured evidence. Keep
        // an explicit unknown envelope for consequences with no real score.
        let unmeasured = ScoredConfidence::unmeasured();

        for memory_type in [MemoryType::Goal, MemoryType::Task, MemoryType::Prospective] {
            for item in self.records_of(memory_type, scope).await? {
                consequences.considered += 1;
                let overlap = relevance(&item.content, action);
                if overlap >= RELEVANCE_THRESHOLD {
                    consequences.goals.push(Consequence {
                        id: item.id,
                        content: item.content,
                        relevance: "this action touches a goal the agent is carrying".into(),
                        confidence: Some(item.confidence),
                        confidence_basis: confidence::basis::STORED_RECORD.to_string(),
                    });
                }
            }
        }

        for item in self.records_of(MemoryType::Procedural, scope).await? {
            consequences.considered += 1;
            let overlap = relevance(&item.content, action);
            if overlap >= RELEVANCE_THRESHOLD {
                consequences.procedures.push(Consequence {
                    id: item.id,
                    content: item.content,
                    relevance: "there is a learned procedure for this".into(),
                    confidence: Some(item.confidence),
                    confidence_basis: confidence::basis::STORED_RECORD.to_string(),
                });
            }
        }

        for item in self.records_of(MemoryType::Semantic, scope).await? {
            consequences.considered += 1;
            let overlap = relevance(&item.content, action);
            if overlap >= RELEVANCE_THRESHOLD && overlap < 0.8 {
                consequences.facts.push(Consequence {
                    id: item.id,
                    content: item.content,
                    relevance: "this action may contradict a recorded fact".into(),
                    confidence: Some(item.confidence),
                    confidence_basis: confidence::basis::STORED_RECORD.to_string(),
                });
            }
        }

        let epistemic = EpistemicService::new(self.service.clone());
        for experience in epistemic.experiences(scope).await? {
            consequences.considered += 1;
            let overlap = relevance(&experience.situation, action);
            if overlap >= RELEVANCE_THRESHOLD && experience.failure_count > experience.success_count
            {
                consequences.failed_experiences.push(Consequence {
                    id: experience.id,
                    content: format!(
                        "{} -> {} ({}, {} failure(s))",
                        experience.situation,
                        experience.action,
                        experience.outcome,
                        experience.failure_count
                    ),
                    relevance: "a similar action failed before".into(),
                    // A count of past failures is not a measured confidence.
                    confidence: unmeasured.value,
                    confidence_basis: unmeasured.basis.to_string(),
                });
            }
        }

        for belief in epistemic.beliefs(scope).await? {
            consequences.considered += 1;
            let overlap = relevance(&belief.proposition, action);
            if overlap >= RELEVANCE_THRESHOLD && belief.confidence >= 0.5 {
                consequences.contested_beliefs.push(Consequence {
                    id: belief.id,
                    content: belief.proposition,
                    relevance: format!(
                        "the agent believes this with confidence {:.2}",
                        belief.confidence
                    ),
                    confidence: Some(belief.confidence),
                    confidence_basis: belief.confidence_basis.clone(),
                });
            }
        }

        consequences.empty = consequences.is_empty();
        Ok(consequences)
    }

    async fn records_of(
        &self,
        memory_type: MemoryType,
        scope: &str,
    ) -> Result<Vec<crate::service::MemoryItem>> {
        let filter = phoenix_storage_surrealdb::MemoryRecordFilter {
            kind: Some(memory_type.as_str().to_string()),
            scope: Some(scope.to_string()),
            state: Some(crate::policy::MemoryState::Active.as_str().to_string()),
            ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
        };
        self.service
            .store()
            .list_memory_records(&filter, 200)
            .await?
            .into_iter()
            .map(crate::service::try_row_to_item)
            .collect()
    }
}

impl crate::MemoryServiceBinding for ConsequenceSimulator {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self::new(service)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// DL-05 regression: a failed-experience consequence no longer reports
    /// the invented `0.5` as a measured score.
    #[test]
    fn a_failed_experience_consequence_has_no_fabricated_confidence() {
        let unmeasured = ScoredConfidence::unmeasured();
        assert_eq!(unmeasured.value, None);
        assert_eq!(unmeasured.basis, confidence::basis::UNMEASURED);

        let consequence = Consequence {
            id: "exp-1".into(),
            content: "a similar action failed before".into(),
            relevance: "a similar action failed before".into(),
            confidence: unmeasured.value,
            confidence_basis: unmeasured.basis.to_string(),
        };
        let wire = serde_json::to_value(&consequence).unwrap();
        assert_eq!(wire["confidence"], serde_json::Value::Null);
        assert_eq!(
            wire["confidence_basis"],
            json!(confidence::basis::UNMEASURED)
        );
        assert_ne!(wire["confidence"], json!(0.5));
    }

    /// Old wire payloads with a numeric confidence still deserialize, and
    /// their absent basis never claims measurement.
    #[test]
    fn a_legacy_consequence_without_a_basis_defaults_to_unmeasured() {
        let legacy = json!({
            "id": "exp-legacy",
            "content": "a similar action failed before",
            "relevance": "a similar action failed before",
            "confidence": 0.5
        });
        let decoded: Consequence = serde_json::from_value(legacy).unwrap();
        assert_eq!(decoded.confidence, Some(0.5));
        assert_eq!(decoded.confidence_basis, confidence::basis::UNMEASURED);
    }
}

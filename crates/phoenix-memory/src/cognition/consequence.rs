//! Consequence simulation: what would this action break?
//!
//! The agent is about to do something. Before it does, it can ask the memory what
//! that would touch: the goals it is carrying, the procedures it has learned, the
//! facts that would be contradicted, and the experiences that failed with a similar
//! action before.
//!
//! This is not a proof. It is a *review*: the simulator reports what the memory knows
//! that is relevant, with its evidence, and says plainly when it knows nothing. The
//! agent decides. A simulator that refused to act would be a different and much worse
//! tool; one that invented consequences would be worse still.

use phoenix_core::Result;
use serde::{Deserialize, Serialize};

use crate::epistemic::EpistemicService;
use crate::service::MemoryService;
use crate::types::MemoryType;

/// What the simulation found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Consequences {
    /// The goals the action touches.
    pub goals: Vec<Consequence>,
    /// The procedures the action contradicts or follows.
    pub procedures: Vec<Consequence>,
    /// The facts the action contradicts.
    pub facts: Vec<Consequence>,
    /// The experiences that failed with a similar action.
    pub failed_experiences: Vec<Consequence>,
    /// The beliefs the action would contest.
    pub contested_beliefs: Vec<Consequence>,
    /// How many records the simulation looked at.
    pub considered: usize,
    /// Whether the memory had nothing to say.
    pub empty: bool,
}

impl Consequences {
    /// Whether anything was found.
    pub fn is_empty(&self) -> bool {
        self.goals.is_empty()
            && self.procedures.is_empty()
            && self.facts.is_empty()
            && self.failed_experiences.is_empty()
            && self.contested_beliefs.is_empty()
    }

    /// A one-line summary for the model.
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

/// One thing the simulation found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Consequence {
    /// The identifier of the record it came from.
    pub id: String,
    /// What it says.
    pub content: String,
    /// Why it is relevant, in words.
    pub relevance: String,
    /// How confident the memory is about it.
    pub confidence: f64,
}

/// The similarity above which a record is considered relevant to an action.
const RELEVANCE_THRESHOLD: f64 = 0.25;

/// How much of the shorter statement appears in the longer one.
///
/// This is the *overlap coefficient*, not the Jaccard index. "Ship the release by
/// friday" and "run the migration before the release deploy" share one word, which is
/// a third of the shorter statement — enough to be about the same thing — but a
/// sixth of the two together, which would read as unrelated. Relevance asks "are
/// these about the same thing", and the overlap coefficient answers that question
/// the way a reader would.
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

/// Simulates the consequences of a proposed action.
#[derive(Clone)]
pub struct ConsequenceSimulator {
    service: MemoryService,
}

impl ConsequenceSimulator {
    pub fn new(service: MemoryService) -> Self {
        ConsequenceSimulator { service }
    }

    /// What would this action touch?
    pub async fn simulate(&self, scope: &str, action: &str) -> Result<Consequences> {
        let action = action.trim();
        if action.is_empty() {
            return Ok(Consequences::default());
        }
        let mut consequences = Consequences::default();

        // The goals it touches.
        for memory_type in [MemoryType::Goal, MemoryType::Task, MemoryType::Prospective] {
            for item in self.records_of(memory_type, scope).await? {
                consequences.considered += 1;
                let overlap = relevance(&item.content, action);
                if overlap >= RELEVANCE_THRESHOLD {
                    consequences.goals.push(Consequence {
                        id: item.id,
                        content: item.content,
                        relevance: "this action touches a goal the agent is carrying".into(),
                        confidence: item.confidence,
                    });
                }
            }
        }

        // The procedures it follows or contradicts.
        for item in self.records_of(MemoryType::Procedural, scope).await? {
            consequences.considered += 1;
            let overlap = relevance(&item.content, action);
            if overlap >= RELEVANCE_THRESHOLD {
                consequences.procedures.push(Consequence {
                    id: item.id,
                    content: item.content,
                    relevance: "there is a learned procedure for this".into(),
                    confidence: item.confidence,
                });
            }
        }

        // The facts it contradicts: relevant, but not saying the same thing.
        for item in self.records_of(MemoryType::Semantic, scope).await? {
            consequences.considered += 1;
            let overlap = relevance(&item.content, action);
            if overlap >= RELEVANCE_THRESHOLD && overlap < 0.8 {
                consequences.facts.push(Consequence {
                    id: item.id,
                    content: item.content,
                    relevance: "this action may contradict a recorded fact".into(),
                    confidence: item.confidence,
                });
            }
        }

        // The experiences that failed with a similar action before.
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
                    confidence: 0.5,
                });
            }
        }

        // The beliefs it would contest.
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
                    confidence: belief.confidence,
                });
            }
        }

        consequences.empty = consequences.is_empty();
        Ok(consequences)
    }

    /// The live records of one type in a scope.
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
        Ok(self
            .service
            .store()
            .list_memory_records(&filter, 200)
            .await?
            .into_iter()
            .map(crate::service::row_to_item)
            .collect())
    }
}

impl crate::MemoryServiceBinding for ConsequenceSimulator {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self::new(service)
    }
}

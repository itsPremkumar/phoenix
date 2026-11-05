//! Context Assembler with Multi-Signal Ranking.
//!
//! Synthesizes project decisions, commitments, bi-temporal facts,
//! and thread history into an optimal token-budgeted `ContextPackage`.

use crate::continuity::context_graph::{ContextDecision, ContextFact, ContextSensitivity};
use crate::continuity::policy::{CrossPlatformPolicy, DestinationPrivacyLevel, PolicyVerdict};
use chrono::Utc;
use serde::{Deserialize, Serialize};

/// Assembled context bundle prepared for an LLM agent prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextPackage {
    pub package_id: String,
    pub task_id: String,
    pub total_estimated_tokens: usize,
    pub facts: Vec<ContextFact>,
    pub decisions: Vec<ContextDecision>,
    pub formatted_markdown: String,
    pub citations: Vec<ContextCitation>,
    pub excluded_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextCitation {
    pub source_ref: String,
    pub title: String,
    pub confidence: f64,
}

/// Context Assembler configuration.
#[derive(Debug, Clone)]
pub struct AssemblerConfig {
    pub max_tokens: usize,
    pub destination_privacy: DestinationPrivacyLevel,
    pub weight_task_link: f64,
    pub weight_recency: f64,
    pub weight_trust: f64,
}

impl Default for AssemblerConfig {
    fn default() -> Self {
        Self {
            max_tokens: 4000,
            destination_privacy: DestinationPrivacyLevel::Internal,
            weight_task_link: 0.4,
            weight_recency: 0.3,
            weight_trust: 0.3,
        }
    }
}

pub struct ContextAssembler {
    config: AssemblerConfig,
}

impl ContextAssembler {
    pub fn new(config: AssemblerConfig) -> Self {
        Self { config }
    }

    /// Ranks candidates, filters through DLP policy, and generates the final ContextPackage.
    pub fn assemble(
        &self,
        task_id: &str,
        mut candidate_facts: Vec<ContextFact>,
        decisions: Vec<ContextDecision>,
    ) -> ContextPackage {
        let now = Utc::now();

        // 1. Filter out expired or policy-blocked facts
        let mut approved_facts = Vec::new();
        let mut excluded_count = 0;

        for fact in candidate_facts.drain(..) {
            // Check temporal validity
            if let Some(until) = fact.valid_until {
                if until < now {
                    excluded_count += 1;
                    continue; // Superseded / expired fact
                }
            }

            // Check DLP policy against destination visibility
            match CrossPlatformPolicy::evaluate_fact(&fact, self.config.destination_privacy) {
                PolicyVerdict::Allowed => approved_facts.push(fact),
                _ => excluded_count += 1,
            }
        }

        // 2. Score and sort facts using multi-signal formula
        approved_facts.sort_by(|a, b| {
            let score_a = self.calculate_score(a);
            let score_b = self.calculate_score(b);
            score_b
                .partial_cmp(&score_a)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // 3. Assemble Markdown representation and citations within token budget
        let mut formatted = String::from("### Assembled Project Context\n\n");
        let mut total_tokens = 0;
        let mut final_facts = Vec::new();
        let mut citations = Vec::new();

        if !decisions.is_empty() {
            formatted.push_str("#### Established Decisions\n");
            for d in &decisions {
                let entry = format!(
                    "- **{}** (Status: {}): {}\n",
                    d.title, d.status, d.rationale
                );
                formatted.push_str(&entry);
                total_tokens += entry.len() / 4;
            }
            formatted.push('\n');
        }

        if !approved_facts.is_empty() {
            formatted.push_str("#### Verified Context Facts\n");
            for f in approved_facts {
                let entry = format!(
                    "- [{}] {} (Source: {}, Confidence: {:.2})\n",
                    f.predicate, f.object_value, f.source_uri, f.confidence
                );
                let est_tokens = entry.len() / 4;
                if total_tokens + est_tokens > self.config.max_tokens {
                    excluded_count += 1;
                    continue;
                }
                formatted.push_str(&entry);
                total_tokens += est_tokens;
                citations.push(ContextCitation {
                    source_ref: f.source_uri.clone(),
                    title: f.predicate.clone(),
                    confidence: f.confidence,
                });
                final_facts.push(f);
            }
        }

        ContextPackage {
            package_id: format!("ctx_{}", uuid::Uuid::now_v7()),
            task_id: task_id.to_string(),
            total_estimated_tokens: total_tokens,
            facts: final_facts,
            decisions,
            formatted_markdown: formatted,
            citations,
            excluded_count,
        }
    }

    fn calculate_score(&self, fact: &ContextFact) -> f64 {
        let age_hours = (Utc::now() - fact.observed_at).num_hours().max(0) as f64;
        let recency_score = 1.0 / (1.0 + (age_hours / 24.0));
        let trust_score = if fact.verified_by_user {
            1.0
        } else {
            fact.confidence
        };

        self.config.weight_recency * recency_score + self.config.weight_trust * trust_score
    }
}

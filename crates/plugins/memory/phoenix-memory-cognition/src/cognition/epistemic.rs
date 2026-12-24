use phoenix_core::{MemoryId, PhoenixError, Result};
use serde::{Deserialize, Serialize};

use crate::confidence::{self, ScoredConfidence};
use crate::consolidation::similarity;
use crate::service::MemoryService;
use crate::types::MemoryType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefStatus {
    Held,
    Contested,
    Retracted,
}

impl BeliefStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            BeliefStatus::Held => "held",
            BeliefStatus::Contested => "contested",
            BeliefStatus::Retracted => "retracted",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "held" => Some(BeliefStatus::Held),
            "contested" => Some(BeliefStatus::Contested),
            "retracted" => Some(BeliefStatus::Retracted),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Belief {
    pub id: String,
    pub scope: String,
    pub agent_id: Option<String>,
    pub proposition: String,
    pub subject: Option<String>,
    pub confidence: f64,
    /// Why `confidence` has this value. The old implicit `0.6` was presented
    /// as a measured score; now an omitted caller value is explicitly
    /// `unmeasured`, and a supplied one is labelled `caller_supplied` (DL-05).
    #[serde(default = "confidence::basis::unmeasured")]
    pub confidence_basis: String,
    pub status: BeliefStatus,
    pub evidence: Vec<String>,
    pub contra_evidence: Vec<String>,
    pub reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub revised_at: Option<String>,
}

impl Belief {
    pub fn is_held(&self) -> bool {
        self.status == BeliefStatus::Held
    }
}

#[derive(Debug, Clone, Default)]
pub struct BeliefClaim {
    pub scope: Option<String>,
    pub agent_id: Option<String>,
    pub proposition: String,
    pub subject: Option<String>,
    pub confidence: Option<f64>,
    pub evidence: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Experience {
    pub id: String,
    pub scope: String,
    pub situation: String,
    pub action: String,
    pub outcome: String,
    pub evidence: Vec<String>,
    pub success_count: i64,
    pub failure_count: i64,
    pub min_evidence: i64,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_used_at: Option<String>,
}

impl Experience {
    pub fn is_usable(&self) -> bool {
        self.enabled && self.success_count >= self.min_evidence
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExperienceRecord {
    pub scope: Option<String>,
    pub situation: String,
    pub action: String,
    pub outcome: String,
    pub evidence: Option<String>,
    pub success: bool,
    pub min_evidence: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BeliefRevision {
    pub belief_id: String,
    pub previous_confidence: f64,
    pub confidence: f64,
    pub contested: bool,
}

#[derive(Clone)]
pub struct EpistemicService {
    service: MemoryService,
}

impl EpistemicService {
    pub fn new(service: MemoryService) -> Self {
        EpistemicService { service }
    }

    pub async fn claim(&self, request: BeliefClaim) -> Result<Belief> {
        let proposition = request.proposition.trim();
        if proposition.is_empty() || proposition.len() > 8_192 {
            return Err(PhoenixError::Invalid(
                "a belief proposition must be non-empty and at most 8 KiB".into(),
            ));
        }
        let scope = request.scope.clone().unwrap_or_else(|| "workspace".into());
        // DL-05: keep the caller's honesty envelope. An omitted value stays
        // unknown with an explicit basis; the numeric fallback only fills a
        // legacy non-nullable column and is never presented as measurement.
        let honest = ScoredConfidence::from_option(request.confidence);
        let confidence = honest
            .value
            .unwrap_or(crate::confidence::legacy_value::BELIEF);
        let now = chrono::Utc::now().to_rfc3339();

        if let Some(subject) = &request.subject {
            let existing = self
                .service
                .store()
                .list_beliefs(&scope, Some(subject), 50)
                .await?;
            if let Some(belief) = existing
                .into_iter()
                .find(|belief| belief.status != BeliefStatus::Retracted.as_str())
            {
                let revised = self
                    .revise(
                        &belief.id,
                        combine_confidence(belief.confidence, confidence),
                        &request.evidence,
                        Vec::new(),
                        request.reason.clone(),
                    )
                    .await?;
                return Ok(revised);
            }
        }

        let id = MemoryId::new().to_string();
        let row = phoenix_storage_surrealdb::BeliefRow {
            id: id.clone(),
            scope,
            agent_id: request.agent_id.clone(),
            proposition: proposition.to_string(),
            subject: request.subject.clone(),
            confidence,
            status: BeliefStatus::Held.as_str().to_string(),
            evidence: request.evidence.clone(),
            contra_evidence: Vec::new(),
            reason: request.reason.clone(),
            created_at: now.clone(),
            updated_at: now,
            revised_at: None,
        };
        self.service.store().insert_belief(&row).await?;
        let mut stored = self
            .belief(&id)
            .await?
            .ok_or_else(|| PhoenixError::Storage("the belief could not be read back".into()))?;
        // The storage row has no basis column; restore the envelope we just
        // built instead of letting a read-back claim a measured score.
        stored.confidence_basis = honest.basis.to_string();
        Ok(stored)
    }

    pub async fn revise(
        &self,
        id: &str,
        confidence: f64,
        evidence: &[String],
        contra_evidence: Vec<String>,
        reason: Option<String>,
    ) -> Result<Belief> {
        let Some(belief) = self.belief(id).await? else {
            return Err(PhoenixError::NotFound {
                entity: "belief",
                id: id.to_string(),
            });
        };
        let prior_basis = belief.confidence_basis.clone();
        let mut merged = belief.evidence.clone();
        for item in evidence {
            if !merged.contains(item) {
                merged.push(item.clone());
            }
        }
        let mut contra = belief.contra_evidence.clone();
        for item in contra_evidence {
            if !contra.contains(&item) {
                contra.push(item);
            }
        }
        let status = if !contra.is_empty() {
            BeliefStatus::Contested
        } else {
            belief.status
        };
        self.service
            .store()
            .revise_belief(
                id,
                confidence.clamp(0.0, 1.0),
                status.as_str(),
                &merged,
                &contra,
                reason.as_deref(),
            )
            .await?;
        let mut revised = self.belief(id).await?.ok_or_else(|| {
            PhoenixError::Storage("the revised belief could not be read back".into())
        })?;
        revised.confidence_basis = prior_basis;
        Ok(revised)
    }

    pub async fn belief(&self, id: &str) -> Result<Option<Belief>> {
        Ok(self
            .service
            .store()
            .get_belief(id)
            .await?
            .map(|row| belief_from_row(row)))
    }

    pub async fn beliefs(&self, scope: &str) -> Result<Vec<Belief>> {
        Ok(self
            .service
            .store()
            .list_beliefs(scope, None, 500)
            .await?
            .into_iter()
            .map(belief_from_row)
            .collect())
    }

    pub async fn retract(&self, id: &str, reason: Option<String>) -> Result<bool> {
        let Some(belief) = self.belief(id).await? else {
            return Ok(false);
        };
        self.service
            .store()
            .revise_belief(
                id,
                belief.confidence,
                BeliefStatus::Retracted.as_str(),
                &belief.evidence,
                &belief.contra_evidence,
                reason.as_deref(),
            )
            .await
    }

    pub async fn evaluate(
        &self,
        scope: &str,
        observation: &str,
        evidence: Option<&str>,
    ) -> Result<Vec<BeliefRevision>> {
        let beliefs = self.beliefs(scope).await?;
        let mut revisions = Vec::new();
        for belief in beliefs {
            if belief.status == BeliefStatus::Retracted {
                continue;
            }
            if contradicts_belief(&belief, observation) {
                let confidence = (belief.confidence - 0.3).max(0.0);
                let mut contra = belief.contra_evidence.clone();
                if let Some(evidence) = evidence {
                    contra.push(evidence.to_string());
                }
                self.service
                    .store()
                    .revise_belief(
                        &belief.id,
                        confidence,
                        BeliefStatus::Contested.as_str(),
                        &belief.evidence,
                        &contra,
                        Some("contradicted by a new observation"),
                    )
                    .await?;
                revisions.push(BeliefRevision {
                    belief_id: belief.id.clone(),
                    previous_confidence: belief.confidence,
                    confidence,
                    contested: true,
                });
                continue;
            }
            if agrees_with_belief(&belief, observation) {
                let confidence = (belief.confidence + 0.05).min(1.0);
                let mut support = belief.evidence.clone();
                if let Some(evidence) = evidence {
                    support.push(evidence.to_string());
                }
                self.service
                    .store()
                    .revise_belief(
                        &belief.id,
                        confidence,
                        belief.status.as_str(),
                        &support,
                        &belief.contra_evidence,
                        Some("confirmed by a new observation"),
                    )
                    .await?;
                revisions.push(BeliefRevision {
                    belief_id: belief.id.clone(),
                    previous_confidence: belief.confidence,
                    confidence,
                    contested: false,
                });
            }
        }
        Ok(revisions)
    }

    pub async fn record_experience(&self, request: ExperienceRecord) -> Result<Experience> {
        if request.situation.trim().is_empty() || request.action.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "an experience needs a situation and an action".into(),
            ));
        }
        let scope = request.scope.clone().unwrap_or_else(|| "workspace".into());
        let now = chrono::Utc::now().to_rfc3339();
        let min_evidence = request.min_evidence.unwrap_or(2).max(1);
        let id = MemoryId::new().to_string();
        let row = phoenix_storage_surrealdb::ExperienceRow {
            id: id.clone(),
            scope,
            situation: request.situation.trim().to_string(),
            action: request.action.trim().to_string(),
            outcome: request.outcome.trim().to_string(),
            evidence: request.evidence.into_iter().collect(),
            success_count: i64::from(request.success),
            failure_count: i64::from(!request.success),
            min_evidence,
            enabled: true,
            created_at: now.clone(),
            updated_at: now,
            last_used_at: None,
        };
        self.service.store().insert_experience(&row).await?;
        self.experience(&id)
            .await?
            .ok_or_else(|| PhoenixError::Storage("the experience could not be read back".into()))
    }

    pub async fn experience(&self, id: &str) -> Result<Option<Experience>> {
        Ok(self
            .service
            .store()
            .list_experiences("workspace", 500)
            .await?
            .into_iter()
            .find(|row| row.id == id)
            .map(experience_from_row))
    }

    pub async fn experiences(&self, scope: &str) -> Result<Vec<Experience>> {
        Ok(self
            .service
            .store()
            .list_experiences(scope, 500)
            .await?
            .into_iter()
            .map(experience_from_row)
            .collect())
    }

    pub async fn usable_experiences(&self, scope: &str) -> Result<Vec<Experience>> {
        Ok(self
            .experiences(scope)
            .await?
            .into_iter()
            .filter(Experience::is_usable)
            .collect())
    }

    pub async fn experiences_for(&self, scope: &str, situation: &str) -> Result<Vec<Experience>> {
        Ok(self
            .usable_experiences(scope)
            .await?
            .into_iter()
            .filter(|experience| similarity(&experience.situation, situation) >= 0.3)
            .collect())
    }

    pub async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> Result<bool> {
        self.service
            .store()
            .record_experience_outcome(id, success, evidence)
            .await
    }

    pub async fn record_procedure_outcome(
        &self,
        procedure_id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> Result<bool> {
        let Some(procedure) = self.service.get(procedure_id).await? else {
            return Ok(false);
        };
        self.service
            .store()
            .record_procedure_outcome(procedure_id, success)
            .await?;
        let situation = procedure
            .summary
            .clone()
            .unwrap_or_else(|| procedure.content.clone());
        let action = procedure
            .key
            .clone()
            .unwrap_or_else(|| "the recorded procedure".to_string());
        let request = ExperienceRecord {
            scope: Some(procedure.scope.clone()),
            situation,
            action,
            outcome: if success {
                "it worked".to_string()
            } else {
                "it did not work".to_string()
            },
            evidence: evidence.map(str::to_string),
            success,
            min_evidence: Some(2),
        };
        let _ = self.record_experience(request).await;
        Ok(true)
    }

    pub async fn maintain(&self, scope: &str) -> Result<usize> {
        self.service.store().retire_weak_experiences(scope).await
    }

    pub fn ledger_block(beliefs: &[Belief], max_bytes: usize) -> String {
        if beliefs.is_empty() {
            return String::new();
        }
        let prefix = "What you believe (your own estimates, not facts; a contested belief is one the evidence has called into question): ";
        let mut used = 0usize;
        let mut lines = Vec::new();
        for belief in beliefs {
            let line = format!(
                "- [{}] {} (confidence {:.2}, basis {})",
                belief.status.as_str(),
                belief.proposition,
                belief.confidence,
                belief.confidence_basis
            );
            if used + line.len() + 1 > max_bytes {
                break;
            }
            used += line.len() + 1;
            lines.push(line);
        }
        if lines.is_empty() {
            return String::new();
        }
        format!("{prefix}{}", lines.join("\n"))
    }
}

impl crate::MemoryServiceBinding for EpistemicService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self::new(service)
    }
}

fn word_set(text: &str) -> std::collections::HashSet<String> {
    crate::consolidation::significant_words(text)
        .into_iter()
        .collect()
}

fn contradicts_belief(belief: &Belief, observation: &str) -> bool {
    let observation_words = word_set(observation);
    let proposition_words = word_set(&belief.proposition);
    let same_topic = match &belief.subject {
        Some(subject) => {
            let subject_words = word_set(subject);
            subject_words
                .iter()
                .any(|word| observation_words.contains(word))
        }
        None => {
            let shared = proposition_words.intersection(&observation_words).count();
            let union = proposition_words.union(&observation_words).count();
            union > 0 && (shared as f64 / union as f64) >= 0.3
        }
    };
    same_topic && crate::consolidation::statements_conflict(&belief.proposition, observation)
}

fn agrees_with_belief(belief: &Belief, observation: &str) -> bool {
    let observation_words = word_set(observation);
    let proposition_words = word_set(&belief.proposition);
    if proposition_words.is_empty() {
        return false;
    }
    proposition_words
        .iter()
        .all(|word| observation_words.contains(word))
}

fn combine_confidence(previous: f64, incoming: f64) -> f64 {
    let mean = (previous + incoming) / 2.0;
    (mean + 0.1).min(1.0)
}

fn belief_from_row(row: phoenix_storage_surrealdb::BeliefRow) -> Belief {
    Belief {
        id: row.id,
        scope: row.scope,
        agent_id: row.agent_id,
        proposition: row.proposition,
        subject: row.subject,
        confidence: row.confidence,
        // The legacy row has no basis column, so a read-back never gets to
        // claim its number was measured (DL-05).
        confidence_basis: confidence::basis::unmeasured(),
        status: BeliefStatus::parse(&row.status).unwrap_or(BeliefStatus::Held),
        evidence: row.evidence,
        contra_evidence: row.contra_evidence,
        reason: row.reason,
        created_at: row.created_at,
        updated_at: row.updated_at,
        revised_at: row.revised_at,
    }
}

fn experience_from_row(row: phoenix_storage_surrealdb::ExperienceRow) -> Experience {
    Experience {
        id: row.id,
        scope: row.scope,
        situation: row.situation,
        action: row.action,
        outcome: row.outcome,
        evidence: row.evidence,
        success_count: row.success_count,
        failure_count: row.failure_count,
        min_evidence: row.min_evidence,
        enabled: row.enabled,
        created_at: row.created_at,
        updated_at: row.updated_at,
        last_used_at: row.last_used_at,
    }
}

pub const EPISTEMIC_TYPES: &[MemoryType] = &[MemoryType::Semantic, MemoryType::Episodic];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_basis(basis: &str) -> Belief {
        Belief {
            id: "b-1".into(),
            scope: "workspace".into(),
            agent_id: None,
            proposition: "the sky is blue".into(),
            subject: None,
            confidence: confidence::legacy_value::BELIEF,
            confidence_basis: basis.to_string(),
            status: BeliefStatus::Held,
            evidence: Vec::new(),
            contra_evidence: Vec::new(),
            reason: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            revised_at: None,
        }
    }

    /// DL-05 regression: an omitted caller confidence no longer appears as a
    /// fabricated measured `0.6`; it has an explicit unknown basis.
    #[test]
    fn an_omitted_belief_confidence_has_an_explicit_unmeasured_basis() {
        let honest = ScoredConfidence::from_option(None);
        assert_eq!(honest.value, None);
        assert_eq!(honest.basis, confidence::basis::UNMEASURED);

        let belief = sample_basis(honest.basis);
        let wire = serde_json::to_value(&belief).unwrap();
        assert_eq!(
            wire["confidence_basis"],
            json!(confidence::basis::UNMEASURED)
        );
        assert_ne!(wire["confidence_basis"], json!("measured"));
        assert_eq!(wire["confidence"], json!(confidence::legacy_value::BELIEF));
    }

    #[test]
    fn a_supplied_belief_confidence_is_labelled_caller_supplied() {
        let honest = ScoredConfidence::from_option(Some(0.9));
        assert_eq!(honest.value, Some(0.9));
        assert_eq!(honest.basis, confidence::basis::CALLER_SUPPLIED);
        let belief = sample_basis(honest.basis);
        assert_eq!(belief.confidence_basis, confidence::basis::CALLER_SUPPLIED);
    }

    #[test]
    fn the_belief_ledger_discloses_the_basis_alongside_the_number() {
        let block =
            EpistemicService::ledger_block(&[sample_basis(confidence::basis::UNMEASURED)], 4096);
        assert!(
            block.contains("basis unmeasured"),
            "a heuristic number must not be shown without its basis: {block:?}"
        );
    }
}

//! The epistemic layer: what the agent believes, and what it has learned.
//!
//! This is the part of the memory system that goes past a record store. A record says
//! *what happened*. A **belief** says *what the agent currently thinks*, how sure it
//! is, and what made it think so. An **experience** says *what worked*, and how much
//! evidence there is for that.
//!
//! Three properties make this more than a table of probabilities:
//!
//! * **Beliefs are revised, not overwritten.** A new observation *contests* a belief
//!   and lowers its confidence; it does not delete the belief. The history of what
//!   the agent used to think is the interesting part.
//! * **Experiences are gated.** One successful run is an anecdote. An experience may
//!   only be applied once it has enough supporting evidence.
//! * **Both are scoped and attributed.** A belief belongs to an agent and a scope, so
//!   two agents can believe different things about the same subject — and the
//!   consensus report can find where they differ.

use phoenix_core::{MemoryId, PhoenixError, Result};
use serde::{Deserialize, Serialize};

use crate::consolidation::similarity;
use crate::service::MemoryService;
use crate::types::MemoryType;

/// The state of a belief.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefStatus {
    /// The agent holds it.
    Held,
    /// New evidence contradicts it, and the confidence has been lowered.
    Contested,
    /// The agent has given it up.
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

/// A proposition the agent holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Belief {
    pub id: String,
    pub scope: String,
    pub agent_id: Option<String>,
    /// The proposition.
    pub proposition: String,
    /// The subject of the proposition, so beliefs can be grouped and contested.
    pub subject: Option<String>,
    /// How sure the agent is, in `[0, 1]`.
    pub confidence: f64,
    pub status: BeliefStatus,
    /// The records that support the belief.
    pub evidence: Vec<String>,
    /// The records that contradict it.
    pub contra_evidence: Vec<String>,
    /// Why the belief was last revised.
    pub reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub revised_at: Option<String>,
}

impl Belief {
    /// Whether the belief is one the agent still stands behind.
    pub fn is_held(&self) -> bool {
        self.status == BeliefStatus::Held
    }
}

/// A request to record a belief.
#[derive(Debug, Clone, Default)]
pub struct BeliefClaim {
    pub scope: Option<String>,
    pub agent_id: Option<String>,
    /// The proposition.
    pub proposition: String,
    /// The subject, used to group beliefs about the same thing.
    pub subject: Option<String>,
    /// How sure the agent is to begin with.
    pub confidence: Option<f64>,
    /// The records that support it.
    pub evidence: Vec<String>,
    /// Why the agent holds it.
    pub reason: Option<String>,
}

/// A situation, an action and an outcome the agent has evidence for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Experience {
    pub id: String,
    pub scope: String,
    pub situation: String,
    pub action: String,
    pub outcome: String,
    /// The runs that are the evidence.
    pub evidence: Vec<String>,
    pub success_count: i64,
    pub failure_count: i64,
    /// The evidence the experience needs before it may be applied.
    pub min_evidence: i64,
    /// Whether the experience may be applied.
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_used_at: Option<String>,
}

impl Experience {
    /// Whether the experience has enough evidence to be applied.
    ///
    /// The gate is the point of the library: an experience with one success behind
    /// it is an anecdote, not a rule.
    pub fn is_usable(&self) -> bool {
        self.enabled && self.success_count >= self.min_evidence
    }
}

/// A request to record an experience.
#[derive(Debug, Clone, Default)]
pub struct ExperienceRecord {
    pub scope: Option<String>,
    pub situation: String,
    pub action: String,
    pub outcome: String,
    /// The run that is the evidence.
    pub evidence: Option<String>,
    /// Whether the run succeeded.
    pub success: bool,
    /// The evidence the experience needs before it may be applied.
    pub min_evidence: Option<i64>,
}

/// What a new observation did to the beliefs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BeliefRevision {
    /// The belief that was revised.
    pub belief_id: String,
    /// The confidence it had before.
    pub previous_confidence: f64,
    /// The confidence it has now.
    pub confidence: f64,
    /// Whether the belief became contested.
    pub contested: bool,
}

/// The beliefs and the experiences.
#[derive(Clone)]
pub struct EpistemicService {
    service: MemoryService,
}

impl EpistemicService {
    pub fn new(service: MemoryService) -> Self {
        EpistemicService { service }
    }

    /// Record a belief.
    ///
    /// A belief about a subject the agent already holds a belief about *revises* it
    /// rather than adding a second one: the two are combined, the confidence moves
    /// towards the new evidence, and the reason is kept.
    pub async fn claim(&self, request: BeliefClaim) -> Result<Belief> {
        let proposition = request.proposition.trim();
        if proposition.is_empty() || proposition.len() > 8_192 {
            return Err(PhoenixError::Invalid(
                "a belief proposition must be non-empty and at most 8 KiB".into(),
            ));
        }
        let scope = request.scope.clone().unwrap_or_else(|| "workspace".into());
        let confidence = request.confidence.unwrap_or(0.6).clamp(0.0, 1.0);
        let now = chrono::Utc::now().to_rfc3339();

        // An existing belief about the same subject is revised, not duplicated.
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
        self.belief(&id)
            .await?
            .ok_or_else(|| PhoenixError::Storage("the belief could not be read back".into()))
    }

    /// Revise a belief: its confidence, its evidence and the reason.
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
        // Evidence against the belief makes it contested and lowers its confidence.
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
        self.belief(id).await?.ok_or_else(|| {
            PhoenixError::Storage("the revised belief could not be read back".into())
        })
    }

    /// Read one belief.
    pub async fn belief(&self, id: &str) -> Result<Option<Belief>> {
        Ok(self
            .service
            .store()
            .get_belief(id)
            .await?
            .map(|row| belief_from_row(row)))
    }

    /// The beliefs of a scope.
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

    /// Withdraw a belief.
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

    /// Evaluate a new observation against the beliefs of a scope.
    ///
    /// A belief the observation *contradicts* becomes contested: its confidence falls
    /// and the observation is recorded as evidence against it. A belief the
    /// observation agrees with is left alone — a confirmation is not a revision.
    ///
    /// The comparison is by wording, so it is a *candidate* revision rather than a
    /// certainty. The agent is told which beliefs were touched, so it can decide.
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
                // The observation contradicts the belief. The belief is contested and
                // its confidence falls, but it is not deleted: what the agent used to
                // believe is worth knowing.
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
                // The observation confirms the belief. A confirmation raises the
                // confidence a little, and nothing else.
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

    /// Record an experience.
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

    /// Read one experience.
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

    /// The experiences of a scope.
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

    /// The experiences that may be applied: the enabled ones with enough evidence.
    pub async fn usable_experiences(&self, scope: &str) -> Result<Vec<Experience>> {
        Ok(self
            .experiences(scope)
            .await?
            .into_iter()
            .filter(Experience::is_usable)
            .collect())
    }

    /// The experiences that match a situation, newest evidence first.
    ///
    /// The evidence gate still applies: an experience that has not earned the right
    /// to be advice is not returned, however well it matches.
    pub async fn experiences_for(&self, scope: &str, situation: &str) -> Result<Vec<Experience>> {
        Ok(self
            .usable_experiences(scope)
            .await?
            .into_iter()
            .filter(|experience| similarity(&experience.situation, situation) >= 0.3)
            .collect())
    }

    /// Record the outcome of applying an experience.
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

    /// Record the outcome of following a procedure, and file it as an experience.
    ///
    /// The two layers are the same fact seen from two sides: a *procedure* is how to
    /// do something, an *experience* is what happened when it was done. Recording the
    /// outcome in both places means the procedure's confidence and the experience's
    /// evidence gate move together, and the experience library is populated by the
    /// work itself rather than by a separate bookkeeping step.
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
        // The experience that mirrors the procedure. The situation is the procedure's
        // own description, so the experience is found when the same situation comes
        // up again.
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

    /// Retire the experiences that no longer have the evidence to be applied.
    pub async fn maintain(&self, scope: &str) -> Result<usize> {
        self.service.store().retire_weak_experiences(scope).await
    }

    /// The belief ledger as a bounded context block.
    ///
    /// The agent is told what it believes and how sure it is. A contested belief is
    /// marked as contested, because a belief the agent no longer trusts should not
    /// be presented as settled.
    pub fn ledger_block(beliefs: &[Belief], max_bytes: usize) -> String {
        if beliefs.is_empty() {
            return String::new();
        }
        let prefix = "What you believe (your own estimates, not facts; a contested belief is one the evidence has called into question): ";
        let mut used = 0usize;
        let mut lines = Vec::new();
        for belief in beliefs {
            let line = format!(
                "- [{}] {} (confidence {:.2})",
                belief.status.as_str(),
                belief.proposition,
                belief.confidence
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

/// The significant words of a text, as a set.
fn word_set(text: &str) -> std::collections::HashSet<String> {
    crate::consolidation::significant_words(text)
        .into_iter()
        .collect()
}

/// Whether an observation contradicts a belief.
///
/// The subject decides whether the two are about the same thing at all. A belief
/// about `release.runner` is contradicted by an observation that mentions the
/// release or the runner; a belief about `storage.engine` is not contradicted by an
/// observation that happens to mention a database.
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
            // Without a subject the shared words decide whether the two are about the
            // same thing.
            let shared = proposition_words.intersection(&observation_words).count();
            let union = proposition_words.union(&observation_words).count();
            union > 0 && (shared as f64 / union as f64) >= 0.3
        }
    };
    same_topic && crate::consolidation::statements_conflict(&belief.proposition, observation)
}

/// Whether an observation confirms a belief.
///
/// The observation has to say the same thing, not merely something related: the
/// belief's own words have to be present in the observation.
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

/// Combine two confidences.
///
/// A belief supported by a new observation and an old belief is more likely than
/// either alone, but not certain: the combination is the mean plus a bonus for
/// agreement, capped at one.
fn combine_confidence(previous: f64, incoming: f64) -> f64 {
    let mean = (previous + incoming) / 2.0;
    (mean + 0.1).min(1.0)
}

/// Read a stored belief into the public type.
fn belief_from_row(row: phoenix_storage_surrealdb::BeliefRow) -> Belief {
    Belief {
        id: row.id,
        scope: row.scope,
        agent_id: row.agent_id,
        proposition: row.proposition,
        subject: row.subject,
        confidence: row.confidence,
        status: BeliefStatus::parse(&row.status).unwrap_or(BeliefStatus::Held),
        evidence: row.evidence,
        contra_evidence: row.contra_evidence,
        reason: row.reason,
        created_at: row.created_at,
        updated_at: row.updated_at,
        revised_at: row.revised_at,
    }
}

/// Read a stored experience into the public type.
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

/// The memory types the epistemic layer draws on.
pub const EPISTEMIC_TYPES: &[MemoryType] = &[MemoryType::Semantic, MemoryType::Episodic];

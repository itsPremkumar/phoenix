//! Weighted swarm consensus: a deterministic port of Alpha's
//! `swarm/consensus.py::evaluate_consensus`.
//!
//! Explicit votes with quorum, threshold, and evidence disclosure. The
//! invariant Alpha's evaluation protects: a single voter cannot manufacture
//! quorum by repeating itself — a duplicate submission is preserved for audit
//! but neutralized to an unknown stance, and any unknown stance leaves the
//! result unresolved.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Alpha's vote stances, with the alias spellings its coercion accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoteStance {
    Approve,
    Reject,
    Abstain,
    Unknown,
}

impl VoteStance {
    /// Coerce one of Alpha's accepted alias spellings; anything else is
    /// `Unknown`, which is an unusable vote rather than an error.
    pub fn coerce(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "approve" | "accept" | "accepted" | "pass" | "passed" | "true" | "yes" | "+1" | "for" => {
                VoteStance::Approve
            }
            "reject" | "rejected" | "fail" | "failed" | "false" | "no" | "-1" | "against" => {
                VoteStance::Reject
            }
            "abstain" | "abstained" | "neutral" | "skip" => VoteStance::Abstain,
            _ => VoteStance::Unknown,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            VoteStance::Approve => "approve",
            VoteStance::Reject => "reject",
            VoteStance::Abstain => "abstain",
            VoteStance::Unknown => "unknown",
        }
    }
}

/// One vote. Alpha's `ConsensusVote`: a voter, a stance, an optional weight
/// (defaulting to 1.0) and optional supporting evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsensusVote {
    pub voter: String,
    #[serde(default)]
    pub stance: String,
    #[serde(default)]
    pub weight: Option<f64>,
    #[serde(default)]
    pub evidence: Option<String>,
}

/// The evaluation policy. Alpha's `ConsensusPolicy` defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsensusPolicy {
    #[serde(default = "default_min_voters")]
    pub min_voters: u32,
    #[serde(default = "default_quorum")]
    pub quorum: f64,
    #[serde(default = "default_threshold")]
    pub threshold: f64,
    #[serde(default)]
    pub require_evidence: bool,
}

fn default_min_voters() -> u32 {
    2
}
fn default_quorum() -> f64 {
    0.5
}
fn default_threshold() -> f64 {
    0.75
}

impl Default for ConsensusPolicy {
    fn default() -> Self {
        Self {
            min_voters: default_min_voters(),
            quorum: default_quorum(),
            threshold: default_threshold(),
            require_evidence: false,
        }
    }
}

impl ConsensusPolicy {
    /// Alpha's `__post_init__` validation.
    pub fn validate(&self) -> Result<(), String> {
        if self.min_voters < 1 {
            return Err("min_voters must be at least 1".into());
        }
        if !(0.0..=1.0).contains(&self.quorum) {
            return Err("quorum must be between 0 and 1".into());
        }
        if !(0.0..=1.0).contains(&self.threshold) {
            return Err("threshold must be between 0 and 1".into());
        }
        Ok(())
    }
}

/// The evaluation outcome: status, weights, agreement, and the reason a
/// reader can act on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConsensusResult {
    pub status: &'static str,
    pub approved: bool,
    pub total_voters: usize,
    pub counted_voters: usize,
    pub approve_weight: f64,
    pub reject_weight: f64,
    pub abstain_voters: usize,
    pub agreement: Option<f64>,
    pub quorum_met: bool,
    pub threshold_met: bool,
    pub policy: ConsensusPolicy,
    pub votes: Vec<Value>,
    pub reason: String,
    pub duplicate_voters: Vec<String>,
}

/// Evaluate explicit votes with quorum, threshold, and evidence disclosure —
/// Alpha's `evaluate_consensus`, row for row.
pub fn evaluate_consensus(
    votes: &[ConsensusVote],
    policy: &ConsensusPolicy,
) -> ConsensusResult {
    let mut normalized: Vec<(ConsensusVote, VoteStance)> = Vec::with_capacity(votes.len());
    let mut seen_voters: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut duplicate_voters: Vec<String> = Vec::new();
    for raw_vote in votes {
        let voter = raw_vote.voter.trim().to_string();
        let mut stance = VoteStance::coerce(&raw_vote.stance);
        if !seen_voters.insert(voter.clone()) {
            duplicate_voters.push(voter.clone());
            // Preserve the submitted row for audit, but make it unusable so a
            // single voter cannot manufacture quorum by repeating itself.
            stance = VoteStance::Unknown;
        }
        let weight = raw_vote.weight.unwrap_or(1.0);
        let weight = if weight.is_finite() && weight > 0.0 { weight } else { 1.0 };
        normalized.push((
            ConsensusVote {
                voter,
                stance: stance.as_str().to_string(),
                weight: Some(weight),
                evidence: raw_vote.evidence.clone(),
            },
            stance,
        ));
    }
    let total_voters = normalized.len();
    let counted: Vec<&(ConsensusVote, VoteStance)> = normalized
        .iter()
        .filter(|(_, stance)| *stance != VoteStance::Unknown)
        .collect();
    let approve_weight: f64 = counted
        .iter()
        .filter(|(_, stance)| *stance == VoteStance::Approve)
        .filter_map(|(vote, _)| vote.weight)
        .sum();
    let reject_weight: f64 = counted
        .iter()
        .filter(|(_, stance)| *stance == VoteStance::Reject)
        .filter_map(|(vote, _)| vote.weight)
        .sum();
    let abstain_voters = counted
        .iter()
        .filter(|(_, stance)| *stance == VoteStance::Abstain)
        .count();
    let unknown_weight: f64 = normalized
        .iter()
        .filter(|(_, stance)| *stance == VoteStance::Unknown)
        .filter_map(|(vote, _)| vote.weight)
        .sum();
    let counted_weight = approve_weight + reject_weight;
    let agreement = if counted_weight > 0.0 {
        Some(approve_weight / counted_weight)
    } else {
        None
    };
    let quorum_met = total_voters > 0
        && (counted.len() as f64 / total_voters as f64) >= policy.quorum;
    let threshold_met = agreement.is_some_and(|agreement| agreement >= policy.threshold);
    let missing_evidence: Vec<String> = counted
        .iter()
        .filter(|(vote, _)| policy.require_evidence && vote.evidence.as_deref().is_none_or(str::is_empty))
        .map(|(vote, _)| vote.voter.clone())
        .collect();
    let approved = counted.len() >= policy.min_voters as usize
        && quorum_met
        && threshold_met
        && missing_evidence.is_empty()
        && unknown_weight == 0.0;
    let (status, reason) = if total_voters == 0 {
        ("unresolved", "no votes were supplied".to_string())
    } else if counted.len() < policy.min_voters as usize {
        (
            "unresolved",
            format!(
                "only {} usable voters; minimum is {}",
                counted.len(),
                policy.min_voters
            ),
        )
    } else if !missing_evidence.is_empty() {
        (
            "unresolved",
            format!("missing evidence from: {}", missing_evidence.join(", ")),
        )
    } else if !duplicate_voters.is_empty() {
        let mut sorted = duplicate_voters.clone();
        sorted.sort();
        sorted.dedup();
        (
            "unresolved",
            format!("duplicate voter submissions: {}", sorted.join(", ")),
        )
    } else if unknown_weight > 0.0 {
        (
            "unresolved",
            "one or more votes had an unknown stance".to_string(),
        )
    } else if !quorum_met {
        ("rejected", "quorum was not met".to_string())
    } else if !threshold_met {
        ("rejected", "approval threshold was not met".to_string())
    } else {
        (
            "approved",
            "quorum and weighted threshold met".to_string(),
        )
    };
    let votes: Vec<Value> = normalized
        .iter()
        .map(|(vote, stance)| {
            json!({
                "voter": vote.voter,
                "stance": stance.as_str(),
                "submitted_stance": vote.stance,
                "weight": vote.weight,
                "evidence": vote.evidence,
            })
        })
        .collect();
    ConsensusResult {
        status,
        approved,
        total_voters,
        counted_voters: counted.len(),
        approve_weight: (approve_weight * 10_000.0).round() / 10_000.0,
        reject_weight: (reject_weight * 10_000.0).round() / 10_000.0,
        abstain_voters,
        agreement: agreement.map(|value| (value * 10_000.0).round() / 10_000.0),
        quorum_met,
        threshold_met,
        policy: policy.clone(),
        votes,
        reason,
        duplicate_voters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vote(voter: &str, stance: &str) -> ConsensusVote {
        ConsensusVote {
            voter: voter.to_string(),
            stance: stance.to_string(),
            weight: None,
            evidence: None,
        }
    }

    #[test]
    fn quorum_and_threshold_produce_approval() {
        let policy = ConsensusPolicy::default();
        let result = evaluate_consensus(
            &[
                vote("a", "approve"),
                vote("b", "approve"),
                vote("c", "reject"),
            ],
            &policy,
        );
        // 2/3 counted quorum ≥ 0.5; agreement 2/3 = 0.667 < 0.75 threshold.
        assert_eq!(result.status, "rejected");
        assert_eq!(result.reason, "approval threshold was not met");
        let result = evaluate_consensus(
            &[
                vote("a", "approve"),
                vote("b", "approve"),
                vote("c", "approve"),
                vote("d", "reject"),
            ],
            &policy,
        );
        assert_eq!(result.status, "approved");
        assert!(result.approved);
        assert!((result.agreement.unwrap() - 0.75).abs() < 1e-9);
    }

    #[test]
    fn a_duplicate_voter_cannot_manufacture_quorum() {
        let policy = ConsensusPolicy::default();
        let result = evaluate_consensus(
            &[
                vote("a", "approve"),
                vote("a", "approve"),
                vote("a", "approve"),
            ],
            &policy,
        );
        // Two of the three rows are neutralized to unknown, so only one usable
        // voter remains — below min_voters, and unresolved with an unknown
        // weight in the mix.
        assert_eq!(result.status, "unresolved");
        assert!(result.duplicate_voters.contains(&"a".to_string()));
        assert!(!result.approved);
    }

    #[test]
    fn missing_evidence_blocks_approval_when_the_policy_requires_it() {
        let policy = ConsensusPolicy {
            require_evidence: true,
            ..ConsensusPolicy::default()
        };
        let result = evaluate_consensus(&[vote("a", "approve"), vote("b", "approve")], &policy);
        assert_eq!(result.status, "unresolved");
        assert!(result.reason.contains("missing evidence from: a, b"));
    }

    #[test]
    fn alias_spellings_coerce_to_stances() {
        assert_eq!(VoteStance::coerce("+1"), VoteStance::Approve);
        assert_eq!(VoteStance::coerce("Against"), VoteStance::Reject);
        assert_eq!(VoteStance::coerce("abstained"), VoteStance::Abstain);
        assert_eq!(VoteStance::coerce("nonsense"), VoteStance::Unknown);
    }

    #[test]
    fn no_votes_is_unresolved_not_approved() {
        let policy = ConsensusPolicy::default();
        let result = evaluate_consensus(&[], &policy);
        assert_eq!(result.status, "unresolved");
        assert_eq!(result.reason, "no votes were supplied");
        assert!(!result.approved);
    }
}

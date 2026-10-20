//! Promotion and rollback: the only path from a candidate to production.
//!
//! Three rules hold here, and they are the reason this module is separate from the engine:
//!
//! 1. **A candidate is never promoted because it looks better.** It must beat the baseline on
//!    the same dataset, it must pass every constraint, and it must not regress.
//! 2. **Promotion needs an explicit decision** unless the operator has explicitly opted out for
//!    a narrowly scoped, low-risk target.
//! 3. **The previous version is always kept**, so a promotion can be undone.

use serde::{Deserialize, Serialize};

use crate::candidate::Candidate;
use crate::config::EvolutionConfig;
use crate::error::{EvolutionError, Result};

/// The outcome of a promotion attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromotionDecision {
    /// Whether the candidate may be promoted.
    pub approved: bool,
    /// The reason for the decision.
    pub reason: String,
    /// Whether an explicit approval is still required.
    pub requires_approval: bool,
}

/// Decides whether a candidate may be promoted.
#[derive(Debug, Clone)]
pub struct PromotionGate {
    config: EvolutionConfig,
}

impl PromotionGate {
    /// Build a gate.
    pub fn new(config: EvolutionConfig) -> Self {
        Self { config }
    }

    /// The configuration in force.
    pub fn config(&self) -> &EvolutionConfig {
        &self.config
    }

    /// Compare a candidate with the baseline and decide.
    ///
    /// `baseline_score` is the score the current implementation earned on the same dataset.
    /// `candidate_score` is the candidate's score on that dataset.
    pub fn evaluate(
        &self,
        candidate: &Candidate,
        baseline_score: f64,
        candidate_score: f64,
    ) -> PromotionDecision {
        if !candidate.is_valid() {
            let failed = candidate
                .constraints
                .iter()
                .find(|constraint| !constraint.passed)
                .map(|constraint| constraint.constraint_name.clone())
                .unwrap_or_else(|| "unknown".to_string());
            return PromotionDecision {
                approved: false,
                reason: format!("the candidate failed the `{failed}` constraint"),
                requires_approval: false,
            };
        }

        let regression = baseline_score - candidate_score;
        let allowed = baseline_score * self.config.max_regression;
        if regression > allowed {
            return PromotionDecision {
                approved: false,
                reason: format!(
                    "the candidate regressed by {regression:.4}, which is more than the allowed {:.4}",
                    allowed
                ),
                requires_approval: false,
            };
        }

        let improvement = candidate_score - baseline_score;
        // A candidate must show a *strict* improvement. A tie is not an improvement, so a
        // candidate that merely matches the baseline is never promoted.
        if improvement <= self.config.min_improvement {
            return PromotionDecision {
                approved: false,
                reason: format!(
                    "the candidate improved by {improvement:.4}, which does not meet the required \
                     minimum of {:.4}",
                    self.config.min_improvement
                ),
                requires_approval: false,
            };
        }

        PromotionDecision {
            approved: true,
            reason: format!(
                "the candidate improved the score by {improvement:.4} and passed every constraint"
            ),
            requires_approval: self.config.require_approval,
        }
    }

    /// Decide whether a candidate may be promoted without an explicit approval.
    ///
    /// Automatic promotion is only allowed when the operator has turned approval off *and* the
    /// target is one of the narrowly scoped, low-risk kinds. A skill or a prompt changes what
    /// the agent does, so it always needs a decision.
    pub fn allows_automatic_promotion(&self, candidate: &Candidate) -> Result<bool> {
        if self.config.require_approval {
            return Ok(false);
        }
        match candidate.target_kind {
            crate::config::TargetKind::ToolDescription => Ok(true),
            // A skill or a prompt changes the agent's behaviour, so it always needs a decision.
            _ => Err(EvolutionError::PolicyViolation(format!(
                "automatic promotion is not permitted for a {} target; enable it only for narrowly \
                 scoped, low-risk changes",
                candidate.target_kind.as_str()
            ))),
        }
    }
}

/// A version of an artifact that was live at some point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRecord {
    /// The version number.
    pub version: i64,
    /// The artifact's text.
    pub body: String,
    /// When the version was created.
    pub created_at: String,
    /// Whether the version is the live one.
    pub live: bool,
}

/// Restores a previous known-good version.
///
/// The rollback manager holds the version history. A rollback never deletes a version: the
/// restored version becomes live again and the version it replaced is kept, so the history
/// stays immutable.
#[derive(Debug, Clone, Default)]
pub struct RollbackManager {
    versions: Vec<VersionRecord>,
}

impl RollbackManager {
    /// Build an empty manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a manager from a stored history.
    pub fn with_versions(versions: Vec<VersionRecord>) -> Self {
        Self { versions }
    }

    /// Record a new version.
    pub fn record(&mut self, body: impl Into<String>, created_at: impl Into<String>) -> i64 {
        let next = self.versions.iter().map(|v| v.version).max().unwrap_or(0) + 1;
        self.versions.push(VersionRecord {
            version: next,
            body: body.into(),
            created_at: created_at.into(),
            live: false,
        });
        next
    }

    /// The live version.
    pub fn live(&self) -> Option<&VersionRecord> {
        self.versions.iter().find(|version| version.live)
    }

    /// The most recent version.
    pub fn latest(&self) -> Option<&VersionRecord> {
        self.versions.iter().max_by_key(|version| version.version)
    }

    /// Every version, oldest first.
    pub fn versions(&self) -> &[VersionRecord] {
        &self.versions
    }

    /// Mark a version live, and the previously live one superseded.
    pub fn promote(&mut self, version: i64) -> Result<()> {
        if !self.versions.iter().any(|entry| entry.version == version) {
            return Err(EvolutionError::InvalidCandidate(format!(
                "there is no version {version} to promote"
            )));
        }
        for entry in self.versions.iter_mut() {
            entry.live = entry.version == version;
        }
        Ok(())
    }

    /// Restore a previous version.
    ///
    /// The restored version becomes live again; the version it replaced is kept, marked
    /// superseded. The history is never rewritten.
    pub fn rollback(&mut self, version: i64) -> Result<VersionRecord> {
        self.promote(version)?;
        self.versions
            .iter()
            .find(|entry| entry.version == version)
            .cloned()
            .ok_or_else(|| {
                EvolutionError::InvalidCandidate(format!("there is no version {version}"))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TargetKind;
    use crate::constraints::ConstraintResult;

    fn candidate() -> Candidate {
        let mut candidate =
            Candidate::proposed("cand-1", "exp-1", 0, TargetKind::Skill, "release", "body");
        candidate.constraints.push(ConstraintResult {
            passed: true,
            constraint_name: "size_limit".into(),
            message: "ok".into(),
            details: None,
        });
        candidate
    }

    #[test]
    fn a_candidate_that_fails_a_constraint_is_not_promoted() {
        let gate = PromotionGate::new(EvolutionConfig::default());
        let mut candidate = candidate();
        candidate.constraints.push(ConstraintResult {
            passed: false,
            constraint_name: "security_policy".into(),
            message: "bad".into(),
            details: None,
        });
        let decision = gate.evaluate(&candidate, 0.5, 0.9);
        assert!(!decision.approved);
        assert!(decision.reason.contains("security_policy"));
    }

    #[test]
    fn a_regressing_candidate_is_not_promoted() {
        let gate = PromotionGate::new(EvolutionConfig::default());
        let decision = gate.evaluate(&candidate(), 0.8, 0.5);
        assert!(!decision.approved);
        assert!(decision.reason.contains("regressed"));
    }

    #[test]
    fn a_candidate_that_does_not_improve_is_not_promoted() {
        let gate = PromotionGate::new(EvolutionConfig::default());
        let decision = gate.evaluate(&candidate(), 0.5, 0.5);
        assert!(!decision.approved);
        assert!(decision
            .reason
            .contains("does not meet the required minimum"));
    }

    #[test]
    fn an_improving_candidate_still_needs_approval_by_default() {
        let gate = PromotionGate::new(EvolutionConfig::default());
        let decision = gate.evaluate(&candidate(), 0.5, 0.8);
        assert!(decision.approved);
        assert!(decision.requires_approval);
    }

    #[test]
    fn a_minimum_improvement_can_be_required() {
        let gate = PromotionGate::new(EvolutionConfig {
            min_improvement: 0.2,
            ..Default::default()
        });
        assert!(!gate.evaluate(&candidate(), 0.5, 0.6).approved);
        assert!(gate.evaluate(&candidate(), 0.5, 0.8).approved);
    }

    #[test]
    fn automatic_promotion_is_refused_for_a_skill() {
        let gate = PromotionGate::new(EvolutionConfig {
            require_approval: false,
            ..Default::default()
        });
        assert!(gate.allows_automatic_promotion(&candidate()).is_err());
    }

    #[test]
    fn automatic_promotion_is_allowed_for_a_tool_description() {
        let gate = PromotionGate::new(EvolutionConfig {
            require_approval: false,
            ..Default::default()
        });
        let mut candidate = candidate();
        candidate.target_kind = TargetKind::ToolDescription;
        assert!(gate.allows_automatic_promotion(&candidate).unwrap());
    }

    #[test]
    fn a_rollback_restores_an_earlier_version_without_deleting_history() {
        let mut manager = RollbackManager::new();
        manager.record("v1", "t1");
        manager.record("v2", "t2");
        manager.promote(2).unwrap();
        assert_eq!(manager.live().unwrap().body, "v2");

        let restored = manager.rollback(1).unwrap();
        assert_eq!(restored.body, "v1");
        assert_eq!(manager.live().unwrap().body, "v1");
        // The history is intact.
        assert_eq!(manager.versions().len(), 2);
    }

    #[test]
    fn rolling_back_to_a_missing_version_is_refused() {
        let mut manager = RollbackManager::new();
        assert!(manager.rollback(9).is_err());
    }
}

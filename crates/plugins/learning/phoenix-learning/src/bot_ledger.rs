use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    Pending,
    Evaluated,
    Rejected,
    Promoted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposalEvaluation {
    pub score: f64,
    pub passed: bool,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearningProposal {
    pub id: String,
    pub bot_id: String,
    pub skill: String,
    pub body: String,
    pub state: ProposalState,
    pub evaluation: Option<ProposalEvaluation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearningRevision {
    pub id: String,
    pub bot_id: String,
    pub skill: String,
    pub version: u64,
    pub body: String,
    pub proposal_id: String,
    pub rolled_back_from: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BotLedgerError {
    #[error("the bot id must not be empty")]
    EmptyBotId,
    #[error("the skill name must not be empty")]
    EmptySkill,
    #[error("the proposal body must not be empty")]
    EmptyBody,
    #[error("proposal '{0}' was not found for this bot")]
    ProposalNotFound(String),
    #[error("proposal '{0}' has not passed evaluation")]
    NotEvaluated(String),
    #[error("revision {version} of skill '{skill}' was not found for this bot")]
    RevisionNotFound { skill: String, version: u64 },
}

#[derive(Debug, Clone, Default)]
struct BotLedger {
    proposals: Vec<LearningProposal>,
    revisions: Vec<LearningRevision>,
    active: BTreeMap<String, u64>,
    next_proposal: u64,
    next_revision: u64,
}

#[derive(Debug, Clone, Default)]
pub struct BotLearningLedger {
    bots: BTreeMap<String, BotLedger>,
}

impl BotLearningLedger {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a proposal for `bot_id`. Row ids are local to the bot, so two
    /// bots can own rows with the same id without ever addressing each other's.
    ///
    /// # Errors
    ///
    /// Fails when the bot id, skill name or body is empty.
    pub fn propose(
        &mut self,
        bot_id: &str,
        skill: &str,
        body: &str,
    ) -> Result<LearningProposal, BotLedgerError> {
        let bot_id = bot_key(bot_id)?;
        if skill.trim().is_empty() {
            return Err(BotLedgerError::EmptySkill);
        }
        if body.trim().is_empty() {
            return Err(BotLedgerError::EmptyBody);
        }
        let ledger = self.bots.entry(bot_id.to_string()).or_default();
        ledger.next_proposal += 1;
        let proposal = LearningProposal {
            id: format!("proposal-{}", ledger.next_proposal),
            bot_id: bot_id.to_string(),
            skill: skill.to_string(),
            body: body.to_string(),
            state: ProposalState::Pending,
            evaluation: None,
        };
        ledger.proposals.push(proposal.clone());
        Ok(proposal)
    }

    /// The proposals that belong to `bot_id`, and only those.
    #[must_use]
    pub fn proposals(&self, bot_id: &str) -> &[LearningProposal] {
        match self.bots.get(bot_id.trim()) {
            Some(ledger) => &ledger.proposals,
            None => &[],
        }
    }

    /// Looks a proposal up inside `bot_id`'s ledger; another bot's identical
    /// row id is never returned.
    #[must_use]
    pub fn proposal(&self, bot_id: &str, proposal_id: &str) -> Option<&LearningProposal> {
        self.bots
            .get(bot_id.trim())?
            .proposals
            .iter()
            .find(|proposal| proposal.id == proposal_id)
    }

    /// Stores an evaluation on `bot_id`'s proposal.
    ///
    /// # Errors
    ///
    /// Fails when the proposal is not in this bot's ledger.
    pub fn evaluate(
        &mut self,
        bot_id: &str,
        proposal_id: &str,
        evaluation: ProposalEvaluation,
    ) -> Result<LearningProposal, BotLedgerError> {
        let ledger = self
            .bots
            .get_mut(bot_id.trim())
            .ok_or_else(|| BotLedgerError::ProposalNotFound(proposal_id.to_string()))?;
        let proposal = ledger
            .proposals
            .iter_mut()
            .find(|proposal| proposal.id == proposal_id)
            .ok_or_else(|| BotLedgerError::ProposalNotFound(proposal_id.to_string()))?;
        proposal.state = if evaluation.passed {
            ProposalState::Evaluated
        } else {
            ProposalState::Rejected
        };
        proposal.evaluation = Some(evaluation);
        Ok(proposal.clone())
    }

    /// Promotes `bot_id`'s evaluated proposal into a revision owned by that
    /// bot only.
    ///
    /// # Errors
    ///
    /// Fails when the proposal is missing for this bot or has not passed
    /// evaluation.
    pub fn promote(
        &mut self,
        bot_id: &str,
        proposal_id: &str,
    ) -> Result<LearningRevision, BotLedgerError> {
        let bot_id = bot_key(bot_id)?;
        let ledger = self
            .bots
            .get_mut(bot_id)
            .ok_or_else(|| BotLedgerError::ProposalNotFound(proposal_id.to_string()))?;
        let (skill, body) = {
            let proposal = ledger
                .proposals
                .iter_mut()
                .find(|proposal| proposal.id == proposal_id)
                .ok_or_else(|| BotLedgerError::ProposalNotFound(proposal_id.to_string()))?;
            if proposal.state != ProposalState::Evaluated {
                return Err(BotLedgerError::NotEvaluated(proposal_id.to_string()));
            }
            proposal.state = ProposalState::Promoted;
            (proposal.skill.clone(), proposal.body.clone())
        };
        let version = next_version(&ledger.revisions, &skill);
        ledger.next_revision += 1;
        let revision = LearningRevision {
            id: format!("revision-{}", ledger.next_revision),
            bot_id: bot_id.to_string(),
            skill: skill.clone(),
            version,
            body,
            proposal_id: proposal_id.to_string(),
            rolled_back_from: None,
        };
        ledger.revisions.push(revision.clone());
        ledger.active.insert(skill, version);
        Ok(revision)
    }

    /// Rolls `bot_id`'s active revision for `skill` back to `version` by
    /// appending a new revision with that version's body. No other bot's
    /// revisions or active state are touched.
    ///
    /// # Errors
    ///
    /// Fails when `version` is not one of this bot's revisions for `skill`.
    pub fn rollback(
        &mut self,
        bot_id: &str,
        skill: &str,
        version: u64,
    ) -> Result<LearningRevision, BotLedgerError> {
        let bot_id = bot_key(bot_id)?;
        let ledger = self
            .bots
            .get_mut(bot_id)
            .ok_or_else(|| BotLedgerError::RevisionNotFound {
                skill: skill.to_string(),
                version,
            })?;
        let body = ledger
            .revisions
            .iter()
            .find(|revision| revision.skill == skill && revision.version == version)
            .map(|revision| revision.body.clone())
            .ok_or_else(|| BotLedgerError::RevisionNotFound {
                skill: skill.to_string(),
                version,
            })?;
        let next = next_version(&ledger.revisions, skill);
        ledger.next_revision += 1;
        let revision = LearningRevision {
            id: format!("revision-{}", ledger.next_revision),
            bot_id: bot_id.to_string(),
            skill: skill.to_string(),
            version: next,
            body,
            proposal_id: format!("rollback-of-{version}"),
            rolled_back_from: Some(version),
        };
        ledger.revisions.push(revision.clone());
        ledger.active.insert(skill.to_string(), next);
        Ok(revision)
    }

    /// The revisions that belong to `bot_id`, and only those.
    #[must_use]
    pub fn revisions(&self, bot_id: &str) -> &[LearningRevision] {
        match self.bots.get(bot_id.trim()) {
            Some(ledger) => &ledger.revisions,
            None => &[],
        }
    }

    /// `bot_id`'s active revision number for `skill`.
    #[must_use]
    pub fn active_revision(&self, bot_id: &str, skill: &str) -> Option<u64> {
        self.bots.get(bot_id.trim())?.active.get(skill).copied()
    }

    /// `bot_id`'s active body for `skill`.
    #[must_use]
    pub fn active_body(&self, bot_id: &str, skill: &str) -> Option<&str> {
        let ledger = self.bots.get(bot_id.trim())?;
        let version = ledger.active.get(skill)?;
        ledger
            .revisions
            .iter()
            .find(|revision| revision.skill == skill && revision.version == *version)
            .map(|revision| revision.body.as_str())
    }
}

fn bot_key(bot_id: &str) -> Result<&str, BotLedgerError> {
    let trimmed = bot_id.trim();
    if trimmed.is_empty() {
        Err(BotLedgerError::EmptyBotId)
    } else {
        Ok(trimmed)
    }
}

fn next_version(revisions: &[LearningRevision], skill: &str) -> u64 {
    revisions
        .iter()
        .filter(|revision| revision.skill == skill)
        .map(|revision| revision.version)
        .max()
        .unwrap_or(0)
        + 1
}

#[cfg(test)]
mod tests {
    use super::{
        BotLearningLedger, BotLedgerError, ProposalEvaluation, ProposalState,
    };

    fn evaluation(score: f64, passed: bool) -> ProposalEvaluation {
        ProposalEvaluation {
            score,
            passed,
            notes: "holdout".to_string(),
        }
    }

    #[test]
    fn bot_b_cannot_see_bot_as_proposal() {
        let mut ledger = BotLearningLedger::new();
        let proposal = ledger
            .propose("bot-a", "release", "tag then publish")
            .unwrap();
        assert!(
            ledger.proposals("bot-b").is_empty(),
            "bot b must not see bot a's proposal"
        );
        assert!(ledger.proposal("bot-b", &proposal.id).is_none());
        let seen = ledger.proposals("bot-a");
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].id, proposal.id);
        assert_eq!(seen[0].bot_id, "bot-a");
    }

    #[test]
    fn promotion_uses_only_the_evaluated_bots_proposal() {
        let mut ledger = BotLearningLedger::new();
        let a = ledger.propose("bot-a", "release", "a body").unwrap();
        let b = ledger.propose("bot-b", "release", "b body").unwrap();
        assert_eq!(a.id, b.id, "each bot owns a row with the same local id");

        ledger
            .evaluate("bot-a", &a.id, evaluation(0.9, true))
            .unwrap();

        let revision = ledger.promote("bot-a", &a.id).unwrap();
        assert_eq!(revision.bot_id, "bot-a");
        assert_eq!(revision.body, "a body");
        assert_eq!(revision.version, 1);

        assert!(matches!(
            ledger.promote("bot-b", &b.id),
            Err(BotLedgerError::NotEvaluated(_))
        ));
        assert!(ledger.revisions("bot-b").is_empty());
        assert_eq!(
            ledger.proposal("bot-b", &b.id).unwrap().state,
            ProposalState::Pending
        );
        assert_eq!(ledger.active_body("bot-a", "release"), Some("a body"));
        assert_eq!(ledger.active_body("bot-b", "release"), None);
    }

    #[test]
    fn rollback_changes_only_the_rolled_back_bot() {
        let mut ledger = BotLearningLedger::new();
        for bot in ["bot-a", "bot-b"] {
            for body in ["v1", "v2"] {
                let proposal = ledger.propose(bot, "release", body).unwrap();
                ledger
                    .evaluate(bot, &proposal.id, evaluation(1.0, true))
                    .unwrap();
                ledger.promote(bot, &proposal.id).unwrap();
            }
        }
        assert_eq!(ledger.active_body("bot-a", "release"), Some("v2"));
        assert_eq!(ledger.active_body("bot-b", "release"), Some("v2"));
        let b_revisions = ledger.revisions("bot-b").len();

        let rolled = ledger.rollback("bot-a", "release", 1).unwrap();

        assert_eq!(rolled.version, 3);
        assert_eq!(rolled.rolled_back_from, Some(1));
        assert_eq!(ledger.active_body("bot-a", "release"), Some("v1"));
        assert_eq!(ledger.active_body("bot-b", "release"), Some("v2"));
        assert_eq!(ledger.revisions("bot-b").len(), b_revisions);
    }

    #[test]
    fn a_proposal_cannot_be_evaluated_through_another_bot() {
        let mut ledger = BotLearningLedger::new();
        let a = ledger.propose("bot-a", "release", "a body").unwrap();
        assert!(matches!(
            ledger.evaluate("bot-b", &a.id, evaluation(1.0, true)),
            Err(BotLedgerError::ProposalNotFound(_))
        ));
        assert_eq!(
            ledger.proposal("bot-a", &a.id).unwrap().state,
            ProposalState::Pending
        );
    }

    #[test]
    fn a_rollback_cannot_target_another_bots_revision() {
        let mut ledger = BotLearningLedger::new();
        let b = ledger.propose("bot-b", "release", "b1").unwrap();
        ledger
            .evaluate("bot-b", &b.id, evaluation(1.0, true))
            .unwrap();
        ledger.promote("bot-b", &b.id).unwrap();

        assert!(matches!(
            ledger.rollback("bot-a", "release", 1),
            Err(BotLedgerError::RevisionNotFound { .. })
        ));
        assert_eq!(ledger.active_body("bot-b", "release"), Some("b1"));
        assert!(ledger.revisions("bot-a").is_empty());
    }

    #[test]
    fn a_failed_evaluation_cannot_be_promoted() {
        let mut ledger = BotLearningLedger::new();
        let a = ledger.propose("bot-a", "release", "a body").unwrap();
        ledger
            .evaluate("bot-a", &a.id, evaluation(0.1, false))
            .unwrap();
        assert!(matches!(
            ledger.promote("bot-a", &a.id),
            Err(BotLedgerError::NotEvaluated(_))
        ));
        assert!(ledger.revisions("bot-a").is_empty());
    }
}

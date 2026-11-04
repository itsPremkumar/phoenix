//! The two bounded proposals.
//!
//! A proposal is a hypothesis and the condition that would prove it wrong. Alpha makes
//! two of them: one *general* — an invariant that should hold whatever the task is —
//! and one *scoped* to the task or to the domain. Both are bounded: a proposal that
//! cannot be falsified is not a proposal, so a hypothesis without a falsification
//! condition is refused rather than recorded.
//!
//! The pair is checked before it is used. Two general proposals, or two scoped ones, or
//! a scoped proposal that names no task and no domain, are all mistakes that a reader
//! would otherwise have to discover later.

use serde::{Deserialize, Serialize};

/// The scope a proposal is made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalScope {
    /// An invariant that holds whatever the task is.
    General,
    /// A claim about one task.
    Task,
    /// A claim about one domain.
    Domain,
}

impl ProposalScope {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ProposalScope::General => "general",
            ProposalScope::Task => "task",
            ProposalScope::Domain => "domain",
        }
    }

    /// Whether the scope names something.
    pub fn is_scoped(self) -> bool {
        !matches!(self, ProposalScope::General)
    }
}

/// One proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    /// The proposal's identifier.
    pub id: String,
    /// The scope the proposal is made in.
    pub scope: ProposalScope,
    /// What the proposal claims.
    pub hypothesis: String,
    /// The observation that would prove it wrong.
    pub falsification: String,
    /// The task or the domain a scoped proposal is about.
    #[serde(default)]
    pub target: Option<String>,
}

impl Proposal {
    /// A new proposal.
    pub fn new(
        id: impl Into<String>,
        scope: ProposalScope,
        hypothesis: impl Into<String>,
        falsification: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            scope,
            hypothesis: hypothesis.into(),
            falsification: falsification.into(),
            target: None,
        }
    }

    /// The proposal's target.
    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Why the proposal is not usable, if it is not.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("a proposal needs an identifier".into());
        }
        if self.hypothesis.trim().is_empty() {
            return Err(format!("the proposal `{}` states no hypothesis", self.id));
        }
        if self.falsification.trim().is_empty() {
            return Err(format!(
                "the proposal `{}` states no falsification condition: a claim that cannot be proved wrong is not a proposal",
                self.id
            ));
        }
        if self.scope.is_scoped()
            && self
                .target
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            return Err(format!(
                "the proposal `{}` is scoped but names no task and no domain",
                self.id
            ));
        }
        Ok(())
    }
}

/// The two proposals, one general and one scoped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalPair {
    /// The general proposal.
    pub general: Proposal,
    /// The scoped proposal.
    pub scoped: Proposal,
}

impl ProposalPair {
    /// A new pair.
    pub fn new(general: Proposal, scoped: Proposal) -> Self {
        Self { general, scoped }
    }

    /// Why the pair is not usable, if it is not.
    pub fn validate(&self) -> Result<(), String> {
        self.general.validate()?;
        self.scoped.validate()?;
        if self.general.scope != ProposalScope::General {
            return Err("the general proposal must be in the general scope".into());
        }
        if !self.scoped.scope.is_scoped() {
            return Err("the second proposal must be scoped to a task or a domain".into());
        }
        if self.general.id == self.scoped.id {
            return Err("the two proposals must have different identifiers".into());
        }
        Ok(())
    }
}

/// How an observation bears on a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalVerdict {
    /// The observation supports the hypothesis.
    Supported,
    /// The observation is the falsification condition: the hypothesis is wrong.
    Falsified,
    /// The observation bears on the hypothesis in neither direction.
    Undetermined,
}

impl ProposalVerdict {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ProposalVerdict::Supported => "supported",
            ProposalVerdict::Falsified => "falsified",
            ProposalVerdict::Undetermined => "undetermined",
        }
    }
}

/// Judge a proposal against an observation.
///
/// The falsification condition is matched as a phrase. A condition that is matched means
/// the hypothesis is wrong — that is what a falsification condition is for. An
/// observation that matches nothing leaves the proposal where it was: neither
/// supported nor proved wrong.
pub fn judge(proposal: &Proposal, observation: &str) -> ProposalVerdict {
    let condition = proposal.falsification.trim().to_lowercase();
    let observation = observation.trim().to_lowercase();
    if condition.is_empty() || observation.is_empty() {
        return ProposalVerdict::Undetermined;
    }
    if observation.contains(&condition) {
        ProposalVerdict::Falsified
    } else if !observation.is_empty() {
        ProposalVerdict::Supported
    } else {
        ProposalVerdict::Undetermined
    }
}

/// Judge both proposals of a pair against one observation.
pub fn judge_pair(pair: &ProposalPair, observation: &str) -> (ProposalVerdict, ProposalVerdict) {
    (
        judge(&pair.general, observation),
        judge(&pair.scoped, observation),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> ProposalPair {
        ProposalPair::new(
            Proposal::new(
                "general",
                ProposalScope::General,
                "the change does not alter the public interface",
                "the public interface changed",
            ),
            Proposal::new(
                "scoped",
                ProposalScope::Task,
                "the parser handles the empty input",
                "the parser rejects the empty input",
            )
            .with_target("parser"),
        )
    }

    #[test]
    fn a_well_formed_pair_validates() {
        assert!(pair().validate().is_ok());
    }

    #[test]
    fn a_proposal_without_a_falsification_condition_is_refused() {
        let mut broken = pair();
        broken.scoped.falsification = "  ".into();
        let error = broken.validate().unwrap_err();
        assert!(error.contains("falsification"));
    }

    #[test]
    fn a_scoped_proposal_that_names_nothing_is_refused() {
        let mut broken = pair();
        broken.scoped.target = None;
        assert!(broken.validate().is_err());
    }

    #[test]
    fn two_general_proposals_are_refused() {
        let mut broken = pair();
        broken.scoped.scope = ProposalScope::General;
        assert!(broken.validate().is_err());
    }

    #[test]
    fn the_falsification_condition_proves_the_hypothesis_wrong() {
        let pair = pair();
        let (general, scoped) = judge_pair(&pair, "the public interface changed");
        assert_eq!(general, ProposalVerdict::Falsified);
        assert_eq!(scoped, ProposalVerdict::Supported);
    }

    #[test]
    fn the_scoped_proposal_is_falsified_by_its_own_condition() {
        let pair = pair();
        let (_, scoped) = judge_pair(&pair, "the parser rejects the empty input");
        assert_eq!(scoped, ProposalVerdict::Falsified);
    }
}

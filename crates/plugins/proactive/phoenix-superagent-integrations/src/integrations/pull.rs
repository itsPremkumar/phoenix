use super::stage::Outcome;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    #[default]
    Open,
    Closed,
    Merged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PullRef {
    #[serde(default)]
    pub number: u64,
    #[serde(default)]
    pub head_branch: String,
    #[serde(default)]
    pub head_repo: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub is_agent_authored: bool,
    #[serde(default)]
    pub state: PullState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TicketBranchRef {
    #[serde(default)]
    pub ticket_short_name: String,
    #[serde(default)]
    pub agent_login: String,
    #[serde(default)]
    pub deployment_repo: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotOwnerReason {
    DifferentOriginTicket,
    ForeignAuthor,
    ForeignBranch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimDecision {
    OriginPull,
    AgentPullOnTicketBranch,
    NotOwner {
        reason: NotOwnerReason,
    },
}

pub fn branch_matches(branch: &str, ticket_short_name: &str) -> bool {
    let last = match branch.rsplit_once('/') {
        Some((_, last)) => last,
        None => branch,
    };
    last == ticket_short_name
}

pub fn claim_decision(
    pull: &PullRef,
    ticket: &TicketBranchRef,
    origin_pr_number: Option<u64>,
) -> ClaimDecision {
    if origin_pr_number == Some(pull.number) {
        return ClaimDecision::OriginPull;
    }
    if pull.is_agent_authored
        && pull.author == ticket.agent_login
        && pull.head_repo == ticket.deployment_repo
        && branch_matches(&pull.head_branch, &ticket.ticket_short_name)
    {
        return ClaimDecision::AgentPullOnTicketBranch;
    }
    let agent_identity = pull.is_agent_authored && pull.author == ticket.agent_login;
    if origin_pr_number.is_some() {
        ClaimDecision::NotOwner {
            reason: NotOwnerReason::DifferentOriginTicket,
        }
    } else if !agent_identity {
        ClaimDecision::NotOwner {
            reason: NotOwnerReason::ForeignAuthor,
        }
    } else {
        ClaimDecision::NotOwner {
            reason: NotOwnerReason::ForeignBranch,
        }
    }
}

pub fn close_outcome(state: PullState) -> Option<Outcome> {
    match state {
        PullState::Merged => Some(Outcome::Merged),
        PullState::Closed => Some(Outcome::Closed),
        PullState::Open => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket() -> TicketBranchRef {
        TicketBranchRef {
            ticket_short_name: "fix-foo".into(),
            agent_login: "phoenix-agent".into(),
            deployment_repo: "acme/deployment".into(),
        }
    }

    fn agent_pr(branch: &str, state: PullState) -> PullRef {
        PullRef {
            number: 9,
            head_branch: branch.into(),
            head_repo: "acme/deployment".into(),
            author: "phoenix-agent".into(),
            is_agent_authored: true,
            state,
        }
    }

    #[test]
    fn pull_state_serde_is_snake_case() {
        for (state, wire) in [
            (PullState::Open, "open"),
            (PullState::Closed, "closed"),
            (PullState::Merged, "merged"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), wire);
            let back: PullState = serde_json::from_value(serde_json::json!(wire)).unwrap();
            assert_eq!(back, state);
        }
        let bad: Result<PullState, _> = serde_json::from_value(serde_json::json!("archived"));
        assert!(bad.is_err(), "unknown PR state must be rejected");
    }

    #[test]
    fn pull_ref_deserializes_with_defaults() {
        let pull: PullRef = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(pull, PullRef::default());
        assert_eq!(pull.number, 0);
        assert_eq!(pull.state, PullState::Open);
        assert!(!pull.is_agent_authored);

        let partial: PullRef =
            serde_json::from_value(serde_json::json!({ "number": 7, "state": "merged" })).unwrap();
        assert_eq!(partial.number, 7);
        assert_eq!(partial.state, PullState::Merged);
        assert_eq!(partial.head_branch, "", "missing fields default");
    }

    #[test]
    fn origin_pr_claims_regardless_of_authorship() {
        let pull = PullRef {
            number: 7,
            head_branch: "main".into(),
            head_repo: "acme/deployment".into(),
            author: "prem".into(),
            is_agent_authored: false,
            state: PullState::Open,
        };
        assert_eq!(
            claim_decision(&pull, &ticket(), Some(7)),
            ClaimDecision::OriginPull
        );
    }

    #[test]
    fn agent_pull_on_ticket_branch_claims() {
        let t = ticket();
        for branch in ["agent/fix-foo", "feature/agent/fix-foo", "fix-foo"] {
            assert_eq!(
                claim_decision(&agent_pr(branch, PullState::Open), &t, None),
                ClaimDecision::AgentPullOnTicketBranch,
                "branch `{branch}` should claim"
            );
        }
    }

    #[test]
    fn agent_second_pr_claims_even_when_origin_is_known() {
        let t = ticket();
        assert_eq!(
            claim_decision(&agent_pr("agent/fix-foo", PullState::Open), &t, Some(7)),
            ClaimDecision::AgentPullOnTicketBranch
        );
    }

    #[test]
    fn foreign_author_is_rejected() {
        let mut pull = agent_pr("agent/fix-foo", PullState::Open);
        pull.author = "stranger".into();
        pull.is_agent_authored = false;
        assert_eq!(
            claim_decision(&pull, &ticket(), None),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::ForeignAuthor
            }
        );
    }

    #[test]
    fn foreign_branch_and_head_repo_are_rejected() {
        let t = ticket();

        let pull = agent_pr("agent/fix-bar", PullState::Open);
        assert_eq!(
            claim_decision(&pull, &t, None),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::ForeignBranch
            }
        );

        let mut pull = agent_pr("agent/fix-foo", PullState::Open);
        pull.head_repo = "stranger/deployment".into();
        assert_eq!(
            claim_decision(&pull, &t, None),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::ForeignBranch
            }
        );

        let mut unattested = agent_pr("agent/fix-foo", PullState::Open);
        unattested.is_agent_authored = false;
        assert_eq!(
            claim_decision(&unattested, &t, None),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::ForeignAuthor
            }
        );
    }

    #[test]
    fn different_origin_ticket_beats_author_reasons() {
        let t = ticket();

        let pull = agent_pr("agent/fix-bar", PullState::Open);
        assert_eq!(
            claim_decision(&pull, &t, Some(7)),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::DifferentOriginTicket
            }
        );

        let mut pull = agent_pr("agent/fix-bar", PullState::Open);
        pull.author = "stranger".into();
        pull.is_agent_authored = false;
        assert_eq!(
            claim_decision(&pull, &t, Some(7)),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::DifferentOriginTicket
            }
        );
    }

    #[test]
    fn branch_matches_last_segment_exactly() {
        assert!(branch_matches("agent/fix-foo", "fix-foo"));
        assert!(branch_matches("feature/agent/fix-foo", "fix-foo"));
        assert!(branch_matches("fix-foo", "fix-foo"));

        assert!(!branch_matches("agent/Fix-Foo", "fix-foo"));
        assert!(!branch_matches("agent/fix-foo", "FIX-FOO"));

        assert!(!branch_matches("fix-foo/bar", "fix-foo"));
        assert!(!branch_matches("agent/fix-foo2", "fix-foo"));
        assert!(!branch_matches("agent/", "fix-foo"));
    }

    #[test]
    fn close_outcome_follows_state() {
        assert_eq!(close_outcome(PullState::Merged), Some(Outcome::Merged));
        assert_eq!(close_outcome(PullState::Closed), Some(Outcome::Closed));
        assert_eq!(close_outcome(PullState::Open), None);
    }
}

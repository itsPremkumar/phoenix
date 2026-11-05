//! PR claim/observe rules (plan §5.B B7) and the PR-side inputs to the B1
//! artifact-close rule.
//!
//! A ticket "follows the PR(s) bound to it" (plan §5.B B1); whether a PR is
//! bound to a ticket is decided here, by code, from a snapshot of the PR
//! ([`PullRef`]) and of the ticket's binding facts ([`TicketBranchRef`]) —
//! never by the model. The rules, in evaluation order:
//!
//! 1. **Origin rule** — the PR *is* the ticket's origin PR
//!    ([`claim_decision`]'s `origin_pr_number` matches). Checked first and
//!    unconditionally: the origin PR may be authored by anyone, because a
//!    ticket can grow out of a person's PR.
//! 2. **Agent-branch rule** — the PR is agent-authored
//!    ([`PullRef::is_agent_authored`], author equals the ticket's agent
//!    login, head repo equals the deployment repo) *and* its head branch's
//!    last `/` segment equals the ticket's short name (plan B3 names
//!    branches `agent/<ticket-short-name>`, so both `agent/<short-name>` and
//!    deeper nesting such as `feature/agent/<short-name>` match).
//!
//! One PR binds to at most one open ticket (plan B7); this module answers
//! the per-ticket question only — the caller enforces exclusivity across
//! open tickets.
//!
//! When neither rule claims the PR, [`claim_decision`] explains why with the
//! most specific reason available (precedence documented on
//! [`NotOwnerReason`]). Reconciliation is then trivial: [`close_outcome`]
//! maps a polled PR state to the B1 outcome it drives (`merged`/`closed`),
//! or returns `None` while the PR is open — a reopened PR returns to
//! [`PullState::Open`], which is exactly the plan's "reopened → re-bind".

use crate::stage::Outcome;
use serde::{Deserialize, Serialize};

/// A PR's lifecycle state, as polled from GitHub (plan B7 "reconcile polled
/// PR state").
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    /// The PR is open (or was reopened — plan B7: "reopened → re-bind").
    #[default]
    Open,
    /// The PR was closed without merging.
    Closed,
    /// The PR was merged.
    Merged,
}

/// A snapshot of one pull request, assembled by the source plugin from
/// GitHub data. Pure data: no I/O happens here.
///
/// Every field carries a serde default so partial or historical JSON stays
/// readable (repo rule in `AGENTS.md`); real producers always set them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PullRef {
    /// The PR number in its repository.
    #[serde(default)]
    pub number: u64,
    /// The PR's head branch name (e.g. `agent/fix-foo`).
    #[serde(default)]
    pub head_branch: String,
    /// The repository the head branch lives in (`owner/name`). A fork's head
    /// repo differs from the deployment repo.
    #[serde(default)]
    pub head_repo: String,
    /// The PR author's login.
    #[serde(default)]
    pub author: String,
    /// The source's attestation that the author actor is the agent identity
    /// (its bot/app account) — stronger than a login string match alone.
    /// Part of the agent-authored test in the agent-branch rule.
    #[serde(default)]
    pub is_agent_authored: bool,
    /// Current lifecycle state.
    #[serde(default)]
    pub state: PullState,
}

/// The binding facts a ticket carries about its branch and agent identity,
/// assembled by the caller from the ticket record (plan B3: branches are
/// named `agent/<ticket-short-name>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TicketBranchRef {
    /// The ticket's short name — the branch path segment that names it.
    #[serde(default)]
    pub ticket_short_name: String,
    /// The agent login the ticket's worker pushes as.
    #[serde(default)]
    pub agent_login: String,
    /// The repo the agent pushes to (`owner/name`).
    #[serde(default)]
    pub deployment_repo: String,
}

/// Why a PR was not claimed by a ticket.
///
/// Precedence when neither claim rule matched (first match wins):
///
/// 1. The ticket has a known origin PR → [`NotOwnerReason::DifferentOriginTicket`]:
///    this PR is not that origin and also failed the agent-branch rule, so
///    it is presumed to originate from somewhere else entirely.
/// 2. The PR is not the ticket agent's attested authorship →
///    [`NotOwnerReason::ForeignAuthor`] (a stranger's or another bot's PR).
/// 3. Otherwise the author *is* the agent, but the head repo or branch does
///    not name this ticket → [`NotOwnerReason::ForeignBranch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotOwnerReason {
    /// The ticket tracks a known origin PR and this is a different PR that
    /// also failed the agent-branch rule: whatever this PR belongs to, it is
    /// not this ticket.
    DifferentOriginTicket,
    /// No origin to compare against, and the PR was not authored by the
    /// ticket's agent identity.
    ForeignAuthor,
    /// The PR was authored by the ticket's agent identity, but its head repo
    /// or head branch does not name this ticket.
    ForeignBranch,
}

/// The claim verdict for one PR against one ticket (plan B7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimDecision {
    /// Origin rule: the PR is the ticket's origin PR.
    OriginPull,
    /// Agent-branch rule: an agent-authored PR whose head branch names the
    /// ticket.
    AgentPullOnTicketBranch,
    /// Neither rule claims the PR; `reason` explains why.
    NotOwner {
        /// The most specific rejection reason available.
        reason: NotOwnerReason,
    },
}

/// Whether a branch name "names" a ticket: its **last `/` segment** must
/// equal the ticket's short name.
///
/// The comparison is **exact** — deliberately *not* case-insensitive (plan
/// B7 says "equals", GitHub branch names are case-sensitive, and a
/// case-folded match could bind two distinct tickets whose short names
/// differ only by case). A branch with no `/` compares whole; an empty short
/// name therefore only matches a branch with an empty final segment, which
/// callers must never produce.
pub fn branch_matches(branch: &str, ticket_short_name: &str) -> bool {
    let last = match branch.rsplit_once('/') {
        Some((_, last)) => last,
        None => branch,
    };
    last == ticket_short_name
}

/// Decide whether `pull` belongs to `ticket` (plan §5.B B7 claim rules).
///
/// Evaluation order:
///
/// 1. **Origin rule** — `origin_pr_number == Some(pull.number)` →
///    [`ClaimDecision::OriginPull`]. Checked first; the origin PR may be
///    human-authored and on any branch.
/// 2. **Agent-branch rule** — the PR is agent-authored
///    (`is_agent_authored` and `author == agent_login` and
///    `head_repo == deployment_repo`) and [`branch_matches`] the ticket's
///    short name → [`ClaimDecision::AgentPullOnTicketBranch`]. A follow-up
///    PR for the same ticket claims here even when the ticket also has a
///    different origin PR.
/// 3. Otherwise [`ClaimDecision::NotOwner`] with the most specific reason
///    available (see [`NotOwnerReason`] for the precedence).
pub fn claim_decision(
    pull: &PullRef,
    ticket: &TicketBranchRef,
    origin_pr_number: Option<u64>,
) -> ClaimDecision {
    // Rule 1 — origin: the PR is the ticket's own origin PR. Unconditional:
    // the origin PR may be human-authored.
    if origin_pr_number == Some(pull.number) {
        return ClaimDecision::OriginPull;
    }
    // Rule 2 — agent-branch: the ticket's agent pushed this PR from the
    // deployment repo onto a branch whose last segment names the ticket.
    if pull.is_agent_authored
        && pull.author == ticket.agent_login
        && pull.head_repo == ticket.deployment_repo
        && branch_matches(&pull.head_branch, &ticket.ticket_short_name)
    {
        return ClaimDecision::AgentPullOnTicketBranch;
    }
    // Not an owner. Explain with the most specific reason available: a
    // known-but-different origin PR beats authorship, authorship beats the
    // head mismatch (see `NotOwnerReason`).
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

/// Map a polled PR state to the terminal outcome it drives under the B1
/// artifact-close rule ("a ticket is done when its artifacts close").
///
/// * [`PullState::Merged`] → `Some(Outcome::Merged)`.
/// * [`PullState::Closed`] → `Some(Outcome::Closed)`.
/// * [`PullState::Open`] → `None`: nothing is terminal; the caller keeps the
///   PR bound and observing — and a PR that reopens after a closed poll
///   returns here, which re-binds it (plan B7 "reopened → re-bind").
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

    /// The ticket under test: short name `fix-foo`, agent login
    /// `phoenix-agent`, deployment repo `acme/deployment`.
    fn ticket() -> TicketBranchRef {
        TicketBranchRef {
            ticket_short_name: "fix-foo".into(),
            agent_login: "phoenix-agent".into(),
            deployment_repo: "acme/deployment".into(),
        }
    }

    /// An agent-authored PR for the deployment repo on `branch`.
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

    /// Every field carries a serde default; a missing state reads as `Open`.
    #[test]
    fn pull_ref_deserializes_with_defaults() {
        let pull: PullRef = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(pull, PullRef::default());
        assert_eq!(pull.number, 0);
        assert_eq!(pull.state, PullState::Open);
        assert!(!pull.is_agent_authored);

        let partial: PullRef =
            serde_json::from_value(serde_json::json!({ "number": 7, "state": "merged" }))
                .unwrap();
        assert_eq!(partial.number, 7);
        assert_eq!(partial.state, PullState::Merged);
        assert_eq!(partial.head_branch, "", "missing fields default");
    }

    /// Rule 1: the origin PR claims regardless of authorship, branch, or
    /// repo — a ticket may grow out of a person's PR.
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

    /// Rule 2: the agent's PR claims when the branch's last segment names
    /// the ticket — whatever prefix precedes it.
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

    /// Rule 2 does not require the PR to be the origin PR: a follow-up PR
    /// the agent opened for the same ticket claims even when the ticket
    /// already tracks origin PR #7.
    #[test]
    fn agent_second_pr_claims_even_when_origin_is_known() {
        let t = ticket();
        assert_eq!(
            claim_decision(&agent_pr("agent/fix-foo", PullState::Open), &t, Some(7)),
            ClaimDecision::AgentPullOnTicketBranch
        );
    }

    /// A stranger's PR with no origin to compare against is a foreign author.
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

    /// The agent's authorship alone is not enough: the head repo and the
    /// branch must name the ticket, and the attestation flag must hold.
    #[test]
    fn foreign_branch_and_head_repo_are_rejected() {
        let t = ticket();

        // Wrong branch.
        let pull = agent_pr("agent/fix-bar", PullState::Open);
        assert_eq!(
            claim_decision(&pull, &t, None),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::ForeignBranch
            }
        );

        // Right branch, but pushed from a fork (foreign head repo).
        let mut pull = agent_pr("agent/fix-foo", PullState::Open);
        pull.head_repo = "stranger/deployment".into();
        assert_eq!(
            claim_decision(&pull, &t, None),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::ForeignBranch
            }
        );

        // Same login but no agent attestation.
        let mut unattested = agent_pr("agent/fix-foo", PullState::Open);
        unattested.is_agent_authored = false;
        assert_eq!(
            claim_decision(&unattested, &t, None),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::ForeignAuthor
            }
        );
    }

    /// With a known origin PR, a PR that is neither that origin nor the
    /// agent's ticket-branch PR is explained as a different origin — even
    /// when the authorship would also be foreign (precedence on
    /// `NotOwnerReason`).
    #[test]
    fn different_origin_ticket_beats_author_reasons() {
        let t = ticket();

        // Agent-authored but wrong branch, and the ticket has origin PR #7.
        let pull = agent_pr("agent/fix-bar", PullState::Open);
        assert_eq!(
            claim_decision(&pull, &t, Some(7)),
            ClaimDecision::NotOwner {
                reason: NotOwnerReason::DifferentOriginTicket
            }
        );

        // Stranger-authored with a known origin PR.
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

    /// Last-segment matching is exact: no case folding, and only the final
    /// segment counts.
    #[test]
    fn branch_matches_last_segment_exactly() {
        assert!(branch_matches("agent/fix-foo", "fix-foo"));
        assert!(branch_matches("feature/agent/fix-foo", "fix-foo"));
        assert!(branch_matches("fix-foo", "fix-foo"));

        // Exact match only — no case-insensitive comparison.
        assert!(!branch_matches("agent/Fix-Foo", "fix-foo"));
        assert!(!branch_matches("agent/fix-foo", "FIX-FOO"));

        // Only the last segment counts.
        assert!(!branch_matches("fix-foo/bar", "fix-foo"));
        assert!(!branch_matches("agent/fix-foo2", "fix-foo"));
        assert!(!branch_matches("agent/", "fix-foo"));
    }

    /// Polled PR state drives the B1 outcomes: merged and closed are
    /// terminal, open (or reopened) is not.
    #[test]
    fn close_outcome_follows_state() {
        assert_eq!(close_outcome(PullState::Merged), Some(Outcome::Merged));
        assert_eq!(close_outcome(PullState::Closed), Some(Outcome::Closed));
        assert_eq!(close_outcome(PullState::Open), None);
    }
}

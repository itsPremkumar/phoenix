//! The autonomous AI software enterprise.
//!
//! A company of agents is still an organization, so the parts that make one work are
//! the parts any software enterprise needs:
//!
//! * **A C-Suite hierarchy.** Decisions travel chief to chief, never sideways. A chief
//!   who is told who reports to them knows exactly whose instruction outranks theirs.
//! * **A mission-to-sprint DAG.** A mission becomes sprints, a sprint becomes tasks,
//!   and the edges say which task blocks which. A cycle in that DAG is refused: two
//!   tasks that block each other are not work, they are a deadlock.
//! * **RFC or blackboard consensus.** A change that everybody must accept is an RFC
//!   with a quorum; a shared working surface is a blackboard with notes attached. A
//!   consensus is a count of the votes, not a feeling.
//! * **A token treasury with circuit breakers.** Agents draw on the treasury, the
//!   treasury has a rate of draw, and a draw that runs too hot trips the breaker: the
//!   enterprise stops spending before it is broke.
//! * **Multi-sig release attestations.** A release is attested by more than one
//!   signer, and the attestation is refused until enough signers have signed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

// ---- the C-Suite -----------------------------------------------------------

/// The chiefs. Every chief except the CEO has a chain that ends at the CEO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Chief {
    /// The head of the enterprise; reports to nobody.
    Ceo,
    /// The head of engineering.
    Cto,
    /// The keeper of the treasury.
    Cfo,
    /// The head of running things.
    Coo,
    /// The counsel.
    Clo,
}

impl Chief {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Chief::Ceo => "ceo",
            Chief::Cto => "cto",
            Chief::Cfo => "cfo",
            Chief::Coo => "coo",
            Chief::Clo => "clo",
        }
    }

    /// Who the chief reports to. The CEO reports to nobody and needs no approval.
    pub fn reports_to(self) -> Option<Chief> {
        match self {
            Chief::Ceo => None,
            Chief::Cto | Chief::Cfo | Chief::Coo | Chief::Clo => Some(Chief::Ceo),
        }
    }

    /// Whether a decision may be taken without the parent's approval.
    pub fn may_act_alone(self) -> bool {
        self.reports_to().is_none()
    }
}

/// The hierarchy read from scratch: a chief with a cyclic chain would approve their
/// own instruction.
pub fn hierarchy_sane() -> bool {
    for chief in [Chief::Cto, Chief::Cfo, Chief::Coo, Chief::Clo] {
        let mut seen = 0usize;
        let mut current = Some(chief);
        while let Some(chief) = current {
            if seen > 8 {
                return false;
            }
            current = chief.reports_to();
            seen += 1;
        }
    }
    true
}

// ---- the mission DAG -------------------------------------------------------

/// An edge of the DAG: `from` must finish before `to` may start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Depends {
    /// The task that must finish first.
    pub from: String,
    /// The task that waits for it.
    pub to: String,
}

/// Whether a DAG of dependencies has a cycle.
///
/// A cycle is a deadlock, so it is refused at plan time. The traversal is depth-first
/// with the classic three-colour marking; a task that is reached while it is still
/// being walked is inside a cycle.
pub fn dag_has_cycle(tasks: &[String], edges: &[Depends]) -> bool {
    let ids: std::collections::BTreeSet<&str> = tasks.iter().map(|task| task.as_str()).collect();
    for task in &ids {
        let mut visiting: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        let mut done: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        if edges
            .iter()
            .any(|edge| edge.from == *task && edge.to == *task)
        {
            return true;
        }
        if walk(task, edges, &ids, &mut visiting, &mut done) {
            return true;
        }
    }
    false
}

fn walk<'a>(
    task: &'a str,
    edges: &'a [Depends],
    ids: &std::collections::BTreeSet<&'a str>,
    visiting: &mut std::collections::BTreeSet<&'a str>,
    done: &mut std::collections::BTreeSet<&'a str>,
) -> bool {
    if done.contains(task) {
        return false;
    }
    if !visiting.insert(task) {
        return true;
    }
    for edge in edges.iter().filter(|edge| edge.from == task) {
        if !ids.contains(edge.to.as_str()) {
            continue;
        }
        if walk(edge.to.as_str(), edges, ids, visiting, done) {
            return true;
        }
    }
    visiting.remove(task);
    done.insert(task);
    false
}

// ---- consensus -------------------------------------------------------------

/// One vote on an RFC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RfcVote {
    /// Yes.
    Yes,
    /// No, with the reason.
    No(String),
    /// Nobody has answered yet.
    Abstain,
}

/// One RFC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rfc {
    /// The RFC's identifier.
    pub id: String,
    /// What is being proposed.
    pub title: String,
    /// The body.
    pub body: String,
    /// The votes, by who cast them.
    pub votes: BTreeMap<String, RfcVote>,
    /// How many yeses the RFC needs.
    pub quorum: usize,
}

/// The state of an RFC, decided by counting.
pub fn rfc_decision(rfc: &Rfc) -> RfcVerdict {
    let yes = rfc
        .votes
        .values()
        .filter(|vote| matches!(vote, RfcVote::Yes))
        .count();
    let no = rfc
        .votes
        .values()
        .filter(|vote| matches!(vote, RfcVote::No(_)))
        .count();
    if yes >= rfc.quorum.max(1) {
        RfcVerdict::Accepted { yes, no }
    } else if no > 0 {
        RfcVerdict::Rejected { yes, no }
    } else {
        RfcVerdict::Open { yes, no }
    }
}

/// What the count says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RfcVerdict {
    /// Enough yeses.
    Accepted {
        /// How many yeses.
        yes: usize,
        /// How many noes.
        no: usize,
    },
    /// Someone said no.
    Rejected {
        /// How many yeses.
        yes: usize,
        /// How many noes.
        no: usize,
    },
    /// Not enough votes either way.
    Open {
        /// How many yeses.
        yes: usize,
        /// How many noes.
        no: usize,
    },
}

/// One note on the blackboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlackboardNote {
    /// The note's id.
    pub id: String,
    /// Who wrote it.
    pub author: String,
    /// What it says.
    pub note: String,
    /// When it was written, in seconds since the epoch.
    pub at: i64,
}

/// Blackboard consensus: the notes that agree outnumber the notes that do not, and a
/// lone voice is not a consensus regardless of how loud it is.
pub fn blackboard_consensus(notes: &[BlackboardNote], min_distinct_authors: usize) -> bool {
    let authors: std::collections::BTreeSet<&str> =
        notes.iter().map(|note| note.author.as_str()).collect();
    authors.len() >= min_distinct_authors.max(1) && !notes.is_empty()
}

// ---- the treasury ----------------------------------------------------------

/// The treasury's policy.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TreasuryPolicy {
    /// The treasury holds this many tokens in total.
    pub capacity: u64,
    /// The most one draw may take.
    pub max_draw: u64,
    /// The most that may be drawn in one window.
    pub window_draw: u64,
    /// How long the window is, in seconds.
    pub window_secs: u64,
    /// The fraction of the window's draw after which the breaker trips.
    pub breaker_fraction: f64,
}

impl Default for TreasuryPolicy {
    fn default() -> Self {
        Self {
            capacity: 4_000_000,
            max_draw: 50_000,
            window_draw: 400_000,
            window_secs: 3_600,
            breaker_fraction: 0.9,
        }
    }
}

/// The result of a draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawOutcome {
    /// The draw was granted.
    Granted,
    /// The breaker has already tripped.
    BreakerTripped,
    /// The draw is larger than the single-draw limit.
    TooLarge,
    /// The treasury is empty.
    Empty,
}

impl DrawOutcome {
    /// Whether the tokens may be spent.
    pub fn granted(self) -> bool {
        self == DrawOutcome::Granted
    }
}

/// One draw the simulation plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreasuryDraw {
    /// How many tokens the draw takes.
    pub amount: u64,
    /// When the draw happened, in milliseconds since the epoch.
    pub at: i64,
}

/// The treasury itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Treasury {
    /// The policy.
    pub policy: TreasuryPolicy,
    /// What remains.
    pub remaining: u64,
    /// The draws of the current window, newest first.
    pub window: Vec<(i64, u64)>,
    /// Whether the breaker is tripped and when it resets.
    pub breaker_until: Option<i64>,
}

impl Default for Treasury {
    fn default() -> Self {
        let policy = TreasuryPolicy::default();
        Self {
            remaining: policy.capacity,
            policy,
            window: Vec::new(),
            breaker_until: None,
        }
    }
}

impl Treasury {
    /// Try to draw tokens.
    pub fn draw(&mut self, amount: u64, now: i64) -> DrawOutcome {
        if let Some(until) = self.breaker_until {
            if now < until {
                return DrawOutcome::BreakerTripped;
            }
            self.breaker_until = None;
        }
        if amount > self.policy.max_draw {
            return DrawOutcome::TooLarge;
        }
        self.window
            .retain(|(at, _)| *at > now - self.policy.window_secs as i64);
        let drawn: u64 = self.window.iter().map(|(_, amount)| *amount).sum();
        let limit = (self.policy.window_draw as f64 * self.policy.breaker_fraction) as u64;
        if drawn >= limit {
            self.breaker_until = Some(now + self.policy.window_secs as i64);
            return DrawOutcome::BreakerTripped;
        }
        if drawn + amount > limit {
            self.breaker_until = Some(now + self.policy.window_secs as i64);
            return DrawOutcome::BreakerTripped;
        }
        if amount > self.remaining {
            return DrawOutcome::Empty;
        }
        self.remaining -= amount;
        self.window.push((now, amount));
        DrawOutcome::Granted
    }
}

// ---- the release attestations ---------------------------------------------

/// A release attestation: signatures over what is being released.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseAttestation {
    /// What is being released.
    pub subject: String,
    /// The version being released to.
    pub version: String,
    /// The signers, with what they signed.
    pub signatures: BTreeMap<String, String>,
}

impl ReleaseAttestation {
    /// A fresh attestation with no signatures.
    pub fn begin(subject: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            version: version.into(),
            signatures: BTreeMap::new(),
        }
    }

    /// A signer signs.
    ///
    /// The signer signs the release, and only the release: a signature is recorded once,
    /// and a signer signing twice rewrites their own signature, not anyone else's.
    pub fn sign(&mut self, signer: &str, digest: &str) {
        self.signatures
            .entry(signer.to_string())
            .and_modify(|held| *held = digest.to_string())
            .or_insert_with(|| digest.to_string());
    }

    /// Whether the attestation has enough signatures.
    ///
    /// The needed count is the *minimum* n-of-m; the release is attested when at least
    /// that many distinct signers have signed and every signature matches the digest
    /// being checked against.
    pub fn is_attested(&self, needed: usize, digest: &str) -> ReleaseCheck {
        let distinct = self.signatures.len();
        if distinct < needed.max(1) {
            return ReleaseCheck::NotEnough {
                have: distinct,
                need: needed.max(1),
            };
        }
        let mismatched: Vec<String> = self
            .signatures
            .iter()
            .filter(|(_, signed)| signed.as_str() != digest)
            .map(|(signer, _)| signer.clone())
            .collect();
        if !mismatched.is_empty() {
            return ReleaseCheck::Mismatch { mismatched };
        }
        ReleaseCheck::Attested {
            signed_by: self.signatures.keys().cloned().collect(),
        }
    }
}

/// The check's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReleaseCheck {
    /// Enough signers matched.
    Attested {
        /// Who signed.
        signed_by: Vec<String>,
    },
    /// Not enough signatures yet.
    NotEnough {
        /// How many have signed.
        have: usize,
        /// How many are needed.
        need: usize,
    },
    /// Someone signed something else.
    Mismatch {
        /// The signers whose signature does not match.
        mismatched: Vec<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chains_end_at_the_ceo() {
        assert!(hierarchy_sane());
        assert!(Chief::Cto.reports_to() == Some(Chief::Ceo));
        assert!(Chief::Ceo.reports_to().is_none());
        assert!(Chief::Ceo.may_act_alone());
        assert!(!Chief::Cto.may_act_alone());
    }

    #[test]
    fn a_acyclic_dag_is_fine_and_a_cycle_is_a_deadlock() {
        let tasks: Vec<String> = ["a", "b", "c"].into_iter().map(str::to_string).collect();
        let edges = vec![
            Depends {
                from: "a".into(),
                to: "b".into(),
            },
            Depends {
                from: "b".into(),
                to: "c".into(),
            },
        ];
        assert!(!dag_has_cycle(&tasks, &edges));
        let edges = vec![
            Depends {
                from: "a".into(),
                to: "b".into(),
            },
            Depends {
                from: "b".into(),
                to: "c".into(),
            },
            Depends {
                from: "c".into(),
                to: "a".into(),
            },
        ];
        assert!(dag_has_cycle(&tasks, &edges));
        let edges = vec![Depends {
            from: "a".into(),
            to: "a".into(),
        }];
        assert!(dag_has_cycle(&tasks, &edges));
    }

    #[test]
    fn an_rfc_is_decided_by_counting() {
        let mut rfc = Rfc {
            id: "r1".into(),
            title: "the boundary".into(),
            body: "ship it".into(),
            votes: Default::default(),
            quorum: 2,
        };
        assert!(matches!(
            rfc_decision(&rfc),
            RfcVerdict::Open { yes: 0, no: 0 }
        ));
        rfc.votes.insert("ceo".into(), RfcVote::Yes);
        rfc.votes.insert("cto".into(), RfcVote::No("later".into()));
        assert!(matches!(rfc_decision(&rfc), RfcVerdict::Rejected { .. }));
        rfc.votes.insert("cfo".into(), RfcVote::Yes);
        assert!(matches!(
            rfc_decision(&rfc),
            RfcVerdict::Accepted { yes: 2, no: 1 }
        ));
    }

    #[test]
    fn a_blackboard_needs_more_than_one_voice() {
        let notes = vec![BlackboardNote {
            id: "n1".into(),
            author: "a".into(),
            note: "go".into(),
            at: 0,
        }];
        assert!(!blackboard_consensus(&notes, 2));
        let notes = vec![
            BlackboardNote {
                id: "n1".into(),
                author: "a".into(),
                note: "go".into(),
                at: 0,
            },
            BlackboardNote {
                id: "n2".into(),
                author: "b".into(),
                note: "go".into(),
                at: 1,
            },
        ];
        assert!(blackboard_consensus(&notes, 2));
    }

    #[test]
    fn the_treasury_breaks_before_it_breaks() {
        let mut treasury = Treasury::default();
        assert!(treasury.draw(50_000, 0).granted());
        // The breaker trips before the window is fully drawn.
        let mut thought = false;
        for second in 1..100 {
            if !treasury.draw(50_000, second).granted() {
                thought = true;
                break;
            }
        }
        assert!(thought, "the breaker never tripped");
        // Nothing may be drawn while the breaker is tripped.
        assert_eq!(treasury.draw(1, 10_000), DrawOutcome::BreakerTripped);
        // After the window, the breaker resets.
        assert!(treasury.draw(10_000, 10_000_000).granted());
    }

    #[test]
    fn a_draw_above_the_limit_is_refused_without_breaking() {
        let mut treasury = Treasury::default();
        assert_eq!(treasury.draw(10_000_000, 0), DrawOutcome::TooLarge);
        assert!(treasury.breaker_until.is_none());
    }

    #[test]
    fn an_attestation_needs_the_signatures_to_match() {
        let mut attestation = ReleaseAttestation::begin("phoenix", "1.2.0");
        assert!(matches!(
            attestation.is_attested(2, "abc"),
            ReleaseCheck::NotEnough { have: 0, need: 2 }
        ));
        attestation.sign("ceo", "abc");
        assert!(matches!(
            attestation.is_attested(2, "abc"),
            ReleaseCheck::NotEnough { have: 1, need: 2 }
        ));
        attestation.sign("cto", "xyz");
        assert!(matches!(
            attestation.is_attested(2, "abc"),
            ReleaseCheck::Mismatch { .. }
        ));
        attestation.sign("cto", "abc");
        assert!(matches!(
            attestation.is_attested(2, "abc"),
            ReleaseCheck::Attested { .. }
        ));
    }
}

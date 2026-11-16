use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Chief {
    Ceo,
    Cto,
    Cfo,
    Coo,
    Clo,
}

impl Chief {
    pub fn as_str(self) -> &'static str {
        match self {
            Chief::Ceo => "ceo",
            Chief::Cto => "cto",
            Chief::Cfo => "cfo",
            Chief::Coo => "coo",
            Chief::Clo => "clo",
        }
    }

    pub fn reports_to(self) -> Option<Chief> {
        match self {
            Chief::Ceo => None,
            Chief::Cto | Chief::Cfo | Chief::Coo | Chief::Clo => Some(Chief::Ceo),
        }
    }

    pub fn may_act_alone(self) -> bool {
        self.reports_to().is_none()
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Depends {
    pub from: String,
    pub to: String,
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RfcVote {
    Yes,
    No(String),
    Abstain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rfc {
    pub id: String,
    pub title: String,
    pub body: String,
    pub votes: BTreeMap<String, RfcVote>,
    pub quorum: usize,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RfcVerdict {
    Accepted {
        yes: usize,
        no: usize,
    },
    Rejected {
        yes: usize,
        no: usize,
    },
    Open {
        yes: usize,
        no: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlackboardNote {
    pub id: String,
    pub author: String,
    pub note: String,
    pub at: i64,
}

pub fn blackboard_consensus(notes: &[BlackboardNote], min_distinct_authors: usize) -> bool {
    let authors: std::collections::BTreeSet<&str> =
        notes.iter().map(|note| note.author.as_str()).collect();
    authors.len() >= min_distinct_authors.max(1) && !notes.is_empty()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TreasuryPolicy {
    pub capacity: u64,
    pub max_draw: u64,
    pub window_draw: u64,
    pub window_secs: u64,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawOutcome {
    Granted,
    BreakerTripped,
    TooLarge,
    Empty,
}

impl DrawOutcome {
    pub fn granted(self) -> bool {
        self == DrawOutcome::Granted
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreasuryDraw {
    pub amount: u64,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Treasury {
    pub policy: TreasuryPolicy,
    pub remaining: u64,
    pub window: Vec<(i64, u64)>,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseAttestation {
    pub subject: String,
    pub version: String,
    pub signatures: BTreeMap<String, String>,
}

impl ReleaseAttestation {
    pub fn begin(subject: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            version: version.into(),
            signatures: BTreeMap::new(),
        }
    }

    pub fn sign(&mut self, signer: &str, digest: &str) {
        self.signatures
            .entry(signer.to_string())
            .and_modify(|held| *held = digest.to_string())
            .or_insert_with(|| digest.to_string());
    }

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReleaseCheck {
    Attested {
        signed_by: Vec<String>,
    },
    NotEnough {
        have: usize,
        need: usize,
    },
    Mismatch {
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
        let mut thought = false;
        for second in 1..100 {
            if !treasury.draw(50_000, second).granted() {
                thought = true;
                break;
            }
        }
        assert!(thought, "the breaker never tripped");
        assert_eq!(treasury.draw(1, 3_000), DrawOutcome::BreakerTripped);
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

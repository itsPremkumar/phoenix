//! Team Policy, Admission Matrix, and Work Mandates.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The incoming interaction scope where a trigger was received.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionScope {
    NewIssue,
    NewPullRequest,
    Comment,
    DirectMessage,
    TopicChat,
    DefaultBranchCi,
}

/// The membership status of the event actor on the source platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenderMembership {
    AllowedMember,
    UnlistedPerson,
    KnownBot,
    UnknownBot,
}

/// How the event addressed the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressingMode {
    DirectMention,
    DirectMessage,
    Unaddressed,
}

/// The strength of an admitted trigger or mandate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionStrength {
    /// Explicit request from an authorized person.
    Explicit,
    /// Inferred candidate requiring assessment against policy rules.
    Inferred,
    /// Not admitted to begin new work.
    NotAdmitted,
}

/// Mode governing how inferred proactive candidates are handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptMode {
    /// Inferred candidates are ignored immediately without model assessment.
    Off,
    /// Inferred candidates are assessed; positive matches are recorded as "would accept" without acting.
    Observe,
    /// Inferred candidates matching active rules are automatically accepted into work tickets.
    Auto,
}

impl Default for AcceptMode {
    fn default() -> Self {
        Self::Observe
    }
}

/// A team rule authorizing autonomous proactive work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyRule {
    pub id: String,
    pub name: String,
    pub description: String,
    pub prompt_instruction: String,
    pub enabled: bool,
}

/// Immutable mandate granted to a Ticket upon admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mandate {
    pub policy_version: String,
    pub strength: AdmissionStrength,
    pub authorized_scope: String,
    pub matched_rule_ids: Vec<String>,
    pub requester_id: String,
    pub source_id: String,
}

/// An entry in the 3x3 admission matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatrixCellChoice {
    Explicit,
    Inferred,
    Ignore,
}

/// The deterministic Admission Matrix.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdmissionMatrix {
    /// (AdmissionScope, SenderMembership, AddressingMode) -> MatrixCellChoice
    pub table: BTreeMap<String, MatrixCellChoice>,
}

impl Default for AdmissionMatrix {
    fn default() -> Self {
        let mut table = BTreeMap::new();
        // Default policy:
        // Allowed member + Mention => Explicit
        table.insert("member:mention".into(), MatrixCellChoice::Explicit);
        // Allowed member + DirectMessage => Explicit
        table.insert("member:direct".into(), MatrixCellChoice::Explicit);
        // Allowed member + Unaddressed => Inferred (proactive observation)
        table.insert("member:unaddressed".into(), MatrixCellChoice::Inferred);

        // Unlisted person + Mention => Inferred (or Ignore)
        table.insert("unlisted:mention".into(), MatrixCellChoice::Inferred);
        // Unlisted person + DirectMessage => Inferred
        table.insert("unlisted:direct".into(), MatrixCellChoice::Inferred);
        // Unlisted person + Unaddressed => Ignore
        table.insert("unlisted:unaddressed".into(), MatrixCellChoice::Ignore);

        Self { table }
    }
}

impl AdmissionMatrix {
    pub fn evaluate(
        &self,
        membership: SenderMembership,
        addressing: AddressingMode,
    ) -> MatrixCellChoice {
        let key = match (membership, addressing) {
            (SenderMembership::AllowedMember, AddressingMode::DirectMention) => "member:mention",
            (SenderMembership::AllowedMember, AddressingMode::DirectMessage) => "member:direct",
            (SenderMembership::AllowedMember, AddressingMode::Unaddressed) => "member:unaddressed",
            (SenderMembership::UnlistedPerson, AddressingMode::DirectMention) => "unlisted:mention",
            (SenderMembership::UnlistedPerson, AddressingMode::DirectMessage) => "unlisted:direct",
            (SenderMembership::UnlistedPerson, AddressingMode::Unaddressed) => {
                "unlisted:unaddressed"
            }
            (SenderMembership::KnownBot, AddressingMode::DirectMention) => "unlisted:mention",
            (SenderMembership::KnownBot, AddressingMode::DirectMessage) => "unlisted:direct",
            (SenderMembership::KnownBot, AddressingMode::Unaddressed) => "unlisted:unaddressed",
            (SenderMembership::UnknownBot, _) => return MatrixCellChoice::Ignore,
        };

        self.table
            .get(key)
            .copied()
            .unwrap_or(MatrixCellChoice::Ignore)
    }
}

/// Versioned team policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    pub version: String,
    pub accept_mode: AcceptMode,
    /// Per-rule override; omitted legacy policies retain their global mode.
    #[serde(default)]
    pub rule_modes: BTreeMap<String, AcceptMode>,
    pub rules: Vec<PolicyRule>,
    pub allowed_members: BTreeMap<String, BTreeSet<String>>, // source_id -> allowed usernames
    pub bot_whitelist: BTreeMap<String, BTreeSet<String>>,   // source_id -> bot names
    pub admission_matrix: AdmissionMatrix,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            version: "1.0.0".into(),
            accept_mode: AcceptMode::Observe,
            rule_modes: BTreeMap::new(),
            rules: vec![
                PolicyRule {
                    id: "ci-fix".into(),
                    name: "Auto-fix CI Flakes".into(),
                    description: "Investigate and fix test flakiness on main branch".into(),
                    prompt_instruction: "When default branch CI fails with known test flakiness, reproduce and patch.".into(),
                    enabled: true,
                },
                PolicyRule {
                    id: "sec-triage".into(),
                    name: "Security Triage".into(),
                    description: "Triage Dependabot security alerts and CVE notices".into(),
                    prompt_instruction: "Analyze Dependabot alerts, review patch release notes, and propose minimal version bumps.".into(),
                    enabled: true,
                },
            ],
            allowed_members: BTreeMap::new(),
            bot_whitelist: BTreeMap::new(),
            admission_matrix: AdmissionMatrix::default(),
        }
    }
}

impl Policy {
    pub fn mode_for_rule(&self, rule_id: &str) -> AcceptMode {
        self.rule_modes
            .get(rule_id)
            .copied()
            .unwrap_or(self.accept_mode)
    }

    /// Determines whether an actor is an allowed member on the given source.
    pub fn is_allowed_member(&self, source_id: &str, actor: &str) -> bool {
        self.allowed_members
            .get(source_id)
            .map(|set| set.contains(actor))
            .unwrap_or(false)
    }

    /// Determines whether an actor is a recognized whitelisted bot.
    pub fn is_whitelisted_bot(&self, source_id: &str, bot_name: &str) -> bool {
        self.bot_whitelist
            .get(source_id)
            .map(|set| set.contains(bot_name))
            .unwrap_or(false)
    }

    /// Evaluates incoming trigger strength through the deterministic gate.
    pub fn evaluate_gate(
        &self,
        source_id: &str,
        sender: &str,
        is_bot: bool,
        addressing: AddressingMode,
    ) -> AdmissionStrength {
        let membership = if is_bot {
            if self.is_whitelisted_bot(source_id, sender) {
                SenderMembership::KnownBot
            } else {
                SenderMembership::UnknownBot
            }
        } else if self.is_allowed_member(source_id, sender) {
            SenderMembership::AllowedMember
        } else {
            SenderMembership::UnlistedPerson
        };

        let choice = self.admission_matrix.evaluate(membership, addressing);
        if is_bot {
            return if membership == SenderMembership::KnownBot
                && choice != MatrixCellChoice::Ignore
                && self
                    .rules
                    .iter()
                    .any(|r| r.enabled && self.mode_for_rule(&r.id) != AcceptMode::Off)
            {
                AdmissionStrength::Inferred
            } else {
                AdmissionStrength::NotAdmitted
            };
        }
        match choice {
            MatrixCellChoice::Explicit => AdmissionStrength::Explicit,
            MatrixCellChoice::Inferred => {
                if self.accept_mode == AcceptMode::Off {
                    AdmissionStrength::NotAdmitted
                } else {
                    AdmissionStrength::Inferred
                }
            }
            MatrixCellChoice::Ignore => AdmissionStrength::NotAdmitted,
        }
    }
}

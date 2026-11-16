use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenderMembership {
    AllowedMember,
    UnlistedPerson,
    KnownBot,
    UnknownBot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressingMode {
    DirectMention,
    DirectMessage,
    Unaddressed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionStrength {
    Explicit,
    Inferred,
    NotAdmitted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptMode {
    Off,
    Observe,
    Auto,
}

impl Default for AcceptMode {
    fn default() -> Self {
        Self::Observe
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyRule {
    pub id: String,
    pub name: String,
    pub description: String,
    pub prompt_instruction: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mandate {
    pub policy_version: String,
    pub strength: AdmissionStrength,
    pub authorized_scope: String,
    pub matched_rule_ids: Vec<String>,
    pub requester_id: String,
    pub source_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatrixCellChoice {
    Explicit,
    Inferred,
    Ignore,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdmissionMatrix {
    pub table: BTreeMap<String, MatrixCellChoice>,
}

impl Default for AdmissionMatrix {
    fn default() -> Self {
        let mut table = BTreeMap::new();
        table.insert("member:mention".into(), MatrixCellChoice::Explicit);
        table.insert("member:direct".into(), MatrixCellChoice::Explicit);
        table.insert("member:unaddressed".into(), MatrixCellChoice::Inferred);

        table.insert("unlisted:mention".into(), MatrixCellChoice::Inferred);
        table.insert("unlisted:direct".into(), MatrixCellChoice::Inferred);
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    pub version: String,
    pub accept_mode: AcceptMode,
    #[serde(default)]
    pub rule_modes: BTreeMap<String, AcceptMode>,
    pub rules: Vec<PolicyRule>,
    pub allowed_members: BTreeMap<String, BTreeSet<String>>,
    pub bot_whitelist: BTreeMap<String, BTreeSet<String>>,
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

    pub fn is_allowed_member(&self, source_id: &str, actor: &str) -> bool {
        self.allowed_members
            .get(source_id)
            .map(|set| set.contains(actor))
            .unwrap_or(false)
    }

    pub fn is_whitelisted_bot(&self, source_id: &str, bot_name: &str) -> bool {
        self.bot_whitelist
            .get(source_id)
            .map(|set| set.contains(bot_name))
            .unwrap_or(false)
    }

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

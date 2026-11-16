use serde::{Deserialize, Serialize};
use std::fmt;

use crate::gate::{AdmissionCells, AdmissionRow, Cell};
use crate::mandate::{Mandate, Strength};

pub use crate::gate::Basis;

const VERSION_ALGEBRA: &str = "v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AcceptMode {
    Off,
    #[default]
    Observe,
    Auto,
}

impl AcceptMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Observe => "observe",
            Self::Auto => "auto",
        }
    }
}

impl fmt::Display for AcceptMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Rule {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub instruction: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub mode: AcceptMode,
}

impl Rule {
    pub fn is_active(&self, mode_active: bool) -> bool {
        match self.mode {
            AcceptMode::Off => false,
            AcceptMode::Observe => self.enabled,
            AcceptMode::Auto => self.enabled && mode_active,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct RuleSet {
    #[serde(default)]
    pub rules: Vec<Rule>,
}

impl RuleSet {
    pub fn enabled(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|rule| rule.enabled)
    }

    pub fn find(&self, id: &str) -> Option<&Rule> {
        self.rules.iter().find(|rule| rule.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct SourcePolicyPartDigest {
    #[serde(default)]
    pub source_id: String,
    #[serde(default)]
    pub allowed: Vec<String>,
    #[serde(default)]
    pub bots: Vec<String>,
    #[serde(default)]
    pub cells: AdmissionCells,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct PolicyVersion(pub String);

impl PolicyVersion {
    pub fn compute(rules: &RuleSet, parts: &[SourcePolicyPartDigest]) -> PolicyVersion {
        let mut material: Vec<String> = vec!["policy-version".into(), VERSION_ALGEBRA.into()];

        let mut sorted_rules: Vec<&Rule> = rules.rules.iter().collect();
        sorted_rules.sort_by(|a, b| a.id.cmp(&b.id));
        for rule in sorted_rules {
            material.push("rule".into());
            material.push(rule.id.clone());
            material.push(rule.name.clone());
            material.push(rule.instruction.clone());
            material.push(if rule.enabled { "1".into() } else { "0".into() });
            material.push(rule.mode.as_str().into());
        }

        let mut sorted_parts: Vec<&SourcePolicyPartDigest> = parts.iter().collect();
        sorted_parts.sort_by(|a, b| a.source_id.cmp(&b.source_id));
        for part in sorted_parts {
            material.push("part".into());
            material.push(part.source_id.clone());
            let mut allowed: Vec<&str> = part.allowed.iter().map(String::as_str).collect();
            allowed.sort_unstable();
            for sender in allowed {
                material.push("allowed".into());
                material.push(sender.into());
            }
            let mut bots: Vec<&str> = part.bots.iter().map(String::as_str).collect();
            bots.sort_unstable();
            for bot in bots {
                material.push("bot".into());
                material.push(bot.into());
            }
            for cell in [
                part.cells.listed_unaddressed,
                part.cells.unlisted_addressed,
                part.cells.unlisted_unaddressed,
            ] {
                material.push("cell".into());
                material.push(cell_tag(cell).into());
            }
        }

        let refs: Vec<&str> = material.iter().map(String::as_str).collect();
        PolicyVersion(crate::ids::key(&refs))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PolicyVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<PolicyVersion> for String {
    fn from(version: PolicyVersion) -> Self {
        version.0
    }
}

fn cell_tag(cell: Cell) -> &'static str {
    match cell {
        Cell::Explicit => "explicit",
        Cell::Inferred => "inferred",
        Cell::Ignore => "ignore",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct PolicySnapshot {
    #[serde(default)]
    pub version: PolicyVersion,
    #[serde(default)]
    pub rules: RuleSet,
    #[serde(default)]
    pub source_parts: Vec<SourcePolicyPartDigest>,
    #[serde(default)]
    pub paused: bool,
}

impl PolicySnapshot {
    pub fn seal(rules: RuleSet, source_parts: Vec<SourcePolicyPartDigest>, paused: bool) -> Self {
        let version = PolicyVersion::compute(&rules, &source_parts);
        Self {
            version,
            rules,
            source_parts,
            paused,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct MandateBasis {
    pub basis: Basis,
    #[serde(default)]
    pub observation: bool,
}

impl MandateBasis {
    pub fn new(basis: Basis, strength: Strength) -> Self {
        Self {
            basis,
            observation: strength == Strength::Inferred,
        }
    }
}

impl From<&Mandate> for MandateBasis {
    fn from(mandate: &Mandate) -> Self {
        Self::new(mandate.basis, mandate.strength)
    }
}

impl From<Basis> for MandateBasis {
    fn from(basis: Basis) -> Self {
        Self {
            basis,
            observation: false,
        }
    }
}

impl From<MandateBasis> for Basis {
    fn from(extended: MandateBasis) -> Self {
        extended.basis
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RevocationReason {
    #[default]
    SourceOff,
    ModeNotAuto,
    RuleDisabled,
    CellWeakened,
    BotUnlisted,
    SenderUnlisted,
}

impl RevocationReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SourceOff => "source_off",
            Self::ModeNotAuto => "mode_not_auto",
            Self::RuleDisabled => "rule_disabled",
            Self::CellWeakened => "cell_weakened",
            Self::BotUnlisted => "bot_unlisted",
            Self::SenderUnlisted => "sender_unlisted",
        }
    }
}

impl fmt::Display for RevocationReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Revalidation {
    #[default]
    Holds,
    Revoked {
        #[serde(default)]
        reason: RevocationReason,
    },
}

impl Revalidation {
    pub fn holds(&self) -> bool {
        matches!(self, Self::Holds)
    }

    pub fn reason(&self) -> Option<RevocationReason> {
        match self {
            Self::Holds => None,
            Self::Revoked { reason } => Some(*reason),
        }
    }
}

pub fn revalidate(
    mandate: &Mandate,
    current: &PolicySnapshot,
    source_still_listens: bool,
    sender_still_listed: bool,
    bot_still_listed: bool,
) -> Revalidation {
    let cells = current_cells_for_actor(current, &mandate.actor);
    revalidate_against(
        mandate,
        &current.rules,
        cells.as_ref(),
        source_still_listens,
        sender_still_listed,
        bot_still_listed,
    )
}

pub fn revalidate_in_source(
    mandate: &Mandate,
    rules: &RuleSet,
    cells: &AdmissionCells,
    source_still_listens: bool,
    sender_still_listed: bool,
    bot_still_listed: bool,
) -> Revalidation {
    revalidate_against(
        mandate,
        rules,
        Some(cells),
        source_still_listens,
        sender_still_listed,
        bot_still_listed,
    )
}

fn revalidate_against(
    mandate: &Mandate,
    rules: &RuleSet,
    cells: Option<&AdmissionCells>,
    source_still_listens: bool,
    sender_still_listed: bool,
    bot_still_listed: bool,
) -> Revalidation {
    if !source_still_listens {
        return Revalidation::Revoked {
            reason: RevocationReason::SourceOff,
        };
    }

    let provenance = MandateBasis::from(mandate);

    if !sender_still_listed && sender_listing_required(provenance.basis, mandate.strength) {
        return Revalidation::Revoked {
            reason: RevocationReason::SenderUnlisted,
        };
    }

    if provenance.basis == Basis::Bot && !bot_still_listed {
        return Revalidation::Revoked {
            reason: RevocationReason::BotUnlisted,
        };
    }

    if let Basis::Admission { row } = provenance.basis {
        if let Some(cells) = cells {
            if cell_rank_for(cells, row) < required_cell_rank(mandate.strength) {
                return Revalidation::Revoked {
                    reason: RevocationReason::CellWeakened,
                };
            }
        }
    }

    if provenance.observation {
        for rule_id in &mandate.rules {
            match rules.find(rule_id) {
                None => {
                    return Revalidation::Revoked {
                        reason: RevocationReason::RuleDisabled,
                    }
                }
                Some(rule) if !rule.enabled => {
                    return Revalidation::Revoked {
                        reason: RevocationReason::RuleDisabled,
                    }
                }
                Some(rule) if rule.mode != AcceptMode::Auto => {
                    return Revalidation::Revoked {
                        reason: RevocationReason::ModeNotAuto,
                    }
                }
                Some(_) => {}
            }
        }
    }

    Revalidation::Holds
}

fn sender_listing_required(basis: Basis, strength: Strength) -> bool {
    match basis {
        Basis::Addressed => true,
        Basis::FollowUp => strength == Strength::Explicit,
        Basis::Admission { row } => row == AdmissionRow::ListedUnaddressed,
        Basis::Bot => false,
    }
}

fn cell_rank(cell: Cell) -> u8 {
    match cell {
        Cell::Explicit => 2,
        Cell::Inferred => 1,
        Cell::Ignore => 0,
    }
}

fn cell_rank_for(cells: &AdmissionCells, row: AdmissionRow) -> u8 {
    match row {
        AdmissionRow::ListedUnaddressed => cell_rank(cells.listed_unaddressed),
        AdmissionRow::UnlistedAddressed => cell_rank(cells.unlisted_addressed),
        AdmissionRow::UnlistedUnaddressed => cell_rank(cells.unlisted_unaddressed),
    }
}

fn required_cell_rank(strength: Strength) -> u8 {
    match strength {
        Strength::Explicit => 2,
        Strength::Inferred => 1,
    }
}

fn current_cells_for_actor(snapshot: &PolicySnapshot, actor: &str) -> Option<AdmissionCells> {
    snapshot
        .source_parts
        .iter()
        .find(|part| {
            part.allowed.iter().any(|allowed| allowed == actor)
                || part.bots.iter().any(|bot| bot == actor)
        })
        .map(|part| part.cells)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: &str, mode: AcceptMode, enabled: bool) -> Rule {
        Rule {
            id: id.into(),
            name: format!("Rule {id}"),
            instruction: format!("do the work of {id}"),
            enabled,
            mode,
        }
    }

    fn part(
        source_id: &str,
        allowed: &[&str],
        bots: &[&str],
        cells: AdmissionCells,
    ) -> SourcePolicyPartDigest {
        SourcePolicyPartDigest {
            source_id: source_id.into(),
            allowed: allowed.iter().map(|a| (*a).into()).collect(),
            bots: bots.iter().map(|b| (*b).into()).collect(),
            cells,
        }
    }

    fn default_cells() -> AdmissionCells {
        AdmissionCells::default()
    }

    fn all_ignore_cells() -> AdmissionCells {
        AdmissionCells {
            listed_unaddressed: Cell::Ignore,
            unlisted_addressed: Cell::Ignore,
            unlisted_unaddressed: Cell::Ignore,
        }
    }

    fn upgraded_cells() -> AdmissionCells {
        AdmissionCells {
            listed_unaddressed: Cell::Explicit,
            unlisted_addressed: Cell::Explicit,
            unlisted_unaddressed: Cell::Ignore,
        }
    }

    fn base_snapshot() -> PolicySnapshot {
        PolicySnapshot::seal(
            RuleSet {
                rules: vec![
                    rule("r1", AcceptMode::Auto, true),
                    rule("r2", AcceptMode::Observe, true),
                    rule("r3", AcceptMode::Off, true),
                ],
            },
            vec![part("source-1", &["octocat"], &["ci-bot"], default_cells())],
            false,
        )
    }

    fn mandate(basis: Basis, strength: Strength, rules: &[&str]) -> Mandate {
        mandate_for("octocat", basis, strength, rules)
    }

    fn mandate_for(actor: &str, basis: Basis, strength: Strength, rules: &[&str]) -> Mandate {
        Mandate {
            version: "accept-time-version".into(),
            strength,
            basis,
            scope: "the ticket workdir".into(),
            rules: rules.iter().map(|r| (*r).to_string()).collect(),
            actor: actor.into(),
            capabilities: crate::mandate::Capabilities::default(),
        }
    }

    fn bot_mandate(rules: &[&str]) -> Mandate {
        mandate_for("ci-bot", Basis::Bot, Strength::Inferred, rules)
    }

    #[test]
    fn version_is_deterministic_for_the_same_inputs() {
        let rules = RuleSet {
            rules: vec![rule("r1", AcceptMode::Auto, true)],
        };
        let parts = vec![part("source-1", &["octocat"], &[], default_cells())];
        let first = PolicyVersion::compute(&rules, &parts);
        let second = PolicyVersion::compute(&rules, &parts);
        assert_eq!(first, second, "same inputs must produce the same version");
        assert_eq!(first.as_str().len(), 32, "ids::key renders 32 hex chars");
        assert!(first
            .as_str()
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn version_changes_when_policy_content_changes() {
        let rules = RuleSet {
            rules: vec![rule("r1", AcceptMode::Auto, true)],
        };
        let parts = vec![part("source-1", &["octocat"], &["ci-bot"], default_cells())];
        let base = PolicyVersion::compute(&rules, &parts);

        let mut text = rules.clone();
        text.rules[0].instruction = "do different work".into();
        assert_ne!(
            PolicyVersion::compute(&text, &parts),
            base,
            "rule text feeds the version"
        );
        let mut mode = rules.clone();
        mode.rules[0].mode = AcceptMode::Observe;
        assert_ne!(
            PolicyVersion::compute(&mode, &parts),
            base,
            "accept modes feed the version"
        );
        let mut enabled = rules.clone();
        enabled.rules[0].enabled = false;
        assert_ne!(PolicyVersion::compute(&enabled, &parts), base);
        let mut added = rules.clone();
        added.rules.push(rule("r2", AcceptMode::Auto, true));
        assert_ne!(PolicyVersion::compute(&added, &parts), base);
        let mut allowed = parts.clone();
        allowed[0].allowed.push("new-sender".into());
        assert_ne!(PolicyVersion::compute(&rules, &allowed), base);
        let mut bots = parts.clone();
        bots[0].bots.clear();
        assert_ne!(PolicyVersion::compute(&rules, &bots), base);
        let mut cells = parts.clone();
        cells[0].cells.unlisted_addressed = Cell::Explicit;
        assert_ne!(PolicyVersion::compute(&rules, &cells), base);
        let mut more_parts = parts.clone();
        more_parts.push(part("source-2", &[], &[], default_cells()));
        assert_ne!(PolicyVersion::compute(&rules, &more_parts), base);
    }

    #[test]
    fn version_ignores_authoring_order() {
        let rules_a = RuleSet {
            rules: vec![
                rule("r1", AcceptMode::Auto, true),
                rule("r2", AcceptMode::Observe, true),
            ],
        };
        let rules_b = RuleSet {
            rules: vec![
                rule("r2", AcceptMode::Observe, true),
                rule("r1", AcceptMode::Auto, true),
            ],
        };
        let parts_a = vec![
            part("s1", &["a", "b"], &["x"], default_cells()),
            part("s2", &[], &[], default_cells()),
        ];
        let parts_b = vec![
            part("s2", &[], &[], default_cells()),
            part("s1", &["b", "a"], &["x"], default_cells()),
        ];
        assert_eq!(
            PolicyVersion::compute(&rules_a, &parts_a),
            PolicyVersion::compute(&rules_b, &parts_b),
            "authoring order is not policy content"
        );
    }

    #[test]
    fn version_never_sees_model_or_router_state() {
        let plain: Rule = serde_json::from_value(serde_json::json!({
            "id": "r1", "name": "n", "instruction": "i", "enabled": true, "mode": "auto"
        }))
        .unwrap();
        let with_model_like_fields: Rule = serde_json::from_value(serde_json::json!({
            "id": "r1", "name": "n", "instruction": "i", "enabled": true, "mode": "auto",
            "model": "phoenix-router-x", "router_concurrency": 8
        }))
        .unwrap();
        let parts = vec![part("source-1", &["octocat"], &[], default_cells())];
        assert_eq!(
            PolicyVersion::compute(&RuleSet { rules: vec![plain] }, &parts),
            PolicyVersion::compute(
                &RuleSet {
                    rules: vec![with_model_like_fields]
                },
                &parts
            ),
            "model/router-like state must not feed the version"
        );
    }

    #[test]
    fn revalidation_matrix_is_pinned() {
        let base = base_snapshot();
        let holds = Revalidation::Holds;
        let revoked = |reason| Revalidation::Revoked { reason };
        let admission = |row| Basis::Admission { row };

        let cases: Vec<(
            &str,
            PolicySnapshot,
            Mandate,
            bool,
            bool,
            bool,
            Revalidation,
        )> = vec![
            (
                "source_off_revokes_everything",
                base.clone(),
                mandate(Basis::Addressed, Strength::Explicit, &[]),
                false,
                true,
                false,
                revoked(RevocationReason::SourceOff),
            ),
            (
                "explicit_addressed_listed_holds",
                base.clone(),
                mandate(Basis::Addressed, Strength::Explicit, &[]),
                true,
                true,
                false,
                holds,
            ),
            (
                "explicit_addressed_delisted_revokes",
                base.clone(),
                mandate(Basis::Addressed, Strength::Explicit, &[]),
                true,
                false,
                false,
                revoked(RevocationReason::SenderUnlisted),
            ),
            (
                "explicit_follow_up_listed_holds",
                base.clone(),
                mandate(Basis::FollowUp, Strength::Explicit, &[]),
                true,
                true,
                false,
                holds,
            ),
            (
                "explicit_follow_up_delisted_revokes",
                base.clone(),
                mandate(Basis::FollowUp, Strength::Explicit, &[]),
                true,
                false,
                false,
                revoked(RevocationReason::SenderUnlisted),
            ),
            (
                "inferred_follow_up_never_required_listing",
                base.clone(),
                mandate(Basis::FollowUp, Strength::Inferred, &["r1"]),
                true,
                false,
                false,
                holds,
            ),
            (
                "inferred_with_auto_rules_holds",
                base.clone(),
                mandate(Basis::FollowUp, Strength::Inferred, &["r1"]),
                true,
                true,
                false,
                holds,
            ),
            (
                "inferred_rule_in_observe_revokes",
                base.clone(),
                mandate(Basis::FollowUp, Strength::Inferred, &["r2"]),
                true,
                true,
                false,
                revoked(RevocationReason::ModeNotAuto),
            ),
            (
                "inferred_rule_in_off_revokes",
                base.clone(),
                mandate(Basis::FollowUp, Strength::Inferred, &["r3"]),
                true,
                true,
                false,
                revoked(RevocationReason::ModeNotAuto),
            ),
            (
                "inferred_rule_disabled_revokes",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r1", AcceptMode::Auto, false)],
                    },
                    vec![part("source-1", &["octocat"], &[], default_cells())],
                    false,
                ),
                mandate(Basis::FollowUp, Strength::Inferred, &["r1"]),
                true,
                true,
                false,
                revoked(RevocationReason::RuleDisabled),
            ),
            (
                "inferred_rule_removed_revokes",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r2", AcceptMode::Observe, true)],
                    },
                    vec![part("source-1", &["octocat"], &[], default_cells())],
                    false,
                ),
                mandate(Basis::FollowUp, Strength::Inferred, &["r1"]),
                true,
                true,
                false,
                revoked(RevocationReason::RuleDisabled),
            ),
            (
                "inferred_without_matched_rules_holds_vacuously",
                base.clone(),
                mandate(Basis::FollowUp, Strength::Inferred, &[]),
                true,
                true,
                false,
                holds,
            ),
            (
                "observation_admission_cell_weakened_revokes",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r1", AcceptMode::Auto, true)],
                    },
                    vec![part("source-1", &["octocat"], &[], all_ignore_cells())],
                    false,
                ),
                mandate(
                    admission(AdmissionRow::ListedUnaddressed),
                    Strength::Inferred,
                    &["r1"],
                ),
                true,
                true,
                false,
                revoked(RevocationReason::CellWeakened),
            ),
            (
                "observation_admission_cell_upgraded_holds",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r1", AcceptMode::Auto, true)],
                    },
                    vec![part("source-1", &["octocat"], &[], upgraded_cells())],
                    false,
                ),
                mandate(
                    admission(AdmissionRow::ListedUnaddressed),
                    Strength::Inferred,
                    &["r1"],
                ),
                true,
                true,
                false,
                holds,
            ),
            (
                "explicit_admission_cell_weakened_revokes",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r1", AcceptMode::Auto, true)],
                    },
                    vec![part("source-1", &["octocat"], &[], all_ignore_cells())],
                    false,
                ),
                mandate(
                    admission(AdmissionRow::ListedUnaddressed),
                    Strength::Explicit,
                    &[],
                ),
                true,
                true,
                false,
                revoked(RevocationReason::CellWeakened),
            ),
            (
                "explicit_admission_cell_still_explicit_holds",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r1", AcceptMode::Auto, true)],
                    },
                    vec![part("source-1", &["octocat"], &[], upgraded_cells())],
                    false,
                ),
                mandate(
                    admission(AdmissionRow::ListedUnaddressed),
                    Strength::Explicit,
                    &[],
                ),
                true,
                true,
                false,
                holds,
            ),
            (
                "bot_delisted_revokes",
                base.clone(),
                bot_mandate(&["r1"]),
                true,
                false,
                false,
                revoked(RevocationReason::BotUnlisted),
            ),
            (
                "bot_listed_with_auto_rules_holds",
                base.clone(),
                bot_mandate(&["r1"]),
                true,
                false,
                true,
                holds,
            ),
            (
                "bot_rule_in_observe_revokes",
                base.clone(),
                bot_mandate(&["r2"]),
                true,
                false,
                true,
                revoked(RevocationReason::ModeNotAuto),
            ),
            (
                "bot_rule_disabled_revokes",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r1", AcceptMode::Auto, false)],
                    },
                    vec![part("source-1", &["octocat"], &["ci-bot"], default_cells())],
                    false,
                ),
                bot_mandate(&["r1"]),
                true,
                false,
                true,
                revoked(RevocationReason::RuleDisabled),
            ),
            (
                "cells_come_from_the_actors_own_part",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r1", AcceptMode::Auto, true)],
                    },
                    vec![
                        part("source-1", &["someone-else"], &[], default_cells()),
                        part("source-2", &["octocat"], &[], all_ignore_cells()),
                    ],
                    false,
                ),
                mandate(
                    admission(AdmissionRow::ListedUnaddressed),
                    Strength::Inferred,
                    &["r1"],
                ),
                true,
                true,
                false,
                revoked(RevocationReason::CellWeakened),
            ),
            (
                "unlisted_actor_cell_check_is_best_effort_in_a_snapshot",
                base.clone(),
                mandate_for(
                    "stranger",
                    admission(AdmissionRow::UnlistedAddressed),
                    Strength::Explicit,
                    &[],
                ),
                true,
                false,
                false,
                holds,
            ),
            (
                "paused_policy_does_not_revoke_in_flight_work",
                PolicySnapshot {
                    paused: true,
                    ..base_snapshot()
                },
                mandate(Basis::Addressed, Strength::Explicit, &[]),
                true,
                true,
                false,
                holds,
            ),
        ];

        assert!(
            cases.len() >= 12,
            "the revalidation matrix must stay comprehensive"
        );
        for (name, snapshot, mandate, listens, listed, bot_listed, expected) in cases {
            assert_eq!(
                revalidate(&mandate, &snapshot, listens, listed, bot_listed),
                expected,
                "case `{name}` diverged"
            );
        }
    }

    #[test]
    fn revalidate_in_source_checks_cells_for_unlisted_actors() {
        let snapshot = base_snapshot();
        let stranger = mandate_for(
            "stranger",
            Basis::Admission {
                row: AdmissionRow::UnlistedAddressed,
            },
            Strength::Explicit,
            &[],
        );
        assert_eq!(
            revalidate(&stranger, &snapshot, true, false, false),
            Revalidation::Holds
        );
        assert_eq!(
            revalidate_in_source(
                &stranger,
                &snapshot.rules,
                &all_ignore_cells(),
                true,
                false,
                false
            ),
            Revalidation::Revoked {
                reason: RevocationReason::CellWeakened
            }
        );
        assert_eq!(
            revalidate_in_source(
                &stranger,
                &snapshot.rules,
                &upgraded_cells(),
                true,
                false,
                false
            ),
            Revalidation::Holds
        );
    }

    #[test]
    fn rule_activity_follows_the_accept_mode() {
        assert!(rule("r", AcceptMode::Auto, true).is_active(true));
        assert!(
            !rule("r", AcceptMode::Auto, true).is_active(false),
            "auto needs the active context"
        );
        assert!(
            rule("r", AcceptMode::Observe, true).is_active(false),
            "observe keeps auditing while nothing auto-accepts (A5)"
        );
        assert!(rule("r", AcceptMode::Observe, true).is_active(true));
        assert!(!rule("r", AcceptMode::Off, true).is_active(true));
        assert!(
            !rule("r", AcceptMode::Auto, false).is_active(true),
            "disabled rules are never active"
        );
    }

    #[test]
    fn rule_set_enabled_and_find() {
        let set = RuleSet {
            rules: vec![
                rule("r1", AcceptMode::Auto, true),
                rule("r2", AcceptMode::Observe, false),
                rule("r3", AcceptMode::Off, true),
            ],
        };
        let enabled_ids: Vec<&str> = set.enabled().map(|r| r.id.as_str()).collect();
        assert_eq!(
            enabled_ids,
            vec!["r1", "r3"],
            "A3: one verdict per enabled rule"
        );
        assert_eq!(set.find("r2").map(|r| r.mode), Some(AcceptMode::Observe));
        assert!(set.find("missing").is_none());
    }

    #[test]
    fn accept_mode_roundtrips_as_snake_case() {
        for (mode, label) in [
            (AcceptMode::Off, "off"),
            (AcceptMode::Observe, "observe"),
            (AcceptMode::Auto, "auto"),
        ] {
            assert_eq!(mode.as_str(), label);
            assert_eq!(
                serde_json::to_value(mode).unwrap(),
                serde_json::json!(label)
            );
            let back: AcceptMode = serde_json::from_value(serde_json::json!(label)).unwrap();
            assert_eq!(back, mode);
        }
    }

    #[test]
    fn accept_mode_defaults_to_observe() {
        let back: Rule = serde_json::from_value(serde_json::json!({"id": "r1"})).unwrap();
        assert_eq!(
            back.mode,
            AcceptMode::Observe,
            "the plan's dark-rollout default"
        );
    }

    #[test]
    fn rule_roundtrips_with_defaults() {
        let full = rule("r1", AcceptMode::Auto, true);
        let back: Rule = serde_json::from_value(serde_json::to_value(&full).unwrap()).unwrap();
        assert_eq!(back, full);
        let sparse: Rule = serde_json::from_value(serde_json::json!({ "id": "r1" })).unwrap();
        assert_eq!(sparse.name, "");
        assert_eq!(sparse.instruction, "");
        assert!(!sparse.enabled);
        assert_eq!(sparse.mode, AcceptMode::Observe, "plan default");
    }

    #[test]
    fn policy_snapshot_roundtrips_with_defaults() {
        let full = base_snapshot();
        let back: PolicySnapshot =
            serde_json::from_value(serde_json::to_value(&full).unwrap()).unwrap();
        assert_eq!(back, full);
        let sparse: PolicySnapshot = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(sparse.version, PolicyVersion::default());
        assert!(sparse.rules.rules.is_empty());
        assert!(sparse.source_parts.is_empty());
        assert!(!sparse.paused);
    }

    #[test]
    fn source_part_digest_roundtrips_with_partial_cells() {
        let digest: SourcePolicyPartDigest = serde_json::from_value(serde_json::json!({
            "source_id": "source-1",
            "allowed": ["octocat"],
            "cells": { "unlisted_addressed": "explicit" }
        }))
        .unwrap();
        assert_eq!(digest.source_id, "source-1");
        assert_eq!(digest.allowed, vec!["octocat".to_string()]);
        assert!(digest.bots.is_empty());
        assert_eq!(
            digest.cells,
            AdmissionCells {
                listed_unaddressed: Cell::Inferred,
                unlisted_addressed: Cell::Explicit,
                unlisted_unaddressed: Cell::Ignore,
            }
        );
    }

    #[test]
    fn mandate_basis_pairs_the_canonical_basis_with_observation() {
        let explicit = MandateBasis::new(Basis::Addressed, Strength::Explicit);
        assert_eq!(
            explicit,
            MandateBasis {
                basis: Basis::Addressed,
                observation: false,
            }
        );
        let observed = MandateBasis::new(
            Basis::Admission {
                row: AdmissionRow::ListedUnaddressed,
            },
            Strength::Inferred,
        );
        assert!(observed.observation);
        let back: MandateBasis =
            serde_json::from_value(serde_json::to_value(&observed).unwrap()).unwrap();
        assert_eq!(back, observed);
        assert_eq!(
            Basis::from(observed),
            Basis::Admission {
                row: AdmissionRow::ListedUnaddressed
            }
        );
        let provenance = MandateBasis::from(&mandate(Basis::Bot, Strength::Inferred, &["r1"]));
        assert_eq!(provenance.basis, Basis::Bot);
        assert!(provenance.observation);
    }

    #[test]
    fn revalidation_roundtrips() {
        let holds = serde_json::to_value(Revalidation::Holds).unwrap();
        assert_eq!(holds, serde_json::json!("holds"));
        let back: Revalidation = serde_json::from_value(holds).unwrap();
        assert_eq!(back, Revalidation::Holds);

        let revoked = serde_json::to_value(Revalidation::Revoked {
            reason: RevocationReason::CellWeakened,
        })
        .unwrap();
        assert_eq!(
            revoked,
            serde_json::json!({ "revoked": { "reason": "cell_weakened" } })
        );
        let back: Revalidation = serde_json::from_value(revoked).unwrap();
        assert_eq!(back.reason(), Some(RevocationReason::CellWeakened));

        let sparse: Revalidation =
            serde_json::from_value(serde_json::json!({ "revoked": {} })).unwrap();
        assert_eq!(sparse.reason(), Some(RevocationReason::SourceOff));
    }

    #[test]
    fn revocation_reasons_render_snake_case_labels() {
        for (reason, label) in [
            (RevocationReason::SourceOff, "source_off"),
            (RevocationReason::ModeNotAuto, "mode_not_auto"),
            (RevocationReason::RuleDisabled, "rule_disabled"),
            (RevocationReason::CellWeakened, "cell_weakened"),
            (RevocationReason::BotUnlisted, "bot_unlisted"),
            (RevocationReason::SenderUnlisted, "sender_unlisted"),
        ] {
            assert_eq!(reason.as_str(), label);
            assert_eq!(reason.to_string(), label);
        }
    }

    #[test]
    fn policy_version_roundtrips_and_displays() {
        let snapshot = base_snapshot();
        let version = PolicyVersion::compute(&snapshot.rules, &snapshot.source_parts);
        let back: PolicyVersion =
            serde_json::from_value(serde_json::to_value(&version).unwrap()).unwrap();
        assert_eq!(back, version);
        assert_eq!(version.to_string(), version.as_str());
        assert_eq!(String::from(version.clone()), version.as_str());
        assert_eq!(snapshot.version, version, "seal computes the same hash");
    }
}

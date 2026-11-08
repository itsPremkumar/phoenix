//! Policy snapshot, per-rule accept modes, and mandate revalidation
//! (plan §5.A A4 — mandates + policy versioning — and A5 — the shadow
//! rollout).
//!
//! The gate (`crate::gate`) decides whether work may *start*; this module
//! holds the policy that decision and the assessment consult:
//!
//! * [`RuleSet`] — the policy rules, each with its own [`AcceptMode`]
//!   (`off | observe | auto`). Per-rule modes are finer than dsh's global
//!   mode: every behavior ships dark first and is promoted rule by rule (A5).
//! * [`SourcePolicyPartDigest`] — one source's policy part (allowed list,
//!   bot list, 3-cell admission table) folded into the policy version.
//! * [`PolicySnapshot`] and [`PolicyVersion`] — the immutable policy state a
//!   decision is made under, plus its deterministic hash. **Model, router,
//!   and concurrency changes never feed the version**: [`PolicyVersion::compute`]
//!   takes only the rules and the source parts, so upgrading the model or
//!   the router cannot invalidate in-flight mandates (plan A4).
//! * [`revalidate`] — the basis-dependent rules an existing
//!   [`Mandate`](crate::mandate::Mandate) must pass before a human message
//!   resumes its work on the thread.
//!
//! Mandates stay immutable (`crate::mandate`): accept creates one, a
//! person's stop withdraws one, a failed revalidation revokes one — nothing
//! else changes them.
//!
//! Pure module: no I/O, no clock, no database. Callers supply the snapshot
//! and the still-listens / still-listed flags from their own durable state.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::gate::{AdmissionCells, AdmissionRow, Cell};
use crate::mandate::{Mandate, Strength};

/// Why a trigger was admitted. One canonical definition lives in the gate
/// and is re-exported here so mandates, decisions, and the policy share the
/// type (the same pattern as `crate::mandate`).
pub use crate::gate::Basis;

/// Version tag of the version-hash input encoding. Bumped only when the
/// canonical material fed to [`PolicyVersion::compute`] changes shape, so
/// hashes from different encodings can never collide ambiguously.
const VERSION_ALGEBRA: &str = "v1";

/// The accept mode of one policy rule (plan §5.A A5).
///
/// Every autonomous behavior ships dark first: `off → observe → auto`, per
/// rule. The mode decides what the assessment layer does with a positive
/// verdict for the rule — the gate's admission verdicts deliberately do not
/// depend on it (`crate::gate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AcceptMode {
    /// The rule is switched off: no assessment, no audit, no acceptance.
    Off,
    /// The full assessment runs and the decision is recorded as a
    /// would-accept audit (`ignore { audit: would_accept, reason: observed }`)
    /// — nothing is accepted. This is the dark rollout: the team reviews
    /// what the agent *would* have done before enabling `auto`.
    #[default]
    Observe,
    /// A positive assessment accepts, for this rule's matches only.
    Auto,
}

impl AcceptMode {
    /// Stable snake_case label for records, logs, and the panel.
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

/// One policy rule with its per-rule accept mode (plan §5.A A3+A5).
///
/// The rule's [`Rule::instruction`] rides with every ticket the rule matches,
/// which is why a text change is policy content and moves the
/// [`PolicyVersion`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Rule {
    /// Stable rule id, referenced by mandates, decisions, and audits.
    #[serde(default)]
    pub id: String,
    /// Human-readable name shown in the panel.
    #[serde(default)]
    pub name: String,
    /// The instruction that rides with matched tickets.
    #[serde(default)]
    pub instruction: String,
    /// Whether the rule participates at all; disabled rules receive no
    /// verdict (A3 requires exactly one verdict per *enabled* rule).
    #[serde(default)]
    pub enabled: bool,
    /// This rule's accept mode — finer than dsh's global mode (A5).
    #[serde(default)]
    pub mode: AcceptMode,
}

impl Rule {
    /// Whether the rule is in force in the given accept-mode context.
    ///
    /// `mode_active` mirrors `crate::gate::GateInput::accept_mode_active`:
    /// whether auto acceptance is currently active in the surrounding pass.
    ///
    /// * `off` — the rule is out of force everywhere.
    /// * `observe` — the rule is in force while enabled, **regardless of
    ///   `mode_active`**: the dark rollout must keep running (full
    ///   assessment, would-accept audits) while nothing auto-accepts (A5).
    /// * `auto` — the rule is in force and accepts its matches while auto
    ///   acceptance is active.
    pub fn is_active(&self, mode_active: bool) -> bool {
        match self.mode {
            AcceptMode::Off => false,
            AcceptMode::Observe => self.enabled,
            AcceptMode::Auto => self.enabled && mode_active,
        }
    }
}

/// The policy's rule set (plan §5.A A3).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct RuleSet {
    /// The rules, in authoring order; order is not policy content (the
    /// [`PolicyVersion`] hashes them in canonical id order).
    #[serde(default)]
    pub rules: Vec<Rule>,
}

impl RuleSet {
    /// Iterate over the enabled rules — the ones that receive exactly one
    /// verdict each in an assessment (A3).
    pub fn enabled(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|rule| rule.enabled)
    }

    /// Find a rule by its stable id.
    pub fn find(&self, id: &str) -> Option<&Rule> {
        self.rules.iter().find(|rule| rule.id == id)
    }
}

/// One source's policy part, digested into the [`PolicyVersion`] (plan A4:
/// the version hashes rules, accept modes, and source parts).
///
/// A digest mirrors the source's authorization state at snapshot time; the
/// source's full configuration lives with the source module
/// (`crate::sources`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct SourcePolicyPartDigest {
    /// The source instance this part belongs to.
    #[serde(default)]
    pub source_id: String,
    /// The source's allowed senders (rule 2 of the gate).
    #[serde(default)]
    pub allowed: Vec<String>,
    /// The source's listed bots (rule 1 of the gate).
    #[serde(default)]
    pub bots: Vec<String>,
    /// The source's 3-cell admission table (rule 3 of the gate).
    #[serde(default)]
    pub cells: AdmissionCells,
}

/// The policy version: a deterministic hash over the rules, their accept
/// modes, and the source parts (plan §5.A A4).
///
/// The hash reuses the crate's deterministic id algebra (`crate::ids::key`):
/// sha256 over the canonical material, truncated to 32 lowercase hex
/// characters.
///
/// **Model, router, and concurrency changes never feed the version.**
/// `compute` takes only rules and source parts — there is no model, router,
/// or concurrency input at all — so upgrading the model or retuning the
/// router cannot invalidate in-flight mandates (plan A4: only policy content
/// lives in the version, and a mandate carries it at accept time).
///
/// The material is canonicalized before hashing: rules are hashed in rule-id
/// order, source parts in source-id order, and the allowed/bot lists sorted —
/// authoring order is not policy content.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct PolicyVersion(pub String);

impl PolicyVersion {
    /// Compute the policy version for a rule set and its source parts.
    ///
    /// Deterministic and pure: the same inputs always produce the same
    /// version, and nothing outside the inputs can influence it.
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

    /// The version as its 32-hex-character string.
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

/// The snake_case tag of an admission cell, matching the cell's serde
/// encoding (`crate::gate::Cell` has no `as_str` of its own).
fn cell_tag(cell: Cell) -> &'static str {
    match cell {
        Cell::Explicit => "explicit",
        Cell::Inferred => "inferred",
        Cell::Ignore => "ignore",
    }
}

/// The immutable policy state a decision is made under (plan §5.A A4).
///
/// Built by the coordinator from the durable rule and source state and
/// sealed with [`PolicySnapshot::seal`]; the gate, the assessment, and
/// [`revalidate`] all read it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct PolicySnapshot {
    /// The policy version at snapshot time (hash of rules, accept modes, and
    /// source parts). Mandates carry it at accept time.
    #[serde(default)]
    pub version: PolicyVersion,
    /// The policy rules with their per-rule accept modes.
    #[serde(default)]
    pub rules: RuleSet,
    /// One digest per source's authorization state.
    #[serde(default)]
    pub source_parts: Vec<SourcePolicyPartDigest>,
    /// Whether the policy is paused. Operational state, not policy content:
    /// flipping it does not change the [`PolicyVersion`] (it is not an input
    /// to [`PolicyVersion::compute`]) and never revokes in-flight mandates
    /// ([`revalidate`] ignores it). Pausing gates *new* admissions only.
    #[serde(default)]
    pub paused: bool,
}

impl PolicySnapshot {
    /// Seal a snapshot: compute the [`PolicyVersion`] from the given rules
    /// and source parts. Use this instead of setting `version` by hand so
    /// the version always matches the content it hashes.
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

/// The policy-side view of a mandate's admission provenance: the canonical
/// gate [`Basis`] plus the observation flag of A5.
///
/// `Basis` (re-exported above) is the single canonical enum shared by the
/// gate, the mandates, and the decisions — this adapter deliberately does
/// not restate its variants (no `row: String` duplicate either: the gate's
/// typed `AdmissionRow` is kept). What it adds is `observation`: whether the
/// mandate was created from an *observation candidate* (an inferred
/// admission, an inferred follow-up, or a bot event —
/// [`Strength::Inferred`]) rather than from an explicit grant. Observation
/// mandates are the A5 dark-rollout grants: revalidation holds them only
/// while every matched rule is still enabled **and** in `auto` mode,
/// because their authority came from a rule's mode, not from a sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct MandateBasis {
    /// The canonical admission basis, shared with the gate and the mandate.
    pub basis: Basis,
    /// Whether the mandate originated from an observation candidate
    /// ([`Strength::Inferred`]) rather than an explicit grant.
    #[serde(default)]
    pub observation: bool,
}

impl MandateBasis {
    /// Build the extended provenance from the two mandate fields that carry
    /// it: the canonical basis and the admission strength. An inferred
    /// mandate is an observation mandate.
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

/// Why a mandate was revoked by revalidation. Stable snake_case labels for
/// records, logs, and the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RevocationReason {
    /// The source no longer listens; nothing on it is authorized.
    #[default]
    SourceOff,
    /// An observation mandate's matched rules are no longer all in `auto`
    /// mode (A4: inferred needs `auto`).
    ModeNotAuto,
    /// A matched rule of an observation mandate was disabled or removed.
    RuleDisabled,
    /// The admission cell no longer grants the original strength (an
    /// upgrade is fine, a downgrade revokes).
    CellWeakened,
    /// The bot behind a bot-basis mandate is no longer listed (A4: bots
    /// must remain listed).
    BotUnlisted,
    /// The sender behind a listing-dependent mandate was de-listed (A4:
    /// de-listing a sender revokes).
    SenderUnlisted,
}

impl RevocationReason {
    /// Stable snake_case label for records, logs, and the panel.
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

/// The outcome of revalidating a mandate against the current policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Revalidation {
    /// The mandate still holds; the work resumes under the same grant.
    #[default]
    Holds,
    /// The mandate is revoked for the given reason; a human message on the
    /// thread notifies instead of resuming the work.
    Revoked {
        /// Why the mandate no longer holds.
        #[serde(default)]
        reason: RevocationReason,
    },
}

impl Revalidation {
    /// Whether the mandate still holds.
    pub fn holds(&self) -> bool {
        matches!(self, Self::Holds)
    }

    /// The revocation reason, when the mandate was revoked.
    pub fn reason(&self) -> Option<RevocationReason> {
        match self {
            Self::Holds => None,
            Self::Revoked { reason } => Some(*reason),
        }
    }
}

/// Revalidate an existing mandate against the current policy
/// (plan §5.A A4).
///
/// A human message on a thread resumes the work under the same mandate only
/// after revalidation. The rules, in check order:
///
/// 1. **The source must still listen** — otherwise
///    [`RevocationReason::SourceOff`].
/// 2. **De-listing a sender revokes** any mandate whose grant required the
///    sender's listing — [`Basis::Addressed`], an explicit follow-up, or an
///    admission through the listed-unaddressed row — with
///    [`RevocationReason::SenderUnlisted`]. Mandates granted without
///    listing (unlisted cells, inferred follow-ups, bots) are unaffected:
///    the flag simply stays `false` for them.
/// 3. **Bots must remain listed** ([`Basis::Bot`]) — otherwise
///    [`RevocationReason::BotUnlisted`].
/// 4. **An admission basis needs its cell to still grant ≥ the original
///    strength** — an upgrade is fine, a downgrade revokes with
///    [`RevocationReason::CellWeakened`]. The current cells are located by
///    the mandate's actor among the snapshot's source parts (first match
///    wins; identities are source-local, so an actor appears in exactly
///    one part). When the actor appears in no digest — unlisted actors
///    admitted through an unlisted cell — the cell check cannot run and is
///    **skipped rather than guessed**: a false revocation is worse than a
///    missed one. The coordinator knows the source; use
///    [`revalidate_in_source`] for the authoritative check.
/// 5. **Observation mandates** ([`MandateBasis::observation`] — inferred
///    provenance) need **auto mode for their rules**: every matched rule
///    must still exist, still be enabled, and still be in `auto`, else the
///    mandate is revoked with [`RevocationReason::RuleDisabled`] (missing
///    or disabled) or [`RevocationReason::ModeNotAuto`] (present but not
///    auto). A mandate with no matched rules passes vacuously (accept
///    requires ≥ 1 matched rule, so this shape does not occur in practice;
///    revalidation must not invent a failure). Explicit mandates skip this
///    check: their authority came from the sender, not from a rule's mode.
///
/// `paused` is deliberately not consulted: a policy change must never cancel
/// a live ticket, only notify (plan A4 acceptance); pausing gates new
/// admissions, and withdrawal is a person's stop.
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

/// Revalidate a mandate against the current rules and the authoritative
/// per-source admission cells.
///
/// [`revalidate`] has a snapshot-only signature; it locates the mandate's
/// source by its actor, which cannot work for unlisted actors. The
/// coordinator knows which source a mandate belongs to and passes its
/// current [`AdmissionCells`] here, making the cell check exact for every
/// basis. Same rules and check order as [`revalidate`].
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

/// The shared revalidation body. `cells` is the current admission table of
/// the mandate's source, when it could be resolved.
fn revalidate_against(
    mandate: &Mandate,
    rules: &RuleSet,
    cells: Option<&AdmissionCells>,
    source_still_listens: bool,
    sender_still_listed: bool,
    bot_still_listed: bool,
) -> Revalidation {
    // 1. The source must still listen (plan A4).
    if !source_still_listens {
        return Revalidation::Revoked {
            reason: RevocationReason::SourceOff,
        };
    }

    let provenance = MandateBasis::from(mandate);

    // 2. De-listing a sender revokes listing-dependent mandates.
    if !sender_still_listed && sender_listing_required(provenance.basis, mandate.strength) {
        return Revalidation::Revoked {
            reason: RevocationReason::SenderUnlisted,
        };
    }

    // 3. Bots must remain listed (plan A4).
    if provenance.basis == Basis::Bot && !bot_still_listed {
        return Revalidation::Revoked {
            reason: RevocationReason::BotUnlisted,
        };
    }

    // 4. An admission basis needs its cell to still grant >= the original
    //    strength (upgrade ok, downgrade revokes).
    if let Basis::Admission { row } = provenance.basis {
        if let Some(cells) = cells {
            if cell_rank_for(cells, row) < required_cell_rank(mandate.strength) {
                return Revalidation::Revoked {
                    reason: RevocationReason::CellWeakened,
                };
            }
        }
    }

    // 5. Observation mandates need auto mode for their rules (A4: inferred
    //    needs `auto` + rules still enabled).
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

/// Whether the mandate's grant required the sender to be on the allowed
/// list. Only such mandates are revoked by de-listing; mandates granted
/// without listing (unlisted cells, inferred follow-ups, bots) keep holding
/// when the (still-unlisted) sender reports as not listed.
fn sender_listing_required(basis: Basis, strength: Strength) -> bool {
    match basis {
        // Rule 2: an *allowed* sender addressed the agent.
        Basis::Addressed => true,
        // Follow-up strength is explicit exactly when the sender was listed.
        Basis::FollowUp => strength == Strength::Explicit,
        // Only the listed-unaddressed row presumes membership.
        Basis::Admission { row } => row == AdmissionRow::ListedUnaddressed,
        // Bots are authorized by the bot list, not the allowed list.
        Basis::Bot => false,
    }
}

/// How strongly a cell grants admission: `Explicit` > `Inferred` > `Ignore`.
fn cell_rank(cell: Cell) -> u8 {
    match cell {
        Cell::Explicit => 2,
        Cell::Inferred => 1,
        Cell::Ignore => 0,
    }
}

/// The rank the mandate's row currently grants.
fn cell_rank_for(cells: &AdmissionCells, row: AdmissionRow) -> u8 {
    match row {
        AdmissionRow::ListedUnaddressed => cell_rank(cells.listed_unaddressed),
        AdmissionRow::UnlistedAddressed => cell_rank(cells.unlisted_addressed),
        AdmissionRow::UnlistedUnaddressed => cell_rank(cells.unlisted_unaddressed),
    }
}

/// The rank the mandate originally held: its admission strength.
fn required_cell_rank(strength: Strength) -> u8 {
    match strength {
        Strength::Explicit => 2,
        Strength::Inferred => 1,
    }
}

/// Locate the mandate's source part by its actor and return the part's
/// current admission cells. Identities are source-local (never mapped across
/// sources), so an actor appears in exactly one part; an actor in no part
/// (unlisted) resolves to `None` and the cell check is skipped rather than
/// guessed (see [`revalidate`]).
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

    /// The plan's default table: inferred / ignore / ignore.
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
            // "Still granting": every cell a consumer of this fixture
            // revalidates against must grant at least the mandate's original
            // strength. The revalidation matrix cases consult the
            // `ListedUnaddressed` row (explicit mandates), and the
            // `revalidate_in_source` case consults the `UnlistedAddressed`
            // row (the cell that admitted the stranger) — so both rows grant
            // explicit here.
            listed_unaddressed: Cell::Explicit,
            unlisted_addressed: Cell::Explicit,
            unlisted_unaddressed: Cell::Ignore,
        }
    }

    /// The standard policy: r1 auto, r2 observe, r3 off; one source with
    /// `octocat` allowed, `ci-bot` listed, and the plan's default cells.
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

    // --- policy version ---------------------------------------------------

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

        // Rule text change (A4: the instructions ride with the ticket).
        let mut text = rules.clone();
        text.rules[0].instruction = "do different work".into();
        assert_ne!(
            PolicyVersion::compute(&text, &parts),
            base,
            "rule text feeds the version"
        );
        // Accept-mode change.
        let mut mode = rules.clone();
        mode.rules[0].mode = AcceptMode::Observe;
        assert_ne!(
            PolicyVersion::compute(&mode, &parts),
            base,
            "accept modes feed the version"
        );
        // Enabled flip.
        let mut enabled = rules.clone();
        enabled.rules[0].enabled = false;
        assert_ne!(PolicyVersion::compute(&enabled, &parts), base);
        // Rule added.
        let mut added = rules.clone();
        added.rules.push(rule("r2", AcceptMode::Auto, true));
        assert_ne!(PolicyVersion::compute(&added, &parts), base);
        // Allowed-list change.
        let mut allowed = parts.clone();
        allowed[0].allowed.push("new-sender".into());
        assert_ne!(PolicyVersion::compute(&rules, &allowed), base);
        // Bot-list change.
        let mut bots = parts.clone();
        bots[0].bots.clear();
        assert_ne!(PolicyVersion::compute(&rules, &bots), base);
        // Cell change.
        let mut cells = parts.clone();
        cells[0].cells.unlisted_addressed = Cell::Explicit;
        assert_ne!(PolicyVersion::compute(&rules, &cells), base);
        // New source part.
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
        // A4: model/router/concurrency changes must not invalidate in-flight
        // work. `compute` takes no such input at all; a model-like field that
        // rides along on a stored rule (serde ignores unknown fields) cannot
        // enter the hash either.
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

    // --- revalidation matrix -----------------------------------------------

    #[test]
    fn revalidation_matrix_is_pinned() {
        let base = base_snapshot();
        let holds = Revalidation::Holds;
        let revoked = |reason| Revalidation::Revoked { reason };
        let admission = |row| Basis::Admission { row };

        // (name, snapshot, mandate, source_still_listens, sender_still_listed,
        //  bot_still_listed, expected)
        let cases: Vec<(
            &str,
            PolicySnapshot,
            Mandate,
            bool,
            bool,
            bool,
            Revalidation,
        )> = vec![
            // --- 1. the source must still listen ------------------------
            (
                "source_off_revokes_everything",
                base.clone(),
                mandate(Basis::Addressed, Strength::Explicit, &[]),
                false,
                true,
                false,
                revoked(RevocationReason::SourceOff),
            ),
            // --- 2. explicit addressed ----------------------------------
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
            // --- 3. follow-up -------------------------------------------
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
            // --- 4. observation mandates need auto + enabled rules ------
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
            // --- 5. admission cells: >= original strength ---------------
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
            // --- 6. bots must remain listed + observation rules ---------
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
            // --- 7. snapshot lookups ------------------------------------
            (
                "cells_come_from_the_actors_own_part",
                PolicySnapshot::seal(
                    RuleSet {
                        rules: vec![rule("r1", AcceptMode::Auto, true)],
                    },
                    vec![
                        // First part grants, but does not hold the actor:
                        // a naive first-part lookup would wrongly hold here.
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
            // --- 8. pause and operational state --------------------------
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

    /// The authoritative per-source path checks cells the snapshot cannot
    /// resolve for an unlisted actor.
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
        // Snapshot path: the actor is in no digest, so the cell check is
        // skipped rather than guessed.
        assert_eq!(
            revalidate(&stranger, &snapshot, true, false, false),
            Revalidation::Holds
        );
        // Authoritative path: the weakened cell revokes.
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
        // And the still-granting cell holds.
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

    // --- serde roundtrips ---------------------------------------------------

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
        // The default is observable through `Rule`'s serde field default: a
        // rule deserialized from a partial object carries `Observe` (an enum
        // itself has no "missing field" representation).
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
        // Round-trips, and collapses back onto the canonical basis.
        let back: MandateBasis =
            serde_json::from_value(serde_json::to_value(&observed).unwrap()).unwrap();
        assert_eq!(back, observed);
        assert_eq!(
            Basis::from(observed),
            Basis::Admission {
                row: AdmissionRow::ListedUnaddressed
            }
        );
        // From a real mandate: inferred strength marks the observation.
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

        // A stored record missing the reason still deserializes.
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

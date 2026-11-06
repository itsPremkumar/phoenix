//! Shadow replay harness for the superagent (plan §5.E E3).
//!
//! Replays the stored trigger stream (`superagent_trigger`, read through the
//! repository) against a **candidate** rule set and admission table in
//! observe semantics — nothing is dispatched, no mandate is issued to the
//! engine, and nothing but the report is produced. This is the scoring half
//! of the E3 eval harness: a prompt or policy change that regresses the
//! recorded behavior shows up as a different accept/refuse mix here, before
//! it ships.
//!
//! Per trigger, the replay reconstructs the deterministic gate input from the
//! durable trigger row plus caller settings and runs [`gate::admit`]:
//!
//! * [`Admission::NotAdmitted`] — counted as a gate refusal, by stable
//!   [`GateCode`].
//! * [`Admission::Explicit`] — counted as an explicit accept (explicit
//!   requests accept in every accept mode, §5.A A2/A5).
//! * [`Admission::Inferred`] — run through
//!   [`EvalEngine::evaluate_admitted_trigger`] with a scripted assessor
//!   ([`ReplayAssessor`]); an [`EvalOutcome::Accept`] or a would-accept
//!   [`EvalOutcome::Observed`] audit counts as `would_accept`, everything
//!   else (`Ignore`, an eval error such as an assessor failure) counts as
//!   `would_ignore`. The two counters always sum to the inferred total.
//!
//! Recorded Wave-3 decisions are compared when they exist. Older triggers and
//! unavailable decisions remain explicitly unscored: no agreement is invented.
//! `observed` is compared as a would-accept, NOT as an executed ticket. Human
//! judgments are scored separately from model decisions; unreviewed model
//! decisions are never sufficient evidence for promotion.
//!
//! **Reconstruction fidelity gaps (documented):** the trigger row carries the
//! event, not the source snapshot around it. Replay therefore evaluates every
//! human sender as *unlisted* (membership is source-config state, not part of
//! the trigger record), keeps the follow-up override off (live-ticket state
//! is current, not historical), and takes visibility/enabled inputs from the
//! caller's [`ReplaySettings`]. Explicit accepts in replay consequently only
//! arise from an `explicit` unlisted-addressed admission cell, and `listed`
//! refusal codes (`admission_ignored`) cannot arise at all.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::domain::model::Trigger;
use crate::domain::policy::{AcceptMode as DomainAcceptMode, AdmissionMatrix, Policy, PolicyRule};
use crate::engine::eval::{Assessor, EvalEngine, EvalOutcome};
use crate::gate::{self, ActorRef, Addressing, Admission, AdmissionCells, GateCode, GateInput};
use crate::mandate::Capabilities;
use crate::policy::{AcceptMode as RuleAcceptMode, RuleSet};
use crate::storage::SuperagentRepository;

/// How many triggers one replay reads at most (the newest, per
/// `list_triggers`). The harness scores a bounded window, not the whole
/// stream; raise it per invocation via [`ReplaySettings`].
pub const DEFAULT_REPLAY_LIMIT: usize = 500;

/// The verdict a scripted assessor returns for one trigger.
///
/// A [`Verdict::Match`] names the matched rule id; mirroring the real
/// assessment's narrowing rule, a verdict naming a rule that is missing or
/// disabled in the replayed [`RuleSet`] counts as no match (the model can
/// only narrow).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The assessment matched this rule id.
    Match(String),
    /// The assessment matched no enabled rule.
    NoMatch,
}

/// An [`Assessor`] driven by a deterministic scripted verdict provider.
///
/// The harness must be reproducible: the same trigger always gets the same
/// verdict, so a replay report only ever reflects the candidate rule set —
/// never assessor nondeterminism.
pub struct ReplayAssessor {
    scripted: Box<dyn Fn(&Trigger) -> Verdict + Send + Sync>,
}

impl ReplayAssessor {
    /// Wrap a scripted verdict provider.
    pub fn new(scripted: impl Fn(&Trigger) -> Verdict + Send + Sync + 'static) -> Self {
        Self {
            scripted: Box::new(scripted),
        }
    }
}

#[async_trait]
impl Assessor for ReplayAssessor {
    async fn assess_candidate(
        &self,
        trigger: &Trigger,
        _active_rules: &[PolicyRule],
    ) -> Result<Option<String>, String> {
        Ok(match (self.scripted)(trigger) {
            Verdict::Match(rule_id) => Some(rule_id),
            Verdict::NoMatch => None,
        })
    }
}

/// Source-side replay settings the durable trigger row cannot supply.
///
/// Defaults mirror `engine::intake::GateSettings::default()` (the intake
/// defaults for hosts without stored source rows): a chat-style scope that
/// observes all messages, and sources assumed enabled unless stored off.
/// `addressed` reconstruction is pinned to intake's default mapping
/// (`addresses_agent = true` → [`Addressing::Mention`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplaySettings {
    /// Whether the source scope observes all messages (chat-style scopes do;
    /// issue-style scopes only see addressed messages). Unaddressed messages
    /// in a narrow scope refuse with [`GateCode::NoMention`].
    pub scope_observes_all: bool,
    /// The `source_enabled` gate input: the trigger row carries no source
    /// snapshot, so replay assumes the source was enabled unless told
    /// otherwise.
    pub assume_source_enabled: bool,
    /// How many triggers (newest first) the replay reads, capped.
    pub limit: usize,
}

impl Default for ReplaySettings {
    fn default() -> Self {
        Self {
            scope_observes_all: true,
            assume_source_enabled: true,
            limit: DEFAULT_REPLAY_LIMIT,
        }
    }
}

/// One disagreement between a recorded verdict and the replayed one (E3).
///
/// Populated only when an actual recorded decision exists. Older trigger
/// streams without dispositions remain unscored, never fabricated agreement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disagreement {
    /// The replayed trigger.
    #[serde(default)]
    pub trigger_id: String,
    /// The recorded disposition/decision label.
    #[serde(default)]
    pub recorded: String,
    /// The replayed disposition label.
    #[serde(default)]
    pub replayed: String,
}

/// The E3 replay report: how the candidate rule set would have scored the
/// recorded trigger stream (plan §5.E E3).
///
/// Report math: `total_triggers == gate_refusals + explicit_accepts +
/// inferred_evaluated`, and `would_accept + would_ignore ==
/// inferred_evaluated`. With no recorded outcomes in storage,
/// `agreement_with_recorded` is 0 and `disagreements` is empty; `unscored`
/// explicitly records the missing evidence.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayReport {
    /// Triggers replayed (bounded by the limit).
    #[serde(default)]
    pub total_triggers: u32,
    /// Triggers the deterministic gate refused.
    #[serde(default)]
    pub gate_refusals: u32,
    /// Refusals by stable gate code (plan §5.A A2).
    #[serde(default)]
    pub gate_refusal_codes: BTreeMap<String, u32>,
    /// Triggers admitted explicitly (accept in every mode).
    #[serde(default)]
    pub explicit_accepts: u32,
    /// Inferred candidates evaluated by the engine, including mode-off
    /// ignores that do not invoke the scripted assessor.
    #[serde(default)]
    pub inferred_evaluated: u32,
    /// Inferred candidates the candidate rule set would have accepted (an
    /// accepted mandate or a would-accept observe audit).
    #[serde(default)]
    pub would_accept: u32,
    /// Inferred candidates the candidate rule set would have ignored (no
    /// match, mode off, or an eval error such as an assessor failure).
    #[serde(default)]
    pub would_ignore: u32,
    /// Replayed verdicts agreeing with the recorded disposition/decision.
    /// Missing historical decisions do not contribute to this counter.
    #[serde(default)]
    pub agreement_with_recorded: u32,
    /// Replayed verdicts disagreeing with an actual recorded verdict.
    #[serde(default)]
    pub disagreements: Vec<Disagreement>,
    /// Number of real stored decisions the report compared (not all triggers
    /// have one, particularly records written before Wave 3).
    #[serde(default)]
    pub compared_with_recorded: u32,
    #[serde(default)]
    pub unscored: u32,
    /// Human-reviewed shadow observations, independent of model agreement.
    #[serde(default)]
    pub human_compared: u32,
    #[serde(default)]
    pub human_agreements: u32,
    #[serde(default)]
    pub human_disagreements: u32,
    #[serde(default)]
    pub safety_relevant_misses: u32,
}

impl ReplayReport {
    /// CI/promotion regression gate. A replay with no human ground truth or
    /// missing decisions cannot certify a policy/prompt change as safe.
    pub fn regression_gate(&self) -> Result<(), String> {
        if self.safety_relevant_misses != 0 {
            return Err("recorded safety misses veto promotion".into());
        }
        if self.human_compared == 0 {
            return Err("replay has no recorded human judgments".into());
        }
        if self.unscored != 0 {
            return Err("replay has unscored historical decisions".into());
        }
        if !self.disagreements.is_empty() || self.human_disagreements != 0 {
            return Err("candidate policy regresses recorded decisions or human judgments".into());
        }
        Ok(())
    }
}

pub struct ReplayHarness {
    repo: SuperagentRepository,
    settings: ReplaySettings,
}
impl ReplayHarness {
    pub fn new(repo: SuperagentRepository) -> Self {
        Self {
            repo,
            settings: ReplaySettings::default(),
        }
    }
    pub fn with_settings(mut self, settings: ReplaySettings) -> Self {
        self.settings = settings;
        self
    }
    pub async fn replay(
        &self,
        rules: &RuleSet,
        cells: &AdmissionCells,
        scripted: impl Fn(&Trigger) -> Verdict + Send + Sync + 'static,
    ) -> Result<ReplayReport, String> {
        replay_with_settings(&self.repo, rules, cells, &self.settings, scripted).await
    }
}

/// Replay the stored trigger stream against a candidate rule set and
/// admission table with the default settings ([`ReplaySettings::default`]).
///
/// See [`replay_with_settings`] for the full contract; this is the common
/// entry point from tools and the coordinator.
pub async fn replay(
    repo: &SuperagentRepository,
    rules: &RuleSet,
    cells: &AdmissionCells,
    scripted: impl Fn(&Trigger) -> Verdict + Send + Sync + 'static,
) -> Result<ReplayReport, String> {
    replay_with_settings(repo, rules, cells, &ReplaySettings::default(), scripted).await
}

/// Replay with explicit source-side settings. Pure orchestration over the
/// wired modules: the only I/O is the repository's trigger read; the gate is
/// [`gate::admit`], the assessment is [`EvalEngine::evaluate_admitted_trigger`]
/// over a [`ReplayAssessor`], and nothing is dispatched or persisted.
///
/// The candidate policy is built from `rules`; a single global accept mode is
/// derived for the domain policy bridge (every enabled rule mapped onto it —
/// the domain policy model predates per-rule modes). The reported counters
/// are invariant under that choice for non-off modes: both an auto accept and
/// an observe would-accept audit count as `would_accept`, so mixed-mode rule
/// sets score correctly on the would-accept/would-ignore axes either way.
/// An empty rule set (or one whose every rule is off) evaluates as mode-off:
/// every inferred candidate is ignored without assessment (§5.A A5).
pub async fn replay_with_settings(
    repo: &SuperagentRepository,
    rules: &RuleSet,
    cells: &AdmissionCells,
    settings: &ReplaySettings,
    scripted: impl Fn(&Trigger) -> Verdict + Send + Sync + 'static,
) -> Result<ReplayReport, String> {
    let triggers = repo.list_triggers(settings.limit).await?;

    let engine = EvalEngine::new(Arc::new(ReplayAssessor::new(scripted)));
    let policy = domain_policy_for(rules);

    let mut report = ReplayReport::default();
    for trigger in &triggers {
        report.total_triggers += 1;
        let recorded = repo.latest_decision_for_trigger(&trigger.id).await?;
        let original_admission = recorded
            .as_ref()
            .and_then(|r| serde_json::from_value::<Admission>(r.admission.clone()).ok());
        let admission =
            gate_for_with_recorded(trigger, cells, settings, original_admission.as_ref());
        let replayed = match admission {
            Admission::NotAdmitted { code } => {
                report.gate_refusals += 1;
                *report
                    .gate_refusal_codes
                    .entry(code.as_str().to_string())
                    .or_insert(0) += 1;
                "refuse"
            }
            Admission::Explicit { .. } => {
                report.explicit_accepts += 1;
                "accept"
            }
            Admission::Inferred { .. } => {
                report.inferred_evaluated += 1;
                // The capability maximum is irrelevant to the counters (an
                // accepted mandate counts the same however its capabilities
                // clamp), so the deny-by-default set stands in.
                let outcome = engine
                    .evaluate_admitted_trigger(
                        trigger,
                        REPLAY_SOURCE_ID,
                        &policy,
                        &admission,
                        &Capabilities::default(),
                    )
                    .await;
                let would_accept = match outcome {
                    Ok(EvalOutcome::Accept(_)) => true,
                    Ok(EvalOutcome::Observed(audit)) => audit.would_accept,
                    // Ignore (no match / mode off) and eval errors (e.g. an
                    // assessor failure) score as would-ignore; errors are
                    // surfaced by whoever needs them, the report keeps its
                    // total invariant.
                    Ok(EvalOutcome::Ignore(_)) | Err(_) => false,
                };
                if would_accept {
                    report.would_accept += 1;
                } else {
                    report.would_ignore += 1;
                }

                if would_accept {
                    "accept"
                } else {
                    "ignore"
                }
            }
        };
        let expected = recorded.as_ref().and_then(|r| recorded_label(&r.outcome));
        if let Some(expected) = expected {
            report.compared_with_recorded += 1;
            if expected == replayed {
                report.agreement_with_recorded += 1;
            } else {
                report.disagreements.push(Disagreement {
                    trigger_id: trigger.id.clone(),
                    recorded: expected.into(),
                    replayed: replayed.into(),
                });
            }
        } else {
            report.unscored += 1;
        }
        if let Some(recorded) = recorded {
            // The observe audit's identity predates the decision table's
            // policy-version suffix. Both refer to the actual same trigger.
            let audit_key = crate::ids::key(&["decision", &recorded.source_id, &trigger.id]);
            let mut audits = repo.shadow_audits_for_decision(&recorded.id).await?;
            if recorded.id != audit_key {
                audits.extend(repo.shadow_audits_for_decision(&audit_key).await?);
            }
            for audit in audits {
                let signals = audit.precision_signals;
                if signals.safety_relevant_miss == Some(true) {
                    report.safety_relevant_misses += 1;
                }
                let human = match (signals.human_overrode, signals.accepted_later_by_human) {
                    (Some(true), Some(true)) => None, // contradictory evidence is not fabricated
                    (Some(overrode), _) => Some(if overrode {
                        !audit.would_accept
                    } else {
                        audit.would_accept
                    }),
                    (_, Some(true)) => Some(true),
                    _ => None,
                };
                if let Some(human) = human {
                    report.human_compared += 1;
                    if (replayed == "accept") == human {
                        report.human_agreements += 1;
                    } else {
                        report.human_disagreements += 1;
                    }
                }
            }
        }
    }
    Ok(report)
}

/// The source id stamped into replay-derived decision ids and mandates. The
/// durable trigger row carries no source snapshot, so replay evaluates under
/// one stable synthetic source id (deterministic ids follow from it).
pub const REPLAY_SOURCE_ID: &str = "replay";

/// Reconstruct the deterministic gate input for one stored trigger and run
/// [`gate::admit`]. See the module docs for the fidelity gaps this
/// reconstruction accepts (unlisted senders, follow-up off).
fn gate_for(trigger: &Trigger, cells: &AdmissionCells, settings: &ReplaySettings) -> Admission {
    gate_for_with_recorded(trigger, cells, settings, None)
}

fn recorded_label(outcome: &str) -> Option<&'static str> {
    if outcome == "accept" || outcome == "observed" {
        Some("accept")
    } else if outcome.starts_with("gate:") {
        Some("refuse")
    } else if outcome.starts_with("ignore:") {
        Some("ignore")
    } else {
        None
    }
}

fn gate_for_with_recorded(
    trigger: &Trigger,
    cells: &AdmissionCells,
    settings: &ReplaySettings,
    recorded: Option<&Admission>,
) -> Admission {
    let addressed = if trigger.addresses_agent {
        Addressing::Mention
    } else {
        Addressing::None
    };
    let input = GateInput {
        actor: ActorRef {
            id: &trigger.sender_id,
            display_name: Some(&trigger.sender_name),
        },
        actor_is_bot: trigger.is_bot,
        addressed,
        // The trigger row carries no membership snapshot: every human sender
        // replays as unlisted (the conservative default).
        // These facts follow from the stored verdict itself; no current
        // membership snapshot is passed off as historical evidence. Other
        // historical paths retain the documented unlisted fallback.
        listed: matches!(
            recorded,
            Some(Admission::Explicit {
                basis: crate::gate::Basis::Addressed
            }) | Some(Admission::Inferred {
                basis: crate::gate::Basis::Admission {
                    row: crate::gate::AdmissionRow::ListedUnaddressed
                },
                ..
            })
        ),
        scope_observes_all: settings.scope_observes_all,
        // Live-ticket state is current, not historical; the follow-up
        // override (gate rule 4) is off in replay.
        thread_has_live_tickets: recorded.and_then(Admission::basis)
            == Some(crate::gate::Basis::FollowUp),
        cells: *cells,
        accept_mode_active: true,
        source_enabled: settings.assume_source_enabled,
    };
    gate::admit(&input)
}

/// Build the domain policy the eval bridge consumes from the candidate rule
/// set. The global accept mode is derived from the enabled rules (see
/// [`replay_with_settings`] for why the counters are invariant under it).
fn domain_policy_for(rules: &RuleSet) -> Policy {
    let accept_mode = if rules.enabled().any(|rule| rule.is_active(true)) {
        if rules
            .enabled()
            .any(|rule| rule.mode == RuleAcceptMode::Auto)
        {
            DomainAcceptMode::Auto
        } else {
            DomainAcceptMode::Observe
        }
    } else {
        DomainAcceptMode::Off
    };
    Policy {
        version: "replay".into(),
        accept_mode,
        rule_modes: rules
            .rules
            .iter()
            .map(|rule| {
                (
                    rule.id.clone(),
                    match rule.mode {
                        RuleAcceptMode::Off => DomainAcceptMode::Off,
                        RuleAcceptMode::Observe => DomainAcceptMode::Observe,
                        RuleAcceptMode::Auto => DomainAcceptMode::Auto,
                    },
                )
            })
            .collect(),
        rules: rules
            .rules
            .iter()
            .map(|rule| PolicyRule {
                id: rule.id.clone(),
                name: rule.name.clone(),
                description: rule.instruction.clone(),
                prompt_instruction: rule.instruction.clone(),
                enabled: rule.enabled,
            })
            .collect(),
        allowed_members: Default::default(),
        bot_whitelist: Default::default(),
        admission_matrix: AdmissionMatrix::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids;
    use crate::policy::Rule;
    use chrono::Utc;
    use phoenix_storage_surrealdb::SurrealEngine;
    use serde_json::json;

    async fn test_repo() -> SuperagentRepository {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema()
            .await
            .expect("superagent schema apply failed");
        repo
    }

    /// Insert a trigger; `addresses`/`bot` shape the gate path.
    async fn insert_trigger(
        repo: &SuperagentRepository,
        native_id: &str,
        sender: &str,
        bot: bool,
        addresses: bool,
    ) -> Trigger {
        let trigger = Trigger {
            id: ids::key(&["trigger", "github", native_id]),
            thread_id: format!("thread-{native_id}"),
            external_event_id: native_id.into(),
            sender_id: sender.into(),
            sender_name: sender.into(),
            is_bot: bot,
            addresses_agent: addresses,
            payload: json!({ "comment": format!("event {native_id}") }),
            payload_hash: "hash".into(),
            received_at: Utc::now(),
        };
        repo.insert_trigger(&trigger).await.expect("insert trigger");
        trigger
    }

    fn rule(id: &str, mode: RuleAcceptMode) -> Rule {
        Rule {
            id: id.into(),
            name: id.into(),
            instruction: format!("instruction for {id}"),
            enabled: true,
            mode,
        }
    }

    fn observe_rules() -> RuleSet {
        RuleSet {
            rules: vec![rule("ci-fix", RuleAcceptMode::Observe)],
        }
    }

    /// The default replay cells: an addressed human sender is an inferred
    /// candidate (the plan's "support channel" shape); everything else is
    /// ignored — which makes the per-path counting below unambiguous.
    fn replay_cells() -> AdmissionCells {
        AdmissionCells {
            listed_unaddressed: crate::gate::Cell::Ignore,
            unlisted_addressed: crate::gate::Cell::Inferred,
            unlisted_unaddressed: crate::gate::Cell::Ignore,
        }
    }

    #[tokio::test]
    async fn empty_store_yields_an_empty_report() {
        let repo = test_repo().await;
        let report = replay(&repo, &observe_rules(), &replay_cells(), |_| {
            Verdict::NoMatch
        })
        .await
        .expect("replay");
        assert_eq!(report, ReplayReport::default());
    }

    #[tokio::test]
    async fn gate_refusals_are_counted_by_code() {
        let repo = test_repo().await;
        // An unaddressed human in a narrow scope is invisible before the
        // 3-cell table is consulted -> `no_mention` (gate rule 5, see
        // `gate::admit`); an unaddressed bot is not a candidate at all ->
        // `not_human` (gate rule 2).
        insert_trigger(&repo, "evt-1", "alice", false, false).await;
        insert_trigger(&repo, "evt-2", "ci-bot", true, false).await;

        let settings = ReplaySettings {
            scope_observes_all: false,
            ..ReplaySettings::default()
        };
        let report =
            replay_with_settings(&repo, &observe_rules(), &replay_cells(), &settings, |_| {
                Verdict::NoMatch
            })
            .await
            .expect("replay");

        assert_eq!(report.total_triggers, 2);
        assert_eq!(report.gate_refusals, 2);
        assert_eq!(report.explicit_accepts, 0);
        assert_eq!(report.inferred_evaluated, 0);
        assert_eq!(
            report.gate_refusal_codes.get("no_mention"),
            Some(&1),
            "unaddressed human in a narrow scope is invisible to the gate"
        );
        assert_eq!(
            report.gate_refusal_codes.get("not_human"),
            Some(&1),
            "unaddressed bot in a narrow scope is not a candidate at all"
        );
        assert_eq!(
            report.would_accept + report.would_ignore,
            report.inferred_evaluated
        );
    }

    #[tokio::test]
    async fn explicit_admissions_are_counted_and_skip_the_assessor() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let repo = test_repo().await;
        insert_trigger(&repo, "evt-1", "alice", false, true).await;
        let counted = Arc::new(AtomicUsize::new(0));
        let counter = counted.clone();
        let cells = AdmissionCells {
            unlisted_addressed: crate::gate::Cell::Explicit,
            ..replay_cells()
        };
        let report = replay(&repo, &observe_rules(), &cells, move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            Verdict::NoMatch
        })
        .await
        .expect("replay");
        assert_eq!(report.total_triggers, 1);
        assert_eq!(report.explicit_accepts, 1, "explicit accepts in every mode");
        assert_eq!(report.inferred_evaluated, 0);
        assert_eq!(
            counted.load(Ordering::SeqCst),
            0,
            "explicit requests never spend an assessment (§5.A A5)"
        );
    }

    #[tokio::test]
    async fn observe_mode_counts_would_accept_and_would_ignore() {
        let repo = test_repo().await;
        let addressed = insert_trigger(&repo, "evt-1", "alice", false, true).await;
        let other = insert_trigger(&repo, "evt-2", "bob", false, true).await;
        let addressed_id = addressed.id.clone();
        let other_id = other.id.clone();

        let cells = replay_cells();
        let report = replay(&repo, &observe_rules(), &cells, move |trigger| {
            if trigger.id == addressed_id {
                Verdict::Match("ci-fix".into())
            } else if trigger.id == other_id {
                Verdict::NoMatch
            } else {
                panic!("unexpected trigger {trigger:?}")
            }
        })
        .await
        .expect("replay");

        assert_eq!(report.total_triggers, 2);
        assert_eq!(report.gate_refusals, 0);
        assert_eq!(report.inferred_evaluated, 2);
        assert_eq!(report.would_accept, 1, "the matched candidate would accept");
        assert_eq!(report.would_ignore, 1, "the unmatched candidate is ignored");
        assert_eq!(
            report.would_accept + report.would_ignore,
            report.inferred_evaluated,
            "report math"
        );
    }

    #[tokio::test]
    async fn mode_off_rules_ignore_every_inferred_candidate() {
        let repo = test_repo().await;
        insert_trigger(&repo, "evt-1", "alice", false, true).await;
        let off_rules = RuleSet {
            rules: vec![rule("ci-fix", RuleAcceptMode::Off)],
        };
        let report = replay(&repo, &off_rules, &replay_cells(), |_| {
            Verdict::Match("ci-fix".into())
        })
        .await
        .expect("replay");
        assert_eq!(report.inferred_evaluated, 1);
        assert_eq!(
            report.would_ignore, 1,
            "mode off ignores without assessment (§5.A A5)"
        );
        assert_eq!(report.would_accept, 0);
    }

    #[tokio::test]
    async fn a_verdict_naming_a_disabled_rule_counts_as_no_match() {
        let repo = test_repo().await;
        insert_trigger(&repo, "evt-1", "alice", false, true).await;
        let mut rules = observe_rules();
        rules.rules.push(Rule {
            enabled: false,
            ..rule("ghost", RuleAcceptMode::Auto)
        });
        let report = replay(&repo, &rules, &replay_cells(), |_| {
            Verdict::Match("ghost".into())
        })
        .await
        .expect("replay");
        assert_eq!(
            report.would_ignore, 1,
            "the model can only narrow: a disabled-rule verdict is no match"
        );
    }

    #[tokio::test]
    async fn report_math_holds_across_a_mixed_stream() {
        let repo = test_repo().await;
        // 2 inferred (addressed humans), 1 refusal (unaddressed human hits
        // the ignore cell with the default replay cells).
        insert_trigger(&repo, "evt-1", "alice", false, true).await;
        insert_trigger(&repo, "evt-2", "bob", false, true).await;
        insert_trigger(&repo, "evt-3", "carol", false, false).await;
        let report = replay(&repo, &observe_rules(), &replay_cells(), |trigger| {
            if trigger.sender_id == "alice" {
                Verdict::Match("ci-fix".into())
            } else {
                Verdict::NoMatch
            }
        })
        .await
        .expect("replay");

        assert_eq!(report.total_triggers, 3);
        assert_eq!(
            report.total_triggers,
            report.gate_refusals + report.explicit_accepts + report.inferred_evaluated
        );
        assert_eq!(report.gate_refusals, 1, "carol's unaddressed message");
        assert_eq!(report.inferred_evaluated, 2);
        assert_eq!(report.would_accept, 1);
        assert_eq!(report.would_ignore, 1);
        assert_eq!(
            report.would_accept + report.would_ignore,
            report.inferred_evaluated
        );
    }

    #[tokio::test]
    async fn no_recorded_outcomes_means_no_fabricated_agreement() {
        let repo = test_repo().await;
        insert_trigger(&repo, "evt-1", "alice", false, true).await;
        let report = replay(&repo, &observe_rules(), &replay_cells(), |_| {
            Verdict::Match("ci-fix".into())
        })
        .await
        .expect("replay");
        assert_eq!(report.would_accept, 1);
        assert_eq!(
            report.agreement_with_recorded, 0,
            "recorded outcomes are not stored yet: agreement is never fabricated"
        );
        assert!(
            report.disagreements.is_empty(),
            "recorded outcomes are not stored yet: no disagreements"
        );
    }

    #[tokio::test]
    async fn the_limit_caps_the_replayed_window() {
        let repo = test_repo().await;
        for i in 0..5 {
            insert_trigger(&repo, &format!("evt-{i}"), "alice", false, true).await;
        }
        let settings = ReplaySettings {
            limit: 2,
            ..ReplaySettings::default()
        };
        let report =
            replay_with_settings(&repo, &observe_rules(), &replay_cells(), &settings, |_| {
                Verdict::NoMatch
            })
            .await
            .expect("replay");
        assert_eq!(report.total_triggers, 2, "the window is bounded");
        assert_eq!(report.inferred_evaluated, 2);
    }

    #[tokio::test]
    async fn report_serializes_with_defaults() {
        let report = ReplayReport::default();
        let back: ReplayReport = serde_json::from_value(json!({})).expect("sparse report");
        assert_eq!(back, report, "every field carries a default");
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            json!({
                "total_triggers": 0,
                "gate_refusals": 0,
                "gate_refusal_codes": {},
                "explicit_accepts": 0,
                "inferred_evaluated": 0,
                "would_accept": 0,
                "would_ignore": 0,
                "agreement_with_recorded": 0,
                "disagreements": [],
                "compared_with_recorded": 0,
                "unscored": 0,
                "human_compared": 0,
                "human_agreements": 0,
                "human_disagreements": 0,
                "safety_relevant_misses": 0,
            })
        );
    }

    #[test]
    fn domain_policy_bridge_derives_the_global_mode() {
        // Empty rule set -> Off (mode-off ignores without assessment).
        assert_eq!(
            domain_policy_for(&RuleSet::default()).accept_mode,
            DomainAcceptMode::Off
        );
        // Observe rules -> Observe; any auto rule -> Auto.
        assert_eq!(
            domain_policy_for(&observe_rules()).accept_mode,
            DomainAcceptMode::Observe
        );
        let auto_rules = RuleSet {
            rules: vec![
                rule("a", RuleAcceptMode::Observe),
                rule("b", RuleAcceptMode::Auto),
            ],
        };
        assert_eq!(
            domain_policy_for(&auto_rules).accept_mode,
            DomainAcceptMode::Auto
        );

        // The rule content bridges 1:1 (instruction -> description+prompt).
        let policy = domain_policy_for(&observe_rules());
        assert_eq!(policy.rules.len(), 1);
        assert_eq!(policy.rules[0].id, "ci-fix");
        assert!(policy.rules[0].enabled);
        assert_eq!(policy.rules[0].prompt_instruction, "instruction for ci-fix");
        assert_eq!(policy.version, "replay");
    }

    #[tokio::test]
    async fn replay_assessor_conforms_to_the_assessor_trait_shape() {
        // The scripted provider is deterministic: same trigger, same verdict.
        let assessor = ReplayAssessor::new(|trigger: &Trigger| {
            if trigger.sender_id == "alice" {
                Verdict::Match("ci-fix".into())
            } else {
                Verdict::NoMatch
            }
        });
        let trigger = Trigger {
            id: "t".into(),
            thread_id: "th".into(),
            external_event_id: "evt".into(),
            sender_id: "alice".into(),
            sender_name: "alice".into(),
            is_bot: false,
            addresses_agent: true,
            payload: json!({}),
            payload_hash: "h".into(),
            received_at: Utc::now(),
        };
        let rules: Vec<PolicyRule> = Vec::new();
        let verdict = assessor.assess_candidate(&trigger, &rules).await;
        assert_eq!(verdict, Ok(Some("ci-fix".to_string())));
    }
}

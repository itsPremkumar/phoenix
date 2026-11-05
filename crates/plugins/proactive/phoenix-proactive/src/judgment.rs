//! Judgment: the decision about what a signal deserves.
//!
//! Three judges exist, and they are three because they answer for three different
//! failures. **Policy** decided without any model: the signal's kind and severity
//! alone determine the verdict, and its account of itself is short. **Heuristic**
//! reads the signal's context and the learned sensitivity and maps them through a
//! fixed table — cheap, inspectable, and the default. **Model** asks the configured
//! LLM for a verdict and a draft, and is optional.
//!
//! The safety rule is structural, not prompt-shaped: whatever the model returns, the
//! engine clamps it. A model verdict can lower a severity, never raise one. A model
//! proposal is clamped to its kind's tier ceiling when it becomes a [`Proposal`]. A
//! verdict of `Act` that the policy cannot honour becomes `Ask` — a card, not an
//! action. The model advises; the structure decides.

use crate::evidence::{EvidenceItem, EvidenceTrail};
use crate::feedback::SensitivityModel;
use crate::item::{Proposal, ProposalKind, Proposals, ReversibilityTier};
use crate::signal::{Severity, Signal, SignalKind};
use serde::{Deserialize, Serialize};

/// What judgment decided a signal deserves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Nothing the user needs. The signal is recorded and the brief may mention it.
    Ignore,
    /// Keep it quiet: a card the user sees when they look, no notification.
    Note,
    /// A card with a proposal, worth looking at soon.
    Suggest,
    /// A card asking for permission or a decision.
    Ask,
    /// Execute the proposal now, within the autonomous bounds.
    Act,
}

impl Verdict {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Ignore => "ignore",
            Verdict::Note => "note",
            Verdict::Suggest => "suggest",
            Verdict::Ask => "ask",
            Verdict::Act => "act",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<Verdict> {
        match value {
            "ignore" => Some(Verdict::Ignore),
            "note" => Some(Verdict::Note),
            "suggest" => Some(Verdict::Suggest),
            "ask" => Some(Verdict::Ask),
            "act" => Some(Verdict::Act),
            _ => None,
        }
    }
}

/// Who produced the judgment, recorded on the item so the user can see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Judge {
    /// The signal's kind and severity alone.
    Policy,
    /// The fixed heuristic table.
    Heuristic,
    /// The configured model, clamped by the structure.
    Model,
}

impl Judge {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Judge::Policy => "policy",
            Judge::Heuristic => "heuristic",
            Judge::Model => "model",
        }
    }
}

/// The outcome of judgment.
#[derive(Debug, Clone)]
pub struct Judgment {
    /// What the signal deserves.
    pub verdict: Verdict,
    /// The severity to write on the card. Never above the signal's own.
    pub severity: Severity,
    /// The headline.
    pub title: String,
    /// The body.
    pub body: String,
    /// Why the judgment reached this — the account of itself the user reads.
    pub rationale: String,
    /// The proposals, already clamped to their kind ceilings.
    pub proposals: Proposals,
    /// Who decided.
    pub judged_by: Judge,
    /// The evidence trail the judgment stands on. Never empty: a judgment
    /// without evidence is a hunch, and hunches do not become cards.
    pub evidence: EvidenceTrail,
}

/// The model-backed judge as the host provides it.
///
/// The engine hands over a fully-assembled prompt and expects the model's reply —
/// the whole reply, fences and all. Parsing, clamping and the fallback to the
/// heuristic stay inside this crate, where they can be tested.
pub type ModelCall = std::sync::Arc<
    dyn Fn(
            String,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>>
        + Send
        + Sync,
>;

/// The JSON shape the model is asked for.
#[derive(Debug, Deserialize)]
struct ModelVerdict {
    verdict: String,
    #[serde(default)]
    severity: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    rationale: Option<String>,
    #[serde(default)]
    proposals: Vec<ModelProposal>,
}

/// The JSON shape of one model proposal.
#[derive(Debug, Deserialize)]
struct ModelProposal {
    kind: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    args: serde_json::Value,
}

/// The heuristic judge.
pub struct HeuristicJudge;

impl HeuristicJudge {
    /// Judge a signal from its kind, its context and what has been learned.
    ///
    /// The table is small on purpose. Repetition is the one feature it weighs: a
    /// failing run seen for the first time is a suggestion, the third card about
    /// the same failing run asks for a decision, because by then the user's real
    /// choices are "fix it", "mute it" or "let it keep failing" — all of which are
    /// decisions.
    pub fn judge(signal: &Signal, sensitivity: &SensitivityModel, repeat_count: u32) -> Judgment {
        let weight = sensitivity.weight(signal.kind);
        let mut judgment = match signal.kind {
            SignalKind::ApprovalWaiting => Self::ask(
                signal,
                "An approval is waiting and the run is parked until it is answered.",
                vec![Proposal::new(
                    ProposalKind::OpenThread,
                    "Review the waiting approval",
                    ReversibilityTier::Safe,
                    signal.context.clone(),
                )],
            ),
            SignalKind::BudgetExhausted => Self::ask(
                signal,
                "The budget ran out mid-run. The run stopped where it was.",
                vec![Proposal::new(
                    ProposalKind::OpenThread,
                    "Open the stopped run",
                    ReversibilityTier::Safe,
                    signal.context.clone(),
                )],
            ),
            SignalKind::RunFailed if repeat_count >= 3 => Self::ask(
                signal,
                "This run has failed repeatedly. Decide: fix it, mute it, or let it keep failing.",
                vec![
                    Proposal::new(
                        ProposalKind::OpenThread,
                        "Open the failing run",
                        ReversibilityTier::Safe,
                        signal.context.clone(),
                    ),
                    Proposal::new(
                        ProposalKind::CreateAutomation,
                        "Schedule a watch on this failure",
                        ReversibilityTier::Reversible,
                        signal.context.clone(),
                    ),
                ],
            ),
            SignalKind::RunFailed
            | SignalKind::AutomationFailed
            | SignalKind::StalledRun
            | SignalKind::ToolErrorSpike
            | SignalKind::CapabilityDenied => Self::suggest(
                signal,
                vec![
                    Proposal::new(
                        ProposalKind::OpenThread,
                        "Open the affected run",
                        ReversibilityTier::Safe,
                        signal.context.clone(),
                    ),
                    Proposal::new(
                        ProposalKind::WriteMemory,
                        "Note this failure pattern for future runs",
                        ReversibilityTier::Reversible,
                        signal.context.clone(),
                    ),
                ],
            ),
            SignalKind::RunCompleted => Self::note(
                signal,
                "Finished without incident; the next brief will carry it.",
                vec![Proposal::new(
                    ProposalKind::OpenThread,
                    "Open the finished run",
                    ReversibilityTier::Safe,
                    signal.context.clone(),
                )],
            ),
            SignalKind::RunCancelled => Self::note(
                signal,
                "A run was cancelled. Recorded for the brief.",
                vec![],
            ),
            SignalKind::DiskPressure => Self::suggest(
                signal,
                vec![Proposal::new(
                    ProposalKind::RunToolApproval,
                    "Prepare a cleanup and ask before running it",
                    ReversibilityTier::EffortToReverse,
                    signal.context.clone(),
                )],
            ),
            SignalKind::DeadlineApproaching => Self::ask(
                signal,
                "A deadline is close. Decide what happens before it passes.",
                vec![Proposal::new(
                    ProposalKind::OpenThread,
                    "Open what is due",
                    ReversibilityTier::Safe,
                    signal.context.clone(),
                )],
            ),
            SignalKind::ResourceThreshold => Self::suggest(
                signal,
                vec![Proposal::new(
                    ProposalKind::OpenThread,
                    "Inspect the resource trend",
                    ReversibilityTier::Safe,
                    signal.context.clone(),
                )],
            ),
            SignalKind::AnomalyDetected => Self::suggest(
                signal,
                vec![
                    Proposal::new(
                        ProposalKind::OpenThread,
                        "Inspect the anomaly",
                        ReversibilityTier::Safe,
                        signal.context.clone(),
                    ),
                    Proposal::new(
                        ProposalKind::WriteMemory,
                        "Record the baseline shift for future runs",
                        ReversibilityTier::Reversible,
                        signal.context.clone(),
                    ),
                ],
            ),
            SignalKind::GoalDiscrepancy => Self::ask(
                signal,
                "A goal is not holding. Decide: fix the state, or change the goal.",
                vec![
                    Proposal::new(
                        ProposalKind::OpenThread,
                        "Open the goal",
                        ReversibilityTier::Safe,
                        signal.context.clone(),
                    ),
                    Proposal::new(
                        ProposalKind::CreateAutomation,
                        "Schedule a watch on this goal",
                        ReversibilityTier::Reversible,
                        signal.context.clone(),
                    ),
                ],
            ),
            SignalKind::SecurityAlert => Self::ask(
                signal,
                "A security event never acts autonomously. Review it now.",
                vec![Proposal::new(
                    ProposalKind::OpenThread,
                    "Open the security alert",
                    ReversibilityTier::Safe,
                    signal.context.clone(),
                )],
            ),
            SignalKind::HeartbeatMissed => Self::suggest(
                signal,
                vec![Proposal::new(
                    ProposalKind::OpenThread,
                    "Check the missed heartbeat",
                    ReversibilityTier::Safe,
                    signal.context.clone(),
                )],
            ),
            SignalKind::PredictionReady => Self::note(
                signal,
                "A prediction was formed; the brief will carry it.",
                vec![],
            ),
            SignalKind::DataStale => Self::note(
                signal,
                "A data source went stale. Recorded for the brief.",
                vec![],
            ),
            SignalKind::ExternalWebhook => {
                Self::note(signal, "A webhook arrived. Recorded for the brief.", vec![])
            }
            SignalKind::HumanResponseArrived => Self::note(
                signal,
                "An approval was answered. Recorded for the brief.",
                vec![],
            ),
            SignalKind::WatchTriggered | SignalKind::Custom | SignalKind::BriefDue => {
                Self::suggest(
                    signal,
                    vec![Proposal::new(
                        ProposalKind::OpenThread,
                        "Open what the watch matched",
                        ReversibilityTier::Safe,
                        signal.context.clone(),
                    )],
                )
            }
        };
        if weight >= 1.3 && judgment.verdict == Verdict::Note {
            // A kind the user consistently accepts has earned the bump from a quiet
            // note to a suggestion.
            judgment.verdict = Verdict::Suggest;
            judgment
                .rationale
                .push_str(" (raised from a note: this kind is usually accepted)");
        }
        judgment
    }

    fn suggest(signal: &Signal, proposals: Vec<Proposal>) -> Judgment {
        Judgment {
            verdict: Verdict::Suggest,
            severity: signal.severity,
            title: signal.summary.clone(),
            body: signal.detail.clone(),
            rationale: "worth a card: the kind and its context say the user will want this soon"
                .into(),
            proposals: Proposals(proposals),
            judged_by: Judge::Heuristic,
            evidence: evidence_for_signal(signal),
        }
    }

    fn ask(signal: &Signal, why: &str, proposals: Vec<Proposal>) -> Judgment {
        Judgment {
            verdict: Verdict::Ask,
            severity: signal.severity,
            title: signal.summary.clone(),
            body: signal.detail.clone(),
            rationale: why.into(),
            proposals: Proposals(proposals),
            judged_by: Judge::Heuristic,
            evidence: evidence_for_signal(signal),
        }
    }

    fn note(signal: &Signal, why: &str, proposals: Vec<Proposal>) -> Judgment {
        Judgment {
            verdict: Verdict::Note,
            severity: Severity::Info.min(signal.severity),
            title: signal.summary.clone(),
            body: signal.detail.clone(),
            rationale: why.into(),
            proposals: Proposals(proposals),
            judged_by: Judge::Heuristic,
            evidence: evidence_for_signal(signal),
        }
    }
}

/// The evidence any judgment about a signal starts with: the signal itself,
/// weighted by its severity. The trail grows as watches, insights and
/// predictions reinforce it.
fn evidence_for_signal(signal: &Signal) -> EvidenceTrail {
    let mut trail = EvidenceTrail::new();
    let weight = match signal.severity {
        Severity::Urgent => 0.9,
        Severity::Notable => 0.6,
        Severity::Info => 0.3,
    };
    trail.push(EvidenceItem::new(
        "signal",
        signal.signature.clone(),
        signal.summary.clone(),
        weight,
    ));
    trail
}

/// Build the prompt the model judge receives.
///
/// The prompt carries the signal, the sensitivity the agent has learned, the recent
/// history so the model does not re-raise what was already declined, and the rules
/// it is bound by. The rules are restated in the prompt for the model's benefit and
/// enforced in code regardless of what the model says.
pub fn build_model_prompt(
    signal: &Signal,
    sensitivity: &SensitivityModel,
    repeat_count: u32,
    recent_declined: &[String],
) -> String {
    build_model_prompt_with_context(
        signal,
        sensitivity,
        repeat_count,
        recent_declined,
        "(no insights yet)",
    )
}

/// The full prompt, including what the engine has come to believe about the
/// installation. The insights are context for the model's advice only — the
/// structural clamps run in code afterwards, whatever the model says.
pub fn build_model_prompt_with_context(
    signal: &Signal,
    sensitivity: &SensitivityModel,
    repeat_count: u32,
    recent_declined: &[String],
    insights_summary: &str,
) -> String {
    let kind_rules = if signal.kind.autonomous_eligible() {
        "This kind MAY end in \"act\", but only for a proposal of tier `safe` or `reversible`. \
         Anything harder to undo must be \"ask\"."
    } else {
        "This kind may NOT end in \"act\". Choose from ignore, note, suggest or ask."
    };
    format!(
        "You are the judgment layer of a proactive agent. A signal arrived. Decide what the \
         user deserves.\n\n\
         SIGNAL\nkind: {kind}\nseverity: {severity}\nsummary: {summary}\ndetail: {detail}\n\
         occurrences of this signature recently: {repeats}\n\n\
         WHAT THE USER HAS TAUGHT US\n{sensitivity}\n\n\
         WHAT THE ENGINE HAS COME TO BELIEVE\n{insights}\n\n\
         RECENTLY DECLINED (do not re-raise without new information)\n{declined}\n\n\
         RULES\n\
         - Answer with ONE JSON object and nothing else.\n\
         - Shape: {{\"verdict\":\"ignore|note|suggest|ask|act\",\"severity\":\"info|notable|urgent\",\
         \"title\":\"...\",\"body\":\"...\",\"rationale\":\"...\",\"proposals\":[\
         {{\"kind\":\"open_thread|write_memory|create_automation|run_tool_approval|show_brief\",\
         \"label\":\"...\",\"tier\":\"safe|reversible|effort_to_reverse|irreversible\",\"args\":{{}}}}]}}\n\
         - You may lower the severity, never raise it.\n\
         - {kind_rules}\n\
         - Prefer \"ignore\" for anything the last brief already covered.\n\
         - The title is one line. The body says what happened and what is proposed.\n\n\
         JSON:",
        kind = signal.kind.as_str(),
        severity = signal.severity.as_str(),
        summary = signal.summary,
        detail = if signal.detail.is_empty() { "(none)" } else { &signal.detail },
        repeats = repeat_count,
        sensitivity = sensitivity_summary(sensitivity),
        declined = if recent_declined.is_empty() {
            "(none)".to_string()
        } else {
            recent_declined.iter().take(10).cloned().collect::<Vec<_>>().join("; ")
        },
        insights = insights_summary,
        kind_rules = kind_rules,
    )
}

/// A one-line account of what has been learned, for the prompt.
fn sensitivity_summary(sensitivity: &SensitivityModel) -> String {
    if sensitivity.kinds.is_empty() {
        return "(no decisions recorded yet)".into();
    }
    let mut parts = Vec::new();
    for (kind, stats) in &sensitivity.kinds {
        parts.push(format!(
            "{}: {} accepted, {} rejected, {} ignored",
            kind, stats.accepted, stats.rejected, stats.ignored
        ));
    }
    parts.join("; ")
}

/// Parse the model's reply into a clamped judgment.
///
/// Anything the model may not do — raise a severity, propose an unknown kind, end
/// in `act` for an ineligible kind — is clamped or refused here, and the fallback
/// for an unparseable reply is the heuristic judgment, never silence.
pub fn parse_model_verdict(
    reply: &str,
    signal: &Signal,
    sensitivity: &SensitivityModel,
    repeat_count: u32,
) -> Judgment {
    let fallback = HeuristicJudge::judge(signal, sensitivity, repeat_count);
    let stripped = strip_fences(reply);
    let Ok(parsed) = serde_json::from_str::<ModelVerdict>(&stripped) else {
        return fallback;
    };
    let Some(verdict) = Verdict::parse(&parsed.verdict) else {
        return fallback;
    };
    // The model may quiet a signal, never raise it.
    let severity = parsed
        .severity
        .as_deref()
        .and_then(Severity::parse)
        .map(|severity| severity.min(signal.severity))
        .unwrap_or(signal.severity);
    // An `act` for an ineligible kind becomes an `ask`. The eligibility check runs
    // again in the engine against the operator's autonomous mode; this is the
    // model-side half of the clamp.
    let verdict = if verdict == Verdict::Act && !signal.kind.autonomous_eligible() {
        Verdict::Ask
    } else {
        verdict
    };
    let proposals = Proposals(
        parsed
            .proposals
            .into_iter()
            .filter_map(|proposal| {
                let kind = parse_proposal_kind(&proposal.kind)?;
                let requested = proposal
                    .tier
                    .as_deref()
                    .and_then(ReversibilityTier::parse)
                    .unwrap_or(ReversibilityTier::Safe);
                Some(Proposal::new(
                    kind,
                    proposal
                        .label
                        .unwrap_or_else(|| kind_label(kind).to_string()),
                    requested,
                    proposal.args,
                ))
            })
            .collect(),
    );
    Judgment {
        verdict,
        severity,
        title: parsed
            .title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| signal.summary.clone()),
        body: parsed.body.unwrap_or_else(|| signal.detail.clone()),
        rationale: parsed
            .rationale
            .unwrap_or_else(|| "the model judged this worth surfacing".into()),
        proposals,
        judged_by: Judge::Model,
        evidence: evidence_for_signal(signal),
    }
}

fn parse_proposal_kind(value: &str) -> Option<ProposalKind> {
    match value {
        "open_thread" => Some(ProposalKind::OpenThread),
        "write_memory" => Some(ProposalKind::WriteMemory),
        "create_automation" => Some(ProposalKind::CreateAutomation),
        "run_tool_approval" => Some(ProposalKind::RunToolApproval),
        "show_brief" => Some(ProposalKind::ShowBrief),
        _ => None,
    }
}

fn kind_label(kind: ProposalKind) -> &'static str {
    match kind {
        ProposalKind::OpenThread => "Open the related thread",
        ProposalKind::WriteMemory => "Write a memory",
        ProposalKind::CreateAutomation => "Create an automation",
        ProposalKind::RunToolApproval => "Prepare a tool call for approval",
        ProposalKind::ShowBrief => "Include in the next brief",
    }
}

/// Strip one Markdown fence, tolerating prose the model added around the JSON.
fn strip_fences(reply: &str) -> String {
    let trimmed = reply.trim();
    if let Some(start) = trimmed.find('{') {
        if let Some(end) = trimmed.rfind('}') {
            if end > start {
                return trimmed[start..=end].to_string();
            }
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedback::FeedbackDecision;

    fn signal(kind: SignalKind) -> Signal {
        let mut signal = Signal::new(kind, "sig:test", "something happened");
        signal.detail = "the longer account".into();
        signal
    }

    #[test]
    fn approval_waiting_asks() {
        let judgment = HeuristicJudge::judge(
            &signal(SignalKind::ApprovalWaiting),
            &SensitivityModel::default(),
            0,
        );
        assert_eq!(judgment.verdict, Verdict::Ask);
        assert_eq!(judgment.judged_by, Judge::Heuristic);
    }

    #[test]
    fn repeated_failure_escalates_to_ask() {
        let once = HeuristicJudge::judge(
            &signal(SignalKind::RunFailed),
            &SensitivityModel::default(),
            1,
        );
        assert_eq!(once.verdict, Verdict::Suggest);
        let thrice = HeuristicJudge::judge(
            &signal(SignalKind::RunFailed),
            &SensitivityModel::default(),
            3,
        );
        assert_eq!(thrice.verdict, Verdict::Ask);
    }

    #[test]
    fn completed_run_is_a_note() {
        let judgment = HeuristicJudge::judge(
            &signal(SignalKind::RunCompleted),
            &SensitivityModel::default(),
            0,
        );
        assert_eq!(judgment.verdict, Verdict::Note);
        assert_eq!(judgment.severity, Severity::Info);
    }

    #[test]
    fn trusted_kind_raises_notes_to_suggestions() {
        let mut sensitivity = SensitivityModel::default();
        for _ in 0..8 {
            sensitivity.record(SignalKind::RunCompleted, FeedbackDecision::Accept);
        }
        let judgment = HeuristicJudge::judge(&signal(SignalKind::RunCompleted), &sensitivity, 0);
        assert_eq!(judgment.verdict, Verdict::Suggest);
    }

    #[test]
    fn model_verdict_is_clamped() {
        let reply = serde_json::json!({
            "verdict": "act",
            "severity": "urgent",
            "title": "from the model",
            "body": "b",
            "rationale": "r",
            "proposals": [
                {"kind": "write_memory", "label": "remember", "tier": "irreversible", "args": {}}
            ]
        })
        .to_string();
        // RunCompleted is not autonomous-eligible and the model tried to raise
        // the severity to urgent over an Info signal. Both are clamped.
        let judgment = parse_model_verdict(
            &reply,
            &signal(SignalKind::RunCompleted),
            &SensitivityModel::default(),
            0,
        );
        assert_eq!(judgment.verdict, Verdict::Ask);
        assert_eq!(judgment.severity, Severity::Info);
        assert_eq!(judgment.judged_by, Judge::Model);
        assert_eq!(
            judgment.proposals.highest_tier(),
            ReversibilityTier::Reversible
        );
    }

    #[test]
    fn model_junk_falls_back_to_heuristic() {
        let judgment = parse_model_verdict(
            "I am not sure what you want.",
            &signal(SignalKind::RunFailed),
            &SensitivityModel::default(),
            0,
        );
        assert_eq!(judgment.judged_by, Judge::Heuristic);
    }

    #[test]
    fn model_verdict_act_for_eligible_kind_survives() {
        let reply = serde_json::json!({
            "verdict": "act",
            "severity": "notable",
            "title": "t",
            "body": "b",
            "rationale": "r",
            "proposals": [
                {"kind": "write_memory", "label": "remember", "tier": "reversible", "args": {}}
            ]
        })
        .to_string();
        let judgment = parse_model_verdict(
            &reply,
            &signal(SignalKind::RunFailed),
            &SensitivityModel::default(),
            0,
        );
        assert_eq!(judgment.verdict, Verdict::Act);
    }

    #[test]
    fn prompt_carries_the_rules() {
        let prompt = build_model_prompt(
            &signal(SignalKind::ApprovalWaiting),
            &SensitivityModel::default(),
            0,
            &[],
        );
        assert!(prompt.contains("may NOT end in \"act\""));
        let prompt = build_model_prompt(
            &signal(SignalKind::RunFailed),
            &SensitivityModel::default(),
            2,
            &["declined one".to_string()],
        );
        assert!(prompt.contains("MAY end in \"act\""));
        assert!(prompt.contains("declined one"));
    }

    #[test]
    fn prompt_carries_insights_when_given() {
        let prompt = build_model_prompt_with_context(
            &signal(SignalKind::RunFailed),
            &SensitivityModel::default(),
            0,
            &[],
            "- [failure_pattern] nightly sync fails on tuesdays (confidence 0.70, support 4)",
        );
        assert!(prompt.contains("WHAT THE ENGINE HAS COME TO BELIEVE"));
        assert!(prompt.contains("nightly sync fails on tuesdays"));
    }

    #[test]
    fn every_judgment_carries_evidence() {
        for kind in [
            SignalKind::RunFailed,
            SignalKind::SecurityAlert,
            SignalKind::GoalDiscrepancy,
            SignalKind::PredictionReady,
        ] {
            let judgment = HeuristicJudge::judge(&signal(kind), &SensitivityModel::default(), 0);
            assert!(
                !judgment.evidence.is_empty(),
                "{kind:?} judgment had no evidence"
            );
        }
    }

    #[test]
    fn security_alerts_ask_and_never_act() {
        let judgment = HeuristicJudge::judge(
            &signal(SignalKind::SecurityAlert),
            &SensitivityModel::default(),
            0,
        );
        assert_eq!(judgment.verdict, Verdict::Ask);
        assert!(judgment.rationale.contains("never acts autonomously"));
    }

    #[test]
    fn goal_discrepancy_asks_for_a_decision() {
        let judgment = HeuristicJudge::judge(
            &signal(SignalKind::GoalDiscrepancy),
            &SensitivityModel::default(),
            0,
        );
        assert_eq!(judgment.verdict, Verdict::Ask);
        assert!(judgment
            .proposals
            .0
            .iter()
            .any(|proposal| proposal.kind == ProposalKind::CreateAutomation));
    }

    #[test]
    fn predictions_and_webhooks_stay_quiet_notes() {
        for kind in [
            SignalKind::PredictionReady,
            SignalKind::DataStale,
            SignalKind::ExternalWebhook,
            SignalKind::HumanResponseArrived,
        ] {
            let judgment = HeuristicJudge::judge(&signal(kind), &SensitivityModel::default(), 0);
            assert_eq!(
                judgment.verdict,
                Verdict::Note,
                "{kind:?} should stay a note"
            );
            assert_eq!(judgment.severity, Severity::Info);
        }
    }
}

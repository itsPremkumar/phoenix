use serde::{Deserialize, Serialize};

use crate::attention::{AttentionContext, AttentionLedger};
use crate::item::ReversibilityTier;
use crate::judgment::{Judgment, Verdict};
use crate::signal::{Severity, Signal};

pub const SCORE_VERSION: i64 = 2;

pub const WEIGHT_URGENCY: f64 = 0.30;
pub const WEIGHT_IMPACT: f64 = 0.25;
pub const WEIGHT_TRUST: f64 = 0.25;
pub const WEIGHT_SAFETY: f64 = 0.20;

#[derive(Debug, Clone)]
pub struct Candidate {
    pub signal: Signal,
    pub judgment: Judgment,
    pub p_accept: f64,
    pub attention_cost: f64,
    pub moment_score: Option<f64>,
}

impl Candidate {
    pub fn impact(&self) -> f64 {
        let severity_impact: f64 = match self.signal.severity {
            Severity::Info => 0.2,
            Severity::Notable => 0.5,
            Severity::Urgent => 0.9,
        };
        let verdict_impact: f64 = match self.judgment.verdict {
            Verdict::Ignore => 0.0,
            Verdict::Note => 0.1,
            Verdict::Suggest => 0.4,
            Verdict::Ask => 0.8,
            Verdict::Act => 0.9,
        };
        ((severity_impact + verdict_impact) / 2.0).clamp(0.0, 1.0)
    }

    pub fn risk(&self) -> f64 {
        match self.judgment.proposals.highest_tier() {
            ReversibilityTier::Safe => 0.0,
            ReversibilityTier::Reversible => 0.25,
            ReversibilityTier::EffortToReverse => 0.6,
            ReversibilityTier::Irreversible => 1.0,
        }
    }

    pub fn urgency(&self) -> f64 {
        match self.signal.severity {
            Severity::Info => 0.2,
            Severity::Notable => 0.6,
            Severity::Urgent => 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    pub signature: String,
    pub title: String,
    pub priority: f64,
    pub attention_cost: f64,
    pub score_version: i64,
    pub rationale: String,
}

pub fn score(candidate: &Candidate) -> Scored {
    let urgency = candidate.urgency();
    let impact = candidate.impact();
    let trust = candidate.p_accept.clamp(0.0, 1.0);
    let safety = 1.0 - candidate.risk();
    let moment_penalty = match candidate.moment_score {
        Some(score) if score < 0.4 => 0.5,
        Some(_) | None => 0.0,
    };
    let core = WEIGHT_URGENCY * urgency
        + WEIGHT_IMPACT * impact
        + WEIGHT_TRUST * trust * (1.0 - moment_penalty)
        + WEIGHT_SAFETY * safety;
    let penalty = 0.5 * candidate.attention_cost.clamp(0.0, 1.0);
    let priority = (100.0 * core * (1.0 - penalty)).clamp(0.0, 100.0);
    let rationale = format!(
        "urgency {urgency:.2} × 30%, impact {impact:.2} × 25%, trust {trust:.2} × 25% (moment penalty ×{}), safety {safety:.2} × 20%, attention cost {:.2} subtracted at half weight; score version {SCORE_VERSION}",
        if moment_penalty > 0.0 { 0.5 } else { 1.0 },
        candidate.attention_cost,
    );
    Scored {
        signature: candidate.signal.signature.clone(),
        title: candidate.judgment.title.clone(),
        priority,
        attention_cost: candidate.attention_cost,
        score_version: SCORE_VERSION,
        rationale,
    }
}

pub const EMIT_FLOOR: f64 = 45.0;

#[derive(Debug, Clone, Default)]
pub struct ArbitrationOutput {
    pub emitted: Vec<(Candidate, Scored)>,
    pub batched: Vec<(Candidate, Scored)>,
    pub deferred: Vec<(Candidate, Scored)>,
}

impl ArbitrationOutput {
    pub fn is_no_action_needed(&self) -> bool {
        self.emitted.is_empty() && self.batched.is_empty()
    }
}

pub fn arbitrate(
    candidates: Vec<Candidate>,
    attention: &AttentionContext,
    ledger: &AttentionLedger,
    max_emit: usize,
) -> ArbitrationOutput {
    let _ = attention;
    let budget = max_emit.min(ledger.budget_left() as usize);
    let mut scored: Vec<(Candidate, Scored)> = candidates
        .into_iter()
        .filter(|candidate| candidate.judgment.verdict != Verdict::Ignore)
        .map(|candidate| {
            let priority = score(&candidate);
            (candidate, priority)
        })
        .collect();
    scored.sort_by(|a, b| {
        b.1.priority
            .partial_cmp(&a.1.priority)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut output = ArbitrationOutput::default();
    for (candidate, priority) in scored {
        let wrong_moment = matches!(candidate.moment_score, Some(score) if score < 0.4);
        if candidate.judgment.verdict == Verdict::Note
            || wrong_moment
            || output.emitted.len() >= budget
            || priority.priority < EMIT_FLOOR
        {
            if priority.priority >= EMIT_FLOOR / 2.0 {
                output.batched.push((candidate, priority));
            } else {
                output.deferred.push((candidate, priority));
            }
        } else {
            output.emitted.push((candidate, priority));
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::EvidenceTrail;
    use crate::item::{Proposal, ProposalKind, Proposals};
    use crate::judgment::Judge;
    use crate::signal::SignalKind;

    fn candidate(
        kind: SignalKind,
        severity: Severity,
        verdict: Verdict,
        tier: ReversibilityTier,
        attention_cost: f64,
    ) -> Candidate {
        let mut signal = Signal::new(kind, "test-sig", "something happened");
        signal.severity = severity;
        let proposals = Proposals(vec![Proposal::new(
            ProposalKind::RunToolApproval,
            "do",
            tier,
            serde_json::json!({}),
        )]);
        let judgment = Judgment {
            verdict,
            severity,
            title: "a title".into(),
            body: "a body".into(),
            rationale: "why".into(),
            proposals,
            judged_by: Judge::Heuristic,
            evidence: EvidenceTrail::new(),
        };
        Candidate {
            signal,
            judgment,
            p_accept: 0.5,
            attention_cost,
            moment_score: None,
        }
    }

    #[test]
    fn higher_severity_scores_higher_all_else_equal() {
        let notable = score(&candidate(
            SignalKind::RunFailed,
            Severity::Notable,
            Verdict::Suggest,
            ReversibilityTier::Safe,
            0.2,
        ));
        let urgent = score(&candidate(
            SignalKind::RunFailed,
            Severity::Urgent,
            Verdict::Suggest,
            ReversibilityTier::Safe,
            0.2,
        ));
        assert!(urgent.priority > notable.priority);
        assert_eq!(urgent.score_version, SCORE_VERSION);
        assert!(urgent.rationale.contains("score version 2"));
    }

    #[test]
    fn attention_cost_lowers_the_score() {
        let quiet = score(&candidate(
            SignalKind::RunFailed,
            Severity::Notable,
            Verdict::Suggest,
            ReversibilityTier::Safe,
            0.1,
        ));
        let hostile = score(&candidate(
            SignalKind::RunFailed,
            Severity::Notable,
            Verdict::Suggest,
            ReversibilityTier::Safe,
            0.9,
        ));
        assert!(hostile.priority < quiet.priority);
    }

    #[test]
    fn wrong_moment_batches_even_a_good_card() {
        let mut good = candidate(
            SignalKind::RunFailed,
            Severity::Notable,
            Verdict::Suggest,
            ReversibilityTier::Safe,
            0.1,
        );
        good.moment_score = Some(0.2);
        let output = arbitrate(
            vec![good],
            &AttentionContext::default(),
            &AttentionLedger::new(10, chrono::Local::now()),
            5,
        );
        assert!(output.emitted.is_empty());
        assert_eq!(output.batched.len(), 1);
    }

    #[test]
    fn notes_never_interrupt() {
        let note = candidate(
            SignalKind::RunCompleted,
            Severity::Info,
            Verdict::Note,
            ReversibilityTier::Safe,
            0.0,
        );
        let output = arbitrate(
            vec![note],
            &AttentionContext::default(),
            &AttentionLedger::new(10, chrono::Local::now()),
            5,
        );
        assert!(output.emitted.is_empty());
        assert_eq!(output.batched.len(), 1);
    }

    #[test]
    fn budget_limits_emission_and_the_best_come_first() {
        let candidates: Vec<Candidate> = (0..5)
            .map(|i| {
                let mut signal = Signal::new(
                    SignalKind::RunFailed,
                    format!("sig-{i}"),
                    format!("failure {i}"),
                );
                signal.severity = Severity::Notable;
                Candidate {
                    judgment: Judgment {
                        verdict: Verdict::Suggest,
                        severity: Severity::Notable,
                        title: format!("failure {i}"),
                        body: String::new(),
                        rationale: String::new(),
                        proposals: Proposals(vec![]),
                        judged_by: Judge::Heuristic,
                        evidence: EvidenceTrail::new(),
                    },
                    signal,
                    p_accept: 0.5 + f64::from(i) * 0.1,
                    attention_cost: 0.1,
                    moment_score: None,
                }
            })
            .collect();
        let ledger = AttentionLedger::new(2, chrono::Local::now());
        let output = arbitrate(candidates, &AttentionContext::default(), &ledger, 5);
        assert_eq!(output.emitted.len(), 2);
        assert!(output.emitted[0].1.priority >= output.emitted[1].1.priority);
        assert!(!output.batched.is_empty());
    }

    #[test]
    fn nothing_worth_saying_is_first_class() {
        let mut silent = candidate(
            SignalKind::RunCompleted,
            Severity::Info,
            Verdict::Note,
            ReversibilityTier::Safe,
            0.5,
        );
        silent.judgment.verdict = Verdict::Ignore;
        let output = arbitrate(
            vec![silent],
            &AttentionContext::default(),
            &AttentionLedger::new(0, chrono::Local::now()),
            3,
        );
        assert!(output.is_no_action_needed());
        assert_eq!(output.deferred.len(), 0);
    }
}

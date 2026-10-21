//! The councils: several perspectives, one report.
//!
//! A council asks the same question of several models and reports what each of them said.
//! It is the mixture's sibling with a different job: the mixture gathers answers, the
//! council gathers judgements.
//!
//! Three rules shape the report:
//!
//! * **The verdicts stay separate.** A council that averaged the answers into one number
//!   would hide the disagreement that matters most.
//! * **The agreement is measured, not claimed.** The report says how many perspectives
//!   agreed and how many disagreed, and a disagreement is never presented as a consensus.
//! * **A failed perspective is a perspective.** A model that could not answer is reported
//!   with its reason, never dropped.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use phoenix_core::redact;

use crate::{Completer, CompletionRequest};

/// One model's judgement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// The model that judged.
    pub model: String,
    /// The judgement: `supports`, `opposes` or `unsure`.
    pub stance: Stance,
    /// The reason the model gave.
    pub reason: String,
    /// Whether the model answered at all.
    pub ok: bool,
    /// Why the model could not answer, when it could not.
    pub error: Option<String>,
}

/// A judgement's stance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    /// The perspective supports the claim.
    Supports,
    /// The perspective opposes the claim.
    Opposes,
    /// The perspective could not decide.
    Unsure,
}

impl Stance {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Stance::Supports => "supports",
            Stance::Opposes => "opposes",
            Stance::Unsure => "unsure",
        }
    }

    /// Parse a stance name.
    pub fn parse(raw: &str) -> Option<Stance> {
        match raw.trim() {
            "supports" | "support" | "yes" => Some(Stance::Supports),
            "opposes" | "oppose" | "no" => Some(Stance::Opposes),
            "unsure" | "unknown" => Some(Stance::Unsure),
            _ => None,
        }
    }
}

/// The report of one council.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Council {
    /// The question the council answered.
    pub question: String,
    /// What each model said.
    pub verdicts: Vec<Verdict>,
    /// The number of perspectives that supported the claim.
    pub supporting: usize,
    /// The number that opposed it.
    pub opposing: usize,
    /// The number that could not decide.
    pub unsure: usize,
    /// The number that could not answer.
    pub failed: usize,
    /// Whether the perspectives agreed.
    pub consensus: bool,
    /// The redactions that were applied before the answers were aggregated.
    pub redactions: Vec<String>,
}

impl Council {
    /// The JSON shape of the report.
    pub fn to_json(&self) -> Value {
        json!({
            "question": self.question,
            "verdicts": self
                .verdicts
                .iter()
                .map(|verdict| {
                    json!({
                        "model": verdict.model,
                        "stance": verdict.stance.as_str(),
                        "reason": verdict.reason,
                        "ok": verdict.ok,
                        "error": verdict.error,
                    })
                })
                .collect::<Vec<_>>(),
            "supporting": self.supporting,
            "opposing": self.opposing,
            "unsure": self.unsure,
            "failed": self.failed,
            "consensus": self.consensus,
            "redactions": self.redactions,
        })
    }

    /// The report as text.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for verdict in &self.verdicts {
            if verdict.ok {
                out.push_str(&format!(
                    "[{}] {} — {}\n",
                    verdict.model,
                    verdict.stance.as_str(),
                    verdict.reason
                ));
            } else {
                out.push_str(&format!(
                    "[{}] failed: {}\n",
                    verdict.model,
                    verdict.error.as_deref().unwrap_or("unknown reason")
                ));
            }
        }
        out.push_str(&format!(
            "\n{} supporting, {} opposing, {} unsure, {} failed; consensus: {}\n",
            self.supporting,
            self.opposing,
            self.unsure,
            self.failed,
            self.consensus
        ));
        out
    }
}

/// The instruction the council answers.
pub const COUNCIL_SYSTEM: &str = "\
You are one perspective of a council. Judge the question that is asked of you against \
the evidence you are given. Answer with exactly one JSON object and nothing else: \
{\"stance\":\"supports|opposes|unsure\",\"reason\":\"one sentence\"}. \
Answer `unsure` when the evidence does not decide the question. Do not repeat the \
question, and do not answer with anything but the JSON object.";

/// The council: several models, one question, one report.
pub struct CouncilEngine {
    models: Vec<String>,
    completer: Arc<dyn Completer>,
}

impl CouncilEngine {
    /// Build the council over a list of models.
    pub fn new(models: Vec<String>, completer: Arc<dyn Completer>) -> Self {
        Self { models, completer }
    }

    /// The models the council asks.
    pub fn models(&self) -> &[String] {
        &self.models
    }

    /// Ask the question and collect the judgements.
    pub async fn run(&self, question: &str, evidence: &str) -> Council {
        let mut verdicts = Vec::new();
        let mut redactions = Vec::new();
        for model in &self.models {
            let request = CompletionRequest {
                system: COUNCIL_SYSTEM.to_string(),
                user: format!("Question: {question}\n\nEvidence:\n{evidence}"),
                max_tokens: 600,
            };
            match self.completer.complete(model, &request).await {
                Ok(response) => {
                    let (content, kinds) = redact(&response.content);
                    for kind in kinds {
                        if !redactions.contains(&kind) {
                            redactions.push(kind);
                        }
                    }
                    let (stance, reason) = parse_verdict(&content);
                    verdicts.push(Verdict {
                        model: model.clone(),
                        stance,
                        reason,
                        ok: true,
                        error: None,
                    });
                }
                Err(error) => {
                    // A model that could not answer is a perspective too.
                    verdicts.push(Verdict {
                        model: model.clone(),
                        stance: Stance::Unsure,
                        reason: String::new(),
                        ok: false,
                        error: Some(error.to_string()),
                    });
                }
            }
        }
        let supporting = verdicts
            .iter()
            .filter(|verdict| verdict.ok && verdict.stance == Stance::Supports)
            .count();
        let opposing = verdicts
            .iter()
            .filter(|verdict| verdict.ok && verdict.stance == Stance::Opposes)
            .count();
        let unsure = verdicts
            .iter()
            .filter(|verdict| verdict.ok && verdict.stance == Stance::Unsure)
            .count();
        let failed = verdicts.iter().filter(|verdict| !verdict.ok).count();
        // The consensus is a measurement: every perspective that answered said the same
        // thing, and at least one of them answered.
        let answered = supporting + opposing + unsure;
        let consensus = answered > 0 && (supporting == answered || opposing == answered);
        Council {
            question: question.to_string(),
            verdicts,
            supporting,
            opposing,
            unsure,
            failed,
            consensus,
            redactions,
        }
    }
}

/// Parse a perspective's answer.
fn parse_verdict(content: &str) -> (Stance, String) {
    let Some(json) = extract_json(content) else {
        return (Stance::Unsure, "the perspective did not answer with JSON".into());
    };
    let Ok(parsed) = serde_json::from_str::<Value>(json) else {
        return (Stance::Unsure, "the perspective's JSON was not valid".into());
    };
    let stance = parsed
        .get("stance")
        .and_then(Value::as_str)
        .and_then(Stance::parse)
        .unwrap_or(Stance::Unsure);
    let reason = parsed
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(400)
        .collect::<String>();
    (stance, reason)
}

/// Extract the first JSON object from an answer.
fn extract_json(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (start < end).then_some(&text[start..=end])
}

/// The epistemic check: does the evidence support the claim?
///
/// The check is against a ground truth the operator provides, not against a model's
/// opinion: a claim that the ground truth does not cover is `unknown`, not `false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Belief {
    /// The claim.
    pub claim: String,
    /// What the ground truth says: `supported`, `contradicted` or `unknown`.
    pub status: BeliefStatus,
    /// The ground-truth entry that decided it.
    pub evidence: Option<String>,
}

/// The state of a claim against the ground truth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefStatus {
    /// The ground truth supports the claim.
    Supported,
    /// The ground truth contradicts the claim.
    Contradicted,
    /// The ground truth does not cover the claim.
    Unknown,
}

impl BeliefStatus {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            BeliefStatus::Supported => "supported",
            BeliefStatus::Contradicted => "contradicted",
            BeliefStatus::Unknown => "unknown",
        }
    }
}

/// Check claims against a ground truth.
///
/// The ground truth is a list of `fact` entries, each of which may name the claims it
/// settles with `supports:` and `contradicts:`. A claim the ground truth does not mention
/// is `unknown`: the check never turns silence into a verdict.
pub fn check_beliefs(claims: &[String], ground_truth: &[String]) -> Vec<Belief> {
    claims
        .iter()
        .map(|claim| {
            let needle = claim.trim().to_lowercase();
            let mut status = BeliefStatus::Unknown;
            let mut evidence = None;
            for entry in ground_truth {
                let lowered = entry.to_lowercase();
                if entry
                    .lines()
                    .any(|line| {
                        let line = line.trim().to_lowercase();
                        line.starts_with("supports:")
                            && line["supports:".len()..].trim() == needle
                    })
                {
                    status = BeliefStatus::Supported;
                    evidence = Some(entry.to_string());
                    break;
                }
                if entry
                    .lines()
                    .any(|line| {
                        let line = line.trim().to_lowercase();
                        line.starts_with("contradicts:")
                            && line["contradicts:".len()..].trim() == needle
                    })
                {
                    status = BeliefStatus::Contradicted;
                    evidence = Some(entry.to_string());
                    break;
                }
            }
            Belief {
                claim: claim.clone(),
                status,
                evidence,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_the_ground_truth_settles_is_decided() {
        let beliefs = check_beliefs(
            &["Phoenix runs on Windows".to_string()],
            &["Fact one\nsupports: phoenix runs on windows".to_string()],
        );
        assert_eq!(beliefs[0].status, BeliefStatus::Supported);
        assert!(beliefs[0].evidence.is_some());
    }

    #[test]
    fn a_claim_the_ground_truth_does_not_cover_is_unknown() {
        let beliefs = check_beliefs(
            &["The moon is made of cheese".to_string()],
            &["Fact one\nsupports: phoenix runs on windows".to_string()],
        );
        assert_eq!(beliefs[0].status, BeliefStatus::Unknown);
    }

    #[test]
    fn a_contradiction_is_reported() {
        let beliefs = check_beliefs(
            &["Phoenix runs on Linux".to_string()],
            &["Fact one\ncontradicts: phoenix runs on linux".to_string()],
        );
        assert_eq!(beliefs[0].status, BeliefStatus::Contradicted);
    }

    #[test]
    fn a_perspective_that_could_not_answer_is_reported() {
        let council = Council {
            question: "is it?".into(),
            verdicts: vec![Verdict {
                model: "a".into(),
                stance: Stance::Supports,
                reason: "because".into(),
                ok: false,
                error: Some("rate limited".into()),
            }],
            supporting: 0,
            opposing: 0,
            unsure: 0,
            failed: 1,
            consensus: false,
            redactions: Vec::new(),
        };
        let text = council.to_text();
        assert!(text.contains("failed: rate limited"));
        assert!(text.contains("consensus: false"));
    }
}

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use phoenix_core::redact;

use crate::{Completer, CompletionRequest};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub model: String,
    pub stance: Stance,
    pub reason: String,
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    Supports,
    Opposes,
    Unsure,
}

impl Stance {
    pub fn as_str(self) -> &'static str {
        match self {
            Stance::Supports => "supports",
            Stance::Opposes => "opposes",
            Stance::Unsure => "unsure",
        }
    }

    pub fn parse(raw: &str) -> Option<Stance> {
        match raw.trim() {
            "supports" | "support" | "yes" => Some(Stance::Supports),
            "opposes" | "oppose" | "no" => Some(Stance::Opposes),
            "unsure" | "unknown" => Some(Stance::Unsure),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Council {
    pub question: String,
    pub verdicts: Vec<Verdict>,
    pub supporting: usize,
    pub opposing: usize,
    pub unsure: usize,
    pub failed: usize,
    pub consensus: bool,
    pub redactions: Vec<String>,
}

impl Council {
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
            self.supporting, self.opposing, self.unsure, self.failed, self.consensus
        ));
        out
    }
}

pub const COUNCIL_SYSTEM: &str = "\
You are one perspective of a council. Judge the question that is asked of you against \
the evidence you are given. Answer with exactly one JSON object and nothing else: \
{\"stance\":\"supports|opposes|unsure\",\"reason\":\"one sentence\"}. \
Answer `unsure` when the evidence does not decide the question. Do not repeat the \
question, and do not answer with anything but the JSON object.";

pub struct CouncilEngine {
    models: Vec<String>,
    completer: Arc<dyn Completer>,
}

impl CouncilEngine {
    pub fn new(models: Vec<String>, completer: Arc<dyn Completer>) -> Self {
        Self { models, completer }
    }

    pub fn models(&self) -> &[String] {
        &self.models
    }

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

fn parse_verdict(content: &str) -> (Stance, String) {
    let Some(json) = extract_json(content) else {
        return (
            Stance::Unsure,
            "the perspective did not answer with JSON".into(),
        );
    };
    let Ok(parsed) = serde_json::from_str::<Value>(json) else {
        return (
            Stance::Unsure,
            "the perspective's JSON was not valid".into(),
        );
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

fn extract_json(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (start < end).then_some(&text[start..=end])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Belief {
    pub claim: String,
    pub status: BeliefStatus,
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefStatus {
    Supported,
    Contradicted,
    Unknown,
}

impl BeliefStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            BeliefStatus::Supported => "supported",
            BeliefStatus::Contradicted => "contradicted",
            BeliefStatus::Unknown => "unknown",
        }
    }
}

pub fn check_beliefs(claims: &[String], ground_truth: &[String]) -> Vec<Belief> {
    claims
        .iter()
        .map(|claim| {
            let needle = claim.trim().to_lowercase();
            let mut status = BeliefStatus::Unknown;
            let mut evidence = None;
            for entry in ground_truth {
                let lowered = entry.to_lowercase();
                if entry.lines().any(|line| {
                    let line = line.trim().to_lowercase();
                    line.starts_with("supports:") && line["supports:".len()..].trim() == needle
                }) {
                    status = BeliefStatus::Supported;
                    evidence = Some(entry.to_string());
                    break;
                }
                if entry.lines().any(|line| {
                    let line = line.trim().to_lowercase();
                    line.starts_with("contradicts:")
                        && line["contradicts:".len()..].trim() == needle
                }) {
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

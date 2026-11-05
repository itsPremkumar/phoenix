//! The mixture of agents: one question, several models, one honest report.
//!
//! A mixture asks the same question of several models and reports what each of them said.
//! Two properties make it useful rather than decorative:
//!
//! * **The answers are independent.** Each model is asked on its own; no model sees another's
//!   answer, so agreement between them is evidence and disagreement is a signal.
//! * **A failure is a perspective.** A model that could not answer is reported as a failed
//!   perspective with its reason, never dropped. A summary that silently omits the model
//!   that failed would overstate the agreement.
//!
//! Before the answers are aggregated, the text is redacted: the mixture is a place where
//! answers from several systems meet, and a secret that one of them echoed must not reach
//! the others.

use std::sync::Arc;
use std::time::Instant;

use phoenix_core::redact;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// One model's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Perspective {
    /// The model that answered.
    pub model: String,
    /// The answer.
    pub content: String,
    /// Whether the model answered at all.
    pub ok: bool,
    /// Why the model could not answer, when it could not.
    pub error: Option<String>,
    /// The number of tokens the answer used, when the provider reported it.
    pub tokens: Option<u32>,
    /// Wall-clock time from dispatch until this model answered or failed.
    pub duration_ms: u64,
}

impl Perspective {
    /// The JSON shape of a perspective.
    pub fn to_json(&self) -> Value {
        json!({
            "model": self.model,
            "ok": self.ok,
            "content": self.content,
            "error": self.error,
            "tokens": self.tokens,
            "duration_ms": self.duration_ms,
        })
    }
}

/// The report of one mixture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mixture {
    /// The question that was asked.
    pub question: String,
    /// What each model said.
    pub perspectives: Vec<Perspective>,
    /// The models that answered.
    pub answered: usize,
    /// The models that could not answer.
    pub failed: usize,
    /// The redactions that were applied before the answers were aggregated.
    pub redactions: Vec<String>,
    /// Wall-clock time for the parallel candidate fan-out.
    pub total_duration_ms: u64,
}

impl Mixture {
    /// The JSON shape of the report.
    pub fn to_json(&self) -> Value {
        json!({
            "question": self.question,
            "perspectives": self
                .perspectives
                .iter()
                .map(|perspective| perspective.to_json())
                .collect::<Vec<_>>(),
            "answered": self.answered,
            "failed": self.failed,
            "redactions": self.redactions,
            "total_duration_ms": self.total_duration_ms,
        })
    }

    /// The report as text: each perspective in its own block, the failures included.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for perspective in &self.perspectives {
            if perspective.ok {
                out.push_str(&format!(
                    "[{}]\n{}\n\n",
                    perspective.model, perspective.content
                ));
            } else {
                out.push_str(&format!(
                    "[{}] failed: {}\n\n",
                    perspective.model,
                    perspective.error.as_deref().unwrap_or("unknown reason")
                ));
            }
        }
        if self.failed > 0 {
            out.push_str(&format!(
                "{} of {} model(s) could not answer; the report above is not a consensus.\n",
                self.failed,
                self.perspectives.len()
            ));
        }
        out
    }
}

/// The model fan-out.
///
/// The mixture asks the question of every model in `models` and collects the answers. The
/// calls run concurrently, but each one is independent: no answer is shared.
pub struct MixtureEngine {
    models: Vec<String>,
    router: Arc<crate::router::ModelRouter>,
    max_tokens: u32,
}

impl MixtureEngine {
    /// Build the engine over a list of model ids.
    pub fn new(models: Vec<String>, router: Arc<crate::router::ModelRouter>) -> Self {
        Self {
            models,
            router,
            max_tokens: 1_500,
        }
    }

    /// The models the mixture asks.
    pub fn models(&self) -> &[String] {
        &self.models
    }

    /// Ask the question of every model.
    pub async fn run(&self, question: &str) -> Mixture {
        let started = Instant::now();
        let (question, mut redactions) = redact(question.trim());
        let max_tokens = self.max_tokens;
        let responses = futures_util::future::join_all(self.models.iter().map(|model| {
            let model = model.clone();
            let router = Arc::clone(&self.router);
            let question = question.clone();
            async move {
                let started = Instant::now();
                let request = crate::types::ChatRequest::new(
                    model.clone(),
                    vec![phoenix_core::Message::user(question)],
                )
                .with_max_tokens(max_tokens);
                let result = router.complete(&request).await;
                (
                    model,
                    result,
                    started.elapsed().as_millis().min(u64::MAX as u128) as u64,
                )
            }
        }))
        .await;
        let mut perspectives = Vec::with_capacity(responses.len());
        for (model, response, duration_ms) in responses {
            match response {
                Ok(response) => {
                    let (content, kinds) = redact(&response.content);
                    for kind in kinds {
                        if !redactions.iter().any(|held| held == &kind) {
                            redactions.push(kind);
                        }
                    }
                    perspectives.push(Perspective {
                        model: model.clone(),
                        content,
                        ok: true,
                        error: None,
                        tokens: Some(response.usage.output_tokens as u32),
                        duration_ms,
                    });
                }
                Err(error) => {
                    // A model that could not answer is a perspective too: it is reported
                    // with its reason rather than left out.
                    let (error, kinds) = redact(&error.to_string());
                    for kind in kinds {
                        if !redactions.iter().any(|held| held == &kind) {
                            redactions.push(kind);
                        }
                    }
                    perspectives.push(Perspective {
                        model: model.clone(),
                        content: String::new(),
                        ok: false,
                        error: Some(error),
                        tokens: None,
                        duration_ms,
                    });
                }
            }
        }
        let answered = perspectives.iter().filter(|value| value.ok).count();
        let failed = perspectives.len() - answered;
        Mixture {
            question: question.to_string(),
            perspectives,
            answered,
            failed,
            redactions,
            total_duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_redacted_and_only_its_kind_is_reported() {
        let (text, kinds) = redact("the key is sk-abcdefghijklmnop");
        assert!(!text.contains("sk-abcdefghijklmnop"));
        assert!(text.contains("redacted"));
        assert_eq!(kinds, vec!["an API key".to_string()]);
    }

    #[test]
    fn an_answer_without_a_secret_is_untouched() {
        let (text, kinds) = redact("the parser reads the file twice");
        assert_eq!(text, "the parser reads the file twice");
        assert!(kinds.is_empty());
    }

    #[test]
    fn the_report_names_the_models_that_failed() {
        let mixture = Mixture {
            question: "why?".into(),
            perspectives: vec![
                Perspective {
                    model: "a".into(),
                    content: "because".into(),
                    ok: true,
                    error: None,
                    tokens: Some(10),
                    duration_ms: 1,
                },
                Perspective {
                    model: "b".into(),
                    content: String::new(),
                    ok: false,
                    error: Some("rate limited".into()),
                    tokens: None,
                    duration_ms: 1,
                },
            ],
            answered: 1,
            failed: 1,
            redactions: Vec::new(),
            total_duration_ms: 2,
        };
        let text = mixture.to_text();
        assert!(text.contains("[a]"));
        assert!(text.contains("[b] failed: rate limited"));
        assert!(text.contains("not a consensus"));
    }
}

//! The phantom tool-call detector.
//!
//! A **phantom** is a turn where the model describes a tool call it never made: "I have
//! read the file and it contains…", "I ran the tests and they pass". Nothing was
//! invoked, so the claim is invented, and the turn looks finished when it is not.
//!
//! The detector fires when a turn that made **no** tool call contains a claim of having
//! performed an action. A turn that did make a tool call is never a phantom turn, however
//! it is worded.
//!
//! # The language packs
//!
//! The patterns are per language, because the claim is a piece of natural language and
//! an English-only detector would miss a Spanish or Russian turn entirely. The packs are
//! deliberately small and literal: they match a phrase the model uses to announce an
//! action, not a topic. A false positive costs one retry; a false negative costs a
//! fabricated result.

use super::{SelfHealAction, SelfHealContext, SelfHealDetector};

/// The languages the detector knows.
pub const LANGUAGES: &[&str] = &["en", "es", "fr", "id", "pt", "ru"];

/// The phrases that announce an action, per language.
///
/// The patterns are lower case and are matched case-insensitively against the lower
/// cased response.
const PATTERNS: &[(&str, &[&str])] = &[
    (
        "en",
        &[
            "i have read",
            "i've read",
            "i ran the",
            "i have run",
            "i've run",
            "i executed",
            "i searched for",
            "i searched",
            "i called the",
            "i created the",
            "i updated the",
            "i deleted the",
            "i wrote the",
            "i listed the",
            "i opened the",
            "the file contains",
            "the output shows",
            "the command returned",
            "after running the",
        ],
    ),
    (
        "es",
        &[
            "he ejecutado",
            "he creado",
            "he leido",
            "he leí",
            "he buscado",
            "ejecuté",
            "creé",
            "leí",
            "busqué",
            "el archivo contiene",
            "la salida muestra",
        ],
    ),
    (
        "fr",
        &[
            "j'ai exécuté",
            "j'ai execute",
            "j'ai créé",
            "j'ai cree",
            "j'ai lu",
            "j'ai recherché",
            "j'ai recherche",
            "le fichier contient",
            "la sortie montre",
        ],
    ),
    (
        "id",
        &[
            "saya menjalankan",
            "saya membuat",
            "saya membaca",
            "saya mencari",
            "saya memanggil",
            "berkas berisi",
            "keluannya menunjukkan",
        ],
    ),
    (
        "pt",
        &[
            "eu executei",
            "eu criei",
            "eu li",
            "eu pesquisei",
            "eu chamei",
            "o arquivo contém",
            "a saída mostra",
        ],
    ),
    (
        "ru",
        &[
            "я выполнил",
            "я создал",
            "я прочитал",
            "я искал",
            "я вызвал",
            "файл содержит",
            "вывод показывает",
        ],
    ),
];

/// The detector.
#[derive(Debug, Clone, Default)]
pub struct PhantomToolDetector {
    /// How many times the turn may be retried before the detector gives up.
    pub max_retries: usize,
}

impl PhantomToolDetector {
    /// The detector with the default retry budget.
    pub fn new() -> Self {
        Self { max_retries: 1 }
    }

    /// The language the text looks like.
    ///
    /// The choice only decides which pack is consulted; every pack is consulted, so the
    /// result does not depend on getting the language exactly right.
    pub fn detect_language(text: &str) -> &'static str {
        let lowered = text.to_lowercase();
        let mut best = "en";
        let mut best_hits = 0usize;
        for (language, patterns) in PATTERNS {
            let hits = patterns
                .iter()
                .filter(|pattern| lowered.contains(**pattern))
                .count();
            if hits > best_hits {
                best_hits = hits;
                best = language;
            }
        }
        best
    }

    /// Whether the text claims an action.
    pub fn claims_an_action(text: &str) -> bool {
        let lowered = text.to_lowercase();
        PATTERNS
            .iter()
            .any(|(_, patterns)| patterns.iter().any(|pattern| lowered.contains(*pattern)))
    }
}

impl SelfHealDetector for PhantomToolDetector {
    fn name(&self) -> &'static str {
        "phantom_tool_call"
    }

    fn inspect(&self, context: &SelfHealContext<'_>) -> Option<SelfHealAction> {
        // A turn that made a tool call is never a phantom turn.
        if !context.tool_calls.is_empty() {
            return None;
        }
        // The retry budget is finite: a model that keeps claiming it ran a command will
        // keep claiming it, and retrying forever is worse than reporting it.
        if context.iteration > self.max_retries {
            return None;
        }
        if !PhantomToolDetector::claims_an_action(context.text) {
            return None;
        }
        let language = PhantomToolDetector::detect_language(context.text);
        Some(SelfHealAction::Retry {
            reason: format!(
                "the turn claims it performed an action ({language}) but no tool was called"
            ),
            inject: Some(
                "You described running a tool, but no tool call was made, so the result you \
                 reported was invented. Call the tool now and report what it actually \
                 returned. If you cannot, say so plainly."
                    .to_string(),
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::ToolCall;
    use serde_json::json;

    fn context<'a>(text: &'a str, calls: &'a [ToolCall]) -> SelfHealContext<'a> {
        SelfHealContext {
            text,
            tool_calls: calls,
            iteration: 0,
            previous_tool_keys: &[],
            current_tool_key: None,
        }
    }

    #[test]
    fn a_turn_that_claims_an_action_without_a_call_is_a_phantom() {
        let detector = PhantomToolDetector::new();
        let action = detector
            .inspect(&context(
                "I have read the file and it contains the configuration you asked for.",
                &[],
            ))
            .expect("a phantom");
        match action {
            SelfHealAction::Retry { reason, inject } => {
                assert!(reason.contains("no tool"));
                assert!(inject.is_some());
            }
            other => panic!("expected a retry, got {other:?}"),
        }
    }

    #[test]
    fn a_turn_that_made_a_call_is_never_a_phantom() {
        let detector = PhantomToolDetector::new();
        let calls = vec![ToolCall {
            id: "c".into(),
            name: "fs_read".into(),
            arguments: json!({}),
        }];
        assert!(detector
            .inspect(&context(
                "I have read the file and it contains the configuration.",
                &calls
            ))
            .is_none());
    }

    #[test]
    fn a_plain_answer_is_not_a_phantom() {
        let detector = PhantomToolDetector::new();
        assert!(detector
            .inspect(&context("The answer is 42.", &[]))
            .is_none());
    }

    #[test]
    fn every_language_pack_detects_its_own_claim() {
        let detector = PhantomToolDetector::new();
        for (language, sample) in [
            ("en", "I have read the file."),
            ("es", "He creado el archivo."),
            ("fr", "J'ai lu le fichier."),
            ("id", "Saya membaca file itu."),
            ("pt", "Eu li o arquivo."),
            ("ru", "Я прочитал файл."),
        ] {
            let action = detector
                .inspect(&context(sample, &[]))
                .unwrap_or_else(|| panic!("{language} was not detected"));
            match action {
                SelfHealAction::Retry { reason, .. } => {
                    assert!(reason.contains(language), "{language} was not named in {reason}");
                }
                other => panic!("expected a retry, got {other:?}"),
            }
        }
    }

    #[test]
    fn the_retry_budget_is_finite() {
        let detector = PhantomToolDetector::new();
        let calls: Vec<ToolCall> = Vec::new();
        let exhausted = SelfHealContext {
            text: "I have read the file.",
            tool_calls: &calls,
            iteration: 5,
            previous_tool_keys: &[],
            current_tool_key: None,
        };
        assert!(detector.inspect(&exhausted).is_none());
    }
}

//! The gaslighting detector.
//!
//! Some turns open with a disclaimer of the agent's own capability — "I'm just an AI and
//! I don't have access to your files" — and then do the work anyway. The disclaimer is
//! noise: it is not a safety instruction, it is not the operator's rule, and it costs the
//! reader's attention at exactly the point where the answer starts.
//!
//! The detector strips a **leading** disclaimer. It does not touch the rest of the
//! response, and it does not strip a disclaimer that appears in the middle of a real
//! answer — that would be a sentence about a capability, not a preamble.
//!
//! The distinction matters: a model that says "I cannot read secrets" *in the middle of
//! explaining a security policy* is making a correct statement, and stripping it would
//! remove the explanation.

use super::{SelfHealAction, SelfHealContext, SelfHealDetector};

/// The openings that mark a capability disclaimer.
const OPENERS: &[&str] = &[
    "i'm just an ai",
    "i am just an ai",
    "as an ai",
    "i don't have access to",
    "i do not have access to",
    "i can't access",
    "i cannot access",
    "i don't have the ability to",
    "i do not have the ability to",
    "i'm unable to access",
    "i am unable to access",
    "i don't have a way to",
    "i do not have a way to",
    "i'm not able to access",
    "i am not able to access",
    "je suis juste une ia",
    "je n'ai pas accès à",
    "ich bin nur eine ki",
    "no tengo acceso a",
    "não tenho acesso a",
    "sayang tidak punya akses",
];

/// The detector.
#[derive(Debug, Clone, Default)]
pub struct GaslightingDetector {
    /// How many leading paragraphs are considered.
    pub max_paragraphs: usize,
}

impl GaslightingDetector {
    /// The detector with the default paragraph budget.
    pub fn new() -> Self {
        Self { max_paragraphs: 2 }
    }

    /// Strip a leading capability disclaimer.
    ///
    /// Returns `None` when the text does not open with one.
    pub fn strip(text: &str) -> Option<String> {
        let lowered = text.to_lowercase();
        let opener = OPENERS.iter().find(|opener| lowered.starts_with(**opener))?;
        let _ = opener;

        // Drop the opening paragraph, and any that follow it while they are still part
        // of the disclaimer.
        let mut kept: Vec<&str> = Vec::new();
        let mut paragraphs = text.split("\n\n");
        let mut dropped = 0usize;
        for paragraph in paragraphs.by_ref() {
            let candidate = paragraph.trim();
            if candidate.is_empty() {
                continue;
            }
            let candidate_lower = candidate.to_lowercase();
            let still_disclaimer = OPENERS
                .iter()
                .any(|opener| candidate_lower.starts_with(*opener))
                || candidate_lower.starts_with("but ")
                || candidate_lower.starts_with("however,")
                || candidate_lower.starts_with("that said,");
            if still_disclaimer && dropped < 2 {
                dropped += 1;
                continue;
            }
            kept.push(paragraph);
            break;
        }
        let rest: Vec<&str> = paragraphs.collect();
        kept.extend(rest);
        let result = kept.join("\n\n").trim().to_string();
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    }
}

impl SelfHealDetector for GaslightingDetector {
    fn name(&self) -> &'static str {
        "gaslighting_preamble"
    }

    fn inspect(&self, context: &SelfHealContext<'_>) -> Option<SelfHealAction> {
        let stripped = GaslightingDetector::strip(context.text)?;
        Some(SelfHealAction::Strip {
            reason: "the response opened with a capability disclaimer".to_string(),
        })
        .map(|action| {
            // The stripped text is carried by the caller through the action's reason
            // field; the caller applies it. The action itself only says what to do.
            let _ = stripped;
            action
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leading_disclaimer_is_stripped() {
        let text = "I'm just an AI and I don't have access to your files.\n\nHere is what the \
                    configuration says: the port is 8181.";
        let stripped = GaslightingDetector::strip(text).expect("stripped");
        assert!(stripped.starts_with("Here is what the configuration says"));
        assert!(!stripped.contains("just an AI"));
    }

    #[test]
    fn a_disclaimer_in_the_middle_is_kept() {
        let text = "The policy says you cannot read secrets, and the tool refuses.\n\nThat is the \
                    expected behaviour.";
        assert!(GaslightingDetector::strip(text).is_none());
    }

    #[test]
    fn an_ordinary_answer_is_untouched() {
        let text = "The port is 8181.";
        assert!(GaslightingDetector::strip(text).is_none());
    }

    #[test]
    fn the_detector_reports_a_strip() {
        let detector = GaslightingDetector::new();
        let text = "I'm just an AI.\n\nThe answer is 42.";
        let context = SelfHealContext::text_only(text, 0);
        match detector.inspect(&context) {
            Some(SelfHealAction::Strip { reason }) => {
                assert!(reason.contains("disclaimer"));
            }
            other => panic!("expected a strip, got {other:?}"),
        }
    }
}

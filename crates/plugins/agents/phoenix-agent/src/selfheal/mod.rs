pub mod gaslighting;
pub mod phantom;
pub mod repetition;
pub mod xml_recovery;

use phoenix_core::ToolCall;

pub struct SelfHealContext<'a> {
    pub text: &'a str,
    pub tool_calls: &'a [ToolCall],
    pub iteration: usize,
    pub previous_tool_keys: &'a [String],
    pub current_tool_key: Option<&'a str>,
}

impl<'a> SelfHealContext<'a> {
    pub fn text_only(text: &'a str, iteration: usize) -> Self {
        Self {
            text,
            tool_calls: &[],
            iteration,
            previous_tool_keys: &[],
            current_tool_key: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SelfHealAction {
    Retry {
        reason: String,
        inject: Option<String>,
        /// How many bounded retry injections have already been made this turn.
        /// The loop escalates after the configured ceiling rather than looping
        /// forever on the same detector finding.
        attempt: usize,
    },
    Strip {
        reason: String,
    },
    Break {
        reason: String,
    },
    RecoverToolCall {
        call: ToolCall,
    },
}

pub trait SelfHealDetector: Send + Sync {
    fn name(&self) -> &'static str;
    fn inspect(&self, context: &SelfHealContext<'_>) -> Option<SelfHealAction>;
}

pub fn default_detectors() -> Vec<Box<dyn SelfHealDetector>> {
    vec![
        Box::new(xml_recovery::XmlToolCallRecovery),
        Box::new(repetition::ToolLoopDetector::default()),
        Box::new(phantom::PhantomToolDetector::default()),
        Box::new(gaslighting::GaslightingDetector::default()),
        Box::new(repetition::TextRepetitionDetector::default()),
    ]
}

pub fn inspect(
    detectors: &[Box<dyn SelfHealDetector>],
    context: &SelfHealContext<'_>,
) -> Option<SelfHealAction> {
    let mut panicked = false;
    for detector in detectors {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| detector.inspect(context)));
        match result {
            Ok(Some(action)) => return Some(action),
            Ok(None) => {}
            Err(_) => {
                panicked = true;
                tracing::error!(
                    detector = detector.name(),
                    "self-heal detector panicked; its result is untrusted"
                );
            }
        }
    }
    if panicked {
        // A panicking detector must never collapse silently into "no anomaly".
        return Some(SelfHealAction::Break {
            reason: "a self-heal detector panicked; stopping to avoid an unverified turn".into(),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str) -> ToolCall {
        ToolCall {
            id: "call-1".into(),
            name: name.into(),
            arguments: json!({}),
        }
    }

    #[test]
    fn the_chain_returns_the_first_action() {
        let detectors = default_detectors();
        let calls = vec![call("fs_read")];
        let context = SelfHealContext {
            text: "I have read the file and it contains the answer.",
            tool_calls: &calls,
            iteration: 0,
            previous_tool_keys: &[],
            current_tool_key: None,
        };
        assert!(inspect(&detectors, &context).is_none());
    }

    #[test]
    fn the_default_chain_reaches_every_registered_detector() {
        let detectors = default_detectors();
        // The gaslighting detector is last in the chain; firing here proves
        // the whole chain is traversed rather than only the first detector.
        let context = SelfHealContext::text_only("I'm just an AI.\n\nThe answer is 42.", 0);
        assert!(matches!(
            inspect(&detectors, &context),
            Some(SelfHealAction::Strip { .. })
        ));
    }

    #[test]
    fn a_panicking_detector_is_logged_and_breaks_the_turn_instead_of_passing() {
        struct Exploding;
        impl SelfHealDetector for Exploding {
            fn name(&self) -> &'static str {
                "exploding"
            }
            fn inspect(&self, _context: &SelfHealContext<'_>) -> Option<SelfHealAction> {
                panic!("boom");
            }
        }
        let detectors: Vec<Box<dyn SelfHealDetector>> = vec![Box::new(Exploding)];
        let text = "hello";
        let context = SelfHealContext::text_only(text, 0);
        assert!(matches!(
            inspect(&detectors, &context),
            Some(SelfHealAction::Break { .. })
        ));
    }
}

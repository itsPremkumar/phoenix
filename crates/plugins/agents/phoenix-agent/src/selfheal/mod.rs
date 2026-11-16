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
    },
    Strip { reason: String },
    Break { reason: String },
    RecoverToolCall { call: ToolCall },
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

pub fn inspect(detectors: &[Box<dyn SelfHealDetector>], context: &SelfHealContext<'_>) -> Option<SelfHealAction> {
    for detector in detectors {
        let action = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            detector.inspect(context)
        }))
        .unwrap_or(None);
        if action.is_some() {
            return action;
        }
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
    fn a_detector_that_panics_is_treated_as_finding_nothing() {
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
        assert!(inspect(&detectors, &context).is_none());
    }
}

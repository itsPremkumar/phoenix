//! The self-heal detectors.
//!
//! A model turn can go wrong in ways that are recoverable without the operator's help:
//!
//! * It can **claim a tool call it never made** — "I have read the file and it contains…"
//!   when no tool was ever invoked. The turn looks finished and is not.
//! * It can **disclaim its own capability** in a preamble — "I'm just an AI and I don't
//!   have access to your files" — before doing the work anyway.
//! * It can **repeat itself**, producing the same paragraph over and over until the
//!   output budget runs out.
//! * It can **loop on a tool**, calling the same thing with the same arguments.
//! * It can **emit a tool call as XML text** instead of as a structured call, because
//!   the provider did not honour the tool-call contract.
//!
//! Each of these has one right response, and none of them is "give up":
//!
//! | Failure | Response |
//! |----------|----------|
//! | phantom tool call | inject a correction and retry the turn |
//! | gaslighting preamble | strip the preamble, keep the answer |
//! | repetition | cancel the stream and retry once |
//! | tool loop | break the loop and report why |
//! | XML tool call | synthesise the structured call and execute it |
//!
//! The detectors run **before** the assistant message is persisted, so a repaired turn is
//! what the transcript shows. Every action is recorded, because a self-heal that fires
//! constantly is a sign of a provider problem, not of a model problem.

pub mod gaslighting;
pub mod phantom;
pub mod repetition;
pub mod xml_recovery;

use phoenix_core::ToolCall;

/// What a detector looked at.
pub struct SelfHealContext<'a> {
    /// The assistant's response text.
    pub text: &'a str,
    /// The tool calls the turn actually made.
    pub tool_calls: &'a [ToolCall],
    /// How many times this turn has already been retried.
    pub iteration: usize,
    /// The repetition keys of the tool calls made so far in this turn.
    pub previous_tool_keys: &'a [String],
    /// The repetition key of the tool call being considered.
    pub current_tool_key: Option<&'a str>,
}

impl<'a> SelfHealContext<'a> {
    /// A context for a turn with no tool calls.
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

/// What a detector asks the runtime to do.
#[derive(Debug, Clone, PartialEq)]
pub enum SelfHealAction {
    /// Retry the turn, optionally with a message injected into it.
    Retry {
        reason: String,
        inject: Option<String>,
    },
    /// Remove something from the response and keep the rest.
    Strip { reason: String },
    /// Stop the loop and report why.
    Break { reason: String },
    /// Execute a tool call that was recovered from the response text.
    RecoverToolCall { call: ToolCall },
}

/// One detector.
pub trait SelfHealDetector: Send + Sync {
    /// The detector's name, used in the audit record.
    fn name(&self) -> &'static str;
    /// Inspect a turn and say what should happen, if anything.
    fn inspect(&self, context: &SelfHealContext<'_>) -> Option<SelfHealAction>;
}

/// The detectors that run on every turn, in order.
///
/// The order matters. The XML recovery runs first, because a recovered tool call changes
/// what the turn *is*: a turn with a recovered call is not a phantom-tool turn any more.
/// The loop detector runs before the phantom detector, because a turn that is looping has
/// a different problem from a turn that merely claims a call it did not make.
pub fn default_detectors() -> Vec<Box<dyn SelfHealDetector>> {
    vec![
        Box::new(xml_recovery::XmlToolCallRecovery),
        Box::new(repetition::ToolLoopDetector::default()),
        Box::new(phantom::PhantomToolDetector::default()),
        Box::new(gaslighting::GaslightingDetector::default()),
        Box::new(repetition::TextRepetitionDetector::default()),
    ]
}

/// Run the detector chain and return the first action.
///
/// A detector that panics is treated as "found nothing": a broken self-heal must not
/// take the turn down with it.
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
        // The turn did make a tool call, so this is not a phantom turn.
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

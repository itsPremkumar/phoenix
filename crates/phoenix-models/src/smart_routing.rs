//! Smart routing: choosing a model by how hard the request is.
//!
//! Most requests are easy. A model that can write a haiku should not be the model
//! that reasons for an hour. Sending everything to the strongest available model is
//! the most expensive way to be wrong about a cost.
//!
//! So a request is scored on a handful of dimensions, and the score picks a **tier**.
//! The tier picks a model. The dimensions are chosen because each one is a *reason* a
//! request might be hard, and a request that is hard in one way is hard in that way
//! regardless of what it is about.
//!
//! The score is explainable. Every dimension that contributed is reported with its
//! weight, because a routing decision that cannot be explained is a routing decision
//! nobody can debug when the bill arrives.

use serde::{Deserialize, Serialize};

/// The dimensions a request is scored on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    /// How long the input is.
    InputLength,
    /// How much output the request asks for.
    OutputBudget,
    /// Whether the request carries tools.
    HasTools,
    /// How many tools the request carries.
    ToolCount,
    /// Whether a specific tool is forced.
    ForcedToolChoice,
    /// Whether the request carries an image or a file.
    HasAttachments,
    /// Whether a structured response is required.
    StructuredOutput,
    /// Whether reasoning was asked for.
    ReasoningRequested,
    /// Whether the prompt looks like code.
    LooksLikeCode,
    /// Whether the prompt carries a long document.
    CarriesDocument,
    /// Whether the request carries few-shot examples.
    HasExamples,
    /// Whether the request is unusually creative.
    HighTemperature,
    /// How many turns the conversation has.
    TurnCount,
}

impl Dimension {
    /// Every dimension, in a stable order.
    pub fn all() -> [Dimension; 13] {
        [
            Dimension::InputLength,
            Dimension::OutputBudget,
            Dimension::HasTools,
            Dimension::ToolCount,
            Dimension::ForcedToolChoice,
            Dimension::HasAttachments,
            Dimension::StructuredOutput,
            Dimension::ReasoningRequested,
            Dimension::LooksLikeCode,
            Dimension::CarriesDocument,
            Dimension::HasExamples,
            Dimension::HighTemperature,
            Dimension::TurnCount,
        ]
    }

    /// The dimension's stable name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Dimension::InputLength => "input_length",
            Dimension::OutputBudget => "output_budget",
            Dimension::HasTools => "has_tools",
            Dimension::ToolCount => "tool_count",
            Dimension::ForcedToolChoice => "forced_tool_choice",
            Dimension::HasAttachments => "has_attachments",
            Dimension::StructuredOutput => "structured_output",
            Dimension::ReasoningRequested => "reasoning_requested",
            Dimension::LooksLikeCode => "looks_like_code",
            Dimension::CarriesDocument => "carries_document",
            Dimension::HasExamples => "has_examples",
            Dimension::HighTemperature => "high_temperature",
            Dimension::TurnCount => "turn_count",
        }
    }
}

/// One dimension's contribution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimensionScore {
    pub dimension: Dimension,
    /// How much this dimension contributed.
    pub weight: f64,
}

/// The score of a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComplexityScore {
    /// The total score. Higher is harder.
    pub total: f64,
    /// The contributions, in dimension order.
    pub contributions: Vec<DimensionScore>,
}

impl ComplexityScore {
    /// The tier the score falls into.
    pub fn tier(&self) -> ComplexityTier {
        ComplexityTier::for_score(self.total)
    }

    /// The contribution of one dimension.
    pub fn contribution(&self, dimension: Dimension) -> f64 {
        self.contributions
            .iter()
            .find(|entry| entry.dimension == dimension)
            .map(|entry| entry.weight)
            .unwrap_or(0.0)
    }
}

/// The three tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComplexityTier {
    /// A simple request. A cheap, fast model.
    Cheap,
    /// A request of ordinary difficulty.
    Balanced,
    /// A request that needs the strongest model available.
    Capable,
}

impl ComplexityTier {
    /// The tier a score falls into.
    ///
    /// The thresholds are fixed constants rather than configuration, because a
    /// threshold that moves changes what every past decision meant.
    pub fn for_score(score: f64) -> Self {
        if score < 3.0 {
            ComplexityTier::Cheap
        } else if score < 5.0 {
            ComplexityTier::Balanced
        } else {
            ComplexityTier::Capable
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ComplexityTier::Cheap => "cheap",
            ComplexityTier::Balanced => "balanced",
            ComplexityTier::Capable => "capable",
        }
    }
}

/// The facts about a request that the scorer needs.
///
/// The scorer does not read a provider request. It reads this summary, so the
/// dimensions are testable without a provider and the same scorer works for every
/// transport.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequestShape {
    /// The input length, in characters.
    pub input_chars: usize,
    /// The output budget the request asks for, in tokens.
    pub output_tokens: u32,
    /// The number of tools the request carries.
    pub tool_count: usize,
    /// Whether a specific tool is forced.
    pub forced_tool_choice: bool,
    /// Whether the request carries an image or a file.
    pub has_attachments: bool,
    /// Whether a structured response is required.
    pub structured_output: bool,
    /// Whether reasoning was asked for.
    pub reasoning: bool,
    /// Whether the prompt looks like code.
    pub looks_like_code: bool,
    /// Whether the prompt carries a long document.
    pub carries_document: bool,
    /// Whether the request carries few-shot examples.
    pub has_examples: bool,
    /// The requested temperature.
    pub temperature: f64,
    /// The number of turns in the conversation.
    pub turn_count: u32,
}

/// The length at which an input is considered long.
pub const LONG_INPUT_CHARS: usize = 8_000;
/// The length at which a document is considered a document rather than a message.
pub const DOCUMENT_INPUT_CHARS: usize = 24_000;
/// The output budget at which the request is considered long-form.
pub const LARGE_OUTPUT_TOKENS: u32 = 2_000;
/// The temperature above which a request is considered unusually creative.
pub const HIGH_TEMPERATURE: f64 = 1.1;
/// The turn count at which the conversation is considered long.
pub const MANY_TURNS: u32 = 12;

/// Score a request.
///
/// Every dimension is independent and every one is explainable: the caller can see
/// exactly which facts made the request expensive.
pub fn score(shape: &RequestShape) -> ComplexityScore {
    let mut contributions: Vec<DimensionScore> = Vec::new();

    let mut push = |dimension: Dimension, weight: f64| {
        if weight > 0.0 {
            contributions.push(DimensionScore { dimension, weight });
        }
    };

    if shape.input_chars >= LONG_INPUT_CHARS {
        // The longer the input, the more the model has to hold in mind.
        push(
            Dimension::InputLength,
            (shape.input_chars as f64 / LONG_INPUT_CHARS as f64).min(3.0),
        );
    }
    if shape.output_tokens >= LARGE_OUTPUT_TOKENS {
        push(
            Dimension::OutputBudget,
            (shape.output_tokens as f64 / LARGE_OUTPUT_TOKENS as f64).min(2.0),
        );
    }
    if shape.tool_count > 0 {
        push(Dimension::HasTools, 1.0);
        if shape.tool_count > 8 {
            push(
                Dimension::ToolCount,
                (shape.tool_count as f64 / 8.0).min(2.0),
            );
        }
    }
    if shape.forced_tool_choice {
        // A forced tool is a constraint the model has to satisfy, so it counts for a
        // little on its own. It is a nudge, not a reason to reach for the strongest
        // model.
        push(Dimension::ForcedToolChoice, 0.5);
    }
    if shape.has_attachments {
        push(Dimension::HasAttachments, 1.5);
    }
    if shape.structured_output {
        push(Dimension::StructuredOutput, 1.0);
    }
    if shape.reasoning {
        // Reasoning is the one dimension that on its own demands the capable tier. A
        // request that asks a model to think is a request whose answer depends on the
        // model being able to think.
        push(Dimension::ReasoningRequested, 5.0);
    }
    if shape.looks_like_code {
        push(Dimension::LooksLikeCode, 1.0);
    }
    if shape.input_chars >= DOCUMENT_INPUT_CHARS || shape.carries_document {
        push(Dimension::CarriesDocument, 2.0);
    }
    if shape.has_examples {
        push(Dimension::HasExamples, 1.0);
    }
    if shape.temperature > HIGH_TEMPERATURE {
        push(Dimension::HighTemperature, 0.5);
    }
    if shape.turn_count >= MANY_TURNS {
        push(Dimension::TurnCount, 1.0);
    }

    contributions.sort_by(|left, right| left.dimension.cmp(&right.dimension));
    let total = contributions.iter().map(|entry| entry.weight).sum();
    ComplexityScore {
        total,
        contributions,
    }
}

/// Derive a request's shape from the normalised request.
///
/// The derivation is deliberately conservative: a fact that cannot be seen from the
/// request is not guessed. An attachment that is not in the request is not counted,
/// because counting an attachment that is not there would send a simple request to an
/// expensive model for no reason.
pub fn shape_of(request: &crate::types::ChatRequest) -> RequestShape {
    use phoenix_core::ContentPart;
    let mut input_chars = 0usize;
    let mut has_attachments = false;
    let mut looks_like_code = false;
    for message in &request.messages {
        for part in &message.parts {
            match part {
                ContentPart::Text { text } => {
                    input_chars += text.len();
                    if text.contains("```") {
                        looks_like_code = true;
                    }
                }
                ContentPart::Image { .. } | ContentPart::File { .. } => {
                    has_attachments = true;
                }
            }
        }
    }
    RequestShape {
        input_chars,
        output_tokens: request.max_tokens.unwrap_or(0),
        tool_count: request.tools.len(),
        forced_tool_choice: request.tool_choice.is_some(),
        has_attachments,
        structured_output: request.response_format.is_some(),
        reasoning: request.reasoning_effort.is_some(),
        looks_like_code,
        carries_document: false,
        has_examples: false,
        temperature: request.temperature.unwrap_or(1.0) as f64,
        turn_count: request.messages.len() as u32,
    }
}

/// The model each tier uses.
///
/// A tier with no model is not an error: it means "use the default". A deployment with
/// one model fills the cheap tier and leaves the others, and the router falls back
/// correctly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierSelection {
    /// The model for cheap requests.
    #[serde(default)]
    pub cheap: Option<String>,
    /// The model for ordinary requests.
    #[serde(default)]
    pub balanced: Option<String>,
    /// The model for hard requests.
    #[serde(default)]
    pub capable: Option<String>,
}

impl TierSelection {
    /// The model for a tier.
    pub fn model_for(&self, tier: ComplexityTier) -> Option<&str> {
        match tier {
            ComplexityTier::Cheap => self.cheap.as_deref(),
            ComplexityTier::Balanced => self.balanced.as_deref(),
            ComplexityTier::Capable => self.capable.as_deref(),
        }
    }

    /// The model for a score, falling back to the balanced tier and then to the
    /// capable one.
    ///
    /// The fallback is *upward*: a request that is too hard for the cheap model is
    /// better served by a stronger model than by a weaker one. The reverse would mean a
    /// difficult request silently gets a worse answer.
    pub fn model_for_score(&self, score: &ComplexityScore) -> Option<&str> {
        let tier = score.tier();
        self.model_for(tier)
            .or_else(|| self.model_for(ComplexityTier::Balanced))
            .or_else(|| self.model_for(ComplexityTier::Capable))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simple_request_is_cheap() {
        let shape = RequestShape {
            input_chars: 200,
            output_tokens: 500,
            ..Default::default()
        };
        let score = score(&shape);
        assert_eq!(score.tier(), ComplexityTier::Cheap);
        assert!(score.contributions.is_empty());
    }

    #[test]
    fn a_reasoning_request_is_capable() {
        let shape = RequestShape {
            input_chars: 1_000,
            output_tokens: 4_000,
            reasoning: true,
            ..Default::default()
        };
        let score = score(&shape);
        assert_eq!(score.tier(), ComplexityTier::Capable);
        assert!(score.contribution(Dimension::ReasoningRequested) > 0.0);
    }

    #[test]
    fn the_score_is_explainable() {
        let shape = RequestShape {
            input_chars: 20_000,
            tool_count: 12,
            has_attachments: true,
            ..Default::default()
        };
        let score = score(&shape);
        assert!(score.contribution(Dimension::InputLength) > 0.0);
        assert!(score.contribution(Dimension::HasTools) > 0.0);
        assert!(score.contribution(Dimension::ToolCount) > 0.0);
        assert!(score.contribution(Dimension::HasAttachments) > 0.0);
        // The total is the sum of the contributions, so the number is checkable.
        let sum: f64 = score.contributions.iter().map(|entry| entry.weight).sum();
        assert!((sum - score.total).abs() < 1e-9);
    }

    #[test]
    fn the_tier_thresholds_are_fixed() {
        assert_eq!(ComplexityTier::for_score(0.0), ComplexityTier::Cheap);
        assert_eq!(ComplexityTier::for_score(2.9), ComplexityTier::Cheap);
        assert_eq!(ComplexityTier::for_score(3.0), ComplexityTier::Balanced);
        assert_eq!(ComplexityTier::for_score(4.9), ComplexityTier::Balanced);
        assert_eq!(ComplexityTier::for_score(5.0), ComplexityTier::Capable);
    }

    #[test]
    fn a_tier_with_no_model_falls_back_upward() {
        let selection = TierSelection {
            cheap: None,
            balanced: None,
            capable: Some("the-capable-one".to_string()),
        };
        let shape = RequestShape::default();
        assert_eq!(
            selection.model_for_score(&score(&shape)),
            Some("the-capable-one")
        );
    }

    #[test]
    fn the_cheap_tier_is_used_when_it_is_configured() {
        let selection = TierSelection {
            cheap: Some("the-cheap-one".to_string()),
            balanced: Some("the-balanced-one".to_string()),
            capable: Some("the-capable-one".to_string()),
        };
        let shape = RequestShape::default();
        assert_eq!(
            selection.model_for_score(&score(&shape)),
            Some("the-cheap-one")
        );
    }

    #[test]
    fn every_dimension_has_a_stable_name() {
        for dimension in Dimension::all() {
            assert!(!dimension.as_str().is_empty());
        }
        assert_eq!(Dimension::all().len(), 13);
    }

    #[test]
    fn a_request_shape_is_derived_from_the_request() {
        use phoenix_core::{ContentPart, Message, Role};
        let mut request = crate::types::ChatRequest::new(
            "",
            vec![Message::new(
                Role::User,
                "please look at this ```rust\nfn main() {}\n```",
            )],
        );
        request.tools = vec![phoenix_core::ToolSpec::new(
            "fs_read",
            "read a file",
            serde_json::json!({"type": "object"}),
            phoenix_core::RiskLevel::ReadOnly,
        )];
        request.max_tokens = Some(4_000);
        request.reasoning_effort = Some(crate::types::ReasoningEffort::High);

        let shape = shape_of(&request);
        assert!(shape.looks_like_code);
        assert_eq!(shape.tool_count, 1);
        assert_eq!(shape.output_tokens, 4_000);
        assert!(shape.reasoning);

        let score = score(&shape);
        assert_eq!(score.tier(), ComplexityTier::Capable);
    }

    #[test]
    fn an_image_in_the_request_counts_as_an_attachment() {
        use phoenix_core::{ContentPart, Message, Role};
        let mut message = Message::new(Role::User, "what is this");
        message.parts.push(ContentPart::Image {
            media_type: "image/png".to_string(),
            url: Some("https://example.com/a.png".to_string()),
            data_base64: None,
        });
        let request = crate::types::ChatRequest::new("", vec![message]);
        assert!(shape_of(&request).has_attachments);
    }
}

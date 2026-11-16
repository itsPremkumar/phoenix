use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    InputLength,
    OutputBudget,
    HasTools,
    ToolCount,
    ForcedToolChoice,
    HasAttachments,
    StructuredOutput,
    ReasoningRequested,
    LooksLikeCode,
    CarriesDocument,
    HasExamples,
    HighTemperature,
    TurnCount,
}

impl Dimension {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimensionScore {
    pub dimension: Dimension,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComplexityScore {
    pub total: f64,
    pub contributions: Vec<DimensionScore>,
}

impl ComplexityScore {
    pub fn tier(&self) -> ComplexityTier {
        ComplexityTier::for_score(self.total)
    }

    pub fn contribution(&self, dimension: Dimension) -> f64 {
        self.contributions
            .iter()
            .find(|entry| entry.dimension == dimension)
            .map(|entry| entry.weight)
            .unwrap_or(0.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComplexityTier {
    Cheap,
    Balanced,
    Capable,
}

impl ComplexityTier {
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequestShape {
    pub input_chars: usize,
    pub output_tokens: u32,
    pub tool_count: usize,
    pub forced_tool_choice: bool,
    pub has_attachments: bool,
    pub structured_output: bool,
    pub reasoning: bool,
    pub looks_like_code: bool,
    pub carries_document: bool,
    pub has_examples: bool,
    pub temperature: f64,
    pub turn_count: u32,
}

pub const LONG_INPUT_CHARS: usize = 8_000;
pub const DOCUMENT_INPUT_CHARS: usize = 24_000;
pub const LARGE_OUTPUT_TOKENS: u32 = 2_000;
pub const HIGH_TEMPERATURE: f64 = 1.1;
pub const MANY_TURNS: u32 = 12;

pub fn score(shape: &RequestShape) -> ComplexityScore {
    let mut contributions: Vec<DimensionScore> = Vec::new();

    let mut push = |dimension: Dimension, weight: f64| {
        if weight > 0.0 {
            contributions.push(DimensionScore { dimension, weight });
        }
    };

    if shape.input_chars >= LONG_INPUT_CHARS {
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
        push(Dimension::ForcedToolChoice, 0.5);
    }
    if shape.has_attachments {
        push(Dimension::HasAttachments, 1.5);
    }
    if shape.structured_output {
        push(Dimension::StructuredOutput, 1.0);
    }
    if shape.reasoning {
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierSelection {
    #[serde(default)]
    pub cheap: Option<String>,
    #[serde(default)]
    pub balanced: Option<String>,
    #[serde(default)]
    pub capable: Option<String>,
}

impl TierSelection {
    pub fn model_for(&self, tier: ComplexityTier) -> Option<&str> {
        match tier {
            ComplexityTier::Cheap => self.cheap.as_deref(),
            ComplexityTier::Balanced => self.balanced.as_deref(),
            ComplexityTier::Capable => self.capable.as_deref(),
        }
    }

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

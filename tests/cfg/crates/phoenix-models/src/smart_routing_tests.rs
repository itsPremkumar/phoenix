// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\smart_routing.rs
// original inline module name: tests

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

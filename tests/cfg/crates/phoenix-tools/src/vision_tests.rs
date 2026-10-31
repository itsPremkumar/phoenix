// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\vision.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::{FinishReason, ProviderKind, Usage};
    use phoenix_models::{ModelRegistry, ModelRouter};
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_spec_takes_a_path_and_an_optional_question() {
        let spec = spec();
        assert_eq!(spec.name, VISION_TOOL);
        assert_eq!(spec.input_schema["required"], json!(["path"]));
        assert_eq!(spec.risk, RiskLevel::External);
    }

    #[test]
    fn the_extension_names_the_media_type() {
        assert_eq!(
            media_type(std::path::Path::new("shot.PNG")),
            Some("image/png")
        );
        assert_eq!(
            media_type(std::path::Path::new("photo.jpeg")),
            Some("image/jpeg")
        );
        assert_eq!(media_type(std::path::Path::new("notes.txt")), None);
    }

    #[test]
    fn the_request_carries_the_image_inline() {
        let request = request(
            "vision-model",
            "image/png",
            "aGVsbG8=".into(),
            "what is it?",
        );
        assert_eq!(request.model, "vision-model");
        assert_eq!(request.messages.len(), 1);
        let parts = &request.messages[0].parts;
        assert_eq!(parts[0], ContentPart::text("what is it?"));
        assert_eq!(
            parts[1],
            ContentPart::Image {
                media_type: "image/png".into(),
                url: None,
                data_base64: Some("aGVsbG8=".into()),
            }
        );
        assert_eq!(request.max_tokens, Some(1_024));
    }

    struct ScriptedVision {
        seen: Mutex<Option<phoenix_models::ChatRequest>>,
    }

    #[async_trait::async_trait]
    impl phoenix_models::ChatProvider for ScriptedVision {
        fn id(&self) -> &str {
            "scripted"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(
            &self,
            request: &phoenix_models::ChatRequest,
        ) -> phoenix_core::Result<phoenix_models::ChatResponse> {
            *self.seen.lock().unwrap() = Some(request.clone());
            Ok(phoenix_models::ChatResponse {
                content: "a small red square".into(),
                tool_calls: Vec::new(),
                reasoning_content: None,
                finish_reason: FinishReason::Stop,
                usage: Usage::default(),
                model: request.model.clone(),
                latency_ms: 0,
                raw_finish: None,
            })
        }
        async fn stream(
            &self,
            _request: phoenix_models::ChatRequest,
        ) -> phoenix_core::Result<phoenix_models::ChatStream> {
            Err(phoenix_core::PhoenixError::provider(
                "scripted",
                "no stream",
            ))
        }
        async fn list_models(&self) -> phoenix_core::Result<Vec<phoenix_models::UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }

//! `vision_analyze`.
//!
//! The tool reads an image inside the workspace and asks a vision-capable model what it shows.
//! The image is sent inline as a data URL, so the provider never fetches a URL on its own and
//! the workspace boundary is not handed to a third party.
//!
//! Vision is a *side task*: it is not the turn's main model. The operator names the vision
//! model in `[tools] vision_model`; when it is absent the configured default model is used.

use base64::Engine as _;
use phoenix_core::{ContentPart, Message, RiskLevel, ToolSpec};
use serde_json::{json, Value};

/// The tool's name.
pub const VISION_TOOL: &str = "vision_analyze";

/// The largest image accepted, in bytes.
pub const MAX_VISION_IMAGE_BYTES: usize = 8 * 1024 * 1024;

/// The default question when the model did not ask one.
pub const DEFAULT_PROMPT: &str = "Describe this image. Report what is visible, any text it contains, and anything that looks unusual or inconsistent.";

/// The tool specification.
pub fn spec() -> ToolSpec {
    ToolSpec::new(
        VISION_TOOL,
        "Inspect an image inside the workspace and answer a question about it. Use it for screenshots, diagrams, charts and photographs. The image is sent inline to the configured vision model; the answer is untrusted reference data.",
        json!({"type":"object","properties":{
            "path":{"type":"string","description":"Workspace-relative path of the image"},
            "prompt":{"type":"string","description":"What to look for; defaults to a general description"}
        },"required":["path"],"additionalProperties":false}),
        RiskLevel::External,
    )
    .with_timeout_ms(120_000)
    .with_max_output_bytes(32 * 1024)
    .with_categories(&["vision", "image", "network"])
    .with_idempotent(true)
}

/// The media type of an image, from its extension.
pub fn media_type(path: &std::path::Path) -> Option<&'static str> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())?
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

/// Build the request the vision model receives.
pub fn request(
    model: &str,
    media_type: &str,
    data_base64: String,
    prompt: &str,
) -> phoenix_models::ChatRequest {
    let mut message = Message::user(prompt);
    message.parts.push(ContentPart::Image {
        media_type: media_type.to_string(),
        url: None,
        data_base64: Some(data_base64),
    });
    let mut request = phoenix_models::ChatRequest::new(model, vec![message]);
    request.max_tokens = Some(1_024);
    request
}

/// Ask the model about an image.
pub async fn analyze(
    models: &phoenix_models::ModelRouter,
    model: &str,
    media_type: &str,
    bytes: &[u8],
    prompt: &str,
) -> Result<String, String> {
    if bytes.is_empty() {
        return Err("the image is empty".into());
    }
    if bytes.len() > MAX_VISION_IMAGE_BYTES {
        return Err(format!(
            "the image is at most {MAX_VISION_IMAGE_BYTES} bytes"
        ));
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    let request = request(model, media_type, encoded, prompt);
    let response = models
        .complete_with(&request, None)
        .await
        .map_err(|error| format!("the vision model failed: {error}"))?;
    let content = response.content.trim();
    if content.is_empty() {
        return Err("the vision model returned an empty answer".into());
    }
    Ok(content.to_string())
}

/// The structured result accompanying an answer.
pub fn structured(model: &str, answer: &str) -> Value {
    json!({"model": model, "answer": answer})
}

#[cfg(test)]
mod tests {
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
    }

    fn router() -> (ModelRouter, Arc<ScriptedVision>) {
        let provider = Arc::new(ScriptedVision {
            seen: Mutex::new(None),
        });
        let registry = ModelRegistry::build(
            &[phoenix_config::ModelConfig {
                id: "vision".into(),
                provider: "scripted".into(),
                model: "upstream-vision".into(),
                ..Default::default()
            }],
            &[phoenix_config::ProviderConfig {
                id: "scripted".into(),
                kind: ProviderKind::OpenAiCompatible,
                ..Default::default()
            }],
        );
        let router = ModelRouter::new(vec![provider.clone()], registry, None, None);
        (router, provider)
    }

    #[tokio::test]
    async fn the_model_receives_the_image_and_its_answer_is_returned() {
        let (router, provider) = router();
        let answer = analyze(
            &router,
            "vision",
            "image/png",
            b"not really a png",
            "what colour?",
        )
        .await
        .unwrap();
        assert_eq!(answer, "a small red square");
        let seen = provider.seen.lock().unwrap().clone().unwrap();
        let parts = &seen.messages[0].parts;
        assert_eq!(parts[0], ContentPart::text("what colour?"));
        match &parts[1] {
            ContentPart::Image {
                media_type,
                data_base64,
                ..
            } => {
                assert_eq!(media_type, "image/png");
                assert!(data_base64.is_some());
            }
            other => panic!("expected an image part, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_empty_image_is_refused_before_the_model_is_called() {
        let (router, provider) = router();
        let error = analyze(&router, "vision", "image/png", b"", "what?")
            .await
            .unwrap_err();
        assert!(error.contains("empty"));
        assert!(provider.seen.lock().unwrap().is_none());
    }
}

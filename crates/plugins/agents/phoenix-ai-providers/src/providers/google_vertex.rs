#[cfg(test)]
use serde_json::json;
use serde_json::Value;

use crate::event_stream::{
    create_assistant_message_event_stream, AssistantMessageEventStream, AssistantMessageEventWriter,
};
use crate::providers::google::{
    build_generate_content_params, resolve_simple_thinking, GoogleOptions,
};
use crate::providers::google_shared::API_GOOGLE_VERTEX;
use crate::providers::google_stream::{
    consume_google_generate_content_sse, finalize_google_stream_result, initial_google_message,
    send_google_generate_content_request,
};
use crate::providers::simple_options::build_base_options;
use crate::registry::Provider;
use crate::types::{AssistantMessage, Context, Model, SimpleStreamOptions, StreamOptions};
use crate::utils_inner::stream_failure::ProviderError;

pub const VERTEX_API_VERSION: &str = "v1";
const GCP_VERTEX_CREDENTIALS_MARKER: &str = "gcp-vertex-credentials";

#[derive(Clone, Debug, Default)]
pub struct GoogleVertexOptions {
    pub base: StreamOptions,
    pub tool_choice: Option<crate::providers::google::GoogleToolChoice>,
    pub thinking: Option<crate::providers::google::GoogleThinking>,
    pub project: Option<String>,
    pub location: Option<String>,
}

impl GoogleVertexOptions {
    #[must_use]
    pub fn from_base(base: StreamOptions) -> Self {
        Self {
            base,
            tool_choice: None,
            thinking: None,
            project: None,
            location: None,
        }
    }
}

fn resolve_api_key(options: &GoogleVertexOptions) -> Option<String> {
    let api_key = options
        .base
        .api_key
        .clone()
        .or_else(|| std::env::var("GOOGLE_CLOUD_API_KEY").ok())
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty());
    api_key.filter(|key| {
        key != GCP_VERTEX_CREDENTIALS_MARKER && !(key.starts_with('<') && key.ends_with('>'))
    })
}

fn resolve_project(options: &GoogleVertexOptions) -> Result<String, String> {
    options
        .project
        .clone()
        .or_else(|| std::env::var("GOOGLE_CLOUD_PROJECT").ok())
        .or_else(|| std::env::var("GCLOUD_PROJECT").ok())
        .ok_or_else(|| {
            "Vertex AI requires a project ID. Set GOOGLE_CLOUD_PROJECT/GCLOUD_PROJECT or pass project in options."
                .to_string()
        })
}

fn resolve_location(options: &GoogleVertexOptions) -> Result<String, String> {
    options
        .location
        .clone()
        .or_else(|| std::env::var("GOOGLE_CLOUD_LOCATION").ok())
        .ok_or_else(|| {
            "Vertex AI requires a location. Set GOOGLE_CLOUD_LOCATION or pass location in options."
                .to_string()
        })
}

fn resolve_adc_access_token() -> Result<String, String> {
    if let Ok(token) = std::env::var("GOOGLE_OAUTH_ACCESS_TOKEN") {
        if !token.trim().is_empty() {
            return Ok(token.trim().to_string());
        }
    }
    let output = std::process::Command::new("gcloud")
        .args(["auth", "print-access-token"])
        .output()
        .map_err(|error| format!("Failed to run gcloud for ADC access token: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "gcloud auth print-access-token failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if token.is_empty() {
        return Err("gcloud returned an empty access token".to_string());
    }
    Ok(token)
}

fn resolve_custom_base_url(base_url: &str) -> Option<String> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() || trimmed.contains("{location}") {
        return None;
    }
    Some(trimmed.to_string())
}

fn base_url_includes_api_version(base_url: &str) -> bool {
    let path = url::Url::parse(base_url)
        .map_or_else(|_| base_url.to_string(), |url| url.path().to_string());
    path.split('/').any(|part| {
        let stripped = part.strip_prefix('v').unwrap_or("");
        !stripped.is_empty()
            && stripped
                .chars()
                .all(|c| c.is_ascii_digit() || c == 'b' || c == 'e')
    })
}

#[must_use]
pub fn stream_google_vertex(
    model: &Model,
    context: &Context,
    options: Option<&GoogleVertexOptions>,
) -> AssistantMessageEventStream {
    let options = options.cloned();
    let model = model.clone();
    let context = context.clone();
    let (writer, reader) = create_assistant_message_event_stream();

    tokio::spawn(async move {
        let mut output = initial_google_message(&model, API_GOOGLE_VERTEX);
        let result = run_stream(&model, &context, options.as_ref(), &mut output, &writer).await;
        finalize_google_stream_result(result, &model, output, &writer);
    });

    reader
}

fn build_params(model: &Model, context: &Context, options: &GoogleVertexOptions) -> Value {
    build_generate_content_params(
        model,
        context,
        &options.base,
        options.thinking.as_ref(),
        options.tool_choice,
    )
}

async fn run_stream(
    model: &Model,
    context: &Context,
    options: Option<&GoogleVertexOptions>,
    output: &mut AssistantMessage,
    writer: &AssistantMessageEventWriter,
) -> Result<(), ProviderError> {
    let options = options.cloned().unwrap_or_default();

    if options
        .base
        .signal
        .as_ref()
        .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    {
        return Err(ProviderError::Aborted);
    }

    let mut params = build_params(model, context, &options);
    if let Some(on_payload) = &options.base.on_payload {
        if let Some(next) = on_payload(params.clone(), model) {
            params = next;
        }
    }

    let custom_base = resolve_custom_base_url(&model.base_url);
    let url = if let Some(base) = &custom_base {
        if base_url_includes_api_version(base) {
            format!(
                "{}/models/{}:streamGenerateContent?alt=sse",
                base.trim_end_matches('/'),
                model.id
            )
        } else {
            format!(
                "{}/{VERTEX_API_VERSION}/models/{}:streamGenerateContent?alt=sse",
                base.trim_end_matches('/'),
                model.id
            )
        }
    } else {
        let project = resolve_project(&options).map_err(ProviderError::Message)?;
        let location = resolve_location(&options).map_err(ProviderError::Message)?;
        format!(
            "https://aiplatform.googleapis.com/{VERTEX_API_VERSION}/projects/{project}/locations/{location}/publishers/google/models/{}:streamGenerateContent?alt=sse",
            model.id
        )
    };

    let mut headers: Vec<(String, String)> = Vec::new();
    for (name, value) in model.headers.iter().flatten() {
        headers.push((name.clone(), value.clone()));
    }
    if let Some(options_headers) = &options.base.headers {
        for (name, value) in options_headers {
            headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
            headers.push((name.clone(), value.clone()));
        }
    }
    let api_key = resolve_api_key(&options);
    if let Some(api_key) = api_key {
        headers.push(("x-goog-api-key".into(), api_key));
    } else {
        let token = resolve_adc_access_token().map_err(ProviderError::Message)?;
        headers.push(("Authorization".into(), format!("Bearer {token}")));
    }

    let response =
        send_google_generate_content_request(url, headers, &params, &options.base, model).await?;
    consume_google_generate_content_sse(response, model, output, writer, "Vertex", &options.base)
        .await
}

#[must_use]
pub fn stream_simple_google_vertex(
    model: &Model,
    context: &Context,
    options: Option<&SimpleStreamOptions>,
) -> AssistantMessageEventStream {
    let base = build_base_options(model, options, None);
    let stream_options = GoogleVertexOptions {
        base,
        thinking: Some(resolve_simple_thinking(model, options)),
        tool_choice: None,
        project: None,
        location: None,
    };
    stream_google_vertex(model, context, Some(&stream_options))
}

#[derive(Debug)]
pub struct GoogleVertexProvider;

impl Provider for GoogleVertexProvider {
    fn api(&self) -> &str {
        API_GOOGLE_VERTEX
    }

    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: Option<&StreamOptions>,
    ) -> AssistantMessageEventStream {
        let options = options.map(|base| GoogleVertexOptions::from_base(base.clone()));
        stream_google_vertex(model, context, options.as_ref())
    }

    fn stream_simple(
        &self,
        model: &Model,
        context: &Context,
        options: Option<&SimpleStreamOptions>,
    ) -> AssistantMessageEventStream {
        stream_simple_google_vertex(model, context, options)
    }
}

#[allow(dead_code)]
fn _options_marker() -> Option<GoogleOptions> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ModelThinkingLevel;

    fn gemma4_model() -> Model {
        serde_json::from_value::<Model>(json!({
            "id": "gemma-4-26b-a4b-it", "name": "Gemma 4 26B (Vertex)",
            "api": "google-vertex", "provider": "google-vertex",
            "baseUrl": "https://{location}-aiplatform.googleapis.com",
            "reasoning": true, "input": ["text"],
            "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
            "contextWindow": 131_072, "maxTokens": 8_192
        }))
        .unwrap()
    }

    fn vertex_options(reasoning: ModelThinkingLevel) -> GoogleVertexOptions {
        let simple = SimpleStreamOptions {
            reasoning: Some(reasoning),
            ..SimpleStreamOptions::default()
        };
        let base = build_base_options(&gemma4_model(), Some(&simple), None);
        GoogleVertexOptions {
            thinking: Some(resolve_simple_thinking(&gemma4_model(), Some(&simple))),
            base,
            ..GoogleVertexOptions::default()
        }
    }

    #[test]
    fn gemma4_reasoning_uses_thinking_levels_not_budgets() {
        let model = gemma4_model();

        let opts = vertex_options(ModelThinkingLevel::Off);
        let params = build_params(&model, &Context::default(), &opts);
        assert_eq!(
            params["generationConfig"]["thinkingConfig"],
            json!({ "thinkingLevel": "MINIMAL" })
        );

        let thinking = vertex_options(ModelThinkingLevel::Low).thinking;
        let thinking = thinking.as_ref().expect("thinking options");
        assert!(thinking.enabled);
        assert_eq!(thinking.budget_tokens, None);
        assert_eq!(
            thinking
                .level
                .map(crate::providers::google_shared::GoogleThinkingLevel::as_str),
            Some("MINIMAL")
        );

        let opts = vertex_options(ModelThinkingLevel::High);
        let params = build_params(&model, &Context::default(), &opts);
        assert_eq!(
            params["generationConfig"]["thinkingConfig"],
            json!({ "includeThoughts": true, "thinkingLevel": "HIGH" })
        );
    }

    #[test]
    fn level_mapped_models_use_thinking_levels_on_vertex() {
        let model = serde_json::from_value::<Model>(json!({
            "id": "gemini-4-argon", "name": "Gemini 4 Argon",
            "api": "google-vertex", "provider": "google-vertex",
            "baseUrl": "https://{location}-aiplatform.googleapis.com",
            "reasoning": true,
            "thinkingLevelMap": {
                "off": null, "minimal": null, "low": "low", "medium": "medium",
                "high": "high", "xhigh": null, "max": null
            },
            "input": ["text"],
            "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
            "contextWindow": 1_048_576, "maxTokens": 32_768
        }))
        .unwrap();
        let configs = [ModelThinkingLevel::Off, ModelThinkingLevel::Medium].map(|reasoning| {
            let simple = SimpleStreamOptions {
                reasoning: Some(reasoning),
                ..SimpleStreamOptions::default()
            };
            let opts = GoogleVertexOptions {
                thinking: Some(resolve_simple_thinking(&model, Some(&simple))),
                base: build_base_options(&model, Some(&simple), None),
                ..GoogleVertexOptions::default()
            };
            build_params(&model, &Context::default(), &opts)["generationConfig"]["thinkingConfig"]
                .clone()
        });
        assert_eq!(
            configs,
            [
                json!({ "thinkingLevel": "LOW" }),
                json!({ "includeThoughts": true, "thinkingLevel": "MEDIUM" }),
            ]
        );
    }

    #[test]
    fn mapless_gemini4_uses_thinking_levels_on_vertex() {
        let model = serde_json::from_value::<Model>(json!({
            "id": "gemini-4-argon", "name": "Gemini 4 Argon",
            "api": "google-vertex", "provider": "google-vertex",
            "baseUrl": "https://{location}-aiplatform.googleapis.com",
            "reasoning": true, "input": ["text"],
            "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
            "contextWindow": 1_048_576, "maxTokens": 32_768
        }))
        .unwrap();
        let configs = [
            ModelThinkingLevel::Off,
            ModelThinkingLevel::Minimal,
            ModelThinkingLevel::Low,
            ModelThinkingLevel::Medium,
            ModelThinkingLevel::High,
        ]
        .map(|reasoning| {
            let simple = SimpleStreamOptions {
                reasoning: Some(reasoning),
                ..SimpleStreamOptions::default()
            };
            let opts = GoogleVertexOptions {
                thinking: Some(resolve_simple_thinking(&model, Some(&simple))),
                base: build_base_options(&model, Some(&simple), None),
                ..GoogleVertexOptions::default()
            };
            build_params(&model, &Context::default(), &opts)["generationConfig"]["thinkingConfig"]
                .clone()
        });
        assert_eq!(
            configs,
            [
                json!({ "thinkingLevel": "LOW" }),
                json!({ "includeThoughts": true, "thinkingLevel": "LOW" }),
                json!({ "includeThoughts": true, "thinkingLevel": "LOW" }),
                json!({ "includeThoughts": true, "thinkingLevel": "MEDIUM" }),
                json!({ "includeThoughts": true, "thinkingLevel": "HIGH" }),
            ]
        );
    }

    #[test]
    fn system_instruction_is_sent_as_content_parts() {
        let context = Context {
            system_prompt: Some("You are terse.".into()),
            ..Context::default()
        };
        let params = build_params(&gemma4_model(), &context, &GoogleVertexOptions::default());
        assert_eq!(
            params["systemInstruction"],
            json!({ "parts": [{ "text": "You are terse." }] })
        );
    }

    #[test]
    fn gemini2_keeps_the_budget_arm() {
        let model = serde_json::from_value::<Model>(json!({
            "id": "gemini-2.5-pro", "name": "Gemini 2.5 Pro",
            "api": "google-vertex", "provider": "google-vertex",
            "baseUrl": "https://{location}-aiplatform.googleapis.com",
            "reasoning": true, "input": ["text"],
            "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
            "contextWindow": 1_000_000, "maxTokens": 65_536
        }))
        .unwrap();
        let simple = SimpleStreamOptions {
            reasoning: Some(ModelThinkingLevel::High),
            ..SimpleStreamOptions::default()
        };
        let thinking = resolve_simple_thinking(&model, Some(&simple));
        assert!(thinking.enabled);
        assert_eq!(thinking.level, None);
        assert_eq!(thinking.budget_tokens, Some(32768));
    }
}

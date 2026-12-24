use async_trait::async_trait;
use futures::Stream;
use rmcp::model::Tool;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::pin::Pin;
use tokio::sync::watch;

use crate::{
    canonical::{
        catalog::ProviderSetupMetadata, map_to_canonical_model, recommended_models_from_registry,
        CanonicalModelRegistry,
    },
    conversation::{
        message::{Message, MessageContentBlock},
        token_usage::{ProviderUsage, Usage},
    },
    errors::ProviderError,
    maybe_send::{MaybeSend, MaybeSync},
    model::ModelConfig,
    permission::PermissionConfirmation,
    phoenix_mode::PhoenixMode,
    retry::RetryConfig,
    thinking::ThinkingEffortSupport,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderMetadata {
    pub name: String,
    pub display_name: String,
    pub description: String,
    /// Adapter slot for the resolved default model id. Callers populate it from
    /// `Config::default_model_id()` (or the operator `ModelConfigHandle`); the
    /// metadata itself is never a second source of truth for the default.
    pub default_model: String,
    pub known_models: Vec<ModelInfo>,
    pub model_doc_link: String,
    pub config_keys: Vec<ConfigKey>,
    #[serde(default)]
    pub setup_steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<ProviderSetupMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<ProviderDeprecation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDeprecation {
    pub replacement: Option<String>,
}

impl ProviderMetadata {
    #[must_use]
    pub fn new(
        name: &str,
        display_name: &str,
        description: &str,
        default_model: &str,
        model_names: Vec<&str>,
        model_doc_link: &str,
        config_keys: Vec<ConfigKey>,
    ) -> Self {
        Self {
            name: name.to_string(),
            display_name: display_name.to_string(),
            description: description.to_string(),
            default_model: default_model.to_string(),
            known_models: model_names
                .into_iter()
                .map(|model_name| model_info_for_provider_model(name, model_name))
                .collect(),
            model_doc_link: model_doc_link.to_string(),
            config_keys,
            setup_steps: vec![],
            setup: None,
            deprecated: None,
        }
    }

    #[must_use]
    pub fn with_models(
        name: &str,
        display_name: &str,
        description: &str,
        default_model: &str,
        models: Vec<ModelInfo>,
        model_doc_link: &str,
        config_keys: Vec<ConfigKey>,
    ) -> Self {
        Self {
            name: name.to_string(),
            display_name: display_name.to_string(),
            description: description.to_string(),
            default_model: default_model.to_string(),
            known_models: models,
            model_doc_link: model_doc_link.to_string(),
            config_keys,
            setup_steps: vec![],
            setup: None,
            deprecated: None,
        }
    }

    #[must_use]
    pub fn empty() -> Self {
        Self {
            name: String::new(),
            display_name: String::new(),
            description: String::new(),
            default_model: String::new(),
            known_models: vec![],
            model_doc_link: String::new(),
            config_keys: vec![],
            setup_steps: vec![],
            setup: None,
            deprecated: None,
        }
    }

    /// Adapter helper: store the id already resolved by operator config
    /// (`Config::default_model_id()`), without re-resolving or inventing one.
    #[must_use]
    pub fn with_resolved_default_model(
        mut self,
        resolved_default_model: impl Into<String>,
    ) -> Self {
        self.default_model = resolved_default_model.into();
        self
    }

    #[must_use]
    pub fn with_setup_steps(mut self, steps: Vec<&str>) -> Self {
        self.setup_steps = steps.into_iter().map(ToString::to_string).collect();
        self
    }

    #[must_use]
    pub fn with_setup(mut self, setup: ProviderSetupMetadata) -> Self {
        self.setup = Some(setup);
        self
    }

    #[must_use]
    pub fn deprecated(mut self, replacement: Option<&str>) -> Self {
        self.deprecated = Some(ProviderDeprecation {
            replacement: replacement.map(str::to_string),
        });
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Wire-format serde DTO for a provider config key; required, secret, oauth_flow, device_code_flow and primary are independent serialized facts, and enum grouping would change the JSON contract"
)]
pub struct ConfigKey {
    pub name: String,
    pub required: bool,
    pub secret: bool,
    pub default: Option<String>,
    pub oauth_flow: bool,
    #[serde(default)]
    pub device_code_flow: bool,
    #[serde(default)]
    pub primary: bool,
}

impl ConfigKey {
    #[must_use]
    pub fn new(
        name: &str,
        required: bool,
        secret: bool,
        default: Option<&str>,
        primary: bool,
    ) -> Self {
        Self {
            name: name.to_string(),
            required,
            secret,
            default: default.map(ToString::to_string),
            oauth_flow: false,
            device_code_flow: false,
            primary,
        }
    }

    #[must_use]
    pub fn new_oauth(
        name: &str,
        required: bool,
        secret: bool,
        default: Option<&str>,
        primary: bool,
    ) -> Self {
        Self {
            name: name.to_string(),
            required,
            secret,
            default: default.map(ToString::to_string),
            oauth_flow: true,
            device_code_flow: false,
            primary,
        }
    }

    #[must_use]
    pub fn new_oauth_device_code(
        name: &str,
        required: bool,
        secret: bool,
        default: Option<&str>,
        primary: bool,
    ) -> Self {
        Self {
            name: name.to_string(),
            required,
            secret,
            default: default.map(ToString::to_string),
            oauth_flow: true,
            device_code_flow: true,
            primary,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingPreservationFormat {
    ContentPrepend,
    ContentXml,
    ReasoningContent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_model: Option<String>,
    pub context_limit: Option<usize>,
    pub input_token_cost: Option<f64>,
    pub output_token_cost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_token_cost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_token_cost: Option<f64>,
    pub currency: Option<String>,
    pub supports_cache_control: Option<bool>,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_vision: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_preservation_format: Option<ThinkingPreservationFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_params: Option<HashMap<String, Value>>,
}

impl ModelInfo {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            resolved_model: None,
            context_limit: None,
            input_token_cost: None,
            output_token_cost: None,
            cache_read_token_cost: None,
            cache_write_token_cost: None,
            currency: None,
            supports_cache_control: None,
            reasoning: false,
            supports_vision: None,
            thinking_preservation_format: None,
            request_params: None,
        }
    }

    #[must_use]
    pub fn with_context_limit(mut self, context_limit: usize) -> Self {
        self.context_limit = Some(context_limit);
        self
    }

    #[must_use]
    pub fn with_optional_context_limit(mut self, context_limit: Option<usize>) -> Self {
        self.context_limit = context_limit;
        self
    }

    #[must_use]
    pub fn with_vision_support(mut self, supports_vision: bool) -> Self {
        self.supports_vision = Some(supports_vision);
        self
    }

    pub fn with_cost(
        name: impl Into<String>,
        context_limit: usize,
        input_cost: f64,
        output_cost: f64,
    ) -> Self {
        Self {
            name: name.into(),
            resolved_model: None,
            context_limit: Some(context_limit),
            input_token_cost: Some(input_cost),
            output_token_cost: Some(output_cost),
            cache_read_token_cost: None,
            cache_write_token_cost: None,
            currency: Some("$".to_string()),
            supports_cache_control: None,
            reasoning: false,
            supports_vision: None,
            thinking_preservation_format: None,
            request_params: None,
        }
    }
}

pub trait ProviderDescriptor {
    fn metadata() -> ProviderMetadata;
}

#[cfg(not(target_arch = "wasm32"))]
pub type MessageStream = Pin<
    Box<dyn Stream<Item = Result<(Option<Message>, Option<ProviderUsage>), ProviderError>> + Send>,
>;

#[cfg(target_arch = "wasm32")]
pub type MessageStream =
    Pin<Box<dyn Stream<Item = Result<(Option<Message>, Option<ProviderUsage>), ProviderError>>>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionRouting {
    ActionRequired,
    Noop,
}

#[must_use]
pub fn model_info_for_provider_model(provider_name: &str, model_name: &str) -> ModelInfo {
    let registry = CanonicalModelRegistry::bundled().ok();
    let canonical = registry.as_ref().and_then(|registry| {
        let canonical_id = map_to_canonical_model(provider_name, model_name, registry)?;
        let (provider, model) = canonical_id.split_once('/')?;
        registry.get(provider, model)
    });

    let reasoning = canonical
        .as_ref()
        .and_then(|model| model.reasoning)
        .unwrap_or_else(|| ModelConfig::new(model_name).is_reasoning_model());

    ModelInfo {
        name: model_name.to_string(),
        resolved_model: None,
        context_limit: canonical.as_ref().map(|model| model.limit.context),
        input_token_cost: None,
        output_token_cost: None,
        cache_read_token_cost: None,
        cache_write_token_cost: None,
        currency: None,
        supports_cache_control: None,
        reasoning,
        supports_vision: None,
        thinking_preservation_format: None,
        request_params: None,
    }
}

#[must_use]
pub fn find_declared_model<'a>(models: &'a [ModelInfo], model_name: &str) -> Option<&'a ModelInfo> {
    models.iter().find(|model| model.name == model_name)
}

#[must_use]
pub fn merge_configured_model_info(
    provider_name: &str,
    model_names: &[String],
    configured: &[ModelInfo],
) -> Vec<ModelInfo> {
    model_names
        .iter()
        .map(|model_name| {
            configured
                .iter()
                .find(|declared| declared.name == *model_name)
                .cloned()
                .unwrap_or_else(|| model_info_for_provider_model(provider_name, model_name))
        })
        .collect()
}

#[must_use]
pub fn known_models_from_registry(provider: &str) -> Vec<ModelInfo> {
    recommended_models_from_registry(provider)
        .into_iter()
        .map(|name| model_info_for_provider_model(provider, &name))
        .collect()
}

/// Collects a streamed assistant turn into its final message and usage.
///
/// # Errors
///
/// Returns [`ProviderError`] when the stream yields an error item, or when it
/// ends without producing any message.
pub async fn collect_stream(
    mut stream: MessageStream,
) -> Result<(Message, ProviderUsage), ProviderError> {
    use futures::StreamExt;

    let mut final_message: Option<Message> = None;
    let mut final_usage: Option<ProviderUsage> = None;

    while let Some(result) = stream.next().await {
        let (msg_opt, usage_opt) = result?;

        if let Some(msg) = msg_opt {
            final_message = Some(match final_message {
                Some(mut prev) => {
                    let is_single_block_delta = msg.content.len() == 1;
                    for new_content in msg.content {
                        match (&mut prev.content.last_mut(), &new_content) {
                            (
                                Some(MessageContentBlock::Text(last_text)),
                                MessageContentBlock::Text(new_text),
                            ) if last_text
                                .annotations
                                .as_ref()
                                .and_then(|a| a.audience.as_ref())
                                == new_text
                                    .annotations
                                    .as_ref()
                                    .and_then(|a| a.audience.as_ref()) =>
                            {
                                last_text.text.push_str(&new_text.text);
                            }
                            (
                                Some(MessageContentBlock::Thinking(last_thinking)),
                                MessageContentBlock::Thinking(new_thinking),
                            ) if is_single_block_delta
                                && (last_thinking.signature.is_empty()
                                    || new_thinking.signature == last_thinking.signature) =>
                            {
                                last_thinking.thinking.push_str(&new_thinking.thinking);
                                if !new_thinking.signature.is_empty() {
                                    last_thinking.signature.clone_from(&new_thinking.signature);
                                }
                            }
                            _ => {
                                prev.content.push(new_content);
                            }
                        }
                    }
                    prev
                }
                None => msg,
            });
        }

        if let Some(usage) = usage_opt {
            final_usage = Some(usage);
        }
    }

    match (final_message, final_usage) {
        (Some(msg), usage) => {
            let usage = usage
                .unwrap_or_else(|| ProviderUsage::new("unknown".to_string(), Usage::default()));
            Ok((msg, usage))
        }
        (None, Some(usage)) => Ok((
            Message::new(
                rmcp::model::Role::Assistant,
                chrono::Utc::now().timestamp(),
                Vec::new(),
            ),
            usage,
        )),
        (None, None) => Err(ProviderError::ExecutionError(
            "Stream yielded no message".to_string(),
        )),
    }
}

pub fn stream_from_single_message(message: Message, usage: ProviderUsage) -> MessageStream {
    let stream = futures::stream::once(async move { Ok((Some(message), Some(usage))) });
    Box::pin(stream)
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait(?Send))]
pub trait Provider: MaybeSend + MaybeSync {
    fn get_name(&self) -> &str;

    fn provider_session_id(&self) -> Option<String> {
        None
    }

    async fn resume(&self, _session_id: &str) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn stream(
        &self,
        model_config: &ModelConfig,
        system: &str,
        messages: &[Message],
        tools: &[Tool],
    ) -> Result<MessageStream, ProviderError>;

    async fn complete(
        &self,
        model_config: &ModelConfig,
        system: &str,
        messages: &[Message],
        tools: &[Tool],
    ) -> Result<(Message, ProviderUsage), ProviderError> {
        let stream = self.stream(model_config, system, messages, tools).await?;
        collect_stream(stream).await
    }

    async fn get_context_limit(&self, model: &str, override_limit: Option<usize>) -> usize {
        crate::context_limit::ContextLimitResolver::new(self.get_name())
            .resolve(model, override_limit, || async { Ok(None) })
            .await
    }

    fn retry_config(&self) -> RetryConfig {
        RetryConfig::default()
    }

    async fn fetch_supported_models(&self) -> Result<Vec<String>, ProviderError> {
        Ok(vec![])
    }

    async fn fetch_supported_model_info(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(self
            .fetch_supported_models()
            .await?
            .iter()
            .map(|model_name| model_info_for_provider_model(self.get_name(), model_name))
            .collect())
    }

    async fn fetch_model_info(&self, model_name: &str) -> Result<ModelInfo, ProviderError> {
        Ok(model_info_for_provider_model(self.get_name(), model_name))
    }

    fn skip_canonical_filtering(&self) -> bool {
        false
    }

    async fn fetch_recommended_models(&self, toolshim: bool) -> Result<Vec<String>, ProviderError> {
        let all_models = self.fetch_supported_models().await?;

        if self.skip_canonical_filtering() {
            return Ok(all_models);
        }

        let registry = CanonicalModelRegistry::bundled().map_err(|e| {
            ProviderError::ExecutionError(format!("Failed to load canonical registry: {e}"))
        })?;

        let provider_name = self.get_name();

        let mut models_with_dates: Vec<(String, Option<String>)> = all_models
            .iter()
            .filter_map(|model| {
                let canonical_model = map_to_canonical_model(provider_name, model, &registry)
                    .and_then(|canonical_id| {
                        let (provider, model_name) = canonical_id.split_once('/')?;
                        registry.get(provider, model_name)
                    });
                let Some(canonical_model) = canonical_model else {
                    return Some((model.clone(), None));
                };

                if !canonical_model
                    .modalities
                    .input
                    .contains(&crate::canonical::Modality::Text)
                {
                    return None;
                }

                if !canonical_model.tool_call && !toolshim {
                    return None;
                }

                let release_date = canonical_model.release_date.clone();

                Some((model.clone(), release_date))
            })
            .collect();

        models_with_dates.sort_by(|a, b| match (&a.1, &b.1) {
            (Some(date_a), Some(date_b)) => date_b.cmp(date_a),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.0.cmp(&b.0),
        });

        let inventory_models: Vec<String> = models_with_dates
            .into_iter()
            .map(|(name, _)| name)
            .collect();

        if inventory_models.is_empty() {
            Ok(all_models)
        } else {
            Ok(inventory_models)
        }
    }

    async fn fetch_recommended_model_info(
        &self,
        toolshim: bool,
    ) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(self
            .fetch_recommended_models(toolshim)
            .await?
            .iter()
            .map(|model_name| model_info_for_provider_model(self.get_name(), model_name))
            .collect())
    }

    async fn map_to_canonical_model(
        &self,
        provider_model: &str,
    ) -> Result<Option<String>, ProviderError> {
        let registry = CanonicalModelRegistry::bundled().map_err(|e| {
            ProviderError::ExecutionError(format!("Failed to load canonical registry: {e}"))
        })?;

        Ok(map_to_canonical_model(
            self.get_name(),
            provider_model,
            &registry,
        ))
    }

    fn manages_own_context(&self) -> bool {
        false
    }

    fn uses_local_session_naming(&self) -> bool {
        self.manages_own_context()
    }

    fn supports_builtin_tools(&self) -> bool {
        !self.manages_own_context()
    }

    async fn configure_oauth(&self) -> Result<(), ProviderError> {
        Err(ProviderError::ExecutionError(
            "OAuth configuration not supported by this provider".to_string(),
        ))
    }

    async fn refresh_credentials(&self) -> Result<(), ProviderError> {
        Err(ProviderError::NotImplemented(
            "credential refresh not supported by this provider".to_string(),
        ))
    }

    async fn update_mode(
        &self,
        _session_id: &str,
        _mode: PhoenixMode,
    ) -> Result<(), ProviderError> {
        Ok(())
    }

    fn thinking_effort_support(&self) -> ThinkingEffortSupport {
        ThinkingEffortSupport::Unspecified
    }

    fn subscribe_thinking_effort_support(&self) -> Option<watch::Receiver<ThinkingEffortSupport>> {
        None
    }

    async fn set_thinking_effort(
        &self,
        _session_id: &str,
        _value: &str,
    ) -> Result<bool, ProviderError> {
        Ok(false)
    }

    async fn apply_model_selection(
        &self,
        _model_config: &ModelConfig,
    ) -> Result<(), ProviderError> {
        Ok(())
    }

    fn permission_routing(&self) -> PermissionRouting {
        PermissionRouting::Noop
    }

    async fn handle_permission_confirmation(
        &self,
        _request_id: &str,
        _confirmation: &PermissionConfirmation,
    ) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_case::test_case;

    #[test]
    fn merge_configured_model_info_falls_back_to_registry_for_undeclared_models() {
        let declared = ModelInfo {
            reasoning: true,
            ..ModelInfo::new("declared-model").with_context_limit(4096)
        };

        let merged = merge_configured_model_info(
            "openai",
            &["declared-model".to_string(), "gpt-4o".to_string()],
            std::slice::from_ref(&declared),
        );

        assert_eq!(merged.first().unwrap().context_limit, Some(4096));
        assert!(merged.first().unwrap().reasoning);

        assert_eq!(merged.get(1).unwrap().name, "gpt-4o");
        assert_eq!(
            merged.get(1).unwrap().context_limit,
            model_info_for_provider_model("openai", "gpt-4o").context_limit
        );
    }

    struct ModelInventoryProvider {
        models: Vec<String>,
    }

    #[async_trait]
    impl Provider for ModelInventoryProvider {
        fn get_name(&self) -> &'static str {
            "xai"
        }

        async fn stream(
            &self,
            _model_config: &ModelConfig,
            _system: &str,
            _messages: &[Message],
            _tools: &[Tool],
        ) -> Result<MessageStream, ProviderError> {
            Ok(Box::pin(futures::stream::empty()))
        }

        async fn fetch_supported_models(&self) -> Result<Vec<String>, ProviderError> {
            Ok(self.models.clone())
        }
    }

    fn content_from_str(s: String) -> MessageContentBlock {
        if let Some(img_data) = s.strip_prefix("*img:") {
            MessageContentBlock::image(format!("http://example.com/{img_data}"), "image/png")
        } else if let Some(tool_name) = s.strip_prefix("*tool:") {
            let tool_call = Ok(
                rmcp::model::CallToolRequestParams::new(tool_name.to_string())
                    .with_arguments(serde_json::Map::new()),
            );
            MessageContentBlock::tool_request(format!("tool_{tool_name}"), tool_call)
        } else {
            MessageContentBlock::text(s)
        }
    }

    fn create_test_stream(
        items: Vec<String>,
    ) -> impl Stream<Item = Result<(Option<Message>, Option<ProviderUsage>), ProviderError>> {
        use futures::stream;
        stream::iter(items.into_iter().map(|item| {
            let content = content_from_str(item);
            let message = Message::new(
                rmcp::model::Role::Assistant,
                chrono::Utc::now().timestamp(),
                vec![content],
            );
            Ok((Some(message), None))
        }))
    }

    fn content_to_strings(msg: &Message) -> Vec<String> {
        msg.content
            .iter()
            .map(|c| match c {
                MessageContentBlock::Text(t) => t.text.clone(),
                MessageContentBlock::Image(_) => "*img".to_string(),
                MessageContentBlock::ToolRequest(tr) => {
                    if let Ok(call) = &tr.tool_call {
                        format!("*tool:{}", call.name)
                    } else {
                        "*tool:error".to_string()
                    }
                }
                _ => "*other".to_string(),
            })
            .collect()
    }

    #[test_case(
        vec!["Hello", " ", "world"],
        vec!["Hello world"]
        ; "consecutive text coalesces"
    )]
    #[test_case(
        vec!["Hello", "*img:pic1", "world"],
        vec!["Hello", "*img", "world"]
        ; "non-text breaks coalescing"
    )]
    #[test_case(
        vec!["A", "B", "*img:pic1", "C", "D", "*tool:read", "E", "F"],
        vec!["AB", "*img", "CD", "*tool:read", "EF"]
        ; "multiple text groups"
    )]
    #[test_case(
        vec!["Text1", "*img:pic", "Text2"],
        vec!["Text1", "*img", "Text2"]
        ; "mixed content in chunk"
    )]
    #[tokio::test]
    async fn test_collect_stream_coalescing(input_items: Vec<&str>, expected: Vec<&str>) {
        let items: Vec<String> = input_items.into_iter().map(ToString::to_string).collect();
        let stream = create_test_stream(items);
        let (msg, _) = collect_stream(Box::pin(stream)).await.unwrap();
        assert_eq!(content_to_strings(&msg), expected);
    }

    #[tokio::test]
    async fn test_collect_stream_defaults_usage() {
        let stream = create_test_stream(vec!["Hello".to_string()]);
        let (msg, usage) = collect_stream(Box::pin(stream)).await.unwrap();
        assert_eq!(content_to_strings(&msg), vec!["Hello"]);
        assert_eq!(usage.model, "unknown");
    }

    #[tokio::test]
    async fn test_collect_stream_usage_only_yields_empty_message() {
        let usage = ProviderUsage::new("claude-sonnet-4".to_string(), Usage::default());
        let stream = futures::stream::once(async move { Ok((None, Some(usage))) });
        let (msg, usage) = collect_stream(Box::pin(stream)).await.unwrap();
        assert_eq!(msg.content, Vec::<MessageContentBlock>::new());
        assert_eq!(usage.model, "claude-sonnet-4");
    }

    #[tokio::test]
    async fn test_collect_stream_no_message_no_usage_errors() {
        let stream = futures::stream::empty();
        let result = collect_stream(Box::pin(stream)).await;
        assert!(matches!(result, Err(ProviderError::ExecutionError(_))));
    }

    #[tokio::test]
    async fn test_collect_stream_preserves_text_audience_boundaries() {
        use futures::stream;
        use rmcp::model::{Annotations, Role, TextContent};

        let message = |text: &str, audience| {
            Message::assistant().with_content(MessageContentBlock::Text(
                TextContent::new(text)
                    .with_annotations(Annotations::default().with_audience(vec![audience])),
            ))
        };
        let stream = stream::iter([
            Ok((Some(message("public", Role::User)), None)),
            Ok((Some(message("private", Role::Assistant)), None)),
        ]);

        let (message, _) = collect_stream(Box::pin(stream)).await.unwrap();

        assert_eq!(message.content.len(), 2);
        assert_eq!(message.user_visible_content().as_concat_text(), "public");
        assert_eq!(message.agent_visible_content().as_concat_text(), "private");
    }

    #[tokio::test]
    async fn test_collect_stream_coalesces_thinking_deltas() {
        use futures::stream;

        let delta = |t: &str| Ok((Some(Message::assistant().with_thinking(t, "")), None));
        let stream = stream::iter([delta("Thinking"), delta(" Process"), delta(":")]);

        let (message, _) = collect_stream(Box::pin(stream)).await.unwrap();

        assert_eq!(
            message.content.len(),
            1,
            "thinking deltas must coalesce into one block, got {:?}",
            message.content
        );
        match &message.content.first().unwrap() {
            MessageContentBlock::Thinking(t) => assert_eq!(t.thinking, "Thinking Process:"),
            other => panic!("expected Thinking, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_collect_stream_never_merges_distinctly_signed_thinking_blocks() {
        use futures::stream;

        let delta =
            |t: &str, sig: &str| Ok((Some(Message::assistant().with_thinking(t, sig)), None));
        let stream = stream::iter([delta("first", "sig-a"), delta("second", "sig-b")]);

        let (message, _) = collect_stream(Box::pin(stream)).await.unwrap();

        assert_eq!(message.content.len(), 2);
        match (
            &message.content.first().unwrap(),
            &message.content.get(1).unwrap(),
        ) {
            (MessageContentBlock::Thinking(a), MessageContentBlock::Thinking(b)) => {
                assert_eq!(a.thinking, "first");
                assert_eq!(a.signature, "sig-a");
                assert_eq!(b.thinking, "second");
                assert_eq!(b.signature, "sig-b");
            }
            other => panic!("expected two Thinking blocks, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_collect_stream_unsigned_body_adopts_closing_signature() {
        use futures::stream;

        let delta =
            |t: &str, sig: &str| Ok((Some(Message::assistant().with_thinking(t, sig)), None));
        let stream = stream::iter([
            delta("Thinking", ""),
            delta(" more", ""),
            delta("", "sig-final"),
        ]);

        let (message, _) = collect_stream(Box::pin(stream)).await.unwrap();

        assert_eq!(message.content.len(), 1);
        match &message.content.first().unwrap() {
            MessageContentBlock::Thinking(t) => {
                assert_eq!(t.thinking, "Thinking more");
                assert_eq!(t.signature, "sig-final");
            }
            other => panic!("expected Thinking, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_collect_stream_unsigned_thinking_after_signed_starts_a_new_block() {
        use futures::stream;

        let delta =
            |t: &str, sig: &str| Ok((Some(Message::assistant().with_thinking(t, sig)), None));
        let stream = stream::iter([delta("first", "sig-a"), delta("second", "")]);

        let (message, _) = collect_stream(Box::pin(stream)).await.unwrap();

        assert_eq!(message.content.len(), 2);
        match (
            &message.content.first().unwrap(),
            &message.content.get(1).unwrap(),
        ) {
            (MessageContentBlock::Thinking(a), MessageContentBlock::Thinking(b)) => {
                assert_eq!(a.thinking, "first");
                assert_eq!(a.signature, "sig-a");
                assert_eq!(b.thinking, "second");
                assert_eq!(b.signature, "");
            }
            other => panic!("expected two Thinking blocks, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_collect_stream_multi_block_chunk_does_not_merge_into_prior_thinking() {
        use futures::stream;

        let unsigned_delta = |t: &str| Ok((Some(Message::assistant().with_thinking(t, "")), None));
        let multi_block = Ok((
            Some(
                Message::assistant()
                    .with_thinking("next", "sig")
                    .with_text("after"),
            ),
            None,
        ));
        let stream = stream::iter([unsigned_delta("prior"), multi_block]);

        let (message, _) = collect_stream(Box::pin(stream)).await.unwrap();

        assert_eq!(message.content.len(), 3, "got {:?}", message.content);
        match (
            &message.content.first().unwrap(),
            &message.content.get(1).unwrap(),
            &message.content.get(2).unwrap(),
        ) {
            (
                MessageContentBlock::Thinking(a),
                MessageContentBlock::Thinking(b),
                MessageContentBlock::Text(c),
            ) => {
                assert_eq!(a.thinking, "prior");
                assert_eq!(
                    a.signature, "",
                    "prior block must stay unsigned and unmerged"
                );
                assert_eq!(b.thinking, "next");
                assert_eq!(b.signature, "sig");
                assert_eq!(c.text, "after");
            }
            other => panic!("expected Thinking, Thinking, Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn recommended_models_preserve_unknown_future_models() {
        let provider = ModelInventoryProvider {
            models: vec![
                "grok-4.5".to_string(),
                "grok-future-unlisted".to_string(),
                "grok-4.20-multi-agent".to_string(),
            ],
        };

        let models = provider.fetch_recommended_models(false).await.unwrap();

        assert!(models.contains(&"grok-4.5".to_string()));
        assert!(models.contains(&"grok-future-unlisted".to_string()));
        assert!(!models.contains(&"grok-4.20-multi-agent".to_string()));
    }

    #[test]
    fn test_model_info_creation() {
        let info = ModelInfo {
            name: "test-model".to_string(),
            resolved_model: None,
            context_limit: Some(1000),
            input_token_cost: None,
            output_token_cost: None,
            cache_read_token_cost: None,
            cache_write_token_cost: None,
            currency: None,
            supports_cache_control: None,
            reasoning: false,
            supports_vision: None,
            thinking_preservation_format: None,
            request_params: None,
        };
        assert_eq!(info.context_limit, Some(1000));

        let info2 = ModelInfo {
            name: "test-model".to_string(),
            resolved_model: None,
            context_limit: Some(1000),
            input_token_cost: None,
            output_token_cost: None,
            cache_read_token_cost: None,
            cache_write_token_cost: None,
            currency: None,
            supports_cache_control: None,
            reasoning: false,
            supports_vision: None,
            thinking_preservation_format: None,
            request_params: None,
        };
        assert_eq!(info, info2);

        let info3 = ModelInfo {
            name: "test-model".to_string(),
            resolved_model: None,
            context_limit: Some(2000),
            input_token_cost: None,
            output_token_cost: None,
            cache_read_token_cost: None,
            cache_write_token_cost: None,
            currency: None,
            supports_cache_control: None,
            reasoning: false,
            supports_vision: None,
            thinking_preservation_format: None,
            request_params: None,
        };
        assert_ne!(info, info3);
    }

    #[test]
    fn test_model_info_deserializes_thinking_preservation_and_request_params() {
        let info: ModelInfo = serde_json::from_str(
            r#"{
                "name": "zai-glm-4.7",
                "context_limit": 131072,
                "thinking_preservation_format": "content_xml",
                "request_params": {"reasoning_format": "parsed"}
            }"#,
        )
        .unwrap();

        assert_eq!(
            info.thinking_preservation_format,
            Some(ThinkingPreservationFormat::ContentXml)
        );
        assert_eq!(
            info.request_params.unwrap().get("reasoning_format"),
            Some(&serde_json::json!("parsed"))
        );

        let bare: ModelInfo =
            serde_json::from_str(r#"{"name": "gpt-4o", "context_limit": 128000}"#).unwrap();
        assert_eq!(bare.thinking_preservation_format, None);
        assert_eq!(bare.request_params, None);
    }

    #[test]
    fn test_model_info_with_cost() {
        let info = ModelInfo::with_cost("gpt-4o", 128_000, 0.000_002_5, 0.00001);
        assert_eq!(info.name, "gpt-4o");
        assert_eq!(info.context_limit, Some(128_000));
        assert_eq!(info.input_token_cost, Some(0.000_002_5));
        assert_eq!(info.output_token_cost, Some(0.00001));
        assert_eq!(info.currency, Some("$".to_string()));
    }
}

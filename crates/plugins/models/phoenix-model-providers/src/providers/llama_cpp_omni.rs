use super::api_client::{ApiClient, AuthMethod, TlsConfig};
use super::base::{MessageStream, Provider};
use super::errors::ProviderError;
use super::formats::openai::{get_cost, get_usage, record_response_metadata, response_to_message};
use super::model::ModelConfig;
use super::openai_compatible::OpenAiCompatibleProvider;
use anyhow::Result;
use async_trait::async_trait;
use base64::Engine;
use reqwest::Client;
use rmcp::model::Tool;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::providers::conversation::message::Message;
use crate::providers::conversation::token_usage::{CostSource, ProviderUsage};
use crate::providers::declarative::{DeclarativeProviderConfig, KeyResolver};
use crate::providers::http_status::read_json_response;
use crate::providers::request_log::{start_log, LoggerHandleExt};

pub const LLAMA_CPP_OMNI_DEFAULT_BASE_URL: &str = "http://127.0.0.1:9931/v1";
pub const LLAMA_CPP_OMNI_DEFAULT_MODEL: &str = "LFM3-Omni-2B-GGUF";
pub const LLAMA_CPP_OMNI_DOC_URL: &str = "https://docs.liquid.ai/lfm/models/lfm3-omni-2b";
const DEFAULT_TIMEOUT_SECONDS: u64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LlamaCppOmniOutputMode {
    #[default]
    Text,
    Audio,
    Interleaved,
}

#[derive(Debug, Clone)]
pub struct LlamaCppOmniConfig {
    pub name: String,
    pub host: String,
    pub api_key: String,
    pub timeout_seconds: u64,
    pub supports_streaming: bool,
    pub model_names: Vec<String>,
    pub default_voice: String,
    pub default_language: String,
}

impl Default for LlamaCppOmniConfig {
    fn default() -> Self {
        Self {
            name: "llama_cpp_omni".to_string(),
            host: LLAMA_CPP_OMNI_DEFAULT_BASE_URL.to_string(),
            api_key: String::new(),
            timeout_seconds: DEFAULT_TIMEOUT_SECONDS,
            supports_streaming: true,
            model_names: vec![LLAMA_CPP_OMNI_DEFAULT_MODEL.to_string()],
            default_voice: "female".to_string(),
            default_language: "en".to_string(),
        }
    }
}

pub struct LlamaCppOmniProvider {
    name: String,
    chat: OpenAiCompatibleProvider,
    api_client: ApiClient,
    host: String,
    default_voice: String,
    default_language: String,
    model_names: Vec<String>,
}

fn auth_method(api_key: String) -> AuthMethod {
    if api_key.trim().is_empty() {
        AuthMethod::NoAuth
    } else {
        AuthMethod::BearerToken(api_key)
    }
}

impl LlamaCppOmniProvider {
    pub fn new(config: LlamaCppOmniConfig, tls_config: Option<TlsConfig>) -> Result<Self> {
        let timeout = std::time::Duration::from_secs(config.timeout_seconds.max(1));
        let host = config.host.trim_end_matches('/').to_string();
        let api_client = ApiClient::with_timeout_and_tls(
            host.clone(),
            auth_method(config.api_key.clone()),
            timeout,
            tls_config.clone(),
        )?;
        let chat = OpenAiCompatibleProvider::new(
            config.name.clone(),
            ApiClient::with_timeout_and_tls(
                host.clone(),
                auth_method(config.api_key),
                timeout,
                tls_config,
            )?,
            String::new(),
        )
        .with_supports_streaming(config.supports_streaming);
        Ok(Self {
            name: config.name,
            chat,
            api_client,
            host,
            default_voice: config.default_voice,
            default_language: config.default_language,
            model_names: config.model_names,
        })
    }

    fn tts_url(&self) -> String {
        let root = self.host.trim_end_matches("/v1").trim_end_matches('/');
        format!("{root}/tts")
    }

    pub fn realtime_url(&self) -> String {
        let root = self.host.trim_end_matches("/v1").trim_end_matches('/');
        let ws_root = root
            .replacen("https://", "wss://", 1)
            .replacen("http://", "ws://", 1);
        format!("{ws_root}/v1/realtime")
    }

    pub async fn synthesize_speech(
        &self,
        text: &str,
        voice: Option<&str>,
        language: Option<&str>,
    ) -> Result<Vec<u8>, ProviderError> {
        let voice = voice.unwrap_or(&self.default_voice);
        let language = language.unwrap_or(&self.default_language);
        let payload = json!({ "prompt": text, "voice": voice, "language": language });
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| ProviderError::ExecutionError(e.to_string()))?;
        let resp = client
            .post(self.tts_url())
            .json(&payload)
            .send()
            .await
            .map_err(|e| {
                ProviderError::RequestFailed(format!("LFM3-Omni TTS request failed: {e}"))
            })?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(ProviderError::RequestFailed(format!(
                "LFM3-Omni TTS failed ({status}): {body}"
            )));
        }
        let bytes = resp.bytes().await.map_err(|e| {
            ProviderError::RequestFailed(format!("LFM3-Omni TTS body read failed: {e}"))
        })?;
        Ok(bytes.to_vec())
    }

    pub async fn transcribe_audio(
        &self,
        model_config: &ModelConfig,
        audio_bytes: &[u8],
        format: &str,
        language: &str,
    ) -> Result<String, ProviderError> {
        let b64 = base64::engine::general_purpose::STANDARD.encode(audio_bytes);
        let payload = json!({
            "model": model_config.model_name,
            "messages": [
                {"role":"system","content": format!("Perform ASR in {language}.")},
                {"role":"user","content":[{"type":"input_audio","input_audio":{"data": b64, "format": format}}]}
            ],
            "temperature": 0
        });
        let mut log = start_log(model_config, &payload)?;
        let response = self
            .api_client
            .request("chat/completions")
            .model_headers(model_config)?
            .response_post(&payload)
            .await
            .map_err(|e| ProviderError::RequestFailed(e.to_string()))?;
        let json = read_json_response(response).await?;
        let message = response_to_message(&json).map_err(|e| {
            ProviderError::RequestFailed(format!("Failed to parse ASR response: {e}"))
        })?;
        let usage_json = json.get("usage").unwrap_or(&Value::Null);
        let usage_data = get_usage(usage_json);
        let mut usage = ProviderUsage::new(model_config.model_name.clone(), usage_data);
        record_response_metadata(&mut usage, &json);
        if let Some(cost) = get_cost(usage_json) {
            usage = usage.with_cost(cost, CostSource::ProviderReported);
        }
        let logged_message = serde_json::to_value(&message).map_err(|e| {
            ProviderError::ExecutionError(format!("Failed to serialize ASR response for log: {e}"))
        })?;
        log.write(&logged_message, Some(&usage.usage))?;

        Ok(message.as_concat_text())
    }
}

#[async_trait]
impl Provider for LlamaCppOmniProvider {
    fn get_name(&self) -> &str {
        &self.name
    }

    async fn stream(
        &self,
        model_config: &ModelConfig,
        system: &str,
        messages: &[Message],
        tools: &[Tool],
    ) -> Result<MessageStream, ProviderError> {
        self.chat
            .stream(model_config, system, messages, tools)
            .await
    }

    async fn fetch_supported_models(&self) -> Result<Vec<String>, ProviderError> {
        match self.chat.fetch_supported_models().await {
            Ok(models) if !models.is_empty() => Ok(models),
            _ => Ok(self.model_names.clone()),
        }
    }
}

pub fn from_declarative_config(
    config: DeclarativeProviderConfig,
    tls_config: Option<TlsConfig>,
    key_resolver: impl KeyResolver,
) -> Result<LlamaCppOmniProvider> {
    let api_key = if config.api_key_env.trim().is_empty() {
        String::new()
    } else {
        key_resolver
            .resolve_key(config.api_key_env.as_str())
            .ok()
            .or_else(|| std::env::var(&config.api_key_env).ok())
            .unwrap_or_default()
    };

    let model_names = if config.models.is_empty() {
        vec![LLAMA_CPP_OMNI_DEFAULT_MODEL.to_string()]
    } else {
        config.models.iter().map(|m| m.name.clone()).collect()
    };

    LlamaCppOmniProvider::new(
        LlamaCppOmniConfig {
            name: config.name,
            host: config.base_url,
            api_key,
            timeout_seconds: config.timeout_seconds.unwrap_or(DEFAULT_TIMEOUT_SECONDS),
            supports_streaming: config.supports_streaming.unwrap_or(true),
            model_names,
            default_voice: "female".to_string(),
            default_language: "en".to_string(),
        },
        tls_config,
    )
}

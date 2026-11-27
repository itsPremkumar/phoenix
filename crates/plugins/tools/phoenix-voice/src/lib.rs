use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// Engine model/voice defaults live in the catalog next to the model catalog.
#[derive(Debug, Deserialize)]
struct VoiceCatalog {
    stt_models: BTreeMap<String, String>,
    tts_models: BTreeMap<String, String>,
    tts_voices: BTreeMap<String, String>,
}

fn voice_catalog() -> &'static VoiceCatalog {
    static CATALOG: OnceLock<VoiceCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../../config/catalogs/voice_models.json"))
            .expect("the checked-in voice catalog must be valid")
    })
}

fn catalog_default<'a>(table: &'a BTreeMap<String, String>, engine: &str) -> &'a str {
    table.get(engine).map(String::as_str).unwrap_or_default()
}

// Voicebox (STT/TTS) address resolution. `config/endpoints.json` is the source
// of truth: Voicebox shares the SurrealDB port there. PHOENIX_VOICEBOX_URL is
// an explicit full-URL override. There is no guessed host/port: an unconfigured
// Voicebox yields an empty base URL and its engine fails closed.
static VOICEBOX_BASE_URL: OnceLock<String> = OnceLock::new();

fn voicebox_base_url() -> &'static str {
    VOICEBOX_BASE_URL.get_or_init(|| {
        // 1. Explicit full-URL override.
        if let Ok(raw) = std::env::var("PHOENIX_VOICEBOX_URL") {
            let raw = raw.trim();
            if !raw.is_empty() {
                return raw.trim_end_matches('/').to_string();
            }
        }

        // 2. Shared endpoint config: `host` + `surreal` port (Voicebox uses the
        //    same port as SurrealDB), preserving the `http://host:8000` shape.
        let mut paths = Vec::new();
        if let Ok(file) = std::env::var("PHOENIX_ENDPOINTS_FILE") {
            if !file.trim().is_empty() {
                paths.push(PathBuf::from(file));
            }
        }
        paths.push(PathBuf::from("config/endpoints.json"));
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                paths.push(dir.join("config/endpoints.json"));
            }
        }
        for path in paths {
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
                continue;
            };
            let Some(host) = value
                .get("host")
                .and_then(|entry| entry.as_str())
                .filter(|host| !host.trim().is_empty())
            else {
                continue;
            };
            let Some(port) = value.get("surreal").and_then(|entry| entry.as_u64()) else {
                continue;
            };
            if !(1..=65535).contains(&port) {
                continue;
            }
            return format!("http://{}:{}", host, port);
        }

        // 3. No configuration: report "not configured" rather than guessing.
        String::new()
    })
}

pub mod plugin;
pub mod router;
pub mod routes;
pub use plugin::VoicePlugin;
pub use routes::{VoiceRouteState, VoiceTickets};

pub const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;

pub const MAX_SPEECH_CHARS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SttEngine {
    OpenAiCompatible,
    Groq,
    Voicebox,
    LocalWhisper,
}

impl Default for SttEngine {
    fn default() -> Self {
        SttEngine::OpenAiCompatible
    }
}

impl SttEngine {
    pub fn as_str(&self) -> &'static str {
        match self {
            SttEngine::OpenAiCompatible => "openai_compatible",
            SttEngine::Groq => "groq",
            SttEngine::Voicebox => "voicebox",
            SttEngine::LocalWhisper => "local_whisper",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "openai_compatible" | "openai" => SttEngine::OpenAiCompatible,
            "groq" => SttEngine::Groq,
            "voicebox" => SttEngine::Voicebox,
            "local_whisper" | "whisper" => SttEngine::LocalWhisper,
            _ => return None,
        })
    }

    pub fn default_base_url(&self) -> &'static str {
        match self {
            SttEngine::OpenAiCompatible => "https://api.openai.com/v1",
            SttEngine::Groq => "https://api.groq.com/openai/v1",
            SttEngine::Voicebox => voicebox_base_url(),
            SttEngine::LocalWhisper => "",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsEngine {
    OpenAiCompatible,
    Voicebox,
    LocalPiper,
}

impl Default for TtsEngine {
    fn default() -> Self {
        TtsEngine::OpenAiCompatible
    }
}

impl TtsEngine {
    pub fn as_str(&self) -> &'static str {
        match self {
            TtsEngine::OpenAiCompatible => "openai_compatible",
            TtsEngine::Voicebox => "voicebox",
            TtsEngine::LocalPiper => "local_piper",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "openai_compatible" | "openai" => TtsEngine::OpenAiCompatible,
            "voicebox" => TtsEngine::Voicebox,
            "local_piper" | "piper" => TtsEngine::LocalPiper,
            _ => return None,
        })
    }

    pub fn default_base_url(&self) -> &'static str {
        match self {
            TtsEngine::OpenAiCompatible => "https://api.openai.com/v1",
            TtsEngine::Voicebox => voicebox_base_url(),
            TtsEngine::LocalPiper => "",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("no voice engine is configured")]
    NotConfigured,
    #[error("the audio file is larger than the {MAX_AUDIO_BYTES}-byte limit")]
    TooLarge,
    #[error("the audio file cannot be read: {0}")]
    Io(String),
    #[error("the engine {engine:?} failed: {reason}")]
    Engine { engine: String, reason: String },
    #[error("every engine in the chain failed: {0}")]
    ChainFailed(String),
    #[error("the text is longer than the {MAX_SPEECH_CHARS}-character limit")]
    TextTooLong,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SttConfig {
    pub engine: SttEngine,
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub language: Option<String>,
}

impl SttConfig {
    pub fn new(engine: SttEngine) -> Self {
        let catalog = voice_catalog();
        Self {
            base_url: engine.default_base_url().to_string(),
            engine,
            model: catalog_default(&catalog.stt_models, engine.as_str()).to_string(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TtsConfig {
    pub engine: TtsEngine,
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub voice: String,
}

impl TtsConfig {
    pub fn new(engine: TtsEngine) -> Self {
        let catalog = voice_catalog();
        Self {
            base_url: engine.default_base_url().to_string(),
            api_key: None,
            engine,
            model: catalog_default(&catalog.tts_models, engine.as_str()).to_string(),
            voice: catalog_default(&catalog.tts_voices, engine.as_str()).to_string(),
        }
    }
}

#[async_trait]
pub trait Transcriber: Send + Sync {
    fn name(&self) -> &'static str;
    async fn transcribe(&self, audio: &PathBuf, config: &SttConfig) -> Result<String, VoiceError>;
}

#[async_trait]
pub trait Synthesizer: Send + Sync {
    fn name(&self) -> &'static str;
    async fn synthesize(
        &self,
        text: &str,
        output: &PathBuf,
        config: &TtsConfig,
    ) -> Result<(), VoiceError>;
}

pub struct OpenAiTranscriber {
    client: reqwest::Client,
}

impl OpenAiTranscriber {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::new(),
        }
    }
}

#[async_trait]
impl Transcriber for OpenAiTranscriber {
    fn name(&self) -> &'static str {
        "openai_compatible"
    }

    async fn transcribe(&self, audio: &PathBuf, config: &SttConfig) -> Result<String, VoiceError> {
        let metadata =
            std::fs::metadata(audio).map_err(|error| VoiceError::Io(error.to_string()))?;
        if metadata.len() as usize > MAX_AUDIO_BYTES {
            return Err(VoiceError::TooLarge);
        }
        let bytes = std::fs::read(audio).map_err(|error| VoiceError::Io(error.to_string()))?;
        let file_name = audio
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("audio")
            .to_string();

        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(file_name)
            .mime_str("application/octet-stream")
            .map_err(|error| VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: error.to_string(),
            })?;
        let mut form = reqwest::multipart::Form::new().part("file", part);
        if !config.model.is_empty() {
            form = form.text("model", config.model.clone());
        }
        if let Some(language) = &config.language {
            form = form.text("language", language.clone());
        }

        let mut request = self
            .client
            .post(format!(
                "{}/audio/transcriptions",
                config.base_url.trim_end_matches('/')
            ))
            .multipart(form);
        if let Some(key) = &config.api_key {
            if !key.is_empty() {
                request = request.bearer_auth(key);
            }
        }
        let response = request.send().await.map_err(|error| VoiceError::Engine {
            engine: config.engine.as_str().into(),
            reason: error.to_string(),
        })?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: format!("{status}: {body}"),
            });
        }
        let payload: serde_json::Value =
            response.json().await.map_err(|error| VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: error.to_string(),
            })?;
        payload
            .get("text")
            .and_then(serde_json::Value::as_str)
            .map(|value| value.to_string())
            .ok_or_else(|| VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: "the response carries no `text`".into(),
            })
    }
}

pub struct VoiceboxTranscriber {
    client: reqwest::Client,
}

impl VoiceboxTranscriber {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::new(),
        }
    }
}

#[async_trait]
impl Transcriber for VoiceboxTranscriber {
    fn name(&self) -> &'static str {
        "voicebox"
    }

    async fn transcribe(&self, audio: &PathBuf, config: &SttConfig) -> Result<String, VoiceError> {
        let base = config.base_url.trim_end_matches('/');
        if base.is_empty() {
            return Err(VoiceError::NotConfigured);
        }
        let bytes = std::fs::read(audio).map_err(|error| VoiceError::Io(error.to_string()))?;
        let response = self
            .client
            .post(format!("{base}/generate"))
            .header("content-type", "application/octet-stream")
            .body(bytes)
            .send()
            .await
            .map_err(|error| VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: error.to_string(),
            })?;
        if !response.status().is_success() {
            return Err(VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: format!("the service answered {}", response.status()),
            });
        }
        let payload: serde_json::Value =
            response.json().await.map_err(|error| VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: error.to_string(),
            })?;
        let id = payload
            .get("id")
            .or_else(|| payload.get("job_id"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: "the service returned no job id".into(),
            })?
            .to_string();

        for _ in 0..60 {
            let status = self
                .client
                .get(format!("{base}/generate/{id}/status"))
                .timeout(std::time::Duration::from_secs(2))
                .send()
                .await
                .map_err(|error| VoiceError::Engine {
                    engine: config.engine.as_str().into(),
                    reason: error.to_string(),
                })?;
            if !status.status().is_success() {
                return Err(VoiceError::Engine {
                    engine: config.engine.as_str().into(),
                    reason: format!("the status probe answered {}", status.status()),
                });
            }
            let payload: serde_json::Value =
                status.json().await.map_err(|error| VoiceError::Engine {
                    engine: config.engine.as_str().into(),
                    reason: error.to_string(),
                })?;
            let state = payload
                .get("status")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("pending");
            if state == "done" || state == "completed" {
                return payload
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .map(|value| value.to_string())
                    .ok_or_else(|| VoiceError::Engine {
                        engine: config.engine.as_str().into(),
                        reason: "the completed job carries no `text`".into(),
                    });
            }
            if state == "failed" || state == "error" {
                return Err(VoiceError::Engine {
                    engine: config.engine.as_str().into(),
                    reason: payload
                        .get("error")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("the job failed")
                        .to_string(),
                });
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        Err(VoiceError::Engine {
            engine: config.engine.as_str().into(),
            reason: "the job did not finish in time".into(),
        })
    }
}

pub struct OpenAiSynthesizer {
    client: reqwest::Client,
}

impl OpenAiSynthesizer {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::new(),
        }
    }
}

#[async_trait]
impl Synthesizer for OpenAiSynthesizer {
    fn name(&self) -> &'static str {
        "openai_compatible"
    }

    async fn synthesize(
        &self,
        text: &str,
        output: &PathBuf,
        config: &TtsConfig,
    ) -> Result<(), VoiceError> {
        if text.chars().count() > MAX_SPEECH_CHARS {
            return Err(VoiceError::TextTooLong);
        }
        let mut body = serde_json::json!({
            "model": config.model,
            "input": text,
            "voice": config.voice,
        });
        if let Some(response_format) = output.extension().and_then(|value| value.to_str()) {
            body["response_format"] = serde_json::Value::String(response_format.to_string());
        }
        let mut request = self
            .client
            .post(format!(
                "{}/audio/speech",
                config.base_url.trim_end_matches('/')
            ))
            .json(&body);
        if let Some(key) = &config.api_key {
            if !key.is_empty() {
                request = request.bearer_auth(key);
            }
        }
        let response = request.send().await.map_err(|error| VoiceError::Engine {
            engine: config.engine.as_str().into(),
            reason: error.to_string(),
        })?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: format!("{status}: {body}"),
            });
        }
        let bytes = response.bytes().await.map_err(|error| VoiceError::Engine {
            engine: config.engine.as_str().into(),
            reason: error.to_string(),
        })?;
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent).map_err(|error| VoiceError::Io(error.to_string()))?;
        }
        std::fs::write(output, &bytes).map_err(|error| VoiceError::Io(error.to_string()))?;
        Ok(())
    }
}

pub struct LocalWhisperTranscriber {
    program: String,
}

impl LocalWhisperTranscriber {
    pub fn new() -> Self {
        Self {
            program: "whisper".to_string(),
        }
    }
}

#[async_trait]
impl Transcriber for LocalWhisperTranscriber {
    fn name(&self) -> &'static str {
        "local_whisper"
    }

    async fn transcribe(&self, audio: &PathBuf, config: &SttConfig) -> Result<String, VoiceError> {
        let mut command = tokio::process::Command::new(&self.program);
        command.arg(audio);
        if !config.model.is_empty() {
            command.arg("-m").arg(&config.model);
        }
        if let Some(language) = &config.language {
            command.arg("-l").arg(language);
        }
        command.arg("--output_format").arg("txt");
        command.arg("--output_dir").arg(".");
        let output = command.output().await.map_err(|error| VoiceError::Engine {
            engine: config.engine.as_str().into(),
            reason: error.to_string(),
        })?;
        if !output.status.success() {
            return Err(VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: String::from_utf8_lossy(&output.stderr).to_string(),
            });
        }
        let transcript = audio.with_extension("txt");
        std::fs::read_to_string(&transcript)
            .map(|text| text.trim().to_string())
            .map_err(|error| VoiceError::Io(error.to_string()))
    }
}

#[derive(Default)]
pub struct SttChain {
    engines: Vec<(Box<dyn Transcriber>, SttConfig)>,
}

impl SttChain {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, transcriber: Box<dyn Transcriber>, config: SttConfig) {
        self.engines.push((transcriber, config));
    }

    pub fn len(&self) -> usize {
        self.engines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.engines.is_empty()
    }

    pub async fn transcribe(&self, audio: &PathBuf) -> Result<String, VoiceError> {
        if self.engines.is_empty() {
            return Err(VoiceError::NotConfigured);
        }
        let mut failures = Vec::new();
        for (transcriber, config) in &self.engines {
            match transcriber.transcribe(audio, config).await {
                Ok(text) => {
                    tracing::info!(engine = transcriber.name(), "transcribed the audio");
                    return Ok(text);
                }
                Err(error) => {
                    tracing::warn!(engine = transcriber.name(), error = %error, "the engine failed; trying the next");
                    failures.push(format!("{}: {error}", transcriber.name()));
                }
            }
        }
        Err(VoiceError::ChainFailed(failures.join("; ")))
    }
}

#[derive(Default)]
pub struct TtsChain {
    engines: Vec<(Box<dyn Synthesizer>, TtsConfig)>,
}

impl TtsChain {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, synthesizer: Box<dyn Synthesizer>, config: TtsConfig) {
        self.engines.push((synthesizer, config));
    }

    pub fn len(&self) -> usize {
        self.engines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.engines.is_empty()
    }

    pub async fn synthesize(&self, text: &str, output: &PathBuf) -> Result<(), VoiceError> {
        if self.engines.is_empty() {
            return Err(VoiceError::NotConfigured);
        }
        let mut failures = Vec::new();
        for (synthesizer, config) in &self.engines {
            match synthesizer.synthesize(text, output, config).await {
                Ok(()) => {
                    tracing::info!(engine = synthesizer.name(), "synthesised the speech");
                    return Ok(());
                }
                Err(error) => {
                    tracing::warn!(engine = synthesizer.name(), error = %error, "the engine failed; trying the next");
                    failures.push(format!("{}: {error}", synthesizer.name()));
                }
            }
        }
        Err(VoiceError::ChainFailed(failures.join("; ")))
    }
}

pub fn encode_file(path: &PathBuf) -> Result<String, VoiceError> {
    use base64::Engine;
    let bytes = std::fs::read(path).map_err(|error| VoiceError::Io(error.to_string()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_parse_from_their_names() {
        assert_eq!(SttEngine::parse("groq"), Some(SttEngine::Groq));
        assert_eq!(
            SttEngine::parse("local_whisper"),
            Some(SttEngine::LocalWhisper)
        );
        assert_eq!(SttEngine::parse("nonsense"), None);
        assert_eq!(
            TtsEngine::parse("openai"),
            Some(TtsEngine::OpenAiCompatible)
        );
    }

    #[test]
    fn an_engine_has_a_default_base_url_and_model() {
        let config = SttConfig::new(SttEngine::Groq);
        assert_eq!(config.base_url, "https://api.groq.com/openai/v1");
        assert_eq!(config.model, "whisper-large-v3-turbo");
        let synthesis = TtsConfig::new(TtsEngine::OpenAiCompatible);
        assert_eq!(synthesis.voice, "alloy");
    }

    #[test]
    fn engine_model_defaults_come_from_the_catalog() {
        let catalog = voice_catalog();
        assert_eq!(
            catalog_default(&catalog.stt_models, SttEngine::Groq.as_str()),
            "whisper-large-v3-turbo"
        );
        assert_eq!(
            catalog_default(&catalog.tts_voices, TtsEngine::LocalPiper.as_str()),
            "ryan"
        );
        assert_eq!(catalog_default(&catalog.stt_models, "unknown"), "");
    }

    #[tokio::test]
    async fn voicebox_without_a_configured_url_fails_closed() {
        let transcriber = VoiceboxTranscriber::new();
        let config = SttConfig {
            engine: SttEngine::Voicebox,
            base_url: String::new(),
            ..SttConfig::default()
        };
        let error = transcriber
            .transcribe(&PathBuf::from("audio.wav"), &config)
            .await
            .expect_err("an unconfigured voicebox must not guess a host");
        assert!(matches!(error, VoiceError::NotConfigured));
    }

    #[tokio::test]
    async fn an_empty_chain_refuses_rather_than_silently_doing_nothing() {
        let chain = SttChain::new();
        assert!(chain.is_empty());
        let error = chain
            .transcribe(&PathBuf::from("audio.wav"))
            .await
            .expect_err("must fail");
        assert!(matches!(error, VoiceError::NotConfigured));
    }

    #[tokio::test]
    async fn a_chain_that_falls_through_reports_every_failure() {
        struct Failing;
        #[async_trait]
        impl Transcriber for Failing {
            fn name(&self) -> &'static str {
                "failing"
            }
            async fn transcribe(
                &self,
                _audio: &PathBuf,
                _config: &SttConfig,
            ) -> Result<String, VoiceError> {
                Err(VoiceError::Engine {
                    engine: "failing".into(),
                    reason: "down".into(),
                })
            }
        }
        let mut chain = SttChain::new();
        chain.push(Box::new(Failing), SttConfig::new(SttEngine::Groq));
        let error = chain
            .transcribe(&PathBuf::from("audio.wav"))
            .await
            .expect_err("must fail");
        match error {
            VoiceError::ChainFailed(reason) => assert!(reason.contains("down")),
            other => panic!("expected a chain failure, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_chain_serves_the_first_engine_that_answers() {
        struct Failing;
        #[async_trait]
        impl Transcriber for Failing {
            fn name(&self) -> &'static str {
                "failing"
            }
            async fn transcribe(
                &self,
                _audio: &PathBuf,
                _config: &SttConfig,
            ) -> Result<String, VoiceError> {
                Err(VoiceError::Engine {
                    engine: "failing".into(),
                    reason: "down".into(),
                })
            }
        }
        struct Working;
        #[async_trait]
        impl Transcriber for Working {
            fn name(&self) -> &'static str {
                "working"
            }
            async fn transcribe(
                &self,
                _audio: &PathBuf,
                _config: &SttConfig,
            ) -> Result<String, VoiceError> {
                Ok("the transcript".into())
            }
        }
        let mut chain = SttChain::new();
        chain.push(Box::new(Failing), SttConfig::new(SttEngine::Groq));
        chain.push(
            Box::new(Working),
            SttConfig::new(SttEngine::OpenAiCompatible),
        );
        let text = chain
            .transcribe(&PathBuf::from("audio.wav"))
            .await
            .expect("transcribed");
        assert_eq!(text, "the transcript");
    }
}

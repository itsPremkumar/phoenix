//! Speech to text and text to speech.
//!
//! A voice note is a message like any other, and the point of this crate is that the
//! agent does not have to care where it was transcribed.
//!
//! # The engines
//!
//! | Engine | Kind | Notes |
//! |--------|------|-------|
//! | `openai_compatible` | HTTP | any endpoint that speaks `POST /v1/audio/transcriptions` |
//! | `groq` | HTTP | the same contract, at Groq's base URL |
//! | `voicebox` | HTTP | a self-hosted stack: `POST /generate`, then poll `/generate/{id}/status` |
//! | `local_whisper` | local | on-device, via a `whisper` binary on the `PATH` |
//!
//! # The fallback chain
//!
//! An engine can be down. A local voice stack on a laptop that is asleep, a hosted
//! endpoint that is rate-limiting, a self-hosted service that is restarting: these are
//! ordinary events, not exceptions. The chain encodes the operator's order of preference
//! and walks it, so a transient outage routes to the next engine instead of failing the
//! turn.
//!
//! The chain is **fail-fast on the first success**: the first engine that answers wins,
//! and the rest are not tried. A chain is not a vote.
//!
//! # The output format
//!
//! Every synthesis is normalised to **OGG/Opus**, so a channel receives one format
//! whatever produced it. A voice note that arrives as a WAV and leaves as an Opus file
//! is one voice note; a format that varies per engine is a support question waiting to
//! happen.

use std::path::PathBuf;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub mod plugin;
pub mod router;
pub mod routes;
pub use plugin::VoicePlugin;
pub use routes::{VoiceRouteState, VoiceTickets};

/// The largest an audio file may be, in bytes.
pub const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;

/// The longest a synthesis may be, in characters.
pub const MAX_SPEECH_CHARS: usize = 4096;

/// The engines that transcribe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SttEngine {
    /// Any OpenAI-compatible `/v1/audio/transcriptions` endpoint.
    OpenAiCompatible,
    /// Groq's hosted endpoint.
    Groq,
    /// A self-hosted Voicebox stack.
    Voicebox,
    /// A local `whisper` binary.
    LocalWhisper,
}

impl Default for SttEngine {
    fn default() -> Self {
        SttEngine::OpenAiCompatible
    }
}

impl SttEngine {
    /// The engine's name.
    pub fn as_str(&self) -> &'static str {
        match self {
            SttEngine::OpenAiCompatible => "openai_compatible",
            SttEngine::Groq => "groq",
            SttEngine::Voicebox => "voicebox",
            SttEngine::LocalWhisper => "local_whisper",
        }
    }

    /// The engine, from its name.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "openai_compatible" | "openai" => SttEngine::OpenAiCompatible,
            "groq" => SttEngine::Groq,
            "voicebox" => SttEngine::Voicebox,
            "local_whisper" | "whisper" => SttEngine::LocalWhisper,
            _ => return None,
        })
    }

    /// The default base URL of the engine.
    pub fn default_base_url(&self) -> &'static str {
        match self {
            SttEngine::OpenAiCompatible => "https://api.openai.com/v1",
            SttEngine::Groq => "https://api.groq.com/openai/v1",
            SttEngine::Voicebox => "http://127.0.0.1:8000",
            SttEngine::LocalWhisper => "",
        }
    }
}

/// The engines that synthesise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsEngine {
    /// Any OpenAI-compatible `/v1/audio/speech` endpoint.
    OpenAiCompatible,
    /// A self-hosted Voicebox stack.
    Voicebox,
    /// A local `piper` binary.
    LocalPiper,
}

impl Default for TtsEngine {
    fn default() -> Self {
        TtsEngine::OpenAiCompatible
    }
}

impl TtsEngine {
    /// The engine's name.
    pub fn as_str(&self) -> &'static str {
        match self {
            TtsEngine::OpenAiCompatible => "openai_compatible",
            TtsEngine::Voicebox => "voicebox",
            TtsEngine::LocalPiper => "local_piper",
        }
    }

    /// The engine, from its name.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "openai_compatible" | "openai" => TtsEngine::OpenAiCompatible,
            "voicebox" => TtsEngine::Voicebox,
            "local_piper" | "piper" => TtsEngine::LocalPiper,
            _ => return None,
        })
    }

    /// The default base URL of the engine.
    pub fn default_base_url(&self) -> &'static str {
        match self {
            TtsEngine::OpenAiCompatible => "https://api.openai.com/v1",
            TtsEngine::Voicebox => "http://127.0.0.1:8000",
            TtsEngine::LocalPiper => "",
        }
    }
}

/// Why a voice operation failed.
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

/// The configuration of one transcribing engine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SttConfig {
    pub engine: SttEngine,
    /// The base URL of the endpoint.
    pub base_url: String,
    /// The API key, when the engine needs one.
    pub api_key: Option<String>,
    /// The model to use.
    pub model: String,
    /// An optional language hint.
    pub language: Option<String>,
}

impl SttConfig {
    /// The configuration of an engine, with its default base URL.
    pub fn new(engine: SttEngine) -> Self {
        Self {
            base_url: engine.default_base_url().to_string(),
            engine,
            model: match engine {
                SttEngine::Groq => "whisper-large-v3-turbo".to_string(),
                SttEngine::LocalWhisper => "base".to_string(),
                _ => "whisper-1".to_string(),
            },
            ..Self::default()
        }
    }
}

/// The configuration of one synthesising engine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TtsConfig {
    pub engine: TtsEngine,
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    /// The voice the engine speaks with.
    pub voice: String,
}

impl TtsConfig {
    /// The configuration of an engine, with its default base URL.
    pub fn new(engine: TtsEngine) -> Self {
        Self {
            base_url: engine.default_base_url().to_string(),
            api_key: None,
            engine,
            model: match engine {
                TtsEngine::LocalPiper => "en_US-ryan-medium".to_string(),
                _ => "gpt-4o-mini-tts".to_string(),
            },
            voice: match engine {
                TtsEngine::LocalPiper => "ryan".to_string(),
                _ => "alloy".to_string(),
            },
        }
    }
}

/// A transcribing engine.
#[async_trait]
pub trait Transcriber: Send + Sync {
    /// The engine's name.
    fn name(&self) -> &'static str;
    /// Transcribe an audio file.
    async fn transcribe(&self, audio: &PathBuf, config: &SttConfig) -> Result<String, VoiceError>;
}

/// A synthesising engine.
#[async_trait]
pub trait Synthesizer: Send + Sync {
    /// The engine's name.
    fn name(&self) -> &'static str;
    /// Synthesise the text into an audio file, and return the path.
    async fn synthesize(
        &self,
        text: &str,
        output: &PathBuf,
        config: &TtsConfig,
    ) -> Result<(), VoiceError>;
}

/// The OpenAI-compatible transcribing engine.
///
/// The contract is `POST {base_url}/audio/transcriptions` with a multipart body. The
/// response is `{"text": "..."}`.
pub struct OpenAiTranscriber {
    client: reqwest::Client,
}

impl OpenAiTranscriber {
    /// A transcriber with a default client.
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

/// The Voicebox transcribing engine.
///
/// Voicebox is a self-hosted stack: the audio is posted to `/generate`, a job id comes
/// back, and the job is polled at `/generate/{id}/status` until it is done.
pub struct VoiceboxTranscriber {
    client: reqwest::Client,
}

impl VoiceboxTranscriber {
    /// A transcriber with a default client.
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
        let bytes = std::fs::read(audio).map_err(|error| VoiceError::Io(error.to_string()))?;
        let base = config.base_url.trim_end_matches('/');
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

        // The job is polled. The liveness probe is a 2-second timeout, so a dead service
        // fails fast rather than hanging the turn.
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

/// The OpenAI-compatible synthesising engine.
///
/// The contract is `POST {base_url}/audio/speech` with a JSON body, and the response is
/// the audio itself.
pub struct OpenAiSynthesizer {
    client: reqwest::Client,
}

impl OpenAiSynthesizer {
    /// A synthesiser with a default client.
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

/// The local Whisper transcribing engine.
///
/// The `whisper` binary is run on the machine. The model is chosen with the `-m` flag,
/// and the language with `-l`.
pub struct LocalWhisperTranscriber {
    program: String,
}

impl LocalWhisperTranscriber {
    /// A transcriber that runs the `whisper` binary.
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
        // The transcript lands next to the audio, with a `.txt` extension.
        let transcript = audio.with_extension("txt");
        std::fs::read_to_string(&transcript)
            .map(|text| text.trim().to_string())
            .map_err(|error| VoiceError::Io(error.to_string()))
    }
}

/// The chain of transcribing engines.
///
/// The chain is tried in order and the first success wins. Every attempt is recorded, so
/// a chain that is always falling through to its last entry is visible.
#[derive(Default)]
pub struct SttChain {
    engines: Vec<(Box<dyn Transcriber>, SttConfig)>,
}

impl SttChain {
    /// An empty chain.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an engine to the chain.
    pub fn push(&mut self, transcriber: Box<dyn Transcriber>, config: SttConfig) {
        self.engines.push((transcriber, config));
    }

    /// The number of engines in the chain.
    pub fn len(&self) -> usize {
        self.engines.len()
    }

    /// Whether the chain is empty.
    pub fn is_empty(&self) -> bool {
        self.engines.is_empty()
    }

    /// Transcribe with the first engine that answers.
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

/// The chain of synthesising engines.
#[derive(Default)]
pub struct TtsChain {
    engines: Vec<(Box<dyn Synthesizer>, TtsConfig)>,
}

impl TtsChain {
    /// An empty chain.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an engine to the chain.
    pub fn push(&mut self, synthesizer: Box<dyn Synthesizer>, config: TtsConfig) {
        self.engines.push((synthesizer, config));
    }

    /// The number of engines in the chain.
    pub fn len(&self) -> usize {
        self.engines.len()
    }

    /// Whether the chain is empty.
    pub fn is_empty(&self) -> bool {
        self.engines.is_empty()
    }

    /// Synthesise with the first engine that answers.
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

/// The base64 form of a file, for a payload that carries the audio inline.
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

#![forbid(unsafe_code)]
use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// Engine model/voice defaults live in an external catalog, never in Rust.
/// See [`voice_catalog`] for the runtime discovery rules; there is deliberately
/// no embedded fallback (the engines fail closed).
#[derive(Debug, Deserialize)]
struct VoiceCatalog {
    stt_models: BTreeMap<String, String>,
    tts_models: BTreeMap<String, String>,
    tts_voices: BTreeMap<String, String>,
}

/// Environment override holding the full path to the voice catalog file. An
/// override is authoritative: a set-but-missing path fails closed instead of
/// silently discovering a different file elsewhere on disk.
const VOICE_MODELS_ENV: &str = "VOICE_MODELS_FILE";

const VOICE_MODELS_RELATIVE: &str = "config/catalogs/voice_models.json";

/// A catalog that could not be found, read or parsed. The message always lists
/// every path searched so operators can repair the install without guessing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the voice model catalog could not be loaded: {0}")]
struct VoiceCatalogError(String);

/// Read the override from `key`, ignoring empty values. Parameterised so tests
/// can use a dedicated env var without racing the process-wide cache.
fn env_override_from(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

/// Roots searched for `config/catalogs/voice_models.json`, in priority order:
/// current-directory ancestors, `$PHOENIX_HOME`, then the installed share dir.
///
/// INSTALLERS: ship `config/catalogs/voice_models.json` next to the binary (or
/// under `<install>/share/phoenix/`). The catalog is no longer embedded in this
/// crate; without it the voice engines fail closed. Nothing is fabricated.
fn discovery_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        roots.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    if let Some(home) = env::var_os("PHOENIX_HOME") {
        let home = PathBuf::from(home);
        if !home.as_os_str().is_empty() {
            roots.push(home);
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            roots.extend(dir.ancestors().map(Path::to_path_buf));
            if let Some(install_root) = dir.parent() {
                roots.push(install_root.join("share").join("phoenix"));
                roots.push(install_root.join("share"));
            }
        }
    }
    roots
}

/// Candidate paths, highest priority first. An explicit override is
/// authoritative and suppresses every other tier.
fn candidate_paths(override_path: Option<PathBuf>, roots: Vec<PathBuf>) -> Vec<PathBuf> {
    match override_path {
        Some(path) => vec![path],
        None => roots
            .into_iter()
            .map(|root| root.join(VOICE_MODELS_RELATIVE))
            .collect(),
    }
}

fn describe_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_catalog(path: &Path) -> Result<VoiceCatalog, VoiceCatalogError> {
    let raw = std::fs::read_to_string(path)
        .map_err(|error| VoiceCatalogError(format!("cannot read {}: {error}", path.display())))?;
    serde_json::from_str(&raw)
        .map_err(|error| VoiceCatalogError(format!("invalid JSON in {}: {error}", path.display())))
}

/// Pure load core. Tests pass explicit paths/roots so they never touch the
/// process-wide cache. Every searched path is reported on failure.
fn load_with(
    override_path: Option<PathBuf>,
    roots: Vec<PathBuf>,
) -> Result<VoiceCatalog, VoiceCatalogError> {
    let candidates = candidate_paths(override_path, roots);
    let path = candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| {
            VoiceCatalogError(format!(
                "no voice model catalog found; searched: {}",
                describe_paths(&candidates)
            ))
        })?;
    parse_catalog(path)
}

fn load_voice_catalog() -> Result<VoiceCatalog, VoiceCatalogError> {
    load_with(env_override_from(VOICE_MODELS_ENV), discovery_roots())
}

static VOICE_CATALOG: OnceLock<Result<VoiceCatalog, VoiceCatalogError>> = OnceLock::new();

/// Cached runtime accessor. Loads the catalog from disk on first use and caches
/// both success and failure for the process lifetime. Fail closed: a missing or
/// unreadable catalog returns an error listing every path searched and never
/// falls back to fabricated defaults.
fn voice_catalog() -> Result<&'static VoiceCatalog, &'static VoiceCatalogError> {
    VOICE_CATALOG.get_or_init(load_voice_catalog).as_ref()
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
        if let Ok(raw) = env::var("PHOENIX_VOICEBOX_URL") {
            let raw = raw.trim();
            if !raw.is_empty() {
                return raw.trim_end_matches('/').to_string();
            }
        }

        // 2. Shared endpoint config: `host` + `surreal` port (Voicebox uses the
        //    same port as SurrealDB), preserving the `http://host:8000` shape.
        let mut paths = Vec::new();
        if let Ok(file) = env::var("PHOENIX_ENDPOINTS_FILE") {
            if !file.trim().is_empty() {
                paths.push(PathBuf::from(file));
            }
        }
        paths.push(PathBuf::from("config/endpoints.json"));
        if let Ok(exe) = env::current_exe() {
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
            let Some(port) = value.get("surreal").and_then(serde_json::Value::as_u64) else {
                continue;
            };
            if !(1..=65535).contains(&port) {
                continue;
            }
            return format!("http://{host}:{port}");
        }

        // 3. No configuration: report "not configured" rather than guessing.
        String::new()
    })
}

pub mod plugin;
pub mod router;
pub mod routes;
pub mod sherpa_models;
pub mod sherpa_stt;
pub mod sherpa_tts;
pub mod sherpa_vad;
pub use plugin::VoicePlugin;
pub use routes::{VoiceRouteState, VoiceTickets};

pub const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;

pub const MAX_SPEECH_CHARS: usize = 4096;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SttEngine {
    #[default]
    OpenAiCompatible,
    Groq,
    Voicebox,
    LocalWhisper,
    Sherpa,
}

impl SttEngine {
    #[must_use]
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    pub fn as_str(&self) -> &'static str {
        match self {
            SttEngine::OpenAiCompatible => "openai_compatible",
            SttEngine::Groq => "groq",
            SttEngine::Voicebox => "voicebox",
            SttEngine::LocalWhisper => "local_whisper",
            SttEngine::Sherpa => "sherpa",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "openai_compatible" | "openai" => SttEngine::OpenAiCompatible,
            "groq" => SttEngine::Groq,
            "voicebox" => SttEngine::Voicebox,
            "local_whisper" | "whisper" => SttEngine::LocalWhisper,
            "sherpa" | "local_sherpa" => SttEngine::Sherpa,
            _ => return None,
        })
    }

    #[must_use]
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    pub fn default_base_url(&self) -> &'static str {
        match self {
            SttEngine::OpenAiCompatible => "https://api.openai.com/v1",
            SttEngine::Groq => "https://api.groq.com/openai/v1",
            SttEngine::Voicebox => voicebox_base_url(),
            SttEngine::LocalWhisper | SttEngine::Sherpa => "",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsEngine {
    #[default]
    OpenAiCompatible,
    Voicebox,
    LocalPiper,
    Sherpa,
}

impl TtsEngine {
    #[must_use]
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    pub fn as_str(&self) -> &'static str {
        match self {
            TtsEngine::OpenAiCompatible => "openai_compatible",
            TtsEngine::Voicebox => "voicebox",
            TtsEngine::LocalPiper => "local_piper",
            TtsEngine::Sherpa => "sherpa",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "openai_compatible" | "openai" => TtsEngine::OpenAiCompatible,
            "voicebox" => TtsEngine::Voicebox,
            "local_piper" | "piper" => TtsEngine::LocalPiper,
            "sherpa" | "local_sherpa" => TtsEngine::Sherpa,
            _ => return None,
        })
    }

    #[must_use]
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    pub fn default_base_url(&self) -> &'static str {
        match self {
            TtsEngine::OpenAiCompatible => "https://api.openai.com/v1",
            TtsEngine::Voicebox => voicebox_base_url(),
            TtsEngine::LocalPiper | TtsEngine::Sherpa => "",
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
    /// Fail closed (production-ready plan T7): an empty model must never be
    /// sent upstream — the catalog was unavailable and no operator override
    /// applies, so the request is refused instead of letting the server pick
    /// an unknown default.
    #[error("the {engine} engine has no model configured (voice catalog unavailable and no operator override); the request is refused rather than sent upstream with an empty model")]
    MissingModel { engine: String },
    #[error("the {engine} engine has no voice configured (voice catalog unavailable and no operator override); the request is refused rather than sent upstream with an empty voice")]
    MissingVoice { engine: String },
    #[error("the {engine} engine could not be initialised: {reason}")]
    EngineInit { engine: String, reason: String },
    #[error("the speech model file {path} is missing; set tools.speech_models_dir to a directory containing it")]
    ModelMissing { path: String },
    #[error("the audio cannot be decoded: {reason}")]
    AudioInvalid { reason: String },
    #[error("the text is empty after trimming")]
    EmptyText,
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
        let model = match voice_catalog() {
            Ok(catalog) => catalog_default(&catalog.stt_models, engine.as_str()).to_string(),
            Err(error) => {
                // Fail closed: no fabricated model default. The error lists every
                // path searched; an empty model cannot drive a transcription.
                tracing::error!(error = %error, "voice catalog unavailable; leaving STT model empty");
                String::new()
            }
        };
        Self {
            base_url: engine.default_base_url().to_string(),
            engine,
            model,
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
        let (model, voice) = match voice_catalog() {
            Ok(catalog) => (
                catalog_default(&catalog.tts_models, engine.as_str()).to_string(),
                catalog_default(&catalog.tts_voices, engine.as_str()).to_string(),
            ),
            Err(error) => {
                // Fail closed: no fabricated model/voice defaults. The error lists
                // every path searched; empty values cannot drive a synthesis.
                tracing::error!(error = %error, "voice catalog unavailable; leaving TTS model and voice empty");
                (String::new(), String::new())
            }
        };
        Self {
            base_url: engine.default_base_url().to_string(),
            api_key: None,
            engine,
            model,
            voice,
        }
    }
}

#[async_trait]
pub trait Transcriber: Send + Sync {
    fn name(&self) -> &'static str;
    async fn transcribe(&self, audio: &Path, config: &SttConfig) -> Result<String, VoiceError>;
}

#[async_trait]
pub trait Synthesizer: Send + Sync {
    fn name(&self) -> &'static str;
    async fn synthesize(
        &self,
        text: &str,
        output: &Path,
        config: &TtsConfig,
    ) -> Result<(), VoiceError>;
}

#[derive(Debug)]
pub struct OpenAiTranscriber {
    client: reqwest::Client,
}

impl Default for OpenAiTranscriber {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenAiTranscriber {
    #[must_use]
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

    async fn transcribe(&self, audio: &Path, config: &SttConfig) -> Result<String, VoiceError> {
        let metadata =
            std::fs::metadata(audio).map_err(|error| VoiceError::Io(error.to_string()))?;
        if usize::try_from(metadata.len()).map_or(true, |len| len > MAX_AUDIO_BYTES) {
            return Err(VoiceError::TooLarge);
        }
        let bytes = std::fs::read(audio).map_err(|error| VoiceError::Io(error.to_string()))?;
        let file_name = audio
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("audio")
            .to_string();

        // Fail closed: an empty model must never reach the upstream API.
        if config.model.trim().is_empty() {
            return Err(VoiceError::MissingModel {
                engine: config.engine.as_str().into(),
            });
        }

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
            .map(ToString::to_string)
            .ok_or_else(|| VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: "the response carries no `text`".into(),
            })
    }
}

#[derive(Debug)]
pub struct VoiceboxTranscriber {
    client: reqwest::Client,
}

impl Default for VoiceboxTranscriber {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceboxTranscriber {
    #[must_use]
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

    async fn transcribe(&self, audio: &Path, config: &SttConfig) -> Result<String, VoiceError> {
        let base = config.base_url.trim_end_matches('/');
        if base.is_empty() {
            return Err(VoiceError::NotConfigured);
        }
        let metadata =
            std::fs::metadata(audio).map_err(|error| VoiceError::Io(error.to_string()))?;
        if usize::try_from(metadata.len()).map_or(true, |len| len > MAX_AUDIO_BYTES) {
            return Err(VoiceError::TooLarge);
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
                    .map(ToString::to_string)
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

#[derive(Debug)]
pub struct OpenAiSynthesizer {
    client: reqwest::Client,
}

impl Default for OpenAiSynthesizer {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenAiSynthesizer {
    #[must_use]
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
        output: &Path,
        config: &TtsConfig,
    ) -> Result<(), VoiceError> {
        if text.chars().count() > MAX_SPEECH_CHARS {
            return Err(VoiceError::TextTooLong);
        }
        // Fail closed: empty model/voice must never be sent upstream (T7).
        if config.model.trim().is_empty() {
            return Err(VoiceError::MissingModel {
                engine: config.engine.as_str().into(),
            });
        }
        if config.voice.trim().is_empty() {
            return Err(VoiceError::MissingVoice {
                engine: config.engine.as_str().into(),
            });
        }
        let mut body = serde_json::json!({
            "model": config.model,
            "input": text,
            "voice": config.voice,
        });
        if let Some(response_format) = output.extension().and_then(|value| value.to_str()) {
            if let Some(object) = body.as_object_mut() {
                object.insert(
                    "response_format".into(),
                    serde_json::Value::String(response_format.to_string()),
                );
            }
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

#[derive(Debug)]
pub struct LocalWhisperTranscriber {
    program: String,
}

impl Default for LocalWhisperTranscriber {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalWhisperTranscriber {
    #[must_use]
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

    async fn transcribe(&self, audio: &Path, config: &SttConfig) -> Result<String, VoiceError> {
        // Fail closed: an empty model must never be passed as a bare default
        // to the local binary either.
        if config.model.trim().is_empty() {
            return Err(VoiceError::MissingModel {
                engine: config.engine.as_str().into(),
            });
        }
        let stem = audio.file_stem().ok_or_else(|| {
            VoiceError::Io(format!(
                "the audio path {} has no file name",
                audio.display()
            ))
        })?;
        // Whisper writes `<stem>.txt` into `--output_dir`. A unique directory
        // per call keeps concurrent transcriptions of equally named audio
        // apart and never writes into the process working directory.
        let output_dir =
            env::temp_dir().join(format!("phoenix-whisper-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&output_dir).map_err(|error| VoiceError::Io(error.to_string()))?;
        let mut command = tokio::process::Command::new(&self.program);
        command.arg(audio);
        if !config.model.is_empty() {
            command.arg("-m").arg(&config.model);
        }
        if let Some(language) = &config.language {
            command.arg("-l").arg(language);
        }
        command.arg("--output_format").arg("txt");
        command.arg("--output_dir").arg(&output_dir);
        let outcome = command.output().await;
        let transcript = output_dir.join(stem).with_extension("txt");
        let result = match outcome {
            Err(error) => Err(VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: error.to_string(),
            }),
            Ok(output) if !output.status.success() => Err(VoiceError::Engine {
                engine: config.engine.as_str().into(),
                reason: String::from_utf8_lossy(&output.stderr).to_string(),
            }),
            Ok(_) => std::fs::read_to_string(&transcript)
                .map(|text| text.trim().to_string())
                .map_err(|error| VoiceError::Io(error.to_string())),
        };
        if let Err(error) = std::fs::remove_dir_all(&output_dir) {
            tracing::debug!(%error, "could not remove the whisper output directory");
        }
        result
    }
}

#[derive(Default)]
pub struct SttChain {
    engines: Vec<(Box<dyn Transcriber>, SttConfig)>,
}

impl std::fmt::Debug for SttChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&'static str> = self
            .engines
            .iter()
            .map(|(engine, _)| engine.name())
            .collect();
        f.debug_struct("SttChain").field("engines", &names).finish()
    }
}

impl SttChain {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, transcriber: Box<dyn Transcriber>, config: SttConfig) {
        self.engines.push((transcriber, config));
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.engines.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.engines.is_empty()
    }

    /// Transcribe the audio with the first engine in the chain that answers.
    ///
    /// # Errors
    ///
    /// Returns [`VoiceError::NotConfigured`] when the chain is empty, or
    /// [`VoiceError::ChainFailed`] summarising every engine failure.
    pub async fn transcribe(&self, audio: &Path) -> Result<String, VoiceError> {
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

impl std::fmt::Debug for TtsChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&'static str> = self
            .engines
            .iter()
            .map(|(engine, _)| engine.name())
            .collect();
        f.debug_struct("TtsChain").field("engines", &names).finish()
    }
}

impl TtsChain {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, synthesizer: Box<dyn Synthesizer>, config: TtsConfig) {
        self.engines.push((synthesizer, config));
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.engines.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.engines.is_empty()
    }

    /// Synthesise the text to `output` with the first engine that answers.
    ///
    /// # Errors
    ///
    /// Returns [`VoiceError::NotConfigured`] when the chain is empty, or
    /// [`VoiceError::ChainFailed`] summarising every engine failure.
    pub async fn synthesize(&self, text: &str, output: &Path) -> Result<(), VoiceError> {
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

/// Read the file at `path` and return its base64 encoding.
///
/// # Errors
///
/// Returns [`VoiceError::Io`] when the file cannot be read.
pub fn encode_file(path: &Path) -> Result<String, VoiceError> {
    use base64::Engine;
    let bytes = std::fs::read(path).map_err(|error| VoiceError::Io(error.to_string()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Locally hosted, completely free speech engines plus the request
/// configuration they use. Shared by the plugin router and the host audio chain.
#[derive(Clone)]
pub struct LocalSpeech {
    pub transcriber: std::sync::Arc<dyn Transcriber>,
    pub stt_config: SttConfig,
    pub synthesizer: std::sync::Arc<dyn Synthesizer>,
    pub tts_config: TtsConfig,
}

impl std::fmt::Debug for LocalSpeech {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The engines hold native model handles with no inspectable state.
        f.debug_struct("LocalSpeech").finish_non_exhaustive()
    }
}

impl LocalSpeech {
    /// Build the sherpa STT and TTS engines from resolved model files.
    ///
    /// `stt_model` and `tts_voice` are operator overrides; `None` reads the
    /// engine default from the voice catalog, the single source for defaults.
    ///
    /// # Errors
    ///
    /// Returns [`VoiceError::ModelMissing`] when a required model file is
    /// absent, or [`VoiceError::EngineInit`] when the voice catalog or the
    /// native engine cannot be initialised.
    pub fn sherpa(
        models: &sherpa_models::SpeechModelFiles,
        threads: i32,
        stt_model: Option<&str>,
        tts_voice: Option<&str>,
    ) -> Result<Self, VoiceError> {
        let stt_files = models
            .stt
            .as_ref()
            .ok_or_else(|| VoiceError::ModelMissing {
                path: sherpa_models::STT_DIR.into(),
            })?;
        let tts_files = models
            .tts
            .as_ref()
            .ok_or_else(|| VoiceError::ModelMissing {
                path: sherpa_models::TTS_DIR.into(),
            })?;
        let catalog = voice_catalog().map_err(|error| VoiceError::EngineInit {
            engine: "sherpa".into(),
            reason: error.to_string(),
        })?;
        let stt_model = stt_model
            .map(str::to_string)
            .filter(|model| !model.trim().is_empty())
            .unwrap_or_else(|| {
                catalog_default(&catalog.stt_models, SttEngine::Sherpa.as_str()).to_string()
            });
        let tts_voice = tts_voice
            .map(str::to_string)
            .filter(|voice| !voice.trim().is_empty())
            .unwrap_or_else(|| {
                catalog_default(&catalog.tts_voices, TtsEngine::Sherpa.as_str()).to_string()
            });
        Ok(Self {
            transcriber: std::sync::Arc::new(sherpa_stt::SherpaTranscriber::new(
                stt_files, threads,
            )?),
            stt_config: SttConfig {
                engine: SttEngine::Sherpa,
                model: stt_model,
                ..SttConfig::default()
            },
            synthesizer: std::sync::Arc::new(sherpa_tts::SherpaSynthesizer::new(
                tts_files, threads,
            )?),
            tts_config: TtsConfig {
                engine: TtsEngine::Sherpa,
                voice: tts_voice,
                ..TtsConfig::default()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The workspace ships one rustls provider (ring) and reqwest is built with
    // `rustls-no-provider`; the runtime installs the provider once at startup
    // (`phoenix_utils::rustls_provider`). Tests that build a real reqwest
    // client install the same provider once per test process.
    use phoenix_utils::rustls_provider::ensure_rustls_crypto_provider;

    #[test]
    fn a_missing_model_file_is_named_in_the_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let error = sherpa_models::resolve_speech_models(dir.path(), true, false)
            .expect_err("must fail closed");
        let message = error.to_string();
        assert!(message.contains("encoder.onnx"), "{message}");
        assert!(message.contains("stt"), "{message}");
    }

    #[test]
    fn a_complete_model_dir_resolves_every_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let stt = dir.path().join("stt");
        std::fs::create_dir_all(&stt).expect("create stt dir");
        for name in ["encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"] {
            std::fs::write(stt.join(name), b"x").expect("write model file");
        }
        let files = sherpa_models::resolve_speech_models(dir.path(), true, false).expect("resolve");
        assert_eq!(
            files.stt.expect("stt files").encoder,
            stt.join("encoder.onnx")
        );
        assert!(files.tts.is_none());
    }

    #[test]
    fn pcm16_samples_convert_to_normalised_f32() {
        assert_eq!(
            sherpa_stt::pcm16_to_f32(&[i16::MIN, 0, i16::MAX]),
            vec![-1.0, 0.0, 32767.0 / 32768.0]
        );
    }

    #[test]
    fn an_empty_sherpa_stt_model_is_refused_before_loading() {
        let config = SttConfig {
            engine: SttEngine::Sherpa,
            model: String::new(),
            ..SttConfig::default()
        };
        assert!(matches!(
            sherpa_stt::ensure_stt_request(&config),
            Err(VoiceError::MissingModel { .. })
        ));
    }

    #[test]
    fn whitespace_only_tts_text_is_refused() {
        let config = TtsConfig {
            engine: TtsEngine::Sherpa,
            voice: "0".into(),
            ..TtsConfig::default()
        };
        assert!(matches!(
            sherpa_tts::ensure_tts_request("   ", &config),
            Err(VoiceError::EmptyText)
        ));
    }

    #[test]
    fn a_non_numeric_sherpa_voice_is_refused() {
        let config = TtsConfig {
            engine: TtsEngine::Sherpa,
            voice: "alloy".into(),
            ..TtsConfig::default()
        };
        assert!(matches!(
            sherpa_tts::ensure_tts_request("hello", &config),
            Err(VoiceError::Engine { .. })
        ));
    }

    #[test]
    fn a_missing_vad_model_is_a_typed_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let result = sherpa_vad::SherpaVad::new(&dir.path().join("missing.onnx"), 16_000, 0.5, 0.5);
        assert!(
            matches!(result, Err(VoiceError::ModelMissing { .. })),
            "an unconfigured VAD model must fail closed"
        );
    }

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

    // Dedicated env var keeps the override test from racing production callers
    // of the cached `voice_catalog()` accessor when tests run in parallel.
    const TEST_VOICE_MODELS_ENV: &str = "PHOENIX_TEST_VOICE_MODELS_FILE";

    fn restore_env(name: &str, previous: Option<std::ffi::OsString>) {
        match previous {
            Some(value) => env::set_var(name, value),
            None => env::remove_var(name),
        }
    }

    /// Sentinel values distinct from the deleted checked-in catalog: a stale
    /// embed could never satisfy these assertions.
    fn catalog_fixture() -> &'static str {
        r#"{
            "stt_models": {"groq": "sentinel-stt", "voicebox": "sentinel-vb"},
            "tts_models": {"local_piper": "sentinel-tts"},
            "tts_voices": {"local_piper": "sentinel-voice"}
        }"#
    }

    #[test]
    fn an_engine_has_a_default_base_url() {
        assert_eq!(
            SttEngine::Groq.default_base_url(),
            "https://api.groq.com/openai/v1"
        );
        assert_eq!(
            TtsEngine::OpenAiCompatible.default_base_url(),
            "https://api.openai.com/v1"
        );
        assert_eq!(SttEngine::Voicebox.default_base_url(), "");
    }

    #[test]
    fn an_env_override_loads_the_catalog_from_a_temp_file() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let file = dir.path().join("catalog-fixture.json");
        std::fs::write(&file, catalog_fixture()).expect("write fixture");

        let previous = env::var_os(TEST_VOICE_MODELS_ENV);
        env::set_var(TEST_VOICE_MODELS_ENV, &file);
        let override_path = env_override_from(TEST_VOICE_MODELS_ENV);
        // An override is authoritative: no other root is consulted.
        let candidates = candidate_paths(override_path.clone(), vec![dir.path().to_path_buf()]);
        restore_env(TEST_VOICE_MODELS_ENV, previous);

        assert_eq!(candidates, vec![file.clone()]);
        let catalog = load_with(override_path, Vec::new()).expect("load fixture");
        assert_eq!(
            catalog_default(&catalog.stt_models, SttEngine::Groq.as_str()),
            "sentinel-stt"
        );
        assert_eq!(
            catalog_default(&catalog.tts_voices, TtsEngine::LocalPiper.as_str()),
            "sentinel-voice"
        );
        assert_eq!(catalog_default(&catalog.stt_models, "unknown"), "");
    }

    #[test]
    fn a_missing_catalog_fails_closed_and_lists_every_searched_path() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let missing = dir.path().join("missing-voice-models.json");

        // An explicit (but missing) override is authoritative and reported.
        let error = load_with(Some(missing.clone()), Vec::new()).expect_err("must fail closed");
        let message = error.to_string();
        assert!(message.contains("voice model catalog"), "{message}");
        assert!(
            message.contains(&missing.display().to_string()),
            "{message}"
        );

        // With no override, the relative path is searched under each root and
        // each candidate appears in the error.
        let expected = dir.path().join(VOICE_MODELS_RELATIVE);
        let error = load_with(None, vec![dir.path().to_path_buf()]).expect_err("must fail closed");
        let message = error.to_string();
        assert!(
            message.contains(&expected.display().to_string()),
            "{message}"
        );
    }

    #[test]
    fn an_invalid_catalog_fails_closed() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let file = dir.path().join("invalid-catalog.json");
        std::fs::write(&file, "{ not json").expect("write fixture");

        let error = load_with(Some(file.clone()), Vec::new()).expect_err("must fail closed");
        let message = error.to_string();
        assert!(message.contains("invalid JSON"), "{message}");
        assert!(message.contains(&file.display().to_string()), "{message}");
    }

    #[tokio::test]
    async fn voicebox_without_a_configured_url_fails_closed() {
        ensure_rustls_crypto_provider();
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

    /// T7 fail-closed boundary: an empty STT model is refused before any
    /// upstream call (no model-less multipart request, no spawned whisper).
    #[tokio::test]
    async fn an_empty_stt_model_is_refused_before_any_upstream_call() {
        ensure_rustls_crypto_provider();
        let dir = tempfile::tempdir().expect("create temp dir");
        let audio = dir.path().join("audio.wav");
        std::fs::write(&audio, b"x").expect("write fixture");

        let openai = OpenAiTranscriber::new();
        let config = SttConfig {
            engine: SttEngine::OpenAiCompatible,
            // Loopback-only URL: even if the guard were missing, nothing
            // leaves the machine.
            base_url: "http://127.0.0.1:1/v1".into(),
            model: String::new(),
            ..SttConfig::default()
        };
        let error = openai
            .transcribe(&audio, &config)
            .await
            .expect_err("an empty model must fail closed");
        assert!(
            matches!(error, VoiceError::MissingModel { .. }),
            "{error:?}"
        );

        let local = LocalWhisperTranscriber::new();
        let config = SttConfig {
            engine: SttEngine::LocalWhisper,
            base_url: String::new(),
            model: "   ".into(),
            ..SttConfig::default()
        };
        let error = local
            .transcribe(&audio, &config)
            .await
            .expect_err("a blank model must fail closed");
        assert!(
            matches!(error, VoiceError::MissingModel { .. }),
            "{error:?}"
        );
    }

    /// T7 fail-closed boundary: an empty TTS model or voice is refused before
    /// any upstream call instead of serialising empty strings into the body.
    #[tokio::test]
    async fn an_empty_tts_model_or_voice_is_refused_before_any_upstream_call() {
        ensure_rustls_crypto_provider();
        let synthesizer = OpenAiSynthesizer::new();
        let output = env::temp_dir().join("phoenix-voice-t7-guard-test.mp3");

        let config = TtsConfig {
            engine: TtsEngine::OpenAiCompatible,
            base_url: "http://127.0.0.1:1/v1".into(),
            model: String::new(),
            voice: "alloy".into(),
            ..TtsConfig::default()
        };
        let error = synthesizer
            .synthesize("hello", &output, &config)
            .await
            .expect_err("an empty model must fail closed");
        assert!(
            matches!(error, VoiceError::MissingModel { .. }),
            "{error:?}"
        );

        let config = TtsConfig {
            engine: TtsEngine::OpenAiCompatible,
            base_url: "http://127.0.0.1:1/v1".into(),
            model: "tts-1".into(),
            voice: String::new(),
            ..TtsConfig::default()
        };
        let error = synthesizer
            .synthesize("hello", &output, &config)
            .await
            .expect_err("an empty voice must fail closed");
        assert!(
            matches!(error, VoiceError::MissingVoice { .. }),
            "{error:?}"
        );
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
                _audio: &Path,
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
                _audio: &Path,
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
                _audio: &Path,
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

    /// Stub `whisper` program: parses `--output_dir` and writes the audio
    /// file's bytes as `<out_dir>/<stem>.txt`, exactly like the real CLI.
    #[cfg(windows)]
    fn stub_whisper(dir: &Path) -> PathBuf {
        let path = dir.join("stub-whisper.cmd");
        let script = r#"@echo off
setlocal
set "OUT=."
set "AUDIO="
:parse
if "%~1"=="" goto done
if "%~1"=="--output_dir" (
  set "OUT=%~2"
  shift
  shift
  goto parse
)
if "%~1"=="--output_format" (
  shift
  shift
  goto parse
)
if "%~1"=="-m" (
  shift
  shift
  goto parse
)
if "%~1"=="-l" (
  shift
  shift
  goto parse
)
if not defined AUDIO set "AUDIO=%~1"
shift
goto parse
:done
for %%F in ("%AUDIO%") do set "STEM=%%~nF"
type "%AUDIO%" > "%OUT%\%STEM%.txt"
"#;
        // cmd.exe requires CRLF line endings for labels and blocks.
        std::fs::write(&path, script.replace('\n', "\r\n")).expect("write the stub whisper");
        path
    }

    #[cfg(unix)]
    fn stub_whisper(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("stub-whisper.sh");
        let script = r#"#!/bin/sh
out=.
audio=
while [ $# -gt 0 ]; do
  case "$1" in
    --output_dir) out=$2; shift 2 ;;
    --output_format|-m|-l) shift 2 ;;
    *) audio=$1; shift ;;
  esac
done
stem=$(basename "$audio")
stem=${stem%.*}
cat "$audio" > "$out/$stem.txt"
"#;
        std::fs::write(&path, script).expect("write the stub whisper");
        let mut permissions = std::fs::metadata(&path)
            .expect("stub metadata")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("stub permissions");
        path
    }

    /// Regression: whisper writes `<stem>.txt` into `--output_dir`; the
    /// transcript must be read from a private per-call directory instead of
    /// the process working directory.
    #[tokio::test]
    async fn the_local_whisper_transcript_is_read_from_a_private_output_dir() {
        let dir = tempfile::tempdir().expect("temp dir");
        let audio = dir.path().join("meeting.wav");
        std::fs::write(&audio, b"the transcript text").expect("write audio");
        let transcriber = LocalWhisperTranscriber {
            program: stub_whisper(dir.path()).to_string_lossy().into_owned(),
        };
        let config = SttConfig {
            engine: SttEngine::LocalWhisper,
            model: "base".into(),
            ..SttConfig::default()
        };
        let text = transcriber
            .transcribe(&audio, &config)
            .await
            .expect("transcribe from the stub");
        assert_eq!(text, "the transcript text");
        assert!(!audio.with_extension("txt").exists());
    }

    /// Regression: concurrent calls whose audio share a stem must not share
    /// one transcript file.
    #[tokio::test]
    async fn concurrent_whisper_calls_with_equal_stems_keep_their_own_transcripts() {
        let first = tempfile::tempdir().expect("first temp dir");
        let second = tempfile::tempdir().expect("second temp dir");
        let first_audio = first.path().join("call.wav");
        let second_audio = second.path().join("call.wav");
        std::fs::write(&first_audio, b"first caller").expect("write first audio");
        std::fs::write(&second_audio, b"second caller").expect("write second audio");
        let program = stub_whisper(first.path()).to_string_lossy().into_owned();
        let config = SttConfig {
            engine: SttEngine::LocalWhisper,
            model: "base".into(),
            ..SttConfig::default()
        };
        let first_transcriber = LocalWhisperTranscriber {
            program: program.clone(),
        };
        let second_transcriber = LocalWhisperTranscriber { program };
        let first_call = first_transcriber.transcribe(&first_audio, &config);
        let second_call = second_transcriber.transcribe(&second_audio, &config);
        let (first_text, second_text) = tokio::join!(first_call, second_call);
        assert_eq!(first_text.expect("first transcript"), "first caller");
        assert_eq!(second_text.expect("second transcript"), "second caller");
    }

    /// Regression: the voicebox path must refuse oversized audio before it
    /// reads the file, like the `OpenAI` path.
    #[tokio::test]
    async fn oversized_voicebox_audio_is_refused_before_it_is_read() {
        ensure_rustls_crypto_provider();
        let dir = tempfile::tempdir().expect("temp dir");
        let audio = dir.path().join("huge.wav");
        let file = std::fs::File::create(&audio).expect("create audio");
        file.set_len(u64::try_from(MAX_AUDIO_BYTES).expect("fits") + 1)
            .expect("size the audio");
        drop(file);
        let transcriber = VoiceboxTranscriber::new();
        let config = SttConfig {
            engine: SttEngine::Voicebox,
            // Loopback-only URL: even if the guard were missing, nothing
            // leaves the machine.
            base_url: "http://127.0.0.1:1".into(),
            ..SttConfig::default()
        };
        let error = transcriber
            .transcribe(&audio, &config)
            .await
            .expect_err("oversized audio must be refused");
        assert!(matches!(error, VoiceError::TooLarge), "{error:?}");
    }
}

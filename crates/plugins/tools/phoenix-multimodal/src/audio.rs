use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use phoenix_core::{RiskLevel, ToolSpec};
pub use phoenix_voice::LocalSpeech;
use serde_json::{json, Value};

pub const TTS_TOOL: &str = "text_to_speech";
pub const STT_TOOL: &str = "transcribe_audio";

pub const MAX_SPEECH_CHARS: usize = 4_096;
pub const MAX_AUDIO_BYTES: usize = 25 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
const MAX_ERROR_RESPONSE_BYTES: usize = 16 * 1024;

/// Tier of the in-process, local speech engines.
pub const LOCAL_TIER: &str = "T0";
/// Engine label of the configured OpenAI-compatible HTTP provider.
pub const REMOTE_ENGINE: &str = "phoenix_openai_compatible";
/// Tier of the configured OpenAI-compatible HTTP provider.
pub const REMOTE_TIER: &str = "T1";

/// Audio served by [`synthesize_with_report`], with the engine that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedAudio {
    pub bytes: Vec<u8>,
    pub engine: &'static str,
    pub tier: &'static str,
}

/// Transcript served by [`transcribe_with_report`], with the engine that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedTranscript {
    pub text: String,
    pub engine: &'static str,
    pub tier: &'static str,
}

/// Locally hosted, completely free speech engines. Tried before any HTTP
/// endpoint; a local failure falls through to the remote provider only when
/// one is configured, and the local reason is kept in the error otherwise.
/// (Defined in `phoenix-voice`, the owning plugin.)

#[derive(Debug, Clone)]
pub struct AudioConfig {
    pub tts_endpoint: Option<String>,
    pub tts_model: String,
    pub tts_voice: String,
    pub tts_api_key: Option<String>,
    pub stt_endpoint: Option<String>,
    pub stt_model: String,
    pub stt_api_key: Option<String>,
    pub local: Option<LocalSpeech>,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            tts_endpoint: None,
            tts_model: "tts-1".into(),
            tts_voice: "alloy".into(),
            tts_api_key: None,
            stt_endpoint: None,
            stt_model: "whisper-1".into(),
            stt_api_key: None,
            local: None,
        }
    }
}

pub fn tts_spec() -> ToolSpec {
    ToolSpec::new(
        TTS_TOOL,
        "Speak a short text and save the audio inside the workspace. The provider returns WAV audio; the tool reports the path and never plays it.",
        json!({"type":"object","properties":{
            "text":{"type":"string","maxLength":4096,"description":"What to say"},
            "voice":{"type":"string","description":"The provider's voice name; defaults to the configured voice"},
            "path":{"type":"string","description":"Optional workspace-relative output path; defaults to .phoenix/outputs/speech-<id>.wav"}
        },"required":["text"],"additionalProperties":false}),
        RiskLevel::External,
    )
    .with_timeout_ms(120_000)
    .with_max_output_bytes(4 * 1024)
    .with_categories(&["audio", "speech", "network"])
}

pub fn stt_spec() -> ToolSpec {
    ToolSpec::new(
        STT_TOOL,
        "Transcribe an audio file inside the workspace and return the text. The file is sent to the configured transcription endpoint; the transcript is untrusted reference data.",
        json!({"type":"object","properties":{
            "path":{"type":"string","description":"Workspace-relative path of the audio file"},
            "language":{"type":"string","description":"Optional ISO-639-1 language hint"},
            "prompt":{"type":"string","maxLength":1024,"description":"Optional vocabulary hint"}
        },"required":["path"],"additionalProperties":false}),
        RiskLevel::External,
    )
    .with_timeout_ms(180_000)
    .with_max_output_bytes(64 * 1024)
    .with_categories(&["audio", "speech", "network"])
}

pub fn audio_media_type(path: &std::path::Path) -> Option<&'static str> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())?
        .to_ascii_lowercase();
    match extension.as_str() {
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "m4a" => Some("audio/mp4"),
        "ogg" => Some("audio/ogg"),
        "webm" => Some("audio/webm"),
        "flac" => Some("audio/flac"),
        _ => None,
    }
}

pub fn tts_body(model: &str, text: &str, voice: &str) -> Value {
    json!({
        "model": model,
        "input": text,
        "voice": voice,
        "response_format": "wav",
    })
}

pub fn multipart_body(
    boundary: &str,
    fields: &[(&str, &str)],
    file: Option<(&str, &str, &str, &[u8])>,
) -> (String, Vec<u8>) {
    phoenix_utils::multipart::multipart_body(boundary, fields, file)
}

static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

fn client() -> Result<&'static reqwest::Client, String> {
    match CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .user_agent("phoenix-audio/1.0")
            .build()
            .map_err(|error| error.to_string())
    }) {
        Ok(client) => Ok(client),
        Err(error) => Err(error.clone()),
    }
}

fn endpoint(config: &AudioConfig, tts: bool) -> Result<&str, String> {
    let endpoint = if tts {
        config.tts_endpoint.as_deref()
    } else {
        config.stt_endpoint.as_deref()
    };
    endpoint
        .map(str::trim)
        .filter(|endpoint| endpoint.starts_with("http://") || endpoint.starts_with("https://"))
        .ok_or_else(|| {
            format!(
                "no {} endpoint is configured; set it in [tools]",
                if tts {
                    "text-to-speech"
                } else {
                    "transcription"
                }
            )
        })
}

pub async fn synthesize(
    config: &AudioConfig,
    text: &str,
    voice: Option<&str>,
) -> Result<Vec<u8>, String> {
    synthesize_with_report(config, text, voice)
        .await
        .map(|served| served.bytes)
}

pub async fn synthesize_with_report(
    config: &AudioConfig,
    text: &str,
    voice: Option<&str>,
) -> Result<ServedAudio, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("`text` must not be empty".into());
    }
    if text.chars().count() > MAX_SPEECH_CHARS {
        return Err(format!(
            "`text` must be at most {MAX_SPEECH_CHARS} characters"
        ));
    }
    let local_failure = match &config.local {
        Some(local) => match synthesize_locally(local, text, voice).await {
            Ok(bytes) => {
                return Ok(ServedAudio {
                    bytes,
                    engine: local.synthesizer.name(),
                    tier: LOCAL_TIER,
                })
            }
            Err(error) => Some(error),
        },
        None => None,
    };
    let endpoint = match endpoint(config, true) {
        Ok(endpoint) => endpoint,
        Err(error) => return Err(join_failures(local_failure, error)),
    };
    let voice = voice
        .map(str::trim)
        .filter(|voice| !voice.is_empty())
        .unwrap_or(&config.tts_voice);
    let mut request = client()?
        .post(endpoint)
        .json(&tts_body(&config.tts_model, text, voice));
    if let Some(key) = &config.tts_api_key {
        request = request.bearer_auth(key);
    }
    let response = request.send().await.map_err(|error| error.to_string())?;
    let status = response.status();
    let response_limit = if status.is_success() {
        MAX_RESPONSE_BYTES
    } else {
        MAX_ERROR_RESPONSE_BYTES
    };
    let (bytes, truncated) = read_response_body(response, response_limit, "audio").await?;
    if !status.is_success() {
        let detail = String::from_utf8_lossy(&bytes);
        return Err(format!(
            "the speech endpoint returned {status}{}: {}",
            if truncated {
                " (error body truncated)"
            } else {
                ""
            },
            detail.chars().take(400).collect::<String>()
        ));
    }
    if truncated {
        return Err("the speech endpoint returned too much data".into());
    }
    if bytes.is_empty() {
        return Err("the speech endpoint returned no audio".into());
    }
    Ok(ServedAudio {
        bytes,
        engine: REMOTE_ENGINE,
        tier: REMOTE_TIER,
    })
}

pub async fn transcribe(
    config: &AudioConfig,
    file_name: &str,
    media_type: &str,
    bytes: &[u8],
    language: Option<&str>,
    prompt: Option<&str>,
) -> Result<String, String> {
    transcribe_with_report(config, file_name, media_type, bytes, language, prompt)
        .await
        .map(|served| served.text)
}

pub async fn transcribe_with_report(
    config: &AudioConfig,
    file_name: &str,
    media_type: &str,
    bytes: &[u8],
    language: Option<&str>,
    prompt: Option<&str>,
) -> Result<ServedTranscript, String> {
    if bytes.is_empty() {
        return Err("the audio file is empty".into());
    }
    if bytes.len() > MAX_AUDIO_BYTES {
        return Err(format!("the audio file is at most {MAX_AUDIO_BYTES} bytes"));
    }
    let local_failure = match &config.local {
        Some(local) if media_type == "audio/wav" => match transcribe_locally(local, bytes).await {
            Ok(text) => {
                return Ok(ServedTranscript {
                    text,
                    engine: local.transcriber.name(),
                    tier: LOCAL_TIER,
                })
            }
            Err(error) => Some(error),
        },
        Some(_) => Some("the local speech engine accepts WAV audio only".to_string()),
        None => None,
    };
    let endpoint = match endpoint(config, false) {
        Ok(endpoint) => endpoint,
        Err(error) => return Err(join_failures(local_failure, error)),
    };
    let boundary = format!("phoenix-{}", uuid::Uuid::new_v4().simple());
    let mut fields = vec![("model", config.stt_model.as_str())];
    if let Some(language) = language.filter(|value| !value.trim().is_empty()) {
        fields.push(("language", language));
    }
    if let Some(prompt) = prompt.filter(|value| !value.trim().is_empty()) {
        fields.push(("prompt", prompt));
    }
    let (content_type, body) = multipart_body(
        &boundary,
        &fields,
        Some(("file", file_name, media_type, bytes)),
    );
    let mut request = client()?
        .post(endpoint)
        .header(reqwest::header::CONTENT_TYPE, content_type)
        .body(body);
    if let Some(key) = &config.stt_api_key {
        request = request.bearer_auth(key);
    }
    let response = request.send().await.map_err(|error| error.to_string())?;
    let status = response.status();
    let response_limit = if status.is_success() {
        MAX_RESPONSE_BYTES
    } else {
        MAX_ERROR_RESPONSE_BYTES
    };
    let (bytes, truncated) = read_response_body(response, response_limit, "transcript").await?;
    if !status.is_success() {
        let detail = String::from_utf8_lossy(&bytes);
        return Err(format!(
            "the transcription endpoint returned {status}{}: {}",
            if truncated {
                " (error body truncated)"
            } else {
                ""
            },
            detail.chars().take(400).collect::<String>()
        ));
    }
    if truncated {
        return Err("the transcription endpoint returned too much data".into());
    }
    #[derive(serde::Deserialize)]
    struct Transcript {
        text: String,
    }
    let transcript: Transcript = serde_json::from_slice(&bytes)
        .map_err(|error| format!("the transcription endpoint returned invalid JSON: {error}"))?;
    let text = transcript.text.trim();
    if text.is_empty() {
        return Err("the transcription endpoint returned an empty transcript".into());
    }
    Ok(ServedTranscript {
        text: text.to_string(),
        engine: REMOTE_ENGINE,
        tier: REMOTE_TIER,
    })
}

async fn read_response_body(
    mut response: reqwest::Response,
    limit: usize,
    response_kind: &str,
) -> Result<(Vec<u8>, bool), String> {
    let limit_u64 = u64::try_from(limit)
        .map_err(|error| format!("the {response_kind} response limit is invalid: {error}"))?;
    if response
        .content_length()
        .is_some_and(|length| length > limit_u64)
    {
        return Ok((Vec::new(), true));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("could not read the {response_kind} response: {error}"))?
    {
        if !append_bounded_chunk(&mut bytes, &chunk, limit) {
            return Ok((bytes, true));
        }
    }
    Ok((bytes, false))
}

fn append_bounded_chunk(bytes: &mut Vec<u8>, chunk: &[u8], limit: usize) -> bool {
    let remaining = limit.saturating_sub(bytes.len());
    let retained = chunk.len().min(remaining);
    let Some(retained_chunk) = chunk.get(..retained) else {
        return false;
    };
    bytes.extend_from_slice(retained_chunk);
    retained == chunk.len()
}

fn join_failures(local: Option<String>, remote: String) -> String {
    match local {
        Some(local) => format!("{local}; {remote}"),
        None => remote,
    }
}

async fn synthesize_locally(
    local: &LocalSpeech,
    text: &str,
    voice: Option<&str>,
) -> Result<Vec<u8>, String> {
    let temporary_file = TemporaryAudioFile::new(
        std::env::temp_dir().join(format!("phoenix-tts-{}.wav", uuid::Uuid::new_v4().simple())),
    );
    let mut tts_config = local.tts_config.clone();
    if let Some(voice) = voice.map(str::trim).filter(|voice| !voice.is_empty()) {
        tts_config.voice = voice.to_string();
    }
    let result = match local
        .synthesizer
        .synthesize(text, &temporary_file.path, &tts_config)
        .await
    {
        Ok(()) => read_audio_file_limited(&temporary_file.path, MAX_RESPONSE_BYTES).await,
        Err(error) => Err(error.to_string()),
    };
    result
}

async fn transcribe_locally(local: &LocalSpeech, bytes: &[u8]) -> Result<String, String> {
    let temporary_file = TemporaryAudioFile::new(
        std::env::temp_dir().join(format!("phoenix-stt-{}.wav", uuid::Uuid::new_v4().simple())),
    );
    let result = match tokio::fs::write(&temporary_file.path, bytes).await {
        Ok(()) => local
            .transcriber
            .transcribe(&temporary_file.path, &local.stt_config)
            .await
            .map_err(|error| error.to_string()),
        Err(error) => Err(error.to_string()),
    };
    result
}

async fn read_audio_file_limited(path: &PathBuf, limit: usize) -> Result<Vec<u8>, String> {
    use tokio::io::AsyncReadExt;

    let file = tokio::fs::File::open(path)
        .await
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    let read_limit = u64::try_from(limit.saturating_add(1))
        .map_err(|error| format!("the local audio response limit is invalid: {error}"))?;
    file.take(read_limit)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err("the local speech engine returned too much data".into());
    }
    Ok(bytes)
}

struct TemporaryAudioFile {
    path: PathBuf,
}

impl TemporaryAudioFile {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for TemporaryAudioFile {
    fn drop(&mut self) {
        // Drop also runs when an awaiting caller is cancelled, so cleanup cannot
        // depend on an async remove operation after the engine future returns.
        if let Err(error) = std::fs::remove_file(&self.path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                tracing::debug!(%error, path = %self.path.display(), "could not remove the temporary speech file");
            }
        }
    }
}

pub fn default_speech_path() -> String {
    format!(
        ".phoenix/outputs/speech-{}.wav",
        uuid::Uuid::new_v4().simple()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_voice::{SttConfig, Synthesizer, Transcriber, TtsConfig};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    type TestResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

    #[test]
    fn speech_requests_reuse_the_configured_http_client() -> Result<(), String> {
        let first = client()?;
        let second = client()?;

        assert!(std::ptr::eq(first, second));
        Ok(())
    }

    async fn serve_once(
        status: &str,
        content_type: &str,
        reply: Vec<u8>,
    ) -> TestResult<(
        String,
        Arc<Mutex<Vec<u8>>>,
        tokio::task::JoinHandle<std::io::Result<()>>,
    )> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        let status = status.to_string();
        let content_type = content_type.to_string();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await?;
            let request = read_http_request(&mut socket).await?;
            *sink
                .lock()
                .map_err(|_| std::io::Error::other("request capture mutex was poisoned"))? =
                request;
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await?;
            socket.write_all(&reply).await?;
            socket.shutdown().await?;
            Ok(())
        });
        Ok((format!("http://{address}/audio"), captured, server))
    }

    async fn read_http_request(socket: &mut tokio::net::TcpStream) -> std::io::Result<Vec<u8>> {
        let mut data = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let read = socket.read(&mut buffer).await?;
            if read == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "speech fixture request ended before its body was complete",
                ));
            }
            let request_bytes = buffer.get(..read).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "speech fixture read exceeded its buffer",
                )
            })?;
            data.extend_from_slice(request_bytes);
            if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
                let header_bytes = data.get(..end).ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "speech fixture header end exceeded its request buffer",
                    )
                })?;
                let headers = String::from_utf8_lossy(header_bytes).to_ascii_lowercase();
                let length = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "speech fixture request had no content-length header",
                        )
                    })?
                    .trim()
                    .parse::<usize>()
                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
                let request_end = end
                    .checked_add(4)
                    .and_then(|header_end| header_end.checked_add(length))
                    .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "speech fixture request length overflowed",
                        )
                    })?;
                if data.len() >= request_end {
                    return Ok(data);
                }
            }
        }
    }

    fn config(endpoint: String) -> AudioConfig {
        AudioConfig {
            tts_endpoint: Some(endpoint.clone()),
            stt_endpoint: Some(endpoint),
            ..AudioConfig::default()
        }
    }

    #[test]
    fn the_tts_body_asks_for_wav() {
        let body = tts_body("tts-1", "hello", "alloy");
        assert_eq!(body["model"], "tts-1");
        assert_eq!(body["input"], "hello");
        assert_eq!(body["voice"], "alloy");
        assert_eq!(body["response_format"], "wav");
    }

    #[test]
    fn response_body_accumulation_stops_at_its_limit() {
        let mut bytes = Vec::new();
        assert!(append_bounded_chunk(&mut bytes, b"1234", 5));
        assert!(!append_bounded_chunk(&mut bytes, b"67", 5));
        assert_eq!(bytes, b"12345");
    }

    #[test]
    fn temporary_audio_file_is_removed_when_its_guard_drops() -> Result<(), std::io::Error> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("speech.wav");
        std::fs::write(&path, b"RIFF")?;

        let temporary_file = TemporaryAudioFile::new(path.clone());
        assert!(path.is_file());
        drop(temporary_file);

        assert!(!path.exists());
        Ok(())
    }

    #[tokio::test]
    async fn local_audio_reads_reject_data_over_the_limit() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("oversized.wav");
        std::fs::write(&path, b"123456")?;

        let result = read_audio_file_limited(&path, 5).await;

        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn a_multipart_body_carries_the_file_bytes() {
        let (content_type, body) = multipart_body(
            "b1",
            &[("model", "whisper-1")],
            Some(("file", "a.wav", "audio/wav", b"RIFF")),
        );
        assert!(content_type.contains("boundary=b1"));
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"model\"\r\n\r\nwhisper-1"));
        assert!(text.contains("filename=\"a.wav\""));
        assert!(text.contains("Content-Type: audio/wav"));
        assert!(body.windows(4).any(|window| window == b"RIFF"));
        assert!(text.ends_with("--b1--\r\n"));
    }

    #[test]
    fn an_audio_extension_names_the_media_type() {
        assert_eq!(
            audio_media_type(std::path::Path::new("voice.MP3")),
            Some("audio/mpeg")
        );
        assert_eq!(
            audio_media_type(std::path::Path::new("voice.wav")),
            Some("audio/wav")
        );
        assert_eq!(audio_media_type(std::path::Path::new("voice.txt")), None);
    }

    #[tokio::test]
    async fn a_speech_request_posts_the_text_and_returns_the_audio() -> TestResult<()> {
        let (endpoint, captured, server) =
            serve_once("200 OK", "audio/wav", b"RIFFaudio".to_vec()).await?;
        let bytes = synthesize(&config(endpoint), "say this", None)
            .await
            .map_err(std::io::Error::other)?;
        server.await??;
        assert_eq!(bytes, b"RIFFaudio");
        let request = captured
            .lock()
            .map_err(|_| std::io::Error::other("request capture mutex was poisoned"))?
            .clone();
        let request = String::from_utf8_lossy(&request);
        assert!(request.starts_with("POST /audio"));
        assert!(request.contains("\"input\":\"say this\""));
        assert!(request.contains("\"response_format\":\"wav\""));
        Ok(())
    }

    #[tokio::test]
    async fn a_transcription_request_posts_multipart_and_returns_text() -> TestResult<()> {
        let (endpoint, captured, server) = serve_once(
            "200 OK",
            "application/json",
            br#"{"text":"hello there"}"#.to_vec(),
        )
        .await?;
        let text = transcribe(
            &config(endpoint),
            "note.wav",
            "audio/wav",
            b"RIFFdata",
            Some("en"),
            None,
        )
        .await
        .map_err(std::io::Error::other)?;
        server.await??;
        assert_eq!(text, "hello there");
        let request = captured
            .lock()
            .map_err(|_| std::io::Error::other("request capture mutex was poisoned"))?
            .clone();
        let request_text = String::from_utf8_lossy(&request);
        assert!(request_text.contains("name=\"model\""));
        assert!(request_text.contains("whisper-1"));
        assert!(request_text.contains("filename=\"note.wav\""));
        assert!(request_text.contains("name=\"language\""));
        assert!(request.windows(4).any(|window| window == b"RIFF"));
        Ok(())
    }

    #[tokio::test]
    async fn an_error_response_is_reported_with_its_status() -> TestResult<()> {
        let (endpoint, _, server) = serve_once(
            "401 Unauthorized",
            "application/json",
            br#"{"error":"bad key"}"#.to_vec(),
        )
        .await?;
        let error = synthesize(&config(endpoint), "hello", None)
            .await
            .err()
            .ok_or_else(|| std::io::Error::other("expected speech synthesis to fail"))?;
        server.await??;
        assert!(error.contains("401"));
        assert!(error.contains("bad key"));
        Ok(())
    }

    #[tokio::test]
    async fn a_missing_endpoint_is_refused_before_any_request() -> TestResult<()> {
        let error = synthesize(&AudioConfig::default(), "hello", None)
            .await
            .err()
            .ok_or_else(|| std::io::Error::other("expected missing speech endpoint error"))?;
        assert!(error.contains("no text-to-speech endpoint"));
        let error = transcribe(
            &AudioConfig::default(),
            "a.wav",
            "audio/wav",
            b"x",
            None,
            None,
        )
        .await
        .err()
        .ok_or_else(|| std::io::Error::other("expected missing transcription endpoint error"))?;
        assert!(error.contains("no transcription endpoint"));
        Ok(())
    }

    #[tokio::test]
    async fn an_empty_transcript_is_refused() -> TestResult<()> {
        let (endpoint, _, server) =
            serve_once("200 OK", "application/json", br#"{"text":"  "}"#.to_vec()).await?;
        let error = transcribe(&config(endpoint), "a.wav", "audio/wav", b"x", None, None)
            .await
            .err()
            .ok_or_else(|| std::io::Error::other("expected empty transcript error"))?;
        server.await??;
        assert!(error.contains("empty transcript"));
        Ok(())
    }

    struct FixedTranscriber(&'static str);

    #[async_trait::async_trait]
    impl Transcriber for FixedTranscriber {
        fn name(&self) -> &'static str {
            "fixed"
        }
        async fn transcribe(
            &self,
            _audio: &std::path::Path,
            _config: &SttConfig,
        ) -> Result<String, phoenix_voice::VoiceError> {
            Ok(self.0.to_string())
        }
    }

    struct FailingTranscriber;

    #[async_trait::async_trait]
    impl Transcriber for FailingTranscriber {
        fn name(&self) -> &'static str {
            "failing"
        }
        async fn transcribe(
            &self,
            _audio: &std::path::Path,
            _config: &SttConfig,
        ) -> Result<String, phoenix_voice::VoiceError> {
            Err(phoenix_voice::VoiceError::NotConfigured)
        }
    }

    struct FixedSynthesizer;

    #[async_trait::async_trait]
    impl Synthesizer for FixedSynthesizer {
        fn name(&self) -> &'static str {
            "fixed"
        }
        async fn synthesize(
            &self,
            _text: &str,
            output: &std::path::Path,
            _config: &TtsConfig,
        ) -> Result<(), phoenix_voice::VoiceError> {
            std::fs::write(output, b"RIFFlocal")
                .map_err(|error| phoenix_voice::VoiceError::Io(error.to_string()))
        }
    }

    fn local_speech(transcriber: Arc<dyn Transcriber>) -> LocalSpeech {
        LocalSpeech {
            transcriber,
            stt_config: SttConfig::default(),
            synthesizer: Arc::new(FixedSynthesizer),
            tts_config: TtsConfig::default(),
        }
    }

    #[tokio::test]
    async fn the_local_transcriber_precedes_the_remote_one() -> TestResult<()> {
        let config = AudioConfig {
            local: Some(local_speech(Arc::new(FixedTranscriber("local text")))),
            ..AudioConfig::default()
        };
        let text = transcribe(&config, "a.wav", "audio/wav", b"RIFFdata", None, None)
            .await
            .map_err(std::io::Error::other)?;
        assert_eq!(text, "local text");
        Ok(())
    }

    #[tokio::test]
    async fn a_failing_local_transcriber_falls_through_to_the_remote() -> TestResult<()> {
        let (endpoint, _, server) = serve_once(
            "200 OK",
            "application/json",
            br#"{"text":"remote text"}"#.to_vec(),
        )
        .await?;
        let mut config = config(endpoint);
        config.local = Some(local_speech(Arc::new(FailingTranscriber)));
        let text = transcribe(&config, "a.wav", "audio/wav", b"RIFFdata", None, None)
            .await
            .map_err(std::io::Error::other)?;
        server.await??;
        assert_eq!(text, "remote text");
        Ok(())
    }

    #[tokio::test]
    async fn the_local_synthesizer_serves_with_no_endpoint() -> TestResult<()> {
        let config = AudioConfig {
            local: Some(local_speech(Arc::new(FixedTranscriber("unused")))),
            ..AudioConfig::default()
        };
        let bytes = synthesize(&config, "hello", None)
            .await
            .map_err(std::io::Error::other)?;
        assert_eq!(bytes, b"RIFFlocal");
        Ok(())
    }

    #[tokio::test]
    async fn a_non_wav_upload_skips_the_local_engine_and_reports_the_format() -> TestResult<()> {
        let config = AudioConfig {
            local: Some(local_speech(Arc::new(FixedTranscriber("local")))),
            ..AudioConfig::default()
        };
        let error = transcribe(&config, "a.webm", "audio/webm", b"data", None, None)
            .await
            .err()
            .ok_or_else(|| std::io::Error::other("expected unsupported audio format error"))?;
        assert!(error.contains("WAV"), "{error}");
        assert!(error.contains("no transcription endpoint"), "{error}");
        Ok(())
    }

    #[tokio::test]
    async fn a_local_transcript_reports_its_engine_and_tier(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let config = AudioConfig {
            local: Some(local_speech(Arc::new(FixedTranscriber("local text")))),
            ..AudioConfig::default()
        };
        let served = transcribe_with_report(&config, "a.wav", "audio/wav", b"RIFFdata", None, None)
            .await
            .map_err(std::io::Error::other)?;
        assert_eq!(served.text, "local text");
        assert_eq!(served.engine, "fixed");
        assert_eq!(served.tier, LOCAL_TIER);
        Ok(())
    }

    #[tokio::test]
    async fn a_remote_transcript_reports_the_configured_provider() -> TestResult<()> {
        let (endpoint, _, server) = serve_once(
            "200 OK",
            "application/json",
            br#"{"text":"remote text"}"#.to_vec(),
        )
        .await?;
        let served = transcribe_with_report(
            &config(endpoint),
            "a.wav",
            "audio/wav",
            b"RIFFdata",
            None,
            None,
        )
        .await
        .map_err(std::io::Error::other)?;
        server.await??;
        assert_eq!(served.text, "remote text");
        assert_eq!(served.engine, REMOTE_ENGINE);
        assert_eq!(served.tier, REMOTE_TIER);
        Ok(())
    }

    #[tokio::test]
    async fn a_local_synthesis_reports_its_engine_and_tier(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let config = AudioConfig {
            local: Some(local_speech(Arc::new(FixedTranscriber("unused")))),
            ..AudioConfig::default()
        };
        let served = synthesize_with_report(&config, "hello", None)
            .await
            .map_err(std::io::Error::other)?;
        assert_eq!(served.bytes, b"RIFFlocal");
        assert_eq!(served.engine, "fixed");
        assert_eq!(served.tier, LOCAL_TIER);
        Ok(())
    }

    #[tokio::test]
    async fn a_remote_synthesis_reports_the_configured_provider() -> TestResult<()> {
        let (endpoint, _, server) =
            serve_once("200 OK", "audio/wav", b"RIFFaudio".to_vec()).await?;
        let served = synthesize_with_report(&config(endpoint), "say this", None)
            .await
            .map_err(std::io::Error::other)?;
        server.await??;
        assert_eq!(served.bytes, b"RIFFaudio");
        assert_eq!(served.engine, REMOTE_ENGINE);
        assert_eq!(served.tier, REMOTE_TIER);
        Ok(())
    }
}

//! Pure command-template helpers for CLI-backed TTS providers.

use async_trait::async_trait;

use crate::{AudioClip, SpeechError, SpeechProvider, SttRequest, Transcript, TtsRequest};

/// Expands a whitespace-separated command template.
///
/// Supported placeholders are `{text}`, `{voice}` and `{output}`. `{output}`
/// is read from `request.provider_options["output"]`. Unknown, empty, unclosed
/// or unbalanced placeholders are rejected with [`SpeechError::InvalidRequest`].
///
/// # Errors
///
/// Returns [`SpeechError::InvalidRequest`] when the template is empty or has an
/// unknown, empty, unclosed or unbalanced placeholder.
pub fn build_command(template: &str, request: &TtsRequest) -> Result<Vec<String>, SpeechError> {
    if template.trim().is_empty() {
        return Err(SpeechError::InvalidRequest(
            "command template is empty".into(),
        ));
    }

    let output = request
        .provider_options
        .get("output")
        .and_then(|value| value.as_str());

    let mut argv = Vec::new();
    for token in template.split_whitespace() {
        argv.push(expand_token(token, request, output)?);
    }
    Ok(argv)
}

fn expand_token(
    token: &str,
    request: &TtsRequest,
    output: Option<&str>,
) -> Result<String, SpeechError> {
    let mut expanded = String::with_capacity(token.len());
    let mut rest = token;

    loop {
        let Some(open) = rest.find('{') else {
            if rest.contains('}') {
                return Err(unbalanced(token));
            }
            expanded.push_str(rest);
            break;
        };

        let before = &rest[..open];
        if before.contains('}') {
            return Err(unbalanced(token));
        }
        expanded.push_str(before);

        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            return Err(SpeechError::InvalidRequest(format!(
                "unclosed placeholder in `{token}`"
            )));
        };
        let name = &after_open[..close];
        let value = match name {
            "text" => request.text.as_str(),
            "voice" => request.voice.as_deref().ok_or_else(|| {
                SpeechError::InvalidRequest(
                    "template uses {voice} but the request has no voice".into(),
                )
            })?,
            "output" => output.ok_or_else(|| {
                SpeechError::InvalidRequest(
                    "template uses {output} but provider_options.output is missing".into(),
                )
            })?,
            "" => {
                return Err(SpeechError::InvalidRequest(format!(
                    "empty placeholder in `{token}`"
                )))
            }
            other => {
                return Err(SpeechError::InvalidRequest(format!(
                    "unknown placeholder `{{{other}}}`"
                )))
            }
        };
        expanded.push_str(value);
        rest = &after_open[close + 1..];
    }

    Ok(expanded)
}

fn unbalanced(token: &str) -> SpeechError {
    SpeechError::InvalidRequest(format!("unbalanced `}}` in `{token}`"))
}

/// TTS provider configured with a command template.
///
/// This slice only exposes pure command construction and output parsing. It
/// never spawns a process, so [`SpeechProvider::synthesize`] and
/// [`SpeechProvider::transcribe`] return [`SpeechError::Unsupported`] until the
/// execution slice lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTtsProvider {
    template: String,
}

impl CommandTtsProvider {
    pub const ID: &'static str = "command-tts";

    pub fn new(template: impl Into<String>) -> Self {
        Self {
            template: template.into(),
        }
    }

    #[must_use]
    pub fn template(&self) -> &str {
        &self.template
    }

    /// # Errors
    ///
    /// Returns [`SpeechError::InvalidRequest`] when the template cannot be
    /// expanded for `request`.
    pub fn build_command(&self, request: &TtsRequest) -> Result<Vec<String>, SpeechError> {
        build_command(&self.template, request)
    }
}

#[async_trait]
impl SpeechProvider for CommandTtsProvider {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn supports_tts(&self) -> bool {
        true
    }

    fn supports_stt(&self) -> bool {
        false
    }

    async fn synthesize(&self, _request: TtsRequest) -> Result<AudioClip, SpeechError> {
        Err(SpeechError::Unsupported)
    }

    async fn transcribe(&self, _request: SttRequest) -> Result<Transcript, SpeechError> {
        Err(SpeechError::Unsupported)
    }
}

/// Maps a file extension (or path) to the MIME type of its audio container.
#[must_use]
pub fn parse_audio_output(path_ext: &str) -> Option<&'static str> {
    let ext = path_ext
        .rsplit('.')
        .next()
        .unwrap_or(path_ext)
        .trim()
        .to_ascii_lowercase();
    match ext.as_str() {
        "wav" => Some("audio/wav"),
        "mp3" => Some("audio/mpeg"),
        "ogg" => Some("audio/ogg"),
        "opus" => Some("audio/opus"),
        "flac" => Some("audio/flac"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str, voice: Option<&str>, output: Option<&str>) -> TtsRequest {
        let provider_options = match output {
            Some(path) => serde_json::json!({ "output": path }),
            None => serde_json::json!({}),
        };
        TtsRequest {
            text: text.to_string(),
            voice: voice.map(str::to_string),
            provider_options,
        }
    }

    fn argv(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn build_command_expands_all_placeholders() {
        let request = request("hello world", Some("en-US-Aria"), Some("out.mp3"));
        let command = build_command(
            "edge-tts --text {text} --voice {voice} --write-media {output}",
            &request,
        )
        .unwrap();
        assert_eq!(
            command,
            argv(&[
                "edge-tts",
                "--text",
                "hello world",
                "--voice",
                "en-US-Aria",
                "--write-media",
                "out.mp3",
            ])
        );
    }

    #[test]
    fn build_command_expands_placeholder_inside_token() {
        let request = request("hello world", None, None);
        let command = build_command("say --text={text}", &request).unwrap();
        assert_eq!(command, argv(&["say", "--text=hello world"]));
    }

    #[test]
    fn build_command_expands_repeated_placeholders() {
        let request = request("hi", None, None);
        let command = build_command("{text}-{text}", &request).unwrap();
        assert_eq!(command, argv(&["hi-hi"]));
    }

    #[test]
    fn build_command_rejects_unknown_placeholder() {
        let request = request("hi", None, None);
        let error = build_command("say {beep}", &request).unwrap_err();
        assert!(
            matches!(error, SpeechError::InvalidRequest(message) if message.contains("unknown placeholder"))
        );
    }

    #[test]
    fn build_command_rejects_empty_placeholder() {
        let request = request("hi", None, None);
        let error = build_command("say {}", &request).unwrap_err();
        assert!(
            matches!(error, SpeechError::InvalidRequest(message) if message.contains("empty placeholder"))
        );
    }

    #[test]
    fn build_command_rejects_unclosed_placeholder() {
        let request = request("hi", None, None);
        let error = build_command("say {text", &request).unwrap_err();
        assert!(
            matches!(error, SpeechError::InvalidRequest(message) if message.contains("unclosed placeholder"))
        );
    }

    #[test]
    fn build_command_rejects_stray_closing_brace() {
        let request = request("hi", None, None);
        let error = build_command("say }", &request).unwrap_err();
        assert!(
            matches!(error, SpeechError::InvalidRequest(message) if message.contains("unbalanced"))
        );
    }

    #[test]
    fn build_command_rejects_missing_voice() {
        let request = request("hi", None, None);
        let error = build_command("say --voice {voice}", &request).unwrap_err();
        assert!(
            matches!(error, SpeechError::InvalidRequest(message) if message.contains("no voice"))
        );
    }

    #[test]
    fn build_command_rejects_missing_output() {
        let request = request("hi", None, None);
        let error = build_command("say --write-media {output}", &request).unwrap_err();
        assert!(
            matches!(error, SpeechError::InvalidRequest(message) if message.contains("provider_options.output"))
        );
    }

    #[test]
    fn build_command_rejects_empty_template() {
        let request = request("hi", None, None);
        assert!(matches!(
            build_command("   ", &request),
            Err(SpeechError::InvalidRequest(_))
        ));
    }

    #[test]
    fn command_provider_exposes_template_and_capabilities() {
        let provider = CommandTtsProvider::new("edge-tts --text {text}");
        assert_eq!(provider.id(), CommandTtsProvider::ID);
        assert!(provider.supports_tts());
        assert!(!provider.supports_stt());
        assert_eq!(provider.template(), "edge-tts --text {text}");
        assert_eq!(
            provider.build_command(&request("hi", None, None)).unwrap(),
            argv(&["edge-tts", "--text", "hi"])
        );
    }

    #[test]
    fn parse_audio_output_maps_supported_extensions() {
        for (ext, mime) in [
            ("wav", "audio/wav"),
            ("mp3", "audio/mpeg"),
            ("ogg", "audio/ogg"),
            ("opus", "audio/opus"),
            ("flac", "audio/flac"),
        ] {
            assert_eq!(parse_audio_output(ext), Some(mime));
        }
    }

    #[test]
    fn parse_audio_output_accepts_case_dot_and_path() {
        assert_eq!(parse_audio_output("MP3"), Some("audio/mpeg"));
        assert_eq!(parse_audio_output(".WAV"), Some("audio/wav"));
        assert_eq!(parse_audio_output("dir/out.ogg"), Some("audio/ogg"));
        assert_eq!(parse_audio_output("out.opus"), Some("audio/opus"));
        assert_eq!(parse_audio_output("x.flac"), Some("audio/flac"));
    }

    #[test]
    fn parse_audio_output_rejects_unknown() {
        assert_eq!(parse_audio_output("m4a"), None);
        assert_eq!(parse_audio_output(""), None);
        assert_eq!(parse_audio_output("out"), None);
        assert_eq!(parse_audio_output("archive.tar.gz"), None);
    }
}

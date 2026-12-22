//! Voice-mode parsing and wake-word matching.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::SpeechError;

/// How the voice pipeline is composed for a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VoiceMode {
    /// One provider chain handles capture and playback.
    Chained,
    /// Low-latency conversational loop.
    GptLive,
    /// Voice input and output are disabled.
    Off,
}

impl VoiceMode {
    pub const ALL: [Self; 3] = [Self::Chained, Self::GptLive, Self::Off];

    /// Parses a mode string, ignoring surrounding whitespace and case.
    ///
    /// # Errors
    ///
    /// Returns a [`SpeechError::InvalidRequest`] when the mode is unknown.
    pub fn parse(value: &str) -> Result<Self, SpeechError> {
        let normalized = value.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "chained" => Ok(Self::Chained),
            "gpt-live" => Ok(Self::GptLive),
            "off" => Ok(Self::Off),
            other => Err(SpeechError::InvalidRequest(format!(
                "unknown voice mode `{other}`"
            ))),
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chained => "chained",
            Self::GptLive => "gpt-live",
            Self::Off => "off",
        }
    }
}

impl fmt::Display for VoiceMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for VoiceMode {
    type Err = SpeechError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

/// Returns true when `phrase` appears in `transcript` as whole words,
/// case-insensitively and ignoring punctuation.
#[must_use]
pub fn wake_word_matches(phrase: &str, transcript: &str) -> bool {
    let phrase_words = wake_words(phrase);
    if phrase_words.is_empty() {
        return false;
    }

    let transcript_words = wake_words(transcript);
    if phrase_words.len() > transcript_words.len() {
        return false;
    }

    transcript_words
        .windows(phrase_words.len())
        .any(|window| window == phrase_words.as_slice())
}

fn wake_words(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_modes() {
        assert_eq!(VoiceMode::parse("chained").unwrap(), VoiceMode::Chained);
        assert_eq!(VoiceMode::parse("gpt-live").unwrap(), VoiceMode::GptLive);
        assert_eq!(VoiceMode::parse("off").unwrap(), VoiceMode::Off);
    }

    #[test]
    fn display_roundtrips_every_mode() {
        for mode in VoiceMode::ALL {
            assert_eq!(VoiceMode::parse(&mode.to_string()).unwrap(), mode);
        }
    }

    #[test]
    fn parse_trims_and_ignores_case() {
        assert_eq!(
            VoiceMode::parse("  GPT-Live  ").unwrap(),
            VoiceMode::GptLive
        );
        assert_eq!(VoiceMode::parse("OFF").unwrap(), VoiceMode::Off);
    }

    #[test]
    fn parse_rejects_unknown_mode() {
        let error = VoiceMode::parse("always-on").unwrap_err();
        assert!(
            matches!(error, SpeechError::InvalidRequest(message) if message.contains("always-on"))
        );
        assert!(VoiceMode::parse("").is_err());
    }

    #[test]
    fn from_str_uses_parse() {
        assert_eq!("chained".parse::<VoiceMode>().unwrap(), VoiceMode::Chained);
        assert!("nope".parse::<VoiceMode>().is_err());
    }

    #[test]
    fn serde_uses_kebab_case() {
        assert_eq!(
            serde_json::to_string(&VoiceMode::GptLive).unwrap(),
            "\"gpt-live\""
        );
        let mode: VoiceMode = serde_json::from_str("\"off\"").unwrap();
        assert_eq!(mode, VoiceMode::Off);
    }

    #[test]
    fn wake_word_matches_exact_phrase() {
        assert!(wake_word_matches("hey phoenix", "hey phoenix"));
    }

    #[test]
    fn wake_word_is_case_insensitive() {
        assert!(wake_word_matches("Hey Phoenix", "HEY PHOENIX"));
        assert!(wake_word_matches("hey phoenix", "Hey Phoenix"));
    }

    #[test]
    fn wake_word_ignores_punctuation() {
        assert!(wake_word_matches("hey, phoenix!", "Well, hey... Phoenix?"));
        assert!(wake_word_matches("hey phoenix", "hey, phoenix"));
    }

    #[test]
    fn wake_word_requires_word_boundaries() {
        assert!(!wake_word_matches("hey", "they said hello"));
        assert!(!wake_word_matches("phoenix", "phoenixes are real"));
        assert!(!wake_word_matches("hey", "heyo"));
        assert!(wake_word_matches("hey", "well hey there"));
    }

    #[test]
    fn wake_word_matches_multi_word_phrase_across_punctuation() {
        assert!(wake_word_matches("hey phoenix", "okay: hey --- phoenix!"));
    }

    #[test]
    fn wake_word_does_not_match_partial_phrase() {
        assert!(!wake_word_matches("hey phoenix", "hey there phoenix"));
        assert!(!wake_word_matches("hey phoenix", "phoenix hey"));
    }

    #[test]
    fn wake_word_rejects_empty_inputs() {
        assert!(!wake_word_matches("", "hey phoenix"));
        assert!(!wake_word_matches("   ", "hey phoenix"));
        assert!(!wake_word_matches("hey phoenix", ""));
        assert!(!wake_word_matches("hey phoenix", "!!!"));
    }

    #[test]
    fn wake_word_rejects_phrase_longer_than_transcript() {
        assert!(!wake_word_matches("hey phoenix now", "hey phoenix"));
    }

    #[test]
    fn wake_word_handles_unicode_words() {
        assert!(wake_word_matches("HÉY PHÉNIX", "héy phénix"));
    }
}

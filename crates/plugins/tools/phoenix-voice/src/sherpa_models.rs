//! Resolution of the operator-supplied sherpa-onnx model files.
//!
//! Nothing is embedded and nothing is downloaded at runtime: every path comes
//! from `tools.speech_models_dir` plus the documented layout (`stt/`, `tts/`,
//! `vad/`), and a missing required file fails closed with the exact path in
//! the error. The engine constructors consume these resolved paths.

use std::path::{Path, PathBuf};

use crate::VoiceError;

/// Sub-directory of the models dir holding the streaming/offline STT models.
pub const STT_DIR: &str = "stt";
/// Sub-directory of the models dir holding the TTS model and its voices.
pub const TTS_DIR: &str = "tts";
/// Sub-directory of the models dir holding the VAD model.
pub const VAD_DIR: &str = "vad";
/// File name of the Silero VAD ONNX model.
pub const VAD_MODEL: &str = "silero_vad.onnx";
/// File name of the English word-to-phoneme lexicon some TTS models ship.
pub const LEXICON_FILE: &str = "lexicon-us-en.txt";

/// Transducer files for one STT model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SttModelFiles {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: PathBuf,
    pub tokens: PathBuf,
}

/// TTS files: `voices` present selects a Kokoro-style multi-voice model,
/// absent selects a VITS single-voice model. `lexicon` is the model's
/// word-to-phoneme mapping, required by models that ship one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtsModelFiles {
    pub model: PathBuf,
    pub tokens: PathBuf,
    pub voices: Option<PathBuf>,
    pub lexicon: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
}

/// Everything that resolved. VAD is optional and only used when present.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeechModelFiles {
    pub stt: Option<SttModelFiles>,
    pub tts: Option<TtsModelFiles>,
    pub vad: Option<PathBuf>,
}

fn require(path: PathBuf) -> Result<PathBuf, VoiceError> {
    if path.is_file() {
        Ok(path)
    } else {
        Err(VoiceError::ModelMissing {
            path: path.display().to_string(),
        })
    }
}

fn optional(path: PathBuf) -> Option<PathBuf> {
    path.is_file().then_some(path)
}

/// Resolve the files for the requested engines under `models_dir`.
///
/// An empty directory is `NotConfigured`; each missing required file is
/// `ModelMissing` naming the path (and therefore the engine sub-directory).
///
/// # Errors
///
/// Returns [`VoiceError::NotConfigured`] when `models_dir` is empty, and
/// [`VoiceError::ModelMissing`] naming the first missing required model file.
pub fn resolve_speech_models(
    models_dir: &Path,
    want_stt: bool,
    want_tts: bool,
) -> Result<SpeechModelFiles, VoiceError> {
    if models_dir.as_os_str().is_empty() {
        return Err(VoiceError::NotConfigured);
    }
    let stt = if want_stt {
        let dir = models_dir.join(STT_DIR);
        Some(SttModelFiles {
            encoder: require(dir.join("encoder.onnx"))?,
            decoder: require(dir.join("decoder.onnx"))?,
            joiner: require(dir.join("joiner.onnx"))?,
            tokens: require(dir.join("tokens.txt"))?,
        })
    } else {
        None
    };
    let tts = if want_tts {
        let dir = models_dir.join(TTS_DIR);
        Some(TtsModelFiles {
            model: require(dir.join("model.onnx"))?,
            tokens: require(dir.join("tokens.txt"))?,
            voices: optional(dir.join("voices.bin")),
            lexicon: optional(dir.join(LEXICON_FILE)),
            data_dir: optional(dir.join("espeak-ng-data")),
        })
    } else {
        None
    };
    Ok(SpeechModelFiles {
        stt,
        tts,
        vad: optional(models_dir.join(VAD_DIR).join(VAD_MODEL)),
    })
}

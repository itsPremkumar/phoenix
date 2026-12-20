//! Real-model integration: runs only when `PHOENIX_SPEECH_MODELS_DIR` points
//! at the layout installed by `powershell/speech/Install-LocalSpeechModels.ps1`.
//! Without models it prints `UNRUN` and returns; it is never counted as passed.

use std::path::Path;

use phoenix_voice::sherpa_models::resolve_speech_models;
use phoenix_voice::sherpa_stt::SherpaTranscriber;
use phoenix_voice::sherpa_tts::SherpaSynthesizer;
use phoenix_voice::{SttConfig, SttEngine, Synthesizer, Transcriber, TtsConfig, TtsEngine};

#[test]
fn speaks_and_understands_its_own_audio() {
    let Ok(root) = std::env::var("PHOENIX_SPEECH_MODELS_DIR") else {
        eprintln!("UNRUN: PHOENIX_SPEECH_MODELS_DIR is not set");
        return;
    };
    let models = resolve_speech_models(Path::new(&root), true, true).expect("models resolve");
    let synthesizer =
        SherpaSynthesizer::new(models.tts.as_ref().expect("tts files"), 2).expect("tts engine");
    let transcriber =
        SherpaTranscriber::new(models.stt.as_ref().expect("stt files"), 2).expect("stt engine");

    let output = std::env::temp_dir().join(format!(
        "phoenix-real-speech-{}.wav",
        std::process::id()
    ));
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");

    let tts_config = TtsConfig {
        engine: TtsEngine::Sherpa,
        voice: "0".into(),
        ..TtsConfig::default()
    };
    runtime
        .block_on(synthesizer.synthesize(
            "Hello, this is Phoenix speaking.",
            &output,
            &tts_config,
        ))
        .expect("synthesize");
    let bytes = std::fs::metadata(&output).expect("written audio").len();
    assert!(
        bytes > 1000,
        "a spoken sentence must produce real audio, got {bytes} bytes"
    );

    let stt_config = SttConfig {
        engine: SttEngine::Sherpa,
        model: "zipformer".into(),
        ..SttConfig::default()
    };
    let text = runtime
        .block_on(transcriber.transcribe(&output, &stt_config))
        .expect("transcribe");
    eprintln!("transcript: {text}");
    assert!(
        !text.trim().is_empty(),
        "the recognizer must hear the synthesized speech"
    );

    if let Err(error) = std::fs::remove_file(&output) {
        eprintln!("could not remove {}: {error}", output.display());
    }
}

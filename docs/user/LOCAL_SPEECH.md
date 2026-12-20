# Local speech (free, offline TTS + STT + VAD)

Phoenix can speak and listen entirely on your machine with no API key and no
cloud cost, using [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) models.
Everything is opt-in: with no models and no configuration, Phoenix stays
text-only and says so in the voice capability report.

## 1. Install the models

From the repository root:

```powershell
$models = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\speech\Install-LocalSpeechModels.ps1
```

This downloads the small free models into `%LOCALAPPDATA%\phoenix\models\speech`
(or `$env:PHOENIX_SPEECH_MODELS_DIR` when set) in this layout:

```
speech/
  stt/  encoder.onnx  decoder.onnx  joiner.onnx  tokens.txt
  tts/  model.onnx    tokens.txt    espeak-ng-data/
  vad/  silero_vad.onnx
```

Models are never stored in the repository and are never downloaded at runtime.

## 2. Build the native library once

```powershell
$env:SHERPA_ONNX_LIB_DIR = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\speech\Get-SherpaNativeLib.ps1
```

The pinned archive is checksum-verified before use.

## 3. Configure Phoenix

`phoenix.toml` is operator-owned, so apply this patch yourself (it is the only
place these fields live):

```toml
[tools]
speech_local = true
speech_models_dir = "C:/Users/<you>/AppData/Local/phoenix/models/speech"
speech_threads = 4
```

Then restart the server. The capability report (`GET /api/multimodal/capabilities`)
shows the local engine as `available` only when the models actually loaded; a
missing file is named in the detail and the request is refused with a typed
error instead of falling back silently.

## 4. Verify

Without models (reports UNRUN, not a pass):

```powershell
cargo test -p phoenix-voice --test real_models --locked -j 1
```

With models (speaks a sentence, transcribes it back, asserts both):

```powershell
$env:PHOENIX_SPEECH_MODELS_DIR = "$env:LOCALAPPDATA\phoenix\models\speech"
cargo test -p phoenix-voice --test real_models --locked -j 1
```

## What runs where

- STT/TTS/VAD inference: `phoenix-voice` plugin (`sherpa_*` modules).
- Audio chain (local first, then HTTP providers): `phoenix-multimodal`.
- Voice socket, capability rows, TTS/STT routes: `phoenix-api`.
- Model/voice names and defaults: `config/catalogs/voice_models.json`.
- Settings: `phoenix-config` (`tools.speech_*`).

Licenses: sherpa-onnx and the Rust crate are Apache-2.0; the recommended models
are Apache-2.0/MIT.

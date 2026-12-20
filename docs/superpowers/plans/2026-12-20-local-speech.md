# Local-first free TTS + STT + VAD Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add completely free, local, CPU-only TTS, STT and VAD to Phoenix through the official `sherpa-onnx` 2.0.4 Rust crate, wired from `phoenix-voice` through the API to the existing frontend voice UI, with tests at every layer.

**Architecture:** Inference lives in the `phoenix-voice` plugin (new `sherpa_*` modules behind the existing `Transcriber`/`Synthesizer` traits). `phoenix-multimodal::audio` composes the local engine first in its fallback chain, `phoenix-api` reports honest capabilities over the existing voice socket and routes, `phoenix-config` owns every setting, and the existing `VoiceSession` frontend consumes the new capability fields. Model files are operator-supplied and resolved through typed config; nothing is embedded and nothing downloads at runtime.

**Tech Stack:** Rust (pinned 1.100.1), `sherpa-onnx` 2.0.4 (Apache-2.0, static ONNX Runtime), `sherpa-onnx-sys` FFI (never imported by Phoenix crates), Tokio, Axum, React 19 + TypeScript, Vitest/Testing Library, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-20-local-speech-design.md`

## Global Constraints

- `sherpa-onnx = "=2.0.4"` exactly; no other inference crate for this feature.
- Phoenix crates keep `#![forbid(unsafe_code)]`; FFI stays inside `sherpa-onnx-sys`.
- No embedded database, no `mem://`, no in-memory datastore; SurrealDB stays external.
- Model files are never committed and never downloaded at runtime; tests without models must report the case as unrun, never passed.
- Every setting lives in `phoenix-config` (typed) with defaults in `config/defaults/service.toml`; model/voice names live in `config/catalogs/voice_models.json`.
- Nothing speech-related is hardcoded: no model paths, voices, thread counts, thresholds, sample rates or endpoints in Rust. Engine, model and voice selection are data-driven from config + catalog; any genuinely stable domain constant is a named `const` in one owning module with a documented reason.
- `phoenix.toml`, `.env` and `operator.toml` are read-only to tooling; propose patches only.
- No lint suppression, no `unwrap`/`expect`/`panic!` in production paths, no weakened tests.
- Cargo gates run one at a time with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`; frontend gates use `bun run` scripts from `frontend/package.json`.
- Commits happen only after the user authorizes them; each task ends with a verified checkpoint either way.
- An empty STT/TTS model name, missing model file, or unsupported platform is a typed error, never a silent fallback to a cloud provider.

## Review Focus

These are the inputs and conditions the spec implies but no happy-path test exercises. Each is pinned to a task's tests below.

1. A valid WAV containing silence or noise only → STT returns an empty transcript or typed error, never a hang or panic (Task 5, 8).
2. Whitespace-only or over-limit TTS text → refused with `TextTooLong`/`MissingModel`-style typed errors before any model call (Task 6, 8).
3. Model directory present but one required file missing or corrupt → actionable `ModelMissing`/`EngineInit` error naming the path, no crash (Task 3, 4).
4. Concurrent realtime sessions sharing one recognizer/TTS handle → per-stream state only, no shared mutable stream; the handles are `Send + Sync` (Task 5, 7).
5. Browser without Web Audio or with mic permission denied → honest UI error state, session tears down, no stuck "listening" (Task 12).

---

### Task 1: Workspace dependency and reproducible native library

**Files:**
- Modify: `Cargo.toml` (workspace `[workspace.dependencies]`, add `sherpa-onnx = "=2.0.4"`)
- Modify: `crates/plugins/tools/phoenix-voice/Cargo.toml` (`sherpa-onnx.workspace = true`)
- Create: `powershell/speech/Get-SherpaNativeLib.ps1`
- Modify: `docs/development/TESTING.md` (build env note)

**Interfaces:**
- Produces: `sherpa_onnx` available to `phoenix-voice`; env `SHERPA_ONNX_ARCHIVE_DIR` pointing at the pinned static-lib archive so builds are offline-reproducible.

- [ ] **Step 1: Pin the dependency and confirm the crate resolves**

Add `sherpa-onnx = "=2.0.4"` to workspace dependencies and `sherpa-onnx.workspace = true` to `phoenix-voice`. Run:

```
$env:CARGO_TARGET_DIR = "C:\phx-t"; cargo tree -p phoenix-voice -i sherpa-onnx --locked -j 1
```
Expected: one `sherpa-onnx v2.0.4` line. A lockfile error means the lock must be regenerated offline; keep only the `phoenix-voice` entry when unrelated pending manifest changes would otherwise be absorbed (check `git diff Cargo.lock` before keeping it).

- [ ] **Step 2: Write the pinned-archive script**

`Get-SherpaNativeLib.ps1` downloads `sherpa-onnx-v2.0.4-win-x64-static-MT-Release-lib.tar.bz2` (and the matching linux/osx archive by `$IsLinux`/`$IsMacOS`) from the pinned `v2.0.4` GitHub release into `$env:LOCALAPPDATA\phoenix\sherpa\v2.0.4\`, verifies the SHA-256 against the value recorded in the script from the release's `checksum.txt`, and prints `SHERPA_ONNX_ARCHIVE_DIR=<dir>`. It never extracts into the repo.

- [ ] **Step 3: Verify the build on this host**

Run the script, then:

```
$env:SHERPA_ONNX_ARCHIVE_DIR = "<printed dir>"; $env:CARGO_TARGET_DIR = "C:\phx-t"; cargo check -p phoenix-voice --locked -j 1
```
Expected: exit 0. Record the wall time in the task notes; a toolchain/MSRV error here is a blocker to report, not to work around.

- [ ] **Step 4: Gate**

```
$env:CARGO_TARGET_DIR = "C:\phx-t"; cargo clippy -p phoenix-voice --all-targets --locked -j 1 -- -D warnings
```
Expected: exit 0.

- [ ] **Step 5: Checkpoint**

Record the archive URL, checksum and build time in `docs/development/TESTING.md`. Commit only when authorized: `git add Cargo.toml Cargo.lock crates/plugins/tools/phoenix-voice/Cargo.toml powershell/speech/Get-SherpaNativeLib.ps1 docs/development/TESTING.md` → `git commit -m "build: add sherpa-onnx 2.0.4 with pinned native lib"`.

---

### Task 2: Typed speech configuration

**Files:**
- Modify: `crates/kernel/phoenix-config/src/lib.rs` (`ToolsConfig`, near the `tts_*`/`stt_*` fields)
- Modify: `config/defaults/service.toml`
- Modify: `config/catalogs/voice_models.json`
- Test: the existing `phoenix-config` unit test module

**Interfaces:**
- Produces:
```rust
pub struct ToolsConfig {
    // existing tts_*/stt_* fields stay
    #[serde(default)] pub speech_local: bool,
    #[serde(default)] pub speech_models_dir: Option<String>,
    #[serde(default)] pub speech_threads: Option<i32>,
}
```
- Also produces catalog keys `stt_models.sherpa`, `tts_models.sherpa`, `tts_voices.sherpa` in `voice_models.json`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn local_speech_defaults_are_off_and_parsed_from_toml() {
    let config: ToolsConfig = toml::from_str("").expect("defaults");
    assert!(!config.speech_local);
    assert_eq!(config.speech_models_dir, None);
    let config: ToolsConfig = toml::from_str(
        "speech_local = true\nspeech_models_dir = \"C:/models/speech\"\nspeech_threads = 2\n",
    ).expect("parse");
    assert!(config.speech_local);
    assert_eq!(config.speech_models_dir.as_deref(), Some("C:/models/speech"));
    assert_eq!(config.speech_threads, Some(2));
}
```

- [ ] **Step 2: Run it to verify it fails**

`$env:CARGO_TARGET_DIR = "C:\phx-t"; cargo test -p phoenix-config local_speech_defaults --locked -j 1`
Expected: FAIL to compile (no field `speech_local`).

- [ ] **Step 3: Implement the fields and defaults**

Add the three fields with the exact attributes above, update every hand-written `ToolsConfig { .. }` literal in the crate (compiler-driven), add commented defaults to `config/defaults/service.toml`, and add the three `sherpa` catalog entries.

- [ ] **Step 4: Verify**

`$env:CARGO_TARGET_DIR = "C:\phx-t"; cargo test -p phoenix-config --locked -j 1`
Expected: PASS, including the new test.

- [ ] **Step 5: Checkpoint**

`cargo clippy -p phoenix-config --all-targets --locked -j 1 -- -D warnings` must exit 0. Commit only when authorized.

---

### Task 3: Model resolution with fail-closed errors

**Files:**
- Create: `crates/plugins/tools/phoenix-voice/src/sherpa_models.rs`
- Modify: `crates/plugins/tools/phoenix-voice/src/lib.rs` (`pub mod sherpa_models;`, new `VoiceError` variants)

**Interfaces:**
- Consumes: `ToolsConfig.speech_models_dir`, the voice catalog (Task 2).
- Produces:
```rust
pub struct SttModelFiles { pub encoder: PathBuf, pub decoder: PathBuf, pub joiner: PathBuf, pub tokens: PathBuf }
pub struct TtsModelFiles { pub model: PathBuf, pub voices: PathBuf, pub tokens: PathBuf, pub data_dir: Option<PathBuf> }
pub struct SpeechModelFiles { pub stt: Option<SttModelFiles>, pub tts: Option<TtsModelFiles>, pub vad: Option<PathBuf> }

pub fn resolve_speech_models(
    models_dir: &Path,
    want_stt: bool,
    want_tts: bool,
) -> Result<SpeechModelFiles, VoiceError>;
```
- Layout: `<models_dir>/stt/{encoder,decoder,joiner}.onnx` + `tokens.txt`, `<models_dir>/tts/{model.onnx,voices.bin,tokens.txt}` + optional `espeak-ng-data/`, `<models_dir>/vad/silero_vad.onnx` (documented in Task 13).

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn a_missing_model_file_is_named_in_the_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let error = resolve_speech_models(dir.path(), true, false).expect_err("must fail closed");
    let message = error.to_string();
    assert!(message.contains("encoder.onnx"), "{message}");
    assert!(message.contains("stt"), "{message}");
}

#[test]
fn a_complete_model_dir_resolves_every_file() { /* create empty files, assert Some fields */ }
```

- [ ] **Step 2: Run to verify it fails**

`cargo test -p phoenix-voice sherpa_models --locked -j 1` → FAIL (module missing).

- [ ] **Step 3: Implement `resolve_speech_models`**

Search each required path in order and return `VoiceError::ModelMissing { path }` (new variant, `#[error("the speech model file {path} is missing; set tools.speech_models_dir to a directory containing it")]`) on the first miss. Empty `models_dir` → `VoiceError::NotConfigured`.

- [ ] **Step 4: Verify**

`cargo test -p phoenix-voice sherpa_models --locked -j 1` → PASS.

- [ ] **Step 5: Checkpoint**

`cargo clippy -p phoenix-voice --all-targets --locked -j 1 -- -D warnings` → exit 0. Commit only when authorized.

---

### Task 4: Offline STT engine

**Files:**
- Create: `crates/plugins/tools/phoenix-voice/src/sherpa_stt.rs`
- Modify: `crates/plugins/tools/phoenix-voice/src/lib.rs` (`SttEngine::Sherpa`, `parse("sherpa")`, chain wiring)

**Interfaces:**
- Consumes: `SttModelFiles` (Task 3).
- Produces:
```rust
pub struct SherpaTranscriber { recognizer: sherpa_onnx::OfflineRecognizer }
impl SherpaTranscriber {
    pub fn new(files: &SttModelFiles, threads: i32, provider: &str) -> Result<Self, VoiceError>;
}
#[async_trait] impl Transcriber for SherpaTranscriber { /* name() == "sherpa" */ }
```

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn an_empty_model_is_refused_before_loading() { /* SttConfig { engine: Sherpa, model: "" } → MissingModel */ }
#[tokio::test]
async fn an_invalid_wav_is_a_typed_error() { /* write b"not a wav"; expect VoiceError::AudioInvalid */ }
```

- [ ] **Step 2: Run to verify it fails**

`cargo test -p phoenix-voice sherpa_stt --locked -j 1` → FAIL (module missing).

- [ ] **Step 3: Implement**

Read the WAV with `sherpa_onnx::Wave::read(path)`; a read failure is the new `VoiceError::AudioInvalid { reason }` (`#[error("the audio cannot be decoded: {reason}")]`). Build an `OfflineRecognizerConfig` with the transducer files and tokens from Task 3; `create_stream()` → `accept_waveform(wave.sample_rate(), wave.samples())` → `decode(&stream)` → `stream.get_result()`; return `result.text` trimmed, empty text as `Ok(String::new())`. Every `Option` from `create`/`get_result` becomes a typed `VoiceError::EngineInit { engine, reason }`/`Engine` error naming the engine and path. No `unwrap`.

- [ ] **Step 4: Verify**

`cargo test -p phoenix-voice sherpa_stt --locked -j 1` → PASS. Then `cargo test -p phoenix-voice --lib --locked -j 1` → all pass.

- [ ] **Step 5: Checkpoint**

Clippy gate as in Task 1. Commit only when authorized.

---

### Task 5: Streaming STT for the realtime socket

**Files:**
- Modify: `crates/plugins/tools/phoenix-voice/src/sherpa_stt.rs`
- Modify: `crates/plugins/tools/phoenix-voice/src/lib.rs`

**Interfaces:**
- Produces:
```rust
pub struct SherpaStream { /* OnlineStream + shared recognizer handle */ }
impl SherpaStream {
    pub fn accept_pcm16(&self, sample_rate: i32, samples: &[i16]);
    pub fn partial(&self) -> String;           // decode while is_ready, then get_result().text
    pub fn endpoint_take_final(&self) -> Option<String>; // is_endpoint → text, reset
}
pub struct SherpaStreamingRecognizer { recognizer: std::sync::Arc<sherpa_onnx::OnlineRecognizer> }
impl SherpaStreamingRecognizer {
    pub fn new(files: &SttModelFiles, threads: i32) -> Result<Self, VoiceError>;
    pub fn stream(&self) -> SherpaStream;
}
```

- [ ] **Step 1: Write the failing test** (no model needed: exercise PCM conversion helper)

```rust
#[test]
fn pcm16_samples_convert_to_normalised_f32() {
    assert_eq!(
        pcm16_to_f32(&[i16::MIN, 0, i16::MAX]),
        vec![-1.0, 0.0, 32767.0 / 32768.0]
    );
}
```

- [ ] **Step 2: Run to verify it fails** → `cargo test -p phoenix-voice pcm16 --locked -j 1` FAIL.

- [ ] **Step 3: Implement**

`pcm16_to_f32` maps `i16` to `f32 / 32768.0`. `SherpaStream::partial` loops `while recognizer.is_ready(&stream) { recognizer.decode(&stream) }` then reads `get_result()`. `endpoint_take_final` returns the text only when `is_endpoint(&stream)`, then `reset(&stream)`. One recognizer shared via `Arc`, one stream per session (Review Focus 4).

- [ ] **Step 4: Verify** → `cargo test -p phoenix-voice --lib --locked -j 1` PASS.

- [ ] **Step 5: Checkpoint** → Clippy gate; commit only when authorized.

---

### Task 6: TTS engine with WAV output

**Files:**
- Create: `crates/plugins/tools/phoenix-voice/src/sherpa_tts.rs`
- Modify: `crates/plugins/tools/phoenix-voice/src/lib.rs` (`TtsEngine::Sherpa`, `parse("sherpa")`)

**Interfaces:**
- Consumes: `TtsModelFiles` (Task 3).
- Produces:
```rust
pub struct SherpaSynthesizer { tts: sherpa_onnx::OfflineTts }
impl SherpaSynthesizer {
    pub fn new(files: &TtsModelFiles, threads: i32, provider: &str) -> Result<Self, VoiceError>;
}
#[async_trait] impl Synthesizer for SherpaSynthesizer { /* writes WAV via sherpa_onnx::write */ }
```

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn whitespace_only_text_is_refused_before_generation() {
    // Engine built from a complete temporary file set (Task 3 layout).
    let error = synthesizer
        .synthesize("   ", &output, &config)
        .await
        .expect_err("must refuse");
    assert!(matches!(error, VoiceError::EmptyText), "{error:?}");
}
#[tokio::test]
async fn an_empty_voice_is_refused() { /* MissingVoice */ }
```

- [ ] **Step 2: Run to verify it fails** → `cargo test -p phoenix-voice sherpa_tts --locked -j 1` FAIL.

- [ ] **Step 3: Implement**

Add `VoiceError::EmptyText` (`#[error("the text is empty after trimming")]`) and check it before building the generation config. Build `OfflineTtsConfig` with the Kokoro model fields (fall back to VITS fields when `voices.bin` is absent), `generate_with_config(text, &GenerationConfig { speaker_id, speed: 1.0, .. }, None)`; `None` output → typed `Engine` error; write samples with `sherpa_onnx::write(output, &audio.samples, audio.sample_rate)`. Bound text by `MAX_SPEECH_CHARS` first.

- [ ] **Step 4: Verify** → `cargo test -p phoenix-voice --lib --locked -j 1` PASS.

- [ ] **Step 5: Checkpoint** → Clippy gate; commit only when authorized.

---

### Task 7: VAD wrapper

**Files:**
- Create: `crates/plugins/tools/phoenix-voice/src/sherpa_vad.rs`
- Modify: `crates/plugins/tools/phoenix-voice/src/lib.rs`

**Interfaces:**
- Produces:
```rust
pub struct SherpaVad { vad: sherpa_onnx::VoiceActivityDetector }
impl SherpaVad {
    pub fn new(model: &Path, threshold: f32, min_silence_s: f32) -> Result<Self, VoiceError>;
    pub fn push_pcm16(&self, samples: &[i16]);
    pub fn take_segment(&self) -> Option<Vec<f32>>; // front() → samples, pop()
    pub fn flush(&self);
}
```

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn a_missing_vad_model_is_a_typed_error() { /* temp path → ModelMissing naming it */ }
```

- [ ] **Step 2: Run to verify it fails** → `cargo test -p phoenix-voice sherpa_vad --locked -j 1` FAIL.

- [ ] **Step 3: Implement** `VadModelConfig` with `SileroVadModelConfig { model, threshold, min_silence_duration: min_silence_s, .. }`, buffer 30 s; `push_pcm16` converts and calls `accept_waveform`; `take_segment` clones `front()?.samples` before `pop()`.

- [ ] **Step 4: Verify** → lib tests PASS.

- [ ] **Step 5: Checkpoint** → Clippy gate; commit only when authorized.

---

### Task 8: Audio chain integration (local first)

**Files:**
- Modify: `crates/plugins/tools/phoenix-multimodal/src/audio.rs`
- Test: `tests/cfg/crates/phoenix-tools/src/audio_tests.rs` and the module's unit tests

**Interfaces:**
- Consumes: `SherpaTranscriber`, `SherpaSynthesizer` (Tasks 4, 6).
- Produces: `AudioConfig` gains `pub local: Option<LocalSpeech>` where `LocalSpeech { models: SpeechModelFiles, threads: i32 }`; `transcribe`/`synthesize` try the local engine first when present, then the existing HTTP engines.

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn the_local_engine_precedes_the_remote_one_in_the_chain() { /* inject a working local mock + failing remote; assert local text wins */ }
#[tokio::test]
async fn a_failing_local_engine_falls_through_to_the_remote() { /* assert remote still answers */ }
```

- [ ] **Step 2: Run to verify it fails** → `cargo test -p phoenix-multimodal the_local_engine --locked -j 1` FAIL.

- [ ] **Step 3: Implement** the local-first ordering using the existing chain types; no behavior change when `local` is `None` (all existing tests must stay green).

- [ ] **Step 4: Verify** → `cargo test -p phoenix-multimodal --locked -j 1` PASS.

- [ ] **Step 5: Checkpoint** → Clippy gate; commit only when authorized.

---

### Task 9: API capability report and routes

**Files:**
- Modify: `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs`
- Modify: `crates/hosts/phoenix-api/src/routes/integrations/voice_session.rs`
- Modify: `crates/hosts/phoenix-api-parity-rest/src/office.rs` (TTS route)

**Interfaces:**
- Consumes: `AudioConfig.local` (Task 8).
- Produces: capability rows with `"engine": "sherpa"`, `"tier": "T0"`, `"status": "available" | "not_configured"`, plus `voice.tts.voice` from config; TTS response keeps `X-Alpha-Engine: sherpa`.

- [ ] **Step 1: Write the failing test**

Extend the existing capability test: with `speech_local = true` and a temp model dir, `capabilities["tts"]["status"] == "available"` and `capabilities["tts"]["engine"] == "sherpa"`; with the dir missing, `status == "not_configured"` and the detail names `tools.speech_models_dir`.

- [ ] **Step 2: Run to verify it fails** → `cargo test -p phoenix-api voice_session --locked -j 1` FAIL.

- [ ] **Step 3: Implement** the honest status computation and route headers; the ticket/Origin checks are untouched. Add structured `tracing` events for engine init, model load time, per-utterance STT duration and TTS first-audio latency; never log audio content or transcripts at info level.

- [ ] **Step 4: Verify** → `cargo test -p phoenix-api --locked -j 1` PASS (DB-backed cases via `powershell/tests/Run-IsolatedDbTests.ps1`).

- [ ] **Step 5: Checkpoint** → Clippy gate; commit only when authorized.

---

### Task 10: Plugin activation with speech settings

**Files:**
- Modify: `crates/plugins/tools/phoenix-voice/src/plugin.rs`
- Modify: `crates/hosts/phoenix-cli/src/server/serve.rs:1255`
- Modify: `crates/plugins/tools/phoenix-voice/src/router.rs`

**Interfaces:**
- Produces: `VoicePlugin::with_speech(settings: SpeechSettings) -> Self`, where
```rust
pub struct SpeechSettings { pub models: SpeechModelFiles, pub threads: i32, pub tts_voice: String }
```
- `VoiceApiState` becomes `{ settings: Option<SpeechSettings> }`; `POST .../synthesize` and `.../transcribe` use the engines when present, else return `501` with a typed detail.

- [ ] **Step 1: Write the failing test** (router test, no model): with `VoiceApiState::default()` the engines handler stays honest (`not_configured`), and synthesize returns 501 with the detail.
- [ ] **Step 2: Run to verify it fails** → `cargo test -p phoenix-voice router --locked -j 1` FAIL.
- [ ] **Step 3: Implement** the struct changes and update the single `serve.rs` construction site; `VoicePlugin::new()` stays as a no-speech constructor for existing tests.
- [ ] **Step 4: Verify** → `cargo test -p phoenix-voice --locked -j 1 --lib` PASS; `cargo check -p phoenix-cli --locked -j 1` exit 0.
- [ ] **Step 5: Checkpoint** → Clippy gate; commit only when authorized.

---

### Task 11: Frontend settings and engine pickers

**Files:**
- Modify: `frontend/src/components/bots/settings/VoiceSettingsPanel.tsx`
- Modify: `frontend/src/lib/multimodal.ts` (capability types)
- Create: `frontend/src/lib/speech-settings.ts` (pure option/status helpers)
- Test: `frontend/tests/unit/speech-settings.test.mjs`, `frontend/tests/render/voice-settings-panel.test.tsx`

**Interfaces:**
- Consumes: `/api/multimodal/capabilities` rows (Task 9).
- Produces: `speechOptions(report): { engine: "sherpa" | "http" | null; sttModels: string[]; ttsVoices: string[]; detail: string }` and the panel states `unavailable | local_available | missing_model`.

- [ ] **Step 1: Write the failing tests**

`speechOptions` returns `engine: "sherpa"` when the tts row is available with that engine, `null` when not_configured, and `detail` always carries the server's own words. The render test asserts the panel shows the honest unavailable note for a `not_configured` report and the local option for an available one.

- [ ] **Step 2: Run to verify they fail** → `cd frontend; bun run test; bun run test:render` FAIL.

- [ ] **Step 3: Implement** the helper and panel; no `as any`, no `@ts-ignore`, no non-null `!`.
- [ ] **Step 4: Verify** → `cd frontend; bun run typecheck; bun run lint; bun run test; bun run test:render` exit 0.
- [ ] **Step 5: Checkpoint** → commit only when authorized.

---

### Task 12: Frontend session status and playback

**Files:**
- Modify: `frontend/src/lib/voice.ts` (capability consumption only; reducer untouched)
- Modify: `frontend/src/components/VoiceControls.tsx`, `frontend/src/components/chat/composer/ComposerVoice.tsx`
- Test: `frontend/tests/unit/voice.test.mjs` (existing), `frontend/tests/e2e/voice.spec.ts`

**Interfaces:**
- Consumes: `speechOptions` (Task 11) and the existing session events.
- Produces: an `engine_missing` state message that names `tools.speech_models_dir`, and a TTS playback path that reports decode failures honestly.

- [ ] **Step 1: Write the failing tests** — reducer: an `engine` frame with `status: "not_configured"` reaches `engine_missing`, not `listening`; e2e: with a fake microphone and a stub server advertising no engine, the UI shows the model-dir message and the mic tears down.
- [ ] **Step 2: Run to verify they fail** → `cd frontend; bun run test; bun run test:e2e` FAIL (the e2e run needs a server; record it as unrun if the backend is not up and say so).
- [ ] **Step 3: Implement** the message mapping and teardown; Review Focus 5 (no Web Audio / permission denied) is covered by the existing `speakerAccessError`/`microphoneAccessMessage` paths plus one new test.
- [ ] **Step 4: Verify** → `cd frontend; bun run verify` exit 0.
- [ ] **Step 5: Checkpoint** → commit only when authorized.

---

### Task 13: Operator docs, real-model verification and performance

**Files:**
- Create: `docs/user/LOCAL_SPEECH.md`
- Modify: `PHOENIX_PERFORMANCE_BASELINE.md`, `PHOENIX_LIVE_TEST_RESULTS.md`
- Test: `crates/plugins/tools/phoenix-voice/tests/real_models.rs`

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Write the gated integration test**

```rust
#[test]
fn transcribes_a_committed_wav_fixture_with_a_real_model() {
    let Ok(models) = std::env::var("PHOENIX_SPEECH_MODELS_DIR") else {
        eprintln!("UNRUN: PHOENIX_SPEECH_MODELS_DIR is not set");
        return;
    };
    /* ... resolve, transcribe fixture, assert non-empty text ... */
}
```
A committed 1-second 16 kHz WAV fixture plus the same gate for TTS (valid WAV header, non-silent samples) and VAD (two segments).

- [ ] **Step 2: Run the gated test without models** → `cargo test -p phoenix-voice --test real_models --locked -j 1` prints `UNRUN` and exits 0; record it as unrun, not passed.
- [ ] **Step 3: Run with models** (operator-provided dir) → transcribe/synthesize/VAD assertions PASS; measure model load, per-utterance STT and first-audio TTS latency and write them to `PHOENIX_PERFORMANCE_BASELINE.md` with the revision and command.
- [ ] **Step 4: Write `docs/user/LOCAL_SPEECH.md`** with the recommended small models (streaming Zipformer int8 for STT, Kokoro-82M int8 or Kitten 15M for TTS, Silero VAD), their upstream URLs, licenses, the exact directory layout from Task 3, the config patch (as a proposed patch for `phoenix.toml`), and the manual acceptance script (start server, speak, read transcript, enable autoplay, hear reply).
- [ ] **Step 5: Final gates**

```
$env:CARGO_TARGET_DIR = "C:\phx-t"; cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
cargo test --workspace --locked -j 1
cd frontend; bun run verify
```
Every command's exit code is recorded; unrun cases are listed by name.

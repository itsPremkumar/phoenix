# Local-first, free TTS + STT (sherpa-onnx) design

Date: 2026-12-20
Status: draft for review
Selected approach: the official `sherpa-onnx` Rust crate 2.0.4
(Apache-2.0, published 2026-12-09 by the sherpa-onnx maintainers) over
sherpa-onnx v2.0.4

## Intent and why

Phoenix today can only speak or listen through remote HTTP providers
(OpenAI-compatible, Groq, ElevenLabs) or by spawning an external `whisper`
CLI. `local_piper` is an enum name with no implementation, and no neural
inference crate exists in the workspace. Speech therefore costs money and
sends audio off the machine by default.

The goal is a completely free, local-first, lightweight speech path: text
to speech and speech to text entirely on the operator's CPU, wired through
the existing plugin architecture and the existing frontend voice session,
with no cloud dependency, no API key and no embedded database.

## Goals

- Native TTS and STT engines inside the `phoenix-voice` plugin, backed by
  sherpa-onnx through the official `sherpa-onnx` Rust crate 2.0.4.
- Small model footprint (tens of MB per model), CPU-only, streaming STT.
- Operator-supplied model files resolved through typed configuration;
  fail closed with an actionable error when a model is missing.
- Wire the existing `/api/multimodal/voice` WebSocket, `/api/multimodal/tts`
  and `/api/multimodal/stt` routes to the native engines.
- Frontend: the existing `VoiceSession`, `VoiceControls`, `ComposerVoice`
  and settings panel show honest local-engine status and offer engine,
  model and voice selection.
- Tests at every layer: Rust unit, config, API integration, frontend unit,
  render and e2e; real-model integration tests gated on model presence.

## Non-goals

- Voice cloning, model training or fine-tuning.
- Cloud speech providers (they keep working; nothing is removed).
- Automatic model downloads at runtime (models are operator-supplied).
- A neural wake word (the existing remote-scorer wake path is unchanged).
- Replacing the browser's Web Audio capture or the PCM16 wire format.
- Any embedded datastore; SurrealDB stays external.

## Anti-goals (would make this a failure even if it "works")

- A silent fallback to a cloud provider when the local model is missing.
- Shipping model binaries in the repository or in the crates.
- Weakening the existing voice tests or the strict lint gates.
- Adding `unsafe` to Phoenix crates (the FFI stays inside `sherpa-onnx-sys`).
- A feature that only compiles on one platform without an honest error
  elsewhere.

## Constraints

- Plugin-only backend architecture: engine behavior lives in
  `phoenix-voice`; hosts compose and route.
- No embedded SurrealDB engine; no `mem://` endpoints in tests.
- Strict compiler/Clippy matrix: `unsafe_code` stays forbidden in Phoenix
  crates, no lint suppression, no panics in production paths.
- One source of truth for configuration in `phoenix-config`; model and
  voice defaults live in the existing `config/catalogs/voice_models.json`,
  never hardcoded in Rust.
- The workspace installs one rustls provider (ring) at startup; this change
  adds no TLS surface.
- Pinned toolchain (`rust-toolchain.toml`, Rust 1.100.1); `sherpa-onnx` 2.0.4
  must build on it.

## Current state (recon)

- `crates/plugins/tools/phoenix-voice`: `SttEngine` =
  `openai_compatible | groq | voicebox | local_whisper`; `TtsEngine` =
  `openai_compatible | voicebox | local_piper`. Only `OpenAiTranscriber`,
  `VoiceboxTranscriber`, `LocalWhisperTranscriber` and `OpenAiSynthesizer`
  exist. There is no `Synthesizer` for `local_piper` or `voicebox`.
- `crates/platform/speech/phoenix-speech`: provider contracts, registry,
  voice-mode helpers, live-session contract; no inference.
- `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs`:
  realtime voice socket (PCM endpointing, wake scorer, speech fallback
  chain, TTS). `voice_session.rs`: one-use ticket + capability report.
- `crates/hosts/phoenix-api-parity-rest/src/office.rs`: `/api/multimodal/tts`.
- `crates/kernel/phoenix-config`: `tools.tts*`, `tools.stt*`,
  `tools.realtime_voice.*` (`sample_rate`, `frame_ms`, energy threshold,
  endpoint silence, `wake_word_endpoint`, `stt_local_endpoint`,
  `live_provider`).
- Frontend: `frontend/src/lib/voice.ts` already implements the full
  WebSocket session, mic capture, PCM conversion, playback and a tested
  state machine; `VoiceControls`, `ComposerVoice`, `VoiceSettingsPanel`
  exist. The settings panel currently states the voice runtime is not
  available in this build.
- No `whisper-rs`, `piper`, `sherpa`, `vosk` or ONNX dependency exists in
  any workspace manifest today.

## Approaches considered

1. **Official `sherpa-onnx` crate (chosen)** - the maintainers' own safe
   Rust wrapper (Apache-2.0, 2.0.4) covers streaming STT, TTS, VAD and
   diarization; CPU and Raspberry-Pi capable; small models. Cost: ONNX
   Runtime native library and a heavier build.
2. **whisper-rs + piper-rs** - MIT, smallest models, two mature ecosystems
   but two native stacks and piper-rs maintenance is thinner.
3. **Local sidecar gateway** - zero inference code, but requires a
   separate process and does not make Phoenix self-contained.
4. **`ort` + Moonshine/Kokoro** - smallest real models, but all inference
   glue would be ours to write.

The user approved approach 1.

## Design

### Dependency and native library

- Pin the latest official release: `sherpa-onnx = "=2.0.4"` (Apache-2.0,
  published 2026-12-09 by Fangjun Kuang, repository
  https://github.com/k2-fsa/sherpa-onnx) in `Cargo.toml` workspace
  dependencies and in `crates/plugins/tools/phoenix-voice`. This is the
  upstream project's own crate; the older community binding `sherpa-rs`
  0.6.8 (MIT, thewh1teagle) wraps an older sherpa-onnx and is not used.
- Features: the crate's default is `static` (`sherpa-onnx-sys/static`),
  which links ONNX Runtime statically - a long first build but a
  self-contained binary. `shared` links a system ONNX Runtime instead.
  Start with the default `static`; record the measured build time.
- Native library acquisition: the official crate's build script links statically by
  default and, when `SHERPA_ONNX_LIB_DIR` is unset, downloads the matching prebuilt
  archive from the pinned GitHub release. Phoenix pins it through
  `SHERPA_ONNX_ARCHIVE_DIR` (checksum-verified by
  `powershell/speech/Get-SherpaNativeLib.ps1`) so builds stay reproducible; a bare
  build without that env var still works but fetches from the network.
- Check MSRV against the pinned Rust 1.100.1 toolchain before pinning;
  the crate declares no `rust-version`.
- Platforms: Windows, Linux and macOS where sherpa-onnx builds; a
  platform without the native library must surface an honest
  `Unsupported` error, not fail to compile silently.

### Backend engines (`phoenix-voice`)

- `SherpaSttTranscriber`: streaming recognizer (Zipformer/Paraformer or
  Parakeet int8 ONNX) wrapping the sherpa-onnx stream API. Accepts PCM16
  at the configured sample rate; returns final text and partials.
- `SherpaTtsSynthesizer`: VITS/Matcha/Kokoro voice from the model dir;
  writes WAV (or raw PCM16 with a WAV header) to the requested path.
- `SherpaVad`: Silero VAD wrapper for endpointing, used by the realtime
  socket so energy thresholding becomes a fallback, not the primary path.
- Extend `SttEngine`/`TtsEngine` with `sherpa` variants (keep existing
  variants and their behavior). Engines are constructed from config, and
  every engine keeps the fail-closed contract: missing model, empty model
  name or empty voice returns a typed `VoiceError`, never an upstream
  guess.
- Thread count, model dir, voice id and VAD threshold come from config;
  stable domain constants stay named in one module.

### Configuration (`phoenix-config`)

Add typed fields under `tools` (names indicative; final naming follows the
existing `tts_*`/`stt_*` and `realtime_voice.*` conventions):

- `speech_models_dir` (already implied by install layout
  `$PHOENIX_HOME/models/speech`), `stt_engine`, `tts_engine`,
  `speech_threads`, `speech_vad_threshold`.
- Extend `config/catalogs/voice_models.json` with `sherpa` entries for
  `stt_models`, `tts_models` and `tts_voices`.
- `phoenix.toml` keeps the speech block commented, with an example for the
  local engine; `config/defaults/service.toml` carries defaults.

### API wiring (`phoenix-api`)

- `multimodal_voice.rs` builds the speech fallback chain from config:
  sherpa (local, free) first when configured, then existing remote
  engines. The capability report (`available` / `not_configured`) must be
  honest and include engine, tier and model per capability.
- `/api/multimodal/tts` and `/api/multimodal/stt` route to the native
  engine when enabled.
- The ticket/session route is unchanged; Origin and one-use ticket checks
  stay enforced.
- `phoenix-cli` passes the speech config into the plugin at activation.

### Frontend

- `VoiceSettingsPanel`: replace the "runtime not yet available" note with
  live capability status from `/api/multimodal/capabilities`; add engine
  picker (Local sherpa vs existing providers), STT model picker, TTS
  voice picker, and the autoplay toggle that already exists. Values persist
  through the existing preferences/bot-settings APIs.
- `lib/voice.ts`: no protocol rewrite; consume the new capability fields
  and surface partial transcripts already supported by the reducer.
- `VoiceControls`/`ComposerVoice`: show local-engine status and an honest
  error when the model is missing.

### Error handling and diagnostics

- Typed errors: `ModelMissing { path }`, `Unsupported { platform }`,
  `EngineInit { reason }`, `AudioInvalid { reason }`.
- Structured `tracing` events on engine init, model load time, first
  token latency and per-utterance duration; never log audio content.

## Testing

- **Rust unit (no model):** engine name parsing, config defaults and
  validation, catalog resolution, PCM16 conversion, WAV header writing,
  fail-closed paths, capability report shape.
- **Rust config:** parse the new `phoenix.toml` keys; a missing model dir
  is a typed startup error.
- **Rust integration (real model, model files supplied by the operator):**
  gated on an explicit env model dir; transcribe a committed short WAV
  fixture and assert a non-empty transcript; synthesize a sentence and
  assert a valid WAV with non-silent samples; VAD splits a two-utterance
  fixture. An unrun gated case is reported as unrun, never as passed.
- **API integration:** ticket issuance/Origin/replay tests stay; add a
  capabilities test with the local engine configured and a TTS round-trip
  against loopback.
- **Frontend unit:** pure helpers (capability parsing, engine options) in
  `tests/unit`.
- **Frontend render:** `VoiceSettingsPanel` states (unavailable, local
  available, missing model) with Testing Library.
- **E2E:** Playwright with a fake microphone (`--use-fake-device-for-media-stream`)
  exercises push-to-talk against a stub server; real-model e2e is a manual,
  documented check.
- **Manual acceptance:** start the server with a model dir, speak into the
  mic, read the transcript, enable autoplay, hear the synthesized reply.

## Performance targets

- Model load under 2 s for the small models; warm per-utterance STT under
  500 ms for 5 s of speech on 4 CPU threads; TTS first audio target under
  500 ms for one sentence. Measured numbers go in
  `PHOENIX_PERFORMANCE_BASELINE.md`.

## Rollout

1. Native engines + config + unit tests.
2. API wiring + capability report + integration tests.
3. Frontend status and pickers + frontend tests.
4. Real-model verification and performance measurement.

## Reviewer resolutions

Answers to the independent builder check, settled from existing project precedent
(my calls unless marked):

1. **Engine ownership:** the host constructs engine types from `phoenix-voice`
   directly (the same pattern as `phoenix_voice::VoiceTickets` today). No new
   plugin-registered service contract, no route migration.
2. **Config authority:** `tools.*` in `phoenix-config` stays the single source.
   Plugin activation settings are derived from it, never duplicated.
3. **Partials:** phase 1 emits partial transcript events per frame through the
   existing `transcript_partial` protocol the frontend already parses; final text
   still arrives at endpointing.
4. **Missing model:** the server still boots. With `speech_local = true` and no
   models, engine construction logs a typed error and the capability report says
   `not_configured` with the detail naming `tools.speech_models_dir`; requests
   needing the local engine return the typed error. `available` means
   successfully loaded, not merely configured.
5. **Pickers:** phase 1 shows capability status and configured values read-only;
   editable per-bot pickers would silently do nothing because voice routes carry
   no bot identity. Honest display now, override plumbing is a follow-up.
6. **Input formats:** the local STT engine accepts WAV/PCM only. Other formats
   (mp3, m4a, ogg, flac, opus, webm) stay with the existing remote provider; with
   no remote configured the route returns an actionable typed error. No new
   decoder dependency.
7. **Resources:** one shared recognizer/TTS instance (`Arc`) with per-session
   streams, inference on `spawn_blocking`, and local sessions bounded by
   `realtime_voice.max_sessions`.
8. **Platforms:** upstream ships native libs for Windows/Linux/macOS x64 and
   arm64. This change is verified on Windows x64 (this host); other platforms
   use the same pinned archives and stay documented as unverified until a gate
   actually runs there. No cfg-based exclusion of production code.

## Open decisions left to the builder

- `static` (default, self-contained) vs `shared` ONNX Runtime linkage.
- Exact sherpa model pair for STT and TTS (must be small, English at
  minimum, Apache/MIT).
- Whether VAD ships in phase 1 or is a fast follow.
- Where model files live on Windows installs and how the path is resolved
  from `PHOENIX_HOME` vs the install directory.

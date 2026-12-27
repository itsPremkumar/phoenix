# LFM3-Omni-2B Default Full-Capacity (Omni Modes) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make `LFM3-Omni-2B` (via `llama_cpp_omni`) a first-class, configurable default in Phoenix for text, image, audio/STT, TTS, and realtime voice (with advanced mode combinations), without deleting existing providers/features.

**Architecture:** Extend Phoenix’s existing plugin/provider boundaries. Wire the existing `llama_cpp_omni` model provider into the model-provider registry/config/UI, then add adapters that expose it through existing speech (`SpeechProvider`) and live-voice (`LiveVoiceProvider`) contracts. Add config + API + frontend mode controls that select Omni as default while keeping existing STT/TTS/realtime/model providers as fallbacks. No embedded DB, no hardcoded secrets/endpoints beyond named defaults in config.

**Tech Stack:** Rust (Phoenix workspace crates, Tokio/Serde/Axum), existing `phoenix-speech` contracts, existing model-provider plugin system, Phoenix frontend (TypeScript/React/Vite), existing config schema (`phoenix-config`).

**Spec:** User request (this session): “set default this model full capacity… realtime voice… configurable modes (voice only/image/video analysis)… analyze full code and what is already available / needs implementation / plan”; plus AGENTS.md repository rules.

## Global Constraints

- Phoenix uses a single external SurrealDB server only; do not add embedded DB engines/features (`kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://`).
- Plugin-only backend feature architecture: feature behavior stays in plugins/contracts; host composes/routes/configures. Do not add host hardcoded provider branches for feature logic.
- No unexplained hardcoding; environment-specific endpoints/keys/timeouts/model choices go through typed config.
- Search before implementing; extend existing owners (`llama_cpp_omni.rs`, `phoenix-speech`, model provider registry, voice routes/config) instead of parallel systems.
- One source of truth for config/behavior; do not duplicate settings.
- No lint suppression, no unsafe shortcuts, no test weakening, no `--no-verify`.
- Verify with exact commands and exit codes. DB-backed tests use isolated SurrealDB test store (not live store).
- Do not delete existing features/providers; Omni becomes default/selectable with fallbacks.

## Review Focus

- Omni provider is selectable but endpoint unavailable: UI/API must show actionable “not configured/unreachable” status and keep fallback providers usable.
- Mode mismatch (user selects video/realtime but provider/capability disabled): request is rejected with a clear typed error before side effects.
- STT/TTS selection ambiguity (endpoint vs local engine vs omni): one deterministic priority/selection rule is applied and exposed in status.
- Realtime session cleanup: interrupt/close always releases session; stale turn/audio after close is ignored (no hang/leak).
- Secrets/PII: no API keys, audio bytes, transcripts, or prompts logged in plaintext.

## Current-State Evidence (must be preserved/used)

- Existing omni provider code (not wired): `crates/plugins/models/phoenix-model-providers/src/providers/llama_cpp_omni.rs` (`LlamaCppOmniProvider`, chat stream, `synthesize_speech`, `transcribe_audio`, `realtime_url`, `from_declarative_config`).
- Provider module registry currently does not export it: `crates/plugins/models/phoenix-model-providers/src/providers/mod.rs`.
- Model default selection exists: `default_model` / `default_model_id()` in `crates/kernel/phoenix-config/src/lib.rs` and `crates/plugins/models/phoenix-models/src/*`.
- Speech contracts exist: `crates/platform/speech/phoenix-speech/src/types.rs` (`SpeechProvider`, `VoiceConfig`), `voice.rs` (`LiveVoiceProvider`), `command_tts.rs`, `registry.rs`.
- Voice config exists: `crates/kernel/phoenix-config/src/lib.rs` (`tools.tts*`, `tools.stt*`, `speech_local`, `speech_models_dir`, `realtime_voice`).
- Voice route currently endpoint/local-engine oriented: `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs`.
- Frontend has voice/settings surfaces (evidence): `frontend/tests/render/voice-settings-panel.test.tsx`, `frontend/src/lib/bot-detail.ts` provider-key flows; model/provider settings exist but need omni-specific capability/mode UI.

---

## File Structure (target)

- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/mod.rs` — export `llama_cpp_omni` module.
- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/llama_cpp_omni.rs` — align config/ids/capabilities with provider registry conventions; add tests.
- Modify: provider factory/registry files under `crates/plugins/models/phoenix-model-providers/src/` (exact owner found by `rg "llama_cpp|openai_compatible|ProviderConfig"` before edit) — register declarative/provider type `llama_cpp_omni`.
- Modify: `crates/kernel/phoenix-config/src/lib.rs` — add/confirm typed config for omni provider (base URL/model/voice/language/timeouts) and default-model compatibility; no secrets in logs.
- Modify: `crates/plugins/models/phoenix-models/src/*` — ensure catalog/selection can surface omni model as default/selectable.
- Create: `crates/platform/speech/phoenix-speech/src/omni_adapter.rs` (or plugin-owned adapter module; choose existing owner) — `SpeechProvider` adapter wrapping omni STT/TTS.
- Modify: `crates/platform/speech/phoenix-speech/src/lib.rs` and `registry.rs` — expose/register adapter.
- Modify: `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs` — provider selection/fallback that can use omni speech provider.
- Modify/Create: realtime adapter in existing live-voice provider owner (prefer `crates/plugins/models/phoenix-model-providers/src/providers/` + existing live transport) — `LiveVoiceProvider` for llama.cpp omni realtime.
- Modify: frontend settings/types/API client files for model/voice/mode config (exact paths from `rg "voice-settings|models|realtime" frontend/src`).
- Tests: Rust unit/integration tests near touched crates; frontend vitest tests under `frontend/tests/render/`.

## Phase A — Wire LFM3-Omni as a real selectable/default model provider

### Task 1: Export and register `llama_cpp_omni` provider

**Files:**
- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/mod.rs`
- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/llama_cpp_omni.rs`
- Modify: provider registration/factory file(s) found by search (model-providers crate)
- Test: `crates/plugins/models/phoenix-model-providers/src/providers/llama_cpp_omni.rs` (unit tests) and/or provider factory tests

**Interfaces:**
- Consumes: existing `DeclarativeProviderConfig`, `KeyResolver`, `TlsConfig`, `Provider` trait.
- Produces: provider type/id `llama_cpp_omni` selectable by config/runtime; default model name `LFM3-Omni-2B-GGUF` (config-overridable).

- [ ] **Step 1: Write failing tests for provider registration/config parsing**
  - Add tests asserting a declarative/provider config with type/name `llama_cpp_omni` builds a provider with name `llama_cpp_omni` and default/fallback model list contains `LFM3-Omni-2B-GGUF`.
  - Add test that empty base URL/model falls back to constants from `llama_cpp_omni.rs`.
- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test -p phoenix-model-providers llama_cpp_omni -- --nocapture`
  - Expected: FAIL (module not registered / missing wiring) or new tests fail before implementation.
- [ ] **Step 3: Implement minimal wiring**
  - Add `pub mod llama_cpp_omni;` to `providers/mod.rs` (and re-export only if consistent with existing pattern).
  - Register `llama_cpp_omni` in the provider factory/lookup used by config-driven provider creation (same pattern as other declarative/openai-compatible providers).
  - Keep existing providers unchanged.
- [ ] **Step 4: Run tests to verify pass**
  - Run: `cargo test -p phoenix-model-providers llama_cpp_omni -- --nocapture`
  - Expected: PASS.
- [ ] **Step 5: Commit**
  - `git add ... && git commit -m "feat(models): wire llama_cpp_omni provider"`

### Task 2: Add typed config for Omni endpoint/model/voice defaults

**Files:**
- Modify: `crates/kernel/phoenix-config/src/lib.rs`
- Modify: any config serialization/validation tests in same file/module
- Test: `crates/kernel/phoenix-config/src/lib.rs` config tests

**Interfaces:**
- Consumes: existing tools/provider config patterns (`Secret`, defaults, validation).
- Produces: typed config fields for omni (example names; follow existing naming conventions):
  - `tools.omni.enabled` (bool, default false)
  - `tools.omni.endpoint` (http(s) URL, default `http://127.0.0.1:9931/v1`)
  - `tools.omni.model` (default `LFM3-Omni-2B-GGUF`)
  - `tools.omni.voice` (default `female`)
  - `tools.omni.language` (default `en`)
  - `tools.omni.timeout_seconds` (bounded)

- [ ] **Step 1: Write failing config parsing/validation tests**
  - Covers default values, explicit values, invalid URL/timeout rejection, and no-secret-leak serialization behavior.
- [ ] **Step 2: Run targeted config tests (expect fail)**
  - Run: `cargo test -p phoenix-config omni -- --nocapture`
- [ ] **Step 3: Implement config struct + defaults + validation**
  - Use existing `defaults::configured(...)`/validation style.
  - Do not hardcode endpoints in runtime code paths; read from config.
- [ ] **Step 4: Run tests (expect pass)**
  - Run: `cargo test -p phoenix-config omni -- --nocapture`
- [ ] **Step 5: Commit**
  - `git commit -m "feat(config): add llama_cpp_omni configuration"`

### Task 3: Make Omni selectable as default model in catalog/UI-facing model APIs

**Files:**
- Modify: `crates/plugins/models/phoenix-models/src/catalog_plugin.rs`
- Modify: `crates/plugins/models/phoenix-models/src/selection.rs` / `router.rs` as needed
- Modify: API model listing handlers if they filter capabilities
- Test: model catalog/selection tests in `crates/plugins/models/phoenix-models/src/*`

**Interfaces:**
- Consumes: config `default_model`, provider model lists.
- Produces: omni model appears in model list/catalog; can be set as default; capabilities metadata includes modalities (text/image/audio/video/tts/stt/realtime) where supported.

- [ ] **Step 1: Write failing tests for catalog/default selection including omni model**
- [ ] **Step 2: Run `cargo test -p phoenix-models omni -- --nocapture` (expect fail)**
- [ ] **Step 3: Implement capability metadata + selection support**
  - Add a capability descriptor shape consistent with existing model catalog (do not invent a parallel schema).
  - Mark capabilities truthfully (realtime/interleaved only when adapter exists; gate by feature/config).
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(models): expose omni model capabilities and default selection"`

## Phase B — Multimodal input/output plumbing (chat/image/audio/video)

### Task 4: Define/confirm multimodal message contract for Omni inputs

**Files:**
- Modify: provider message/content types under `crates/plugins/models/phoenix-model-providers/src/providers/conversation/*` and/or `formats/openai/*`
- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/llama_cpp_omni.rs`
- Test: provider unit tests for payload serialization

**Interfaces:**
- Consumes: existing Phoenix conversation/message model.
- Produces: OpenAI-compatible multimodal content parts for image/audio/video (as supported by target server contract), with clear unsupported-mode errors.

- [ ] **Step 1: Write failing serialization tests**
  - Cases: text-only; text+image; audio transcription request; video+audio request payload shape; unsupported combination returns typed error.
- [ ] **Step 2: Run targeted tests (expect fail)**
  - Run: `cargo test -p phoenix-model-providers omni_multimodal -- --nocapture`
- [ ] **Step 3: Implement minimal payload mapping**
  - Reuse existing OpenAI-compatible message formatting where possible.
  - For unsupported server-side combinations, return `ProviderError` with actionable message; do not silently drop modality.
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(omni): map multimodal inputs for llama_cpp_omni"`

### Task 5: API/UI attachment plumbing for image/audio/video modes

**Files:**
- Modify: chat request/attachment DTOs in `crates/hosts/phoenix-api/src/routes/*` (chat/multimodal routes found by search)
- Modify: frontend chat input/attachment types under `frontend/src/*`
- Test: API contract tests (host crate) + frontend unit/render tests

**Interfaces:**
- Consumes: existing attachment upload/message send flow.
- Produces: validated attachment kinds (image/audio/video) passed to model runtime; size/MIME limits enforced.

- [ ] **Step 1: Write failing tests for attachment acceptance/validation**
- [ ] **Step 2: Run tests (expect fail)**
  - Run: `cargo test -p phoenix-api multimodal_attachment -- --nocapture`
  - Run: `npm --prefix frontend test -- --run voice` (or targeted new test)
- [ ] **Step 3: Implement validation + wiring**
  - Enforce max size/duration/MIME by config.
  - Preserve existing text/image behavior.
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(multimodal): add image audio video attachment plumbing"`

## Phase C — STT/TTS via Omni (default) while keeping existing speech features

### Task 6: Add `SpeechProvider` adapter for `LlamaCppOmniProvider`

**Files:**
- Modify/Create: `crates/platform/speech/phoenix-speech/src/omni_speech_provider.rs` (or existing owner if better)
- Modify: `crates/platform/speech/phoenix-speech/src/lib.rs`
- Modify: `crates/platform/speech/phoenix-speech/src/registry.rs` (only if needed)
- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/llama_cpp_omni.rs` (expose needed methods/types)
- Test: new unit tests for adapter

**Interfaces:**
- Consumes: `TtsRequest`, `SttRequest`, omni provider config/client.
- Produces: `SpeechProvider` id `llama_cpp_omni` supporting STT+TTS; maps `AudioClip`/`Transcript`.

- [ ] **Step 1: Write failing adapter tests**
  - `supports_tts/supports_stt` true.
  - TTS request maps text/voice/language and returns audio bytes/mime.
  - STT request maps audio bytes/format/language and returns transcript text.
  - Empty audio/text rejected as `InvalidRequest`.
- [ ] **Step 2: Run tests (expect fail)**
  - Run: `cargo test -p phoenix-speech omni_speech_provider -- --nocapture`
- [ ] **Step 3: Implement adapter**
  - No direct device access; only provider HTTP calls through existing client patterns.
  - Keep command-tts and existing providers intact.
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(speech): add llama_cpp_omni speech provider adapter"`

### Task 7: Integrate Omni speech provider into runtime/voice route selection

**Files:**
- Modify: `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs`
- Modify: host composition/runtime config wiring (`crates/hosts/phoenix-host-composition/src/lib.rs`, `crates/hosts/phoenix-cli/src/server/serve.rs` as needed)
- Modify: `crates/kernel/phoenix-config/src/lib.rs` (selection fields, defaults)
- Test: voice route/unit tests

**Interfaces:**
- Consumes: `VoiceConfig` / tools config (`tts_provider`, `stt_provider`, omni config, existing endpoint/local settings).
- Produces: deterministic provider selection: `omni` (default when enabled) -> configured endpoint -> local engine -> unavailable; status endpoint reports selected/available/fallback.

- [ ] **Step 1: Write failing tests for selection/fallback**
  - Omni selected + available => used.
  - Omni selected + unavailable + endpoint available => fallback used (if enabled) and status shows fallback.
  - No providers => not_configured.
- [ ] **Step 2: Run tests (expect fail)**
  - Run: `cargo test -p phoenix-api multimodal_voice -- --nocapture`
- [ ] **Step 3: Implement selection**
  - Keep existing local_speech/endpoint behavior.
  - No hardcoded provider precedence outside typed config/defaults.
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(voice): route STT TTS through selectable omni provider"`

## Phase D — Realtime voice (full duplex / live) with Omni

### Task 8: Implement `LiveVoiceProvider` adapter for llama.cpp Omni realtime

**Files:**
- Create/Modify: `crates/plugins/models/phoenix-model-providers/src/providers/llama_cpp_omni_live_voice_provider.rs` (name consistent with existing live provider naming)
- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/mod.rs`
- Modify: `crates/plugins/models/phoenix-model-providers/src/providers/llama_cpp_omni.rs` (shared config/realtime URL/auth helpers)
- Test: adapter unit tests; integration test behind feature flag when realtime WS feature is enabled

**Interfaces:**
- Consumes: `LiveSessionConfig`, `AudioFrame`, `ScreenFrame`, provider WS endpoint.
- Produces: `LiveVoiceProvider` emitting `LiveEvent::{Ready, Audio, Transcript, TurnComplete, Interrupted, Error, Closed}`.

- [ ] **Step 1: Write failing contract tests**
  - connect validates config; send_audio rejects wrong sample rate; interrupt/close behavior; stale turn handling (reuse patterns from `phoenix-speech/src/voice.rs` tests).
- [ ] **Step 2: Run tests (expect fail)**
  - Run: `cargo test -p phoenix-model-providers omni_live_voice -- --nocapture`
- [ ] **Step 3: Implement adapter**
  - Reuse `live_transport_websocket` / existing live provider patterns.
  - Map server events to `LiveEvent` deterministically; unknown events logged at debug without crashing session.
  - No secret logging; bounded buffers.
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(realtime): add llama_cpp_omni live voice provider"`

### Task 9: Expose realtime provider selection in config/API

**Files:**
- Modify: `crates/kernel/phoenix-config/src/lib.rs` (`RealtimeVoiceConfig` / tools voice config)
- Modify: realtime route/handlers under `crates/hosts/phoenix-api/src/routes/integrations/*`
- Test: config + route tests

**Interfaces:**
- Consumes: realtime provider id (`none|openai|llama_cpp_omni|...` existing ids).
- Produces: API can start realtime session with selected provider; status reports provider/capabilities.

- [ ] **Step 1: Write failing tests for provider selection (`llama_cpp_omni`)**
- [ ] **Step 2: Run targeted tests (expect fail)**
- [ ] **Step 3: Implement selection and status fields**
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(realtime): make omni selectable realtime provider"`

## Phase E — Frontend (most advanced, easy mode switching)

### Task 10: Add typed frontend config/API for Omni + voice modes

**Files:**
- Modify: `frontend/src/types/chat.ts` (or relevant config types)
- Modify: API client modules under `frontend/src/lib/*` (models/config/voice endpoints)
- Test: frontend unit tests

**Interfaces:**
- Produces typed shapes:
  - `default_model`
  - `omni`: `{ enabled, endpoint, model, voice, language, timeout_seconds }`
  - `speech`: `{ stt_provider, tts_provider, wake_word, voice, local_enabled, endpoint_enabled }`
  - `realtime`: `{ enabled, provider, sample_rate, frame_ms, wake_word_enabled, ... }`
  - `mode`: `text | voice | image | video_audio | realtime_voice | omni_full`

- [ ] **Step 1: Write failing type/adapter tests for API responses**
- [ ] **Step 2: Run `npm --prefix frontend test -- --run src` targeted tests (expect fail)**
- [ ] **Step 3: Implement types + API adapters with safe defaults**
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**

### Task 11: Build Advanced Omni/Voice settings UI

**Files:**
- Modify/Create: frontend settings panel components (voice/model/provider settings area; locate by `rg "voice-settings" frontend/src`)
- Modify: settings page/container wiring
- Test: `frontend/tests/render/voice-settings-panel.test.tsx` and new render tests

**UI requirements (must all be present):**
- **Default model/provider selector** with `LFM3-Omni-2B (llama_cpp_omni)` option and health/status badge.
- **Mode presets** (one click): Text Only, Voice Only, Image + Text, Video+Audio Analysis, Realtime Voice, Full Omni.
- **Advanced toggles**: STT on/off, TTS on/off, realtime on/off, wake-word on/off, screen-frame/vision share on/off, auto-play TTS, interleaved audio output (when available).
- **Provider selectors** per capability (with fallback): LLM default=Omni; STT=T0 Omni / local engine / endpoint; TTS=T0 Omni / local engine / command-tts / endpoint; Realtime=Omni / OpenAI / none.
- **Connection/config fields**: omni endpoint/model/voice/language/timeout; show test-connection button; never display secrets.
- **Capability matrix/status** (live): shows what is active/available/not configured for text/image/audio/video/stt/tts/realtime.
- **Safe defaults**: "Use Omni for everything (recommended)" button; "Restore fallback providers" button (does not delete configs).

- [ ] **Step 1: Write failing render tests for presets/toggles/status**
- [ ] **Step 2: Run frontend tests (expect fail)**
  - Run: `npm --prefix frontend test -- --run voice-settings-panel`
- [ ] **Step 3: Implement UI components + state wiring**
  - Keep accessibility labels/keyboard navigation.
  - No secrets in DOM/logs.
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(frontend): add omni default and advanced voice/mode settings"`

### Task 12: Chat/runtime mode UX (voice/image/video/realtime controls)

**Files:**
- Modify: chat composer and conversation UI components (`frontend/src/*chat*`)
- Modify: realtime voice hook/client (`frontend/src/*voice*` / websocket client)
- Test: render/integration tests

**Interfaces:**
- Produces user-facing mode controls:
  - mic push-to-talk / hands-free (wake word) when enabled
  - attach image/audio/video
  - "Analyze video" mode (sends video+audio when supported)
  - "Voice only" quick toggle
  - realtime session start/stop/interrupt indicator

- [ ] **Step 1: Write failing UI tests for mode switching and disabled-state messaging**
- [ ] **Step 2: Run tests (expect fail)**
- [ ] **Step 3: Implement minimal UX with clear capability gating**
- [ ] **Step 4: Run tests (expect pass)**
- [ ] **Step 5: Commit**
  - `git commit -m "feat(frontend): add omni multimodal chat mode controls"`

## Phase F — Verification, docs, and safe rollout

### Task 13: End-to-end verification matrix (manual + automated)

**Files:**
- Modify/Create: docs page or runbook under `docs/` (only if needed)
- Test: existing test suites

**Verification cases (must run when implemented):**
- [ ] Text default: default_model=llama_cpp_omni, chat works.
- [ ] Image mode: image attachment + prompt returns answer.
- [ ] Audio STT: audio input transcribed via omni.
- [ ] TTS: omni synthesizes audio.
- [ ] Voice-only mode: STT -> omni chat -> TTS.
- [ ] Realtime voice: connect/send_audio/interrupt/close; stale turn rejected.
- [ ] Video+audio (if server/model path supports): accepted and processed; unsupported shows clear error.
- [ ] Fallback: omni unavailable -> configured fallback provider works (when enabled).
- [ ] Disable/delete safety: no feature removed; toggling off omni restores prior providers.

**Commands (record exit codes):**
- [ ] `cargo check --workspace --all-targets --locked -j 1`
- [ ] `cargo test -p phoenix-model-providers -- --nocapture`
- [ ] `cargo test -p phoenix-speech -- --nocapture`
- [ ] `cargo test -p phoenix-api multimodal_voice -- --nocapture` (or actual package/name)
- [ ] `npm --prefix frontend test -- --run`
- [ ] `npm --prefix frontend run typecheck` (or repo’s configured TS check command)

### Task 14: Docs/config examples

**Files:**
- Modify: `docs/` or config reference docs (find owner)
- Modify: `.env.example` / config examples only if needed and consistent with repo policy

**Content:**
- [ ] Add “Omni (LFM3-Omni-2B) default setup” with external llama.cpp server requirement.
- [ ] Add mode recipes: text-only, voice-only, image, video+audio, realtime voice, full omni.
- [ ] Add fallback/disable matrix.

## Recommended default configuration (when user enables “Omni default”)

```toml
default_model = "llama_cpp_omni/LFM3-Omni-2B-GGUF" # exact id format to match final catalog naming

[tools.omni]
enabled = true
endpoint = "http://127.0.0.1:9931/v1"
model = "LFM3-Omni-2B-GGUF"
voice = "female"
language = "en"
timeout_seconds = 120

[tools]
stt = true
tts = true
speech_local = false
# stt_endpoint / tts_endpoint left unset unless fallback desired

[tools.realtime_voice]
enabled = true
provider = "llama_cpp_omni"
```

(Adjust keys to the final config schema; keep values configurable, not hardcoded.)

## Mode combination matrix (target UX)

| Mode | Text LLM | Image in | Video+audio in | STT | TTS | Realtime WS | Wake word | Existing fallback |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Text only | Omni | off | off | off | off | off | off | optional |
| Voice only | Omni | off | off | Omni | Omni | off | optional | optional |
| Image + text | Omni | on | off | optional | optional | off | off | optional |
| Video+audio analysis | Omni | optional | on | optional | optional | off | off | optional |
| Realtime voice | Omni | optional | optional | stream | stream | on | optional | optional |
| Full Omni | Omni | on | on | on | on | optional | optional | on |

## Notes / gaps to confirm during implementation

- `llama_cpp_omni.rs` currently exists but is not wired into provider module registration; wiring is mandatory.
- Current provider supports `synthesize_speech` and `transcribe_audio` methods but there is no `SpeechProvider` adapter; adapter is mandatory for STT/TTS selection.
- `realtime_url()` exists but no `LiveVoiceProvider` adapter exists; realtime requires adapter + protocol mapping.
- Video+audio end-to-end support depends on model server API contract and Phoenix message attachment plumbing; implement capability-gated support with clear errors when unsupported.
- Keep all existing providers/features (OpenAI/Anthropic/Ollama/local speech/command-tts/endpoints) available and selectable.

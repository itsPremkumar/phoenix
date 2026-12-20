# Phoenix Desktop Embodiment - Design

- Date: 2026-12-17
- Status: draft for builder check
- Scope: a plugin family that gives Phoenix real-time, cross-platform desktop
  control (capture, input, HUD, safety gates, grounding/verification, live
  voice) without adding feature logic to the host.

## Intent and why

Phoenix already runs long-lived agents with durable memory, but its desktop
embodiment is thin: `phoenix-computer` compiles a Windows-only backend
(`enigo` + `xcap`) and returns "the desktop-control backend is compiled for
Windows" everywhere else. There is no native on-screen HUD, no physical-input
takeover, no vision-based pointer grounding, and no per-action visual
verification.

DeskDive (MIT OR Apache-2.0, cloned and read at
`C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\DeskDive`) demonstrates a
stronger decomposition for exactly this problem:

- `src/desktop/driver.rs` - an OS `Driver` trait (monitors, capture, pointer,
  buttons, wheel, keys, text, input-event stream, capabilities, held-input
  tracking, observation history with IDs).
- `src/control/owner/` - a session owner state machine (`Active`, `Paused`,
  `Reviewing`, `Editing`, `Terminated`) with observation envelopes, a repeat
  guard and a local review gate.
- `src/overlay/` - a native HUD/annotation overlay trait with X11, Win32 and
  AppKit backends, click-through, and HUD exclusion from capture.
- `src/models/brain|motor|verify/` - planner, pointer-grounding and visual
  verification roles routed independently.

The goal is to bring that class of capability into Phoenix as first-class
plugin crates, governed by Phoenix's existing policy, approval and storage
systems.

## Goals

1. Cross-platform desktop driver: Windows, Linux X11, macOS; Wayland
   experimental (portal capture, `libei` input, layer-shell HUD where allowed).
2. Native HUD overlay with click-through annotation shapes and HUD-excluded
   capture.
3. Safety: physical-input takeover, a double-Escape/Stop kill switch that
   releases held inputs, destructive-action classification, and a local
   Confirm gate that model/MCP calls cannot clear.
4. A real-time control loop (target: capture p50 under 15 ms at 1080p, click
   ack under 30 ms, full step under 100 ms on the development host - measured,
   then recorded in `PHOENIX_PERFORMANCE_BASELINE.md`). The step budget covers
   only the local execution path: capture, envelope resolve, safety gate,
   driver primitives and ack. The planner is the existing Phoenix agent tool
   loop, and grounding/verification model calls are separate spans with their
   own budgets - never inside the 100 ms step.
5. Vision grounding (locate a target from a screenshot query) and
   per-action verification (OS predicate first, then a VLM verdict).
6. Live duplex voice: native mic capture, VAD, a `LiveVoiceProvider` contract
   with Gemini Live and OpenAI Realtime adapters, screen frames as session
   input, barge-in.
7. Durable records of sessions, observations (metadata), actions, approvals
   and annotations in the external SurrealDB, plus journal audit.
8. Everything implemented as plugin crates against the plugin SDK, with
   `phoenix-computer` reduced to a thin adapter.

## Non-goals

- Replacing the TUI or the web UI.
- Training or fine-tuning models.
- Bundling any model weights or inference engine by default.
- Wayland input injection where the compositor forbids it.
- Copying DeskDive source wholesale. The design may be ported; any copied
  fragment keeps a NOTICE attribution.

## Anti-goals (failure even if it works)

- A host-level provider or platform branch added to `phoenix-plugins` or
  `phoenix-host-composition` to make desktop control work.
- An embedded database, or a second migration authority, introduced for
  session records.
- New `unsafe`, lint suppression, `unwrap`/`expect`, or skipped tests to land
  a platform backend.
- A model or MCP call able to bypass the local Confirm gate.
- A default build that links a C++ inference runtime.

## Constraints

- Repository rules in `AGENTS.md`: plugin-only backend architecture, external
  SurrealDB only, strict compiler/Clippy integrity, no new suppressions, no
  embedded storage, ratchet limits unchanged.
- Plugin contracts: `phoenix-plugin-sdk` (`PhoenixPlugin`, `PhoenixTool`,
  `PluginContext`, `SeamRegistry`, manifests).
- Licenses: all recommended dependencies are FOSS. Default grounding models
  must be Apache-2.0 or similarly permissive; avoid non-commercial weights
  (e.g. NVIDIA LocateAnything).
- Lightweight: local inference stays behind an optional feature; the default
  binary links no C++ inference engine.
- Existing plan IDs are reused, not duplicated: `TL041`/`TL042`
  (`computer_act`/`computer_observe`), `R0375`-`R0377`
  (`/api/computer/dispatch`, `/api/computer/policy`), `PV031`/`PV037`
  (`live_voice_provider`, `openai_live_voice_provider`).

## Research inputs

### Phoenix today

- `crates/plugins/tools/phoenix-computer/` - `computer.rs` decision layer
  (`Observation`, `ElementAction`, `DispatchRefusal`, `ControlPolicy`), and
  `computer_windows.rs` (Win32 enumeration + GDI capture + `enigo` dispatch;
  non-Windows stubs).
- `crates/plugins/tools/phoenix-tools/src/builtins.rs` -
  `COMPUTER_FAMILY = ["computer_observe", "computer_act"]`;
  `handlers.rs` routes to the registry; `lib.rs` holds the tool specs.
- `crates/kernel/phoenix-config/src/lib.rs` -
  `tools.computer_control`, `tools.computer_allow_paste`,
  `tools.computer_allowed_windows`, `tools.realtime_voice`.
- `crates/plugins/tools/phoenix-mcp/src/server.rs` - Phoenix can act as an MCP
  server; `servers/computercontroller/` already ships a macOS-only
  `computer_control` tool plus docx/pdf/xlsx tools.
- `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs` -
  realtime voice WebSocket with wake word, VAD, STT chain and TTS;
  `voice_session.rs` issues voice tickets.
- `crates/platform/speech/phoenix-speech/` - `SttRequest`, `TtsRequest`,
  `SpeechProvider`, `VoiceMode` contracts (no network, no audio devices).
- `crates/plugins/tools/phoenix-voice/` - HTTP STT/TTS plugin.
- `crates/plugins/tools/phoenix-multimodal/` - vision, OCR, audio, wake word.
- `crates/plugins/agents/phoenix-agent-eye/` - source catalog, not a vision tool.
- No native desktop HUD exists; the only "overlays" are TUI widgets
  (`phoenix-tui-usage`, `phoenix-tui-visual-debug`).

### Ecosystem (live search, December 2026)

- Capture: `xcap 0.10` (Apache-2.0), `pinray` (MIT; PipeWire, ScreenCaptureKit,
  DXGI/WGC + WASAPI), `scap`, plus native backend crates.
- Input: `enigo 0.6` (already a Phoenix dependency), `monio`, `inputs-rs`,
  `rdev` (unmaintained since 2023 but permissive) for global listening/grab.
- Accessibility: `xa11y`, `forepaw`, `uiautomation` (Windows), `atspi`
  (Linux), `axuielement`/`accessibility` (macOS).
- HUD: `winit` + `softbuffer` + `tiny-skia` + `cosmic-text` (the stack
  DeskDive uses), with platform window tweaks (layered windows, XShape,
  `NSWindow` ignoresMouseEvents).
- Local grounding models: `llama-cpp-2` or `mistralrs` serving Apache-2.0
  VLMs (Qwen3-VL-2B, UI-TARS-1.5-7B, Holo-3.1). Optional only.
- Voice: `cpal`, `whisper-rs`, Silero VAD (ONNX), Gemini Live and OpenAI
  Realtime over `tokio-tungstenite` (already a workspace dependency).

## Approaches considered

| Approach | What it is | Trade-off | Decision |
|---|---|---|---|
| A. Extend `phoenix-computer` | Put drivers, HUD, safety and grounding in the existing tool crate | Fewest crates, but a monolith mixing a Windows tool with a cross-platform runtime; hard to test in isolation | Rejected |
| B. Desktop embodiment plugin family | New contracts crate plus driver/HUD/control/grounding plugins; `phoenix-computer` becomes a thin adapter | More crates, but independently testable and matches the plugin-first rule | **Chosen** |
| C. DeskDive sidecar via MCP | Bridge to DeskDive's binary | Fastest demo, but not native Phoenix, duplicates a runtime, no SurrealDB integration | Rejected |

Platform order: **Windows first** (the development host, and the only platform
where Phoenix's current computer backend works today), then Linux X11, then
macOS, then Wayland.

Model strategy: **provider-first**. Grounding and verification call Phoenix
model plugins / any OpenAI-compatible VLM endpoint. Local inference is a later
opt-in feature.

## Architecture

### Contracts crate

`crates/contracts/phoenix-desktop-types` (new, no platform dependencies):

- Geometry: `Rect`, `NormPoint`, `MonitorInfo`, `CoordinateMapper`.
- Observation: `ObservationId`, `Observation { id, monitors, bounds, frame,
  pointer, active_window }`, `CaptureRequest`.
- Actions: `Action { Move, Click, Drag, Scroll, Key, Type, Wait }`, `Target {
  Point, Element }`, `Primitive`.
- Session: `SessionState { Idle, Active, Paused, Reviewing, Editing,
  Terminated }`, `Envelope { observation_id, revision }`, `Update`, `Status`.
- Safety: `SafetyPolicy`, `DestructiveClass`, `ReviewOutcome`.
- HUD: `HudScene`, `HudContext`, `OverlayShape { Circle, Box, Arrow, Label }`,
  `ReviewPrompt`.
- Models: `GroundRequest`, `GroundResult`, `Check`, `Verdict { Passed, Failed,
  Uncertain }`.
- Errors: typed `DesktopError`, `ControlError`, `OverlayError`,
  `ModelError` (thiserror, no stringly errors).

The `Driver`, `Hud`, `Overlay` and `Control` traits live here or in the SDK
seam layer; implementations live in plugin crates.

### Plugins

```
crates/plugins/desktop/phoenix-desktop-native   # Driver implementations
crates/plugins/desktop/phoenix-desktop-hud      # Hud/Overlay implementations
crates/plugins/desktop/phoenix-desktop-control  # session owner + safety
crates/plugins/models/phoenix-grounding         # locate + verify roles
crates/plugins/tools/phoenix-computer           # thin tool adapter (existing)
crates/plugins/tools/phoenix-multimodal         # native mic capture + VAD (extend)
crates/platform/speech/phoenix-speech           # LiveVoiceProvider contract (extend)
crates/plugins/models/phoenix-model-providers   # live provider adapters (extend)
```

- `phoenix-desktop-native` owns the OS driver. One plugin crate with
  `#[cfg]`-selected platform modules (like `phoenix-computer` today) and
  `[target.'cfg(...)'.dependencies]`. It registers a `DesktopDriver` service in
  `PluginContext` and declares capabilities
  (`desktop.capture`, `desktop.input`, `desktop.window`, `desktop.hud`).
- `phoenix-desktop-hud` owns native overlay windows and software rendering.
  It exposes `hide_for_capture`/`restore_after_capture` and an event stream
  (confirm/cancel button clicks).
- `phoenix-desktop-control` owns the session: one serialized action owner,
  observation history, envelopes, repeat guard, destructive classification,
  `Reviewing` state, takeover listener and the stop path. It is the only
  component allowed to call the driver for actions.
- `phoenix-grounding` implements the `Ground` and `Verify` model roles against
  the configured provider (or the optional local engine).
- `phoenix-computer` keeps the tool names/specs (`computer_observe`,
  `computer_act`) and delegates to the control plugin; the Windows decision
  code moves into the driver.

### Data flow

```
capture -> Observation(id, bounds, frame, pointer, window)
        -> Envelope(id, revision) to the planner
planner -> Action/Update proposal
        -> grounding (point/element) when needed
        -> safety gate (destructive? policy? allowed window?)
        -> [Reviewing: local HUD Confirm] -> driver primitives
        -> verification (OS predicate, then before/after VLM)
        -> SurrealDB record + journal audit
```

Execution location (Windows): the desktop session runs in the interactive
user process (CLI/TUI); the supervised gateway reaches it over a local IPC
endpoint for stop, policy and status. A service in session 0 cannot capture
or inject into the user's desktop.

Verification semantics: cheap OS predicates run synchronously inside the
step; model verification runs asynchronously after the action. `Failed`
aborts the step and returns a typed error; `Uncertain` is recorded and
returned to the planner with no automatic retry - retry policy belongs to
the planner, not the control crate.

### Platform matrix

| Platform | Capture | Input | Accessibility | HUD | Takeover listener |
|---|---|---|---|---|---|
| Windows (Phase 1) | `xcap`/GDI now, WGC later | `enigo` | `uiautomation` | layered window | `WH_KEYBOARD_LL`/`WH_MOUSE_LL` |
| Linux X11 | `x11rb` MIT-SHM | XTEST | `atspi` | override-redirect + XShape | XRecord/XI2 |
| macOS | ScreenCaptureKit (`objc2`) | `CGEvent` | `axuielement` | `NSWindow` (ignoresMouseEvents) | `CGEventTap` |
| Wayland (experimental) | portal + PipeWire | `libei` (portal) | `atspi` | layer-shell where supported | evdev where permitted |

Permissions are surfaced through `deskdive doctor`-style diagnostics
(`phoenix doctor` already exists): macOS Accessibility/Screen Recording, Linux
`input` group, Wayland portal consent. A missing permission degrades to
observation-only with an actionable message.

### Selected dependencies (audit 2026-12-17)

- Injection: `enigo 0.6.1` - already in the graph via `phoenix-computer`.
- HUD: `winit 0.30` (pin; avoid the 0.31 beta) + `softbuffer` + `tiny-skia`;
  `cosmic-text` only if the HUD renders real text.
- Accessibility trees: `xa11y` (Windows UIA, macOS AX, Linux AT-SPI2).
- Global input: `monio` on Windows/macOS; its Linux grab is a documented gap,
  so the Linux backend is re-verified before relying on it (fallback:
  `inputs-rs` or evdev).
- Voice: `cpal` for mic capture; `sherpa-onnx` for Silero VAD.
- Optional local VLM: `llama-cpp-2` behind an off-by-default feature only.
- All are permissive FOSS and inside `deny.toml`'s allowlist; re-run
  `cargo deny check` on adoption.

### Configuration

All settings in `phoenix-config` (typed, one authority), never hardcoded:

- `[tools.computer]`: `enabled`, `allow_paste`, `allowed_windows`,
  `confirm_policy` (`destructive|always|never`), `max_actions_per_second`,
  `capture_fps`, `backend` (`auto|x11|wayland|win32|macos`), `hud_enabled`,
  `takeover_deadband_px`.
- `[tools.realtime_voice]` (existing): sample rate, frame size, sessions,
  wake word, STT/TTS endpoints; add `live_provider`.
- Model roles: planner/motor/verifier selection through the existing
  operator/model configuration, not a new file.

### SurrealDB records

Through `phoenix-storage-schema` migrations only (read
`.agents/skills/phoenix-surrealdb/SKILL.md` first):

- `desktop_session { id, started_at, ended_at, platform, backend, model_roles,
  status }`
- `desktop_observation { session, observation_id, bounds, monitors, window,
  artifact_ref, at }` - frames as artifacts, never blobs in the row.

Frames are not persisted by default: an artifact is written only when a
session is explicitly recorded, and recorded artifacts expire after 7 days.
The HUD region is always excluded from captured frames.
- `desktop_action { session, observation_id, action, target, outcome,
  latency_ms, at }`
- `desktop_approval { session, review_id, summary, decision, principal, at }`
- `desktop_annotation { session, shapes, at }`

Journal audit via `phoenix-journal`; semantic recall later via
`phoenix-memory`.

### Surfaces

- Tools: `computer_observe`, `computer_act` (existing family), plus
  `computer_session_status|stop|resume` and `desktop_annotate`.
- HTTP: `POST /api/computer/dispatch`, `GET/PUT /api/computer/policy`
  (`R0375`-`R0377`).
- MCP: the existing server (`phoenix-mcp::server`) exposes the same tools;
  the computercontroller server gains the desktop tools. A `session_stop`
  must be processed out-of-band while a slow action is in flight.

## Safety model

1. **Physical takeover**: a global input listener pauses the session when the
   physical pointer moves past a deadband or a key is pressed. Injected
   events must be tagged/filtered (input provenance) so the automation does
   not pause itself. Takeover also releases held keys/buttons. A resume is
   accepted only while no physical input continues; otherwise the listener
   re-pauses immediately.
2. **Kill switch**: double-Escape or HUD Stop halts, releases held keys and
   buttons in reverse press order, and flushes audio.
3. **Local Confirm**: destructive actions (`delete`, `send`, `submit`,
   `purchase`, `pay`, `checkout`, shell destructive verbs, ...) enter
   `Reviewing`; only a click with proven physical provenance on the local HUD
   Confirm clears it. MCP calls and synthetic inputs cannot.
4. **Provenance is fail-closed**: where the OS cannot prove an input is
   physical (or cannot distinguish our injected input), destructive actions
   are refused and takeover pauses on any input. Mechanisms by platform:
   Windows low-level hooks (`LLKHF_INJECTED`/`LLMHF_INJECTED` plus a session
   tag in `dwExtraInfo`), X11 XRecord correlation with our XTest client,
   macOS event-source fields, Linux evdev/libei device identity. A platform
   without provenance support runs observation-only for destructive actions.
5. **Every destructive action has an approval path**: local HUD Confirm when
   available, otherwise Phoenix's existing approval dispatcher, otherwise it
   is refused. A disabled or unsupported HUD never silently upgrades to
   "proceed". `confirm_policy = never` removes only the *local* review; the
   destructive gate still needs the dispatcher or refuses.
6. **One owner per desktop**: ownership is an OS-level lock (named mutex on
   Windows, lock file elsewhere) plus a `desktop_session` record; a second
   controller is refused with a typed error - never queued and never
   preempting.
4. **Envelopes**: an action carrying a stale observation ID is refused.
5. **Repeat guard**: the 4th identical click within tolerance is blocked.
6. **Policy**: allowed-window list, paste policy, rate limit, and the existing
   Phoenix trust/approval dispatcher.

## Voice pipeline

- Contract: extend `phoenix-speech` with `LiveVoiceProvider`
  (`connect`, `send_audio`, `send_frame`, `events`, `interrupt`, `close`).
- Adapters: `gemini-live` and `openai-realtime` in `phoenix-model-providers`
  (`PV031`, `PV037`).
- Audio I/O: `phoenix-multimodal` gains native mic capture (`cpal`) and
  playback; VAD (energy first, Silero ONNX optional).
- Screen frames come from `phoenix-desktop-native` at a bounded rate.
- This path is additive: the existing wake-word/VAD/STT/TTS WebSocket route
  stays for web clients, and the native desktop session uses the live
  provider only when `live_provider` is configured. Playback and barge-in are
  owned by `phoenix-multimodal` (cpal), not by the API route.
- Reuse `tools.realtime_voice` limits; add `live_provider` selection.

## Testing strategy

- Unit: coordinate mapping (property tests), safety classification, repeat
  guard, envelope freshness, HUD layout, destructive detection, state machine
  transitions.
- Fakes: `FakeDriver` and `FakeOverlay` (DeskDive pattern) for deterministic
  session tests.
- Integration: Xvfb X11 driver test on Linux CI; a labelled Windows fixture
  app for real capture/input; Wayland portal tests only when available.
- End-to-end: the scripted model provider drives a desktop task through
  `phoenix exec`; assert the tool events and the visible change.
- Database: isolated SurrealDB via `powershell/tests/Run-IsolatedDbTests.ps1`.
- Negative tests: stale envelope, disallowed window, MCP cannot clear
  `Reviewing`, takeover pauses, stop releases held keys.
- Benchmarks: Criterion for capture, input ack and HUD encode; record in
  `PHOENIX_PERFORMANCE_BASELINE.md`.
- Gates: the exact commands in `AGENTS.md` (check, rustc `-D warnings`,
  clippy, doc, `--no-default-features`), with `CARGO_TARGET_DIR=C:\phx-t` and
  `-j 1`.

## Phases and acceptance criteria

| Phase | Deliverable | Acceptance |
|---|---|---|
| 0 | Contracts + fakes + state machine | Contract tests pass; no platform code required; no new unsafe |
| 1 | Windows driver + control loop + tools/API | Fixture app driven; stale envelope refused; repeat guard blocks; latencies recorded |
| 2 | HUD (Win32, X11) | HUD absent from captured frames (pixel test); click-through verified |
| 3 | Safety + takeover + Confirm + records | Negative MCP test; held inputs released; records round-trip on isolated DB |
| 4 | Grounding + verification | Property tests on coordinates; `Uncertain` returned instead of guessing |
| 5 | Live voice | Voice session drives one desktop action with the scripted provider; interrupt works |
| 6 | X11 + macOS backends | Xvfb integration test; macOS manual evidence recorded |
| 7 | Wayland (experimental) | Observation works via portal; input documented as unavailable when it is |
| 8 | Hardening, docs, benchmarks | All gates green; evidence in `PHOENIX_LIVE_TEST_RESULTS.md` |

## Risks

- Global hooks need OS permissions; must degrade gracefully.
- A supervised Windows service may not see the interactive desktop; the
  control session may need an interactive-session component.
- Wayland restricts capture and injection by design.
- DeskDive is days old; every claimed behavior is a hypothesis to re-verify.
- VLM grounding accuracy varies; always prefer the OS accessibility tree and
  fall back to vision.
- Build time/binary size: inference stays behind optional features.

## Left to the builder

- Exact placement of desktop repositories (dedicated `phoenix-storage-desktop-repos`
  vs extending existing repos) after reading the storage architecture.
- The precise `SeamRegistry` seam names and manifest permission strings.
- The grounding prompt formats and coordinate conventions per provider.
- The Windows capture upgrade path (GDI vs WGC vs DXGI) after measurement.
- Whether `xa11y` (MSRV 1.88) and `cosmic-text` (MSRV 1.89) are feature-gated
  or the workspace MSRV floor (currently 1.87) is raised - an explicit
  policy decision, not a silent bump.

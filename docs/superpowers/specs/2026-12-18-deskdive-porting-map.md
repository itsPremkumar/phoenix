# DeskDive -> Phoenix Porting Map

- Date: 2026-12-18
- Reference checkout: `C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\DeskDive` (MIT OR Apache-2.0)
- Target: Phoenix plugin family from `2026-12-17-desktop-embodiment-design.md`
- Purpose: tell each implementation worker which DeskDive module informs which Phoenix
  crate, and what must change before the code fits Phoenix.

## Porting rules

1. **Port the design, rewrite the code.** Phoenix forbids new `unsafe` without a
   documented FFI boundary, `unwrap`/`expect`/`panic!`, lint suppression and
   untyped errors. DeskDive uses raw platform FFI and `unwrap` in places; those
   are rewritten behind safe wrappers with `// SAFETY:` comments and typed
   `DesktopError` values.
2. **Keep DeskDive's tests as the behavioral oracle.** Each ported module keeps
   its test cases (renamed, no `unwrap`), because they encode platform edge
   cases (negative-origin monitors, key release order, HUD exclusion).
3. **Copy no file wholesale.** Any copied fragment keeps a NOTICE attribution
   entry; the default is re-implementation against the same behavior.
4. **No hardcoding.** Model names, endpoints, timings and paths move into
   `phoenix-config`; stable constants stay named in one owning module.
5. **Plugin boundaries.** OS calls live in `phoenix-desktop-native`; drawing in
   `phoenix-desktop-hud`; policy and state in `phoenix-desktop-control`;
   model calls behind Phoenix provider plugins.

## Module map

| DeskDive module | Phoenix destination | What changes |
|---|---|---|
| `src/desktop/driver.rs` (`Driver` trait, `DesktopCore`, `Held`, observation history) | `crates/contracts/phoenix-desktop-types` (traits) - already delivered in Phase 0 | DeskDive's trait returns its own `RgbaImage`; Phoenix uses `Observation` with `Vec<u8>` frames and typed errors. Held-input logic moves to the control owner. |
| `src/desktop/x11/` (`capture.rs`, `capture/composite.rs`, `keyboard.rs`, `events.rs`) | `phoenix-desktop-native/src/linux/x11/` | `x11rb` is already in the Phoenix lockfile. Replace `unwrap`s with typed errors; keep MIT-SHM and XTEST paths; XRecord feeds `input_events`. |
| `src/desktop/win32/` (`gdi.rs`, `input.rs`) | `phoenix-desktop-native/src/windows/` | Phoenix already has a Win32 port in `phoenix-computer/src/computer_windows.rs`; merge both, prefer the existing `windows-sys` feature set, keep `xcap` for capture. |
| `src/desktop/macos/` (`screen.rs`, `objc.rs`, `monitor.rs`) | `phoenix-desktop-native/src/macos/` | `objc2`/`core-graphics` from the Phoenix lockfile; ScreenCaptureKit only on macOS 14+. |
| `src/desktop/wayland.rs`, `src/desktop/kwin.rs` | `phoenix-desktop-native/src/linux/wayland/` | Portal + PipeWire capture, `libei` input; observation-only fallback when input is unavailable. |
| `src/desktop/geometry.rs` | `phoenix-desktop-types/src/geometry.rs` | **Already done** in Phase 0 (negative-origin round trip test ported). |
| `src/overlay/render.rs`, `layout.rs`, `mod.rs` (`Overlay` trait, `Scene`, `HudContext`) | `phoenix-desktop-hud` (pure render module) | `tiny-skia` + `cosmic-text`; `OverlayShape` is already the contract. |
| `src/overlay/x11.rs`, `win32.rs`, `macos/`, `native/` | `phoenix-desktop-hud/src/{x11,windows,macos}/` | `winit 0.30` + `softbuffer` for the window; platform tweaks only where winit cannot express click-through/no-activate. |
| `src/control/owner/` (`review.rs`, `feedback.rs`, `dialogue.rs`) | `phoenix-desktop-control/src/{owner,review}.rs` | Keep the state machine; approvals also flow to the Phoenix governance dispatcher and storage records. |
| `src/control/gate.rs` (destructive detection, repeat guard) | `phoenix-desktop-control/src/gate.rs` | **Already specified** in the Phase 0 plan with word lists as one authority. |
| `src/control/{motion,canvas,instant}.rs` | `phoenix-desktop-control/src/` | Eased pointer motion is optional; keep behind config. |
| `src/models/brain/*` (`openai_compat`, `deepseek`, `ollama`, `anthropic`, `responses`, `gemini_live`) | Not ported as crates - Phoenix has `phoenix-ai-providers`/`phoenix-model-providers` | Only `gemini_live`/realtime adapters matter: implement `LiveVoiceProvider` in `phoenix-model-providers` (PV031/PV037). |
| `src/models/motor/grounding.rs`, `vision.rs`, `dexter/` | `phoenix-grounding` | Provider-first (OpenAI-compatible VLM endpoint); `dexter` local engine optional later behind a feature. |
| `src/models/verify/` (`visual.rs`, OS checks) | `phoenix-grounding` | Keep the OS-predicate-first order; VLM verdict second; `Uncertain` never becomes `Failed`. |
| `src/models/speech/openai.rs` | `phoenix-speech` providers | Map to `SttRequest`/`TtsRequest`; live transcription via the realtime provider. |
| `src/audio/` (`native.rs`, `rate.rs`, `linux.rs`) | `phoenix-multimodal` | `cpal` capture + resampling; VAD via `sherpa-onnx` Silero. |
| `src/mcp.rs` (6 tools, out-of-band stop) | `phoenix-mcp` desktop server | Same tool names; keep the priority-stop select. |
| `src/session.rs`, `doctor.rs`, `bench.rs` | `phoenix-cli` diagnostics + control plugin | `phoenix doctor` probes; `bench --json` becomes a Criterion benchmark or a `phoenix desktop bench` subcommand. |
| `deskdive.example.toml` | `phoenix.toml.example` desktop block | Same settings through `ToolsConfig` (DE-02 already added them). |

## Per-worker guidance

- **Windows driver worker (DE-05):** start from `phoenix-computer/src/computer_windows.rs` (Phoenix-native, safe wrappers) and use DeskDive `win32/input.rs` only for held-input and hook behavior. Never add `unsafe extern` blocks that Phoenix's existing code does not already need.
- **HUD worker (DE-06):** port `render.rs` + `layout.rs` first as pure functions with unit tests (no window needed), then the platform surfaces. This keeps the first half fully testable on any host.
- **Control worker (DE-04):** DeskDive's owner is the reference; the Phase 0 plan's tasks 11-15 already encode the acceptance tests (stale envelope, repeat guard, confirm gate, takeover, stop/release).
- **Voice worker (DE-07):** only the live provider adapters and audio plumbing; do not touch the existing web voice route.

## What NOT to take from DeskDive

- Its `unwrap`/`expect` usage and any `unsafe` without a documented invariant.
- Its single-crate layout - Phoenix needs the plugin split.
- Its model routing as a parallel provider registry - Phoenix has one model authority.
- Its Python `engine/` workers as a default path - optional local feature only.

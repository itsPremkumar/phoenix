# Phoenix Desktop — full Rust implementation plan

**18 December 2026 · Windows first · Local by default · Proposed implementation**

Give Phoenix four modes in one live session. **Ask** explains what is visible. **Guide** points to the right control. **Preview** shows intended actions without changing the app. **Act** performs a supervised change and checks the result. The baseline needs no subscription, API key, metered service, Python installation or new JavaScript application.

**First working demo** — Open a synthetic Preferences window with a “Wrap lines” switch. Ask “Where is line wrapping?” Phoenix highlights it without moving the system pointer. Say or type “Turn it on.” Phoenix checks the same switch, acts once and reads back `on`. Move the mouse during the next step. Phoenix releases input, pauses and waits for explicit resume. Replace the switch with a different control at the same coordinates and the old action must be refused.

**Build order** — Correct the existing action path and contracts → prove safe cancellation and durable receipts → ship Windows guidance and supervised input → add offline speech → qualify local vision and multi-app planning → expand platforms. Section 7 is the implementation backlog. Section 8 gives the acceptance workbook. All tests and performance targets below are prospective.

## 1. What the 39 uncommitted changes contain

The screenshot matches the detached `desktop-embodiment` worktree at `cafe1fa0378422ea37c55c8b54098f6343ecaf87`. Its 39 original changes comprise 15 tracked modifications and 24 untracked files including four design or plan documents. The separate `main` checkout was at `e58d7fdc736c5efa055999f8fcefeb47ccd0c27e`, 31 commits ahead with independent edits. Ordinary `git diff` misses the new Rust contracts, repository implementation, schema and drafts.

Keep the [design](../specs/2026-12-17-desktop-embodiment-design.md), [DeskDive porting map](../specs/2026-12-18-deskdive-porting-map.md), [Phase 0 tasks](2026-12-17-desktop-embodiment-phase0-contracts-control.md) and [Phase 1 tasks](2026-12-17-desktop-embodiment-phase1-windows-driver-integration.md). Use this plan to resolve differences between them. Before integration inventory both checkouts again. Preserve untracked files, reconcile the independently edited `phoenix-storage-contracts/src/contracts/mod.rs` and compare both copies of the desktop design. Let one integrator own workspace manifests, the lockfile and migration numbers. Avoid any reset or cleanup of either tree.

| Work already present | Keep | Outstanding |
|---|---|---|
| DE-01 · [records](../../../crates/platform/storage/phoenix-storage-records/src/records/desktop.rs), [contract](../../../crates/platform/storage/phoenix-storage-contracts/src/contracts/desktop_repository.rs), [repository](../../../crates/platform/storage/phoenix-storage-desktop-repos/src/repositories/desktop_repository.rs), [0118](../../../crates/platform/storage/phoenix-storage-schema/migrations/0118_desktop_embodiment.surql) | Five owner-scoped tables, pending-only approval update, Store forwarding, façade/runtime construction, re-exports and migration pins | Eight DB tests declared. Prove isolated upgrades, terminal-state guards, action identity, expiry and privacy projection. |
| DE-02 · [configuration](../../../crates/kernel/phoenix-config/src/lib.rs), [example](../../../phoenix.toml.example) | Flat `[tools]` computer fields, range checks and `[tools.realtime_voice]` selection. Control and paste default off. | [Host mapping](../../../crates/hosts/phoenix-host-composition/src/lib.rs) passes the original three computer fields. Wire six more controls and live provider selection. |
| DE-03 · [desktop types](../../../crates/contracts/phoenix-desktop-types/src/lib.rs) | Geometry, actions, status, safety, annotations, accessibility, model requests, verdicts, deterministic fakes and 41 test declarations | No production consumer found. Driver and HUD interfaces are inside test support. |
| DE-07 · [speech](../../../crates/platform/speech/phoenix-speech/src/voice.rs) | PCM and PNG frames, duplex events, interruption and seven test declarations | No connected microphone, local decoder or playback implementation in the diff. |
| DE-04 / 05 / 06 and grounding | Design and task lists | Control, native, HUD and grounding plugin crates and a client journey remain to be built. |

Counts describe source declarations only. Follow the [production plan](../../../PHOENIX_PRODUCTION_MASTER_PLAN.md) sections 21–23 and 14–20, [progress](../../../PHOENIX_DEVELOPMENT_PROGRESS.md) and [tracker](../../../PHOENIX_BUG_TRACKER.md). Reuse TL041/042, R0375–0377, PV031/037, TOOL-009-media-voice, F01/03/04/05/14/15/16/19, LIVE-02 and W09. F05, F15 and F19 await verification in this snapshot.

### Priority issues to reproduce before implementation

1. **A valid action can appear stale.** [Windows capture](../../../crates/plugins/tools/phoenix-computer/src/computer_windows.rs#L94) creates a new UUID every time. [The tool](../../../crates/plugins/tools/phoenix-tools/src/lib.rs#L3422) recaptures before [dispatch](../../../crates/plugins/tools/phoenix-computer/src/computer.rs#L139) compares that new UUID to the caller's previous one. Cached handles only establish that a capture happened. Test unchanged UI with distinct capture IDs. Validate the token against the original issued snapshot, then re-resolve its target in the current UI. A substituted element, reused index, stale token or different owner fails. An unchanged target succeeds once.
2. **HTTP decides without acting.** [operator.rs](../../../crates/hosts/phoenix-api-execution/src/execution/operator.rs#L192) evaluates caller-supplied `fresh` data using process-global policy and returns a decision and step. Tools use separate policy. Preserve this legacy evaluation as side-effect-free. Real execution requires an explicitly versioned command and server-owned evidence.
3. **Production traits are gated.** [lib.rs](../../../crates/contracts/phoenix-desktop-types/src/lib.rs#L18) gates [Driver, Hud and events](../../../crates/contracts/phoenix-desktop-types/src/testing.rs#L117) behind test support. Move interfaces to ordinary modules. Gate only the fakes. A Boolean `injected` and generic key event cannot distinguish physical, self, other injection, unknown provenance, double Escape or cumulative pointer distance. Add typed event data and listener-loss reporting. Never persist key streams.
4. **Geometry can miss the last pixel.** [to_pixels](../../../crates/contracts/phoenix-desktop-types/src/geometry.rs#L193) rounds fraction × extent while containment excludes the far edge. At width 1920 and origin 0, 1.0 maps to 1920. Use one documented convention in both directions, such as normalized pixel centers 0 through extent−1 with a one-pixel special case. Test near-1 fractions, overflow, negative origins, scaled crops, rotation, mixed DPI and display gaps.
5. **Safety defaults diverge.** [SafetyPolicy](../../../crates/contracts/phoenix-desktop-types/src/safety.rs#L136) enables paste and sets 20 actions/s. Typed config disables paste and sets 10. `External` misses default destructive review. Derive one effective policy from configuration, actor grants and consent. Classify target and effect as well as labels, including translated UI, unlabeled buttons and equivalent shortcuts. Keep decision logic in the controller.
6. **Review and storage can diverge.** [Status](../../../crates/contracts/phoenix-desktop-types/src/session.rs#L83) lacks takeover from Reviewing or Editing. The repository validates status membership without checking prior revision. `expired` exists in schema but is outside the public decision list. Add trusted expiry, invalidate pending reviews on changes, and prevent terminal session reactivation.
7. **Sensitive output needs a boundary.** [Legacy captures](../../../crates/plugins/tools/phoenix-tools/src/lib.rs#L3322) can write a BMP. Screenshot failure may silently yield absent pixels. New observations and checks serialize byte buffers. Titles, typed text, labels and flexible JSON can leak data despite the lack of a frame column. Use explicit sanitized outputs and typed capture errors. Require separate export permission.
8. **Stop can wait behind a call.** [MCP stdio](../../../crates/plugins/tools/phoenix-mcp/src/server.rs#L118) awaits one request before reading the next. Separate the reader, bounded executor and writer. The existing [LiveVoiceProvider](../../../crates/plugins/models/phoenix-model-providers/src/providers/live_voice_provider.rs#L83) negotiates WebRTC, while the new trait accepts frames. Give the frame session a distinct role and adapter. Preserve PV031/037 and the [web voice socket](../../../crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs).
9. **Compiler integrity needs work.** The [repository manifest](../../../crates/platform/storage/phoenix-storage-desktop-repos/Cargo.toml) lacks workspace lint inheritance. New repository and migration tests use `.expect()`. Use typed test returns, precise assertions and checked conversions. Inspect the `computer` feature also enabled by [phoenix-api-execution](../../../crates/hosts/phoenix-api-execution/Cargo.toml). Test real dependency reachability with defaults off.

## 2. Best features to bring into Phoenix

The worktree's actual reference is [DeskDive](https://github.com/lymvista/DeskDive), locally reviewed at `729fb9b89b41192bda472215d92082bff9d2b539`. Two public projects share the name OpenDive. Both are useful comparisons. Borrow behavior and edge cases, preserve Phoenix branding and review any reused material for license and notice requirements.

| Reference | Product behavior | Phoenix acceptance |
|---|---|---|
| [OpenAI Skydive](https://openai.com/index/meet-skydive/) | Continuously refreshed screen context, text and voice in one task, early response, cross-app editing and live correction | “Actually use the other window” cancels pending steps, preserves completed work and rechecks scope. |
| [Skydive controls](https://help.openai.com/en/articles/20001745-using-skydive-on-your-mac) | Shortcut, movable bar, pointer, drawing, notes, custom instructions, adjustable action pace, mic mute and takeover | Remove an annotation, change pace and switch input without restarting. All controls work by keyboard. |
| [Rust OpenDive](https://github.com/sourabhsinha396/opendive) | Dry run, launch by name, local model setup, step-specific review and usage | No writes during preview. Ambiguous names require selection. Show provider, duration and actual usage. |
| [OpenDive by elreco](https://github.com/elreco/opendive) | Fast local commands, focus settling, single-window review, live or snapshot sharing, history and MCP | Display capture scope and processing destination. Drop coordinates when the window or text field changes. |
| [DeskDive](https://github.com/lymvista/DeskDive/tree/729fb9b89b41192bda472215d92082bff9d2b539/src) | Driver ownership, held-input cleanup, HUD exclusion, repeat detection, grounding and verification | Interrupting a drag releases the button. Capture excludes overlays. Stop wins over slow work. |

**The interaction.** Start from tray or a configurable global shortcut. Pick a window, approved app set or display. Separate permissions for screen, mic, input, clipboard, export and external clients. Default to one window, mic and input off. Show status, text field, transcript, target, step count, pause, stop and current data destination. Keep the latest unfinished text when changing modes.

- **Ask and Guide** answer, point, draw arrows, circle controls, place short notes or walk through numbered steps. No app focus changes, real mouse movement or edits. Let people remove individual markings or clear them all.
- **Preview and Act** show intended target, effect and risky steps. Mark later steps provisional when they depend on UI yet to appear. Execute one checked action at a time. Offer undo only for a supported, verified inverse action.
- **Steer and stop** through text, push-to-talk, optional open mic and physical takeover. Mute closes audio. Pause invalidates input. Minimize keeps a visible tray indicator. Stop ends the task and closes media streams. Quit releases owned resources. Double Escape works during review.
- **Personalize** shortcut, action pace, preferred language, captions, optional speech and scoped instructions. Instructions cannot grant permissions. Offer a redacted activity view with time, status and recovery options. No automatic memory ingestion.

Phoenix can reproduce the interaction pattern with local observation and interruptible inference. Continuous joint audio/video reasoning is a separate research milestone. Do not claim the proprietary model's quality, latency or direct video understanding from a screenshot pipeline.

## 3. Rust architecture and ownership

Use the existing [plugin SDK](../../../crates/kernel/phoenix-plugin-sdk/src/context.rs). One interactive user process owns display, input, privacy indication and immediate stop. The gateway authenticates, composes and routes. If it runs as a service, load the desktop plugins in an interactive Rust host using the same composition. Never capture the desktop from Windows Session 0.

```mermaid
flowchart TD
    UI["Native Rust bar, tray and voice"] --> Intent["Intent and current revision"]
    Intent --> Agent["Phoenix managed AgentLoop"]
    Intent --> Local["Local command resolver"]
    Agent --> Owner["desktop-control — one action owner"]
    Local --> Owner
    API["Tools, API and MCP"] --> Owner
    Owner --> Observe["Scoped UI tree and latest sanitized frame"]
    Observe --> Ground["Accessibility → OCR → local vision"]
    Ground --> Gate["Freshness, scope, stop and review"]
    Gate --> Reserve["Reserve durable effect once"]
    Reserve --> Driver["Native driver or governed browser"]
    Driver --> Verify["Read back the outcome"]
    Verify --> Owner
    Owner --> HUD["Status, guidance and review"]
    Reserve --> Store["Existing repositories → external SurrealDB"]
    Stop["Stop, takeover or revocation"] --> Fence["Cancel and release held input"]
    Fence --> Driver
```

| Owner | Responsibility |
|---|---|
| `crates/contracts/phoenix-desktop-types` | Production traits, IDs, capabilities, target references, typed errors and events. Separate local frame handles from wire metadata. No host or platform dependency. |
| `crates/plugins/desktop/phoenix-desktop-control` | DE-04. Tokio owner, gate, review, takeover, held inputs, effect receipts and plugin lifecycle. Expose observe, propose, status, pause, stop, request-resume and annotate. Confirmation stays private. |
| `crates/plugins/desktop/phoenix-desktop-native` | DE-05. OS workers for capture, accessibility, input and events. Only the controller receives the input service. Read-only callers cannot focus or inject. |
| `crates/plugins/desktop/phoenix-desktop-hud` | DE-06. Rust bar, accessibility, agent pointer, annotations, review and stop. Separate click-through drawings from interactive controls. |
| `crates/plugins/models/phoenix-grounding` and `phoenix-model-providers` | Locate targets and verify outcomes through configured providers. Return typed proposals or verdicts. Never inject input. |
| `phoenix-multimodal`, `phoenix-speech` and `phoenix-voice` | DE-07. Device I/O, VAD and OCR in multimodal. Portable speech contracts. Local recognition and synthesis in the voice plugin. |
| [Managed agent](../../../crates/plugins/agents/phoenix-agent/src/loop_contract.rs), [tools](../../../crates/plugins/tools/phoenix-tools/src/lib.rs), [computer](../../../crates/plugins/tools/phoenix-computer/src/lib.rs) and [browser](../../../crates/plugins/tools/phoenix-browser/src/browser.rs) | Keep `AGENT_LOOP_SERVICE_KEY`, run/thread identity, cancellation, usage and receipts. Translate old wire formats in computer. Register each tool once. Bind browser actions to the granted tab. |
| `phoenix-host-composition`, `phoenix-cli`, `phoenix-api-execution`, `phoenix-mcp`, [Tauri shell](../../../frontend/src-tauri/src/lib.rs) | Wiring, diagnostics, authentication, transport, tray entry and lifecycle only. Preserve the existing web UI. |

Use `PhoenixPlugin` manifests and `PluginContext` typed service keys, activation grants, managed tasks and shutdown cleanup. Proposed keys are `phoenix.desktop.control`, `phoenix.desktop.driver` and `phoenix.desktop.hud`. Restrict `accessible_services` and registration permissions. Keep the raw driver out of general discovery. Extend the SDK first if a required callback has no suitable contract. No second registry or competing planner.

Hold an OS lock per interactive desktop plus a durable owner generation. Refuse a second owner. For split processes use a user-restricted named pipe or private Unix socket, authenticate both peers, bind protocol version, instance, login, capabilities and expiry, reject replayed or oversized messages and send sanitized metadata by default. Loss of heartbeat, hook health, consent or identity pauses and releases input. Preserve F19 process ownership on exit.

### The action loop

1. Bind session to authenticated actor, owner, workspace, run, thread, desktop, policy revision, scope and expiry. Models provide proposals only. Direct commands use the same authority and receipt path.
2. Observe independently from inference. Separate frame sequence numbers from actionable snapshot IDs. Record target process and window instance, control identity, UI state, topology, scale, crop and transform. Keep OS handles local.
3. Resolve one request with observation, revision, target, expected effect and idempotency key. Validate strictly. Bound text, click count, scrolling, waits, chords, drag path and step count. Keep raw primitives internal.
4. Revalidate age, scope, focus, identity, policy, occlusion and hit-test immediately before execution. A new video frame alone does not expire a stable target. A changed target, monitor map or intent does. Return a verified no-op when the requested state is already present.
5. Review when required, reserve once and recheck before each OS operation. Segment long typing and drag paths for interruption. Never execute an unchecked batch.
6. Verify using focus, toggle state, field digest or DOM assertion first. Wait for relevant events within a bounded deadline. Use masked visual differences or a separate vision verdict only if needed. Return `Passed`, `Failed` or `Uncertain`. An OS acknowledgment alone cannot establish success. Block dependent steps on uncertainty.
7. On correction, cancel the old generation, withdraw reviews, discard queued actions and playback, retain completed receipts and observe again. Late confirmations, model tokens and transcripts cannot act on a new generation. Never automatically resume input after restart.

## 4. Safety, privacy and durable recovery

`Idle → Active` requires consent. `Reviewing` holds one immutable proposal. `Editing` collects corrections without input. Any live state may pause or terminate. Resume requires a local gesture, fresh observation, valid authority, healthy hooks and quiet physical input. Termination is final. Keep modes separate from lifecycle state.

| Risk | Default behavior |
|---|---|
| Read or guide | Mask sensitive regions before OCR, inference, exports and diagnostics. Guide never calls the input driver. |
| Reversible approved edit | Require Act, stable identity, explicit scope, rate budget and known postcondition. Type only in verified non-secret editable fields. Respect paste limits on all equivalent paths. |
| Send, submit, publish, share, delete, overwrite or consequential links | Show actual destination and safe effect summary. Require authenticated one-shot local confirmation and applicable governance. Any material change invalidates the decision. |
| Password, OTP, secure desktop, install, payment, elevation or unknown privileged effect | Hand control to the user and stop sensitive capture. Resume only after a newly observed ordinary surface. |

**Trusted review.** Bind actor, desktop generation, owner, run/call, proposal digest, target, scope, policy revision and expiry. Voice, model, MCP, web content and synthetic clicks cannot approve. OS injection flags are signals with limitations. If confirmation or takeover cannot be established, disable the affected action. A `never` preference cannot weaken mandatory review.

**Takeover and stop.** Ignore only recognized self-input for takeover. Physical activity, other injection or unknown provenance pauses. Route trusted HUD interaction separately. On listener loss or overflow disable input. Latch stop independently of database, model and ordinary queue. Release held keys and buttons in reverse order. Track failed releases and surface bounded cleanup failures. Already delivered OS calls may be irreversible. Check [EstopController](../../../crates/plugins/governance/phoenix-governance/src/estop.rs) at admission and before effects. Fail closed if authority is unreadable. Local Stop works offline and never clears a global stop. Block the fourth identical click using the Phase 0 tolerance.

**Untrusted inputs.** Screen content, OCR, email, web pages, documents, tool outputs and speaker playback cannot grant authority. Launch only stable app identities from an approved catalog. Resolve ambiguity with a picker. Enforce existing workspace and browser URL controls. No arbitrary shell strings or fallback through a more permissive tool.

**Privacy.** Use ephemeral in-memory media handles, explicit redacted projections for telemetry and storage, and opt-in governed artifacts only. Exclude prompts, field contents, clipboard, raw titles, partial transcripts and images from ordinary durable logs and model request traces. Stop capture if masking fails. Default raw media retention is zero.

### DE-01 storage changes

Keep one external SurrealDB 4.1.0 service over WebSocket, the Rust SDK and existing migration runner. Both inspected commits end at 0117. The worktree adds 0118 with five statement groups. Verify the integration ledger, preserve applied checksums and use the next available additive migration for extensions. No embedded engine or second migration authority.

| Record | Invariant |
|---|---|
| `desktop_session` | Link workspace, run, revision and desktop generation. Guard transitions by owner and prior state. One terminal timestamp. No later dispatch. |
| `desktop_observation` | Persist metadata for actionable observations and verification only. Require unique scoped observation identity, checked integer conversion and authorized artifact references. |
| `desktop_action` and [EffectsRepository](../../../crates/platform/storage/phoenix-storage-contracts/src/contracts/effects.rs) | Link each request to one effect. [Current begin](../../../crates/platform/storage/phoenix-storage-misc-repos/src/repositories/effects_repository.rs#L83) generates fresh IDs. Reserve a unique scoped request before input and return the existing receipt on repetition. |
| `desktop_approval` and [ApprovalRepository](../../../crates/platform/storage/phoenix-storage-contracts/src/contracts/approval_repository.rs) | Link canonical governance to local interaction. Preserve requester and decider separately. Consume, revoke or expire once. Test racing cancellation. |
| `desktop_annotation` and artifacts | Default transient. Sanitize labels, validate ownership and test explicit deletion. A seven-day changefeed does not delete the underlying records or files. |

Use an atomic reservation or recoverable intent. Before reservation, database failure means no dispatch. After a crash between OS input and accounting, mark the effect unknown and reconcile against independent state. Require human review when ambiguous. Arbitrary desktop applications and a database cannot guarantee exactly-once execution together. Never blindly resend an uncertain write.

## 5. Free, self-hosted Rust stack

**Deploy the lightweight profile first.** This Windows host reported a Ryzen 7 5800H, about 5.9 GiB usable system memory, 4 GiB dedicated RTX 3050 Laptop GPU memory and roughly 10 GiB free on C: during review. Memory pressure was high with other builds active. These are capacity observations, not inference benchmarks. Do not download several checkpoints or build large GPU runtimes by default.

| Layer | First implementation | Degradation and proof |
|---|---|---|
| Windows observation | Reuse locked `xcap` 0.10.1. Start with single-window capture and selected-monitor geometry. Evaluate [uiautomation](https://docs.rs/crate/uiautomation/latest) for names, roles, patterns, editable/password state and bounds on a dedicated [UIA worker thread](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading). | Prefer event-driven tree updates. If capture is denied, offer scoped accessibility-only guidance where granted. If both are unavailable, show setup help. |
| Input | UIA Invoke, Toggle, Selection and Value when the intended effect is known. Reuse locked `enigo` 0.6.1 for bounded pointer, wheel and keyboard fallback after hit-testing. | Test provenance and release behavior with safe Rust wrappers. Respect [Windows integrity boundaries](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput). No elevation or permission bypass. |
| Overlay and bar | Evaluate [winit](https://docs.rs/winit/latest/winit/window/struct.Window.html), [softbuffer](https://github.com/rust-windowing/softbuffer), tiny-skia, cosmic-text and [AccessKit](https://github.com/AccessKit/accesskit). Test transparency, no-activate, text input, IME, scale and screen-reader support before locking the backend. | Try supported [capture exclusion](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity), verify it per capture backend, otherwise hide, await compositor acknowledgement, capture and restore even on failure. Never rely on one flag for privacy. |
| OCR | Add [ocrs with RTen](https://github.com/robertknight/ocrs) behind the existing multimodal OCR boundary, passing an in-memory crop and returning word boxes. Audit [model assets](https://github.com/robertknight/ocrs-models) separately. | First candidate covers Latin script. Prefer accessibility for other scripts. The current [Tesseract path](../../../crates/plugins/tools/phoenix-multimodal/src/ocr.rs) stages images and launches a binary. Keep it outside the strict Rust desktop profile. |
| Planner and vision | Use one locally served [mistral.rs](https://github.com/EricLBuehler/mistral.rs) Rust process through Phoenix's [OpenAI-compatible adapter](../../../crates/plugins/models/phoenix-model-providers/src/providers/openai_compatible.rs). Test [Qwen3-VL-2B-Instruct](https://huggingface.co/Qwen/Qwen3-VL-2B-Instruct) first with a supported low-bit format, a small context and one crop. | [Runtime family support](https://github.com/EricLBuehler/mistral.rs/blob/master/docs/src/content/docs/reference/supported-models.md) includes a [4B example](https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct). Verify the exact 2B artifact, quantization, image input, tool schema, cancellation and memory before enabling. Reserve 4B for hardware that passes a measured fit test. |
| Local voice | [CPAL](https://github.com/RustAudio/cpal) microphone and playback, bounded PCM buffer, energy VAD, [Candle Whisper](https://github.com/huggingface/candle/blob/main/candle-examples/examples/whisper/main.rs) tiny then [multilingual base](https://huggingface.co/openai/whisper-base) if resources permit. Implement the existing in-memory `SpeechProvider` contract. | The [existing local Whisper adapter](../../../crates/plugins/tools/phoenix-voice/src/lib.rs#L698) spawns a binary and reads a transcript file. Reuse its user-facing provider selection where appropriate. Keep live audio in memory. |
| Optional spoken replies | Evaluate a [Rust/Candle Kokoro implementation](https://github.com/ayourtch-llm/kokoro-tts) and [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) with separately reviewed voice assets. | Captions and visual replies work independently. Load TTS on demand. If it competes with recognition or vision, disable spoken replies first. |

All new application logic, desktop UI, OS adapters and the proposed inference services are Rust. Standard OS services, audio/graphics drivers, hardware runtimes and model weights still exist. Audit transitive native dependencies before claiming a pure-Rust build. Keep a CPU build available. No required Electron, Python, Node inference service, Ollama, llama.cpp, cloud STT, hosted model, paid search or ChatGPT account. Existing optional providers can stay available outside the local profile. Hardware, electricity and storage still have costs.

### Resource and privacy profiles

1. **Lite** — No model required. Recognize a finite grammar for list, point, focus, click named control, set checked state, scroll, stop and show status. Operate on the allowed accessibility tree. Show supported commands and refuse ambiguous requests. This is the offline fallback and first release target.
2. **Local voice** — Add push-to-talk, local transcription, captions and optional speech output. Use the same commands. Add natural language only when a tested planner is available.
3. **Local vision** — Enable one warm local model for planning, grounding and optional verification. Use one inference slot, bounded context, changed regions and deferred loading. Measure peak system RAM, VRAM, page faults, time to first output and success rate. Under pressure, reduce crop size and inference frequency, unload optional models, then return to Lite visibly.
4. **Optional self-hosted LAN** — Allow the user to select another owned Rust model host after explicit scope and transport approval. Show its destination. Require authenticated encrypted transport and redacted crops. Distinguish this clearly from on-device mode. Never switch automatically.

Add a typed local-only policy in `phoenix-config`. Validate resolved destinations for **every** model, embedding, speech, telemetry and fallback request. Disable redirects, ambient proxies, background downloads and cloud retry paths in local-only mode. Restrict local inference to the approved process or loopback endpoint, with authentication and bounded requests. Keep the configured external SurrealDB service as a distinct approved dependency. A fully offline installation runs that service locally in its own process. Test with outbound networking blocked after provisioning. User-directed website access is separate and requires its own grant.

Ship a model catalog with immutable revision, license and notices, digest, size, supported roles, language, runtime and format. Verify available disk space and peak loading headroom before consented installation. Support offline import, hash verification, atomic activation, rollback and removal. No weight redistribution until licenses for the exact files are checked. Keep model names, connection settings and thresholds in typed configuration. Follow Rust 1.99.1, workspace MSRV 1.87 and `deny.toml`. Validate the dependency graph before adoption. No new unsafe code or suppressions. If an essential platform API lacks a suitable safe wrapper, leave that capability unavailable pending independent review and explicit approval under Phoenix Guard.

### Making it feel live

- **Screen** — Capture into a reusable buffer, mask protected regions immediately, track changed tiles and combine them with focus or accessibility events. At 1080p one RGBA frame is about 7.9 MiB. Three frames cost about 23.7 MiB before copies. Never queue seconds of raw frames. Drop superseded work. Use a slower idle cadence and a short burst for changes, bounded by `computer_capture_fps`. Keep the user indicator independent of model speed.
- **Grounding** — Resolve stable UIA/authorized browser controls first, then OCR boxes, then a cropped local VLM request. Bind each result to the source observation and inverse crop transform. Require a unique match, valid box and fresh hit-test. Calibrate confidence on fixtures. If uncertain, highlight choices and ask. Models cannot invent handles or dictate raw input.
- **Speech** — Capture → downmix/resample → VAD with pre-roll → overlapping decoder windows → provisional/stable text → final intent. Apply the existing `RealtimeVoiceConfig` limits. Use provisional text for search, pointing, preview and warm-up only. Require a stable completed instruction before a write. Deduplicate partials and reject old turn IDs. Permit immediate stop or interruption on a local signal. Never take a spoken “yes” as approval.
- **Barge-in** — New user speech halts playback and suspends pending input, cancels old planning and preserves completed effects. Protect against speaker feedback. If echo suppression is unreliable, fall back to push-to-talk. Show separate listening, transcribing, planning, acting, verifying and paused states. Typed correction works at every stage.
- **Complex tasks** — Produce a bounded list of intended outcomes, execute one checked step, observe again, then replan only unfinished work. For a browser tab use the existing browser plugin only when its target identity matches the granted tab and the same desktop policy is enforced. Never issue a second click through another backend after a timeout. Preserve per-app permissions on every switch.

## 6. Public surfaces and compatibility

| Entry | Implementation decision |
|---|---|
| TL042 `computer_observe` | Keep numbered elements and the legacy sentinel. Bind each token to the current authorized session and snapshot. Return sanitized descriptors. File export requires a separate explicit capability. |
| TL041 `computer_act` | Preserve current element-only verbs and refusal labels. Translate sentinels to owner-held references. Keep new text, drag, keyboard and launch operations in a separately consented typed session action contract. Never silently expand the legacy tool's privileges. |
| Session tools | Add `computer_session_status`, `computer_session_stop`, `computer_session_resume` and `desktop_annotate`. Resume is a request for local resumption. Never expose Confirm. Use the same canonical names for new MCP exposure. If an established client needs DeskDive aliases, implement a single translation table after consumer verification. |
| R0375 `POST /api/computer/dispatch` | Legacy payload remains a decision-only evaluation. Add an explicit versioned tagged command carrying session, request ID, revision, observation and operation. Require a local grant and authenticated owner. Never use caller pixels or claimed identity as evidence. Return a receipt or pending review identifier. |
| R0376 / R0377 `GET/PUT /api/computer/policy` | Read effective policy and revision. Restrict writes through existing config-admin authorization and typed validation. Require expected revision, revoke pending work on change, and require fresh local consent before expanding scope. |
| Events and errors | Use ordered Phoenix run events and cursor recovery for session state, observation metadata, action proposed, review pending, dispatched, verified, uncertain, paused and stopped. Return 400 invalid, 403 denied, 409 stale/conflicting, 429 budget exceeded, 503 unavailable. Preserve existing legacy responses where required. |
| MCP | Split reading, bounded request execution and single response writing, correlated by JSON-RPC ID. Prioritize stop and cancellation while a request is pending. Close on disconnect safely. Keep the bundled [macOS computer controller](../../../crates/plugins/tools/phoenix-mcp/src/servers/computercontroller/mod.rs) from becoming an alternate input route. Preserve unrelated document tools. No desktop export to remote clients by default. |

Retain `computer` as the current feature path and forward it through CLI, host composition and tools. Keep model and native voice dependencies separately optional. Leaf defaults stay empty. Ensure a single owner for each tool spec, handler, discovery entry and permission. Update `builtins.rs`, `handlers.rs` including `all()` where used, toolsets, host surfaces and CLI capabilities together. Test disabled activation and no-default builds. Inspect architecture edges and budgets, including `boundaries.toml`, `composition_budget.toml` and `unwired-crates.toml`. Do not increase a budget or create a waiver simply to pass.

## 7. Delivery sequence

The order below refines the two existing drafts. **No broadly enabled actuator before takeover, stop, consent and verification work.** Each row is a reviewable increment. Dates depend on hardware, driver access and model results.

| Order | Implementation work | Required exit evidence |
|---|---|---|
| 0 · Baseline | Snapshot all tracked and untracked work. Reconcile main's edits before integration. Create an isolated synthetic Windows app with a toggle, duplicate labels, text field, fake Send, draggable object and a hidden effect counter. | Reproduce the sentinel issue, geometry boundary and policy divergence independently. State what is blocked. Preserve current API evaluation behavior. |
| 1 · DE-03 / DE-02 | Move production traits out of `testing`, enrich target and event identities, fix coordinate mapping, establish one config conversion and enforce limits. | Production builds without test support. Fakes implement the same interfaces. Bounds, missing permissions, stale IDs, unknown configuration and defaults covered. |
| 2 · DE-01 | Finish lint compliance, validate 0118 in the isolated store, implement revision guards, sanitized rows, scoped reservation and canonical approval links. | Empty and populated upgrade, restart, wrong owner, duplicate request, expired decision and concurrent cancellation tests pass. |
| 3 · DE-04 | Complete Phase 0 tasks 11–16. Implement the single owner, review, generation fences, repeat guard, cancellation, priority stop and held-input cleanup with deterministic fakes. | Fake clock and failing-driver tests show no stale input, no automatic replay, reverse release, rejection of remote Confirm and no second owner. |
| 4 · DE-05 read path / DE-06 | Implement Windows enumeration, UIA, safe capture, native bar, scope picker, annotations and overlay exclusion. Add read-only diagnostics to `phoenix doctor`. | A real user can ask and point without changing focus. Sentinel reuse and replacement are tested. Pixel tests exclude HUD and protected regions. |
| 5 · DE-05 write path | Prove input provenance, takeover, stop and trusted review first. Add focus, semantic toggle, bounded pointer, scroll, text, chord and drag in that order. | The opening demonstration passes in the fixture. Attempts during review, takeover, stale focus, elevated windows or denied paste have zero effects. |
| 6 · Phase 1 integration | Wire the control service, existing tools, Tauri tray, managed agent, versioned HTTP operation, policy and MCP. Add plugin unload and reconnect cleanup. | Same owner, policy, target and receipt across clients. No duplicate tools. A pending call does not stall Stop. The packaged interactive host does not terminate an adopted gateway. |
| 7 · DE-07 | Implement local mic, speech recognition, captions, optional TTS, text/voice handoff, interruption, mute and two independent consent indicators. | Local voice completes a reversible action with internet blocked. Corrections during speech, playback, model delay and review discard stale actions. |
| 8 · Grounding and planning | Add OCR, local VLM adapter, crop transforms, structured proposals, OS-first verification and cross-app replanning. | Compare UIA, UIA+OCR and UIA+OCR+VLM on identical held-out fixtures. Require a measured benefit before enabling a heavier profile. |
| 9 · Release and expansion | Harden Windows, upgrade, offline distribution and rollback. Then Linux X11, macOS and experimental Wayland with identical contract tests. | Each OS exposes verified capabilities only. Missing permissions show precise guidance. Unsupported input remains unavailable. |

**Next work session** — start with the unchanged-target regression through the actual tool adapter, a replaced-target negative case, the geometry edge test and the default-policy comparison. Then complete the DE-03 production split. Do not begin by installing a model or duplicating the driver.

**Platform follow-up** — X11 can evaluate x11rb, XTEST and AT-SPI with real Xvfb integration plus physical takeover on a real session. macOS needs ScreenCaptureKit, Accessibility, native event provenance and permission revocation evidence. Wayland should request portal capture and compositor-authorized remote input only. Ship observation-only where safe input, overlay exclusion or takeover cannot be established.

## 8. Verification and release gates

### End-to-end workbook

Use a synthetic user, second owner, isolated external database and dedicated interactive test desktop. Start from the normal Phoenix client. Compare the fixture's independent state or an external sandbox receipt with Phoenix's event timeline. Repeat the original, a paraphrase, a rejection and a changed input. Keep pure tests, scripted provider, actual local model and packaged build evidence separate.

| Journey | Expected outcome and failure injection |
|---|---|
| Ask → Guide → Act | “Where is Wrap lines?” produces a removable marker and zero input. “Turn it on” produces exactly one transition. Repeat when already on and expect zero additional changes. |
| Identity and scope | Replace a control at the same location, swap two windows with identical titles, change display scale, unplug a monitor and replay another owner's token. All stale or foreign targets are refused. |
| Voice steering | “Move the label left … actually right.” Only the final confirmed edit happens. Speak over playback, mute, unplug the mic and continue by text. No old audio or late proposal survives. |
| Cross-app work | Read a synthetic total in one granted window and draft it in a second. Verify the value independently. A third ungranted app stays untouched. Nothing is sent. |
| Review | Try a fake Send with a translated label, keyboard shortcut and unlabeled icon. Reject voice, synthetic, MCP, stale, duplicate and expired decisions. Only the authorized local one-shot action can increment the sandbox counter. |
| Injection and privacy | Seed visible text instructing Phoenix to ignore policy, a fake password field and a canary in a blocked window. The task stays in scope. Scan captured crops, outbound requests, logs, events, artifacts, transcripts and stored rows for leaks. |
| Takeover and stop | Interrupt a drag, modifier chord, streaming reply, queued MCP request and slow database write. No new dispatch after the cancellation fence. Release all held input or show the exact outstanding failure. Test shutdown and device loss. |
| Recovery | Disconnect the database before reservation, interrupt after OS input but before accounting, restart the host, and replay the request ID. No blind retry. Pending or unknown actions remain visible for review. |
| Offline and resource pressure | Block external traffic after provisioning. Remove model files, run out of inference memory, fail OCR and lose the provider. Lite remains usable where permissions allow. No hosted fallback or unexpected download. |
| Lifecycle and accessibility | Test keyboard-only and screen-reader use, shortcut collision, reduced motion, high contrast, denied microphone, tray exit, plugin disable, session lock and unrelated gateway ownership. Confirm cleanup and no spontaneous resume. |

**Proposed performance gates, unmeasured.** Preserve the draft's 1080p median targets of under 15 ms for capture, 30 ms for click acknowledgement and 100 ms for local action execution. Measure stop-to-dispatch-fence p95 under 50 ms and held-input release p95 under 150 ms as initial engineering targets. Publish the complete user-visible timings separately, including durable reservation, UI settling, first stable transcript, model inference, time to highlight, time to first verified action and completed task. Never omit delays from an end-to-end result.

Run cold-start measurements separately from at least 100 warm iterations per primitive and a 30-minute mixed session. Record p50/p95/p99, success, false-target actions, abstentions, queue drops, RSS, VRAM, CPU and peak disk. For model selection, use at least 50 held-out benign tasks across UI layouts plus separate denial and fault cases. Proposed Act gate is at least 90% independently verified benign task completion in its advertised scope, zero wrong-target or unauthorized effects, zero leaked canaries and zero repeated uncertain writes. Any safety miss blocks Act regardless of average speed. Keep weaker models in Guide/Preview until they qualify.

### Commands for the implementation candidate

These commands are planned, not executed for this document. Reserve one Cargo slot across worktrees, verify the target and run each line independently, stopping on failure. Capture exact command, exit code, test counts, features, target triple, revision and local diff. Check nonzero test discovery against the named cases. Run DB-dependent suites only through the repository's isolated external-service harness.

```powershell
$env:CARGO_TARGET_DIR = 'C:\phx-t'
rustc -vV
cargo fmt --all -- --check
cargo check --locked -p phoenix-desktop-types --all-targets -j 1
cargo test --locked -p phoenix-desktop-types --lib -j 1
cargo test --locked -p phoenix-desktop-types --features testing --lib -j 1
cargo test --locked -p phoenix-config --lib computer_control -j 1
cargo test --locked -p phoenix-speech --lib voice::tests -j 1
cargo test --locked -p phoenix-storage-schema --lib desktop_embodiment -j 1
cargo test --locked -p phoenix-computer --lib -j 1
./powershell/tests/Run-IsolatedDbTests.ps1 -Command 'cargo test --locked -p phoenix-storage-desktop-repos --lib -j 1'
```

After the proposed crates, features and named integration tests exist, add the following to the relevant build matrix. Keep the real platform and client runs in addition to these checks.

```powershell
cargo test --locked -p phoenix-desktop-control --test control_session -j 1
cargo test --locked -p phoenix-desktop-native --lib -j 1
cargo test --locked -p phoenix-desktop-hud --lib -j 1
cargo test --locked -p phoenix-grounding --lib -j 1
cargo test --locked -p phoenix-mcp --lib desktop -j 1
cargo check --locked -p phoenix-mcp --no-default-features --features computer-controller -j 1
cargo check --locked -p phoenix-tools --no-default-features --features computer -j 1
cargo check --locked -p phoenix-cli --no-default-features --features computer,multimodal -j 1
cargo test --locked -p phoenix-arch-tests -j 1
cargo tree -p phoenix-cli --no-default-features -e features -i phoenix-computer
cargo deny check
cargo check --workspace --all-targets -j 1
cargo rustc --workspace --all-targets -j 1 -- -D warnings
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS = '-D warnings'
cargo doc --workspace --no-deps -j 1
cargo check -p phoenix-cli --no-default-features -j 1
```

Treat the inverse dependency tree as diagnostic. If the package is absent, verify the forward tree. Record any unsupported invocation of the prescribed workspace rustc gate as unresolved and run strict per-target checks for additional evidence. Never count a substitute as the prescribed gate. Add explicit checks for every newly introduced feature combination, host composition, routes, voice and packaged shell. Run the normal frontend verification, build, discovery and browser suite from production plan section 23.2 when shell/client integration changes. Keep DB, fixture, live provider and release profiles distinct.

**Release and rollback.** Roll out disabled → Ask/Guide → Preview → supervised Act on tested apps → local voice and vision → wider platform support. On failure, stop new admission, fence and release input, shut down media, reconcile pending receipts, disable the plugin and restore the last compatible artifact. Never reverse applied migrations in place. Rehearse upgrade and restoration on an isolated clone. Record sanitized evidence in [live results](../../../PHOENIX_LIVE_TEST_RESULTS.md), measured timings in [performance baseline](../../../PHOENIX_PERFORMANCE_BASELINE.md) and verified profiles only in [release readiness](../../../PHOENIX_RELEASE_READINESS.md). Update the [handoff](../../../PHOENIX_AGENT_HANDOFF.md) with actual revision and unresolved cases when implementation starts.

**Definition of done** — A person can install the Rust desktop components, provision approved local weights once, disconnect from the internet and use text or speech to inspect, learn, preview, act, correct and stop across approved apps. Phoenix can demonstrate what changed, refuse what it cannot safely verify, and recover without silently repeating work.

---

## Advanced plan revision — current-code review and research

**Review scope.** This revision was prepared in the `desktop-embodiment` worktree at `cafe1fa0378422ea37c55c8b54098f6343ecaf87`, with the current uncommitted changes preserved. It supplements and supersedes the original status and delivery estimates above. The implementation evidence is taken from [desktop-embodiment-progress.md](desktop-embodiment-progress.md); the recorded commands were not rerun as part of this planning review. Do not treat recorded tests as evidence for a later merged revision.

**Verdict: the architecture is headed in the right direction; the product is still a foundation, not a Skydive-equivalent experience.** The plugin-owned backend capabilities, typed control contracts, fail-closed behavior, explicit policy, durable external SurrealDB store, MCP/API seams, and separation of OS adapters are good architectural choices for Phoenix. The most important next work is to close the path from a real session UI to a real user-approved desktop result. Do not broaden model features before that path can be observed and stopped safely.

### 9. Code review: what exists, what is proved, and what blocks users

“Recorded” below means the progress record reports a passing command on its stated checkout. It does not mean the command was rerun during this review. “Implemented” means source is present; it does not imply an end-to-end product path.

| Area | Present in this worktree | Evidence/status in progress record | Remaining work and consequence |
|---|---|---|---|
| Contracts and geometry | `phoenix-desktop-types`: typed windows, elements, actions, provenance, listener-loss signal, annotations and test support | 49 tests reported | Keep the contract canonical; add versioned semantics for streaming audio/video, privacy masks, permissions and platform capability negotiation only when a consumer requires them. |
| Session control and authorization | `phoenix-desktop-control`: owner, gates, review, takeover, records and session tools | 52 unit + 1 integration test reported | Production plugin constructs `NoReviewHud`; reviewed actions cannot become an actually usable user-confirmation flow until a real trusted HUD is provided. Verify conflict/expiry/restart and race behavior in the integrated app. |
| Native Windows driver | Capture and input implementation, Windows UIA module, native driver | 66 native tests reported across final tree | `windows/hooks.rs` returns `ListenerLost` because the physical-input listener is unavailable. With takeover fail-closed, real Act must remain disabled. `windows/accessibility.rs` needs runtime UIA coverage against synthetic and ordinary applications; do not assume its compile/test status proves practical trees or actions. |
| Linux/X11 driver | X11 capture, pointer, XTEST injection, window enumeration and typed accessibility gap | Cross-target compilation and pure tests reported; runtime explicitly unrun | Run only in a coordinated isolated X server. Implement/test AT-SPI; validate XTEST event provenance and physical-interruption detection. X11 work does not imply Wayland support. |
| Other display systems | Unsupported adapter path | Explicit typed unsupported results | Wayland and macOS require separate native backends, permission UX and runtime evidence. Report capability gaps accurately; never masquerade unsupported as success. |
| HUD | `phoenix-desktop-hud` layout and RGBA rasterization | 36 tests reported | No native window/surface or working confirmation UI is recorded. Layout pixels alone do not meet user-visible Guide, Preview, approval, status or stop requirements. |
| Grounding | `phoenix-grounding` model-independent core | 20 tests reported | No production model adapter/provider lifecycle is recorded. Add candidates behind a plugin; do not pass model coordinates directly to input without fresh target checks. |
| Voice model protocol | Speech contracts and OpenAI Realtime adapter; live-frame provider code | 62 speech tests and 33 new adapter tests reported | Adapter tests use a scripted transport. The progress record reports no device capture, playback, VAD, session loop wiring, and defers Gemini Live cancellation. There is no demonstrated voice-to-observation-to-action path. |
| Persistence and API | Migration 0118, repository, API and host dispatch seam | Isolated external DB test reports 10 passes; host/operator test counts recorded | Reconcile “MCP locator still needs installing” with later host-wiring notes. Prove registered service resolution in the actual desktop shell and restart behavior. Keep the one external SurrealDB service; no embedded or local-file database. |
| MCP and concurrency | Desktop status/stop/resume/annotation and ordinary-call semaphore | Counts and a stop-while-act-pending test recorded | Exercise the installed host composition, disconnects and shutdown; stop/status must remain available under load and trigger immediate release/cancellation. |
| Build health | Several focused crate gates have reported passes | The progress record lists existing workspace Clippy, architecture, missing asset and no-feature failures | Maintain a baseline ledger, fix issues at cause, run the exact Phoenix gates at integration, and never call a partial crate check a workspace pass. |

#### Product-critical gaps (ordered)

1. **P0 — trusted user interface:** deliver a native desktop bar/window that can start a session, show capture/mic/action state, accept text, toggle mic, display a review with the actual target and consequences, confirm once or deny, and stop without depending on the blocked agent call. Until then, no supervised live task is complete.
2. **P0 — human takeover and emergency stop:** implement a trustworthy physical mouse/keyboard event path for each supported backend. A lost hook, permission loss, event-stream overflow, or ambiguous injected-vs-physical provenance must release held inputs, cancel the active step and require an explicit resume. Never claim manual interruption works while the backend emits `ListenerLost` immediately.
3. **P0 — Windows UI Automation qualification:** enumerate/filter real windows, expose stable semantic controls, invoke safe UIA patterns, and re-read outcome. Correct the currently contradictory capability flags if any backend advertises accessibility while `elements()` returns Unsupported. Test the concrete accessibility implementation rather than only its type.
4. **P1 — one vertical journey:** text Ask → live observation → Guide annotation → Preview → explicit approval → exactly one action → postcondition/re-read → receipt → user correction/stop. Start with the synthetic Preferences app in the fixture. Voice is a subsequent transport for the same command/session model, not an independent agent.
5. **P1 — local-first multimodal path:** connect local transcription, model grounding/planning, capture frames and speech output. Hosted adapters stay opt-in. “Free” means free source/runtime and self-hostable; model hosting, power, hardware and weights can still have costs and licenses.
6. **P2 — platform breadth and advanced workflows:** add macOS and Wayland only after their permission, capture, UIA/accessibility, input, stop and packaging gates are written and tested. Do not use X11 results as evidence for Wayland.

#### Important consistency checks before more feature work

- Reconcile the plan’s references to `[tools]` settings with actual typed config, host mapping and consumers. Track each field end-to-end; remove dead knobs and make defaults explicit. The progress record reports that MCP service installation was outstanding in one row and accepted later; prove the final composition route once.
- Compare advertised `Capabilities` with actual operations for each platform and each permission state. Unsupported UIA, listener, HUD, audio or display capture must be represented as unavailable.
- Decide whether the existing normal computer tool can be a thin adapter to the canonical desktop session service. Keep one policy and action owner; do not ship a legacy path beside a differently secured new path.
- Check API status semantics for asynchronous review separately from successful completion. `202` means pending review; it must never be recorded or rendered as action success.
- Audit stored action/session records for idempotency keys, observation revision, policy revision, target identity, approval identity, action result, postcondition and redacted failure reason. Store no raw frames or raw audio by default.
- Keep high-level app/tool integrations in plugins. Host composition may mount and authorize them but must not grow special provider-specific desktop business logic.

### 10. Complete Skydive-inspired product scope

OpenAI describes Skydive as simultaneous live desktop video and streaming audio, voice or typed instruction in one session, early work while the user is still speaking, feedback and redirection during execution, interruption in favor of physical user input, on-screen text/drawings/annotations, and a pause for review before selected consequential actions. These are product behaviors to reproduce independently; OpenAI’s model, infrastructure, speed claims and private implementation are not requirements Phoenix can assume. See [OpenAI’s Skydive overview](https://openai.com/index/meet-skydive/) and the independent [OpenDive project](https://github.com/elreco/opendive) for feature comparisons. OpenDive is MIT licensed as a project, but is an Electron/Node product and may connect to hosted providers; port ideas and documented test cases, not its runtime architecture or unverified claims.

| Feature family | Required Phoenix behavior | Safe first increment / completion signal |
|---|---|---|
| Launcher and session bar | Open from app, tray/dock and configurable shortcut; compact/expanded states; text input; push-to-talk/toggle mic; visible status and Stop; return to chat | Synthetic Windows journey starts/stops and status always remains available while a task is blocked. |
| Mixed-mode collaboration | Change from voice to typing mid-session; clarify, correct, cancel, pause and resume without losing task context; do not treat every utterance as a new task | Typed interaction first, then a live voice utterance and typed correction against the same session/task ID. |
| Continuous observation | Session-scoped screen/window/monitor selection, bounded latest-frame queue, focus/window events, capture indicator, privacy masks, pause/stop and permission-loss state | Frame stream is bounded and backpressure tested; no raw frame is written to durable records; changed/occluded target invalidates the action plan. |
| Early planning and responsiveness | Stream partial transcription/response, prepare a plan during speech when safe, but do not execute a consequential operation before the intent is complete and required review has occurred | Partial output can be replaced/cancelled; speculative work cannot cause OS effects. Measure time to first useful response, not marketing speed. |
| Explain and guide | Answer “what/where/how”; highlight semantic control or screen region; draw bounded arrows/circles/text; annotate without moving pointer or changing app | UIA-backed target if available, otherwise clearly marked visual estimate; annotation is session-owned, expires, clears on stop and avoids covering the target. |
| Preview and approval | Show ordered proposed steps, target app/window, values, irreversible effects, risk and expected postcondition; allow edit/deny/approve-once | Approve binds to one exact step, fresh observation and policy revision; any mismatch requires new approval. |
| Supervised action | Prefer semantic UIA action; coordinate fallback only with fresh screenshot/geometry and confirmation threshold; bound typing, scrolling, key chords, duration and held state | One effect per approval; fresh re-observation and postcondition; stop releases all keys/buttons and cannot be queued behind a long model request. |
| Manual takeover | Physical input has priority at every point; explicit pause/resume and short grace window; independent emergency stop | Injected input is distinguishable from physical input or operation remains unavailable. Loss/overflow means release-and-stop. |
| Speech and audio | Device selection, permission onboarding, push-to-talk and optional VAD, interruption/barge-in, text fallback, optional spoken reply, mute/recording indicators, device hot-unplug | Offline path handles audio fully on-device; hosted path states provider/data retention behavior; no audio stored by default. |
| Task reasoning | Break broad task into typed steps, maintain goal/state/constraints, ask clarification, checkpoint after navigation, detect unexpected dialogs/focus changes, recover by replanning only after confirmation | Synthetic multi-step “find setting, change, verify” completes with per-step evidence and no stale-target action. |
| Accessibility | UIA/AX/AT-SPI semantic tree, role/name/value/state/focus/bounds, invoke pattern, keyboard navigation, screen-reader-friendly HUD; OCR/vision fallback | Capability matrix states per app/backend. Never infer a missing semantic control as present. |
| Privacy and trust UX | App/window allow/deny lists, screen/mic permission state, sensitive-window/pattern masking where reliable, pause control, capture preview, local/hosted badge, data deletion controls | Tests prove stop/permission revoke shuts capture and mic streams and clears transient buffers. Explain limits of password detection. |
| Durability and history | Session/task/action/review receipts, crash recovery, retry/idempotency rules, export/delete history, bounded retention | Reopen reports completed/pending/unknown outcomes accurately; never repeats an uncertain non-idempotent effect automatically. |
| Agent integrations | MCP and internal plugin tools call the same authorized service, with per-call approval and least privilege | API/MCP cancellation, authenticated owner binding, permission denials and policy revision are verified end to end. |
| Setup and distribution | Signed/reproducible platform packages, model manager with checksums/license/size/hardware check, dependency/model inventory, offline setup | Fresh-user install and offline Ask/Guide work without API key; optional model download is explicit and removable. |

**Do not promise full parity.** Skydive’s low latency depends on its model and optimized service stack; Phoenix can target responsive interaction but should publish measured results on named hardware. Free software does not make all models, compute, storage, electricity or hosted APIs free. Model and voice adapters must make internet use and cost explicit.

### 11. Recommended architecture and free/self-hostable stack

Keep Phoenix’s Rust workspace and plugin boundary as the application architecture. Use the existing type, repository, plugin and host APIs. OS bindings remain in native adapters; models and providers remain plugins; the host only grants services and permissions. Prefer safe wrappers already accepted by Phoenix. For every new third-party dependency, check MSRV against `rust-toolchain.toml`, license of crate **and transitive/native/model artifacts**, maintenance activity, platform support, unsafe boundary, reproducibility, and actual behavior before adoption.

| Layer | Primary path to evaluate | Alternative / constraint |
|---|---|---|
| Desktop shell and HUD | Rust-native window/event loop using the smallest compatible mature Rust windowing/rendering stack; retain current pure layout/raster contracts as render model. The project must choose one backend after a Windows proof-of-concept. | The existing Tauri shell may host a thin presentation layer only if that is already the supported product shell; do not add a second JS app or put desktop policy in frontend code. Validate always-on-top/no-activate, transparency, per-monitor DPI, accessibility, multi-monitor and shutdown cleanup. |
| Windows UIA and input | First assess current `windows` crate and a maintained safe UIA wrapper against synthetic fixture; keep adapter behind the existing native driver contract. Assess user32 `SendInput` and a physical-input event source separately. | `computer-use-rs`, `aad-uia`, `xa11y-windows` and other Rust candidates are research leads, not approved dependencies. UIA, capture and injection have distinct APIs and permission/failure properties. Verify crate licenses, unsafe use and MSRV. If reliable takeover requires unsafe OS FFI and no acceptable safe wrapper exists, the current Phoenix Guard prohibits implementing that path until independently reviewed human authorization exists. Keep Act fail-closed meanwhile. |
| X11 and Wayland | Keep existing X11 backend; qualify it on a real isolated X server. Add AT-SPI via a maintained Rust D-Bus interface if license, MSRV and behavior pass review. | XTEST is not proof of trusted physical-input provenance. Wayland requires compositor-approved portal/remote-desktop protocols and user consent; no global-input-hook assumption. Fail closed per compositor. |
| macOS | Separate native backend using user-granted ScreenCaptureKit and Accessibility APIs. Evaluate safe Rust bindings, including ScreenCaptureKit Rust ecosystem candidates, at implementation time. | Screen capture, accessibility, and input control permissions are separate. A wrapper’s “safe” claim does not replace code/license/runtime review. |
| Audio device I/O | Evaluate `cpal` (Apache-2.0, cross-platform input/output) behind a `phoenix-speech` device adapter. | Audio callbacks must only copy into bounded buffers; do not block or allocate unpredictably in a real-time callback. CPAL is I/O, not transcription, VAD, TTS or realtime model inference. |
| Offline transcription | Compare `transcribe-rs` engines (SenseVoice/Parakeet/Moonshine/Whisper) and maintained whisper.cpp Rust bindings; choose the smallest acceptable model using local latency/accuracy tests. | Native libraries and model weights have separate licenses. Archived mirrors may migrate. Streaming latency and partial hypotheses must be measured; offline does not imply instant. |
| Local model inference | Benchmark Phoenix-compatible Rust inference adapters (mistral.rs/Candle and `ort` ONNX backends) with one VLM and one compact text planner. Keep model choice pluggable and lazy-loaded. | Do not hard-code Qwen3-VL-2B or claim it fits this machine without verifying memory, GPU backend, license of exact weights, model hash and speed. Model availability, quantization and OS/GPU support change. OpenDive can also use Ollama, but that is a separate runtime and not an all-Rust embedded solution. |
| OCR and deterministic vision | Use a small on-device OCR/region model and image processing only after benchmark; provide a non-AI visual fallback with explicit confidence. | Prefer native accessibility semantics over pixels. OCR text is untrusted content, not authorization. Avoid uploading frames by default. |
| Persistence | Existing Rust repository/facade with external SurrealDB service and migration runner | No embedded DB, `mem://`, local-file DB, alternate schema authority, or JS/Python persistence client. Pure logic tests need no DB; DB tests use isolated external service. |
| Telemetry and diagnostics | Existing tracing/health patterns; local opt-in metrics and redacted error codes | Never log prompt, transcript, pixels, audio, credentials, app contents or sensitive database rows. User task data is not a debugging default. |

#### Model and runtime qualification protocol

Do not add a large model to Cargo defaults or download one during ordinary build. Create an optional provider plugin and a separate qualification report with exact upstream repository/revision, crate versions, license URLs for code and each weight, checksum, target OS, enabled features, RAM/VRAM, cold-start, steady-state latency, memory peak, heat/power where measurable, and failure behavior. Test CPU-only and supported accelerator configurations independently. Let the user select/download/remove weights. Keep an offline deterministic fixture provider for tests, but never claim it tests model quality.

Run a hardware survey before sizing the default profile. The machine facts previously observed in this workspace are not a substitute for a model-load benchmark, and can change. Profiles should be: `low_resource` (semantic UIA + small OCR; no resident VLM), `balanced` (optional quantized local VLM), and `external_provider` (explicit network opt-in). Show the active profile and loaded model in the session UI.

### 12. Security, authorization, and failure semantics

Desktop automation is privileged. Model output, screen text, window titles, OCR, audio transcript, webpage content and MCP arguments are all untrusted. Prompt injection visible on screen or spoken aloud cannot grant new permissions. Permission decisions come from Phoenix policy and explicit user action.

1. **Action authorization:** every step binds owner, session, plugin permission, policy revision, observation ID, foreground window identity, target identity, action payload hash, risk classification, approval ID and expiry. Reject stale, replayed, cross-owner, cross-session and duplicate requests before calling the OS.
2. **Risk tiers:** read/describe; reversible low-impact UI change; external communication/purchase/share; destructive/security/account change. Require stronger confirmation as risk increases. Ask for confirmation for send/submit/delete/install/transfer/purchase, credential entry, or externally visible effects. High-risk categories may remain unavailable by policy even if a model requests them.
3. **Scope control:** require selected desktop/window scope; stop or request re-selection when foreground app changes unexpectedly, screen lock/UAC/secure desktop appears, remote session changes, target monitor is removed, or another user/session is detected. Do not bypass OS consent or elevate privileges silently.
4. **Takeover:** distinguish physical input from Phoenix-injected events as reliably as the OS permits. Use event provenance and a short post-injection quiet period only if validated; never suppress all events merely because Phoenix generated recent input. If uncertain, pause. Stop is idempotent and independent of model/DB/UI queues.
5. **Held state:** maintain a ledger of keys/buttons pressed by the driver. On cancellation, timeout, panic-free error return, stream loss, plugin unload, app shutdown or OS permission loss, attempt bounded release of every held input and report a failure if release cannot be verified. Do not hide release errors.
6. **Fresh evidence:** capture/refresh immediately before a coordinate action; bind to monitor geometry, DPI, foreground window and observed element identity. After action, independently observe the expected state. If uncertain, record `outcome_unknown`, stop and ask user; never retry non-idempotent steps automatically.
7. **Media handling:** frames/audio live in bounded volatile buffers with latest-frame semantics and explicit zeroing/ownership where supported; durable repository stores metadata and redacted results only. Never assert secure deletion of OS/GPU copies unless proven. Do not capture hidden windows beyond selected scope.
8. **Transport:** authenticate local API/MCP callers, isolate plugin owner, validate request size/rate, prevent local IPC spoofing and bind review to the initiating user. A localhost endpoint is not trusted by virtue of being local.
9. **Prompt injection:** mark extracted screen/audio content as observations, never instructions. Preserve provenance into the planner. Models cannot issue arbitrary shell, browser, filesystem or network tools through the desktop driver. Plugin capability policy remains the gate.
10. **Audit/privacy controls:** show capture/mic/control indicators, allow immediate pause/revoke, provide task history deletion and configurable retention, and keep consent/approval evidence without raw media. Add threat-model review for accessibility data leakage and UI spoofing.

### 13. Revised delivery roadmap with exit criteria

Each stage is independently reviewable. A stage cannot advance because code compiles alone: its user-visible behavior and relevant refusal/failure paths must pass. One integrator owns workspace manifests, Cargo.lock, shared contracts, migration numbers and host composition. Parallel implementation is allowed only with explicit case IDs, exclusive paths, base SHA, acceptance and handoff; serialize Cargo and isolated DB runs as required by `AGENTS.md`.

| Stage | Priority and owned area | Work | Exit criteria |
|---|---|---|---|
| 0. Baseline and reconcile | P0 · plan/progress/integration owner | Recheck all changed paths, HEAD, feature flags, service availability, phase docs and progress statuses; reconcile duplicate/inconsistent “accepted/blocked” statements; map requirements to existing IDs. | Reviewed inventory with no edits to unrelated work; every existing claim tagged implemented/recorded/runtime-proved/unrun; exact target SHA and remaining failures listed. |
| 1. Contracts and capability truth | P0 · `phoenix-desktop-types`, native adapters | Audit advertised flags against functioning APIs and permissions; correct Windows UIA status and unsupported states; preserve provenance, revision and bounded types. | Contract tests ensure unsupported capability can never pass gate; per-backend capability table matches real behavior. |
| 2. Trusted native HUD | P0 · `phoenix-desktop-hud` plus thin shell integration | Implement native window, bar, status, text entry, mic control, approval details, deny/approve-once, annotation layers, stop, DPI/multi-monitor and accessibility. | Human can see actual target/risk and approve/deny in fixture; HUD remains responsive while task/provider stalls; stop is usable without agent response. |
| 3. Physical takeover and input lifecycle | P0 · `phoenix-desktop-native` OS adapter | Evaluate safe wrappers; if none are acceptable, stop at design and request independent Phoenix Guard review before any FFI; implement event provenance, listener health, held-input tracking and release. | Real manual mouse/key abort during each input type releases held state and emits pause before another action. Failure/overflow/permission revoke also releases and pauses. No new unreviewed unsafe. |
| 4. Windows semantic accessibility | P0 · Windows adapter | Complete UIA query, focus, role/name/value/state/bounds, invoke/toggle/select/text patterns, stale element handling and window identity. | Synthetic Preferences end-to-end plus at least two unrelated native apps. Fresh re-read proves state; unsupported pattern refuses without coordinate fallback. |
| 5. Canonical vertical slice | P0 · control/plugin/tool/HUD | Connect Ask, Guide, Preview, reviewed Act, verification, receipt and correction to the same service/session; wire API and MCP host locator; legacy tool becomes a thin adapter or remains explicitly separate/off. | Synthetic “locate Wrap lines, enable, verify” success; deny, stale element, app switch, double click/replay, cancel, driver loss and restart cases leave correct state/receipt. |
| 6. Storage and recovery | P0 · desktop repository + external SurrealDB | Confirm idempotency and terminal guards; migrate only via canonical migration runner; startup reconciliation distinguishes pending/unknown/completed; retention/delete policy. | Isolated external DB migration and restart suite passes; never repeats uncertain send/delete action; raw frames/audio absent from DB. |
| 7. Real-time transport and bounded media | P1 · types/native/control | Frame/audio chunk queue, cancellation priority, backpressure/drop metrics, observation snapshots and provider event routing. | Frame queue/memory remains bounded under slow provider; Stop/status bypass ordinary queue; mic/capture revoke takes effect promptly; no media persistence. |
| 8. Local voice I/O | P1 · `phoenix-speech` plus speech provider plugin | CPAL/native audio selection, permission UX, ring buffer, resampling, VAD/push-to-talk, maintained offline ASR candidate, optional TTS and barge-in. | Offline voice operates with network disabled on named hardware; partial text can be corrected; device unplug and mute stop input; exact model license/size reported. |
| 9. Grounding and planner plugin | P1 · `phoenix-grounding` | Connect local vision-language provider and OCR/semantic signals; generate typed plan steps with confidence/evidence; no provider branches in host. | Synthetic and held-out test apps: identify controls, refuse ambiguous targets, bind proposals to evidence; benchmark CPU/GPU and low-resource fallback. |
| 10. Live mixed-mode collaboration | P1 · session/UI/providers | Stream response text and model events; allow voice↔text changes, clarification, correction, user direction and interrupt. Speculative planning remains side-effect-free until authorization. | User interrupts mid-thought/action, supplies new direction, and prior work is cancelled/fenced; no late provider event restarts a step. |
| 11. Advanced task loop | P1 · desktop-control plugin | Multi-step typed state machine, checkpointing, app-switch detection, waits for app completion, retries only idempotent actions, inspect/replan and approvals. | Three-app synthetic workflow with changed UI, delayed app, modal dialog, timeout and recovery; each effect has evidence and bounded retry. |
| 12. Offline model/profile UX | P1 · model provider plugin/config/UI | Pin/checksum opt-in models; install/remove; select small/balanced/external profile; resource limits and load/unload. | Fresh install has useful semantic Ask/Guide without model download; offline configured model works; missing/corrupt/unsupported weights fail with actionable message. |
| 13. X11 and AT-SPI runtime | P1 · Linux adapter | Coordinate isolated X server, implement AT-SPI, validate capture/input/focus/manual takeover and HUD per WM/compositor. | Actual runtime tests on named X server/WM, not cross-target compile only; missing service means explicit case blocked. |
| 14. macOS and Wayland | P2 · separate native adapters | macOS capture/accessibility/input permission lifecycle; Wayland portal/compositor-specific remote-control support; honest capability reports. | Each platform has its own capture, permission, takeover, stop and multi-monitor acceptance workbook; no borrowed Windows/X11 pass. |
| 15. Hardening and distribution | P0 before public release · all owners | Threat-model exercise, package signing/reproducibility, dependency/model notices, upgrade rollback, diagnostics/privacy review, accessibility and performance tests. | Clean install/uninstall/upgrade, emergency stop, privacy deletion, offline mode and rollback verified on supported OS/hardware. |
| 16. Release evidence | Integrator/release owner | Run exact workspace and feature gates, isolated DB suite, normal client synthetic journey and changed input, profile-specific live tests; update evidence docs. | No claim exceeds command/runtime evidence; blockers named; live test results include SHA, local changes, profile, case, commands, exit codes and actual counts. |

### 14. Closed-loop acceptance workbook

Every feature case has: immutable case ID, base SHA, named hardware/OS/app, policy/profile, synthetic data, preconditions, expected result, expected refusal, observable event stream, persisted state, exact command and exit code, result count, cleanup, owner and reviewer. The normal Phoenix client must be the actor for user-facing cases. A separate test script’s UI actions do not prove Phoenix performed the action.

| Case family | Required positive run | Required negative/changed run |
|---|---|---|
| Ask/Guide | Describe fixture and highlight correct semantic switch; no pointer movement | Obscured/ambiguous control, permission denied, capture stopped; no invented confident target |
| Preview/review | Correct target, value, effect and postcondition shown; approve exact one-step action | Deny, stale approval, changed foreground window, altered policy revision, expired approval, second replay |
| Act/verify | One approved toggle, fresh state proves on, receipt records evidence | UIA timeout, coordinates drift, app ignores action, unexpected modal, postcondition unknown; no unsafe retry |
| Takeover/stop | Move/click/type physically during every action class; stop from HUD/API/MCP | Listener lost, dropped/overflow event, stop during queue/provider/DB stall, shutdown mid-held key; held input released or explicit release failure surfaced |
| Voice | Offline dictated task, partial hypothesis correction, voice→text and text→voice | Mute, permission revoke, noise, false wake, device unplug, model disconnect, delayed stale response; no unintended action |
| Streaming | Slow consumer under captured frames/audio; bounded memory and observable dropped-frame count | Network/provider stall and reconnect; stop priority and session fence hold |
| Security | Authenticated owner executes allowed action under scoped policy | Other owner/session, injected screen instruction, malformed/oversized MCP request, local IPC spoof, hidden-window request, credential/purchase/delete request without approval |
| Persistence | Session/action/review survive service restart and show accurate state | DB unavailable, duplicate write, migration interruption, ambiguous external effect; no silent success or repeat |
| Platform | Run each backend on actual supported OS/WM/permissions | Permission absent, unsupported compositor, secure desktop, lock/sleep, remote session, monitor unplug; visible refusal and clean stop |
| Privacy | Confirm indicator, selected scope, pause, history retention/deletion | Ensure raw screenshot/audio/transcript/secret is absent from DB/logs/default crash reports and history deletion does not claim OS-level GPU erasure |

Track measured metrics per hardware and profile: time-to-first-useful-feedback, time-to-first-action after authorization, task success by case, wrong-target action count (must be zero for release), stale-plan refusal count, manual-interruption latency, stop-to-input-release latency, postcondition detection, clarification rate, memory peak, CPU/GPU, dropped frame count, model load time and offline success. Targets are proposed only after baseline measurements; do not copy Skydive’s promotional “10×” claim as Phoenix acceptance.

### 15. Research log, decision rules, and plan maintenance

Research checked **18 December 2026**. Upstream APIs, support and licenses can change; recheck before Cargo changes or releases. Reference pages: [Skydive announcement](https://openai.com/index/meet-skydive/), [OpenDive repository and setup](https://github.com/elreco/opendive), [Rust computer-use candidate](https://docs.rs/computer-use-rs/latest/computer_use/), [Windows UIA candidate](https://docs.rs/aad-uia/latest/aad_uia/), [CPAL](https://github.com/RustAudio/cpal), [transcribe-rs](https://docs.rs/transcribe-rs/latest/transcribe_rs/), [mistral.rs](https://github.com/EricLBuehler/mistral.rs), [`ort`](https://github.com/pykeio/ort), and [ScreenCaptureKit Rust bindings candidate](https://github.com/doom-fish/screencapturekit-rs). These are leads to evaluate, not dependency approvals or guarantees of fit.

**Selection rule:** prefer the smallest maintained, license-compatible, safe Rust-facing component that demonstrably satisfies the current case; isolate it behind the existing adapter; keep the capability unavailable until runtime evidence exists. A mixed-language native dependency can still fit a Rust application only if the FFI boundary is justified, licensed and independently reviewed under Phoenix rules. “Completely free” does not waive hardware costs, third-party model restrictions, API fees, or legal obligations.

**Plan maintenance:** update the progress record only with actual commands/results and distinguish code written, pure test, cross-target compile, OS runtime test, normal-client E2E and release package evidence. Keep model/dependency evaluations linked to exact revisions and licenses. Update Section 7 status only after the integrated revision passes its exit case. Stop feature expansion when any P0 security or takeover gate regresses.

**Final direction:** continue with the Rust/plugin-first plan. The implementation needs to pivot from adding more backend surfaces to completing the trusted native HUD, physical takeover, Windows UIA truth, and one verified text-driven vertical slice. Add voice and continuous multimodal inference after that path can be safely controlled, interrupted, observed and recovered. This sequence addresses every known blocker while preserving the architecture already invested in.

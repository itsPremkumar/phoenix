# Desktop embodiment

Desktop embodiment is Phoenix's plugin family for observing and driving a real
desktop: a native driver, one serialized action owner, a local HUD and
grounding/verification contracts. This guide describes the code as it exists in
the `desktop-embodiment` worktree (base `cafe1fa0` plus uncommitted work, as of
2026-12-20). Related: [design](superpowers/specs/2026-12-17-desktop-embodiment-design.md),
[porting map](superpowers/specs/2026-12-18-deskdive-porting-map.md),
[implementation plan](superpowers/plans/2026-12-18-phoenix-desktop-rust-implementation.md),
[progress record](superpowers/plans/desktop-embodiment-progress.md). Anything
beyond this guide is not in the code yet.

## What it is

Ask/Guide/Preview/Act is the plan's product framing, not a mode enum in code.

| Mode | Intended | In the code |
|---|---|---|
| Ask | Explain what is visible | `computer_observe` / `desktop_observe`; the desktop adapter refuses screenshot requests |
| Guide | Point without acting | `desktop_annotate` shapes; the HUD crate has a Windows surface, but the control session still composes `NoReviewHud`, so it refuses in a composed session |
| Preview | Show intended actions without changes | No implementation |
| Act | One supervised change, then check it | `computer_act` / `desktop_act` through the owner; no post-action verification is wired |

| Crate | Kind | What exists |
|---|---|---|
| `crates/contracts/phoenix-desktop-types` | Contracts | Geometry, observations, actions, session/status, safety, HUD scenes, grounding requests and verdicts, typed errors, production `Driver`/`Hud` traits, fakes behind `testing` |
| `crates/plugins/desktop/phoenix-desktop-native` | Plugin `phoenix.desktop.native` | Windows (`xcap`, `enigo`) and Linux X11 (`x11rb`) drivers; registers `phoenix.desktop.driver` holding driver and accessibility |
| `crates/plugins/desktop/phoenix-desktop-control` | Plugin `phoenix.desktop.control` | The owner loop (the only component in this composition that drives actions; a second controller is not arbitrated), safety gate, local review, takeover watcher, records, six tools; registers `phoenix.desktop.control` |
| `crates/plugins/desktop/phoenix-desktop-hud` | Plugin `phoenix.desktop.hud` (unwired, `unwired-crates.toml`) | Pure layout, RGBA8 rasterizer, placeholder text metrics; winit/softbuffer Windows overlay surface, service and plugin; not composed by the control session |
| `crates/plugins/models/phoenix-grounding` | Plugin `phoenix.grounding` (unwired, `unwired-crates.toml`) | `GroundingService` for locate and verify over `GroundingModel` and `OsCheck`; registers `phoenix.desktop.grounding`; no provider adapter; `ground` sends only the ROI crop while `verify` still attaches the full before/after frames |
| `crates/platform/storage/phoenix-storage-desktop-repos` | Repository | `DesktopRepository` over the external SurrealDB store |

## Configuration

All fields live in `ToolsConfig` (`crates/kernel/phoenix-config/src/lib.rs`).

| Field | Default | Range | Meaning | Consumed by |
|---|---|---|---|---|
| `computer_control` | `false` | bool | Compose the desktop plugins; also enables the legacy computer family when they are not composed | Host composition, `phoenix-tools`, CLI |
| `computer_allow_paste` | `false` | bool | Allow clipboard paste actions | Control session |
| `computer_allowed_windows` | `[]` | list | Window titles allowed input; empty allows all | Control session |
| `computer_confirm_policy` | `"destructive"` | `destructive`, `always`, `never` | When local review is required | Control session |
| `computer_capture_fps` | `30` | 1-60 | Capture rate | Parsed and validated only |
| `computer_hud_enabled` | `true` | bool | Show the HUD and exclude it from capture | Parsed and validated only; the HUD plugin is not wired to it |
| `computer_backend` | `"auto"` | `auto`, `x11`, `wayland`, `win32`, `macos` | Force a driver backend | Parsed and validated only; the backend is chosen at compile time |
| `computer_takeover_deadband_px` | `8` | 0-200 | Pointer movement that pauses; 0 pauses on any | Control session |
| `computer_max_actions_per_second` | `10` | 1-100 | Executed actions per second | Control session |

`computer_control` defaults off because the session reads the real screen and
moves the real pointer; paste defaults off because clipboard contents are
operator data. The control session receives the mapped `[tools]` values, and
the CLI serve path seeds the API-side policy from the same mapping
(`install_computer_policy`), so the two start equal. A PUT to
`/api/computer/policy` changes only the API side afterwards: the session keeps
its own `SafetyPolicy`. If the install does not run, the API route keeps the
historical `SafetyPolicy::default()` seed (`allow_paste: true`, 20 actions/s).

The control plugin decodes one settings object (missing fields default, unknown
fields rejected): `{"safety": {"confirm": "destructive", "allowed_windows": [],
"allow_paste": false, "max_actions_per_second": 10, "takeover_deadband_px": 8}}`.

When the desktop plugins are composed, host composition builds this from
`[tools]` and assigns it to the `phoenix.desktop.control` activation, so a
hand-written settings block for that plugin is overwritten. The same activation
gets `phoenix.desktop.driver` and `repositories.desktop` as accessible services.
`[plugins."phoenix.desktop.control"] enabled = false` keeps the whole desktop
composition off even with `computer_control = true`.

## Safety model

**Owner loop.** The session starts `Active`; status is
`{state, revision, review_id}`, the review id being the post-transition revision
when it enters `Reviewing`. The owner selects in priority order: stop, takeover
pause, HUD events, then `Capture`/`Submit`/`Resume`/`Annotate` commands.

**Envelope freshness.** `computer_act` carries the sentinel `obs-<id>` issued by
`computer_observe`. The envelope is checked against the latest observation when
queued, then the owner captures again before executing and refuses when bounds,
monitor set or focused window title changed. A new frame with identical
geometry does not invalidate a plan.

**Local review.** Destructive actions (whole-word classification in
`phoenix-desktop-types::safety`) enter `Reviewing`. Only
`HudEvent::Confirm(review_id)` from the HUD stream executes them;
`Cancel(review_id)` withdraws them. `ControlHandle` has no confirm command, so
model calls, MCP tools and `computer_session_resume` (which explicitly refuses)
cannot clear a review. Confirm revalidates the screen, re-gates policy and
rechecks the bound element identity. `confirm_policy = "never"` removes only the
local review; the window and paste gates still apply.

**Repeat guard.** The fourth consecutive identical action is refused. Clicks are
identical when button and count match and both points are within 0.008
normalized units per axis; other updates must be exactly equal. The streak
resets on pause and resume.

**Takeover and provenance.** `Takeover::watch` reads the driver input stream. A
physical key press or pointer move past the deadband pauses; `Unknown` provenance
pauses like physical; `SelfInjected` and `OtherInjected` are ignored;
`ListenerLost` pauses. `InputProvenance` is `Physical`, `SelfInjected`,
`OtherInjected` or `Unknown`; events are ephemeral and must never be persisted.
Pausing releases held inputs; resume is accepted only from `Paused`. In this
build both drivers report `ListenerLost` immediately (the Windows hook has no
approved FFI boundary; X11 has no XRecord/XI2 listener), so the watcher pauses the
session right after activation and ends when the stream closes - after a manual
resume no takeover watcher remains. Each half is unit-tested; the composed
behavior has not been run end-to-end. The injected-flag classifier is tested code
only until the hook exists; unprovable provenance reports a lost listener.

**Stop and held input.** Stop is selected ahead of queued and in-flight work,
interrupts `Wait` and is checked between every driver primitive. Held keys and
buttons are released in reverse press order with one retry pass; remaining
failures are logged. Stop cancels a pending review (approval recorded as
cancelled) and terminates. A second stop is a tool no-op and a raw-handle error.
The HUD `Stop` event uses the same path, but the control session composes
`NoReviewHud`, which emits no events; the HUD crate's surface maps a double
Escape to Stop, but that surface is not in the running composition.

**Rate limit.** A token bucket sized by `max_actions_per_second`, initially full
and refilled by elapsed time. Each executed action, including a confirmed review
action, costs one token; an empty bucket refuses rather than queues.

## Surfaces

Tools registered by `phoenix.desktop.control` when composed:

| Tool | Risk | Behavior |
|---|---|---|
| `computer_observe` | Read only | Capture, one element per top-level window, issue sentinel; `screenshot=true` refused here |
| `computer_act` | Privileged | One element action per sentinel; sentinel consumed even on refusal; `paste_clipboard` always refused and the clipboard never read |
| `computer_session_status` | Read only | State, revision, review id, record health |
| `computer_session_stop` | Destructive | Idempotent stop, terminal status reported |
| `computer_session_resume` | Mutating | Resume paused; refuses during review |
| `desktop_annotate` | Mutating | Up to 64 shapes and 256-character labels, empty batch clears; refuses a foreign session or a HUD that cannot present |

**HTTP.**
- `POST /api/computer/dispatch`: the legacy `{fresh, carried_sentinel, action}`
  body is a decision-only evaluation against the API-side legacy policy; it
  returns `{decision, step}` and never executes. The versioned
  `{version: 1, session, request_id, revision, observation_id, operation}` body
  validates version, identifiers and action (400); checks the revision against
  the session revision when composed, else the policy revision (409); denies an
  anonymous caller when auth is enabled (403); and answers 503 without a
  composed session. With one: 200 receipt or 202 pending review id.
  `observation_id` is correlation only; the owner captures fresh evidence.
- `GET/PUT /api/computer/policy`: reads the API-side policy and revision. A
  guarded write `{expected_revision, policy?, safety?}` requires admin (or
  `settings:admin`) and rejects a stale revision (409), invalid safety (400) or
  scope expansion needing local consent (503); a bare legacy policy body is
  still accepted. Writing it does not change the session's own `SafetyPolicy`;
  the startup install seeds both sides from the same `[tools]` mapping (see
  Configuration).

**MCP.** With `feature = "computer-controller"` the desktop server advertises
`desktop_observe`, `desktop_act`, `desktop_annotate`, `session_status`,
`session_stop` and `session_resume`. `desktop_annotate` uses the same 64-shape /
256-character bounds as the control tool; its adapter default refuses when it
cannot present annotations, and runtime annotation still needs the composed
HUD. It never touches the OS: it calls a `DesktopControl` adapter installed by
host composition when desktop is composed, else returns a typed `unavailable`
error. Four observe/act/annotate calls run concurrently at most; stop and
status bypass that bound.

**Wired vs pending.** Wired: the six tools, the API dispatch seam, the MCP
locator (its host adapter delegates to the control handle), the desktop
repository service and the takeover watcher. Pending: HUD composition (the
`phoenix.desktop.hud` plugin exists, but control always uses the fail-closed
`NoReviewHud`), policy writes forwarded to the session, consumers for
`computer_capture_fps`, `computer_hud_enabled` and `computer_backend`,
grounding/verification in the owner, a cross-process owner lock, a wired
double-Escape stop switch and an artifact writer.

## Durable records

Migration `0118_desktop_embodiment.surql` defines five SCHEMAFULL tables written
through `DesktopRepository` (`SurrealDesktopRepository`); migration
`0119_desktop_record_privacy_backfill.surql` redacts private payloads in rows
written by the first control revision:

| Table | Stored |
|---|---|
| `desktop_session` | Session id, owner, platform, backend, start/end time, status, model roles |
| `desktop_observation` | Observation id, bounds, monitors, optional artifact reference, timestamp (the control session writes no window title) |
| `desktop_action` | Observation id, sanitized action projection (kind, counts, numeric target), optional target, outcome, latency, timestamp |
| `desktop_approval` | Review id, sanitized summary, decision, principal, timestamp |
| `desktop_annotation` | Shape batch, timestamp |

- Observations are metadata only: frame bytes never reach the sink and there is
  no frame column.
- The focused window title is no longer written by the control session: it
  passes `None` even when the driver reports one. The repository API still
  accepts a caller-supplied title (schema bound 512), and migration 0119
  cleared titles stored earlier.
- Actions are stored as the sanitized projection above and the approval
  summary is derived from it, so typed text and key chords stay in memory. The
  progress record still lists the privacy lane as running, so its final gate
  is pending.
- Migration 0119 is an idempotent data backfill that keeps rows and the action
  kind: action payloads become `{kind, redacted: true}`, approval summaries
  become `redacted by migration 0119`, and observation window titles become
  `NONE`. A normal boot leaves it pending; `phoenix db migrate` (or
  `PHOENIX_SCHEMA_DATA_BACKFILLS=1`) runs it. The schema test suite has not
  been rerun since its version pin was extended to 0119.
- Every read and write filters on `owner_id`; child rows require an owned
  session, and `scoped_to` returns a handle for another owner.
- Session transitions are guarded by the stored prior state in one transaction:
  `terminated` is final, `ended_at` is stamped once, termination expires pending
  approvals, and an approval decision accepts only a pending row.
- Recording is optional: without a repository the session runs with
  `RecordsHealth::Disabled`, reported by `computer_session_status`. Host
  composition registers the owner-scoped repository when desktop is composed.
  DB-backed tests run only against an isolated external SurrealDB service, never
  the production store and never an embedded engine.

## Building and testing

Features: `desktop` (host composition, CLI, tools; in the CLI defaults)
compiles the desktop plugins and MCP server; `computer` is the legacy family;
`testing` on the contracts enables the fakes.

```powershell
$env:CARGO_TARGET_DIR = 'C:\phx-t'
cargo check -p phoenix-desktop-types -p phoenix-desktop-control -p phoenix-desktop-native -p phoenix-desktop-hud -p phoenix-grounding -p phoenix-storage-desktop-repos --all-targets -j 1
cargo test -p phoenix-desktop-types -p phoenix-desktop-control -p phoenix-desktop-native -p phoenix-desktop-hud -p phoenix-grounding -j 1
cargo clippy -p phoenix-desktop-types -p phoenix-desktop-control -p phoenix-desktop-native -p phoenix-desktop-hud -p phoenix-grounding -j 1 -- -D warnings
cargo test -p phoenix-mcp --features computer-controller desktop -j 1
cargo test -p phoenix-api-execution --features phoenix-tools/multimodal operator -j 1
cargo check -p phoenix-cli --features desktop -j 1
cargo check -p phoenix-cli --no-default-features -j 1
# `--features desktop` alone is blocked by pre-existing ungated computer:: references:
cargo check -p phoenix-tools --no-default-features --features desktop,computer -j 1
```

The isolated DB command runs the repository tests against the test store:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 `
  -Command "cargo test --locked -p phoenix-storage-desktop-repos --lib -j 1"
```

The script starts a second SurrealDB on 127.0.0.1:18000 with data under
`%TEMP%\phoenix-test-store`, exports the endpoint variables, runs the command
and tears the store down; it never touches the production store.

Cannot run on a Windows-only host: real Linux X11 behavior (no X server), the
macOS backend (it does not exist; other targets get a typed unsupported driver),
Wayland (no backend), the Windows hook (no approved FFI boundary), and
microphone/voice hardware (only the speech contract and a live-provider adapter
exist). The HUD's Windows surface exists with a bounded real-window lifecycle
test; what is missing is its composition into the control session.

## Status and known blockers

Counts are from the progress record; each is evidence only for its command.

| Area | Status | Evidence |
|---|---|---|
| Contracts | Done | 49 tests |
| Control owner | Done against fakes; privacy lane in progress | 72 tests (71 lib + 1 integration) |
| Native driver | Windows and X11 code done | 71 tests; X11 runtime unrun |
| HUD / grounding | Plugin crates; not composed | grounding 47 tests; HUD 36 as recorded earlier (not rerun); control still composes `NoReviewHud` |
| Speech contract (DE-07) | Contract increment | 62 tests; no microphone or playback |
| Records | Done | 10 tests on the isolated external store (last recorded; this session's rerun was blocked) |
| Host/API/MCP wiring | Done | 9 desktop host tests; 30 operator tests; MCP 7 desktop-filtered / 43 full with `computer-controller` / 13 default |

Blocked or unrun: HUD composition (the `phoenix.desktop.hud` plugin has a
Windows surface, service and plugin, but the control session still constructs
`NoReviewHud`, so destructive actions are always refused and `desktop_annotate`
fails in the running composition); the Windows input hook (takeover reports a
lost listener); macOS, Wayland, mic/voice hardware and packaging (not
implemented); the cross-process owner lock and a wired double-Escape stop
switch; every real Linux X11 behavior (cross-target check only, no X server on
this host).

## Privacy

- Never persisted: captured frame bytes (no frame column; the sink is never
  given the frame) and the input event stream (ephemeral, no table). The
  observation adapter refuses screenshot export.
- Window titles are OS data: the native driver truncates every title to 256
  characters with one shared helper (`title.rs`) before it leaves the backend.
  The control session writes no title to the record store; the schema still
  allows a caller-supplied observation window title (512 characters), and
  migration 0119 cleared titles stored earlier.
- Persisted and sensitive: annotation label text and principals; the sanitized
  action projection (kind, counts, numeric target) and the derived approval
  summary. Typed text and key chords are not stored by the control session.
- Logs: refusals log the reason at warn and can echo a window title or policy
  reason; record failures log session id, operation and error. Frames and input
  events are not logged by the desktop crates.
- Artifacts: a frame may be stored as an artifact only when a session is
  explicitly recorded; `artifact_ref` is a bounded single-line pointer validated
  by the repository. The control session has no artifact writer yet, so it stores
  the reference as absent; the design's seven-day expiry is not implemented.

Operators should treat `desktop_action` and `desktop_approval` as sensitive and
restrict database access accordingly.

# Desktop Embodiment - Progress Record

Updated: 2026-12-20. Base revision: `cafe1fa0` (worktree `desktop-embodiment`) plus uncommitted work. Main checkout `e58d7fd` is independent and preserved.

Status legend: done = implemented and verified with a recorded command; running = subagent or Cargo build in flight; open = not started; blocked = waiting on another case.

| Case | Lane | Status | Changed paths | Verification (command -> exit, count) |
|---|---|---|---|---|
| DE-03 | Contracts | done | `crates/contracts/phoenix-desktop-types/**` | `cargo test -p phoenix-desktop-types -j 1` -> 0, 47 passed; `--features testing` -> 0, 47; clippy -D warnings -> 0; doc -D warnings -> 0 |
| DE-04 | Contracts accessibility + production-trait split | done | same crate | 41 passed before the split; after the split the same 47-test suite covers it |
| DE-05 | Speech live contract | done | `crates/platform/speech/phoenix-speech/**` | `cargo test -p phoenix-speech -j 1` -> 0, 49 passed; clippy -> 0; doc -> 0 |
| DE-02 | Config surface | running | `crates/kernel/phoenix-config/src/lib.rs`, `phoenix.toml.example` | awaiting final gate counts |
| DE-01 | Storage domain | running | `crates/platform/storage/**`, root manifest | awaiting final gate counts |
| REG-1 | Sentinel always-stale | done | `phoenix-computer/src/computer.rs`, `phoenix-tools/src/lib.rs` | `cargo test -p phoenix-computer -j 1` -> 0, 21 passed; `cargo check -p phoenix-tools --features computer,multimodal` -> 0 |
| REG-2 | HTTP decides without acting | done | `phoenix-api-execution/src/execution/operator.rs` | `cargo test -p phoenix-api-execution --lib operator --features phoenix-tools/multimodal` -> 0, 4 passed |
| REG-3 | Production traits gated | done | `crates/contracts/phoenix-desktop-types/**` | included in the 47-test run; typed provenance + listener-loss tests |
| REG-4 | Geometry last pixel | done | `crates/contracts/phoenix-desktop-types/src/geometry.rs` | included in the 47-test run; pixel-center convention, exact round trip |

## Regression details

1. **Sentinel always stale (REG-1).** `computer_act` recaptured and compared the caller's sentinel to a fresh UUID, so every action was refused. Fixed by storing `IssuedSnapshot { observation, identities }`: the token is checked against the issued snapshot, the target is re-identified by identity + role + label in the fresh UI, and the snapshot is consumed (one action per observation). A substituted element, a reused index with a different label, or a token from another snapshot is refused.
2. **HTTP decides without acting (REG-2).** Extracted `evaluate_dispatch` (pure, no driver/session/store access); the legacy payload stays decision+step only, repeatable, and still refuses a stale sentinel or a disabled policy. Real execution remains a future versioned command with server-owned evidence.
3. **Production traits gated (REG-3).** `Driver`, `Hud`, `Capabilities`, `InputEvent`, `InputKind`, `InputProvenance`, `InputSignal`, `HudEvent` moved into `driver.rs`/`hud.rs`; only fakes stay in `testing.rs`. `InputEvent` now carries typed kind data, typed provenance (Physical/SelfInjected/OtherInjected/Unknown) and a timestamp; `InputSignal::ListenerLost` reports hook loss. Events are documented as ephemeral (never persisted).
4. **Geometry last pixel (REG-4).** One documented convention in both directions: `to_pixels` maps a fraction to the containing pixel (`1.0` -> last pixel, never the far edge); `to_norm` maps a pixel to its cell center. Tested for the far edge, near-1 fractions, an odd-sized negative-origin rect (every pixel round-trips), overflow, portrait monitors with a display gap, and scale independence.

## Blockers and next actions

- New plugin crates (control, native, HUD, grounding) are blocked until DE-01 releases the root `Cargo.toml`; parallel workers must not share that manifest.
- Next: review DE-01/DE-02 handoffs, run integration gates, then dispatch the control-plugin lane (DE-04 control) and the HUD/home lanes against the final contracts.
- Pre-existing PA-10 feature debt: `phoenix-tools` does not compile with `--no-default-features --features computer` alone (audio/vision modules are ungated). Worked around for verification with `--features phoenix-tools/multimodal`; a root-cause gating fix remains open.

## Session 2026-12-18: parallel lanes (integration lead: main agent)

Baseline evidence on this worktree (`cafe1fa0` + uncommitted work):
`cargo check -p phoenix-desktop-types -p phoenix-speech -p phoenix-config -p phoenix-storage-desktop-repos --all-targets -j 1`
with `CARGO_TARGET_DIR=C:\phx-t` -> exit 0, 5m10s. Two pre-existing unused-import warnings
(`phoenix-storage-company-repos`, `phoenix-storage-misc-repos`) are unrelated to desktop work and
still block a `-D warnings` workspace gate; they are recorded, not silently fixed.

Root manifest (integrator-owned) now registers four new members: `phoenix-desktop-control`,
`phoenix-desktop-native`, `phoenix-desktop-hud`, `phoenix-grounding`, plus workspace
`enigo 0.6.1` / `xcap 0.10.0` entries. Workers own only their crate paths.

| Lane | Case | Status | Exclusive paths | Note |
|---|---|---|---|---|
| Control | DE-04 | running | `crates/plugins/desktop/phoenix-desktop-control/**` | Phase 0 tasks 11-15 |
| Windows driver | DE-05 | running | `crates/plugins/desktop/phoenix-desktop-native/**` | Phase 1 tasks 2-6; unsafe ratchet is a stop condition |
| HUD render | DE-06 | running | `crates/plugins/desktop/phoenix-desktop-hud/**` | pure layout/render first |
| Storage | DE-01 | running | `crates/platform/storage/phoenix-storage-desktop-repos/**` | lints, test `expect` removal, revision guards |
| Grounding | stage 8 | running | `crates/plugins/models/phoenix-grounding/**` | provider-agnostic core |
| Speech | DE-07 | running | `crates/platform/speech/phoenix-speech/**` | `LiveVoiceProvider` contract increment |

Integration (tool family, host composition, CLI, API routes, MCP, arch manifests) stays with the
integration lead after the lanes report, because those files are shared.

Lane results (reviewed by the integration lead):

| Lane | Verdict | Evidence |
|---|---|---|
| DE-06 HUD render | accepted (first increment) | check/clippy/doc exit 0; 22 tests passed; pure layout, no window backend yet |
| Grounding | accepted (pure core) | check/clippy/doc exit 0; 20 tests passed; provider adapter and plugin lifecycle remain |
| DE-07 speech | accepted after fix round 1 | check/clippy/doc exit 0; 62 tests passed (49 existing + 13 new); unwraps in new tests removed |
| DE-04 control | accepted after fix round 1 | check/clippy/doc/fmt exit 0; 27 tests passed (26 unit + 1 integration); fix round added owner rate limit, takeover release/interrupt, confirm revalidation, monitor/window identity checks |
| DE-05 native driver | accepted with recorded blocker | check/clippy/doc/fmt exit 0; 32 tests passed; zero new unsafe; low-level input hook unavailable (fail-closed ListenerLost) pending an approved FFI boundary or safe wrapper |
| DE-01 storage | accepted | clippy/doc exit 0; isolated external SurrealDB run (port 18000) `Run-IsolatedDbTests.ps1` exit 0, 10 tests passed; revision/terminal guards + owner isolation verified; stale `C:\phx-t` schema artifact was cleaned |
| Host integration | accepted | desktop feature wired through `phoenix-tools` -> `phoenix-host-composition` -> CLI defaults; plugins mount only when `computer_control` is on; `[tools]` policy mapped into control settings; legacy computer bundle skipped to avoid duplicate tool owners; independently re-ran the 4 desktop host tests -> 4 passed, exit 0; hosts +279 lines (budget already exceeded before this lane), plugins +10 (within budget) |
| API R0375-R0377 | accepted with seam | check/doc exit 0; 19 operator tests (4 existing + 15 new) and 55 lib tests pass; legacy dispatch stays decision-only; versioned command validates version/ids/action/revision (409 stale), requires an authenticated owner (403), then answers 503 until the host exposes ControlService to AppState; policy GET/PUT with revision guard, admin auth, scope-expansion refusal and poison recovery (no `unwrap` left) |
| AppState dispatch seam | accepted | kernel owns a narrow `DesktopDispatch` trait (no desktop-plugin dependency); host composition implements it over `ControlService` and installs it through the existing typed runtime-service registry only when desktop is composed; operator versioned dispatch now returns 200 receipt / 202 review id, with 409/403/503 mapping; 24 operator tests and 6 desktop host tests pass, host-composition clippy clean; 18 pre-existing Clippy findings in untouched kernel files recorded |
| Desktop records | accepted with host wiring | control resolves the desktop repository optionally through the facade service key; every session/observation/action/approval/annotation write is awaited, failures surface in `RecordsHealth` and the plugin health check, frames are never stored; 45 tests pass (44 lib + 1 integration), `--no-deps` clippy and rustdoc clean; the exact clippy form is blocked by 4 pre-existing findings in `phoenix-storage-memory-records`; host must register the repository service and grant it to the control activation |
| Host service bridge | accepted | canonical `PluginHost::register_service`/`register_service_key` added (host-owned services tracked separately, removed on host drop, duplicates rejected, plugin `accessible_services` still enforced); host composition registers the owner-scoped `repositories.desktop` only when desktop control is composed and grants the key to the control activation; 124 phoenix-plugins tests (was 122) and 7 desktop host tests pass, `--no-deps` clippy clean; one rustfmt line fixed by the integrator, fmt re-check pending |
| Linux X11 backend | accepted, runtime unrun | cross-target check/clippy/doc exit 0 for `x86_64-unknown-linux-gnu`; Windows host check/clippy/doc exit 0; 66 native tests pass (31 existing + 35 new pure tests); RandR monitors, MIT-SHM capture with GetImage fallback, QueryPointer, _NET_ACTIVE_WINDOW, XTEST input with held tracking, fail-closed input stream, AT-SPI typed gap; no X11 server exists on this host so every real Linux behavior is unrun |
| Capability accuracy | fixed by integrator | `Capabilities::union` added to the contracts (49 contract tests pass) and both backends now report exactly the flags they serve (HUD is no longer over-claimed); native 66 tests pass after the change |
| Session tools | accepted | the family is complete: `computer_session_status`, `computer_session_stop` (idempotent), `computer_session_resume` (refuses in Reviewing; no Confirm is ever exposed) and `desktop_annotate` (typed, bounded to 64 shapes / 256-char labels, foreign-session refusal, presents and clears on the HUD, refuses without one); 53 tests pass (52 lib + 1 integration); check/clippy `--no-deps`/doc/fmt exit 0 |
| Native test flake | fixed by integrator | the live-pointer Windows test asserted exact equality against a value the physical pointer and OS DPI rounding can change between reads; it now asserts the delivered position within 2 px, documented; `cargo test -p phoenix-desktop-native` -> 66 passed, exit 0 |
| Element identity binding | accepted | observe binds its sentinel to the listed element identities (window + role + label); act consumes that snapshot before any refusal (replay impossible) and re-identifies the index in a fresh tree - a substituted element, a reordered list or a token from another observation is refused with a typed message and no driver effect; 58 tests pass (57 lib + 1 integration) |

Integrated desktop-crate test counts (final tree): desktop-types 49, control 52 + 1 integration, native 66, hud 36, grounding 20, speech 62.

## Session 2026-12-18: documentation review findings

`docs/desktop-embodiment.md` written (262 lines: what it is, configuration, safety model, surfaces, records, build/test, status, privacy).
The docs review found these code/doc contradictions; they are recorded as open work, not fixed yet:

1. Safety defaults diverge: `SafetyPolicy::default()` (paste on, 20/s) vs `ToolsConfig` (paste off, 10/s); the API policy starts from the former, the control session receives the latter.
2. `OtherInjected` input does not pause takeover, but the design says only recognized self-input may be ignored.
3. `computer_capture_fps`, `computer_hud_enabled` and `computer_backend` are validated but have no consumer yet.
4. No HUD service exists, so destructive review cannot be confirmed in the current composition.
5. The takeover watcher ends after the first `ListenerLost` (both real drivers report it immediately); after a manual resume no takeover protection remains.
6. No OS-level single-owner lock for the desktop.
7. Privacy: typed text and key chords are persisted in `desktop_action` (and the approval summary), contrary to the plan; window titles are stored in observation rows.
8. `RepeatGuard::reset` is never called by the owner.
9. HUD and grounding are unwired libraries, not plugins yet.
10. `phoenix-computer` is not a thin adapter yet.
11. The double-Escape kill switch is absent.
12. MCP omits `desktop_annotate` while the control family has it (deliberate for now).
13. `computer_backend = "wayland"` is accepted although no Wayland backend exists.

## Contradiction register (independently verified at cafe1fa0 + lane work)

Status is revision-bound: a lane handoff can change a row. FIX = confirmed defect to fix, INTENT = needs a documented design decision, BLOCKED = waits on a lane.

| ID | Requirement | Status | Owner | Decision / smallest fix |
|---|---|---|---|---|
| 1 | One effective safety policy from configuration | FIX | contracts + integration | Derive both the API policy and the session policy from `ToolsConfig`; test they are equal |
| 2 | Only recognized self-input is ignorable for takeover | FIX | control | Pause on `OtherInjected` too; test all four provenance values |
| 3 | Every validated config field has a consumer (or is removed) | FIX | config + control/native | Wire `capture_fps`, `hud_enabled`, `backend`, or delete them from config and example |
| 4 | Destructive review is confirmable in the real composition | PARTIAL | HUD lane + control/host | A real `HudSurface` (winit + softbuffer) now exists with a bounded real-window lifecycle test and `HudService`; control still constructs `NoReviewHud`, so composition is the remaining step. Per-pixel transparency needs unauthorized layered-window FFI - documented |
| 5 | Resume only with a healthy takeover listener | FIX | control + native | Sticky listener-unhealthy state: loss pauses and releases, resume refused until a healthy subscription exists; no spin loop |
| 6 | OS-level single desktop owner | FIX | control/native (or host) | Per-desktop lock with stale-owner recovery (precedent: `InstanceLock` in phoenix-supervisor); refuse the second owner with a typed error |
| 7 | Never persist typed text, key chords, field contents or raw titles | FIX | control + storage | Redact at the records boundary (kind + counts, sanitized summary, title policy); canary tests; migration/retention response for existing rows |
| 8 | Repeat-guard reset semantics are real | FIX | control | Call `reset()` on pause/resume and test it (or remove the claim) |
| 9 | HUD and grounding are plugins | FIXED (grounding + HUD plugin lifecycle) | HUD lane / grounding | Grounding registers `GroundingHandle` under `phoenix.desktop.grounding` (26 tests); HUD registers `HudService` under `phoenix.desktop.hud` with a singleton claim (67 lib + 1 integration); control still constructs `NoReviewHud` until the composition round |
| 10 | `phoenix-computer` is a thin adapter | FIX | tools (integration) | Route legacy handlers through the control/driver service or re-scope the design explicitly |
| 11 | Double-Escape kill switch exists or is not claimed | BLOCKED | control + native | Needs the real input hook; until then document stop as tool/HUD-only |
| 12 | MCP surface matches the tool family | FIX | MCP lane | Add annotate to the MCP trait/adapter with the same bounds (its stated reason is stale: `ControlHandle::annotate` exists); real blocker is the HUD |
| 13 | Backend setting is consumed or rejected | PARTIALLY FIXED | config + native | `ToolsConfig::validate` now rejects backends the host build cannot serve (e.g. `wayland` on Windows) with `tools.computer_backend`; the native driver must still consume the setting and return a typed `Unsupported` for Linux Wayland until that backend exists |
| A | Paste policy governs real paste, not free text | FIX | control | Gate only a real paste operation; never infer paste from typed text |
| B | Allowed windows govern the target window | FIX | control | Gate on the bound/target window for element actions, focused window for point actions |
| C | Accessibility is element-level, not window-level | BLOCKED | native (UIA lane) | Adopt `uiautomation` 0.26 on an MTA worker (memo delivered); resolve elements to their own bounds |
| D | Element binding is enforced for every caller | FIX | control + MCP | Re-identify inside the owner (shared by all callers) instead of only in the computer tool adapter |
| E | Action payloads are bounded | FIXED in contracts; control surfacing open | contracts + control | Named limits (text 8192 bytes, chord 64 bytes/8 keys, wait 60 s, notches 100, click count 10) enforced by `Action::validate` with boundary tests; control adapters must surface the typed error |
| F | One capability set across surfaces | FIX | control + MCP/API | Owner decides text/key capability; adapters cannot differ |
| G | Settings defaulting is documented and consistent | FIXED in contracts | contracts/control | `SafetyPolicy` now `#[serde(default, deny_unknown_fields)]` with its Default values unchanged; control should add the same test against the real `ControlSettings` |

Additional verified latent gap: pause during `Reviewing` is ignored, and the watcher ends on `ListenerLost`, so a later HUD confirm could execute without takeover protection (tied to rows 4/5).

## Security audit register (independent read-only review, 2026-12-18)

Confirmed defects; owner is the lane that must fix it.

| ID | Severity | Issue | Owner / status |
|---|---|---|---|
| SEC-1 | High | `ControlHandle::stop` can hang: the reply sender is installed after the stop flag is published, so a fast owner can finish with no sender |
| SEC-2 | High | Unbounded command queue carries full-resolution frame bytes in each queued observation |
| SEC-3 | Medium | No owner-side envelope/idempotency check: a sentinel or `request_id` can execute twice |
| SEC-4 | Medium | Element binding identity ignores window bounds; a same-title window elsewhere can be clicked |
| SEC-5 | Medium | HUD drops Confirm/Cancel/Stop when its bounded event channel is full | FIXED: reserved Stop slot, per-review dedup, first-subscriber-wins stream (72 lib + 1 integration test) |
| SEC-6 | Medium | Capture work is unbounded and outside the rate limiter |
| SEC-7 | Medium | Annotation bounds enforced only in the tool, not at the owner boundary |
| SEC-8 | Medium | Record failures fail open; an access-denied repository is reported as disabled |
| SEC-9 | Medium | A review left on screen after stop keeps a full-screen interactive overlay |
| SEC-10 | Medium | Held keys/buttons are not released when an action enters review |
| SEC-11 | Medium | Grounding sends the full frame, not the ROI crop |
| SEC-12 | Medium | Desktop dispatch is bound to no principal, owner or actual session id |
| SEC-13 | Medium | Stop cannot preempt a synchronous driver call or storage write |
| SEC-14 | Medium | Destructive classification is label-only and bypassed by multi-step input |

Lower-confidence concerns (SEC-15..SEC-23): approval recorded before revalidation; frame/snapshot retained after termination; redacted `Debug` absent for `Observation`/`Action`; unbounded Windows window titles; HUD thread joined without timeout (FIXED: bounded 5 s shutdown with detach); a second `events()` subscription disables the owner's HUD stream (FIXED: first subscriber wins); takeover watcher exits silently on stream close; physical button/wheel does not count as takeover; refusal logs echo window titles.

All are queued by owner; SEC-5/SEC-19 are being fixed in the HUD round. None is marked passed.
| HUD rasterizer | accepted | check/clippy/doc/fmt exit 0; 36 tests passed (22 existing + 14 raster); pure RGBA8 rasterizer with checked allocation, exact `f64 -> i64` conversion (no `as` casts), clipping and source-over blending; no new deps |
| MCP desktop exposure | accepted with host wiring | check 0 in three feature configurations; `--no-deps` clippy 0; 40 tests with `computer-controller` (36 existing + 4 new) and 13 default; advertises exactly desktop_observe/desktop_act/session_status/session_stop/session_resume; ordinary calls bounded by a 4-permit executor while stop/status bypass it - test proves stop answers while act is pending; ControlService locator still needs installing from host composition |
| Live voice adapters | accepted with deferral | crate check exit 0 and `--no-deps` clippy exit 0; 33 new tests pass (openai_realtime 20, live_frame 13); OpenAI Realtime adapter is real (typed endpoint/secret, redacted Debug, bounds enforced, stale turns dropped, interrupt/close idempotent); Gemini Live deferred because its protocol has no client response-cancel event; the crate's 22 pre-existing test failures are in untouched modules (missing `aigateway.json` asset in this checkout); `phoenix-speech` moved to `[workspace.dependencies]` by the integrator |

Gate blockers observed during host integration (pre-existing, not caused by the desktop lanes):
`phoenix-host-composition` has 8 DB tests needing the isolated store plus a BOM in `qa/registration-waivers.json`;
`phoenix-arch-tests` has 4 pre-existing failing gates (hosts budget, panic baseline, missing compat source path, affected planner);
the workspace-wide Clippy `-D warnings` gate fails on pre-existing findings in `phoenix-plugins`, `phoenix-tools` and others;
`cargo check -p phoenix-tools --no-default-features --features desktop` alone stays blocked by the pre-existing ungated `computer::` references
(the substitute `--features desktop,computer` is exit 0). `cargo check -p phoenix-cli --no-default-features` is exit 0.

Estimates are estimates; statuses move only on recorded evidence.

## Session 2026-12-18: PA-10 feature-gating note

`phoenix-tools` now compiles with `--no-default-features --features computer` (exit 0)
and `--no-default-features --features computer,multimodal` (exit 0) after gating the
audio/vision references behind `multimodal`. `ComputerObserve`/`ComputerAct` handlers are
now registered in `handlers::all()` under the `computer` feature (they were defined but
never constructed, so the tools could not dispatch). The plain no-features build still
fails on pre-existing ungated `computer::` references (the same three cfg gates exist at
HEAD), recorded as open; it is not caused by the desktop work.

## Session 2026-12-19/20: continuation (integration lead: main agent)

Baseline re-verified at `cafe1fa0` (detached) plus the uncommitted work: same changed-path set,
no desktop lane running at start (two unrelated Cargo jobs held the shared target dir). The
2026-12-18 note that the advanced plan ends at section 8 is stale for this worktree: sections
9-15 of the advanced revision are present in `2026-12-18-phoenix-desktop-rust-implementation.md`.

| Lane | Case | Verdict | Evidence |
|---|---|---|---|
| Control round 1 | SEC-1, SEC-2, row 8, SEC-9, SEC-10, pause-in-review | accepted | `cargo test -p phoenix-desktop-control -j 1` -> 0, 71 lib + 1 integration; clippy/doc/fmt -> 0. Stop reply is installed before the stop flag is published; bounded 16-command queue with frame-stripped baselines; repeat guard resets on pause/resume; held inputs released before Reviewing; neutral final HUD scene; a pause in Reviewing withdraws the review (approval cancelled by the system). |
| Native title bound | SEC-18 | accepted | one shared `title.rs` authority (256 chars, char boundary) used by the Windows and X11 backends; `cargo test -p phoenix-desktop-native -j 1` -> 0, 71 passed; clippy/doc/fmt -> 0; `--target x86_64-unknown-linux-gnu --all-targets` check -> 0 (no X server, runtime unrun). |
| Grounding ROI | SEC-11 | accepted as PARTIAL | `ground` now crops the frame to the ROI with checked BMP arithmetic and refuses uncropable frames instead of sending the full frame; `verify` still attaches full before/after frames. `cargo test -p phoenix-grounding -j 1` -> 0, 47 passed; clippy/doc/fmt -> 0. |
| MCP annotate | row 12 | accepted (MCP surface) | `desktop_annotate` advertised with the same 64-shape/256-char bounds and a refusing adapter default; `cargo test -p phoenix-mcp --features computer-controller desktop -j 1` -> 0, 7; full suite 43; default 13; clippy/doc -> 0 (fmt: pre-existing drift in untouched files). The host adapter now delegates to the control handle. Runtime annotation still needs the composed HUD. |
| API policy authority | row 1 | accepted with wiring | `install_computer_policy` seeds the API-side policy (first install wins, repeat of the same policy is idempotent, a different one after a write is refused); `cargo test -p phoenix-api-execution --features phoenix-tools/multimodal operator -j 1` -> 0, 30; the CLI installs the shared `desktop_safety_policy` mapping (one authority in host composition); `cargo check -p phoenix-cli --features desktop` -> 0 and `--no-default-features` -> 0; host desktop tests -> 0, 9 passed. |
| Privacy backfill | row 7 (retention) | written; runtime-proved; schema rerun pending | migration 0119 redacts existing action payloads (kind kept), approval summaries and observation window titles; `surreal validate` -> OK on the pinned 4.1.0; an isolated private 18001 instance proved the canaries are removed, the action kind survives and a rerun is idempotent; `cargo test -p phoenix-storage-schema` -> 101, 39/40 (the one failure was the deterministic-order version pin, since extended to 0119; rerun pending). |
| Isolated desktop repository run | DE-01 regression | BLOCKED | Port 18000 was reserved by another run (PID untouched); not started. |
| Control round 2 (privacy boundary) | row 7 (write path), SEC-7 | running | Sanitized action projection, approval summary derived from the action, observation titles dropped, owner-side annotation bounds. |

Status changes from this session: row 1 FIXED (wiring evidence above); row 8 FIXED; SEC-1,
SEC-2, SEC-9, SEC-10, SEC-18 FIXED; SEC-11 PARTIAL (verify path open); row 12 PARTIAL (MCP done,
HUD runtime pending). Row 7 stays open until round 2 lands. Row 5, row 2, row B and SEC-4/SEC-15
are next in the control queue. Counts verified this session: native 71, grounding 47, control 72
(71+1), MCP 7 desktop / 43 full / 13 default, host desktop 9, operator 30. Other crate counts
were not rerun and remain as recorded earlier.

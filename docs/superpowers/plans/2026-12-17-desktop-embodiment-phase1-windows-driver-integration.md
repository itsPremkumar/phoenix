# Desktop Embodiment Phase 1 - Windows Driver and Integration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the Phase 0 contracts and control core into a working Windows desktop embodiment: a `phoenix-desktop-native` driver plugin, the `computer_observe`/`computer_act` tools served through the control plugin, host-composition/CLI wiring, `/api/computer/*` routes, MCP exposure, and durable session records - preserving the behavior of today's `phoenix-computer` tool.

**Architecture:** `phoenix-desktop-native` implements the Phase 0 `Driver` (and a new `Accessibility` capability) with a Windows backend ported from `phoenix-computer`'s `computer_windows.rs`. `phoenix-desktop-control` wraps its owner loop in a `PhoenixPlugin` that registers the driver service and exposes the existing computer tool family. `phoenix-tools`, `phoenix-host-composition`, `phoenix-cli` and `phoenix-api-execution` wire it through features and surface rows. Session, action and approval records flow through the `DesktopRepository` delivered by the storage domain.

**Tech Stack:** Rust 1.99.1, `tokio`, `async-trait`, `serde`, `thiserror`, `uuid`, `enigo 0.6.1`, `xcap 0.10.0`, `windows-sys` (same feature set as `phoenix-computer`), `phoenix-plugin-sdk`, `phoenix-storage-*`.

**Spec:** `docs/superpowers/specs/2026-12-17-desktop-embodiment-design.md`

**Depends on:** Phase 0 plan (`2026-12-17-desktop-embodiment-phase0-contracts-control.md`) and cases DE-01 (storage), DE-02 (config), DE-03 (contracts).

## Global Constraints

- Read `AGENTS.md` and `.agents/skills/phoenix-rust-development/SKILL.md` before editing; use the SurrealDB skills for storage work.
- No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`; no lint suppression; no new `unsafe`; typed errors only.
- Every crate opts into `[lints] workspace = true`; crates without FFI need `#![forbid(unsafe_code)]`.
- Plugin-only feature logic: no desktop business logic in the host; host files only compose, configure and route.
- Three-layer feature defaulting: leaf crate `default = []`, host forwards, CLI owns the default. Check `cargo check -p phoenix-cli --no-default-features -j 1` too.
- Cargo one command at a time, `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`.
- No commits or pushes without explicit human authorization.
- Preserve `phoenix-computer`'s observable tool behavior (`computer_observe` element indices + sentinel, `computer_act` refusals) while migrating its backend.

## Review Notes (integration facts from the wiring research)

- `builtin_handler!` alone is not registration: add each `X::instance()` to `all()` in `crates/plugins/tools/phoenix-tools/src/handlers.rs`, or execution falls through to "not implemented".
- `PluginHost::mount` rejects a plugin whose `requested_permissions` are not granted by its activation; remember `tools.register`, `services.register`, `routes.register`, `tasks.spawn`.
- Plugin route namespaces are restricted to `/api/plugins/<plugin-id>/...`; `/api/computer/*` is a host route owned by `crates/hosts/phoenix-api-execution/src/execution/operator.rs`.
- Arch gates: `boundaries.toml` (crate edges), `composition_budget.toml` (plugins budget 546404), `unwired-crates.toml` (G8: a crate with no consumer fails), `no_panics_baseline.toml`, and `qa/registration-waivers.json` for dynamic registrations.
- `phoenix-tools`' existing `computer` feature gates only re-exports; the new `desktop` subsystem must gate fields, initializers, specs and match arms together.

## Review Focus

1. `computer_observe` element indices must still resolve against a fresh capture and stale sentinels must still be refused - Task 5/10.
2. A plugin that mounts but whose tools are never reachable (handler not in `all()`, feature not forwarded) - Task 7/11.
3. Physical-input provenance on Windows: injected events must not pause or clear Confirm - Task 6/12.
3. Records must carry artifact references, never frames - Task 13.
4. Stop must win over an in-flight action and release held inputs - Task 14.

---

## File Structure

```
crates/contracts/phoenix-desktop-types/src/accessibility.rs      # ObservedElement, Accessibility trait
crates/plugins/desktop/phoenix-desktop-native/
  Cargo.toml
  src/lib.rs
  src/plugin.rs                                                 # PhoenixPlugin + manifest + service
  src/service.rs                                                # DriverService handle
  src/windows/mod.rs                                            # backend assembly
  src/windows/capture.rs                                        # monitors, screenshot, pointer, active window
  src/windows/input.rs                                          # enigo primitives + held tracking
  src/windows/accessibility.rs                                  # window/element enumeration
crates/plugins/desktop/phoenix-desktop-control/
  src/plugin.rs                                                 # PhoenixPlugin wrapper (added in Phase 1)
  src/tools.rs                                                  # computer_observe/computer_act adapters
crates/plugins/tools/phoenix-tools/src/...                       # feature, family, specs, handlers, policy
crates/hosts/phoenix-host-composition/src/...                    # surface rows, registration, features
crates/hosts/phoenix-cli/{Cargo.toml,src/ops/capabilities.rs}    # feature default + doctor probe
crates/hosts/phoenix-api-execution/src/execution/operator.rs     # R0375-R0377 routes
crates/plugins/tools/phoenix-mcp/src/...                         # MCP exposure
crates/kernel/phoenix-arch-tests/*.toml                          # boundaries, budget, unwired, no-panics
```

---

### Task 1: Accessibility capability in the contracts

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/accessibility.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`, `src/testing.rs`

**Interfaces:**
- Consumes: `Rect`, `DesktopError`, `WindowInfo`.
- Produces:
  - `pub struct ObservedElement { pub index: usize, pub role: String, pub label: String, pub actionable: bool }`
  - `pub trait Accessibility: Send + Sync { fn windows(&self) -> Result<Vec<WindowInfo>, DesktopError>; fn elements(&self, window: &WindowInfo) -> Result<Vec<ObservedElement>, DesktopError>; fn focus(&self, window: &WindowInfo) -> Result<(), DesktopError>; }`
  - `FakeAccessibility` in `testing.rs` with scriptable windows/elements.

- [ ] **Step 1:** Write the failing tests - `elements` returns the scripted list; a window not in the script returns an empty list; indices are contiguous from zero.
- [ ] **Step 2:** Run `cargo test -p phoenix-desktop-types accessibility -j 1`, expect FAIL (not defined).
- [ ] **Step 3:** Implement the types, the trait, and the fake; document with `# Errors` sections.
- [ ] **Step 4:** Run the same command, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 2: Scaffold `phoenix-desktop-native`

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-native/Cargo.toml`, `src/lib.rs`, `src/plugin.rs`, `src/service.rs`
- Modify: root `Cargo.toml` (`members`, `[workspace.dependencies]`)

**Interfaces:**
- Produces:
  - `pub const PLUGIN_ID: &str = "phoenix.desktop.native";`
  - `pub const DRIVER_SERVICE: &str = "phoenix.desktop.driver";`
  - `pub struct DriverService { driver: Arc<dyn Driver>, accessibility: Arc<dyn Accessibility> }` with `new`, `driver()`, `accessibility()`.
  - `pub struct DesktopNativePlugin` implementing `PhoenixPlugin`; `activate` registers `DriverService` and declares capabilities `desktop.capture`, `desktop.input`, `desktop.window`, `desktop.accessibility`.

- [ ] **Step 1:** Write a failing test that `DesktopNativePlugin.manifest()` has id `phoenix.desktop.native`, api version 1, and passes `validate_manifest`.
- [ ] **Step 2:** Run `cargo test -p phoenix-desktop-native -j 1`, expect FAIL.
- [ ] **Step 3:** Implement the manifest, `PhoenixPlugin` methods and service type. Windows-only deps go under `[target.'cfg(windows)'.dependencies]` (`enigo`, `xcap`, `windows-sys` with the same features as `phoenix-computer`). Other targets get a `Driver` returning `DesktopError::Unsupported`.
- [ ] **Step 4:** Run the test, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 3: Windows capture, monitors, pointer and active window

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-native/src/windows/{mod.rs,capture.rs}`
- Test: unit tests inside `capture.rs`

**Interfaces:**
- Consumes: `Driver` trait, `Observation`, `CaptureRequest`, `MonitorInfo`, `PointerState`, `WindowInfo`.
- Produces: `WindowsDriver` implementing `Driver`'s observation half (`monitors`, `capture`, `active_window`, `pointer`, `capabilities`).

- [ ] **Step 1:** Write failing tests: `monitors` returns at least one monitor with non-empty bounds on an interactive desktop (skip-by-return-`Ok` is forbidden - if no desktop is attached, the test asserts `DesktopError::Unsupported` instead); `capture` returns an observation whose `bounds` equal the requested monitor's bounds and whose id increments; a zero-sized `max_size` is `InvalidInput`.
- [ ] **Step 2:** Run `cargo test -p phoenix-desktop-native capture -j 1`, expect FAIL.
- [ ] **Step 3:** Port the Win32 calls from `crates/plugins/tools/phoenix-computer/src/computer_windows.rs`: `EnumWindows`/`GetWindowRect`/`GetForegroundWindow`/DPI awareness, `xcap` for the screenshot. Keep FFI declarations behind the existing safe wrappers and follow the repo's unsafe review format - do not add new `unsafe` blocks beyond what the port needs, and carry a `// SAFETY:` comment for each retained one.
- [ ] **Step 4:** Run the tests, expect PASS with the count reported.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 4: Windows input primitives and held-input tracking

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-native/src/windows/input.rs`

**Interfaces:**
- Produces: `Driver::perform(Primitive)` on `WindowsDriver` using `enigo`, tracking pressed keys/buttons so a later release-all can unwind them in reverse order.

- [ ] **Step 1:** Write failing tests against a `FakeDriver`-style recorder for the held list: press `Key` and `Button`, release-all yields releases in reverse order; a failed release keeps the item tracked. (The real `enigo` call is exercised by a Windows-only integration test that moves the pointer to a harmless coordinate and back.)
- [ ] **Step 2:** Run `cargo test -p phoenix-desktop-native input -j 1`, expect FAIL.
- [ ] **Step 3:** Implement `perform` and `release_all`.
- [ ] **Step 4:** Run the tests, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 5: Windows accessibility enumeration

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-native/src/windows/accessibility.rs`

**Interfaces:**
- Produces: `Accessibility` for Windows: enumerate visible top-level windows and their child controls via Win32 `EnumChildWindows` + `GetWindowTextW`/`GetClassNameW` (parity with today's `phoenix-computer`), with indices contiguous per observation; `focus` calls `SetForegroundWindow`.

- [ ] **Step 1:** Write failing tests: the element list for the desktop contains at least the test process window on an interactive desktop; indices are `0..n`; an element carries a non-empty role.
- [ ] **Step 2:** Run `cargo test -p phoenix-desktop-native accessibility -j 1`, expect FAIL.
- [ ] **Step 3:** Port the enumeration from `computer_windows.rs` (the `CaptureState` thread-local pattern included), keeping behavior identical: same window ordering, same label sources, same visibility filter.
- [ ] **Step 4:** Run the tests, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 6: Windows input-event stream for takeover

**Files:**
- Modify: `crates/plugins/desktop/phoenix-desktop-native/src/windows/input.rs`
- Create: `crates/plugins/desktop/phoenix-desktop-native/src/windows/hooks.rs`

**Interfaces:**
- Produces: `Driver::input_events` fed by `WH_KEYBOARD_LL`/`WH_MOUSE_LL`. Each `InputEvent` carries `injected: bool` from `LLKHF_INJECTED`/`LLMHF_INJECTED` plus a session tag in `dwExtraInfo` written by our injection path, so our own input is `injected == true` and other software's synthetic input is flagged where the OS reports it.

- [ ] **Step 1:** Write failing tests for the pure classifier `classify(flags, extra_info, session_tag) -> bool` (injected): our tag is injected; the OS injected flag without our tag is injected; no flags is physical.
- [ ] **Step 2:** Run `cargo test -p phoenix-desktop-native classify -j 1`, expect FAIL.
- [ ] **Step 3:** Implement the classifier and hook thread; the hook posts into a bounded `tokio::sync::mpsc` sender and returns immediately (never blocks).
- [ ] **Step 4:** Run the tests, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 7: `phoenix-desktop-control` plugin wrapper and tool adapters

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-control/src/plugin.rs`, `src/tools.rs`
- Modify: `crates/plugins/desktop/phoenix-desktop-control/src/lib.rs`, `Cargo.toml`

**Interfaces:**
- Consumes: `Owner`, `ControlHandle`, `DriverService`, `SafetyPolicy`, `DesktopRepository`.
- Produces:
  - `pub const PLUGIN_ID: &str = "phoenix.desktop.control";`
  - `pub struct DesktopControlPlugin` implementing `PhoenixPlugin`; `activate` resolves the driver service and the desktop repository from `PluginContext`, builds `SafetyPolicy` from config, spawns the owner, and registers the `computer_observe`/`computer_act` tools.
  - `pub struct ComputerObserveTool` / `ComputerActTool` implementing `PhoenixTool`, delegating to the control handle.

- [ ] **Step 1:** Write failing tests: the manifest is valid and requests `tools.register`, `services.register`, `tasks.spawn`; `ComputerActTool.execute` with a stale envelope returns a `ToolOutput` error mentioning the stale observation (not a panic).
- [ ] **Step 2:** Run `cargo test -p phoenix-desktop-control plugin -j 1`, expect FAIL.
- [ ] **Step 3:** Implement; tool specs are moved from `phoenix-tools` verbatim (same names, descriptions and schemas) so operator-visible behavior does not change.
- [ ] **Step 4:** Run the tests, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 8: `phoenix-tools` desktop feature

**Files:**
- Modify: `crates/plugins/tools/phoenix-tools/Cargo.toml`, `src/lib.rs`, `src/builtins.rs`, `src/handlers.rs`

**Interfaces:**
- Produces: feature `desktop = ["dep:phoenix-desktop-control"]`; `pub const DESKTOP_FAMILY: &[&str] = &["computer_observe", "computer_act", "computer_session_status", "computer_session_stop", "computer_session_resume", "desktop_annotate"];`

- [ ] **Step 1:** Run the existing guard test first: `cargo test -p phoenix-tools every_advertised_workspace_tool_has_a_handler -j 1` and record it as the baseline.
- [ ] **Step 2:** Add the feature, re-export, family constant, specs and handlers; add every `DesktopX::instance()` to `all()`.
- [ ] **Step 3:** Run `cargo test -p phoenix-tools -j 1` and `cargo check -p phoenix-tools --no-default-features --features desktop -j 1`; expect PASS for both, count reported.
- [ ] **Step 4:** Commit only when authorized.

---

### Task 9: Host composition and CLI feature

**Files:**
- Modify: `crates/hosts/phoenix-host-composition/{Cargo.toml,src/lib.rs,src/plugin_surface.rs}`, `crates/hosts/phoenix-cli/{Cargo.toml,src/ops/capabilities.rs}`

**Interfaces:**
- Produces: plugin id/service constants in `plugin_surface.rs` with `SURFACE` rows; `add_builtin_plugin` registration; `desktop = [...]` feature forwarding; `desktop` in the CLI's default features; `TOOL_FAMILIES` probe entry.

- [ ] **Step 1:** Run `cargo test -p phoenix-host-composition canonical_surface_keys_match_the_plugin_manifests every_composed_plugin_public_key_is_declared_once -j 1` and record the baseline.
- [ ] **Step 2:** Wire the plugin and features; update the clash test's family list.
- [ ] **Step 3:** Run `cargo test -p phoenix-host-composition -j 1`, `cargo test -p phoenix-cli capabilities -j 1`, and `cargo check -p phoenix-cli --no-default-features -j 1`; expect PASS.
- [ ] **Step 4:** Commit only when authorized.

---

### Task 10: `/api/computer/*` routes

**Files:**
- Modify: `crates/hosts/phoenix-api-execution/src/execution/operator.rs`, its tests, `PHOENIX_PRODUCTION_MASTER_PLAN.md` R0375-R0377 rows (only to tick them when verified)

**Interfaces:**
- Produces: `POST /api/computer/dispatch` (observe/act with envelope + action), `GET /api/computer/policy`, `PUT /api/computer/policy` (validated through `SafetyPolicy::validate`). Handlers resolve the control handle; a missing desktop plugin returns 503 with an actionable message.

- [ ] **Step 1:** Write failing route tests: dispatch with a stale envelope is 409; policy round-trips; an invalid policy is 400; without the plugin the route is 503.
- [ ] **Step 2:** Run `cargo test -p phoenix-api-execution operator -j 1`, expect FAIL.
- [ ] **Step 3:** Implement the handlers.
- [ ] **Step 4:** Run the tests, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 11: MCP exposure

**Files:**
- Modify: `crates/plugins/tools/phoenix-mcp/src/servers/computercontroller/mod.rs` (or a new desktop server module registered in `servers/mod.rs` and `BUILTIN_EXTENSIONS`)

**Interfaces:**
- Produces: MCP tools `desktop_observe`, `desktop_act`, `session_status`, `session_stop`, `session_resume`, `desktop_annotate` backed by the control handle, with `session_stop` processed out-of-band while a slow action is in flight.

- [ ] **Step 1:** Write failing tests over an in-memory duplex: `tools/list` contains the six names; `session_stop` during a pending `desktop_act` returns before the act resolves.
- [ ] **Step 2:** Run `cargo test -p phoenix-mcp desktop -j 1`, expect FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the tests, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 12: Session records through the storage domain

**Files:**
- Modify: `crates/plugins/desktop/phoenix-desktop-control/src/owner.rs`, `src/plugin.rs`
- Test: `crates/plugins/desktop/phoenix-desktop-control/tests/records.rs`

**Interfaces:**
- Consumes: `DesktopRepository` from `phoenix-storage-desktop-repos`.
- Produces: every session start/end, action outcome, approval decision and annotation batch written through the repository; frames are never written - only `artifact_ref` strings when recording is enabled.

- [ ] **Step 1:** Write the failing test with an in-memory recording repository: a session with one confirmed destructive action yields one session row, one observation row per capture, one action row with `outcome = "confirmed"`, one approval row.
- [ ] **Step 2:** Run `cargo test -p phoenix-desktop-control records -j 1`, expect FAIL.
- [ ] **Step 3:** Implement the writes (fire-and-forget is not allowed - failures are logged and surfaced in the session status).
- [ ] **Step 4:** Run the test, expect PASS.
- [ ] **Step 5:** Commit only when authorized.

---

### Task 13: Arch-test manifests and gates

**Files:**
- Modify: `crates/kernel/phoenix-arch-tests/{boundaries.toml,composition_budget.toml,unwired-crates.toml,no_panics_baseline.toml}` as the gates require; `qa/registration-waivers.json` only if a dynamic registration cannot be resolved statically.

- [ ] **Step 1:** Run `cargo test -p phoenix-arch-tests -j 1` and record which gates fail.
- [ ] **Step 2:** Add the minimum manifest entries (never disable a gate).
- [ ] **Step 3:** Re-run; expect PASS. Report the plugin budget delta.
- [ ] **Step 4:** Commit only when authorized.

---

### Task 14: End-to-end fixture run and final gates

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-control/tests/windows_e2e.rs` (Windows-gated)
- Modify: `PHOENIX_LIVE_TEST_RESULTS.md` (evidence), `PHOENIX_PERFORMANCE_BASELINE.md` (measured latencies)

- [ ] **Step 1:** Build a fixture: a small test window with one button; the scripted model provider drives `computer_observe` -> `computer_act(click)` -> verifies the button's visible change.
- [ ] **Step 2:** Run it through `phoenix exec` with the scripted provider on this host; record expected vs observed, commands, exit codes and counts.
- [ ] **Step 3:** Measure capture p50 and click ack p50 over 20 iterations with `cargo bench` or a criterion-free timing test; record in the performance baseline.
- [ ] **Step 4:** Run the full gates:
  - `cargo check --workspace --all-targets -j 1`
  - `cargo rustc --workspace --all-targets -j 1 -- -D warnings`
  - `cargo clippy --workspace --all-targets -j 1 -- -D warnings`
  - `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps -j 1`
  - `cargo check -p phoenix-cli --no-default-features -j 1`
  Report each exit code; a partial run is never reported as a full build.
- [ ] **Step 5:** Commit only when authorized.

---

## Self-Review

- **Spec coverage:** driver plugin, tools, config mapping, host wiring, API, MCP, storage records, arch gates and evidence - the design's Phase 1 row plus the "Surfaces" and "SurrealDB records" sections. HUD, grounding models, voice and non-Windows backends remain in later plans.
- **Behavior preservation:** Task 7 moves tool specs verbatim; Task 5 ports the element enumeration with identical ordering and filters.
- **Review focus:** each integration failure mode is pinned to a task.

# Desktop Embodiment Phase 0 - Contracts and Control Core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the platform-independent foundation of Phoenix's desktop embodiment as two plugin crates - `phoenix-desktop-types` (contracts) and `phoenix-desktop-control` (session owner, safety gates, envelopes, repeat guard) - fully unit-tested against fake drivers and overlays, with no OS calls and no database.

**Architecture:** A contracts crate defines geometry, observations, actions, session state, safety policy, HUD scenes and model-role types as plain serializable Rust with typed errors. A control plugin implements the single action owner: it validates observation envelopes, classifies destructive actions, parks them in `Reviewing` until a local confirm, guards repeats, pauses on physical takeover, and releases held inputs on stop. OS drivers and native HUDs implement the same traits later (Phase 1+), so the control core is testable on any platform.

**Tech Stack:** Rust 1.99.1 (workspace pin), `tokio`, `async-trait`, `serde`/`serde_json`, `thiserror`, `uuid`, `futures`. No new external crates are required for this phase; no unsafe.

**Spec:** `docs/superpowers/specs/2026-12-17-desktop-embodiment-design.md`

## Global Constraints

- Read `AGENTS.md` and `.agents/skills/phoenix-rust-development/SKILL.md` before editing.
- No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `let _ = <fallible>;`, `.ok()` on must-handle errors (workspace Clippy denies them).
- No `unsafe` (these crates need `#![forbid(unsafe_code)]`).
- No lint suppression; every crate opts into the workspace lint table with `[lints] workspace = true`.
- Typed errors only (`thiserror`), with actionable context at boundaries; no stringly errors.
- Every public item documented (workspace `missing_docs`-style conventions where enabled).
- Cargo commands run one at a time with `-j 1` and `CARGO_TARGET_DIR=C:\phx-t` (this host).
- Commits only when the human authorizes them; the commit steps below are marked accordingly.
- No database, no OS calls, no platform `cfg` code in this phase.

## Review Focus

These are the failure modes most likely to bite, each pinned to a task's tests:

1. Coordinate conversion silently flipping or truncating on multi-monitor negative origins - Task 2.
2. A stale observation envelope being accepted after bounds changed - Task 5 and Task 11.
3. The local confirm being clearable by a model/MCP request instead of a physical confirm - Task 12.
4. Held keys/buttons stranded when a stop races an in-flight action - Task 14.
5. Physical takeover mistaken for injected events (or vice versa), pausing itself forever - Task 13.

---

## File Structure

```
crates/contracts/phoenix-desktop-types/
  Cargo.toml
  src/lib.rs                  # module index + re-exports, #![forbid(unsafe_code)]
  src/geometry.rs             # Rect, NormPoint, MonitorInfo, CoordinateMapper
  src/observation.rs          # ObservationId, Observation, CaptureRequest, WindowInfo, PointerState
  src/action.rs               # Action, Target, Primitive, Update
  src/session.rs              # SessionState, Envelope, Status, ReviewOutcome
  src/safety.rs               # SafetyPolicy, DestructiveClass, classify()
  src/hud.rs                  # HudScene, HudContext, OverlayShape, ReviewPrompt
  src/models.rs               # GroundRequest, GroundResult, Check, Verdict
  src/error.rs                # DesktopError, ControlError, OverlayError, ModelError
  src/testing.rs              # FakeDriver, FakeOverlay (feature = "testing")
crates/plugins/desktop/phoenix-desktop-control/
  Cargo.toml
  src/lib.rs                  # plugin manifest + entry points
  src/owner.rs                # Owner: single action owner, history, queue
  src/gate.rs                 # destructive classification + repeat guard
  src/review.rs               # Reviewing state, local confirm/cancel
  src/takeover.rs             # physical input listener abstraction + pause
  tests/control_session.rs    # end-to-end owner loop against fakes
```

One responsibility per file, mirroring the design's module names so later phases can port platform code without moving the core.

---

### Task 1: Scaffold `phoenix-desktop-types`

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/Cargo.toml`
- Create: `crates/contracts/phoenix-desktop-types/src/lib.rs`
- Modify: `Cargo.toml` (workspace `members` + `[workspace.dependencies]`)

**Interfaces:**
- Produces: workspace member `phoenix-desktop-types`; `lib.rs` declaring `pub mod geometry; observation; action; session; safety; hud; models; error;` (files added task by task).

- [ ] **Step 1: Create the manifest**

```toml
[package]
name = "phoenix-desktop-types"
description = "Platform-independent desktop embodiment contracts for Phoenix"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[features]
testing = []

[dependencies]
serde.workspace = true
serde_json.workspace = true
thiserror.workspace = true
uuid.workspace = true

[lints]
workspace = true
```

- [ ] **Step 2: Create `src/lib.rs`**

```rust
#![forbid(unsafe_code)]
//! Platform-independent contracts for Phoenix desktop embodiment.
```

- [ ] **Step 3: Register the crate**

Add `"crates/contracts/phoenix-desktop-types",` to `[workspace] members` and
`phoenix-desktop-types = { path = "crates/contracts/phoenix-desktop-types" }` to
`[workspace.dependencies]` in the root `Cargo.toml` (keep the existing alphabetical-ish
grouping; do not reformat unrelated lines).

- [ ] **Step 4: Verify it compiles**

Run: `cargo check -p phoenix-desktop-types -j 1`
Expected: exit 0.

- [ ] **Step 5: Commit (only when commits are authorized)**

```bash
git add Cargo.toml Cargo.lock crates/contracts/phoenix-desktop-types
git commit -m "feat(desktop): scaffold phoenix-desktop-types contracts crate"
```

---

### Task 2: Geometry and coordinate mapping

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/geometry.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`

**Interfaces:**
- Consumes: `DesktopError` from `error.rs` (Task 3 defines it; this task adds the `InvalidInput` variant it needs).
- Produces:
  - `pub struct Rect { pub x: i32, pub y: i32, pub width: u32, pub height: u32 }`
  - `pub struct NormPoint { pub x: f64, pub y: f64 }` with `NormPoint::clamp()`
  - `pub struct MonitorInfo { pub id: String, pub bounds: Rect, pub scale: f64 }`
  - `pub struct CoordinateMapper { monitors: Vec<MonitorInfo> }` with
    `new(monitors) -> Result<Self, DesktopError>`,
    `bounds(monitor_id: Option<&str>) -> Result<Rect, DesktopError>`,
    `to_pixels(point: NormPoint, bounds: Rect) -> Result<(i32, i32), DesktopError>`,
    `to_norm(x: i32, y: i32, bounds: Rect) -> Result<NormPoint, DesktopError>`
    (the last two are associated functions - Clippy `unused_self`; they are pure
    mappings and take no `&self`). Float-to-int conversion goes through
    `num_traits::ToPrimitive::to_i32`, never an `as` cast.

- [ ] **Step 1: Write the failing tests** (in `geometry.rs` under `#[cfg(test)]`)

```rust
#[test]
fn norm_round_trips_within_one_pixel_on_a_negative_origin_monitor() {
    let mapper = CoordinateMapper::new(vec![MonitorInfo {
        id: "left".into(),
        bounds: Rect { x: -1920, y: 0, width: 1920, height: 1080 },
        scale: 1.0,
    }]).expect("one monitor");
    let bounds = mapper.bounds(Some("left")).expect("known monitor");
    let point = NormPoint { x: 0.25, y: 0.75 };
    let (x, y) = mapper.to_pixels(point, bounds).expect("inside bounds");
    assert_eq!((x, y), (-1440, 810));
    let back = mapper.to_norm(x, y, bounds).expect("round trip");
    assert!((back.x - point.x).abs() < 1e-9);
    assert!((back.y - point.y).abs() < 1e-9);
}

#[test]
fn an_unknown_monitor_is_a_typed_error_and_not_a_silent_default() {
    let mapper = CoordinateMapper::new(vec![]).expect("empty is valid");
    let error = mapper.bounds(Some("missing")).expect_err("unknown monitor");
    assert!(matches!(error, DesktopError::InvalidInput(_)));
}

#[test]
fn out_of_bounds_points_are_refused_not_clamped() {
    let mapper = CoordinateMapper::new(vec![MonitorInfo {
        id: "m".into(),
        bounds: Rect { x: 0, y: 0, width: 100, height: 100 },
        scale: 1.0,
    }]).expect("one monitor");
    let bounds = mapper.bounds(Some("m")).expect("known");
    assert!(mapper.to_pixels(NormPoint { x: 1.5, y: 0.5 }, bounds).is_err());
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p phoenix-desktop-types geometry -j 1`
Expected: FAIL - `CoordinateMapper` not defined.

- [ ] **Step 3: Implement** the types and methods in `geometry.rs`, add
  `DesktopError::InvalidInput(String)` in `error.rs`, and `pub mod geometry;` in `lib.rs`.
  `to_pixels` multiplies by `width`/`height` and rounds; it refuses a point outside
  `0.0..=1.0` or a zero-sized `Rect`. `to_norm` divides by bounds and refuses a pixel
  outside the rect.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p phoenix-desktop-types geometry -j 1`
Expected: PASS, 3 tests.

- [ ] **Step 5: Commit (only when commits are authorized)**

```bash
git add crates/contracts/phoenix-desktop-types
git commit -m "feat(desktop): geometry and coordinate mapping with round-trip tests"
```

---

### Task 3: Typed errors

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/error.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub enum DesktopError { InvalidInput(String), Unsupported(String), StaleObservation(u64), PermissionDenied(String), Io(String) }`
  - `pub enum ControlError { InvalidRequest(String), Driver(DesktopError), Overlay(String), Denied(String) }`
  - `pub enum OverlayError { Unsupported(String), Platform(String) }`
  - `pub enum ModelError { Config(String), Unavailable(String), InvalidResponse(String) }`
  All `#[derive(Debug, thiserror::Error)]` with `#[error(...)]` messages that name the bad value.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn errors_name_the_offending_value() {
    let error = DesktopError::StaleObservation(7);
    assert!(error.to_string().contains('7'));
}
```

- [ ] **Step 2: Run it and verify it fails** - `cargo test -p phoenix-desktop-types error -j 1`, FAIL: not defined.

- [ ] **Step 3: Implement** the four enums; no `From<String>` conversions (no stringly errors).

- [ ] **Step 4: Verify** - `cargo test -p phoenix-desktop-types error -j 1`, PASS.

- [ ] **Step 5: Commit (only when commits are authorized)** - `git commit -m "feat(desktop): typed desktop/control/overlay/model errors"`.

---

### Task 4: Observation types

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/observation.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`

**Interfaces:**
- Consumes: `Rect`, `MonitorInfo` (Task 2); `DesktopError` (Task 3).
- Produces:
  - `pub struct ObservationId(pub u64);`
  - `pub struct PointerState { pub x: i32, pub y: i32, pub left: bool, pub right: bool }`
  - `pub struct WindowInfo { pub title: String, pub bounds: Rect, pub focused: bool }`
  - `pub struct CaptureRequest { pub monitor_id: Option<String>, pub max_size: Option<(u32, u32)> }`
  - `pub struct Observation { pub id: ObservationId, pub at_ms: u64, pub monitors: Vec<MonitorInfo>, pub bounds: Rect, pub frame: Option<Vec<u8>>, pub pointer: Option<PointerState>, pub active_window: Option<WindowInfo> }`
  - `Observation::resolve(&self, id: ObservationId) -> Result<Rect, DesktopError>` - returns
    `StaleObservation(id.0)` when the ID is not the current one.

- [ ] **Step 1: Write the failing tests** - one serde round-trip test for `Observation`
  (JSON) and one test that `resolve` on a mismatched ID returns `StaleObservation`.
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-types observation -j 1`.
- [ ] **Step 3: Implement** the types with `Serialize`/`Deserialize` derives.
- [ ] **Step 4: Verify pass** - same command, PASS 2 tests.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 5: Actions, targets and session updates

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/action.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`

**Interfaces:**
- Consumes: `NormPoint` (Task 2).
- Produces:
  - `pub enum Target { Point(Box<NormPoint>), Element(u32) }` (boxed to clear
    rustc `variant_size_differences` against `Element(u32)`)
  - `pub enum MouseButton { Left, Right, Middle }`
  - `pub enum Action { Move { to: Target }, Click { target: Target, button: MouseButton, count: u8 }, Drag { from: Target, to: Target }, Scroll { target: Target, notches: i32 }, Key { chord: String, down: bool }, Type { text: String }, Wait { ms: u64 } }`
  - `pub enum Primitive { PointerMove { x: i32, y: i32 }, Button { button: MouseButton, pressed: bool }, Wheel { delta: i32 }, Key { name: String, pressed: bool }, Text { text: String } }`
  - `pub enum Update { Ready(Action), Primitive(Primitive), Refused(String) }`

- [ ] **Step 1: Write the failing tests** - serde round-trip for every `Action` variant
  (table-driven) and a test that `Action::Click { count: 0 }` is rejected by
  `Action::validate(&self) -> Result<(), DesktopError>`.
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-types action -j 1`.
- [ ] **Step 3: Implement** the enums (serde tagged like the existing
  `phoenix-computer` `ElementAction`: `#[serde(tag = "kind", rename_all = "snake_case")]`).
- [ ] **Step 4: Verify pass** - same command, PASS.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 6: Session state and envelopes

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/session.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`

**Interfaces:**
- Consumes: `ObservationId` (Task 4).
- Produces:
  - `pub enum SessionState { Idle, Active, Paused, Reviewing, Editing, Terminated }`
  - `pub struct Envelope { pub observation_id: ObservationId, pub revision: u64 }`
  - `pub struct Status { pub state: SessionState, pub revision: u64, pub review_id: Option<u64> }`
  - `pub enum ReviewOutcome { Confirmed, Cancelled, TimedOut }`

- [ ] **Step 1: Write the failing tests** - `SessionState` serde round-trip and a test
  that `Status::transition(SessionState::Reviewing)` increments the revision and sets
  `review_id` only in `Reviewing`.
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-types session -j 1`.
- [ ] **Step 3: Implement**.
- [ ] **Step 4: Verify pass**.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 7: Safety policy and destructive classification

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/safety.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub enum DestructiveClass { Destructive, External, Benign }`
  - `pub fn classify(label: &str) -> DestructiveClass` - case-insensitive word
    match: `delete|remove|trash|erase|send|submit|purchase|buy|pay|checkout|format|wipe`
    and shell verbs `rm|rmdir|del|erase|shred|unlink|mkfs|dd|wipefs|truncate|chmod|chown|chgrp|setfacl|remove-item|diskpart|icacls|revoke|grant` map to
    `Destructive`; `post|publish|upload|share|transfer` map to `External`; everything
    else is `Benign`.
  - `pub struct SafetyPolicy { pub confirm: ConfirmPolicy, pub allowed_windows: Vec<String>, pub allow_paste: bool, pub max_actions_per_second: u32, pub takeover_deadband_px: i32 }`
  - `pub enum ConfirmPolicy { Destructive, Always, Never }`
  - `SafetyPolicy::gate(&self, label: &str, window: Option<&str>) -> Result<bool, ControlError>` -
    returns `Ok(true)` when local confirmation is required, `Ok(false)` when the
    action may proceed, and `Err(Denied)` for a window outside `allowed_windows`.

- [ ] **Step 1: Write the failing tests** - a table test over labels
  (`"Delete file"` → Destructive, `"Submit form"` → Destructive, `"Read page"` →
  Benign), a test that `ConfirmPolicy::Never` still denies a disallowed window, and a
  test that `max_actions_per_second == 0` is rejected by `SafetyPolicy::validate()`.
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-types safety -j 1`.
- [ ] **Step 3: Implement** (port the word lists from the design's safety model; keep
  them as named `const` slices in this module - one authority).
- [ ] **Step 4: Verify pass**.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 8: HUD scene types

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/hud.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`

**Interfaces:**
- Consumes: `NormPoint`, `Rect` (Task 2).
- Produces:
  - `pub enum OverlayShape { Circle { center: NormPoint, radius_px: f64 }, Box { bounds: Rect }, Arrow { from: NormPoint, to: NormPoint }, Label { at: NormPoint, text: String } }`
  - `pub struct ReviewPrompt { pub review_id: u64, pub summary: String, pub deadline_ms: Option<u64> }`
  - `pub struct HudContext { pub status_text: String, pub review: Option<ReviewPrompt>, pub review_target: Option<NormPoint> }`
  - `pub struct HudScene { pub bounds: Rect, pub shapes: Vec<OverlayShape>, pub context: HudContext }`
  - `HudScene::clear_annotations(&mut self)` (shapes only, context stays).

- [ ] **Step 1: Write the failing tests** - serde round-trip of a scene with one of
  each shape, and `clear_annotations` keeps the review prompt.
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-types hud -j 1`.
- [ ] **Step 3: Implement** with `#[serde(tag = "kind", rename_all = "snake_case")]` on
  `OverlayShape` (matches DeskDive's wire shape and keeps MCP JSON readable).
- [ ] **Step 4: Verify pass**.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 9: Grounding and verification types

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/models.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs`

**Interfaces:**
- Consumes: `NormPoint`, `Rect` (Task 2); `Observation` (Task 4).
- Produces:
  - `pub struct GroundRequest { pub query: String, pub roi: Rect }`
  - `pub struct GroundResult { pub point: NormPoint, pub bounds: Option<Rect>, pub confidence: f64 }`
  - `pub struct Check { pub expected_effect: String, pub stop_condition: Option<String>, pub before: Observation, pub after: Observation, pub roi: Option<Rect> }`
  - `pub enum Verdict { Passed, Failed { reason: String }, Uncertain { reason: String } }`

- [ ] **Step 1: Write the failing tests** - serde round-trip and a test that
  `Verdict::Uncertain` serializes with its reason (never silently becomes `Failed`).
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-types models -j 1`.
- [ ] **Step 3: Implement**.
- [ ] **Step 4: Verify pass**.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 10: Driver and HUD traits plus fakes

**Files:**
- Create: `crates/contracts/phoenix-desktop-types/src/testing.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/lib.rs` (`#[cfg(any(test, feature = "testing"))] pub mod testing;`)
- Modify: `crates/contracts/phoenix-desktop-types/Cargo.toml` (testing feature already declared in Task 1)

**Interfaces:**
- Consumes: everything above.
- Produces:
  - `pub trait Driver: Send + Sync { fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError>; fn capture(&self, request: CaptureRequest) -> Result<Observation, DesktopError>; fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError>; fn pointer(&self) -> Result<Option<PointerState>, DesktopError>; fn perform(&self, primitive: Primitive) -> Result<(), DesktopError>; fn input_events(&self) -> tokio::sync::mpsc::Receiver<InputEvent>; fn capabilities(&self) -> Capabilities; }`
  - `pub struct InputEvent { pub kind: InputKind, pub injected: bool }`, `pub enum InputKind { Key, PointerMove, Button }`
  - `pub struct Capabilities { pub capture: bool, pub input: bool, pub hud: bool, pub accessibility: bool }`
  - `pub trait Hud: Send + Sync { fn present(&self, scene: HudScene) -> Result<(), OverlayError>; fn events(&self) -> tokio::sync::mpsc::Receiver<HudEvent>; fn hide_for_capture(&self) -> Result<(), OverlayError>; fn restore_after_capture(&self) -> Result<(), OverlayError>; }`
  - `pub enum HudEvent { Confirm(u64), Cancel(u64), Stop }`
  - `pub struct FakeDriver` - scriptable monitors, an observation counter, a record of performed primitives, and an input-event sender the test controls.
  - `pub struct FakeHud` - records presented scenes and lets the test emit `HudEvent`s.

- [ ] **Step 1: Write the failing tests** - `FakeDriver::capture` increments the ID and
  `perform` records primitives in order; `FakeHud::hide_for_capture` is recorded and
  `restore_after_capture` must follow it (test asserts the order).
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-types testing -j 1 --features testing`.
- [ ] **Step 3: Implement**.
- [ ] **Step 4: Verify pass** - same command.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 11: Scaffold `phoenix-desktop-control` and the owner loop

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-control/Cargo.toml`
- Create: `crates/plugins/desktop/phoenix-desktop-control/src/lib.rs`
- Create: `crates/plugins/desktop/phoenix-desktop-control/src/owner.rs`
- Modify: root `Cargo.toml`

**Interfaces:**
- Consumes: `phoenix-desktop-types` (all contracts), `phoenix-plugin-sdk`, `phoenix-core`.
- Produces:
  - `pub struct ControlHandle` (cloneable, `submit`, `status`, `stop`, `resume`)
  - `pub struct Owner { driver: Arc<dyn Driver>, hud: Arc<dyn Hud>, policy: SafetyPolicy }` with
    `Owner::new(...) -> Self` and `Owner::spawn(self) -> (ControlHandle, tokio::task::JoinHandle<()>)`
  - `ControlHandle::submit(&self, envelope: Envelope, action: Action) -> Result<(), ControlError>`

- [ ] **Step 1: Write the failing test** (in `owner.rs`): submitting an action whose
  envelope carries an older observation ID than the latest capture is refused with
  `ControlError::InvalidRequest` and performs nothing on the fake driver.
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-control owner -j 1`.
- [ ] **Step 3: Implement** the owner with a single `tokio::sync::mpsc` command queue and
  serialized execution (no concurrent driver actions). Capture before every action
  resolves the envelope against a fresh observation.
- [ ] **Step 4: Verify pass**.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 12: Local review gate

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-control/src/review.rs`
- Modify: `src/lib.rs`, `src/owner.rs`

**Interfaces:**
- Consumes: `SafetyPolicy`, `DestructiveClass`, `HudEvent`, `ReviewPrompt`.
- Produces: `Owner` moves a destructive action to `Reviewing` and performs it only on
  `HudEvent::Confirm(review_id)`; `HudEvent::Cancel(review_id)` returns the owner to
  `Active` without performing anything.

- [ ] **Step 1: Write the failing tests** - (a) a destructive click presents a review
  prompt and performs nothing; (b) a `Confirm` with the matching ID performs exactly
  one primitive; (c) a `Confirm` with a stale ID is ignored; (d) no model/MCP-style
  command can clear `Reviewing` (only a `HudEvent` does).
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-control review -j 1`.
- [ ] **Step 3: Implement** (review IDs monotonically increase; `withdraw` may cancel a proposal but never confirm it).
- [ ] **Step 4: Verify pass** - 4 tests.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 13: Repeat guard and physical takeover

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-control/src/gate.rs`
- Create: `crates/plugins/desktop/phoenix-desktop-control/src/takeover.rs`
- Modify: `src/owner.rs`

**Interfaces:**
- Produces:
  - `RepeatGuard::blocks(&mut self, update: &Update) -> bool` - identical clicks within
    `0.008` normalized tolerance or identical updates block on the 4th repetition;
    `reset()` clears it.
  - `Takeover::watch(driver: Arc<dyn Driver>, handle: ControlHandle) -> JoinHandle<()>` -
    an `InputEvent` with `injected == false` (pointer move beyond the deadband or any key) transitions `Active` → `Paused`; injected events never pause.

- [ ] **Step 1: Write the failing tests** - (a) the 4th identical click is blocked and
  the driver performs 3; (b) a non-injected key event pauses; (c) an injected event
  does not; (d) `resume()` returns to `Active`.
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-control gate takeover -j 1`.
- [ ] **Step 3: Implement**.
- [ ] **Step 4: Verify pass**.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 14: Stop releases held inputs

**Files:**
- Modify: `crates/plugins/desktop/phoenix-desktop-control/src/owner.rs`
- Modify: `crates/contracts/phoenix-desktop-types/src/testing.rs` (held-input tracking in `FakeDriver`)

**Interfaces:**
- Produces: `ControlHandle::stop()` is processed with priority even while a slow
  action is pending; the owner releases every held key/button in reverse press order
  before transitioning to `Terminated`.

- [ ] **Step 1: Write the failing tests** - (a) hold `Key` down and a mouse button, then
  `stop()`: the fake records releases in reverse order; (b) a stop submitted while an
  action is in flight is handled before the next queued action; (c) a failed release
  keeps the input tracked for a retry (fake driver fails once, then succeeds).
- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-control stop -j 1`.
- [ ] **Step 3: Implement** with a `Held` list mirroring the design
  (`Button`/`Key`), release-in-reverse, and a `biased` `tokio::select!` on the command
  queue so stop wins.
- [ ] **Step 4: Verify pass**.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 15: End-to-end control session test

**Files:**
- Create: `crates/plugins/desktop/phoenix-desktop-control/tests/control_session.rs`
- Modify: `crates/plugins/desktop/phoenix-desktop-control/Cargo.toml` (dev-dependency `phoenix-desktop-types = { workspace = true, features = ["testing"] }`)

**Interfaces:**
- Consumes: `ControlHandle`, `Owner`, `FakeDriver`, `FakeHud`, `SafetyPolicy`.

- [ ] **Step 1: Write the failing integration test**

```rust
#[tokio::test]
async fn observe_click_verify_stop_round_trip() {
    // 1. capture -> envelope v0
    // 2. benign click -> performed once
    // 3. destructive click -> Reviewing; confirm via FakeHud -> performed
    // 4. injected key does not pause; real key pauses; resume
    // 5. stop -> Terminated and held inputs released
    // Assert every step against FakeDriver's recorded primitive log.
}
```

- [ ] **Step 2: Run and verify failure** - `cargo test -p phoenix-desktop-control --test control_session -j 1`.
- [ ] **Step 3: Fix whatever the integration exposes**; no new behavior beyond the tests.
- [ ] **Step 4: Verify pass** - 1 test.
- [ ] **Step 5: Commit (only when commits are authorized)**.

---

### Task 16: Final gates for Phase 0

**Files:** none (verification only).

- [ ] **Step 1:** `cargo check -p phoenix-desktop-types -p phoenix-desktop-control --all-targets -j 1` - exit 0.
- [ ] **Step 2:** `cargo clippy -p phoenix-desktop-types -p phoenix-desktop-control --all-targets -j 1 -- -D warnings` - exit 0.
- [ ] **Step 3:** `cargo test -p phoenix-desktop-types -p phoenix-desktop-control -j 1` - count the tests; assert the count (no filter matching nothing).
- [ ] **Step 4:** `RUSTDOCFLAGS="-D warnings" cargo doc -p phoenix-desktop-types -p phoenix-desktop-control --no-deps -j 1` - exit 0.
- [ ] **Step 5:** Record the results in the handoff; full-workspace gates run in the integration phase.

---

## Self-Review

- **Spec coverage:** contracts crate, driver/HUD traits, session owner, envelopes, repeat guard, destructive classification, local confirm, takeover, stop/release - all from the design's "Contracts crate", "Safety model" and Phase 0 row. Platform drivers, HUD rendering, grounding models, voice and SurrealDB records are deliberately outside this plan (later sub-plans), per the design phases.
- **Type consistency:** `ObservationId` used by `Envelope` and `Observation`; `Update` used by the repeat guard and the owner; `HudEvent` used by the review gate and the takeover tests.
- **Review focus:** each of the five failure modes has a task and a test.

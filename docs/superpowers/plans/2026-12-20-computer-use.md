# Computer Use Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give Phoenix agents full computer use (observe and act on the desktop, plus browser control) by wrapping the `computer-use` binary/library (lindoelio, Apache-2.0 OR MIT) in a new `phoenix-computer-use` plugin, fully configured through typed settings.

**Architecture:** The plugin owns a `DesktopBackend` trait. `NativeBackend` drives the local `computer-use` process over its NDJSON protocol (or links its library), `FakeBackend` is an in-memory desktop for tests. Policy, limits and model choice are typed config; the agent loop selects the GUI model from the catalog. One tool family (`computer_observe` / `computer_act`) is the only surface the model sees.

**Tech Stack:** Rust 1.100.1, `computer-use` 0.3.x (CLI + library), `phoenix-plugin-sdk`, Axum, React 19 + TypeScript, Vitest/Playwright.

**Spec:** `docs/architecture/COMPUTER_USE_ARCHITECTURE.md`

## Design decisions

- **One dependency covers everything:** a11y trees, screenshots, OCR, input tiers, windows/apps, CDP browser, policy, audit, verification. The plugin does not reimplement any of it.
- **Process or library:** start with the CLI process (stable JSON protocol, pinned binary), and only link the library if the process boundary proves too slow. Record the choice.
- **Everything optional:** `enabled = false` by default; unset allowlist means nothing is allowed; a missing binary is `not_installed`, never a silent no-op.
- **Model is config:** `tools.computer_use.model` resolves through the model catalog (UI-TARS-1.5-7B recommended).
- **Honesty:** platform gaps (Wayland capture, Linux OCR, macOS permissions) surface as named capability states through the existing `doctor`/`get-state` reporting.

## Global Constraints

- All settings in `phoenix-config` (`tools.computer_use.*`); no hardcoded paths, binaries, limits or models.
- No embedded database; SurrealDB stays external.
- `phoenix.toml`/`.env`/`operator.toml` are operator-owned: propose patches only.
- No lint suppression, no `unwrap`/`expect`/`panic!` in production paths, no `unsafe` in Phoenix crates.
- Binaries are installed outside the repository, pinned and checksum-verified.
- Cargo gates one at a time, `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`; commits only when authorized.

## Review Focus

1. Missing `computer-use` binary → `not_installed` capability and a typed error, no fallback (Task 2).
2. Allowlisted app only: any other app is denied before an action, and password fields are refused (Task 3).
3. Hung child process → per-action deadline kills only that child, session marked closed, no orphan (Task 2).
4. Oversized screenshot/tree → bounded by config before it reaches model context (Task 2).
5. Wayland/macOS-permission gaps → named states from `doctor`, actions never reported as done when they were not (Task 2, 6).
6. Concurrent sessions with different windows → isolated child processes/state (Task 2).

---

### Task 1: Installer and typed config

**Files:** `powershell/computer/Install-ComputerUse.ps1`, `crates/kernel/phoenix-config/src/lib.rs`, `config/defaults/service.toml`, `config/catalogs/computer_use.json`, `docs/user/COMPUTER_USE.md`.

- [ ] Step 1: Failing config test `computer_use_defaults_are_off_and_parse` for `enabled`, `binary`, `allowlist`, `model`, `max_screenshot_bytes`, `max_tree_nodes`, `max_tree_depth`, `action_rate_limit`, `per_action_deadline_ms`, `session_idle_timeout_s`.
- [ ] Step 2: run → FAIL.
- [ ] Step 3: implement fields with defaults, service.toml entries, catalog entries.
- [ ] Step 4: `cargo test -p phoenix-config computer_use --locked -j 1` → 1 passed.
- [ ] Step 5: Installer downloads the pinned `computer-use-windows-x64.zip` (or current asset) from the official release, verifies SHA-256 against the published `.sha256`, installs under `%LOCALAPPDATA%\phoenix\computer-use\<version>\`, prints the binary path. Run it; then `computer-use --version`.
- [ ] Step 6: Clippy gate; checkpoint.

### Task 2: Plugin skeleton, backend trait and native process backend

**Files:** `crates/plugins/tools/phoenix-computer-use/{Cargo.toml,src/lib.rs}`, `src/backend/mod.rs`, `src/backend/native.rs`, `src/backend/fake.rs`, `src/protocol.rs`.

**Interfaces:**
```rust
pub trait DesktopBackend: Send + Sync {
    fn doctor(&self) -> Result<DoctorReport, ComputerError>;
    fn observe(&self, target: &Target) -> Result<Observation, ComputerError>;
    fn act(&self, action: &ComputerAction) -> Result<ActionResult, ComputerError>;
}
pub struct NativeBackend { /* child process per session */ }
impl NativeBackend {
    pub fn spawn(binary: &Path, policy: &ActionPolicy, limits: &Limits) -> Result<Self, ComputerError>;
}
pub struct FakeBackend { /* scripted desktop */ }
```
- [ ] Step 1: failing tests with `FakeBackend`: observe returns bounded tree+screenshot; an action over the deadline returns `Timeout`; a closed backend returns `SessionClosed`.
- [ ] Step 2: run → FAIL.
- [ ] Step 3: implement `protocol.rs` (serde NDJSON request/response with `action` tag), `NativeBackend` (spawn, bounded stdout reader, deadline + kill, close on drop), `FakeBackend`.
- [ ] Step 4: `cargo test -p phoenix-computer-use --locked -j 1` → PASS.
- [ ] Step 5: Clippy gate; checkpoint.

### Task 3: Policy and limits

**Files:** `src/policy.rs`, `src/session.rs`.

- [ ] Step 1: failing tests: a non-allowlisted app is denied; a password field action is refused; the rate limit refuses the 11th action in a second; a tree over `max_tree_nodes` is truncated with a marker.
- [ ] Step 2-4: TDD; every refusal is a typed error carrying the policy rule.
- [ ] Step 5: Clippy gate; checkpoint.

### Task 4: Tool specs and plugin routes

**Files:** `src/router.rs`, `src/plugin.rs`, `crates/plugins/tools/phoenix-tools/src/...` (tool registration), `crates/plugins/tools/phoenix-computer-use/src/tools.rs`.

- [ ] Step 1: failing test: the `computer_observe` spec has only `app`/`window`/`include_screenshot`; `computer_act` accepts only the typed action enum; an unknown verb is refused.
- [ ] Step 2-4: TDD; the router exposes `/doctor`, `/observe`, `/act`; the plugin registers them and the tools.
- [ ] Step 5: Clippy gate; checkpoint.

### Task 5: Host wiring and capability rows

**Files:** `crates/hosts/phoenix-cli/src/server/serve.rs`, `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs` (capability report) or the computer-use capability owner.

- [ ] Step 1: failing test: capabilities include `computer_use` with `available | not_installed | not_configured`, the platform notes, and the model name.
- [ ] Step 2-4: TDD; construct the plugin from `tools.computer_use` (never fail boot: a warn + not_installed state).
- [ ] Step 5: Clippy gate; checkpoint.

### Task 6: Frontend status and controls

**Files:** `frontend/src/lib/computer-use-settings.ts`, `frontend/src/components/bots/settings/ComputerUsePanel.tsx`, unit + render tests.

- [ ] Step 1: failing unit test `computerUseOptions(report)` (honest defaults) and a render test for the three states (unavailable, available, permission missing).
- [ ] Step 2-4: TDD; controls are display-only unless a real runtime override path exists (honesty rule).
- [ ] Step 5: `bun run typecheck && bun run test && bun run test:render`; checkpoint.

### Task 7: End-to-end verification, performance and docs

- [ ] Step 1: run `computer-use doctor` and record the JSON.
- [ ] Step 2: scripted local scenario: open Notepad, type, read the tree, press a UIA button, verify the state change; run one CDP browser action against a local page. Record each command and result.
- [ ] Step 3: measure per-action latency and peak memory; append to `PHOENIX_PERFORMANCE_BASELINE.md` with the revision.
- [ ] Step 4: finish `docs/user/COMPUTER_USE.md` with the proposed `phoenix.toml` patch and the platform limits table.
- [ ] Step 5: final gates: workspace check/clippy/test + `bun run verify`; every exit code recorded, unrun cases named.

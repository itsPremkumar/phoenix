# Agent Browser + Obscura Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make `phoenix-browser` able to drive Vercel `agent-browser` (Rust CLI + CDP daemon) and the `obscura` Rust engine alongside the existing CDP `Browser`, with every backend optional and selectable by the agent per call, fully configured through typed settings.

**Architecture:** The plugin gains a `backend` abstraction over its existing CDP `Browser`: `chrome_cdp` (today's path), `agent_browser` (shell-driven CLI/daemon with accessibility snapshots) and `obscura` (lightweight Rust engine exposed over CDP or its CLI). Engine choice is a config default plus an optional per-call argument validated against an allowlist. Binaries are operator-installed, located by config or PATH, and a missing backend is a typed error reported honestly in capabilities.

**Tech Stack:** Rust 1.100.1, `agent-browser` (Rust CLI, CDP), `obscura` (Rust headless engine), Axum, React 19 + TypeScript, Vitest/Playwright.

**Spec:** `docs/superpowers/specs/2026-12-20-local-speech-design.md` plus this plan's design section.

## Design

### Two layers, not competitors
- `agent-browser` is the **agent harness/driver**: CLI + daemon, accessibility snapshots with `@eN` refs, 50+ commands, sessions, MCP, security controls. It can itself use Obscura via `--engine obscura`.
- `obscura` is the **engine**: a Rust headless browser for scraping/agents (WPT Core 83.3%, ~30 MB, ~10–16× faster and ~6× lighter than headless Chrome on simple pages, slower on heavy SPAs).

The plan therefore models them as `agent_browser` (driver) and `obscura` (engine, usable standalone or as agent-browser's engine).

### Everything optional
- Default remains `chrome_cdp`: a fresh install behaves exactly as today.
- Each backend is disabled unless its binary is configured or detected; the capability report says `available | not_installed | not_configured` with the reason.
- Per-call `engine` argument is optional; when absent the config default applies; when present it must be in `engine_allowlist` or the call is refused.

### Security
- The existing host allowlist and URL checks apply to every backend; a backend never widens them.
- Page content is untrusted: boundary markers, bounded output, snapshot depth/node caps.
- No credentials in model context (agent-browser auth vault stays opt-in and its secrets never enter tool output).
- Daemon lifecycle bounded: idle timeout, hard per-command deadline, kill on session close.

### Performance limits
- Snapshot caps (`snapshot_max_depth`, `snapshot_max_nodes`) because agent-browser's snapshot scales poorly on huge accessibility trees.
- Bounded stdout (existing max output size), timeout per command.

### Non-goals
- Cloud browser providers.
- Visual/computer-use control (separate plan).
- Shipping browser binaries in the repository.

### Anti-goals
- A backend that silently falls back to another engine.
- A picker or setting that does nothing.
- Killing user processes or leaving orphan daemons.

## Global Constraints

- All settings in `phoenix-config`; binary names, timeouts and caps are never hardcoded in Rust.
- No embedded database; SurrealDB stays external.
- `phoenix.toml`/`.env`/`operator.toml` are operator-owned: propose patches in docs only.
- No lint suppression, no `unwrap`/`expect`/`panic!` in production paths, no `unsafe` in Phoenix crates.
- External binaries are optional dependencies, never vendored.
- Cargo gates one at a time, `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`; frontend gates via `bun run`.
- Commits only when authorized.

## Review Focus

1. Backend binary missing → typed `BackendUnavailable`, capability says `not_installed`, no fallback (Task 2).
2. Daemon hangs or dies mid-command → deadline enforced, process killed, session marked closed, no orphan (Task 3).
3. Huge accessibility tree → snapshot bounded by config caps, no memory blow-up (Task 3).
4. Untrusted page text containing instruction-like content → wrapped in boundary markers, never executed (Task 3).
5. Two concurrent sessions with different engines → isolated daemons/sessions, no shared mutable state (Task 3, 4).
6. Unsupported platform or arch → honest error, not a silent no-op (Task 2).

---

### Task 1: Config surface and catalog

**Files:** `crates/kernel/phoenix-config/src/lib.rs` (browser fields), `config/defaults/service.toml`, `config/catalogs/browser_models.json` (new), `crates/plugins/tools/phoenix-browser/src/lib.rs` (`BrowserConfig`), plugin unit tests.

**Interfaces:**
```rust
pub enum BrowserBackend { ChromeCdp, AgentBrowser, Obscura }
pub struct BrowserConfig {
    pub backend: BrowserBackend,          // default ChromeCdp
    pub engine_allowlist: Vec<String>,     // default ["chrome"]
    pub agent_browser_binary: Option<String>,
    pub obscura_binary: Option<String>,
    pub idle_timeout_s: u64,
    pub snapshot_max_depth: u32,
    pub snapshot_max_nodes: u32,
    // existing fields unchanged
}
```

- [ ] Step 1: failing test `browser_backend_defaults_to_chrome_and_parses_overrides`.
- [ ] Step 2: run → FAIL.
- [ ] Step 3: implement fields, Default, service.toml entries, catalog entries.
- [ ] Step 4: `cargo test -p phoenix-browser` → PASS.
- [ ] Step 5: Clippy gate; checkpoint.

### Task 2: Backend resolution and honest availability

**Files:** `crates/plugins/tools/phoenix-browser/src/engine.rs` (extend), `src/setup.rs`.

**Interfaces:**
```rust
pub enum BackendStatus { Available { path: PathBuf, version: Option<String> }, NotInstalled { binary: String }, NotConfigured { reason: String } }
pub fn resolve_backend(config: &BrowserConfig) -> Result<ResolvedBackend, BrowserError>;
```
- [ ] Step 1: failing tests: missing binary → `NotInstalled` naming it; configured path that is not a file → typed error; allowlist rejects an unknown engine.
- [ ] Step 2: run → FAIL.
- [ ] Step 3: implement using the existing `detect_binary` pattern; never guess a host/port.
- [ ] Step 4: run → PASS.
- [ ] Step 5: Clippy gate; checkpoint.

### Task 3: agent-browser adapter

**Files:** `crates/plugins/tools/phoenix-browser/src/agent_browser.rs` (new), `src/session.rs`.

**Interfaces:**
```rust
pub struct AgentBrowserSession { /* daemon + session id */ }
impl AgentBrowserSession {
    pub async fn open(&mut self, url: &str) -> Result<PageSnapshot, BrowserError>;
    pub async fn snapshot(&mut self, interactive_only: bool) -> Result<PageSnapshot, BrowserError>;
    pub async fn act(&mut self, action: BrowserAction) -> Result<ActionResult, BrowserError>;
    pub async fn close(&mut self) -> Result<(), BrowserError>;
}
pub fn command_args(action: &BrowserAction, engine: Option<&str>) -> Vec<String>; // pure, tested
```
- [ ] Step 1: failing tests for `command_args` (open/click/fill/snapshot, engine flag placement) plus snapshot text parsing into `PageSnapshot`.
- [ ] Step 2: run → FAIL.
- [ ] Step 3: implement the pure parts and the process wrapper: bounded stdout, per-command deadline, daemon close on drop, `--engine` only from the allowlist, boundary markers around page text.
- [ ] Step 4: `cargo test -p phoenix-browser` → PASS (live daemon tests gated on the binary, `UNRUN` otherwise).
- [ ] Step 5: Clippy gate; checkpoint.

### Task 4: Obscura adapter

**Files:** `crates/plugins/tools/phoenix-browser/src/obscura.rs` (new), `src/engine.rs`.

**Interfaces:**
```rust
pub enum ObscuraMode { Fetch, ServeCdp { port: u16 } }
pub struct ObscuraAdapter { /* binary + mode */ }
impl ObscuraAdapter {
    pub async fn fetch(&self, url: &str, dump: DumpMode) -> Result<String, BrowserError>;
    pub async fn serve(&mut self) -> Result<u16, BrowserError>; // returns the CDP port
}
```
- [ ] Step 1: failing tests: command building per mode; port bounds; a missing binary is `NotInstalled`.
- [ ] Step 2: run → FAIL.
- [ ] Step 3: implement; `serve` reuses the existing CDP `Browser` connection once the port is up (readiness probe with deadline), and the child is killed on drop.
- [ ] Step 4: run → PASS (live tests gated).
- [ ] Step 5: Clippy gate; checkpoint.

### Task 4.5 (in Task 3/4 scope): per-call engine selection

**Files:** `src/browser.rs` (`specs()` schema: optional `engine`), `src/router.rs`.
- [ ] Step 1: failing test: an `engine` outside the allowlist is refused with a typed message; an allowed one is passed through.
- [ ] Step 2-4: TDD as above.
- [ ] Step 5: checkpoint.

### Task 5: Capability rows and API

**Files:** `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs` (or the browser capability owner), `src/plugin.rs`.
- [ ] Step 1: failing test: capabilities list each backend with `available | not_installed | not_configured` and the configured default.
- [ ] Step 2-4: TDD.
- [ ] Step 5: Clippy gate; checkpoint.

### Task 6: Frontend status

**Files:** `frontend/src/lib/browser-settings.ts` (new), `frontend/src/components/bots/settings/` (status element), tests.
- [ ] Step 1: failing unit test for `browserOptions(report)` (honest defaults, no engine claimed unless available).
- [ ] Step 2-4: TDD; `bun run typecheck && bun run test && bun run test:render`.
- [ ] Step 5: checkpoint.

### Task 7: Installer, docs, end-to-end verification

**Files:** `powershell/browser/Install-AgentBrowser.ps1`, `powershell/browser/Install-Obscura.ps1`, `docs/user/BROWSER_ENGINES.md`, `PHOENIX_PERFORMANCE_BASELINE.md`.
- [ ] Step 1: installers download pinned releases, verify checksums, install outside the repo, print the binary path.
- [ ] Step 2: run both; record versions.
- [ ] Step 3: gated e2e with the real binaries: open a local page, snapshot, click, assert URL change; run once per engine; record latency/memory.
- [ ] Step 4: write the proposed `phoenix.toml` patch and the limits table.
- [ ] Step 5: final gates: workspace check/clippy/test + `bun run verify`; every exit code recorded; unrun cases named.

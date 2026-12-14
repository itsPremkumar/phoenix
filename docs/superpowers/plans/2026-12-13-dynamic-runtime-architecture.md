# Dynamic runtime architecture Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn Phoenix's static runtime seams into data-driven, configurable, reloadable ones without weakening its safety, permissions or plugin boundaries.

**Architecture:** Phoenix already owns a dynamic substrate (plugin SDK services/seams/effects/events, agent middleware registry, durable runtime registry, runtime-config snapshots, model-config handle, memory bandit). The work is to (1) consolidate competing substrates onto one authority, (2) adopt the ones that are unwired, and (3) replace remaining stringly-typed dispatch with metadata that tools and plugins already declare. Changes land in independently verifiable slices; no slice adds an extension point without a real consumer.

**Tech Stack:** Rust 2021 (workspace MSRV 1.87, pinned 1.99.1), Tokio, Axum 0.8, SurrealDB 4.1 via the WebSocket client, serde/serde_json, thiserror, async-trait, `phoenix-plugin-sdk` / `phoenix-plugins` for all backend capabilities.

**Spec:** The approved analysis in the session; the repository architecture set under `docs/architecture/` is the evidence base. This plan is the program; the first slice is detailed here.

## Global Constraints

- External SurrealDB only; never add an embedded storage feature.
- Plugin-first: feature behavior lives in plugin crates or the SDK contract, not host business logic.
- No `#[allow]`, no `unsafe`, no `unwrap`/`expect`/`panic!` in new production code.
- Preserve public IDs, persisted records, wire formats and command semantics.
- One Cargo command at a time, `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`.
- DB-backed tests run only through `powershell/tests/Run-IsolatedDbTests.ps1`.

## Review Focus

- `ToolSpec` consumers that treat an absent capability as "no capability" vs "unknown tool".
- Tool-name collisions where two owners register the same name with different metadata.
- Direct construction of `AgentConfig` (tests, builders) bypassing validation.
- Serialized `ToolSpec` compatibility with records written before `capabilities` existed.
- Loop limit changes that could turn a bounded run into an unbounded one.

---

## Program slices (prioritized)

### Phase 1 - Consolidate the dynamic substrate
- [ ] **Slice 1 (this plan): agent runtime policy is typed and metadata-driven.** Bounded loop limits in `AgentConfig`; tool capabilities declared on `ToolSpec` and consumed instead of tool-name lists.
- [ ] One runtime-config authority: API consumes the live `ConfigCoordinator`; delete the boot-only coordinator; install the admin reload hook.
- [ ] One agent extension mechanism: adopt `phoenix-pipeline` hooks or merge them into the middleware registry; do not keep both.

### Phase 2 - Dynamic lifecycle
- [ ] Versioned plugin registries; wire `PluginReloader` for declarative packages with rollback and dependency re-planning.
- [ ] Per-plugin unmount/disable/enable.
- [ ] Background-service contribution contract; migrate supervised loops out of `serve.rs`.

### Phase 3 - Unified orchestration
- [ ] One managed `AgentLoop` construction path with named profiles resolved from config.
- [ ] One durable child-run contract; wire real `DelegationHandles`.
- [ ] Workflow: immutable plan versions, approval separate from result, fenced claims, typed node executor registry when a plugin contributes a node type.
- [ ] Decide `phoenix-workflow`: extract its gates/fleet reasoning/model policy or archive it.

### Phase 4 - Adaptive intelligence
- [ ] One proactive trigger/source abstraction; persist the inbox; wire watch rules.
- [ ] One model catalog authority; de-globalize provider registries.
- [ ] One retrieval policy object; unify memory strategies behind a runtime registry.

---

## Slice 1 - Agent runtime policy

**Files:**
- Modify: `crates/kernel/phoenix-config/src/lib.rs` (AgentConfig fields, defaults, validation, tests)
- Modify: `config/defaults/agent.toml`
- Modify: `phoenix.toml.example`
- Create: `crates/plugins/agents/phoenix-agent/src/loop_policy.rs`
- Modify: `crates/plugins/agents/phoenix-agent/src/lib.rs`
- Modify: `crates/kernel/phoenix-core/src/tool.rs`
- Modify: `crates/plugins/tools/phoenix-tools/src/lib.rs`
- Modify: `crates/plugins/tools/phoenix-tools/src/process.rs`
- Modify: `crates/plugins/tools/phoenix-tools/src/tool_search.rs`
- Modify: `crates/hosts/phoenix-web/src/web.rs`
- Modify: `crates/plugins/tools/phoenix-browser/src/browser.rs`
- Modify: `crates/plugins/learning/phoenix-research/src/deep_research.rs`

**Interfaces:**
- Produces: `phoenix_core::ToolCapability` (newtype with `new`, `as_str`, and well-known constructors `web_search`, `web_read`, `process_execution`, `tool_search`); `ToolSpec::capabilities: Vec<ToolCapability>`, `ToolSpec::with_capabilities`, `ToolSpec::has_capability`.
- Produces: `phoenix_config::AgentConfig::{goal_loop_max_turns, self_heal_max_retries, history_message_limit}`.
- Produces: `phoenix_agent::loop_policy::AgentLoopPolicy::from_config(&AgentConfig) -> AgentLoopPolicy`.

### Task 1: Config fields

- [ ] **Step 1: Write the failing test** - `agent_loop_policy_is_configurable_and_defaults_to_todays_limits` and `agent_loop_policy_is_bounded` in `phoenix-config`.
- [ ] **Step 2: Run test to verify it fails** - `cargo test -p phoenix-config agent_loop_policy -j 1`; expected: compile error, fields missing.
- [ ] **Step 3: Implement** - three `usize` fields with `crate::defaults::configured` defaults (32, 3, 500), `Default` entries, validation (`1..=128`, `0..=10`, `1..=5000`), TOML defaults and example documentation.
- [ ] **Step 4: Run test to verify it passes** - same command; expected: 2 passed.
- [ ] **Step 5: Commit** - `feat(config): make agent loop policy typed and bounded`.

### Task 2: Loop policy consumer

- [ ] **Step 1: Write the failing test** - `crates/plugins/agents/phoenix-agent/src/loop_policy.rs` tests: defaults 32/3/500, configured values pass through, direct construction clamps to at least 1.
- [ ] **Step 2: Run test to verify it fails** - `cargo test -p phoenix-agent --lib loop_policy -j 1`; expected: `AgentLoopPolicy` not found.
- [ ] **Step 3: Implement** - `AgentLoopPolicy` with `MAX_STEPS_CEILING = 200`; replace the four `500` history reads, `MAX_GOAL_LOOP_TURNS`, `MAX_SELFHEAL_RETRIES` and the inline step clamp.
- [ ] **Step 4: Run test to verify it passes** - same command; expected: 3 passed.
- [ ] **Step 5: Commit** - `feat(agent): read loop limits from typed policy`.

### Task 3: Tool capability metadata

- [ ] **Step 1: Write the failing test** - `phoenix-core`: a new spec has no capabilities; declared capabilities round-trip through serde; a spec JSON without the field still deserializes.
- [ ] **Step 2: Run test to verify it fails** - `cargo test -p phoenix-core tool_capability -j 1`; expected: `ToolCapability` not found.
- [ ] **Step 3: Implement** - `ToolCapability` newtype, `#[serde(default, skip_serializing_if = "Vec::is_empty")] capabilities` on `ToolSpec`, builder and membership helper.
- [ ] **Step 4: Run test to verify it passes** - same command.
- [ ] **Step 5: Commit** - `feat(core): declare tool capabilities on ToolSpec`.

### Task 4: Declare capabilities at the tools

- [ ] **Step 1: Write the failing test** - `phoenix-agent`: a spec named `web_search` *without* the capability is not counted, and a spec with the capability under any name is.
- [ ] **Step 2: Run test to verify it fails** - `cargo test -p phoenix-agent --lib tool_capabilities -j 1`.
- [ ] **Step 3: Implement** - declare `web_search` (phoenix-web search, deep research), `web_read` (phoenix-web extract/browse, browser navigate), `process_execution` (shell_exec/exec_command), `tool_search` (tool_search); rewrite `runtime_tool_capabilities` and `runtime_tool_guidance` to read capabilities.
- [ ] **Step 4: Run test to verify it passes** - same command.
- [ ] **Step 5: Commit** - `refactor(agent): derive tool guidance from declared capabilities`.

## Verification gates

- `cargo fmt --all -- --check`
- `cargo check -p phoenix-core -p phoenix-config -p phoenix-agent -p phoenix-tools -p phoenix-web -p phoenix-browser -p phoenix-research -j 1`
- `cargo clippy -p phoenix-core -p phoenix-config -p phoenix-agent -p phoenix-tools -p phoenix-web -p phoenix-browser -p phoenix-research --all-targets -j 1 -- -D warnings`
- `cargo test -p phoenix-config -j 1`
- `cargo test -p phoenix-core -j 1`
- `cargo test -p phoenix-agent --lib loop_policy -j 1` and `... tool_capabilities -j 1`
- DB-backed agent tests: `powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-agent -j 1"` when the isolated store is available.

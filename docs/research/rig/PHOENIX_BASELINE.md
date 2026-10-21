# Phoenix Baseline

Date: 2026-10-20
Repository: `C:\Users\PREM KUMAR\Videos\phoenix`
Branch: `main`
Commit: `a7df9f1` (`fix(storage): the migration list, and a migration identified by its name`)
Host: Windows, Rust 1.99.1, Cargo 1.99.1

This document records the state of Phoenix **before** the Rig-inspired work described in the
other documents. It is the comparison point for the integration report and the test report.

Note: `HEAD` moved to `74af406` ("Merge the OpenClaw parity branch, and renumber the RSI
migration") while the implementation was in progress. The merge was applied on top of this
work's uncommitted changes, so the baseline below still describes the tree the work started
from, and the final numbers in `PHOENIX_TEST_REPORT.md` describe the post-merge tree.

## 1. Workspace layout

Phoenix is a Rust workspace (edition 2021, declared MSRV 1.82) with 31 crates. The crates
relevant to this work are:

| Crate | Responsibility |
| --- | --- |
| `phoenix-core` | Shared ids, messages, tools, errors, failure classification, budgets, model descriptors |
| `phoenix-config` | TOML configuration, defaults, validation, provider/model definitions |
| `phoenix-models` | Provider adapters, model registry, router, circuit breaker, streaming, capture |
| `phoenix-agent` | Agent turn loop, tool dispatch, approvals, delegation, streams, observability events |
| `phoenix-orchestrator` | Task scheduling, multi-agent execution, budget hierarchy |
| `phoenix-tools` | Built-in and plugin tools, policy, hooks, MCP bridge |
| `phoenix-memory` | Memory extraction and retrieval |
| `phoenix-storage` | SQLite persistence for threads, runs, messages, events, tasks, bots |
| `phoenix-observability` | Metrics names and tracing helpers |
| `phoenix-api` | HTTP API used by the desktop/web clients |
| `phoenix-cli` | CLI, doctor, onboarding, execution entry points |
| `phoenix-hooks` | External command hooks (`pre_tool_use`, `post_tool_use`, `post_turn`) |

The existing architecture already owned the concepts typically associated with an AI runtime:
models, agents, orchestration, tools, memory, storage and observability. The work therefore
extended those crates instead of introducing duplicate `phoenix-llm` or `phoenix-retrieval`
crates.

## 2. Baseline working tree

The repository was not clean at the start. These changes belonged to the user and were not
modified, reverted or reformatted:

- `M crates/phoenix-storage/src/store.rs`
- `?? docs/IRONCLAW_FEATURE_PLAN.md`

Additional user-owned edits appeared in `phoenix-security/src/path.rs`,
`phoenix-tools/src/lib.rs` and `phoenix-unified-exec/*` while this work was in progress. Those
files were left untouched. In particular, a transient compile error in
`phoenix-unified-exec` (`ProcessHandle::Pipes { child }` after a `tree` field was added) was
resolved by the user's own concurrent edit, not by this work.

## 3. Baseline verification

### 3.1 Workspace check

```text
cargo check --workspace --all-targets
```

Result: **passed** with warnings. The warnings were pre-existing and unrelated:

- unreachable pattern in `phoenix-core/src/failure.rs`;
- unused imports/variables in `phoenix-mcp`;
- unused `image_model` field in `phoenix-tools`.

Log: `C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\phoenix-baseline-check.log`.

### 3.2 Targeted unit tests

| Crate | Command | Result |
| --- | --- | --- |
| `phoenix-agent` | `cargo test -p phoenix-agent --lib` | 50 passed, 0 failed |
| `phoenix-config` | `cargo test -p phoenix-config --lib` | 21 passed, 0 failed |
| `phoenix-models` | `cargo test -p phoenix-models --lib` | 15 passed, 0 failed |
| `phoenix-orchestrator` | `cargo test -p phoenix-orchestrator --lib` | 33 passed, 0 failed |
| `phoenix-tools` | `cargo test -p phoenix-tools --lib` | 75 passed, 0 failed |

Log: `C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\phoenix-baseline-tests.log`.

### 3.3 Doctests

Doctests failed before any change with:

```text
extern location for phoenix_core does not exist
```

This is a rustdoc/toolchain environment failure (rustdoc cannot locate the built
`libphoenix_core-*.rlib` on this Windows host), not a source failure. It was not reported as a
passing test and was not masked by the implementation work.

### 3.4 Formatting

`cargo fmt --check` fails across many unrelated files in the initial tree. Running
`cargo fmt --all` would rewrite user-owned and unrelated code, so it was deliberately not run.
New and edited code was kept rustfmt-shaped by hand and compiled with the workspace settings.

## 4. Baseline capabilities and gaps

### 4.1 What already worked

- Multi-provider adapter layer (OpenAI-compatible, Anthropic, Gemini, Ollama, and others) with
  streaming, tool calls, embeddings and image generation.
- A model registry with descriptor metadata: context window, output limit, pricing, tags,
  capability states and fallbacks.
- A router with circuit breakers, provider metrics and usage accounting.
- A complete agent loop with tool dispatch, approval parking/resume, cancellation, delegation,
  budgeting, compaction and SSE events.
- Orchestration with bounded delegation depth and shared budget observers.
- External command hooks around tool use and turns.
- Durable SQLite persistence for every run, message and event.

### 4.2 Gaps that motivated this work

1. **Capability metadata was not enforced.** `CapabilityState` existed, but a request could ask
   for tools, streaming, structured output or images that the descriptor marked unsupported.
2. **No configurable retry policy.** `max_retries` existed at the provider level, but the
   router's retry behaviour was not configurable for base delay, maximum delay or jitter, and
   provider `retry-after` hints were not applied uniformly.
3. **Fallback was implicit.** A non-empty `fallbacks` list silently enabled fallback with no
   explicit mode, no structured trace and no event visible to API/UI consumers.
4. **The agent ignored most of `agent.max_steps`.** The loop used
   `self.config.agent.max_steps.clamp(1, 8)`, while the default configuration value was 60.
   Increasing the configured value therefore had no effect above 8.
5. **No per-request timeout.** A stalled provider call or stream could hold a run
   indefinitely; only cancellation and overall budgets applied.
6. **Tool errors were unbounded.** A model could loop on failing tools until the step limit.
7. **No in-process middleware.** External hooks existed, but trusted Rust code had no way to
   observe model requests/responses or veto a tool call in the same process.
8. **No structured-output parsing helper.** `ResponseFormat::JsonSchema` existed, but callers
   had to strip Markdown fences and map JSON errors themselves.

## 5. Constraints accepted for the work

- Do not add Rig as a dependency; do not copy Rig source; keep the upstream clone outside the
  Phoenix tree.
- Preserve Phoenix's existing public behaviour unless a change is explicitly documented.
- Preserve all pre-existing user changes.
- Do not silently fall back to another provider or model.
- Do not report unexecuted tests as passed.
- Do not run workspace-wide formatting.
- Live provider credentials and hardware-specific sandboxes are not available on this host;
  those tests are reported as not executed.

These constraints drive the design in `PHOENIX_NATIVE_DESIGN.md` and the plan in
`PHOENIX_IMPLEMENTATION_PLAN.md`.

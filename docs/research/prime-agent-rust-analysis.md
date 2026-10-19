# Prime Agent Rust implementation analysis

**Reviewed:** `PrimeIntellect-ai/prime-agent` `main`, commit `7cbffa77b38facd7c87277fa3c82bcadbe816880` (checkout fetched 2026-10-19). The commit is the current `main` snapshot inspected for this integration; it is not a release tag.

**Upstream license:** MIT, copyright Prime Intellect Ltd. 2025–2026. The repository root `LICENSE` and workspace package metadata agree. No upstream implementation file is copied verbatim into Phoenix in this change; a license copy and provenance notice are retained because the integration was source-guided and future ports must preserve attribution.

**Repository scope:** Prime Agent is a coding/research application, not a standalone orchestration library. The Rust workspace has ten crates, a large Python runtime used for the RLM kernel, bundled prompt/skill assets, CLI/TUI, a daemon protocol, platform-specific process management, extensive tests, and performance tooling. The root `AGENTS.md` documents upstream crate ownership, parity gates, no-warning lint expectations, and process-supervision design. Those rules describe Prime Agent; Phoenix follows its own workspace and compatibility policy.

## Architecture and workspace

The workspace uses Rust 2021, resolver 2, and shared dependencies. `pa-types` is the only shared vocabulary crate. `pa-agent` is provider-independent, `pa-ai` and `pa-models` own provider APIs/catalogs, `pa-core` composes the session engine and user-facing capabilities, `pa-daemon` supervises session worker processes, and `pa-cli` is the composition root. `pa-tui`, `pa-telemetry`, and `pa-perf` are presentation, telemetry, and non-shipping verification crates. This design is deliberately layered and has no Phoenix-compatible general swarm crate.

| Crate | Responsibility observed in source | Selected source entry points |
|---|---|---|
| `crates/pa-types` | Shared wire/domain types, session entries, model/tool protocol shapes, settings, usage, compaction, and platform contracts. | `src/lib.rs`, `src/session.rs`, `src/ai/`, `src/daemon/` |
| `crates/pa-agent` | Provider-independent agent loop, streamed events, tool request/result validation, abort state. | `src/agent_loop/{entry,run,response,tool_call,tools}.rs`, `src/stream.rs`, `src/validation.rs` |
| `crates/pa-ai` | Provider traits, streaming events, provider adapters, model registry, API key lookup, OAuth and provider transport. | `src/providers/`, `src/oauth/`, `src/stream.rs`, `src/registry.rs` |
| `crates/pa-models` | Live/fallback model catalog, compatibility schemas, refresh and transport selection. | `src/{fetch,cache,chain,compat,offline,pinning,transports}.rs` |
| `crates/pa-core` | Session engine, tool catalog, settings, memory, prompts, skills, RLM kernel manager, MCP, goals, autonomy, refinement, and workspace snapshot. | `src/session_engine/`, `src/kernel/`, `src/tools/`, `src/skills/`, `src/goals.rs`, `src/autonomous/`, `src/refinement/` |
| `crates/pa-daemon` | RPC server/client, session worker lifecycle, supervisor/roster, durable JSONL session store, child-agent registry, inter-agent messaging, schedules, recovery. | `src/supervisor/`, `src/worker/`, `src/session_store.rs`, `src/rlm_children.rs`, `src/agent_messaging.rs`, `src/scheduled_jobs.rs` |
| `crates/pa-cli` | CLI composition, interactive/headless session launch, commands, daemon control. | `src/main.rs`, `src/commands/`, `src/interactive_mode/` |
| `crates/pa-tui` | Terminal rendering and daemon-wire client; does not link the session engine. | `src/` |
| `crates/pa-telemetry` | Event schema and background delivery. | `src/` |
| `crates/pa-perf` | PTY/performance corpora and harness, not shipped. | `src/`, `benches/` |

`prime-agent-runtime/` supplies the Python package `rlm`, especially `src/rlm/repl.py`, `harness.py`, `factory.py`, `bash.py`, `mcp.py`, `skill.py`, and `repl.md`. The persistent REPL is a major part of product behavior even though the main application/workspace is Rust. It is not accurate to describe Prime Agent as an all-Rust RLM implementation.

## Core execution and lifecycle

1. `pa-cli` resolves settings/providers and composes the `pa-core` session engine.
2. `pa-core/src/session_engine/engine.rs` wires a session: model client, session transcript, tools, prompt layers, MCP, goal handlers, compaction/refinement, optional kernel, and child host.
3. `pa-agent/src/agent_loop/` drives provider streaming and tool rounds through typed events and results.
4. `pa-core/src/session_engine/` persists user/assistant/tool entries and coordinates context windows, compaction, goals, and the persistent Python kernel.
5. `pa-daemon` owns long-lived execution. A supervisor maintains a roster and launches a worker process per active session; workers communicate over a versioned local protocol. Session files are append-only JSONL and can be reopened by the session engine.
6. Worker/supervisor recovery uses leases, stale-process cleanup, child roster repair, and bounded restart pacing. Process separation contains crashes and lifecycle state; upstream explicitly warns that it is not a security sandbox.

The agent loop is a general conversational tool loop, while long-running goal continuation, heartbeat/scheduling, context compaction, and child collection are owned above it by `pa-core` and `pa-daemon`.

## Subagents, swarms, and messaging

Prime's recursive child abstraction is RLM-centric. Python `rlm.spawn(...)` calls a typed host bridge; `pa-core/session_engine/rlm_host.rs` validates the request and routes to a child host; daemon `rlm_children.rs` admits, tracks, watches, cancels, and collects children. Additional daemon modules include `rlm_ledger.rs`, `rlm_roster.rs`/`rlm_roster` and child usage accounting. Child records include identity/session/model/status and activity/result previews. `rlm.collect` supports waiting for completion and result collection. Parent-child depth, count, active-child and name rules are checked at admission.

This is a tree of durable sessions, not the same abstraction as a dependency-aware swarm DAG. Prime's inter-agent messaging lives in `pa-daemon/src/agent_messaging.rs` plus message ingest/broadcast modules; it supports a roster, direct messages, observing activity, and steering active children. Phoenix already has a SQLite-backed swarm/task DAG, role matching, bounded worker leases, bot lifecycle, inbox/DM/topic messaging, parent-linked runs, cancellation, and settlement reports. It configures nested delegation depth (`orchestrator.max_delegation_depth`, default 2, range 0–4) and now exposes direct-child async spawn/list/collect handles with persisted progress and final results. A push activity stream, child steering, and the persistent RLM kernel remain absent.

## Persistent REPL and RLM

`prime-agent-runtime/src/rlm/repl.py` implements a single-process persistent Python namespace with top-level `await`, a versioned newline-delimited JSON protocol, correlated requests/replies, stream/display events, interrupt handling, and host requests. It contains extensive protocol framing, bounded payload/output handling, kernel teardown, cell cancellation, and optional snapshot/restore logic. `repl.md` describes the protocol. The Python shim exposes `rlm.spawn`, `find_models`, `collect`, child lifecycle functions, session creation/progress, and harness methods. The kernel manager code under `pa-core/src/kernel/manager/` owns process startup, request routing, interruption, and teardown; it is not equivalent to embedding Python inside the Rust process.

The RLM uses prompt-as-data and Python as a persistent control environment. Code is model-generated and runs with the user's permissions unless the whole product is placed in a separate external sandbox. Prime's worker/kernel process boundary is explicitly not a sandbox. Persistent namespace snapshots are complex and versioned; they must not be replaced by generic Rust serialization or arbitrary Python `pickle` restoration without matching integrity and compatibility checks.

Phoenix has a `phoenix-python` crate/config section reserved for a sidecar, but its current `src/lib.rs` is only a placeholder. Phoenix does not yet provide a persistent Python REPL tool, kernel protocol, session namespace persistence, or kernel lifecycle. Porting RLM safely is a separate design phase: protocol framing must use a channel the executed code cannot corrupt, per-session process ownership needs supervision, timeouts/cancellation must terminate wedged children, resource/permission policy must be explicit, and process separation must not be represented as sandboxing. The current change deliberately does not expose arbitrary code execution.

## Sessions, recovery, compaction, and context

Prime `pa-daemon/src/session_store.rs` models session headers and JSONL entries, with streaming/window readers, append/repair and archive/scan support. A supervisor roster and session leases prevent simultaneous owners. Worker restart resumes a named session from durable entries. Recovery includes orphan-process reaping, protocol/socket repair, pacing/backoff, and updates that stop/restore worker rosters.

Prime's context logic is distributed across `pa-core/src/session_engine/compaction*.rs`, `context_tree*`, `harness_digest/`, and daemon `auto_compaction`/`overflow_compaction`. It selects a prefix/window, requests model summaries, stores compaction boundaries and usage, and rehydrates compacted history. Usage accounting is also durable in transcripts/session statistics and child-ledger modules.

Phoenix already persists threads/messages/runs/tasks/events in SQLite; goal tasks survive a service restart and expired leases are recovered under worker fencing/retry limits. On startup, in-flight conversational runs are finalized as failed/cancelled rather than resumed mid-model/tool call. Approval checkpoints only resume an exact pending call. Phoenix has no general turn checkpoint/resume or transcript compaction yet. SQLite remains the one source of truth; Prime's JSONL format and lease machinery are design references, not additional Phoenix stores.

## Tools, providers, streaming, and MCP

Prime's `pa-ai` defines the provider-independent request/stream shape and provider protocols. The `pa-agent` loop consumes streamed text/tool-call events, validates calls/results, and emits lifecycle events. Provider-specific transport, retry/auth, OAuth and catalogs live in `pa-ai`/`pa-models`; HTTP uses `reqwest` with pinned Rustls roots and specialized WebSocket/Bedrock transport paths.

`pa-core/src/tools/` owns tool construction and dispatch, while `kernel` exposes the RLM Python REPL as the primary model tool. `pa-core/src/mcp/` and Python `rlm/mcp.py` integrate MCP. Phoenix already owns provider routing/streaming/usage, typed tools, policy, approvals, sandbox, and MCP crates. Those should remain authoritative; no Prime provider or MCP client was imported.

## Continual Harness: prompts, skills, memory, specifications

Prime assembles system prompts in layers (`pa-core/src/prompts/`, `session_engine/harness_digest/`, model-specific rules and dynamic session context). `pa-core/src/refinement/` plus `session_engine/refine.rs` handles evidence-backed updates and rollback snapshots. Harness entries are scoped/versioned; memory release and skill blocks are separate mechanisms. Reusable subagent specifications and prompt/memory/skill additions are incorporated without rewriting the immutable core prompt. Skills exist as Markdown and executable Python packages under the project/personal skill directories, with validation/creation tooling.

Phoenix has system-prompt configuration, local SQLite memory, Markdown skill foundations, specialist bot profiles, and plugins. It has no unified versioned harness CRUD with provenance, proposals, review/approval, snapshots, and rollback. A future implementation should store proposal/version/review records in Phoenix SQLite and re-use current memory/skill/bot stores; never let a model edit policy or permissions.

## Dependencies and engineering techniques

Root workspace dependencies include `serde`, `serde_json` (`preserve_order` for byte-compatible protocol surfaces), Tokio, `tokio-util`, `tracing`, `anyhow`, `thiserror`, `futures`, and TOML. `pa-ai` adds `reqwest`, `tokio-tungstenite`, Rustls, cryptographic providers and schema/model utilities. `pa-core` adds platform process APIs, serialization/archival and parsing dependencies. `pa-daemon` uses async process/signal/socket support and typed protocol framing. The Python runtime has separate Python dependencies and is packaged alongside the Rust binary. Workspace lockfile and `deny.toml` are part of dependency/license management.

Reusable engineering choices include one-owner-per-crate layering, private modules with minimal public APIs, typed event/result streams, append-only transcripts, leases and process supervision, explicit child rosters, cancellation propagation, recovery pacing, bounded protocol frames, task-level tests, parity fixtures, and PTY/performance gates. Limitations include a large product-specific codebase, JSONL-to-SQLite migration cost, Python code execution under user privileges, complex cross-platform process lifecycle, and extensive TypeScript parity constraints that do not map to Phoenix's contracts.

## Integration decisions and verification state

- **Adapted now:** Phoenix's existing agent/run, task DAG, swarm, messaging and child-run code remains the implementation. Recursive delegation depth is configurable and bounded to four edges; default remains two. A real scripted parent → child → grandchild run verifies persisted lineage and that the child stops advertising delegation tools at the configured depth. This uses Phoenix APIs and adds no dependency.
- **Reused conceptually:** cancellation propagation, typed parent-child lineage, bounded admission, result collection, append-only audit history, worker lease/recovery, and reviewable harness changes.
- **Not copied:** Prime's full crates, worker protocol, daemon, JSONL session storage, provider clients, Python RLM runtime, or prompt/skill tree. These are tightly coupled to Prime's CLI/TUI and TypeScript wire-parity contract.
- **Deferred:** supervised persistent RLM kernel, resumable conversational turns/compaction, direct live-child roster/progress API, versioned continual-harness proposal/approval/rollback, heartbeat/schedules, and parent+child budget aggregation. Each needs a dedicated schema/runtime design and failure/security tests.

Verification: `cargo test -p phoenix-agent -p phoenix-config -j 1` passed (agent 35/35, config 14/14); `cargo test --workspace -j 1 --quiet` exited 0; `cargo check --workspace -j 1`, `cargo fmt --all -- --check`, and `git diff --check` passed. `cargo clippy --workspace --all-targets -- -D warnings` did not pass: it stops on existing warnings in unrelated Phoenix crates (large error variants in `phoenix-apply-patch`, boolean comparisons in `phoenix-core`, and additional lint findings in `phoenix-execpolicy`, `phoenix-plugins`, `phoenix-security`, `phoenix-sandbox`, and `phoenix-storage`). The affected library targets (`phoenix-agent`, `phoenix-config`) passed Clippy with `--no-deps` while allowing two pre-existing agent lints (argument count and needless borrow). No Prime Agent test or benchmark suite was run; this audit inspected its source, manifests, docs, and test layout only.

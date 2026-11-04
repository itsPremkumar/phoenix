# Phoenix Durable — Porting Pi Durable into Phoenix (Rust)

**Status:** Plan / proposal — **storage decision: SurrealDB-only** (§9.2); SQLite/JSONL backends deliberately dropped
**Date:** 2026-10-25
**Scope:** A complete, reusable, plugin-formatted durable agent harness for Phoenix — every major feature of `@earendil-works/pi-durable` re-designed for Rust and integrated with the existing Phoenix workspace.
**Related docs:** `PHOENIX_ARCHITECTURE.md`, `PLUGIN_REGISTRY.md`, `STORAGE_ARCHITECTURE_PLAN.md`, `adr/ADR-012` (SurrealDB primary), `IMPLEMENTATION_ROADMAP.md`

---

## Table of contents

1. [What Pi Durable is](#1-what-pi-durable-is)
2. [Why port it into Phoenix](#2-why-port-it-into-phoenix)
3. [Design goals and non-goals](#3-design-goals-and-non-goals)
4. [Concept mapping: Pi Durable → Phoenix](#4-concept-mapping-pi-durable--phoenix)
5. [Architecture overview](#5-architecture-overview)
6. [Crate layout](#6-crate-layout)
7. [Core domain model](#7-core-domain-model)
8. [The Commit: one atomic unit of work](#8-the-commit-one-atomic-unit-of-work)
9. [Storage abstraction and backends](#9-storage-abstraction-and-backends)
10. [Clock, wake, and time abstraction](#10-clock-wake-and-time-abstraction)
11. [Tasks: durable state machines](#11-tasks-durable-state-machines)
12. [Recovery is a policy, not blind replay](#12-recovery-is-a-policy-not-blind-replay)
13. [Submissions, idempotency, queuing, steering](#13-submissions-idempotency-queuing-steering)
14. [The durable agent loop (generation, tools, runs)](#14-the-durable-agent-loop-generation-tools-runs)
15. [Extensions, registry, and hot reload](#15-extensions-registry-and-hot-reload)
16. [Tools: replay policy, callers, nested calls, deferred tools](#16-tools-replay-policy-callers-nested-calls-deferred-tools)
17. [Prompt sections and per-conversation agent config](#17-prompt-sections-and-per-conversation-agent-config)
18. [Compaction, reset, fork, handoff](#18-compaction-reset-fork-handoff)
19. [Streaming, progress commits, and watchers](#19-streaming-progress-commits-and-watchers)
20. [Execution environments](#20-execution-environments)
21. [Code mode (sandboxed scripted tool use)](#21-code-mode-sandboxed-scripted-tool-use)
22. [Telemetry and trace propagation](#22-telemetry-and-trace-propagation)
23. [Reusable-library discipline](#23-reusable-library-discipline)
24. [Plugin format and Phoenix plugin bridge](#24-plugin-format-and-phoenix-plugin-bridge)
25. [HTTP / SSE API surface](#25-http--sse-api-surface)
26. [Host integration: `phoenix serve`](#26-host-integration-phoenix-serve)
27. [Storage schemas](#27-storage-schemas)
28. [Testing strategy](#28-testing-strategy)
29. [Relationship to existing Phoenix crates](#29-relationship-to-existing-phoenix-crates)
30. [Milestones](#30-milestones)
31. [Risks, limitations, and open questions](#31-risks-limitations-and-open-questions)
32. [Sources](#32-sources)

---

## 1. What Pi Durable is

**Pi Durable** (`@earendil-works/pi-durable`, released October 2026 alongside Pi 1.0 by Earendil) is a **durable agent harness**: a library that runs the model/tool loop while persisting conversations, application state, and unfinished work so that a *new process* can continue the work after a crash or restart — "without treating the conversation as its only clue."

The programming model, in one paragraph:

- A **Harness** opens one storage backend and runs conversation/task machinery on top of it. Nothing is displayed to the model or to clients before it is durably **committed**.
- A **Conversation** is a transcript of immutable **Entries** (user, assistant, tool-result, system, reset, compaction, custom kinds) plus typed JSON **Documents** stored beside the transcript (agent config, live state, queued inputs, usage).
- **Submissions** are admitted inputs that can be waited on; they are idempotent via a caller-chosen `requestId`.
- **Tasks** are durable state machines with a checkpoint at every step (generation, each tool call, compaction). A checkpoint is *saved data*, not a suspended stack. Tasks have **owners** (a conversation, another task, or nobody), enabling structured cancellation (abort runs bottom-up) and native **subagents**.
- **Extensions** bundle tools, prompt sections, hooks, wrappers, and tasks; they are installed into a process-local **Registry**. Conversations store only extension *names*; the host reinstalls definitions at startup.
- **Recovery** is a policy: on reopen, running tasks resume from checkpoints; tools declare `replay: "safe"` or get an `interrupted` result; the pattern for external effects is *commit intent → perform effect → commit outcome*.

Key guarantees and non-guarantees (important to preserve honestly in the port):

- Visible state == committed state. Streaming progress is committed on an interval (default ~100 ms), so a crash loses at most a small, bounded window.
- **Not** exactly-once external effects. Idempotency must come from request IDs, stored operation handles, or human reconciliation.
- **One process owns a storage** at a time; there is no cross-process locking protocol. Other clients connect *through* the owning process.
- Storage backends are pluggable by trait, but **Phoenix standardizes on SurrealDB as the only persistent backend** — embedded `kv-surrealkv` for local files, `kv-mem` for tests, `protocol-ws` for a remote server, mirroring `phoenix-storage-surrealdb`/ADR-012. Pi ships SQLite/JSONL/IndexedDB adapters; the Phoenix port deliberately keeps **one** production engine plus an in-memory backend for tests/conformance. Clocks are pluggable (`now` + `sleep_until`), and hosts can opt into **host-driven wake** (`onWake`) instead of armed timers.
- Crash-looping tasks are **parked** after `restartLimit` (default 5) restarts and reported (`task_parked`); hosts retry or abort them explicitly.
- The API is experimental in Pi; the Phoenix port is an opportunity to make it *stable and typed*.

## 2. Why port it into Phoenix

Phoenix today has every *ingredient* but not the *substrate*:

| Ingredient | Phoenix today | Gap that "Phoenix Durable" closes |
|---|---|---|
| Model access | `phoenix-models` router | A **durable** generation task with checkpoints, retries, session identity, compaction-then-retry |
| Tool registry | `phoenix-tools` + `phoenix-plugins` (`PhoenixTool`) | Tool calls as **durable tasks** with intent/outcome records, replay policy, nested calls, deferred tools |
| Execution loop | `phoenix-agent::execute_turn*` (in-memory per request) | A run that **survives `kill -9`** and resumes from storage |
| Persistence | `phoenix-storage` (SQLite), `phoenix-storage-surrealdb` (primary), ~30 repository seams | One **transactional storage abstraction** purpose-built for transcript+tasks+documents (not row-per-entity repositories) |
| Events | `phoenix-events` durable log + SSE with `Last-Event-ID` | A committed **conversation view** for late-joining clients (`watch`, `watchEvents`) |
| Plugins | `phoenix-plugins` linked plugins, declarative packages, grants | The durable harness itself shipped **as a Phoenix plugin** with a declarative manifest and TOML activation |
| Supervision | `phoenix-runtime::supervise`, `CancellationToken` | Harness host loop: reopen storage, resume scheduling, park crash-loops, settle on close |

The result is a capability Phoenix currently lacks: **long-running, crash-safe agent work** (background research, webhook-triggered investigations, scheduled automations, swarm children) that survives `phoenix serve` restarts — exposed as reusable crates any Rust host can adopt, and wired into Phoenix via the standard plugin system.

## 3. Design goals and non-goals

### Goals

1. **G1 — Full feature parity** with Pi Durable's major features (see the mapping in §4). Every feature gets a Rust design in this document.
2. **G2 — Reusable first.** The harness is a library stack (`phoenix-durable-*`) with *zero* dependency on `phoenix-cli`/`phoenix-api`. Any Rust host (Phoenix, a test binary, an embedded CLI) can `Harness::open(storage, options)` and run.
3. **G3 — Plugin format.** In Phoenix it activates like any other linked plugin (`[plugins."phoenix.durable"]` in TOML), ships a declarative manifest (`phoenix-durable-plugin.json`), respects permission grants, and registers its tools/extensions through `PluginContext`.
4. **G4 — SurrealDB-only persistence.** One `StorageBackend` trait keeps the core storage-agnostic, but exactly **two** implementations ship: **SurrealDB** (the only persistent backend — embedded `surrealkv` file store or a remote `ws://` server) and **Memory** (tests and conformance only, never persisted). A **storage conformance suite** gates both (Pi's `registerStorageConformance`).
5. **G5 — Honest durability.** Same contract as Pi: visible == committed; progress commits bounded; not exactly-once for external effects; replay safety is a per-tool *declaration the author must justify*.
6. **G6 — Native Rust ergonomics.** `tokio` + `async_trait` + `serde` + `tokio_util::CancellationToken` (matching the workspace), typed documents/tasks via serde, no suspended-stack illusion. Suspend/resume = serialize checkpoint to storage, reload later.
7. **G7 — Coexistence, not replacement.** `phoenix-agent`'s interactive loop keeps working. Phoenix Durable runs as a parallel substrate behind `phoenix serve`; threads/runs can later be bridged.

### Non-goals

- **NG1 — No dynamic native code loading.** Same stance as `docs/PLUGIN_REGISTRY.md`: no `libloading` of third-party `.dll`/`.so`, no WASM sandbox yet. Extensions are compiled-in (linked) or declared via manifest.
- **NG2 — No cross-process storage sharing.** Single-owner rule enforced best-effort (advisory lock / lock document), documented as a host responsibility.
- **NG3 — No power-loss guarantees beyond the backend's.** Embedded `surrealkv` inherits its own crash/power-loss semantics; remote `ws://` deployments inherit the server's. Documented, not abstracted away.
- **NG4 — No workflow-engine generalization** (no Temporal-style activities/signals/queues for arbitrary code). The domain is *agent* work: conversations, tools, documents, tasks.

## 4. Concept mapping: Pi Durable → Phoenix

Pi names built-ins with the `pi.` prefix; custom kinds must not use it. Phoenix uses **`px.`** for built-ins; user-defined kinds/entries/tasks must **not** start with `px.`.

| Pi Durable concept | Phoenix Durable equivalent | Lives in |
|---|---|---|
| `Harness` | `Harness` | `phoenix-durable-core` |
| `Harness.open(storage, options, ctx)` | `Harness::open(storage, HarnessOptions, Ctx)` | core |
| `harness.root(ctx, {agent, init})` | `harness.root(ctx, RootOptions)` | core |
| `harness.resume()` | `harness.resume()` → spawns scheduler on tokio | core |
| `harness.close(ctx)` / `closed` | `harness.close(ctx)` → graceful settle; `CloseReason::Failed` surfaces to supervisor | core |
| `harness.submission(id)` re-acquire | `harness.submission(id)` | core |
| `harness.usage(ctx)` | `harness.usage(ctx)` (from `px.usage` doc) | core |
| `harness.snapshot(doc, id, ctx)` / `watchDoc` | `harness.snapshot(doc, id, ctx)` / `watch_doc` | core |
| `harness.watchTaskGraph(ctx)` / `inspect()` | `harness.task_graph(ctx)` / `harness.inspect()` | core |
| `harness.retryTask(id)` / `abortTask(id)` | `harness.retry_task(id)` / `abort_task(id)` | core |
| `harness.wake()` / `onWake` | `WakeSink` trait + `harness.wake()` | core (§10) |
| Conversation | `Conversation` (handle) + `px.conversations` record | core |
| Entry (`pi.user`, `pi.assistant`, …) | `Entry` enum: `px.user`, `px.assistant`, `px.tool_result`, `px.system`, `px.reset`, `px.compaction`, `Custom(kind)` | core |
| Document (`pi.agent`, `pi.provider`, `pi.live`, `px.inbox`, `px.usage`) | `Document` store: `px.agent`, `px.provider`, `px.live`, `px.inbox`, `px.usage` + user docs | core |
| `defineDoc({kind, version, history, fork, …})` | `define_doc!` / `DocSpec` (`history: Latest | Rewindable`, `fork: Initial | Current | AsOf`) | core |
| Commit (`conversation.commit(tx => …)`) | `conversation.commit(CommitFn)` with `Tx` builder (§8) | core |
| Submission + `requestId` idempotency | `Submission` + unique `(conversation, request_id)` | core |
| Task (`pi.generation`, `pi.tool`) | Task machinery: `px.generation`, `px.tool`, `px.compaction` | core + agent |
| `defineTask({name, version, initial, phases, abort})` | `define_task!` / `TaskSpec` with `PhaseFn`s (§11) | core |
| Memos (first committed wins) | `px.memos` keyed `(task_id, key)` | core |
| `MemoryStorage` | `MemoryStorage` (tests/conformance only) | `phoenix-durable-core` |
| `openNodeSqliteStorage(file, {prefix})` | *(dropped)* — SurrealDB is the only persistent backend | — |
| `openNodeJsonlStorage(dir, {fsync})` | *(dropped)* — SurrealDB is the only persistent backend | — |
| `openDurableObjectSqliteStorage` | `SurrealStorage` — `engine::any` over `mem://` / `surrealkv://{path}` / `ws://{url}` (same engine family as `phoenix-storage-surrealdb`, ADR-012) | `phoenix-durable-storage` |
| `readOnly: true` viewer | `HarnessOptions.read_only` → `ReadOnlySession` rejects writes/resume | core/storage |
| Portable storage cores (`/storage/sqlite`, `/storage/jsonl`) | Single `StorageBackend` trait — with **one** persistent implementation (SurrealDB) instead of many | storage |
| `registerStorageConformance()` / `registerEnvConformance()` | `storage::conformance` + `env::conformance` test suites (§28) | storage/env |
| `defineExtension({name, tools, sections, hooks, wraps, tasks})` | `define_extension!` / `ExtensionSpec` (§15) | core |
| `createRegistry()` / `install` / `uninstall` (hot replace) | `Registry: RwLock<HashMap<name, Arc<ExtensionSpec>>>` | core |
| `defineTool({name, parameters, execute, replay, callers, …})` | `DurableTool` struct + `define_tool!` (§16) | core |
| `wrapTool(tool, decorator)` | `ToolWrapper: Fn(ToolNext) -> ToolNext` chain | core |
| `hook(GenerationTask|ToolTask, handlers)` | `GenerationHooks` / `ToolHooks` on `ExtensionSpec` (§14, §16) | core/agent |
| `section(name, renderer, opts)` | `PromptSection { name, renderer, position }` | agent |
| `api.executeTool(name, args, ctx, {progress, key})` | `ToolApi::execute_tool(...)` → nested `px.tool` task | agent |
| `tool_search` extension / `deferred: true` | `tool_search_extension()` + `ToolSpec.deferred` | agent |
| Codemode (`/codemode`, QuickJS sandbox) | **reuse `phoenix-code-mode` (boa)** + result journal replay (§21) | `phoenix-durable-codemode` |
| `NodeExecutionEnv` (`exec`, readers, `listFiles`) | `ExecutionEnv` trait + `ProcessEnv` (§20) | `phoenix-durable-env` |
| Env per conversation (`HarnessOptions.env`) | `EnvFactory` in `HarnessOptions`; env id sharing | env |
| Settings (live getters, never stored) | `DurableSettings` with `Arc<RwLock<…>>` getters backed by config hot-reload | core |
| Clocks (`now`, `setTimer`) | `Clock` trait (`now()`, `sleep_until()`) (§10) | core |
| Identity / attribution (`ClientIdentity`) | `HarnessOptions.identity` → forwarded by `phoenix-models` headers | agent |
| Telemetry (`pi.durable.*` spans, phase metrics) | `tracing` spans `px.durable.*` + metrics (§22) | core |
| Trace carriers in submission/task JSON | `TraceCarrier { traceparent: Option<String> }` blobs | core |
| UUIDv7 session identity (`pi.provider`) | `px.provider` doc, `uuid::Uuid::now_v7()` per conversation | agent |
| Watch (`root.watch`) structural view | `ConversationWatch` stream folding commit ops (§19) | core |
| `watchEvents` (coding-agent event stream) | `watch_events` → reused SSE w/ `Last-Event-ID` via `phoenix-events` | core/api |
| Compaction (`root.compact`, auto settings) | `px.compaction` task + `CompactionSettings` (§18) | agent |
| Reset / fork / handoff | `reset(note)`, `fork(entry_id, opts)`, `ToolControl::Handoff` (§18) | core/agent |
| Queuing/steering (`whenBusy`, `pi.inbox`) | `px.inbox` doc + `SteeringMode` / `FollowUpMode` (§13) | agent |
| Ownership (`conversation-owned`, `task-owned`, `ownerless`) | `Ownership` enum + owner graph (§11) | core |
| Background tasks (`{background: true}`) | `TaskOptions.background` — abort boundary | core |
| Crash-loop parking (`restartLimit`) | `Parked{reason: RestartLimit}` + `task_parked` report | core |
| `afterFailedRun: continue|withdraw` | same enum in `DurableSettings` | agent |
| `onReport(error, info)` (`session_failed`, `task_parked`, …) | `ReportListener` trait, same report kinds | core |
| **Phoenix plugin system** | **The whole harness ships as `PhoenixPlugin` id `phoenix.durable`** (§24) | `phoenix-durable-plugin` |
| Host duties (supervise, reopen, resume) | `phoenix-cli/src/serve.rs` wiring + `phoenix-runtime::supervise` (§26) | `phoenix-cli` |

## 5. Architecture overview

```
                    ┌────────────────────────────────────────────────────────────────┐
                    │                          phoenix-cli                           │
                    │  serve.rs: config → storage engine → harness host loop         │
                    └──────┬───────────────────────────────┬─────────────────────────┘
                           │ activate(PluginContext)       │ router_with_extras(...)
                           ▼                               ▼
              ┌─────────────────────────┐        ┌───────────────────────┐
              │  phoenix-durable-plugin │        │  phoenix-durable-api  │
              │  PhoenixPlugin bridge:  │        │  /api/durable/* REST  │
              │  manifest, grants,      │        │  watch / events (SSE) │
              │  tool & ext registration│        └───────────┬───────────┘
              └───────────┬─────────────┘                    │
                          ▼                                  │
┌──────────────────────────────────────────────────────────────▼───────────────┐
│                            phoenix-durable-core                              │
│  Harness · Conversation · Entry · Document · Submission · Task · Registry    │
│  Commit/Tx · Clock · WakeSink · Reports · Settings · Memos · Ownership       │
└──────────┬──────────────────────────────┬────────────────────────────────────┘
           │                              │
           ▼                              ▼
┌─────────────────────────┐   ┌──────────────────────────────────────────────┐
│  phoenix-durable-storage│   │           phoenix-durable-agent              │
│  StorageBackend trait   │   │  px.generation · px.tool · px.compaction     │
│  ├─ SurrealStorage      │   │  steering/inbox · agent resolution           │
│  │   (surrealkv file /  │   │  session identity (UUIDv7) · usage           │
│  │    mem / ws remote)  │   │  prompt assembly · sections · hooks          │
│  │   — the ONLY durable │   │  compaction policy · retry                   │
│  │    backend (ADR-012) │   └──────────────┬───────────────────────────────┘
│  └─ memory (tests only) │                  │
│  + conformance suite    │                  │
└─────────────────────────┘                  │
                                             ▼
                    ┌────────────────────────────────────────────────┐
                    │ phoenix-durable-env        phoenix-durable-ext │
                    │ ExecutionEnv trait        builtin coding tools │
                    │ ProcessEnv · readers      tool_search · wraps  │
                    │ per-conv factory seam     codemode bridge      │
                    └───────────────┬────────────────────────────────┘
                                    │ uses
                     ┌──────────────▼───────────────────────────────┐
                     │ Existing Phoenix crates (reuse, no fork):    │
                     │ phoenix-models (router) · phoenix-tools      │
                     │ phoenix-plugins (host/grants)                │
                     │ phoenix-events (event log, audit)            │
                     │ phoenix-code-mode (boa sandbox)              │
                     │ phoenix-sandbox/execpolicy (jails/egress)    │
                     │ phoenix-checkpoint (git shadow)              │
                     │ phoenix-runtime (supervise)                  │
                     └──────────────────────────────────────────────┘
```

## 6. Crate layout

New workspace members (all under `crates/`, edition 2021, `async-trait` + `tokio` + `serde`):

| Crate | Purpose | Depends on |
|---|---|---|
| `phoenix-durable-core` | Harness, conversations, entries, documents, submissions, tasks, registry, commit/Tx, clock, wake, reports, settings, ids, **test-only `MemoryStorage`** | tokio, tokio-util, async-trait, serde, serde_json, uuid (v7), thiserror, tracing |
| `phoenix-durable-storage` | **SurrealDB backend — the only persistent implementation** of `StorageBackend` (embedded `surrealkv` file store, `mem` for tests, `ws://` for remote) + **conformance suite** | core, surrealdb 3.3 (`kv-surrealkv`, `kv-mem`, `protocol-ws`), serde_json |
| `phoenix-durable-env` | `ExecutionEnv` trait, `ProcessEnv`, conformance suite, per-conversation env factory | core, tokio (process/fs), walkdir |
| `phoenix-durable-agent` | Generation/tool/compaction tasks, run loop, steering, session identity, prompt assembly, sections, hooks, tool_search, usage | core, storage, phoenix-models, phoenix-tools (spec types) |
| `phoenix-durable-ext` | Built-in coding tools (`read`/`write`/`edit`/`bash`) + image handling + wraps + codemode glue | core, env, phoenix-code-mode (optional feature) |
| `phoenix-durable-plugin` | `PhoenixPlugin` bridge, declarative `phoenix-durable-plugin.json`, TOML activation, grants mapping | core, agent, phoenix-plugins |
| `phoenix-durable-api` | Axum routers `/api/durable/*`, SSE watch/events, DTOs | core, agent, phoenix-api (extras seam), axum |

`phoenix-cli` gets a small integration module (`src/durable.rs`) — see §26.

Dependency rule (enforced by `phoenix-arch-tests`): `core` must **not** depend on `phoenix-models`, `phoenix-plugins`, `axum`, or any storage backend. `agent` depends on `core`; nothing depends on `cli`.

## 7. Core domain model

All types live in `phoenix-durable-core`. IDs are strings; new IDs are UUIDv7 (`uuid::Uuid::now_v7()`) so they sort by time.

### 7.1 Context and cancellation

Every async API takes a context, mirroring Pi's Chord `Context`. Phoenix already standardizes on `tokio_util::CancellationToken`, so:

```rust
#[derive(Clone)]
pub struct Ctx {
    pub cancel: CancellationToken,
    pub span: tracing::Span,
}

impl Ctx {
    /// Never cancels, no-op span — the BACKGROUND_CONTEXT equivalent.
    pub fn background() -> Self { /* ... */ }
    pub async fn cancelled(&self) { self.cancel.cancelled().await }
}

/// Cancelling a wait only cancels the wait, never the work:
/// waits clone the work token into a detached task.
pub async fn wait_detached<F, T>(work: F, ctx: &Ctx) -> Result<T, WaitCancelled>
where F: Future<Output = T> + Send + 'static, T: Send + 'static;
```

### 7.2 Entries

Immutable transcript records. The model sees entries from the newest `Reset` onward.

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    User(UserEntry),                 // px.user      — admitted input or write
    Assistant(AssistantEntry),       // px.assistant — model response (+ tool calls)
    ToolResult(ToolResultEntry),     // px.tool_result — committed tool outcome
    System(SystemEntry),             // px.system    — positional prompt/tools delta
    Reset(ResetEntry),               // px.reset     — context reset marker + note
    Compaction(CompactionEntry),     // px.compaction — summary replaces older entries
    Custom(CustomEntry),             // kind must NOT start with "px."
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomEntry {
    pub kind: String,                 // e.g. "chat.mention" — display-only
    pub data: serde_json::Value,
    /// What the model sees instead of the raw display entry (optional).
    pub model_content: Option<String>,
    pub id: String,                   // uuidv7; conversation handles compare by id
    pub created_at: i64,
}
```

`EntryId` is assigned at commit time by the `Tx`. Entries are never mutated — corrections are new entries (append-only ledger).

### 7.3 Documents

Typed JSON state stored beside the transcript, changed only inside commits. Built-ins mirror Pi's:

```rust
pub const DOC_AGENT:    &str = "px.agent";    // per-conversation agent choices
pub const DOC_PROVIDER: &str = "px.provider"; // session identity (uuidv7, cache affinity)
pub const DOC_LIVE:     &str = "px.live";     // running generation/tools/compactions
pub const DOC_INBOX:    &str = "px.inbox";    // queued submissions
pub const DOC_USAGE:    &str = "px.usage";    // cumulative token/cost totals

#[derive(Clone)]
pub struct DocSpec {
    pub kind: &'static str,           // "px.*" reserved for built-ins
    pub version: u32,
    pub history: History,             // Latest | Rewindable  (Rewindable ⇒ snapshot_as_of)
    pub fork: ForkPolicy,             // Initial | Current | AsOf
    pub initial: serde_json::Value,
    pub checkpoint_when: CheckpointWhen, // when progress commits are allowed to land
}

pub struct DocumentStore { /* kind → { data, version, pending ops } */ }
```

Document payloads are `serde_json::Value` validated against a per-kind JSON schema (schemars) at commit time — typed hosts wrap them in newtypes (`AgentDoc: DeserializeOwned`). Fork semantics: `Initial` copies the doc's initial value; `Current` copies the live value; `AsOf` copies the value at the fork entry (only for `Rewindable` docs).

### 7.4 Submissions

```rust
pub struct Submission {
    pub id: String,                   // uuidv7
    pub conversation_id: String,
    /// Caller-chosen idempotency key. Re-submitting returns the existing
    /// submission (dedup is enforced by a UNIQUE index — see §27).
    pub request_id: Option<String>,
    pub payload: SubmissionPayload,   // Input { content, attachments } | Write { entry }
    pub trace: Option<TraceCarrier>,
    pub status: SubmissionStatus,     // Pending | Done(Answer) | Unanswered(UnansweredReason)
}

pub enum UnansweredReason { RunFailed, Reset, Stale, Withdrawn, InvalidRequest }
```

`submission.wait(ctx)` resolves `Done` or `Unanswered`. Cancelling the wait never cancels the run (§7.1). After a restart, hosts re-acquire via `harness.submission(id)`.

### 7.5 Tasks

```rust
pub struct TaskRecord {
    pub id: String,                       // uuidv7
    pub kind: String,                     // "px.generation", "px.tool", "px.compaction", custom
    pub kind_version: u32,                // checkpoint schema version
    pub owner: Ownership,                 // Conversation(cid) | Task(tid) | Ownerless
    pub conversation_id: Option<String>,  // conversation whose transcript the task affects
    pub status: TaskStatus,
    pub checkpoint: serde_json::Value,    // the persisted "saved data" — NOT a stack
    pub run_at: Option<i64>,              // sleeping until
    pub background: bool,                 // abort boundary: survives parent abort
    pub abandon_on_restart: bool,
    pub trace: Option<TraceCarrier>,
    pub outcome: Option<TaskOutcome>,     // terminal value once Terminal
    pub parked: Option<ParkedReason>,     // RestartLimit | Manual
    pub restarts: u32,                    // consecutive cut-offs (crash-loop counter)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TaskStatus {
    Pending,                    // committed, scheduler will run it
    Running,                    // claimed by the live scheduler
    Sleeping { until: i64 },    // runtime.sleep_until(until, checkpoint)
    Waiting { on: Vec<String> },// waiting on child task outcomes
    Parked { reason: String },  // blocked; needs retry_task() / abort_task()
    Terminal,                   // outcome committed
}

pub enum TaskOutcome { Completed(serde_json::Value), Failed(TaskError), Aborted(AbortReason) }
pub enum AbortReason { Requested, ParentAborted, Restart, Superseded, Expired }
```

Ownership graph: `Ownership::Task(tid)` edges make child tasks abort bottom-up; `{ background: true }` tasks are abort boundaries (parent abort does not cross them). `harness.task_graph(ctx)` returns the live owner edges, statuses, background flags, and owned conversations for UI.

### 7.6 Registry and extensions

```rust
pub struct ExtensionSpec {
    pub name: String,
    pub tools: Vec<Arc<DurableTool>>,
    pub sections: Vec<PromptSection>,
    pub hooks: Hooks,                 // generation/tool/compaction hook handlers
    pub wraps: Vec<NamedWrap>,
    pub tasks: Vec<Arc<TaskSpec>>,
}

/// Process-owned; mutable while running; NEVER stored. Conversations store
/// extension names only — the host reinstalls definitions on startup.
pub struct Registry { inner: RwLock<HashMap<String, Arc<ExtensionSpec>>> }

impl Registry {
    pub fn new() -> Self;
    pub fn install(&self, ext: ExtensionSpec);   // same name ⇒ hot replace in place
    pub fn uninstall(&self, name: &str);
    pub fn get(&self, name: &str) -> Option<Arc<ExtensionSpec>>;
}
```

Hot reload semantics (port of Pi's): a running call keeps its *old* implementation for the phases it already captured (`Arc` clone); later lookups see the new one. Not a migration system — checkpoints must remain compatible (§31).

## 8. The Commit: one atomic unit of work

The commit is the core unit: entries, document edits, task records, and memos land **all-or-nothing**, and become visible only after storage accepts them.

```rust
/// Collected writes of one commit; handed to the storage backend as a unit.
#[derive(Default)]
pub struct CommitBatch {
    pub entries: Vec<(ConversationId, StagedEntry)>,
    pub doc_inits: Vec<DocInit>,
    pub doc_ops: Vec<DocOp>,          // set/patch per (conversation, kind)
    pub task_upserts: Vec<TaskRecord>,
    pub submission_upserts: Vec<Submission>,
    pub memos: Vec<MemoWrite>,        // first-committed-wins enforced at commit
    pub meta: Vec<(String, serde_json::Value)>,
}

pub struct Tx<'a> { batch: &'a mut CommitBatch, /* id allocators, validation */ }

impl<'a> Tx<'a> {
    pub fn entry(&mut self, conversation: &ConversationId, entry: Entry) -> EntryId;
    pub fn doc<T: Serialize>(&mut self, conversation: &ConversationId, kind: &str, value: &T);
    pub fn doc_patch(&mut self, conversation: &ConversationId, kind: &str, patch: serde_json::Value);
    pub fn upsert_task(&mut self, task: TaskRecord);
    pub fn upsert_submission(&mut self, submission: Submission);
    pub fn memo(&mut self, task_id: &str, key: &str, value: impl Serialize); // first wins
    pub fn create_conversation(&mut self, spec: NewConversation) -> ConversationId;
}

impl Harness { /* or Conversation handle */ }
pub type CommitFn<'r> = Box<dyn FnOnce(&mut Tx) -> Result<(), CommitError> + Send + 'r>;

// Usage inside a task phase or tool:
conversation.commit(Box::new(|tx: &mut Tx| {
    let id = tx.entry(cid, Entry::Assistant(answer));
    tx.doc(cid, DOC_LIVE, &live);
    tx.upsert_task(child_tool_task);
    Ok(())
}), ctx).await?;
```

Rules (mirroring Pi):

1. **Visible == committed.** The in-memory session adopts a batch only after the backend reports durability (the backend returns the assigned sequence; the session then applies it to memory — the async equivalent of Pi's synchronous `adopt(seq)`).
2. A commit is the only write path. There is no "save this row" API outside it.
3. Tool intents, task transitions, doc changes for one logical step go in **one** commit wherever possible.
4. Progress/partial commits are *deferred commits* — same machinery, coalesced by the interval policy (§19).

## 9. Storage abstraction and backends

### 9.1 The trait

```rust
/// The assigned monotonically increasing commit sequence for one storage.
pub type Seq = u64;

#[async_trait]
pub trait StorageBackend: Send + Sync {
    /// Durably append one commit. Returns the assigned Seq once durable.
    /// The session adopts the batch into memory only after this resolves —
    /// memory never shows a partial log.
    async fn commit(&self, batch: CommitBatch, ctx: &Ctx) -> Result<Seq, StorageError>;

    /// Full load at open: conversations, entries, docs, tasks, submissions, memos.
    async fn load(&self, ctx: &Ctx) -> Result<SessionSnapshot, StorageError>;

    /// Incremental tail after `since` (for viewer/readonly attach + event replay).
    async fn tail(&self, since: Seq, limit: usize, ctx: &Ctx)
        -> Result<Vec<CommittedRecord>, StorageError>;

    /// Best-effort single-owner lock. `None` = backend cannot lock.
    async fn try_acquire_ownership(&self, owner_id: &str, ttl_ms: u64)
        -> Result<OwnershipLease, StorageError>;

    fn capabilities(&self) -> StorageCaps; // { rewindable_docs, fsync, read_only }
}
```

`SessionSnapshot` is the deserialized world: `Vec<ConversationRow>`, all entries in seq order, all documents (current + history when rewindable), all task records, submissions, memos.

### 9.2 Backends — SurrealDB only

**Decision (ADR-012 alignment): SurrealDB is the only persistent backend.** Pi ships SQLite/JSONL/IndexedDB adapters; the Phoenix port intentionally consolidates on one engine instead of maintaining four. Two implementations of the trait exist:

| Backend | Crate | Notes |
|---|---|---|
| `SurrealStorage` | `phoenix-durable-storage` | **The only persistent backend.** Opens through `surrealdb::engine::any::connect` — `mem://` (embedded, tests), `surrealkv://{path}` (embedded, pure-Rust local file store — the production default), or `ws://{url}` (remote SurrealDB server). One Surreal **transaction** (`db.begin()` → statements → `commit()`, the exact pattern `phoenix-storage-surrealdb` already uses) wraps each commit batch: entity tables are the source of truth, plus a `durable_commit_log` table giving `tail()` and event replay. |
| `MemoryStorage` | `phoenix-durable-core::memory` | Test/conformance backend, never persisted. Deterministic under the deterministic clock. |

Both must pass the conformance suite (§28). `read_only: true` opens recover nothing, and any write or `resume()` returns `StorageError::ReadOnlySession` / `HarnessError::ReadOnly`.

### 9.3 Single-owner rule

One process owns one storage at a time. Enforcement is best-effort and documented:

- SurrealDB: lease record `durable_meta:lease` (`owner`, `expires_at`) with a heartbeat refreshed by the scheduler; a second opener fails unless `takeover = true` (operator override).
- `MemoryStorage` is inherently single-owner (it lives in the owning process).
- The Phoenix host runs exactly one harness per storage location (config in §26).

## 10. Clock, wake, and time abstraction

Pi's default is `Date.now` + `setTimeout`, with pluggable clocks and an `onWake` mode where the *host* arms alarms (Cloudflare Durable Objects) instead of the harness holding timers.

```rust
pub trait Clock: Send + Sync {
    fn now(&self) -> i64;                                    // unix ms
    fn sleep_until(&self, at_ms: i64) -> futures::future::BoxFuture<'static, ()>;
}

pub struct TokioClock;          // now = SystemTime, sleep = tokio::time::sleep_until
pub struct DeterministicClock;  // test clock: advance() drives sleepers — no real waiting

/// Host-driven wake. When set, the harness NEVER arms timers; it reports
/// wake times and the host calls resume() when they fire.
#[async_trait]
pub trait WakeSink: Send + Sync {
    /// `at = None` ⇒ work is active now (arm heartbeats); `Some(at)` ⇒ next sleep.
    async fn on_wake(&self, wake: Wake);
}
```

Semantics preserved from Pi:

- Sleeps are **stored** (`TaskStatus::Sleeping{until}`) before the timer is armed, so restarts resume them regardless of clock backend.
- All processes on one storage must share a clock (single-owner rule makes this trivial in Phoenix).
- `resume()` re-drives: due sleeps → pending, waiting tasks whose children settled → pending.
- Phoenix's long-running host uses `TokioClock` by default; `WakeSink` is kept for a future serverless/embedded deployment and for tests (deterministic wake).

## 11. Tasks: durable state machines

### 11.1 Definition

```rust
pub struct TaskSpec {
    pub name: &'static str,          // "px.generation", "px.tool", custom
    pub version: u32,                // checkpoint schema version
    pub initial: serde_json::Value,  // initial checkpoint
    pub phases: Vec<Phase>,
    pub abort: Option<AbortFn>,      // cleanup handler; runs even when parked
}

pub struct Phase {
    pub name: &'static str,
    #[allow(clippy::type_complexity)]
    pub run: PhaseFn,
}
pub type PhaseFn = Arc<dyn Fn(TaskCtx, Checkpoint, PhaseInput) -> futures::future::BoxFuture<'static, PhaseResult>
                        + Send + Sync>;

/// A phase returns where the machine is — this is the checkpoint contract.
pub enum PhaseResult {
    /// More work now: persist checkpoint and keep running.
    Continue { checkpoint: serde_json::Value },
    /// Done forever: outcome committed with the task.
    Terminal { outcome: TaskOutcome },
    /// Resume at/after `until` with `checkpoint`.
    Sleep { until: i64, checkpoint: serde_json::Value },
    /// Suspend until child task outcomes arrive (`on` = task ids).
    Wait { on: Vec<String>, checkpoint: serde_json::Value },
    /// Hand back to the model/run (tools) or settle the run (generation).
    Yield(serde_json::Value),
}
```

The scheduler loop for one task is:

```
load record → claim (status Running) → dispatch phase(checkpoint) →
  match result:
    Continue  → commit { status: Running, checkpoint } → dispatch again
    Sleep     → commit { status: Sleeping{until}, checkpoint } → arm/notify wake
    Wait      → commit { status: Waiting{on}, checkpoint } → subscriber resumes
    Terminal  → commit { status: Terminal, outcome } → notify waiters/owner
    Err(e)    → commit { status: Terminal, outcome: Failed(e) } → report task_faulted
```

Every dispatch boundary is a commit boundary — a crash between steps loses nothing committed. This is the heart of the port: **a checkpoint is saved data, not a suspended Rust future**. Phase functions must be written as *resumable steps*: do a bounded unit of work, return `Continue{checkpoint}`, repeat. (Model streaming is handled inside the generation task by committing partials at intervals, §19.)

### 11.2 Abort, ownership, background

- `abort_task(id, ctx)` sets an abort flag; the running phase observes `ctx.cancel` and the task's `abort` handler runs (cleanup), then `Terminal{Aborted(Requested)}` is committed.
- **Aborts run bottom-up** across the ownership graph: children abort first, then the parent settles.
- `TaskOptions { background: bool }`: background tasks are *abort boundaries* — a parent's ordinary abort does not cross them. This is the "research this while I keep chatting" primitive.
- `abandon_on_restart: true` tasks (and nested calls of non-replay-safe tools, and their child tasks) are **aborted with reason `Restart`** when a later harness finds them live at open.

### 11.3 Crash-loop parking

The scheduler tracks consecutive cut-offs per task (`restarts` counter incremented when a task found `Running` at open is re-claimed). At `settings.restart_limit` (default 5) the task is **parked**:

- `TaskStatus::Parked { reason: "restart_limit" }`, report `task_parked { task, reason }`.
- `harness.retry_task(id)` resets the counter and re-dispatches; `harness.abort_task(id)` still runs the abort handler.
- A successful phase commit resets the counter.

### 11.4 Built-in tasks

| Task | Owner | Phases (summary) |
|---|---|---|
| `px.generation` | conversation (or task-owned for subagent conversations) | prepare prompt → stream model (partial commits) → commit assistant entry → spawn `px.tool` children → Wait(on children) → loop or Terminal(answer) |
| `px.tool` | the `px.generation` (or calling `px.tool`) | commit intent → execute (or replay decision) → commit outcome |
| `px.compaction` | conversation | summarize older entries → commit `px.compaction` entry → settle |

## 12. Recovery is a policy, not blind replay

At open (non-read-only), the harness:

1. Loads the snapshot; marks tasks found in `Running` as cut-off (increments `restarts`, may park).
2. Applies `abandon_on_restart` policy.
3. Applies `settings.after_failed_run` to queued inputs after a failed run: `Continue` (keep queued) or `Withdraw` (settle `Unanswered{RunFailed}`).
4. `resume()` re-drives pending/sleeping/waiting tasks (§10).

**External effects pattern** (documented in the crate docs and enforced by the tool API design):

> commit intent → perform effect → commit outcome

There is an unavoidable crash window where storage cannot tell whether the effect fired. Three strategies, in preference order:

1. **Safe retry** — the tool declares `replay: "safe"`; the harness reruns the interrupted call on resume. Only for genuinely idempotent operations; *the author must justify the declaration*.
2. **Query the operation** — the tool stores a remote handle (request id, job url) in its intent; on resume it polls the remote service instead of re-firing.
3. **Record interruption** — default (`replay: "unsafe"`): the model receives an `interrupted` error result carrying any committed partial output; humans/policy reconcile.

**Memos** provide the "did I already do this?" memory across restarts: `tx.memo(task_id, "approval:deploy-123", sig)` commits with the step that acts on it; **first committed value wins**, so a repeated attempt after a crash cannot re-ask for the same approval (and cannot prove the action ran — memos are facts about decisions, not effects).

Interrupted model requests: partial streamed answers are retained as aborted assistant entries (visible, marked), and the generation task re-sends the request — possibly incurring another provider charge (documented, matching Pi).

## 13. Submissions, idempotency, queuing, steering

### 13.1 Submission lifecycle

```
submit(input, request_id) ──► dedup by (conversation, request_id)
   ├── existing ──► return existing submission handle (idempotent)
   └── new:
        busy?
        ├── no  ──► commit px.user entry + start run (px.generation)
        └── busy:
             when_busy = Reject      ──► Err(ConversationBusy)
             when_busy = FollowUp    ──► enqueue on px.inbox (next run)
             when_busy = Steer       ──► enqueue (marked steer) → joins the
                                          CURRENT run at the next tool-round
                                          boundary (never mid-tool)
```

- `submission.abort(ctx)` withdraws a queued submission (commit `Unanswered{Withdrawn}` + inbox update).
- `conversation.abort(ctx, {background})` stops the conversation's current run; queued writes are preserved.
- Writes (`type: "write"`) append entries **without** model invocation and land immediately, even mid-run.
- `settings.steering_mode` / `follow_up_mode = "all"` flush the whole inbox at once instead of one item per run.
- Settle reasons: normal runs → `Done(answer)`; failed runs → `Unanswered{RunFailed}` (afterFailedRun policy); reset → `Unanswered{Reset}`; superseded by compaction → `Unanswered{Stale}`.

### 13.2 Inbox document

`px.inbox` is a built-in document so queued inputs are durable, inspectable (`harness.snapshot`), and editable through the same commit machinery (e.g., an automation cancels a queued item).

## 14. The durable agent loop (generation, tools, runs)

Definitions: a **turn** = one model response plus its tool calls; a **run** = the turns from an input to the final answer; a conversation is **busy** while a run is active.

Run shape (committed in this order):

```
submit → px.user
  → px.generation task starts
      [px.system entry ONLY if prompt/tools changed — positional delta, §17]
      → px.assistant (tool calls)
      → px.tool × n   (intents) → px.tool_result × n  (outcomes)
      → px.generation → … (loop) … → px.assistant (final answer)
  → submission settles Done
```

### 14.1 Generation task

`px.generation` phases:

1. **Resolve agent** — read `px.agent`, resolve extensions/tools/model against the live `Registry` (§17).
2. **Prepare request** — assemble prompt from sections + transcript since last reset; `before_request` hook may replace messages. Map to `phoenix-models` (`ModelRouter`) request: provider, model id, thinking level, session identity from `px.provider` (UUIDv7 — forwarded for provider prompt-cache affinity; survives reopen/retry/reset/compaction/model change; children and forks get fresh identity).
3. **Stream** — forward `phoenix-models` stream deltas; partial assistant text/tool args are committed to `px.live` (and progress entries) at `progress.partial_interval_ms` (default 100 ms) via deferred commits (§19).
4. **Commit turn** — commit `px.assistant` (with tool calls) + spawn one `px.tool` task per call + `Wait{on: tool task ids}`.
5. **Collect tools** — on children settled, run `after_tools` hooks; decide continue vs final answer; loop to 2 or settle.

Failure/timeout: `settings.stream.timeout_ms`, `settings.retry.max_retries` wrap the model call; a model request interrupted by crash is marked aborted with partials retained and re-sent on resume (§12).

### 14.2 Tool task

`px.tool` phases:

1. **Intent** — commit the intent record (name, args, key, replay policy snapshot) *before* execution.
2. **Replay decision** — if resuming an interrupted intent: `replay: safe` → re-execute; unsafe → commit `interrupted` result (with committed partial output) and Terminal.
3. **Execute** — run the tool via the env (§20); `api.output()` streams progress (deferred commits); `ctx.cancel` honored; hooks `before_tool` (block/rewrite args) and `after_tool` (replace result) apply.
4. **Outcome** — commit `px.tool_result` + task Terminal. Result channels mirror Pi: `output` (to the model), `structured_output` (programs; schema-validated, invalid ⇒ `invalid_structured_output` diagnostic), `details` (UI-only), optional `usage`, and `control: { terminate | handoff }` (§18).

`toolExecution = "parallel"`: sibling tool tasks of one turn run concurrently (separate tokio tasks; per-tool `CancellationToken`), serialized only by env-id+path rules for `edit`/`write` (§20).

### 14.3 Usage

Token/cost totals accumulate into `px.usage` at the same commits that land assistant entries; `harness.usage(ctx)` reads them. Attribute per conversation, task, and (via `phoenix-models` capture) provider/model.

## 15. Extensions, registry, and hot reload

An **extension** bundles everything a capability contributes:

```rust
pub struct ExtensionSpec {
    pub name: String,
    pub tools: Vec<Arc<DurableTool>>,
    pub sections: Vec<PromptSection>,
    pub hooks: Hooks,
    pub wraps: Vec<NamedWrap>,
    pub tasks: Vec<Arc<TaskSpec>>,
}

define_extension! {
    name: "phoenix.webhook_triage",
    tools: [github_issue, create_draft_pr],
    sections: [section("triage_policy", render_policy, SectionOpts::default())],
    tasks: [],
}
```

Registry semantics (§7.6): process-local, mutable, never stored; conversations store **names**; `install` with the same name replaces in place (running calls keep old `Arc`s); `uninstall` removes by name. On open, the host MUST reinstall all extensions that any stored conversation references — the harness reports `extension_error` (missing extension) if a conversation selects an uninstalled name, and the conversation fails closed for runs until resolved.

The Phoenix bridge (§24) maps `ExtensionSpec` → the plugin system: one linked `PhoenixPlugin` per extension family, tools also surfaced as `PhoenixTool` adapters so `/api/tools` shows them uniformly.

## 16. Tools: replay policy, callers, nested calls, deferred tools

```rust
pub struct DurableTool {
    pub name: String,
    pub description: String,
    /// JSON Schema (schemars). Args are validated BEFORE execute.
    pub parameters: serde_json::Value,
    /// Author's contract: repeating the call after a crash has no external
    /// side effect. "unsafe" is the default.
    pub replay: ReplayPolicy,            // Safe | Unsafe
    /// Who may call: Model, Tools (scripts/nested), or both (default).
    pub callers: Callers,
    /// Loaded on demand via tool_search (§16.3), not advertised up front.
    pub deferred: bool,
    pub structured_output_schema: Option<serde_json::Value>,
    pub execute: ToolFn,
}
pub type ToolFn = Arc<dyn Fn(ToolEnv, ToolArgs, ToolApi, Ctx)
    -> futures::future::BoxFuture<'static, ToolResult> + Send + Sync>;
```

### 16.1 Tool API surface (inside `execute`)

```rust
impl ToolApi {
    pub async fn output(&self, chunk: impl Into<OutputChunk>);        // streamed progress
    pub async fn execute_tool(&self, name: &str, args: Value, key: Option<String>, ctx: &Ctx)
        -> Result<NestedToolOutput, ToolError>;                       // nested call (below)
    pub async fn commit(&self, f: CommitFn<'_>, ctx: &Ctx) -> Result<Seq, CommitError>;
    pub fn task_id(&self) -> &str;
    pub async fn details(&self, d: Value, ctx: &Ctx);                 // UI-only channel
    pub async fn conversation(&self, id: &str, ctx: &Ctx) -> Result<ConversationHandle>;
    pub fn retained_output(&self) -> Option<Value>;                   // committed partials after interruption
}
```

### 16.2 Nested calls

`api.execute_tool` runs the callee as **its own `px.tool` task owned by the caller's task** — full checkpoint durability at any nesting depth (unbounded by default). Hooks apply; results return to the *caller*, not the transcript. Replay-safe callers **reattach by `key`**: on resume, an interrupted nested call with the same key is re-attached instead of re-spawned (the subagent-delegation idempotency trick). The caller settling aborts unfinished nested calls; live nested calls appear in `px.live.nested_tools`.

### 16.3 Callers and deferred tools

- `callers` gates visibility: `["model"]` = only offered to the model; `["tools"]` = only callable from scripts/nested calls; default both. `modelTools { remove: [...] }` narrows the model's offer *without* taking tools away from scripts.
- **Deferred tools** (`deferred: true`) are not advertised in the prompt; the `tool_search` extension (`create_tool_search_extension()`) lets the model search and load them mid-run via `control.addTools`; loaded tools are recorded in `modelTools` (an `px.system` positional entry) so they survive compaction. This is the designed path for large MCP surfaces (ties into `phoenix-mcp`).
- Name collisions: later-installed extension wins; `wrap_tool` decorators chain around the winner.

## 17. Prompt sections and per-conversation agent config

### 17.1 Agent document (`px.agent`)

```rust
pub struct AgentConfig {
    pub model: Option<ModelRef>,        // { provider, model_id } — resolved via phoenix-models
    pub thinking_level: Option<ThinkingLevel>,
    pub extensions: ExtensionSelection, // add/remove/select
    pub tools: ToolSelection,
    pub model_tools: Option<ModelToolsNarrowing>,
    pub instructions: Option<String>,   // rendered LAST
    pub cwd: Option<PathBuf>,           // env hint, NOT a security boundary
}
```

`configure(...)` writes a new `px.agent` (its own commit). **Request parameters are fixed when a request is prepared**; changes apply at the next request (`cwd` may reach already-dispatched tool calls since envs build per use). `null` clears a field to host default.

### 17.2 Prompt assembly

Sections from the *selected* extensions render per request; `instructions` render last. Section/tool changes are recorded as **positional `px.system` entries** — only the delta is re-sent to providers, keeping prompt caches warm. Renderer type:

```rust
pub type SectionRenderer = Arc<dyn Fn(SectionCtx) -> futures::future::BoxFuture<'static, String>
    + Send + Sync>;   // SectionCtx: agent, tools, conversation, env, committed reads
```

## 18. Compaction, reset, fork, handoff

### 18.1 Compaction

Summarizes older entries into a `px.compaction` entry; the model then sees [compaction summary + newer entries].

- Manual: `conversation.compact(instructions, ctx)` — runs the `px.compaction` task; `before_compact` hook may decline or supply its own summary. Aborting cancels it; live state in `px.live.compactions` / `compaction_failure`.
- Automatic (`CompactionSettings`): `enabled`, `reserve_tokens = 16384`, `keep_recent_tokens = 20000`, `background_tokens = 32768` (0 disables), `model_overrides` per `provider/model_id`. Trigger: projected next request exceeds threshold. A context-overflow rejection from the provider triggers **compact-and-retry-once**.
- Summaries are generated by a (possibly cheaper, overridden) model via `phoenix-models`; the summary task is a normal durable task — crash-safe by construction.
- Stale summaries settle waiting submissions `Unanswered{Stale}`.

### 18.2 Reset

`conversation.reset(note, ctx)` starts a new context: old entries retained but invisible; a `px.reset` entry records it. Busy resets queue like writes and **end the current run** (pending inputs settle `Unanswered{Reset}`).

### 18.3 Fork

`conversation.fork(entry_id, opts, ctx)` creates a new conversation from a transcript point (docs per `ForkPolicy`; task-owned/forked conversations get a fresh `px.provider` identity). Forking does **not** roll back files — filesystem state is env-level, not transcript-level (pairs well with `phoenix-checkpoint` git shadows when file rollback *is* wanted).

### 18.4 Tool-initiated handoff / terminate

`ToolResult.control`:

- `handoff: Some(note)` — writes the reset but **lets the run continue** (the note enters the next prompt).
- `terminate: true` — when every call in the round returns terminate, the run ends (submission settles).

Together they implement "this tool finished the job and handed control elsewhere."

## 19. Streaming, progress commits, and watchers

### 19.1 Deferred (progress) commits

Streaming partials (assistant text deltas, tool output chunks) are **coalesced**, not committed per chunk:

```rust
pub struct ProgressSettings {
    pub partial_interval_ms: u64,      // default 100 — max frequency of progress commits
    pub output_interval_ms: u64,       // tool output chunks
    pub persist_within_ms: u64,        // default 1000 — durability upper bound for progress
}
```

A coalescer batches pending progress ops and flushes them as **deferred commits** (lowest commit class). A crash loses at most ~`persist_within_ms` of *progress* — all authoritative state (entries, intents, outcomes) is committed synchronously. Doc kinds participating in progress commit only if their `checkpoint_when` allows.

### 19.2 Watch (structural document view)

`conversation.watch(ctx)` → a stream of the document values at attach time plus each subsequent commit's document ops, folded client-side; only one callback attaches at a time per (client, conversation). Past **10,000** pending ops the stream sends a root replacement instead of ops. Close reasons (enum `WatchCloseReason`): `stopped | cancelled | retired | ended | listener_error | failed`. Late-joining clients (web UI, CLI) attach to current state **without replaying history**.

### 19.3 watchEvents (event stream)

Coding-agent-style stream: `message_start`, `message_update`, `tool_execution_start`, `tool_execution_end`, `compaction_start`, `compaction_end`, delta events. Implementation reuses `phoenix-events`: durable log records + `phoenix-api` SSE with `Last-Event-ID` (already built in Phoenix). Consumers >100 batches behind receive a fresh `snapshot` event instead of backfill. **Viewer processes open the harness `read_only`** — they never resume work.

## 20. Execution environments

Tools never touch the host directly — they go through the conversation's **execution environment** (Pi: `ExecutionEnvironment`).

```rust
#[async_trait]
pub trait ExecutionEnv: Send + Sync {
    fn id(&self) -> &str;   // equal ids ⇒ shared file-state bookkeeping

    /// No shell. Per-stream output (stdout/stderr interleaved as produced).
    async fn exec(&self, argv: Vec<String>, cwd: &Path, ctx: &Ctx)
        -> Result<ExecOutcome, EnvError>;

    async fn open_binary_reader(&self, path: &Path, ctx: &Ctx)
        -> Result<Box<dyn ByteRangeReader>, EnvError>;
    async fn open_dir_reader(&self, path: &Path, ctx: &Ctx)
        -> Result<Box<dyn PagedDirReader>, EnvError>;
    async fn list_files(&self, root: &Path, ctx: &Ctx)
        -> Result<FileListing, EnvError>;  // gitignore-aware, truncated-bounded

    async fn cleanup(&self, ctx: &Ctx);    // on shutdown
}

/// HarnessOptions.env — builds the env per call/section/runtime.env(),
/// from conversation id + cwd + committed reads. E.g. one container
/// per conversation. A factory panic/throw becomes the call's error result.
pub trait EnvFactory: Send + Sync {
    async fn build(&self, spec: EnvSpec, ctx: &Ctx) -> Result<Arc<dyn ExecutionEnv>, EnvError>;
}
```

Concretely:

- `ProcessEnv` (`phoenix-durable-env`): direct child processes, fd-like directory listing, `cleanup` on shutdown. This is the `NodeExecutionEnv` analog.
- Phoenix hardening: `EnvFactory` implementations compose `phoenix-sandbox` / `phoenix-execpolicy` (path jails, egress policy) and `phoenix-environments` (container pool) — **changing `cwd` is not a security boundary**; the policy layer is.
- `edit`/`write` tools serialize per (env id, path); other tools run concurrently.
- File-state cache: readers/listers results keyed by env id so replay and re-reads are consistent within a process lifetime.
- `phoenix-checkpoint` git shadowing can be composed at the factory level for rollbackable workspaces (out of harness scope, documented as a recipe).

Env conformance suite (§28) validates any custom env (container-per-conversation, remote sandbox, etc.).

## 21. Code mode (sandboxed scripted tool use)

Pi's `/codemode` lets the model write JavaScript calling tools as `await tools.<name>(args)` in a QuickJS sandbox; only script output reaches the model; restarts survive by **deterministic rerun + result journal**.

Phoenix already has `phoenix-code-mode` (boa engine). Port design:

```rust
pub struct CodemodeOptions {
    pub timeout_ms: u64,
    pub allowed_namespaces: Vec<String>,   // tool namespaces exposed as `tools.*`
    pub budget: TokenBudget,               // TS declaration size budget
}
pub fn create_codemode_extension(opts: CodemodeOptions) -> ExtensionSpec;
```

- Sandbox: boa (via `phoenix-code-mode`) executing generated scripts with injected `tools.<name>` bindings; virtual clock + seeded randomness + UTC pinned for determinism.
- **Result journal**: every tool call the script makes is journaled (intent/outcome). On resume after a crash, the script is **rerun deterministically**; journaled tool results are **replayed from storage instead of re-executed** (only replay-safe tools may re-execute). Divergence (path mismatch, sandbox fingerprint change, timeout expiry) fails the task with an explicit error rather than guessing.
- Extras ported: `search_tools()`, `describe_tool()`, `describe_namespace()`, `namespaces` grouping, per-conversation `store(key, value)`/`load(key)` JSON scratch, `models.classify`-style helpers where `phoenix-models` allows, TypeScript declarations emitted within a token budget so the model can write typed code.

## 22. Telemetry and trace propagation

- **Spans** via `tracing` (workspace standard): `px.durable.submit`, `px.durable.phase`, `px.durable.report`, `px.durable.entry`, `px.durable.submission`, `px.durable.checkpoint`, `px.durable.replay`. Attributes carry **IDs only, never message content** (privacy rule, same as Pi).
- **Metrics**: `px.durable.phase.duration` (histogram), `px.durable.tasks.active` (gauge), plus commit latencies per backend. Emitted through `phoenix-observability`.
- **Trace carriers**: opaque W3C `traceparent` blobs stored in submission/task JSON (`TraceCarrier`), restored across restarts so post-crash work re-joins the original trace; `TaskOptions.trace` inherits, overrides, or forces `"root"`.
- **Reports**: `ReportListener` receives typed reports — `session_failed`, `task_faulted`, `task_parked`, `migration_failed`, `task_outdated`, `task_error`, `extension_error`, `host_error`, `listener_error` — each with `info.task { id, kind, conversation_id }` / `info.extension` where applicable. Phoenix wires a listener into `phoenix-vitals` + structured logs.

## 23. Reusable-library discipline

The stack is a **library first**; Phoenix is just its first host.

- `phoenix-durable-core` compiles with no Phoenix dependencies and no storage backend chosen (backends are runtime `Arc<dyn StorageBackend>`).
- Every backend passes the same conformance suite (`cargo test -p phoenix-durable-storage -- conformance` runs it against SurrealDB `mem://` and `surrealkv://`; memory is covered by the core tests).
- Custom envs pass `env::conformance`.
- `HarnessOptions` is the entire surface a host needs:

```rust
pub struct HarnessOptions {
    pub registry: Arc<Registry>,
    pub models: Option<Arc<phoenix_models::ModelRouter>>, // agent feature only
    pub env: Option<Arc<dyn EnvFactory>>,
    pub identity: Option<ClientIdentity>,                 // provider attribution
    pub telemetry: Option<TelemetryHooks>,                // span hooks
    pub on_report: Option<Arc<dyn ReportListener>>,
    pub on_wake: Option<Arc<dyn WakeSink>>,               // host-driven wake mode
    pub settings: DurableSettings,                        // live getters, never stored
    pub read_only: bool,
    pub conversation_created: Option<ConversationCreatedHook>, // (tx, conversation)
}
```

- `DurableSettings` fields mirror Pi's live-settings list: `extensions` (default selection), `stream.timeout_ms`, `retry.max_retries`, `compaction.*`, `progress.*`, `tool_execution: parallel`, `context_retention_ms`, `document_retention_ms`, `after_failed_run`, `steering_mode`, `follow_up_mode`, `restart_limit`. Getters make them **live** (e.g., backed by the Phoenix config watcher) — never stored in the session.

## 24. Plugin format and Phoenix plugin bridge

### 24.1 The bridge

`phoenix-durable-plugin` ships `DurablePlugin: PhoenixPlugin`:

```rust
pub struct DurablePlugin { /* harness handle, config */ }

impl PhoenixPlugin for DurablePlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "phoenix.durable".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            api_version: PLUGIN_API_VERSION,
            dependencies: vec!["phoenix.tools".into()],   // example ordering
            capabilities: vec!["durable.sessions".into(), "durable.watch".into()],
            requested_permissions: BTreeSet::from([
                "services.register".into(), "tools.register".into(),
                "storage.durable".into(), "events.write".into(),
            ]),
        }
    }

    async fn activate(&self, ctx: PluginContext) -> Result<(), String> {
        // 1. Build storage backend from settings ([durable] in phoenix.toml)
        // 2. Harness::open(...); reinstall all stored extension names from
        //    the linked extension catalog (report extension_error for gaps)
        // 3. harness.resume() (or defer to serve.rs after full wiring)
        // 4. Register services:
        ctx.register_service("phoenix.durable.harness", harness_arc)?;
        // 5. Adapter: every DurableTool also surfaces as a PhoenixTool so the
        //    static tool registry, /api/tools and permission plumbing see them:
        for tool in durable_tools { ctx.register_tool(PhoenixToolAdapter(tool))?; }
        // 6. Register prompt sections → phoenix-agent middleware hook (coexistence)
        Ok(())
    }
}
```

The inverse adapter also exists: existing Phoenix plugins' tools can be *imported* into the durable world as `DurableTool`s with `replay: Unsafe` (conservative default) and `callers: ["model"]`, so a `phoenix serve` restart resumes runs that call regular Phoenix tools.

### 24.2 Declarative manifest

For configuration-only durable deployments (no compiled extension), the declarative package format (`phoenix-plugin.json` style, `docs/PLUGIN_REGISTRY.md`) gains a `durable` section:

```json
{
  "id": "acme.nightly-triage",
  "version": "0.1.0",
  "durable": {
    "conversation_template": {
      "agent": { "model": { "provider": "openai", "modelId": "gpt-6-sol" },
                 "instructions": "Triage incidents; open draft PRs for review." },
      "extensions": ["phoenix.webhook_triage"]
    },
    "triggers": [
      { "kind": "automation", "cron": "0 3 * * *",
        "submit": { "type": "input", "content": "Run nightly triage.", "requestId": "nightly:{date}" } }
    ]
  }
}
```

Triggers are registered with `phoenix-automations`; `requestId` templates give cron/webhook submissions idempotency for free (re-firing a webhook with the same event id re-submits the same submission — the dedup key pattern from the research).

### 24.3 TOML activation

```toml
# phoenix.toml
[plugins."phoenix.durable"]
enabled = true
order = 10
grants = ["storage.durable", "events.write", "services.register", "tools.register"]
accessible_services = ["phoenix.models", "phoenix.events", "phoenix.automations"]

[plugins."phoenix.durable".settings]
storage = "surreal"            # surreal (the only persistent backend) | memory (tests only)
path = "data/phoenix-durable"  # surrealkv datastore directory
prefix = "px_"
read_only = false
single_owner_takeover = false

[durable.settings]
restart_limit = 5
after_failed_run = "continue"     # continue | withdraw
steering_mode = "follow_up"       # steer | follow_up | reject
follow_up_mode = "one"            # one | all
tool_execution = "parallel"
stream_timeout_ms = 120_000
retry_max = 3
context_retention_ms = 0
document_retention_ms = 0
progress_partial_interval_ms = 100
progress_output_interval_ms = 100
persist_within_ms = 1000

[durable.compaction]
enabled = true
reserve_tokens = 16384
keep_recent_tokens = 20000
background_tokens = 32768
# model_overrides = [{ provider = "openai", model_id = "gpt-6-sol", model = "gpt-6-mini" }]
```

(`phoenix.test.toml` will carry the test-variant with `storage = "memory"` and a scripted model.)

## 25. HTTP / SSE API surface

New routes registered via `phoenix-api`'s `router_with_extras` (prefix `/api/durable`), matching the existing auth/token model:

| Method & path | Purpose |
|---|---|
| `POST /api/durable/conversations` | Create conversation (ownership, agent template, init docs) → id |
| `GET /api/durable/conversations/{id}` | Committed current view (entries since reset, docs, agent) |
| `POST /api/durable/conversations/{id}/submit` | Submit input/write; body carries optional `requestId` → submission id (+ dedup behavior) |
| `POST /api/durable/conversations/{id}/configure` | Update `px.agent` |
| `POST /api/durable/conversations/{id}/reset` · `/compact` · `/fork` | §18 |
| `POST /api/durable/conversations/{id}/abort` | Abort conversation (`?background=` boundary flag) |
| `GET /api/durable/conversations/{id}/watch` | SSE structural doc view (§19.2) |
| `GET /api/durable/conversations/{id}/events` | SSE `watch_events` stream; `Last-Event-ID` replay via phoenix-events (§19.3) |
| `GET /api/durable/documents/{conversation}/{kind}` | Snapshot one doc |
| `GET /api/durable/submissions/{id}` · `POST …/abort` | Wait-state polling / withdraw |
| `GET /api/durable/task-graph` | Live task graph (owners, statuses, background, owned conversations) |
| `POST /api/durable/tasks/{id}/retry` · `/abort` | Parked-task management |
| `GET /api/durable/usage` | Session-wide token/cost totals |

Read-only viewer deployments (e.g., a separate UI process) connect with `read_only = true` and use only the GET/SSE routes.

## 26. Host integration: `phoenix serve`

`crates/hosts/phoenix-cli/src/serve.rs` additions (after tooling build, before router assembly):

```rust
// 1. Config: if [plugins."phoenix.durable"].enabled → build backend
let durable_cfg: DurableConfig = config.plugin_settings("phoenix.durable")?;
let backend: Arc<dyn StorageBackend> = match durable_cfg.storage {
    StorageKind::Surreal => Arc::new(
        SurrealStorage::open_file(&durable_cfg.path)      // surrealkv datastore directory
            .await?,
    ),
    StorageKind::Memory => Arc::new(MemoryStorage::new()), // tests only
};

// 2. Registry: install all linked durable extensions + imported Phoenix plugin tools
let registry = Arc::new(build_durable_registry(&tooling, &plugins)?);

// 3. Open + resume (non-read-only); re-acquire submissions, re-drive tasks
let harness = Harness::open(backend.clone(), HarnessOptions {
    registry: registry.clone(),
    models: Some(model_router.clone()),
    env: Some(Arc::new(process_env_factory(config))),
    on_report: Some(vitals_report_listener(vitals.clone())),
    settings: durable_cfg.settings(),
    ..HarnessOptions::default()
}).await?;
harness.resume()?;

// 4. Supervised scheduler host — restart with backoff on CloseReason::Failed
spawn_supervised("durable-harness", async move {
    match harness.run_until_closed().await {           // joins task scheduler
        CloseReason::Settled => { /* graceful: nothing to do */ }
        CloseReason::Failed(e) => { /* surface to vitals; supervisor restarts loop */ }
    }
}, shutdown.clone());

// 5. API: router_with_extras(..., extras.durable(durable_api_router(harness.clone())))
```

Startup ordering respects the existing recovery sequence in `serve.rs` (expired-memory pruning, indeterminate tool invocations, in-flight run recovery): the durable harness reopens *its own* storage and resumes *its* tasks; the legacy run-recovery path is untouched. Graceful shutdown: `CancellationToken` → `harness.close(ctx)` (settles in-flight commits, flushes deferred commits, releases the ownership lease) before `axum` shutdown completes.

## 27. Storage schemas

### 27.1 SurrealDB schema (the only schema)

SurrealDB record tables in the harness namespace/database, selected at open. Record IDs are the harness's UUIDv7 strings; SurrealQL escaping follows the `phoenix-storage-surrealdb` engine rules (**never interpolate IDs into query strings — bind them**, since hyphens read as graph arrows).

```sql
-- Applied idempotently on open (schemaless tables; the Rust types are the schema).
DEFINE TABLE durable_meta SCHEMALESS;             -- id `global`: { seq } counter; id `lease`: { owner, expires_at }
DEFINE TABLE durable_conversation SCHEMALESS;     -- { ownership, created_seq, created_at }
DEFINE TABLE durable_entry SCHEMALESS;            -- { seq, idx, conversation_id, kind, payload, created_at }
DEFINE TABLE durable_document SCHEMALESS;         -- { conversation_id, kind, version, history_mode, data }
DEFINE TABLE durable_document_history SCHEMALESS; -- { conversation_id, kind, version, seq, data }  (rewindable docs only)
DEFINE TABLE durable_task SCHEMALESS;             -- { kind, kind_version, conversation_id, owner, status, checkpoint,
                                                  --   run_at, background, abandon_on_restart, restarts,
                                                  --   parked_reason, outcome, trace, updated_seq }
DEFINE TABLE durable_submission SCHEMALESS;       -- { conversation_id, request_id, payload, status, result, trace, created_seq }
DEFINE TABLE durable_memo SCHEMALESS;             -- { task_id, key, value, committed_seq }  — first committed wins
DEFINE TABLE durable_commit_log SCHEMALESS;       -- { seq, batch } — the whole CommitBatch, for tail()/event replay

DEFINE INDEX submission_request ON TABLE durable_submission COLUMNS conversation_id, request_id UNIQUE;
DEFINE INDEX task_due           ON TABLE durable_task        COLUMNS status, run_at;
DEFINE INDEX entry_conv         ON TABLE durable_entry       COLUMNS conversation_id, seq, idx;
```

One commit = **one Surreal transaction** (`db.begin()` → statements → `commit()`), the exact pattern `phoenix-storage-surrealdb` already uses: bump `seq` in `durable_meta:global`, upsert entity rows, append one `durable_commit_log` record, all-or-nothing. A failed statement rolls the whole batch back — the atomicity guarantee behind §8.

Access paths: `load()` folds the entity tables; `tail(since, limit)` reads `durable_commit_log WHERE seq > $since ORDER BY seq ASC LIMIT $limit`; due tasks come from the `task_due` index; the single-owner lease lives in `durable_meta:lease` with a TTL heartbeat (§9.3); submission dedup is enforced by the `UNIQUE` index plus a pre-check for a friendly error. Entry payloads stay JSON (`serde_json`) — debuggability over compactness (open question 2 in §31).

## 28. Testing strategy

1. **Storage conformance suite** (port of `registerStorageConformance`): a `conformance::run(factory: BackendFactory)` covering — commit atomicity (partial batch must never be visible), seq monotonicity, reopen == prior state, submission dedup unique constraint, memo first-wins, rewindable doc history (`snapshot_as_of`), tail pagination, read-only rejections, ownership lease. Run against **memory and SurrealDB** (embedded `mem://` and `surrealkv://` file engines) in CI.
2. **Env conformance suite**: `exec` argv-only (no shell), stream capture, reader bounds, list_files gitignore/truncation, cleanup idempotence, edit/write serialization per env-id+path.
3. **Crash-injection harness**: a `FaultfulStorage` wrapper that panics/cancels *after* N durable commits but *before* phase completion (simulating `kill -9` between commit boundaries); deterministic clock (`DeterministicClock`) drives sleeps; asserts: no lost committed entries, intents/outcomes consistent, replay policy honored (safe ⇒ rerun; unsafe ⇒ `interrupted` result), memos prevent re-approval.
4. **Golden run tests**: scripted model provider (like the research tutorial's test provider — no live model in CI) producing fixed streams; assert the committed run shape from §14 entry-by-entry, including steering (`when_busy` variants), queued writes mid-run, reset-ends-run, compaction-and-retry-once.
5. **Hot-reload tests**: install v1 → start run → install v2 (same name) → running call completes with v1; next run uses v2.
6. **SSE tests**: `Last-Event-ID` resume, >100-batch-behind snapshot fallback, read-only viewer attach.
7. **API tests**: request-id dedup over HTTP (repeat POST returns same submission), abort/withdraw, task retry after parked.
8. **Workspace gate**: `phoenix-arch-tests` rule added — nothing below `phoenix-durable-agent` may depend on `phoenix-api`/`phoenix-cli`.

## 29. Relationship to existing Phoenix crates

| Existing crate | Role in the durable world |
|---|---|
| `phoenix-models` | The provider behind `px.generation`; session identity forwarded for cache affinity; usage capture feeds `px.usage` |
| `phoenix-tools` / `phoenix-plugins` | Spec metadata (`ToolSpec`) reused by `DurableTool` adapters; `PluginHost` activates `phoenix.durable`; Phoenix tools importable as unsafe-replay durable tools |
| `phoenix-agent` | **Coexists.** Interactive/ephemeral turns stay here. Optional bridge: `execute_turn*` can delegate a thread to a durable conversation later (explicit milestone decision) |
| `phoenix-events` | Backs `watch_events` SSE + durable audit of durable commits |
| `phoenix-storage` / `phoenix-storage-surrealdb` | Existing repositories untouched; the durable backend uses the same SurrealDB engine family and engine rules (its own tables), not the repository seams |
| `phoenix-runtime` | `spawn_supervised` hosts the harness loop; `CancellationToken` is the shutdown path |
| `phoenix-sandbox` / `phoenix-execpolicy` / `phoenix-environments` | Compose into `EnvFactory` implementations |
| `phoenix-checkpoint` | Optional git-shadow recipe for rollbackable file state (fork does not roll back files) |
| `phoenix-code-mode` | boa engine powering code mode (§21) |
| `phoenix-automations` / `phoenix-scheduler` / `phoenix-cron` | Trigger durable submissions (declarative `triggers`, §24.2) |
| `phoenix-api` / `phoenix-cli` | Route registration + host wiring (§25–26) |
| `phoenix-vitals` / `phoenix-observability` | Report listener + metrics sink |
| `phoenix-arch-tests` | New dependency-boundary rules (§28.8) |

## 30. Milestones

Each milestone ends with the listed acceptance criteria green in CI. Estimates assume one engineer.

**M0 — Core + memory storage (~2 wk)**
Types (entries, docs, tasks, submissions, memos), `Tx`/`CommitBatch`, `MemoryStorage`, `Registry`, `Clock` (+ deterministic clock), conformance suite skeleton.
✅ Conformance passes on memory; a manual task (test `px.tool`) runs, is "crashed" mid-phase via `FaultfulStorage`, and resumes from checkpoint.

**M1 — SurrealDB backend (~2 wk)**
The SurrealDB backend (`mem://` + `surrealkv://` + `ws://` endpoints), schema application, ownership lease, read-only sessions.
✅ Conformance green on memory + SurrealDB (both embedded engines); kill -9 integration test resumes a `px.tool` from `surrealkv`; second opener refused.

**M2 — Task machinery (~2–3 wk)**
Scheduler, phases, `Sleep`/`Wait`/`Terminal`, ownership graph, bottom-up abort, background tasks, crash-loop parking, reports, `resume()`, `retry_task`/`abort_task`.
✅ Crash-loop parked at `restart_limit`; aborts propagate bottom-up; background task survives parent abort.

**M3 — Agent loop (~3 wk)**
`px.generation`/`px.tool` built-ins, submissions + idempotency, inbox/steering/follow-up/reject, per-conversation `px.agent` resolution, `px.provider` UUIDv7 identity, usage, integration with `phoenix-models` (scripted test provider).
✅ Golden run shape test passes; resubmission with same `request_id` returns existing submission; steering joins at tool-round boundary; restart mid-run resumes and completes without duplicate tool intent.

**M4 — Extensions & tools (~2 wk)**
`define_extension!`/`define_tool!`, hooks (generation/tool), wraps, callers, nested calls with key reattach, deferred tools + `tool_search`, modelTools narrowing, positional `px.system` entries + prompt assembly.
✅ Nested call survives crash and reattaches by key; deferred tool loaded via search survives compaction; hot-replace test green.

**M5 — Compaction, reset, fork, handoff (~2 wk)**
`px.compaction` (manual + auto settings + overflow retry-once), reset semantics, fork + doc fork policies, tool `control` (terminate/handoff).
✅ Overflow triggers compact-and-retry-once with scripted oversized provider response; fork identity is fresh; busy reset settles inputs `unanswered/reset`.

**M6 — Streaming & watchers (~2 wk)**
Deferred/progress commits + coalescer, `watch` structural stream with 10k-op root replacement, `watch_events` over `phoenix-events` + SSE `Last-Event-ID`, read-only viewer.
✅ Progress crash window ≤ `persist_within_ms` (fault-injection); late-joining viewer attaches without replay; >100-batch fallback snapshot.

**M7 — Environments & built-in tools (~2 wk)**
`ExecutionEnv` + `ProcessEnv` + conformance; `read`/`write`/`edit`/`bash` port (argv-only exec, image handling optional behind feature); edit/write serialization; `phoenix-sandbox` composition recipe.
✅ Env conformance green; coding tools round-trip files through env only.

**M8 — Plugin bridge, API, host wiring (~2 wk)**
`DurablePlugin` + manifest + grants; declarative `durable` manifest section + automation triggers; `/api/durable/*` routes + SSE; `serve.rs` wiring + shutdown settle; docs (`PLUGIN_REGISTRY.md` update, crate docs, this file's status flip).
✅ `phoenix serve` with `[plugins."phoenix.durable"]` enabled: create conversation → submit → kill -9 → restart `phoenix serve` → same conversation continues to completion; `/api/durable/*` exercised by API tests; conformance + arch gates green.

## 31. Risks, limitations, and open questions

**Risks / inherent limitations (document, don't hide):**
- **Not exactly-once.** External effects need per-tool strategies (§12). Conservative default (`replay: Unsafe`) everywhere, including imported Phoenix tools.
- **Single-owner storage.** Best-effort locking only; operators must not point two `phoenix serve` instances at one durable store.
- **Checkpoint compatibility.** `kind_version` bumps require migration or abandon-on-incompat (report `migration_failed`). Hot reload is not migration.
- **Backend durability is the engine's.** Embedded `surrealkv` inherits its own crash/power-loss semantics; remote `ws://` deployments inherit the server's. Progress commits are always lossy by design.
- **Interrupted model requests cost money twice** (re-sent after crash) — same as Pi; surfaced via usage + reports.
- **Boa determinism** for code mode: pin sandbox version in the fingerprint; divergence fails closed.
- **Prompt-cache affinity** depends on provider behavior; UUIDv7 identity maximizes but does not guarantee cache hits.

**Open questions (decide during M2/M3):**
1. Do `phoenix-agent` threads get bridged onto durable conversations behind a feature flag (single substrate) or stay parallel (two substrates)? Recommendation: parallel until M8, then a spike.
2. Should the Surreal backend store entry payloads as compact binary (postcard) instead of JSON to cut storage size? (JSON keeps debuggability; decide by benchmark.)
3. Multi-conversation **swarm** mapping: `phoenix-orchestrator` swarm DAG nodes as task-owned durable conversations (natural fit, but new surface) — schedule as a follow-on milestone M9.
4. WebSocket alternative to SSE for `watch`? SSE suffices for v1 (matches existing stack).

## 32. Sources

- [Pi official site — Pi 1.0 / Pi Durable](https://pi.dev)
- [GitHub — earendil-works/pi, `packages/durable` README](https://github.com/earendil-works/pi/blob/main/packages/durable/README.md)
- [Hacker News discussion — "Pi Durable is a library for writing durable agents"](https://news.ycombinator.com/item?id=49925969)
- [StackToHeap — "Pi Durable: A Look at the Future of Agent Harnesses"](https://stacktoheap.com/blog/2026/10/05/pi-durable)
- [Flavio Copes — "Build agents that survive crashes with Pi Durable"](https://flaviocopes.com/pi-durable)
- [Temporal blog — "The immortal life of Pi: Running the Pi coding agent on Temporal"](https://temporal.io/blog/the-immortal-life-of-pi-running-the-pi-coding-agent-on-temporal)
- [Cloudflare Agents docs — Run the Pi Durable harness on Cloudflare](https://developers.cloudflare.com/agents/harnesses/pi)
- [MindStudio — "Pi Durable: What It Is and Why It Matters for Agent Apps"](https://www.mindstudio.ai/blog/pi-durable-long-running-agents)

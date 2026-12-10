# Backend Rust code-optimization audit

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06. **Read-only audit**: no source edited, no `cargo` command run, no tests run.
Tree: `c0227844` plus unrelated uncommitted changes from other sessions
(`Cargo.lock`, `phoenix-storage-live/src/live_hub.rs`,
`phoenix-surreal-engine/src/connection/mod.rs`, and frontend files). None were touched.

Scope: every `crates/**/*.rs` (2,300 files, 32.5 MB), prioritizing `hosts/phoenix-api*`,
`kernel/phoenix-config`, `platform/storage`, `platform/runtime`, `plugins/agents`,
`plugins/models`. This audit is about code-level performance, not duplication; the
duplication register (`docs/consolidation/audits/duplication-reaudit-2026-12-06.md`,
`423783d6`) and the optimization program
(`docs/superpowers/plans/2026-12-06-full-project-optimization-plan.md`, `81859d41`)
were read first so their items are not repeated here.

## Method and caveats

- Class scans with `rg` (multiline where needed), then representative sites were read
  in full. A brace-aware Node scan (kept outside the repo, in `%TEMP%\opencode\codeaudit`)
  stripped comments/strings and `#[cfg(test)]` modules to separate production regions
  from test code for the clone/format/unwrap/blocking counts.
- Totals from that scan (non-test regions): 14,429 `.clone()`, 13,924 `.to_string()`,
  10,005 `format!`, 1,533 `.to_owned()`, 1,087 `.collect::<Vec…>`, 848 `.unwrap()`,
  1,161 `.expect(`, 112 `panic!`, 986 blocking-fs references, 186 `tokio::spawn`,
  78 `unbounded_channel`, 382 std `Mutex`/`RwLock` references, 79 tokio
  `Mutex`/`RwLock`, 99 `.lock()/.read()/.write().unwrap()`.
- Caveat: whole-file test helpers (`*_tests.rs`, `tests/*.rs`) do not sit inside a
  `#[cfg(test)]` module and are still counted; per-file unwrap/expect counts are upper
  bounds. Verified production files are cited individually.
- No benchmark or profiler was run (docs-only instruction), so every cost claim is
  static. Items marked **unverified** need a measurement or a runtime check before a
  change is kept (the plan's measure→optimize→verify rule).
- Severity: **high** = per-step/per-token waste or a real async hazard; **medium** =
  per-request/per-run waste or quadratic work; **low** = per-event/per-call micro-cost
  or compile-time only.

## Summary by class

| Class | Findings | High | Medium | Low | Main measured signal |
|---|---|---|---|---|---|
| 1. Hot-path waste (HP) | 24 | 3 | 12 | 9 | full-request/full-history clones per step and per model call; 3 allocations per SSE line |
| 2. Async faults (AF) | 15 | 2 | 8 | 5 | thread-per-file reads and fs walks inside the agent step loop; per-request HTTP clients |
| 3. Locking/sharing (LK) | 7 | 0 | 3 | 4 | deep `AgentRunner`/`Store` clones per run; one global mutex for all metrics |
| 4. Data structures (DS) | 6 | 0 | 3 | 3 | `HashSet` built but unused; `Vec<Model>` cloned instead of `Arc` |
| 5. Compile-time weight (CG) | 5 | 0 | 4 | 1 | 10,107 `json!` expansions; 972 `#[async_trait]` impls; legacy AI stack pulled in for 4 symbols |
| 6. Dead/panic risk (DE) | 6 | 0 | 4 | 2 | 4 verified production `expect`/lock-unwrap panic sites |
| **Total** | **63** | **5** | **34** | **24** | |

The counts above are finding counts. Raw occurrence counts (clones, formats, …) are in
the Method section and are not themselves findings.

## Top 25 ranked findings

Rank = expected impact × frequency, from static evidence only. Full details and the
remaining 38 findings are in the per-area sections below.

| # | ID | Sev | Site | Finding (why → fix) |
|---|---|---|---|---|
| 1 | HP-01 | H | `plugins/agents/phoenix-agent/src/lib.rs:7315-7418` | Every step rebuilds the whole request: `history.iter().cloned()` (:7407), `tool_specs.clone()` (:7418), `system_text.clone()` (:7406) and a fresh `stable_system_prompt()` (:7318). With ≤500 loaded messages and ≤200 steps this is up to ~100k deep message clones per run. → Build the system prompt/tool list once per run, share via `Arc`, and stop cloning history (move it into the request or let providers take `&[Message]`). Effort L. |
| 2 | AF-01 | H | `plugins/agents/phoenix-agent/src/context_files.rs:271-291` (called from `lib.rs:7318`) | `read_with_timeout` spawns a **new OS thread per context file** and blocks on `mpsc::recv_timeout` inside the async step loop (4 file names per step). → `tokio::fs::read_to_string` + `tokio::time::timeout`, or read once per run. Effort S. |
| 3 | AF-02 | H | `plugins/tools/phoenix-skills/src/lib.rs:121-180`, caller `phoenix-agent/src/lib.rs:7357-7376` | A synchronous `read_dir` tree walk (`walk_dir`, :173/:179) plus `default_skill_dirs` runs on every agent step. → Discover once per run (or cache by directory mtime); if kept per step, `spawn_blocking`. Effort M. |
| 4 | HP-03 | H | `plugins/models/phoenix-models/src/adapters.rs:2052-2137` | SSE/NDJSON readers do 3 allocations per line (`drain(..=nl).collect()`, `trim_end().to_string()`, `trim_start().to_string()`) plus an O(remaining-buffer) memmove per line, for every streamed token. → Drain into one reusable line buffer, slice `&str`, allocate only the yielded payload. Effort M. |
| 5 | HP-02 | H | `phoenix-agent/src/lib.rs:9338` → `kernel/phoenix-core/src/message.rs:148` | `context_fragments` computes history bytes as `message.text().len()`, and `text()` concatenates every text part into a fresh `String` - per message, per step, purely to measure length. → Add `Message::text_len()` (sum part lengths). Effort S. |
| 6 | HP-12 | M | `kernel/phoenix-config/src/lib.rs:4703-4709`; callers `hosts/phoenix-api/src/lib.rs:1845,1986,5700,5886,5906`, `phoenix-models/src/catalog_plugin.rs:53` | `Config::model_catalog()` re-parses the bundled YAML catalog (232 providers) on every call because `phoenix.toml` does not override it. Two unconditional listing calls plus up to three conditional calls on the saved-provider run path. → Parse once into a `OnceLock`/`Arc<Vec<_>>`. Effort S. |
| 7 | HP-13 | M | `kernel/phoenix-config/src/lib.rs:4695-4701`; callers `phoenix-api/src/lib.rs:1991,5697,5883,5900` | `provider_profiles()` rebuilds and clones the whole profile registry per call (one unconditional listing call plus conditional saved-provider calls). → Cache alongside the catalog (same `OnceLock`/generation). Effort S. |
| 8 | HP-05 | M | `plugins/models/phoenix-models/src/capabilities.rs:94`; `kernel/phoenix-core/src/message.rs:183` | Measures size by serializing: every tool schema `to_string()` per request, and every tool-call argument object `to_string()` per message per step. → Cheap recursive size estimators (or cache the schema size on `ToolSpec`). Effort S-M. |
| 9 | HP-04 | M | `plugins/models/phoenix-models/src/adapters.rs:365-390,438` | `with_normalized_tools` clones the entire `ChatRequest` and every `ToolSpec` on every model call; `stream()` owns the request and still clones it. → Consume by value; normalize only tools whose report is not clean. Effort S. |
| 10 | LK-01 | M | `plugins/agents/phoenix-agent/src/lib.rs:367`; `hosts/phoenix-api/src/lib.rs:5581`; `hosts/phoenix-api-parity-rest/src/surfaces.rs:1954,1961`; `hosts/phoenix-api-cognitive/src/cognitive/letta.rs:730` | `AgentRunner` derives `Clone` and is deep-cloned per run (Config, ToolRegistry with all specs, middleware, …); the probe path clones it once per provider. → Hold `Arc<AgentRunner>` and make per-run fields copy-on-write. Effort M. |
| 11 | LK-02 | M | `platform/storage/phoenix-storage-facade/src/runtime.rs:400-...`, `compat/store/mod.rs:217`, `phoenix-agent/src/lib.rs:856-870` | `Store::scoped_to` → `Repositories::scoped_to` rebuilds ~60 repository trait objects per run (each an `Arc` allocation), on every `with_memory_owner`. → Scope lazily or cache scoped bundles by owner. Effort M. |
| 12 | LK-03 | M | `platform/observability/phoenix-observability/src/metrics.rs:19-45` | Every counter/gauge update takes one global `std::Mutex` - on every model request and every emitted event. → Per-name atomics (static registry) or sharded counters. Effort S-M. |
| 13 | AF-04 | M | `hosts/phoenix-api-parity-rest/src/free_router.rs:458`; `surfaces.rs:2191`; `hosts/phoenix-api-parity-peer/src/peer/peer_github.rs:43,169`; `plugins/tools/phoenix-browser/src/session.rs:381`, `setup.rs:84`; `hosts/phoenix-api-parity-completion/src/completion_engine.rs:1550` | A new `reqwest::Client` (new pool + TLS setup) per request/call; no connection reuse. → Share one client in state or a `OnceLock`. Effort S. |
| 14 | AF-05 | M | `hosts/phoenix-api/src/routes/integrations/channels.rs:139-150,239-242,255-256` (same shape in `channels_ext.rs`, unverified lines) | `state.channels.read().await` guard is held across `deliver().await` (network), `resolve_thread().await` and `record_inbound().await`. Writers block for the whole network call. → Clone the manager handle, drop the guard, then await. Effort S. |
| 15 | HP-18 | M | `plugins/tools/phoenix-tools/src/lib.rs:2084-2176`, `tool_search.rs:163-192`; `phoenix-agent/src/lib.rs:7418` | `specs()` clones every spec, `plan()`/`visible_specs()` clone again (2-3 full catalogue copies per turn), then the step loop clones once more per step. → Return `Arc<[ToolSpec]>`/slices and compute once per run. Effort M. |
| 16 | HP-11 | M | `hosts/phoenix-host-composition/src/model_config_plugin.rs:192-212` | `/api/config/models` collects and serializes all 8,875 catalog entries per request even though the snapshot is immutable per generation. → Cache the serialized body keyed by generation (or serve an ETag). Effort S-M. |
| 17 | HP-22 | M | `plugins/agents/phoenix-agent/src/lib.rs:7339-7345` → `3744-3772` | Memory blocks are listed from storage on every step (`service.blocks().list(...).await`) although they change only on writes. → Fetch once per run and invalidate after a block write. Effort S. |
| 18 | HP-19 | M | `plugins/agents/phoenix-agent/src/lib.rs:7106-7155` | Per turn, for every bot × 3 delegation modes: builds 3 large `json!` schemas and clones the full `Bot` (`:7154`). 32 bots ⇒ ~96 schemas + 96 bot clones. → Precompute per bot-list change and share `Arc`. Effort M. |
| 19 | HP-10 | M | `hosts/phoenix-cli/src/server/superagent_intelligence.rs:144-150` | The budget loop serializes the whole accumulated `kept` array on every item ⇒ O(n²) JSON work. → Track serialized size incrementally. Effort S. |
| 20 | AF-03 | M | `hosts/phoenix-api-collaboration/src/collaboration/experts.rs:265` → `311-358` | Async `search_ast` handler walks directories and reads files synchronously (`std::fs::read_to_string`/`read_dir`). → `spawn_blocking`. Effort S. |
| 21 | AF-07 | M | `hosts/phoenix-api-kernel/src/workflow_executor.rs:392-399`; caller `hosts/phoenix-api-execution/src/execution/workflows.rs:1333` | `spawn_advance` is fire-and-forget with no per-run in-flight guard; two mutating requests can advance the same run concurrently and execute the same node twice. → Per-run `Mutex`/`AtomicBool` in-flight set. Effort S-M. |
| 22 | AF-06 | M | `plugins/tools/phoenix-mcp/src/lib.rs:643-648` | `shutdown_all` holds the `clients` mutex while awaiting each client's shutdown; every other registry operation blocks for the whole shutdown. → Drain into a local `Vec`, drop the guard, then shut down. Effort S. |
| 23 | DS-01 | M | `kernel/phoenix-config/src/lib.rs:2130` vs `:2151` | A `model_ids: HashSet` is already built, but the alias-shadow check still scans `self.models` per alias (O(models × aliases)). → `model_ids.contains(alias)`. Effort S. |
| 24 | HP-09 | M | `plugins/models/phoenix-models/src/adapters.rs:1573,1601` | `partial_args` accumulates every `input_json_delta` into a `HashMap<usize,String>` that is never read - dead memory growth proportional to tool arguments. → Delete it. Effort S. |
| 25 | CG-03 | M | `plugins/models/phoenix-models/Cargo.toml:28`; uses at `src/model_catalog/fetch.rs:70`, `src/model_catalog/pinning.rs:106`, `src/model_catalog/transports.rs:238-240` | The full legacy `phoenix-agent-ai` stack (and `phoenix-ai-providers`) is compiled into the current model stack for 4 symbols. → Move those helpers into a small shared crate and drop the dependency. Effort M. |

## Area: agent execution and prompt assembly (`plugins/agents`)

| ID | Sev | Site | Why | Fix | Effort |
|---|---|---|---|---|---|
| HP-01 | H | `phoenix-agent/src/lib.rs:7315-7418` | Whole request rebuilt per step (see top-25). | Hoist prompt/tools; `Arc<[Message]>`. | L |
| HP-02 | H | `phoenix-agent/src/lib.rs:9338` | `Message::text()` allocation for a byte count. | `text_len()`. | S |
| HP-15 | L | `phoenix-agent/src/lib.rs:7554` | `chunk.delta_text.clone()` before `push_str`. | `push_str` then move the string into the event. | S |
| HP-19 | M | `phoenix-agent/src/lib.rs:7106-7155` | Delegation specs/bot clones per turn. | Precompute + `Arc`. | M |
| HP-20 | L | `phoenix-agent/src/lib.rs:7419-7424,7478-7482` | Linear model lookup and tool-name clones per step. | Precompute before the loop. | S |
| HP-22 | M | `phoenix-agent/src/lib.rs:7339-7345,3744-3772` | Memory-block list per step. | Once per run. | S |
| HP-23 | L | `phoenix-agent/src/lib.rs:3465` | `history.to_vec()` before a detached dream task. | Share `Arc<[Message]>`. | S |
| AF-01 | H | `context_files.rs:271-291` via `lib.rs:7318` | Thread per file + blocking recv in async. | Tokio fs + timeout. | S |
| AF-02 | H | `phoenix-skills/src/lib.rs:121-180` via `lib.rs:7357-7376` | fs walk per step. | Once per run / `spawn_blocking`. | M |
| AF-08 | M | `phoenix-api-cognitive/src/cognitive/letta.rs:730-733` | Detached dream task per POST, no admission, full runner clone. | Semaphore + `Arc`. | M |
| AF-12 | M | `phoenix-agent-terminal-ui/src/session_ui/lifecycle.rs:45` (+30 unbounded sites), `interactive/run.rs:127-165` | UI/runtime pipelines have no backpressure. | Bounded channel with drop-oldest for UI events. | M |
| LK-01 | M | `phoenix-agent/src/lib.rs:367` | Deep `AgentRunner` clone per run. | `Arc` + COW fields. | M |
| DE-02 | M | `phoenix-agent/src/lib.rs:5415` | `expect("subagent has a persisted identity")` can panic a run. | Return a typed error. | S |
| DE-03 | M | `phoenix-mcp/src/lib.rs:675-682` | `.lock().unwrap()` in `Drop`; a poisoned lock panics during drop (double-panic → abort). | Poison-tolerant lock, no unwrap in `Drop`. | S |

Positive (verified): the stream loop's `select!` branches (`chunks.next()`, cancellation, fixed deadline) are cancellation-safe; `sample_vitals` correctly uses `spawn_blocking` + `blocking_lock`; subagent batch workers are bounded by `MAX_BATCH_WORKERS`.

## Area: model routing, adapters, catalog (`plugins/models`)

| ID | Sev | Site | Why | Fix | Effort |
|---|---|---|---|---|---|
| HP-03 | H | `phoenix-models/src/adapters.rs:2052-2137` | 3 allocs + O(n) drain per SSE line. | Reusable line buffer + slices. | M |
| HP-04 | M | `adapters.rs:365-390,438` | Whole request/tool clones per call. | By-value, normalize only when needed. | S |
| HP-05 | M | `capabilities.rs:94` | Serialize schema to measure size. | Size estimator/cached size. | S |
| HP-06 | M | `router.rs:558-562,798-802` | `ModelDescriptor` cloned per request. | Borrow; clone only for trace/fallback. | S |
| HP-07 | M | `router.rs:820` | `upstream.clone()` per stream attempt although the value is recreated each loop iteration. | Pass by value. | S |
| HP-08 | L | `metadata.rs:22,168-183`; `registry.rs:190,196` | `table()` Vec + 2 lowercase Strings per lookup, twice per model. | Static slice + `eq_ignore_ascii_case`. | S |
| HP-09 | M | `adapters.rs:1573,1601` | Dead `partial_args` accumulation. | Delete. | S |
| DS-03 | M | `model_catalog/cache.rs:111-133` | `CatalogCache<T>` requires `T: Clone`, so `T=Vec<Model>` is deep-cloned at each get/store. | `T=Arc<Vec<Model>>`. | S |
| HP-24 | L | `model_catalog/cache.rs:111-133`; `chain.rs:149-153,170-211` | Full model-list clone per `get`; runtime catalog file read+parsed per `resolve`. No in-repo production caller verified. | `Arc<T>`; memoize by mtime. | M |
| AF-04 | M | `free_router.rs:458` etc. (see top-25) | Client per request. | Shared client. | S |
| CG-03 | M | `phoenix-models/Cargo.toml:28` | Legacy stack for 4 symbols. | Extract helpers. | M |

Positive (verified): `ModelRouter` state is `Arc`-shared (`providers`, `registry`, `breakers`); retry/backoff is bounded; `stream()` settles the scoped budget on error.

## Area: configuration (`kernel/phoenix-config`)

| ID | Sev | Site | Why | Fix | Effort |
|---|---|---|---|---|---|
| HP-12 | M | `lib.rs:4703-4709` | YAML catalog re-parsed per call. | `OnceLock`. | S |
| HP-13 | M | `lib.rs:4695-4701` | Profile registry rebuilt per call. | Cache. | S |
| HP-21 | L | `lib.rs:1627-1630,1785-1795` | Strict load parses the same TOML twice. | Reuse the parsed table. | S |
| DS-01 | M | `lib.rs:2130,2151` | `HashSet` built, then linear alias scan. | `model_ids.contains`. | S |
| DS-02 | M | `lib.rs:2306` | Linear scan per fallback. | Reuse the id set. | S |
| DS-04 | L | `lib.rs:4758-4795` | `resolve_model_id`/`default_model_id`/`validate_model_id` scan the model Vec per call. | Index map when the table grows. | S |
| LK-06 | L | `model_config/loader.rs:219-234` | Snapshot cache mutex held while cloning `T`. | Store `Arc<T>`, clone after unlock. | S |
| AF-11 | L | `runtime_config/watch.rs:426-433,451` | Drop joins a thread that may be in a 250 ms sleep. | `park_timeout`/condvar or shorter poll on cancel. | S |
| AF-13 | L | `runtime_config/handle.rs:153-183` | Public sync `changed()` busy-polls with `thread::sleep`; only tests call it today (unverified risk if an async caller appears). | `tokio::sync::watch` or condvar. | S |
| DE-04 | M | `runtime_config/watch.rs:514` | `expect("spawn runtime config watcher")` panics when the OS refuses a thread. | Propagate the spawn error. | S |
| DE-05 | L | `lib.rs:3560-3566` | `Box::leak` per distinct provider name. Documented bounded leak. | Revisit if the catalog becomes dynamic. | S |

Positive (verified): the runtime-config coordinator serves `Arc<RuntimeConfig>` snapshots under `RwLock<Arc<_>>` and releases the lock before use (`coordinator.rs:80-107`); the model-config snapshot cache keys on file stamps.

## Area: storage and database (`platform/storage`, `platform/durable`)

| ID | Sev | Site | Why | Fix | Effort |
|---|---|---|---|---|---|
| LK-02 | M | `phoenix-storage-facade/src/runtime.rs:400-...`, `compat/store/mod.rs:217`, `phoenix-agent/src/lib.rs:856-870` | ~60 scoped repo objects rebuilt per scope (on every `with_memory_owner`). | Cache/lazy. | M |
| AF-06 | M | `phoenix-mcp/src/lib.rs:643-648` | Lock across shutdown awaits. | Drain, unlock, shut down. | S |
| AF-14 | L | `phoenix-durable-storage/src/backend.rs:477-493` | Commit lock held across conflict backoff sleeps (serializes all commits). | Release before sleeping, re-acquire. | S-M |
| AF-10 | L | `phoenix-durable-core/src/harness.rs:422-427,1150-1153` | Detached spawns per report and for the flusher/scheduler; failures are only logged. **Unverified** whether reports are frequent. | JoinHandle supervision. | S |
| DS-05 | L | `hosts/phoenix-api-kernel/src/background_jobs.rs:122-126` | `BinaryHeap::retain` over the whole queue on every dispatch wake. | Lazy cancellation check on pop. | S |
| LK-07 | L | `hosts/phoenix-api-parity-rest/src/projects.rs:1671-1699` | ~12 std-Mutex acquisitions inside a single `json!` expression. | One guard per scope. | S |

Positive (verified): repository implementations are query-bound with no N+1 loops found in `phoenix-storage-core-repos` (zero production `unwrap`/`expect` in `repositories/core.rs`); live subscriptions use bounded `mpsc` + `broadcast` with lag handling and a termination signal (`live_hub.rs:154-230`).

## Area: API hosts (`hosts/phoenix-api*`, `hosts/phoenix-web`)

| ID | Sev | Site | Why | Fix | Effort |
|---|---|---|---|---|---|
| HP-11 | M | `phoenix-host-composition/src/model_config_plugin.rs:192-212` | 8,875-entry serialization per request. | Generation-keyed cache. | S-M |
| HP-16 | L | `phoenix-storage-live/src/live_hub.rs:123,131` | `format!(":{expected}")` per matching live event when a project/swarm filter is set. | `strip_suffix`/precomputed suffix. | S |
| AF-03 | M | `experts.rs:265,311-358` | Blocking fs in async handler. | `spawn_blocking`. | S |
| AF-05 | M | `channels.rs:139-150,239-242,255-256` | Read guard across awaits. | Drop guard first. | S |
| AF-07 | M | `workflow_executor.rs:392-399` | Concurrent advance of one run. | In-flight set. | S-M |
| AF-09 | M | `phoenix-cli/src/server/serve.rs:481-492,511-534` | Detached tasks per message; mention path runs LLM calls unbounded. | Bounded queue/semaphore. | M |
| LK-05 | L | `phoenix-api-core/src/core/policy.rs:98-100,384-523` | One global lock serializes policy/approval writes for every owner. | Per-owner lock. | S |
| DS-06 | L | `plugins/models/phoenix-models/src/catalog_plugin.rs:145-149`; `hosts/phoenix-api/src/lib.rs:1845-1851` | Category `HashMap` rebuilt from the catalog on every list request. | Precompute once at state construction. | S |
| DE-01 | M | `phoenix-api/src/lib.rs:315` | Startup `expect` on the capability gate. | Return a startup error. | S |

Positive (verified): `AppState` is `Arc<AppStateFields>` so per-request state clones are one refcount (`phoenix-api-kernel/src/lib.rs:122-131`); static assets use tower-http `ServeDir`/`ServeFile` with correct cache headers (`phoenix-api/src/frontend.rs`); vitals sampling is offloaded.

## Area: runtime, events and observability

| ID | Sev | Site | Why | Fix | Effort |
|---|---|---|---|---|---|
| LK-03 | M | `phoenix-observability/src/metrics.rs:19-45` | Global mutex per metric update; called on every model request (`phoenix-models/src/router.rs:626,665,924`) and every emitted event (`phoenix-observability/src/lib.rs:94`). | Per-name atomics/shards. | S-M |
| LK-04 | L | `phoenix-events/src/streams.rs:31,100-104`; `coalesce.rs:21,71-75` | std Mutex in async-facing event bus (short critical sections). | Keep; benchmark `parking_lot` per plan before changing. | S |
| HP-17 | L | `phoenix-events/src/streams.rs:57-92` | Events are redacted/cloned while the mutex is held. | Copy refs under lock, clone after unlock. | S |
| HP-14 | L | `phoenix-events/src/streams.rs:138-153` | `redact_for_stream` clones every event even when the summary is short. | Clone only when truncation is needed. | S |
| DE-06 | L | `phoenix-events/src/streams.rs:138-153` | Function named "redact" only truncates; no secret redaction. | Rename or actually redact. | S |
| AF-15 | L | `phoenix-security/src/secret_source.rs:355-364` | Per-reference tokio mutex held across `resolve` (single-flight by design; documented). | Keep. | - |

## Area: compile-time and workspace weight

| ID | Sev | Site | Why | Fix | Effort |
|---|---|---|---|---|---|
| CG-01 | M | Whole workspace: 10,107 `json!(` occurrences (top: `phoenix-tools/lib.rs` 297, `apex.rs` 280, `completion.rs` 262, `command_handlers_fleet.rs` 221, `phoenix-agent/lib.rs` 165). Count includes tests. | Each expansion is many trait calls → compile time and binary size. | Structs/constants for the largest repeated schemas. | L |
| CG-02 | M | 972 `#[async_trait]` impls (measured, includes tests). | Each async trait call boxes a future (one heap alloc per call) and prevents inlining. | Native async fn in trait where object safety is not needed; keep boxing for repositories. | L |
| CG-03 | M | `phoenix-models/Cargo.toml:28` | Legacy provider stack compiled for 4 symbols. | Extract helpers. | M |
| CG-04 | M | `phoenix-agent/src/lib.rs` 15,896 lines; `phoenix-tools/src/lib.rs` 10,994; `phoenix-api/src/lib.rs` 10,019; `phoenix-config/src/lib.rs` 8,140; `phoenix-storage-core-repos/.../core.rs` 4,988 | Monoliths increase incremental compile time and churn. | Split by domain (the storage facade already does this with per-domain fragments). | L |
| CG-05 | L | `phoenix-cli/src/server/serve.rs` (9 `config.clone()`), `phoenix-api/src/lib.rs:673` | Whole-config deep clones at composition boundaries. | `Arc<Config>`. | M |

## Additional verified notes

- `phoenix-agent/src/lib.rs` runs `list_messages(thread_id, 500)` at the start of each turn (`:6850`) and again reloads history in other entry points (`:2975,4995,5524,5990,6447`). Necessary for correctness, but combined with HP-01 it means the same history is deep-copied per step. Fix HP-01 first, then re-measure.
- The step loop also does a storage round trip per step for steering input (`take_inbound_session_messages`, `lib.rs:7313` → `2427-2447`). It is indexed and semantically needed; keep it in mind when measuring the per-step I/O budget.
- `phoenix-web/src/http.rs:471-499` correctly releases its cache lock before any await; no guard-across-await found.
- `background_jobs` admission is bounded by a `Semaphore` (`phoenix-api-kernel/src/background_jobs.rs:8-22`).
- The SSE line readers have no cap on `buf` growth (`adapters.rs:2065,2095,2127`); an unterminated line from a provider grows memory unbounded. Add it with the HP-03 fix.
- `phoenix-model-providers/src/providers/api_client.rs:850` builds a client, but it is inside `#[cfg(test)]` - excluded.

## Marked unverified

| Item | Why unverified | How to verify |
|---|---|---|
| HP-24 catalog cache | No production caller found in this workspace | `rg "ModelCatalog::"` in consumers outside the workspace; then measure |
| AF-07 concurrent workflow advance | Needs two concurrent mutating requests | Integration test firing two advances for one run |
| AF-10 harness detached tasks | Frequency unknown | tokio-console task counts |
| AF-13 `VersionReceiver` | Only tests call it today | Re-grep after any new caller |
| LK-01/LK-02 clone cost | Sizes depend on runtime tool/config counts | `samply`/`dhat` on a run; before/after |
| AF-09 mention fan-out | Depends on chat traffic | Bounded-queue load test |
| HP-11 request frequency | Depends on UI polling | Access log / metrics count for `/api/config/models` |
| All cost rankings | No benchmark was run (docs-only) | The criterion benchmarks named in the plan (agent loop, prompt assembly, router, SSE, storage round-trips) |

## Recommended fix order

1. **Cheap, isolated wins (S):** HP-02 (`text_len`), HP-07, HP-04, HP-09, HP-14/15/16, HP-08, DS-01/DS-02, DE-01…DE-04 (replace the verified panics). Each is a small diff with an obvious test.
2. **SSE hot path (M):** HP-03 plus the buffer cap. Benchmark one streamed turn before/after.
3. **Config caches (S):** HP-12/HP-13 via one generation-keyed `OnceLock`; then re-check HP-11 and decide on the generation-keyed model JSON cache.
4. **One per-step rebuild change (L, highest value):** HP-01 + HP-18 + HP-22 + HP-23 + AF-01 + AF-02 together - compute prompt, skills, memory and tool specs once per run, use tokio fs or `spawn_blocking` for the reads that remain, and stop cloning history per step.
5. **Per-run sharing (M):** LK-01, LK-02, AF-08, AF-09, HP-19.
6. **Concurrency correctness:** AF-05, AF-06, AF-07, DS-05, LK-03.
7. **Compile time:** CG-03 first (small, removes a whole legacy graph), then targeted CG-01 reductions; CG-04 opportunistically as files are touched.

Every step keeps the plan's rule: measure with the criterion/profiler harness, keep only changes whose numbers move, and never weaken a test to make it pass.

# Phoenix backend agent startup and runtime performance plan

**Scope:** Phoenix server startup, agent first-response latency, streamed output, sustained request throughput, and backend build iteration. This plan does not change the tray or frontend, disable a feature, or replace Phoenix's external SurrealDB service.

**Evidence date:** 2026-12-19. The intake audit was made against HEAD `b4d73fcf4b6f9b18bb6d1da5b6f6fdd83412a1ce`. The implementation branch `codex/backend-startup-speed` is based on `75b1efc4c66e97e3cec5cf9ac7d90a8297a4acfb` in an isolated worktree; the shared checkout's unrelated edits are preserved. The intake findings below describe the pre-implementation source; the implementation-status section records the current source changes and what still needs verification.

## Goal

Make Phoenix become safely reachable sooner, return the first useful agent output sooner, and sustain more real work without increasing errors, costs, memory growth, duplicate effects, or loss of recovery behavior.

Measure these as separate outcomes:

1. Process launch to the first liveness response.
2. Process launch to readiness and the first accepted API request.
3. Chat request to run admission, first provider token, first client-visible text, and terminal durable result.
4. Tool and memory tasks from admission through verified result.
5. Throughput and tail latency at normal load, configured capacity, and overload.
6. Rust check/build duration. This is developer iteration time and does not prove lower server or agent latency.

Agree on numeric service targets before optimizing. Do not claim a speedup without matched before/after measurements.

## Pre-implementation findings from the intake revision

These findings describe the source before the speed changes listed below. Runtime impact depends on active configuration, database type, plugin set, provider, hardware, and workload. Full server-startup and chat latency have not yet been measured in `PHOENIX_PERFORMANCE_BASELINE.md`.

| Priority | Confirmed source behavior | What it means |
|---|---|---|
| P0 | `serve::run` starts its timer only after CLI parsing, tracing setup, dotenv loading, and `Config::load` in `main.rs` ([main.rs](../../crates/hosts/phoenix-cli/src/main.rs#L73), [serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L383)). | Existing `total_ms` is not process-to-ready time. Add an outer process-start measurement. |
| P0 | Startup binds a TCP listener at `serve.rs:574`, but the API server is not created until `serve.rs:2179`, after migrations/recovery, model and graph construction, plugin/tool composition, API state/router assembly, and worker setup ([serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L544), [serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L1245), [serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L2178)). | Binding the port early does not make `/health` or `/ready` answer early. A supervisor can still see connection failures during the long initialization path. |
| P0 | Repository open runs schema boot. The default migration policy is `auto`; `open_inner` calls `apply_schema_with_policy`, which executes schema DDL, reads migration status, and applies pending migrations sequentially. `validate` and the explicit `phoenix db migrate` path already exist ([connection/mod.rs](../../crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs#L47), [connection/mod.rs](../../crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs#L654), [connection/mod.rs](../../crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs#L1095)). | Database upgrade work can lengthen startup, and every open performs migration preflight. The active process environment must be checked before saying this is the cause on this machine. |
| P0 when using a managed local database | `serve.rs:442` calls synchronous `surreal_sidecar::start`. That path runs `surreal-db.exe --version` synchronously on every managed-sidecar start, then polls a blocking TCP connect and sleeps the thread in a loop with a 30-second deadline ([surreal_sidecar.rs](../../crates/hosts/phoenix-cli/src/server/surreal_sidecar.rs#L104), [surreal_sidecar.rs](../../crates/hosts/phoenix-cli/src/server/surreal_sidecar.rs#L179), [surreal_sidecar.rs](../../crates/hosts/phoenix-cli/src/server/surreal_sidecar.rs#L337)). | This blocks the startup future and can add process launch and polling time. The code returns immediately when an explicit database endpoint is configured, so this finding is conditional. |
| P1 | Runtime configuration boot is awaited after repository open, though its module states that it does not open or touch the database. Four recovery operations are then awaited serially: expired-memory cleanup, indeterminate tool reconciliation, in-flight run recovery, and task-lease recovery ([runtime_config_boot.rs](../../crates/hosts/phoenix-cli/src/server/runtime_config_boot.rs#L23), [serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L481), [serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L544)). | There is one clear independent initialization candidate and several DB round trips on the boot critical path. Preserve recovery ordering until its data dependencies are proven. |
| P1 | Many plugin objects are constructed in `serve.rs` before the plugin host resolves activation; some optional pieces are gated, but others are declared unconditionally. The plugin host does apply activation/grants while registering and starting plugins ([serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L620), [serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L1030), [host composition](../../crates/hosts/phoenix-host-composition/src/lib.rs#L1072)). | A disabled plugin can still pay constructor cost. Measure each expensive constructor and defer only work that the canonical plugin activation policy says is disabled or optional. Preserve defaults and required capabilities. |
| P1 | Several workers are started before the final server call. At least one uses Tokio intervals whose first tick is immediate; other workers may begin DB work as soon as spawned ([serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L1948), [serve.rs](../../crates/hosts/phoenix-cli/src/server/serve.rs#L2009)). | Startup workers can contend for CPU and database capacity while the API is still being assembled. Do not disable them; schedule them after core serving or stagger their initial work when measurement confirms contention. |
| P1 | The agent request path reads history, optionally loads context lineage, runs memory retrieval and cognition context sequentially, loads workspace context, and discovers skills on every model step ([phoenix-agent lib.rs](../../crates/plugins/agents/phoenix-agent/src/lib.rs#L7156), [phoenix-agent lib.rs](../../crates/plugins/agents/phoenix-agent/src/lib.rs#L7252), [phoenix-agent lib.rs](../../crates/plugins/agents/phoenix-agent/src/lib.rs#L7644), [phoenix-agent lib.rs](../../crates/plugins/agents/phoenix-agent/src/lib.rs#L7722)). | Context and filesystem work are candidates for stage timing, independent-read concurrency, and bounded invalidating caches. Do not remove memory, context files, skills, or history to make the path look faster. |
| P1 | Each model step awaits a durable `ModelRequest` event write before calling the provider. On streaming turns, the provider stream is then observed before chunks are forwarded. The extra routing event is written only for fallback or multiple attempts, not the healthy single-attempt path ([phoenix-agent lib.rs](../../crates/plugins/agents/phoenix-agent/src/lib.rs#L7839), [phoenix-agent lib.rs](../../crates/plugins/agents/phoenix-agent/src/lib.rs#L7871), [phoenix-agent lib.rs](../../crates/plugins/agents/phoenix-agent/src/lib.rs#L1695)). | Separate storage wait, provider connection/first-token latency, and fallback/retry latency. Preserve the event/audit contract when changing write timing. |
| P1 | The API coalesces stream text into journal rows and the active observer polls the durable journal every 100 ms. The text batch threshold is 4 KiB and its flush interval is 80 ms ([phoenix-api lib.rs](../../crates/hosts/phoenix-api/src/lib.rs#L6650), [phoenix-api lib.rs](../../crates/hosts/phoenix-api/src/lib.rs#L6672), [phoenix-api lib.rs](../../crates/hosts/phoenix-api/src/lib.rs#L6830)). | Polling can add up to one poll interval after a row is committed and causes repeated database reads during a live stream. The effect is not measured. Retain durable replay while evaluating push notifications to active observers. |
| P2 | Agent admission uses a non-waiting semaphore and rate-limits when all configured permits are occupied. The default config capacity is 128 ([admission.rs](../../crates/plugins/agents/phoenix-agent/src/admission.rs#L29)). | Increasing capacity is not automatically a speedup; it can increase provider throttling, DB contention, CPU/RAM use, and p95 latency. Measure saturation and outcome quality first. |
| Existing good behavior | Provider adapters own a reusable HTTP client, and the stable system prompt is assembled once per run rather than rebuilt for every model step ([api_client.rs](../../crates/plugins/models/phoenix-model-providers/src/providers/api_client.rs#L246), [phoenix-agent lib.rs](../../crates/plugins/agents/phoenix-agent/src/lib.rs#L7643)). | Preserve connection pooling and the per-run prompt template. Avoid adding one client per request or undoing the prompt-template work. |

The `phoenix-api` router builder already logs elapsed time for API routes, memory routes, agent-runner construction, application state, state attachment, and plugin-route assembly ([lib.rs](../../crates/hosts/phoenix-api/src/lib.rs#L335), [lib.rs](../../crates/hosts/phoenix-api/src/lib.rs#L630), [lib.rs](../../crates/hosts/phoenix-api/src/lib.rs#L878)). Include those measurements in the first baseline before adding duplicate instrumentation.

## Implementation status in the current working tree

These source changes are present but still require the verification and runtime measurements listed below. A source change is not a measured speed win by itself.

| Area | Current implementation | Verification still required |
|---|---|---|
| Process and listener startup | The process timer starts before Tokio runtime creation and CLI/config work. The listener starts after bind/config validation; `/api/live` answers during initialization while readiness and business routes return 503 until the full router is published. Startup phase and process-to-router timings are logged. | Exercise a synthetic isolated serve, record cold/warm liveness and readiness, and verify shutdown/failure paths. |
| Supervisor | A 503 response explicitly marked `starting` is represented as `HealthState::Starting`; the supervisor preserves its existing hard startup-progress cap before recovery. | Run health and supervisor regression tests on the integrated revision. |
| Managed SurrealDB sidecar | Process launch/status, file operations, cancellation, and readiness polling use async APIs; finite executable/process-table discovery uses `spawn_blocking`. Successful version checks are cached against canonical executable identity, file metadata, and required version. A live PID marker still fails closed: the marker contains only a PID, so safe adoption needs a validated endpoint and process identity contract. | Run sidecar tests and a managed-sidecar startup/shutdown case with an isolated data directory. Design and verify sidecar adoption metadata before changing the fail-closed behavior. |
| Startup dependency order | Runtime-config boot overlaps repository open. Bundled skills still wait for repositories. Model-router construction remains synchronous and separately phased; graph construction remains after its model and repository inputs. Memory expiry, task-lease recovery, and pending-tool recovery now run concurrently; in-flight-run recovery still follows tool reconciliation. Model-config file discovery runs after the complete router is published, and synchronous file discovery runs on Tokio's blocking pool. | Compile and test the integrated CLI; capture phase timings on an isolated external store. |
| Optional plugin setup | Expensive optional service construction and workers for cognition, Letta, evolution, proactive work, and automations are activation-gated. Lightweight plugin declarations remain available to the canonical host lifecycle and diagnostics. | Verify enabled and disabled profiles, plugin status, routes, workers, and persisted behavior. |
| Agent request path | Immutable boot configuration is shared by `Arc`; per-run overrides use clone-on-write. Independent thread lookup/agent selection, history/lineage reads, and memory/cognition context work run concurrently. Timings cover preparation, retrieval, skills, provider chunks/text, stream observation, tools, and terminal persistence. | Run agent tests, then matched streamed turns through the normal client with an isolated provider and store. |
| Durable stream observation | In-process notifications wake observers after journal commits. The durable journal remains the replay source and the 100 ms poll remains as a recovery path. | Run stream/reconnect/cancellation/database-failure tests and measure first visible text and journal reads. |
| Database startup queries | `migration_status()` shares one database table-catalog read between both ledger checks. The 12 idempotent migration-ledger DDL statements are sent in one query; product migrations and recovery ordering are unchanged. | Run the isolated external SurrealDB migration/status suite and record request counts and elapsed time. |
| Model catalog validation | Repeated provider/model/alias scans were replaced with lookups built once per validation/authority pass. | Two 15-sample comparisons on the same host were inconsistent: the first optimized median was 1.95% lower, while the adjacent optimized median was 6.39% slower. No speed win is claimed; keep this change only as a structural scaling candidate and revisit against a representative catalog workload. |

No production database, live provider, or operator config has been used for these changes. The default migration policy and deployment environment are unchanged; production releases still need the documented explicit migration step and `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` policy.

## Ordered implementation plan

### Phase 0 â€” Establish comparable baselines

1. Use an isolated Phoenix config, an isolated namespace/database on the real external SurrealDB service, and a non-production model/provider. Do not run probes against the operator's live database or infer permission from a recorded endpoint.
2. Capture one complete serve with `RUST_LOG=phoenix=info`. Record every existing `startup_id`, `phase`, `phase_ms`, `total_ms`, and outcome row in `PHOENIX_PERFORMANCE_BASELINE.md`.
3. Add a start timestamp before CLI config loading and record process launch to config loaded, listener accepting, liveness, readiness, and first API request. Keep process start, serve startup, and readiness as distinct metrics.
4. Run separate cold and warm startup samples. Identify whether startup uses an explicit DB endpoint or managed local sidecar, whether the DB ledger is empty/current/pending, enabled plugin set, binary profile, hardware, and process state.
5. Measure matched agent cases: simple streamed chat, chat with retrieval enabled, a read-only tool, and a multi-step tool turn. Record admission wait/rejection, history/context preparation, DB operations, provider connect and time to first token, first client-visible text, each tool, completion, tokens, and cost.
6. Record sample count, p50/p95/p99 where useful, concurrency, dataset size, provider/model, and failures. Set acceptance targets before editing. The baseline file currently contains tray polling and build/check records, but no full server cold/warm or chat first-token latency.

### Phase 1 â€” Make liveness and readiness truthful and early

1. Keep one configured loopback listener. Start a minimal health service as soon as configuration and bind validation succeed.
2. Return liveness while initialization is in progress. Return HTTP 503 from readiness until the database has opened and validated, required recovery has completed, and the core router and required plugin services are ready.
3. During that period, return 503 for business/API routes rather than running against partially initialized state. Preserve existing auth, route, and loopback-only rules.
4. After the complete API router is composed, publish it through a small server-owned dispatcher and atomically transition readiness. Keep optional plugin or scheduler degradation visible in status without making optional work block core readiness.
5. Test slow DB boot, missing DB, migration rejection, plugin failure, cancellation, and successful transition. The supervisor must not restart a healthy process merely because it is not ready yet.

This phase improves health-probe behavior and lets the process stay alive while it initializes. It does not by itself reduce the total time until the agent can accept work; report both results separately.

### Phase 2 â€” Remove blocking work from managed-sidecar startup

1. Replace synchronous process spawn/wait and thread sleep in the async serve path with Tokio process management and cancellation-aware async readiness polling. Apply an explicit deadline and preserve child ownership/reaping and PID-marker rules.
2. Cache the installed sidecar version check by canonical executable identity and file metadata; invalidate on executable replacement. Prefer installer/version metadata where trustworthy. Do not hash a large executable on every startup just to avoid spawning a process.
3. Keep the configured remote-endpoint path free of sidecar discovery and spawn.
4. Do not adopt an existing process solely because its PID marker is live. The current code rejects a live marker. If future ownership design permits reuse, require verified process identity, executable version, data-directory identity, bound endpoint, and a clear shutdown owner before reusing it.
5. Measure executable resolution, version check, child spawn, listen readiness, Surreal connection, and schema open separately.

Tokio's documented process API provides async spawn/status/output operations. Use it for child-process waiting; reserve bounded `spawn_blocking` for finite synchronous operations that cannot be made async. Tokio notes that started `spawn_blocking` tasks cannot be aborted, so a long sidecar wait should not be hidden inside an unbounded blocking task. [Tokio process API](https://docs.rs/tokio/1.54.1/tokio/process/), [spawn_blocking limits](https://docs.rs/tokio/1.54.1/tokio/task/fn.spawn_blocking.html), [Tokio async sleep](https://docs.rs/tokio/1.54.1/tokio/time/fn.sleep.html).

### Phase 3 â€” Move migrations out of normal production boot

1. Use the existing migration runner as the single schema authority. For release deployment, run `phoenix db migrate` as an explicit release step and set `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` for the production serving process.
2. Keep the current first-run behavior: an empty database still bootstraps. A populated database with pending migrations must fail readiness/startup with actionable status rather than serving incompatible schema.
3. Measure fresh empty DB, current populated DB, and populated DB with a pending migration separately. Do not run destructive or upgrade experiments against the live store.
4. Verify checksum drift, migration interruption, restart, and rollback on isolated external SurrealDB. Do not add an embedded database or a second migration tool.

### Phase 4 â€” Shorten the true startup critical path

1. Start runtime-config boot concurrently with repository open: its module documents that it does not open the DB, while current serve code waits for repository open first.
2. Treat database open/migration, skill documents, recovery operations, model-router construction, graph creation, superagent composition, plugin activation, API state/router composition, and required worker setup as separate measured phases.
3. Run recovery queries concurrently or batch them only after checking table and transaction dependencies. Preserve the present recovery semantics for memory expiry, pending tool invocation, in-flight runs, and task leases. Add failure/restart cases for any reordered work.
4. Parallelize only truly independent async work. Use owned task handles and collect both outcomes when cancellation of one branch could leave DB open work running. Do not use `try_join!` as a blanket optimization.
5. Measure synchronous `ModelRouter::build` separately. It constructs provider adapters and verifies capabilities synchronously. If it is materially expensive, choose a bounded CPU/blocking approach only after measurement; `try_join!` does not make synchronous work parallel.
6. Use the existing startup tracker and API construction timers first. Add per-plugin timings only for slow constructors or lifecycle stages found in the baseline.

### Phase 5 â€” Avoid paying for inactive optional plugins and competing startup workers

1. Compare every `serve.rs` plugin declaration with the canonical plugin activation/default policy in host composition.
2. Construct expensive optional services only when the canonical activation policy enables them. Preserve required plugins, defaults, grants, settings, route contributions, health state, service registrations, and error messages.
3. Keep feature behavior inside its existing plugin crate and lifecycle. Do not put plugin business logic or a second registry into the host.
4. Split required worker construction from optional/background worker activation. Start the core server first, then start supervised workers in a bounded order. Where an immediate first tick creates contention, delay or stagger that first run using existing typed policy/configuration and retain cancellation, supervision, retries, and self-recovery.
5. Compare readiness, first request, CPU, memory, and DB load with each enabled/disabled plugin profile; verify that disabled plugins remain unavailable and enabled plugins still work.

### Phase 6 â€” Reduce time from API request to first useful agent output

1. Add bounded, redacted spans around the existing boundaries: request preparation/thread lookup, run admission, history and lineage, compaction, retrieval, cognition, context-file loading, skill scan, model-event persistence, provider connection/first token, stream journal, live observer, each tool, and terminal persistence.
2. Start with `prepare_thread_run`: time its thread read and agent selection. If independent, run them concurrently while retaining authorization, not-found, and failure behavior.
3. In `execute_turn_inner`, assess whether history and lineage reads are independent, and whether memory recall and cognition assembly can run concurrently on the same scoped query. Keep separate timeout and cancellation semantics; verify same text, IDs, ordering, scope, and error fallback.
4. Add bounded caches for skill discovery and context-file reads keyed by workspace/config identity, with reliable change invalidation. Skill discovery currently uses the blocking pool, which protects Tokio scheduling, but it still scans again for each model step. Never serve another workspace's cache or stale user-authored instructions.
5. Measure the awaited `ModelRequest` event write on the provider critical path. Retain durable audit ordering. If the write is material, optimize its DB round trips or batching without allowing an external model/tool effect to precede a required audit record.
6. The healthy single-provider path does not write a degraded-route event. Keep that branch distinction in measurements. For fallback/retry paths, measure provider attempts and the route-event write separately.
7. Keep the reusable provider HTTP client and connection pool. If network/TLS setup dominates first-use latency, test a provider-supported, bounded, non-billable readiness/preconnect path; never issue hidden paid model prompts or block core readiness on optional warmup.
8. Do not parallelize model steps that depend on prior model output. Parallelize tool calls only where tool policy, side-effect classification, approval, idempotency, ordering, and cancellation all permit it.

### Phase 7 â€” Reduce live streaming delay without weakening the durable journal

1. Measure provider first token against first Phoenix event, durable event commit, observer read, and client-visible delta.
2. Prototype a notification path that wakes active stream observers after journal commit, while retaining the durable run-event journal as the replay source after reconnect/restart.
3. Keep event order, run ID, cursor/replay behavior, duplicate suppression, terminal settle behavior, cancellation isolation, and append-conflict retry behavior.
4. Use the existing 100 ms poll as a recovery/fallback path initially; compare DB reads per streamed run, p50/p95 first visible text, and recovery behavior before reducing or removing polling.
5. Verify first token, many small chunks, slow/disconnected client, reconnect from cursor, DB delay/failure, event conflict, cancellation, and terminal completion.

### Phase 8 â€” Tune capacity and database work from real load

1. Record active/available run permits, admission refusals, request rate, active streams, worker queue age, DB round-trip time, provider rate limits, CPU, RSS, and per-run fan-out.
2. Exercise one request, normal concurrency, configured capacity, and overload. Report latency and task-success/error rate at each point.
3. Tune `server.max_in_flight_runs`, tool/subagent concurrency, and scheduler workers only after checking provider quotas and DB connection capacity. Keep bounded backpressure; do not replace fast rejection with an unbounded queue.
4. Use SurrealDB query counts and EXPLAIN plans for context/history/recovery hot paths. Batch repeated reads/writes where they have the same authorization scope and transaction semantics. Keep owner scoping and data shape identical.
5. Update `PHOENIX_PERFORMANCE_BASELINE.md` with query count, latency distribution, dataset, DB version, and workload for every accepted DB optimization.

### Phase 9 â€” Separate Cargo build speed from runtime speed

The current baseline records a 12m06s workspace check and a 4m47s no-default-features CLI check, but no completed fast-profile build timing. Once the shared Cargo slot is idle, capture `cargo check -p phoenix-cli --timings` and `cargo build --profile fast --timings` separately with the required shared target and `-j 1`. Inspect Cargo's timing report and cache hit/miss before changing features, dependencies, or profile settings. A faster build is not evidence of a faster agent.

## Verification and acceptance

- Use isolated test namespaces on a real external SurrealDB service. Never introduce embedded storage or test against the live operator database.
- For behavior changes, add regression cases for normal operation, denial, cancellation, failure, retry, restart, and enabled/disabled plugin behavior as applicable. For user-visible timing, exercise Phoenix through its normal client and verify actual stream events and persisted result.
- Run one Cargo command at a time with the prescribed target and `-j 1`; do not overlap commands with other jobs using `C:\phx-t`.
- Run the affected crate checks and isolated tests first, then the root AGENTS.md compiler/Clippy/rustdoc matrix and the `phoenix-cli --no-default-features` check. Report each exact command, features, exit code, and selected test count.
- Run the same baseline workload before and after on the same host, binary profile, DB class/data, plugin configuration, provider/model, concurrency, and sampling method. Compare p50 and tail latency plus failures, cost, memory, DB work, and capability parity.
- A change is accepted as a speed improvement only when its before/after measurement exceeds baseline noise and all required behavior/recovery checks pass. Otherwise record it as neutral, harmful, or still unmeasured.

## Immediate next actions

1. Finish the current serialized Rust gates and affected regression tests on the integrated source revision; record exact commands, exits, and test counts.
2. Use a synthetic isolated config and isolated external SurrealDB namespace to capture cold/warm `RUST_LOG=phoenix=info` phases, liveness, and readiness. Do not inspect or use operator config or the live store.
3. Run matched streamed chat, retrieval, and tool cases through Phoenix's normal client with an isolated provider. Record first provider text, first client-visible text, terminal result, DB reads, and failures.
4. Repeat the model catalog benchmark when the host is idle. Keep the change unclaimed as a speedup unless the before/after difference exceeds measurement noise.
5. Verify the packaged production migration step and environment policy; do not change first-run bootstrap or migration defaults without release-path evidence.
6. Capture Cargo timings separately after the runtime checks. Do not infer runtime speed from a faster build.

Until those runs exist, the source changes are implementation candidates, not a measured speedup for the operator's active configuration.

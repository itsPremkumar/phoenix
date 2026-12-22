> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

## B6. SurrealDB: schema, query, and persistence optimization

### B6.1 Version and connection discipline

- Confirm the exact SurrealDB server and Rust SDK major/minor versions from the
  repository lockfile, deployment configuration, and runtime version
  endpoint/CLI.
- Use documentation for that exact version. Do not mix 2.x, 3.x, and 4.x syntax
  or SDK APIs.
- Keep one managed connection/client layer per application process and reuse it
  according to the SDK's documented concurrency/session semantics.
- Do not create a new connection for every query/request.
- Keep session/namespace/database selection explicit, especially for
  multi-tenant contexts. Never mutate shared session state in a way that leaks
  tenant/auth context across concurrent requests.
- Use typed Rust response models where practical and validate data at
  boundaries. Treat flexible database values as untrusted data.

### B6.2 Query design

- Use bound parameters for values. Never interpolate user input, model output,
  or plugin payload into SurrealQL strings.
- Prefer explicit field projections over `SELECT *` in hot paths or large
  records.
- Use `SELECT VALUE` when only values are needed and the SDK/result contract
  supports it.
- Apply filters and limits as early as correctness allows.
- Use keyset/cursor pagination for large or frequently changing datasets where
  appropriate; avoid unbounded offset scans.
- Avoid N+1 query patterns. Batch related reads/writes when the transaction and
  consistency semantics permit it.
- Select only fields needed by the caller; avoid repeatedly transferring large
  conversation bodies, embeddings, tool output, or nested arrays.
- Use transactions for invariants that span multiple statements. Keep
  transactions short; do not wait for model inference, plugin execution, or
  network calls inside a transaction.
- Make writes idempotent where retry after timeout is possible.
- Stream large result sets when appropriate and apply backpressure.
- Use live queries only when the feature needs push updates; unsubscribe on
  lifecycle end and bound downstream fan-out.

### B6.3 Indexing and query-plan verification

- Design indexes from observed query predicates, sort order, uniqueness
  requirements, and data cardinality.
- Avoid indexing every field. Each index adds storage and write/update cost.
- For every important or slow query, inspect the query plan with the
  version-appropriate `EXPLAIN` and, where available, `ANALYZE` tooling.
- Verify that the intended index or record range is used and that rows scanned,
  rows returned, and execution time are appropriate.
- Re-run plans after schema/index changes and with representative data
  sizes/distributions.
- Do not build brittle automation that parses an undocumented or
  version-unstable EXPLAIN output shape.
- Avoid broad scans, unbounded graph traversals, large wildcard projections,
  repeated sorts, and vector searches without a justified filter/limit/index
  strategy.
- Benchmark index changes on realistic write/read workloads; a faster read
  query can make the overall agent workload slower if writes become expensive.

### B6.4 Schema and data lifecycle

- Prefer explicit schema/type constraints for stable core entities; use flexible
  records only where extension data genuinely requires it.
- Define invariants close to the data owner and reinforce security-sensitive
  rules in backend authorization.
- Version schema migrations and test fresh install, upgrade from previous
  supported versions, and recovery from partial migration.
- Treat AI-generated memory, tool outputs, event content, and imported plugin
  data as untrusted content. Validate size, encoding, ownership, timestamps, and
  references.
- Use retention/compaction policies for logs, traces, event histories, agent
  scratch state, and large artifacts.
- Separate hot operational data from large immutable artifacts or blobs when
  storage/workload measurements justify it.
- Avoid storing the same authoritative fact in multiple tables without a clear
  consistency strategy.
- Define deletion, export, backup, restore, and plugin-uninstall behavior
  before relying on data.

## B7. Performance engineering: measure, optimize, prevent regressions

### B7.1 Required measurement loop

For every performance task:

1. Define the user-visible symptom and workload.
2. Capture a baseline on a known environment and dataset.
3. Profile to locate the actual bottleneck.
4. State a hypothesis and predicted metric change.
5. Make the smallest coherent change.
6. Re-run correctness and performance tests.
7. Compare before/after with noise and variance considered.
8. Keep the change only if it improves the target without unacceptable
   regressions elsewhere.
9. Record the measurement and any remaining bottleneck.

### B7.2 Required metrics by layer

**System/runtime:** process CPU, peak RSS, memory growth over long runs,
startup time, task count, thread count, queue depth, context switching where
available.

**Rust:** hot functions, allocation count/bytes where available, lock
contention, async task latency, blocking time, binary size, compile time,
dependency build time.

**Database:** query latency, rows scanned/returned, query count per operation,
index usage, transaction duration, write amplification, live-query fan-out.

**AI agent runtime:** planning latency, time-to-first-token, model/provider
latency, tool-call latency, orchestration overhead, retry rate, queue wait,
concurrency saturation, cancellation completion time, token/request cost where
available.

**Frontend:** initial JS/CSS bundle, lazy chunk size, route load,
interaction-to-next-paint/responsiveness, render duration, long tasks, memory
retained by long sessions, network waterfall.

### B7.3 Rust profiling and benchmarks

Choose tools according to the real target and OS. Common options include:

- Criterion.rs for statistically informed microbenchmarks.
- `cargo flamegraph` or `samply` for CPU profiling and hot-stack analysis.
- `cargo llvm-cov` for coverage.
- `cargo nextest` for test execution, timeouts, retries, and stress workflows
  where appropriate.
- Heap/allocation profilers supported by the current OS/toolchain for memory
  investigation.
- `cargo bloat`/LLVM size tools for binary-size analysis when binary size is a
  measured concern.

Do not blindly install every tool. Verify the current maintenance status,
platform support, and compatibility before adoption.

### B7.4 Runtime performance patterns

- Reuse HTTP clients, database clients, TLS sessions, and provider connections
  when the library documents safe reuse.
- Apply bounded concurrency per provider and per resource class.
- Use request coalescing only when semantics permit it; prevent one user's
  authorization context from leaking into another request's cache.
- Cache deterministic or expensive results with explicit key, TTL,
  invalidation, memory cap, and tenant/permission scoping.
- Batch small operations when batching reduces real overhead without harming
  latency or cancellation.
- Stream model output and large events where appropriate; avoid unnecessary
  intermediate copies.
- Avoid polling loops when notifications/events are available.
- Use adaptive scheduling only when measurements and fairness rules justify it.
  Always preserve user-visible cancellation and priority.
- Apply admission control before queues and memory are exhausted.

### B7.5 Compile-time and build performance

Compile time is important, but it is not a reason to weaken correctness.

- Keep Cargo workspace boundaries meaningful; avoid splitting one cohesive
  feature into many tiny crates.
- Centralize shared dependency versions through workspace dependencies where
  appropriate.
- Keep feature flags minimal and explicit. Avoid enabling heavyweight default
  features that are unused.
- Avoid duplicate major/minor versions of the same dependency where practical;
  investigate before forcing overrides.
- Keep procedural macros and build scripts minimal; avoid network access and
  expensive code generation during every build.
- Prefer incremental builds for development; use locked reproducible builds in
  CI/release.
- Consider `sccache` where supported to reuse compilation artifacts.
- Do not repeatedly delete the entire Cargo target directory as routine
  cleanup. Inspect disk usage and remove only stale/unneeded artifacts
  deliberately.
- Use `cargo check` during fast edit loops and full Clippy/tests/build before
  completion.
- Benchmark profile changes. Higher optimization, full LTO, one codegen unit,
  debug symbols, and stripping trade runtime speed, build time, memory,
  debuggability, and binary size. Do not adopt them blindly.
- Keep debug/test behavior safe and diagnostic. Do not use `panic = "abort"`,
  disabled overflow checks, compiler `--cap-lints`, or custom rustc flags as a
  shortcut for passing tests or hiding faults.
- Preserve Cargo.lock for applications and reproducible CI/release builds.

### B7.6 Benchmark hygiene

A benchmark that cannot be trusted is worse than no benchmark: it drives architecture decisions from noise.

- Warm up before measuring; measure in a fixed, documented environment (same machine, power mode, background load, dataset, seed, build profile, toolchain).
- Run enough repetitions and report distributions (median, p50/p95/p99, spread) - never best-of-one.
- Compare distributions, not single runs. Only claim an improvement that exceeds the noise floor; state variance.
- Use statistically informed tools (Criterion for Rust microbenchmarks) and keep the harness versioned.
- Keep microbenchmarks (function-level) separate from end-to-end workloads (user-visible). Optimizing a microbenchmark that does not move the end-to-end metric is not an optimization.
- Treat benchmarks as tests: committed workloads, environment-aware regression thresholds, results recorded with the change.
- Never benchmark a debug build and present it as production performance; never compare numbers from different machines/runs without saying so.

### B7.7 Optimization order and anti-patterns

Fix in this order; do not micro-tune before the earlier levels are addressed:

1. Correctness (a fast wrong answer is worthless).
2. Algorithm and complexity (O(n²) → O(n log n), avoid repeated scans).
3. Data structures and layout (right collection, indexes, normalization).
4. I/O and round trips (batch, cache where safe, reduce network/DB calls).
5. Concurrency and parallelism (bounded, structured, cancellation-aware).
6. Allocations and copies (reuse buffers, borrow instead of clone where measured).
7. Caching (only with explicit key, TTL, invalidation, memory cap, tenant scoping).
8. Micro-tuning and build profile (LTO, codegen units) last, with measurements.

Anti-patterns that invalidate "optimization" claims:

- Optimizing a cold path while p95/p99 of the hot path regresses.
- Caching without invalidation or tenant/permission scoping (a correctness bug disguised as speed).
- Premature memoization and `useMemo`/`memo` decoration without profiling.
- Raising concurrency or spawning tasks to "make it faster" while hiding overload.
- Holding locks across I/O or `.await`.
- N+1 queries, repeated serialization between layers, cloning large payloads.
- Polling where events exist; busy loops.
- Ignoring tail latency and queueing: as utilization approaches saturation, latency explodes nonlinearly.
- Optimizing the benchmark instead of the workload.

### B7.8 Workload and scenario matrix

Optimize across scenarios, not one lucky case. For each scenario define workload, baseline, budget/SLO, acceptance, and evidence:

- **Cold start / first request** (process startup, connection setup, bundle load).
- **Steady state** (throughput, p50/p95/p99, error rate).
- **Burst / overload** (admission control, backpressure, bounded queues, graceful rejection).
- **Long session / soak** (memory growth, handles, tasks, reconnects).
- **Large data** (pagination, streaming, projections, big conversations/histories).
- **Many concurrent users/tasks** (fairness, isolation, provider rate limits).
- **Degraded dependencies** (provider slow/down, DB reconnect, plugin timeout - circuit breaker + fallback).
- **Constrained hardware** (low-RAM device, low disk, slow CPU).
- **High-latency network.**
- **Database with representative size and distribution** (not an empty test DB).
- **Frontend extremes** (desktop/mobile, slow device, throttled network, large history, long streaming session).
- **Recovery** (restart, reconnect, resume after failure).

A change that helps one scenario and harms another is a trade-off that must be stated, measured, and accepted explicitly.

### B7.9 Ratchet gates and regression thresholds

Ratchets only tighten; they never loosen to accommodate a regression.

- Bundle budget fails on more than 1 KiB of growth. `check:bundle --write` is allowed only for a reviewed, justified baseline change - never to hide a regression.
- A lint rule flips from warn to error only when findings are zero - never by suppression.
- Fail CI on a >10% p99 regression after re-measurement; a >10% p95 or memory regression is a mandatory review trigger.
- Define thresholds *before* running the comparison, and record noise/variance so a change is only claimed when it exceeds the noise floor.
- Re-measure with the current toolchain and minifier after any tooling upgrade; stale budget numbers are not gates.

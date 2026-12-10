# Phoenix Full-Project Optimization Plan

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: adopted · Created: 2026-12-06 · Owner: engineering

This is the consolidated optimization program for the Phoenix AI agent platform. It merges the
external Rust-optimization playbook with this project's measured evidence, correcting the
platform-specific items (Windows, ~6 GB RAM, external SurrealDB, plugin-first architecture).
Nothing here removes a feature; every claim waits for its command evidence.

## Principles

1. Measure -> identify -> optimize -> benchmark -> verify. Keep a change only if the number moves.
2. One lever at a time; manifest edits only, never hand-edited lockfiles.
3. Gates before claims: no "improved" without a before/after command result.
4. Adapters before deletion; stable plugin IDs, routes, tools and model/provider IDs.
5. External SurrealDB only; append-only migrations; never edit `phoenix.toml`, `.env`,
   `operator.toml` from tooling.

## Baseline facts (measured 2026-12-05/06)

- Windows, ~5.9 GiB RAM, so Cargo runs at `-j 1`; target dir `C:\phx-t` is kept warm.
- Linker: `rust-lld` (already the fastest Windows option).
- Dependency graph carried three crypto stacks (`aws-lc-sys` 0.47, `ring` 0.17,
  `openssl-sys` 0.9), duplicate majors (`reqwest` 0.12+0.13, `image` 0.24+0.25,
  `lopdf` 0.42+0.45, `windows` 0.57+0.62), five tree-sitter grammars, `boa_engine`,
  `rust_xlsxwriter`.
- Upstream pins keep `aws-lc-rs` (surrealdb 4.0.1, rmcp 3.9.0) and `lopdf` 0.42
  (pdf-extract) in the graph; documented, not forced.
- Store: single external SurrealDB; recurring registration-conflict noise under
  concurrent test load, mitigated by an isolated test store.
- Startup cost is real: router build 48-64 s under load vs 7 s baseline.

## Tooling matrix

| Tool | Verdict | Use |
|---|---|---|
| `cargo build --timings`, `cargo tree -d/-i/-e features` | Adopt | Cost and graph truth |
| `sccache` | Adopt (opt-in) | Installed; `Enable-Sccache.ps1`; caveat: long command lines |
| `cargo-nextest` | Adopt | Test execution; `Enable-Nextest.ps1` |
| Cranelift (`rustc_codegen_cranelift`) | Conditional (nightly) | Dev/test only via `Enable-Cranelift.ps1`; releases stay LLVM |
| `rust-lld` | Keep | Already optimal on Windows |
| `mold` / `wild` | Reject | Linux-only |
| `cargo-machete`, `cargo-udeps`, `cargo-shear` | Adopt | Unused dependency detection |
| `cargo-audit`, `cargo-deny` | Adopt | Security and license policy |
| `cargo-clippy`, `rustfmt`, `cargo-check` | Essential | Existing gates |
| `criterion` | Adopt | Hot-path benchmarks |
| `samply`, `cargo flamegraph` | Adopt (Windows subset) | CPU profiling; prefer samply (ETW) |
| `tokio-console` | Adopt | Async stalls/timeouts; requires `--cfg tokio_unstable` |
| `dhat` | Conditional | Heap profiling |
| `heaptrack`, `iai-callgrind`, `perf` flamegraphs | Reject on Windows | Linux-only |
| `cargo-bloat`, `cargo-llvm-lines` | Adopt | Binary size and monomorphization hotspots |
| `cargo-pgo`, `cargo-wizard` | Conditional | Only after the basics are measured |
| `cargo-semver-checks` | Conditional | Library surfaces only |

## Area 1: Code quality and architecture

- `cargo clippy --workspace --all-targets -- -D warnings`; fix or explicitly allow with a reason.
- Continue the duplication program: the 2026-12-06 re-audit (`423783d6`) lists the top remaining
  clusters. Highest: `apply_goal_plan`/`generate_goal_plan` between `phoenix-api` and
  `phoenix-api-kernel` (DUP-29), then provider stream adapters (DUP-17), storage constructor
  boilerplate (N-03).
- Rule: divergent copies are documented, never merged blindly (the DTO reconciliation in
  `a1bbf148` left three genuinely divergent shapes for real consumers).

## Area 2: Runtime performance

1. Write `criterion` benchmarks for: agent run loop, prompt assembly, model router, SSE
   streaming, storage round-trips.
2. Profile a real run with `samply`; profile async stalls with `tokio-console`.
3. Fix only the measured top-3 per iteration. Known applied fixes: bounded live-select open,
   bounded health-signal status, termination propagation in storage-live, Arc snapshots for
   runtime config, pricing parse cache.

## Area 3: Memory and CPU

- Prefer `&str`/`Cow`, avoid clones across hot paths; `Arc` for shared snapshots (done for
  RuntimeConfig).
- Benchmark any allocator change (`mimalloc`, `tikv-jemallocator`) before adding.
- Do not add `smallvec`/`ahash`/`parking_lot` without a benchmark showing a win.
- Bound queues and concurrent agent execution; a loaded host must degrade, not OOM.

## Area 4: Async and concurrency

- Never hold a mutex guard across `.await`.
- `spawn_blocking` for blocking work; bounded channels; timeouts on every request-path await.
- Reuse HTTP clients; backpressure on model API calls.
- Keep `tokio` features minimal (trim to actually-used subsystems).
- Known hang classes fixed/being fixed: watcher forwarder silent death, unbounded `.live()`,
  unbounded goal-engine status in the ready middleware.

## Area 5: Compilation and build speed

Applied/in flight (see `2026-12-06-compile-time-optimization.md`, `01f99e66`):
- ring-only TLS where upstream allows; native-tls/OpenSSL removal; duplicate-major unification
  (`image` done; `reqwest`/`lopdf` blocked by third-party pins).
- Feature gates: `xlsx`, per-language tree-sitter, pdf.
- Test profile `debug = 0, opt-level = 0`; deps `opt-level = 0`.
- `MODEL_COUNT`/`PROVIDER_COUNT` no longer emitted into Rust (no consumers).
- sccache, nextest and cranelift scripts under `powershell/build/`.

## Area 6: Database and storage

- Index audit: `EXPLAIN` each repository query; add schema indexes only where scans are proven
  (append-only migration).
- Transaction per logical unit (the runtime-config repository already does version-check +
  write + audit in one retried transaction).
- Pool size, query timeout, slow-query threshold (`PHOENIX_SLOW_QUERY_MS`) as runtime config.
- Review every LIVE SELECT for a real consumer; watcher termination now propagates.
- Verify a logical backup/restore on the live endpoint before calling durability done.

## Area 7: Security and dependency policy

- `cargo audit` + `cargo deny check` in the gate.
- Secrets: typed `Secret` boundary (done), redaction on read and write, admin API audit rows.
- API authentication must be enabled before any non-loopback exposure (pending).

## Area 8: Testing, profiling and continuous verification

Pipeline (Windows-valid subset):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --all-targets -j 1
cargo nextest run --workspace --no-fail-fast
cargo audit
cargo deny check
cargo machete
# benchmarks: cargo bench (criterion)
# release proof: cargo build --workspace --release -j 1
```

Frontend gate: `bun run typecheck` plus `node --test tests/unit/*.test.mjs`.
The repo's existing gates (Parse-All, QA ledgers, `model-config check`) remain part of the pipeline.

## Release profile (corrected)

```toml
[profile.release]
codegen-units = 1
lto = "thin"          # decide thin vs fat with --timings
strip = "symbols"
# keep panic = "unwind": CatchPanicLayer depends on per-request unwinding
```

`panic = "abort"` is rejected for this server: it would turn one handler panic into a
process-wide kill.

## Roadmap with gates

| Step | Work | Gate |
|---|---|---|
| 1 | Cargo queue reports green on the ~25 wip commits | every queued command passes |
| 2 | Apply remaining manifest slimming | `cargo tree` evidence + TLS/store smoke test |
| 3 | Enable sccache/nextest (cranelift optional) | timings before/after |
| 4 | `udeps`/`machete`/`deny`/`audit` cleanup | workspace builds |
| 5 | Clippy clean | `-D warnings` |
| 6 | Rebuild + deploy + live matrix | 8 scenarios |
| 7 | Benchmarks + profile + tokio-console | top-3 hotspots fixed with numbers |
| 8 | DB index audit + backup/restore proof | EXPLAIN + verified restore |
| 9 | Release profile + `cargo bloat` | binary delta recorded |

## Risks and rollback

- Dependency changes: pin back the old feature lines; `cargo tree` proves the graph.
- Feature gates: default feature lists preserve desktop behavior; the server profile is opt-in.
- Profiling tools: none installed into the shipped binary.
- Each phase is independently revertible; runtime configuration writes live in a separate
  store the previous binary ignores.

## Definition of done

1. The verification pipeline is green and reproducible.
2. `cargo tree -d` shows no avoidable duplicate; `aws-lc-sys`/`openssl-sys` removed where upstream allows.
3. Timed dev and release builds recorded before/after.
4. The live verification matrix passes on the deployed binary.
5. Benchmarks show the measured improvements; profiler reports are archived.
6. Backup/restore verified; API auth enabled.

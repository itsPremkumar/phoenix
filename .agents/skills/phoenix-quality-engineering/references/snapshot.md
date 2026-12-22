> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

## G12. Verified architecture, toolchain, and command facts

### G12.1 Runtime and host topology

- `phoenix-cli` is the composition root (`crates/hosts/phoenix-cli/src/server/serve.rs`).
- `phoenix-api` is itself a plugin: id `phoenix.api.core`, service `phoenix.api.transport`, capabilities `api.http/api.sse/api.routes/api.plugins`, permissions `transport.http` and `routes.register` (`crates/hosts/phoenix-api/src/plugin.rs`). Route families are split into ~20 satellite crates re-exported by `routes/mod.rs`.
- **Auth boundary trap:** plugin route contributions are mounted through `Extras` *before* `router_with_extras` applies auth middleware. Merging routes onto the finished router bypasses authentication. A required plugin route failure aborts boot; an optional failure marks the plugin `Failed`.
- **Startup contract:** bind the socket first, serve `/api/live` 200 immediately, and return readiness/API 503 until the composed router is published.
- **Origin gate:** capability × origin (`loop_run|product|automation`) matrix; an unspecified requirement defaults to `Forbidden` (fail closed).
- **Agent runtime controls:** admission semaphore from `server.max_in_flight_runs` (cap 4096; denial = `RateLimited`, provider `gateway_run_capacity_exhausted`), run leases (300 s TTL, 60 s renew), `BudgetTracker` cost reservations (capped execution refuses without verified pricing or `cost:free`), and `AgentLoop` with `execute_turn`/`execute_turn_stream`/`request_run_cancellation`.
- **Model routing:** capability enforcement, per-provider circuit breakers with retry/backoff, fallback only when `fallback_mode == Configured`, and `RouterTrace` recording attempts.
- **Kernel crate roles:** `phoenix-core` (domain types: `PhoenixError`, `ErrorClass`, `Budget`, `PhoenixEvent`, `ToolSpec`, `RiskLevel`, `ProcessSandboxMode`), `phoenix-plugin-sdk` (stable contract, `PLUGIN_API_VERSION = 1`), `phoenix-plugins` (registry/reload/host), `phoenix-events`, `phoenix-config`, `phoenix-contracts`.

### G12.2 Storage and data ownership

- `phoenix-surreal-engine` owns the client/connection: `protocol-ws` only, no `Memory` endpoint variant (`compile_fail` doc), `reject_local_client` refuses datastore paths. Defaults: namespace/database `phoenix`, query timeout 30 s, slow query 1 s, WebSocket max 64 MiB.
- `phoenix-storage-schema` owns all DDL: `migrations/*.surql` embedded with `include_str!`, SHA-256 per file recorded in `schema_version`, and `verify_applied_migrations` fails closed on drift. Re-baseline only with explicit `PHOENIX_MIGRATION_REBASELINE=1`.
- `phoenix-storage-contracts` owns repository traits; `phoenix-storage-facade` composes `SurrealRepositories`; `phoenix-storage-surrealdb` is the single provider.
- Durable execution (`phoenix-durable-*`) is a separate persistence layer over SurrealDB (commit log, sequence, ownership leases, first-wins memos, rewindable docs) with deterministic `Clock`/`EnvFactory` injection and a backend conformance suite.

### G12.3 Security boundaries

- `Secret` resolves `env:`/`file:` references and serializes as `***`.
- `PathJail` is capability-based (`cap-std`): rejects escapes, sensitive extensions (`.pem/.key/.p12/.pfx`), and hard links.
- `EgressPolicy` denies private networks/localhost by default; allow/deny host lists are explicit.
- `phoenix-sandbox` detects OS sandbox backends; `phoenix-sandbox-proxy` is an allow/deny-host HTTP/SOCKS5 proxy.
- Browser auth is session cookies plus Origin verification (the CSRF header is not the real defense); `VITE_*` variables can never hold an API token (the build throws).

### G12.4 Plugin system

- In-process plugins are trusted (no sandbox). External plugins are stdio subprocesses: JSON-line protocol v1, 60 s call timeout, 1 MiB frames, 256 tools, 64 KiB tool output, redacted stderr, process-tree containment, SHA-256 catalog pins.
- Enforced permissions: `services.register`, `tools.register`, `routes.register`, `tasks.spawn` (+ `accessible_services`). Other permission strings are declarative - never infer enforcement from a name.
- Plugin route namespaces must be `/api/plugins/<plugin-id>/`.
- Two error shapes coexist: `{"error": ...}` (handlers) and `{"detail": ...}` (main API).
- `RouteAssemblyReport` tracks route collisions; readiness degrades when collisions are unknown. Test-harness routes never count as production collisions.
- No hot reload (`PluginReloader` is unwired).
- Removed plugin surfaces need a `docs/PLUGIN_MIGRATIONS.md` row; `qa-plugin-reachability.ps1` rejects plugins with zero reachable consumers.

### G12.5 Test-layer reality and harnesses

- Only inline `#[cfg(test)]` and declared `[[test]]` targets run. `tests/integration/**`, `tests/crates/**`, `tests/cfg/**`, and `tests/test-named-files/**` are extracted mirrors/archives and are NOT Cargo targets (~185 files, including storage DB and TUI tests). Verify a test is wired to a target before trusting it.
- Integration test sources live at repo root `tests/{crates,integration}/<crate>/` and are declared as `[[test]] path = ...`. Shared helpers use `include!` rather than `mod support` because `-D warnings` escalates `dead_code`.
- **Isolated DB harness:** `powershell/tests/Run-IsolatedDbTests.ps1` starts a second SurrealDB on `127.0.0.1:18000` (`%TEMP%\phoenix-test-store`, namespace `phoenix_test`, env `PHOENIX_TEST_SURREAL_ENDPOINT`), cleans stale `test_*` databases, and always tears down. `isolated_for_tests()` has no embedded fallback: DB tests fail closed without it, never skip, never embed. The production store `ws://127.0.0.1:8000` is never a test host.
- **Nextest:** `[profile.ci] fail-fast = false`, 120 s slow-timeout, terminate after 3, JUnit at `target/nextest/ci/junit.xml`.
- **Frontend runners:** `node --test` owns `tests/unit/*.test.mjs`; Vitest (jsdom, `globals: false`) owns `tests/render` (Testing Library, vitest-axe) and `tests/property` (fast-check). Coverage is report-only. `tsc --noEmit` excludes `tests/` and `skipLibCheck` is on, so a green typecheck does not cover tests.
- **E2E:** Playwright specs are `*.spec.mjs`; there is no `webServer` - global-setup starts an isolated runtime fixture or targets `PHOENIX_UI_SMOKE_BASE_URL`; workers 1, retries 0, `forbidOnly`, trace off (traces can contain auth tickets); receipts under `test-results/`.
- **Agent evals:** declarative JSON cases under `tests/agent-evals/`; only `replay` grades - `record`/`hybrid`/`live` are explicit not-implemented FAILs; a meta-integrity gate scans every case and proves the harness FAILs when graders are removed; a cassette `fixture_hash` mismatch is a FAIL; divergence taxonomy (`changed_tool`, `changed_argument`, `unused_step`, `extra_step`, `shorter/longer_trajectory`); the judge grades utility and security separately and `Unknown` is never a pass.
- **Architecture gates:** `phoenix-arch-tests` enforces `boundaries.toml` (dependency-matrix ratchet), composition budget, panic baseline, orphan tests, and unwired crates. Re-baseline only via `cargo run -p phoenix-arch-tests --bin phoenix-arch-gates -- --update-baselines`.
- **Integrity ratchets:** `node scripts/integrity/check-integrity.mjs` (unsafe/allow-expect counts) and `node scripts/qa/rust-strictness-ratchet.mjs` (lint inheritance + `forbid`), run by `scripts/integrity/pre-commit.ps1`. Baselines may only shrink; update via `--update`/`--write` (refuses growth), and `--force-baseline` is a reviewed reset.
- **Negative-control gates:** `tests/qa-gates/gate_self_test.ps1` asserts each gate exits non-zero on a broken tree.

### G12.6 Observability and documentation conventions

- Event names follow `phoenix.<subsystem>.<event>` (subsystem = domain, not crate); IDs/paths/counts are fields. Field suffixes `_ms`, `_count`, `_bytes`; closed outcome sets. Forbidden fields G1-G7: keys, auth headers, cookies, store password, full operator config, prompt text by default, raw payloads. Level policy: ERROR = a human must act; WARN only if deduped/rate-limited; INFO once per transition, never in hot loops; TRACE for payloads. Keep one maintained level census and label contract-only vs emitted events.
- JSON logs are documented but not enableable from `phoenix serve`; there is no `PHOENIX_LOG` variable.
- Documentation accuracy: living docs are corrected against code; historical docs get a "Point-in-time document" banner and are never rewritten; generated docs are never hand-edited; one source of truth per fact; a checker matching zero files is a failure. Status vocabulary: authoritative/adopted/superseded/historical/generated/pending. `docs/HONEST_STATUS.md` is a dated snapshot; current status is `docs/STATUS.md`.
- Feature matrix legend I/P/E/Pl; test counts are declarations, not executed results; the generated roll-up is `STATUS.md`.
- `qa/*.json` are generated (`schema_version`, generator, `generated_utc`, `method`, `summary`) and never hand-edited. `qa/status.json` aggregates source hashes, six gates, `production_ready: false`.
- Delete gate: `<candidate>.evidence.json` is operator-authored, `<candidate>.json` is generated; 15 mandatory keys; decisions KEEP/DELETE/DELETE_STAGED/REGENERATE; a supplied `decision` field is ignored; stages S1-S5.
- Acceptance workbook (`docs/phoenix-feature-tests.md`): all cases start UNRUN; never count an unavailable integration as passed; repeat protected operations anonymously and as workspace B; the reviewer must be outside the implementing agent; report passed/failed/blocked/unrun separately.

### G12.7 Toolchain pins and commands

Verified pins from `config/versions.json` and `rust-toolchain.toml`: Rust 1.100.1, Bun 1.5.0, Node 26.15.1, SurrealDB 4.1.0. Frontend: Vite 8.4.x, React 19.3.x, TypeScript 7.1.x, Biome 2.6, oxlint, bun only (`npm install` is forbidden - it creates a competing lockfile).

- `.cargo/config.toml`: `cargo strict-clippy` = `clippy --workspace --all-targets --locked -j 1 -- -D warnings` (the production gate - use the alias, don't retype it); `RUST_MIN_STACK=67108864` (the SurrealDB 4 parser overflows the default 2 MiB test stack); incremental disabled for dev/test.
- Target dir: `CARGO_TARGET_DIR`/`PHOENIX_TARGET_DIR` must be short and space-free (rustc cmdline overflow, OS error 206); `C:\phx-t` on this host. `powershell/shared/Phoenix.Build.ps1` probes with a real write test; job count is RAM-derived (2.5 GB per compile, clamp 1-16), not core-derived.
- Build: `cargo build --locked -p phoenix-cli --bin phoenix -j 1` with `CARGO_TARGET_DIR=C:\phx-t`, `CARGO_INCREMENTAL=0`, one Cargo command at a time.
- Workspace gate: `cargo check --workspace --all-targets --locked -j 1` with `CARGO_BUILD_WARNINGS=deny`; Clippy `-D warnings`; rustdoc `-D warnings`.
- Isolated DB tests only via `powershell/tests/Run-IsolatedDbTests.ps1` (test store `127.0.0.1:18000`; the production store is `ws://127.0.0.1:8000` and is never a test target).
- Pre-push set (CONTRIBUTING): `bun run verify`, `check-model-config.mjs`, `check-docs.mjs`, `generate-facts.mjs --check`, the listed `node --test` files, `gate_self_test.ps1`, `cargo check --workspace --locked -j 1`, `cargo nextest run --profile ci --workspace --locked -j 1`.
- CI workflows: `production-verification` (ubuntu+windows: warnings-denied `cargo check --workspace --all-targets`, `cargo strict-clippy`, `cargo deny check`, `cargo audit`, nextest `ci` - Windows inside the isolated DB harness, Linux against a pinned server - doc tests, rustdoc `-D warnings`, `bun run verify`, E2E against the `verification-runtime` binary, never the operator binary; rustfmt blocks only changed files), `hardcode-check` (fast PR gates: hardcodes, endpoint drift, plugin format, version sync, SurrealQL, config schema, model config, inventory/table literals, frontend typecheck, protocol generation), `docs-check` (facts, docs, env vars), and `release` (tag `v*` must equal `config/versions.json` `phoenix`; 4-target matrix + Windows installer/winget).
- Build timing: `Measure-Command { cargo build --release -p phoenix-cli --bin phoenix -j 1 }`; `cargo check -p phoenix-cli --timings`.
- Asset compression proof: `curl -H "Accept-Encoding: br" -I <asset>` must show `content-encoding: br`; `lighthouse --only-categories=performance` for LCP/INP/TBT/CLS/TTFB.
- `cargo rustc --workspace ...` may be rejected by the pinned CLI: keep the failure visible and use the supported `cargo check` gate; never silently narrow the check.
- A wrapper anomaly (for example `bun run typecheck` exiting nonzero with no diagnostic while `tsc --noEmit` passes) is diagnosed, never silently substituted.

## G13. Stale-document register (verify before trust)

Repository documents disagree; verify against code, toolchain, and lockfiles before teaching any number or API:

- **Vite:** the repo is Vite 8 (Rolldown/Oxc). `advancedChunks`/`manualChunks` and `esbuild.*` guidance from older docs is stale and silently ignored; use `output.codeSplitting.groups` and re-measure budgets after minifier changes.
- **Compression:** `phoenix-api` serves precompressed brotli/gzip via `ServeDir::precompressed_br().precompressed_gzip()`; older claims that assets are served uncompressed are stale.
- **Rust pin:** research docs assuming 1.99.1 are stale; the pin is 1.100.1.
- **Bun:** handoff snapshots may show older versions; authority is `config/versions.json`.
- **Severity levels:** several plans use only S1/S2/S3; this skill uses S0-S4 - map, don't mix.
- **Bundle/test counts** differ across documents; re-measure and never hardcode stale numbers.
- **React Compiler** is partial by construction (it skips suppression sites and `try/finally`); the vendor render-improvement figure is unverified here - judge by measured re-renders.
- **Icon-registry optimization** was measured as a zero win and reverted - do not recommend it.
- **Parallel-lane capacity** differs across documents - treat as environment configuration.
- **Bot-mode master plan** is superseded by the advanced plan where they differ.
- **Research/evaluation documents** are research records, not approved plans. Development-only inspection endpoints bypass auth by design and must never be enabled in production.
- **Unsafe/allow counts in prose** (AGENTS.md, the unsafe-boundary register) drift from the measured baseline: authority is `scripts/integrity/integrity-baseline.json`. Never quote prose counts.
- **`tests/integration`, `tests/crates` mirrors** look like suites but are not Cargo targets - verify `[[test]]` wiring before trusting them.
- **Plugin runtime:** there is no Wasm runtime; external plugins are contained stdio subprocesses.
- **Frontend package manager:** bun only; npm lockfiles are forbidden.
- **TypeScript:** `tsc --noEmit` excludes `tests/` and `skipLibCheck` is on - a green typecheck does not cover tests.
- **No runtime plugin-UI extension mechanism** exists; views are statically registered and lazy-loaded.
- **`docs/HONEST_STATUS.md`** is a dated snapshot; current status is `docs/STATUS.md`.
- **JSON logs** are documented but not enableable; `PHOENIX_LOG` does not exist.
- **UI eval case** encodes 42 views while the registry has 43 (self-documented staleness).
- **Counts differ by definition** (86 plugin definitions vs 88 plugin crates; manifest 1,594 vs 1,611 vs 1,578 vs 1,346/1,361 unique host paths): always state the count semantics from `PROJECT_FACTS.json`.

## G14. Implementation phase order and continuous execution

- Execute in dependency order: environment/build stability → critical
  architecture and safety → core agent execution → tools and external
  capabilities → bots and workspace collaboration → database/memory/knowledge →
  multi-agent and durable automation → proactive intelligence → self-improvement
  → frontend/client completeness → performance/reliability → production build
  and release.
- Independent later-phase tasks may proceed in parallel once their
  prerequisites pass. Never enable unattended advanced operations before their
  safety and recovery prerequisites pass (G10).
- Do not stop after one fix, one phase, one analysis, one document, or the first
  build. Select the highest-priority unblocked task and keep multiple
  workstreams active.
- The development task registry uses `NOT_STARTED`, `ANALYZING`,
  `IMPLEMENTING`, `TESTING`, `FAILED`, `BLOCKED`,
  `FIXED_PENDING_VERIFICATION`, `VERIFIED`, `COMPLETED`; map them onto the C4.3
  queue vocabulary and never collapse them.
- Scheduled rounds: recurrence with an overlap lock, an expiry, and resumption
  from the first `open`/`regressed` row; pause, extend, or delete on demand.
  State survives restarts in the documents.
- Progress reporting at each checkpoint: phase, milestone, commit,
  active/completed subagents, files changed, verified fixes, new defects, tests
  executed/passed/failed/blocked, real-time scenarios, performance
  improvements, remaining architecture violations, production blockers,
  completion percentage, next tasks.
- On an authorized assignment, begin with discovery and the highest-priority
  unblocked task; never respond with only a plan, and never ask whether to
  begin.

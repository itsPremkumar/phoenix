# Phoenix Bottlenecks and Priorities

This document records the largest verified build and runtime bottlenecks found while bringing Phoenix up. It separates observed causes from follow-up work so compile cost does not get mistaken for a feature defect.

> **Snapshot note (2026-12-05 bring-up, with later dated sections).** Host process, RAM and operator-config observations below are host/time-specific, not repo defaults; shipped defaults are cited where they differ.

## Priority order

### P0 — Start and verify the latest Phoenix runtime

The first priority is a runnable backend with the React frontend and the external SurrealDB connected. Until those three layers are live together, feature-level checks cannot establish that the full agent works.

The React build exists at `frontend/dist`. Resolution order is `PHOENIX_FRONTEND_DIR`, then repo `frontend/dist`, then `%APPDATA%\phoenix\frontend\dist`, then `$PHOENIX_HOME/frontend/dist` (`crates/hosts/phoenix-api/src/lib.rs:1602` onward), so the repo copy wins when both exist. The earlier missing-UI page was a real asset-path/deployment problem. A fresh backend build and live HTTP checks are still required to prove the fix end to end.

At the latest process inspection for this note, the Phoenix executable was not running. Cargo was running `cargo check --workspace -j 2`; that checks Rust code but does **not** create the runnable Phoenix executable. The SurrealDB server process was present; its health endpoint should be probed before starting Phoenix.

**Observed on this host during the 2026-12-05 bring-up:**

- **Startup time vs. supervisor grace.** Real startup takes 2+ minutes on this machine (the Axum `with_state` attach alone measured 45-124 s), while `[service] startup_grace_seconds = 30` plus three failed health probes restarts the server before it can become ready. (That 30 s value was this host's operator override on 2026-12-05; the shipped default/example is now 120 — `config/defaults/service.toml:61`, `phoenix.toml.example:1063`.) Reconcile the supervisor grace with the measured startup, or make startup cheaper. Do not "fix" it by only raising a timeout without evidence, and note that `phoenix.toml` is operator configuration: propose the change, do not edit it from tooling.
- **Duplicate service registrations.** Two supervisors ran at once: the SYSTEM-scope `com.phoenix.agent` task (`C:\ProgramData\phoenix`) and a user-scope supervisor (`%APPDATA%\phoenix`) that the tray's `service ensure` fallback spawned after an unelevated `schtasks /Run` failed. They competed for port 8181 (`os error 10048`). One machine must have exactly one service registration, and the tray fallback must never start a second supervisor.
- **Installed binary skew.** The database had been migrated by a newer build (migration 101) while the user-scope service still ran a December 2 binary, which then refused to start on migration drift. Every installed copy must be updated together, and the rollback set is "the previous binary everywhere", not one file.

### P1 — Avoid cold, serialized workspace builds

The Phoenix target directory had been cleaned to reclaim disk space. Cargo then rebuilt the CLI dependency graph from scratch. On this host, the build was constrained to one job because physical RAM is about 5.9 GiB and available memory was observed near 0.4 GiB. The long compile is therefore primarily a cold-build and memory-constrained build issue.

**Practical actions:**

- Keep the build target directory between builds (script default `%TEMP%\phoenix-target`, override `PHOENIX_TARGET_DIR` — `powershell/shared/Phoenix.Config.ps1`; `C:\phx-t` on this host). Clean it only when disk space is more important than the time needed to rebuild.
- Use `cargo check` for type-checking when a runnable binary is not needed. It cannot be used as proof that Phoenix can start.
- Keep build parallelism within available RAM. Do not increase `-j` on this machine without checking memory pressure first.
- Use the repository's changed-file formatting and targeted verification gates rather than launching competing full-workspace commands.

### P2 — Large native and generated dependency crates

The cold-build output showed these significant dependency groups:

| Group | Examples seen in the build | Why they are present |
|---|---|---|
| SurrealDB client | `surrealdb`, `surrealdb-types`, protocol/parser crates | Durable storage access over WebSocket |
| JavaScript runtime | `boa_engine`, `boa_parser`, `boa_ast` | Script/plugin execution |
| Windows APIs | `windows` 0.57/0.62, `windows-core`, WMI | Windows process, service, and system integration |
| Agent/MCP and HTTP | `rmcp`, `axum`, `hyper`, `reqwest`, TLS and WebSocket crates | Agent tools and API/provider communication |
| Peer networking | `iroh`, relay/DNS/QUIC crates, `noq`, `tungstenite` | Peer and swarm networking |
| Code intelligence | Tree-sitter and Rust, Go, Python, TypeScript, and JavaScript grammars | Code parsing and indexing |
| Memory/indexing | vendored Swiftide crates and Phoenix graph/memory crates | Retrieval, indexing, and graph features |
| Office/document processing | `lopdf`, `pdf-extract`, `calamine`, `rust_xlsxwriter`, ZIP/TAR/XML crates | Document, PDF, spreadsheet, and archive features |

These are compile-time costs, not evidence that a dependency is unused. The CLI manifest directly includes many of the matching Phoenix feature crates. Remove or split one only after mapping its feature, call sites, runtime behavior, and tests.

### P3 — Safely split optional CLI features

`phoenix-cli` currently defaults to `code-mode`, `computer`, `multimodal`, `documents`, and `tree-sitter` (`crates/hosts/phoenix-cli/Cargo.toml` `[features]`). Its manifest explicitly says the source modules are not fully `cfg`-gated and disabling these flags currently breaks compilation. The repository also tracks lean-build work as PA-10.

The durable long-term improvement is to finish feature gating and define supported CLI build profiles, then prove each profile with the relevant build and runtime checks. Simply deleting those dependencies or disabling the flags is not safe today.

### P4 — API router startup cost

The earlier live startup investigation found a long delay while attaching `AppState` to a large route tree, followed by a stall when a global `axum::Extension<AppState>` layer was applied. The current source uses state-aware skills middleware and avoids that global state extension. A successful fresh build plus a live startup/readiness probe is still needed to confirm the runtime improvement.

The `with_state` attach still deep-clones the router whenever its `Arc` is shared (Axum falls back from `Arc::try_unwrap` to a full clone), so this item is only partly addressed. "Keep the router uniquely owned before `with_state`" is an investigated option, not a fix: measure it with startup spans first and do not change it without evidence.

### P5 — Frontend asset lookup and delivery

Phoenix previously returned a “Phoenix UI build missing” page because the service could not find the React build. The React build is present at `frontend/dist` (resolution order in P0 above; the `%APPDATA%` copy is a later candidate, not the served-first copy). Verify `/`, the referenced hashed JS/CSS assets, and browser rendering against the live backend before treating this as resolved.

### P6 — Configuration signals in the logs

Two warnings survive an otherwise healthy start and deserve triage: the memory embedder falls back to `HashingEmbedder` even though `memory.local_embedder = true`, and the external plugin catalog path is missing so no external plugin mounts. Neither blocks the agent, but each means the loaded configuration does not match what was intended.

## Database architecture

Phoenix uses an **external SurrealDB server only**. The workspace manifest pins `surrealdb` 4.1.0 with `default-features = false` and only `protocol-ws`, `protocol-http` and `rustls` enabled. This compiles the Rust client SDK; it does not embed the storage engine.

The local SurrealDB server is a separate `surreal-db.exe` process. Its persistent datastore is owned by that server. Do not enable `kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://`, or another in-process storage backend in Phoenix.

## Verification checklist

1. Confirm SurrealDB `/health` and authenticate a harmless read-only query.
2. Build the runnable CLI (`cargo build --locked -j 1 --target-dir <short-target-dir> -p phoenix-cli` (this host: `C:\phx-t`)). A `cargo check` result is not a substitute.
3. Start the newly built Phoenix executable with the existing operator configuration; do not edit or expose secrets in `phoenix.toml`, `.env`, or `operator.toml`.
4. Confirm API readiness and frontend HTML, then request the hashed JS/CSS assets.
5. Open the frontend and exercise a benign agent prompt using the configured provider. Confirm persisted run data and realtime updates through the external SurrealDB-backed API.
6. Run the relevant frontend and Rust verification gates, recording exact command results and any feature that remains blocked by external credentials or services.

## Evidence limits

This is a bottleneck and priority report, not a claim that every feature has been verified. Compilation proves type/link compatibility only; it does not prove live provider calls, database persistence, browser behavior, or every feature path. Update this document as runtime probes and feature checks produce stronger evidence.

## Advanced remediation plan

This plan prioritizes a reproducible, observable, production-ready system. It does not treat hardware upgrades or deleting code as fixes. Each phase has a gate; do not advance by marking an unverified feature as healthy.

### Phase 0 — Establish a safe, reproducible baseline

1. Record the Git commit, worktree status, Rust toolchain, Node/Bun versions, installed binary version, frontend bundle manifest, and the exact build command. Preserve unrelated user edits; never reset, clean, or overwrite them.
2. Record process IDs and listener ownership for Phoenix and SurrealDB. Probe service health endpoints rather than inferring readiness from a process or open port.
3. Check configuration presence without printing values. Treat `phoenix.toml`, `.env`, and `operator.toml` as read-only; do not copy secrets into logs, reports, command arguments, screenshots, or commits.
4. Capture baseline timings and resource use for Cargo phases (dependency compile, Phoenix crates, link, startup), API readiness, and frontend load. Use monotonic timestamps and phase-specific spans so a long operation is attributable.
5. Save the current executable and service-launch metadata for rollback before deployment. Do not change the persistent SurrealDB datastore or run cleanup commands against it.

**Gate:** the source revision, configuration source, service ownership, data path, and rollback executable are known; the external DB health probe is successful.

### Phase 1 — Build the exact runnable product

1. Keep the existing Phoenix-specific Cargo target directory. Avoid `cargo clean` during normal bug-fix loops.
2. Serialize expensive Rust build commands on the low-memory host. Do not run `cargo check`, Clippy, build, and tests concurrently against separate target directories.
3. Use the fastest gate that answers the question, but do not confuse gates:
   - Type feedback: `cargo check --workspace --locked -j 1`.
   - Runnable binary: `cargo build --locked -j 1 --target-dir <short-target-dir> -p phoenix-cli` (this host: `C:\phx-t`).
   - Changed-file format gate: `powershell/qa/gates/check-rust-format.ps1 -Changed` (legacy `scripts/check-rust-format.ps1` shim also works).
   - Frontend: `bun --cwd frontend run verify` (Node 24 executes the current `node:test` suites).
   Note that `cargo check` artifacts (metadata only) do not warm the codegen a runnable build needs; the first real build after a check still pays most of the compilation cost, so run the build gate once rather than alternating check and build.
4. Capture the complete command, exit code, elapsed time, failing crate, and compiler diagnostics. A command that is still running, has no final exit status, or only produced metadata is not a pass.
5. If build time remains excessive after the warm build, inspect actual crate costs with `cargo tree --locked -e features -i <crate>` and `cargo tree --locked -d`; use `cargo metadata --locked --format-version 1` to map workspace ownership. Measure before changing features or profiles.

**Gate:** the exact production CLI target links successfully from the current source revision, and frontend verification passes. Keep the build artifacts for subsequent runs.

### Phase 2 — Make startup bounded and diagnosable

1. Add structured startup spans around configuration loading, model/provider initialization, SurrealDB connection, schema/capability checks, route construction, `with_state`, listener bind, and readiness publication.
2. Include elapsed milliseconds, outcome, and a correlation/startup ID. Redact credentials, prompts, authorization headers, and private user data.
3. Establish an explicit startup timeout and clear failure cause for unavailable external dependencies. Readiness stays false until required dependencies and routes are usable; liveness reports whether the process can continue.
4. Check listener bind errors, stale child processes, watchdog restart loops, and shutdown behavior. A failed start must exit with a useful nonzero result instead of leaving a misleading open port.
5. Keep middleware state local to the routes that need it. Verify that authentication, authorization, rate limits, CORS, body limits, panic handling, and security headers still wrap all intended routes after router composition changes.
6. Add a startup regression test or isolated runtime probe that enforces a reasonable, measured startup budget and verifies readiness transitions. Do not replace a real failure with a longer timeout or a fake healthy response.

**Gate:** a fresh process reaches ready within the measured budget; a missing DB/provider produces a bounded, diagnosable failure; shutdown and supervisor restart behavior are predictable.

### Phase 3 — Verify the external database contract

1. Confirm the configured `ws://` endpoint and separately launched SurrealDB server. Phoenix must use the WebSocket client only; prohibit embedded features and local datastore endpoints in manifests, tests, and runtime config.
2. At startup, verify authentication, namespace/database selection, supported server version, required schema/index state, and permissions. Report these checks without exposing secret values.
3. Use a dedicated isolated namespace/database for integration tests on the real external service. Use pure-logic tests where persistence is not required. Never make tests pass by adding an in-process SurrealDB engine.
4. Cover create/read/update/delete and transaction boundaries for each repository family, plus persistence across Phoenix restarts. Verify migrations are ordered, repeatable where designed, and fail visibly on incompatible schemas.
5. Exercise connection loss, timeout, retry with bounded backoff, reconnect, and recovery. Ensure cancellation and duplicate requests do not create duplicate durable runs.
6. Keep durable user data out of temporary cleanup. Backups, restore drills, retention, and destructive migration approval must be separate controlled operations.
7. Take an external `surreal export` backup of the operator namespace/database (over the server's HTTP(S) endpoint, never the `ws://` client endpoint) before any migration or rebaseline attempt, and prove it restores into an isolated namespace first.

**Gate:** integration tests prove durable data survives a Phoenix restart and Phoenix reconnects safely to the external server after a transient outage.

### Phase 4 — Verify the React/API/realtime path end to end

1. Build the TypeScript React frontend and deploy its complete `dist` directory atomically to the path used by the service. Validate `index.html`, manifest, hashed JS/CSS, icons, and every referenced asset.
2. Serve the UI and API from the intended same-origin configuration. Verify SPA routes and refreshes, correct content types, cache headers for hashed assets, and no accidental development-server redirect.
3. Establish one documented realtime contract (SSE or WebSocket) for agent run events. Test initial snapshot, ordered event delivery, reconnect/resume or explicit resync, heartbeat/idle timeout, cancellation, and terminal states.
4. Exercise browser flows: create conversation, submit prompt, stream response, cancel, reload, reopen persisted run, and show provider/database errors clearly. Capture browser console and failed network requests.
5. Verify cross-layer correlation IDs from UI request through API, agent/provider call, persistence operation, and streamed event. Never log prompt or token content by default.
6. Run frontend `bun --cwd frontend run verify` and `bun --cwd frontend run test:e2e` against the real built frontend and an isolated runtime fixture. Keep those tests separate from operator data.

**Gate:** a browser can submit a benign prompt, receive live output, persist/reload the conversation, and accurately display a failed or cancelled run.

### Phase 5 — Audit and repair every advertised feature

0. Start with the agent vertical the operator actually needs: prompt → model → tool calls → durable run → SSE/realtime → UI. Broaden to every advertised feature only after that path has end-to-end evidence.
1. Build a feature inventory from routes, frontend navigation/actions, CLI commands, tool/plugin registries, configuration, and docs. Assign each feature an owner, API contract, dependencies, test, telemetry signals, and expected unavailable behavior.
2. For each feature, follow the same vertical path: UI action → API request → auth/validation → domain operation → external provider or tool → durable state → realtime event → UI result.
3. Mark each check as **pass**, **reproducible defect**, **blocked by named external prerequisite**, or **not yet checked**. Do not count an endpoint returning `200`, a mocked provider, an empty result, or source inspection as functional proof.
4. Reproduce defects with a minimal request and sanitized logs; fix the underlying contract or state transition; add a regression test that fails before the fix.
5. Test authorization boundaries, invalid input, timeout, cancellation, duplicate submit, retry, partial provider failure, DB outage, and page reload for every feature that supports those states.
6. Run feature-specific tests first, then the whole relevant workspace gate. Never delete, weaken, skip, or fake a test to obtain a green run.

**Gate:** every advertised feature has end-to-end evidence or a clearly named external blocker. “Everything works” is not claimed while items remain unverified.

### Phase 6 — Reduce compile cost without removing product behavior

1. Generate an inverse dependency map for the heavy crates listed above and attribute each path back to a user-visible feature. Confirm whether multiple versions are intentional before deduplicating.
2. Finish `cfg` boundaries for optional CLI features before making them opt-in. Add a supported build matrix (full product and documented lean variants) and compile/test each variant in CI.
3. Move optional functionality behind explicit Cargo features only when its modules, registrations, routes, and tests are gated consistently. Keep the full-feature product as a required CI target.
4. Split oversized workspace crates at stable domain/API boundaries only when measurements show the change reduces incremental rebuild work. Avoid large mechanical splits during runtime incident repair.
5. Tune codegen/profile settings only from repeatable build benchmarks covering clean and incremental builds, peak memory, executable behavior, and release performance. Preserve locked dependencies and reproducible builds.
6. Add CI cache keys based on Rust toolchain, target, lockfile, profile, and features. Cache build outputs safely; never commit generated build artifacts.

**Gate:** measured warm-build and clean-build time improves, full default behavior remains intact, every supported feature profile passes, and no runtime capability was removed unintentionally.

### Phase 7 — Production readiness, deployment, and rollback

1. Run repository CI gates serially on this host: frontend `bun --cwd frontend run verify`; production inventory and governance scripts; `cargo check --workspace --locked -j 1`; `cargo clippy --workspace --all-targets --locked -j 1`; `cargo nextest run --profile ci --workspace --locked -j 1`; `cargo test --workspace --doc --locked -j 1`; and `cargo doc --workspace --no-deps --locked -j 1`. Run only after confirming disk and memory capacity.
2. Run isolated runtime verification, frontend artifact checks, and Playwright E2E. Preserve external SurrealDB architecture and isolate test data from operator data.
3. Run dependency/security policy checks (`cargo deny`, `cargo audit`) and review new/changed dependency features. Address high-severity findings or document an owner and mitigation; do not suppress advisories silently.
4. Stage release files in a versioned directory, verify hashes and manifests, then switch the service to the new binary/assets atomically. Keep the previous known-good binary and asset set available for rollback.
5. Start the service under its real supervisor, verify liveness/readiness, UI assets, DB health, one benign provider-backed prompt, durable run recovery, and logs/telemetry. Re-enable watchdogs only after the new process is healthy.
6. Roll back on failed readiness, repeated restarts, rising error rates, missing assets, failed DB persistence, or broken realtime delivery. Preserve logs and failed artifacts for diagnosis.

**Gate:** the release is reproducible, observable, reversible, and passes real runtime checks—not only compilation.

## Release sequence (implemented 2026-12-05)

The migration path is now an explicit, inspectable release step instead of an implicit side effect of starting the server:

1. **Build one artifact from the intended revision** and keep it identifiable:
   `cargo build --locked -j 1 --target-dir <short-target-dir> -p phoenix-cli` (this host: `C:\phx-t`)
2. **Preflight, read-only** (never touches the database):
   `phoenix db status`
   - exit 0: database and binary agree, nothing pending
   - exit 1: usable, but pending migrations exist
   - exit 2: incompatible (database ahead of the binary, renamed or changed migration, checksum drift) - stop and fix the deployment
   It reuses the exact verification code the server runs at boot (`verify_applied_migrations` over the full embedded set), so the check and the boot decision cannot disagree.
3. **Back up before mutating.** `phoenix backup <dir>` writes a logical backup through the SurrealDB WebSocket client. `surreal export` also works on the pinned 4.1.0 build, but only over an HTTP(S) endpoint: the CLI rejects the shared `ws://` endpoint (`Get-SurrealUrl`) with "The protocol or storage engine does not support backups on this architecture". The HTTP(S) endpoint must therefore be derived from the configured authority before exporting; changing `powershell/runtime/backup-db.ps1` to do that is owned by the backup slice. A file-level copy with the store stopped remains the fallback and must be verified byte-for-byte.
4. **Migrate explicitly** with the same runner the server uses:
   `phoenix db migrate --backup <dir>` (refuses without `--backup` or `--no-backup`; refuses outright when the preflight is incompatible).
5. **Start the matching server.** Startup keeps its mandatory compatibility check. Set `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` to make startup validation-only when the ledger is non-empty; an empty database still bootstraps so first-run installs work.
6. **Supervisor behavior.** A server that exits with code `78` (`EXIT_SCHEMA_INCOMPATIBLE`) is a terminal deployment error: the supervisor records it and does not restart the same binary against the same database. Transient failures keep their health-based restarts.
7. **One registration.** Exactly one service registration and one supervisor per machine; installed binary copies must be updated together (see P0).

## Cross-cutting safety rules

- Never embed a database, use `mem://`, or make an in-process store the fallback for production or tests.
- Never edit or print operator secrets/configuration through automated tooling; propose configuration changes separately.
- Never delete user data, datastore files, current logs, or unrelated workspace changes as part of a build cleanup.
- Never report a feature healthy based only on a unit test, mock, source search, open port, or successful compile.
- Keep failures visible, bounded, correlated, and actionable. Do not hardcode provider credentials, endpoints, model responses, fake success, or silent empty fallbacks.

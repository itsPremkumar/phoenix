# Phoenix: step-by-step plugin-first production plan

- **Date:** 2026-10-31
- **Baseline:** `f753f33` on `main`, after merging the three linked feature worktrees.
- **Status:** approved execution plan, not a production-readiness certification. The first baseline/isolated-recovery batch is verified; full classification, production-data recovery, and subsequent steps remain open. See [baseline and recovery verification](PRODUCTION_BASELINE.md).

## 1. Goal and scope

Make Phoenix a real, end-to-end agent platform with independently configurable capabilities managed through one Rust plugin architecture:

```text
Existing Next.js / React frontend
              |
     Same-origin API / SSE relay
              |
 Rust API: authentication, ownership, admission, limits
              |
 Plugin host: profiles, factories, dependencies, lifecycle
              |
 Agent driver / models / tools / memory / workflows / protocols
              |
 Shared repository contracts and one SurrealDB authority
              |
 Versioned migrations, durable journals, backup and recovery
```

“DeepSeek-style” means adopting a modular execution harness, service contracts, ordered compositions, replaceable agent behavior, scoped authority, and attributable execution history. It does not mean replacing Rust with another framework or claiming parity with an unspecified external implementation.

This is the practical execution order for the existing [DeepSeek-style architecture plan](../architecture/DEEPSEEK_STYLE_RUST_PLUGIN_PLAN.md) and [plugin-first platform design](../architecture/PLUGIN_FIRST_PLATFORM.md). It supersedes their older storage-layout assumptions: `phoenix-storage` is deleted, and persistence contracts and implementation belong in `phoenix-storage-surrealdb`.

## 2. Current baseline: what is known

| Area | Current evidence | Remaining gap |
|---|---|---|
| Worktrees | Browser, source-port, and swarms branches are ancestors of `main` | Merged source is not proof of runtime integration |
| Workspace | Locked metadata reports 138 packages | Imported packages need build, ownership, and consumer classification |
| Plugins | SDK, host, factories, composition, permissions, tasks, cleanup, and inventory exist | The entire application is not yet constructed and consumed through them |
| Primary storage | Consolidated crate exists; workspace SDK is pinned to `3.3.5` | Independent feature stores, schema upgrades, and operation parity remain |
| Storage audit | 194 explicit unavailable facade method paths; latest baseline scan has 77 with candidate callers | These are method-path counts, include test-source candidates, and are not distinct feature counts; required behavior must be restored |
| Architecture checks | Nine parser/architecture checks passed after merging | This is not a full Rust, API, frontend, or recovery test pass |
| Brain-agent port | Source preserved and committed | It is not registered as a workspace package or validated as a live driver |
| API contributions | Named plugin routers and namespace metadata exist | Actual path confinement and host-wide access enforcement need verification and migration |
| Frontend | Existing app, relay, plugin inventory, tests, and build artifact exist | A frontend listener on port 3000 was not observed; current end-to-end operation is unverified |
| Backend | A loopback listener was observed on port 8181 | Listening is not proof that every capability works |
| Legacy importer | Isolated outside the production workspace; locked check passes after canonical decoder namespace repair | Conversion, resumability, and populated-data validation remain unverified; no user-data import has run |

Earlier successful tests and agent turns remain historical evidence. All release checks must be rerun against the final candidate. Post-merge scoped results and their limitations are recorded in [the baseline log](PRODUCTION_BASELINE.md); they do not certify the full system.

## 3. Non-negotiable rules

1. **Extend the existing host.** Do not introduce a competing plugin framework or duplicate agent loop.
2. **Pluginize capability boundaries, not every file.** IDs, DTOs, parsers, and pure helpers remain libraries. Identity, authorization, admission, and resource enforcement remain mandatory host guards.
3. **One persistence authority.** Production plugins use the shared SurrealDB repositories. No SQLite, Turso, or in-memory persistence fallback in production.
4. **Central storage ownership.** Contracts, DTOs, queries, schemas, connections, migrations, and recovery belong in `crates/platform/storage/phoenix-storage-surrealdb/`, without reverse dependencies on application services.
5. **Preserve behavior and data.** Keep API paths, tool names, configuration compatibility, conversation history, and user edits. Do not discard a feature to make checks pass.
6. **Fail honestly.** Disabled, missing, incompatible, failed, and unverified capabilities must not appear healthy or return fabricated successful results.
7. **Keep trust boundaries real.** Reviewed linked Rust, declarative packages, external processes, and future Wasm have different guarantees. No arbitrary DLL/SO loading or install-time execution.
8. **Use small tested batches.** One coherent boundary per change, bounded-memory builds, regression tests, and a recorded result before moving on.
9. **No live migration without recovery evidence.** Preserve databases and backups; obtain a fresh verified backup and rehearse on isolated data before cutover.
10. **No automatic push or deployment.** Documentation, code commits, live upgrades, and publishing are separate operations.

## 4. Ordered implementation steps

### Step 1 — Establish the complete inventory and reproducible baseline

- Inventory workspace and non-workspace source, including the newly merged ports.
- Map each capability to its crate, public contract, plugin/provider, configuration, API/tool consumers, storage, frontend view, and tests.
- Record source-only, built, configured, active, consumed, and verified states separately.
- Run Rust checks in bounded package groups, frontend checks, the nested relay suite, and architecture tests. Record failures instead of hiding them with feature exclusions.
- Record toolchain, dependency versions, commit, command, exit status, and resource usage.

**Deliverable:** a capability matrix and reproducible verification runner.

**Exit gate:** every existing capability has an owner, a migration status, and a concrete test or explicitly recorded missing test.

### Step 2 — Establish backup, isolated environments, and recovery safety

- Preserve current worktrees, database files, credentials, and backup archives.
- Create isolated SurrealDB test databases and separate API/frontend ports; tests must not use the live datastore.
- Verify backup manifests and checksums with bounded memory.
- Restore into a fresh target and compare records, owner relationships, and representative queries.
- Document datastore ownership, maintenance locking, interruption handling, and restore procedures. Do not assume an older binary can read a newer datastore.

**Deliverable:** a tested recovery runbook and isolated integration fixtures.

**Exit gate:** a verified restore rehearsal succeeds before any populated live upgrade.

### Step 3 — Close SurrealDB behavior gaps in tested batches

- Build a method-by-method behavior matrix using `f44afabc62b1689d52dc373f4a92b31df0c25a2c^` as the reference.
- Prioritize execution-critical paths: conversations, runs, events, accounting, approvals, tool effects, ownership, tasks, leases, and cancellation.
- Continue through workforce, projects, notifications, workflows, memory, graph, learning, and remaining feature domains.
- Audit successful no-ops and inherited defaults, including dispatch blockers, budgets, and limited overview queries.
- Implement native queries with bound values, owner fences, transactions, uniqueness constraints, pagination, and explicit errors.
- Fix and test the isolated importer namespace issue without restoring alternate drivers to production or running an import against user data.

**Deliverable:** reference-linked parity tests and removal of the corresponding facade stubs.

**Exit gate:** every required operation has behavioral, isolation, concurrency, and recovery evidence. No required feature remains unavailable merely because its facade was never ported.

### Step 4 — Centralize feature persistence and version schema upgrades

- Inventory persistence in swarm, subagent, Letta, cognition, graph, attachment, durable-harness, and imported orchestration modules.
- Move persistence contracts, records, queries, schemas, and recovery into the surviving storage crate; retain domain/plugin facades without dependency cycles.
- Use one injected primary handle, consistent table ownership, and collision-free namespaces.
- Implement ordered migrations with IDs, checksums, engine-version requirements, preconditions, and postconditions.
- Test populated upgrades, checksum drift, newer-schema refusal, interrupted migrations, and idempotent recovery.
- Keep legacy source data readable for explicit conversion and recovery; plugin disable/uninstall must not delete durable data.

**Deliverable:** a canonical schema catalog and migration coordinator.

**Exit gate:** plugins cannot independently create competing application databases or uncontrolled schema upgrades.

### Step 5 — Complete the plugin contract and reviewed factory catalog

- Extend `phoenix-plugin-sdk`, `phoenix-plugins`, and `Config.plugin_composition`; preserve existing public IDs and v1 compatibility.
- Define capability/service contracts, selected bindings, required/optional dependencies, settings validation, limits, and runtime-kind metadata.
- Maintain a side-effect-free factory catalog: inspection must not open databases, call providers, or start workers.
- Detect dependency cycles, duplicate providers, incompatible contracts, unknown selections, and insufficient grants before activation.
- Make required capabilities a host/profile requirement, not something a plugin can demand or disable by itself.

**Deliverable:** inspectable compositions and deterministic preflight diagnostics.

**Exit gate:** invalid compositions fail before side effects; disabled factories are never constructed.

### Step 6 — Make startup and shutdown genuinely host-owned

- Extract the manual `serve.rs` / `setup.rs` construction into reviewed composition factories.
- Construct required storage, journal, model routing, execution services, and the selected driver through the same host-selected graph.
- Inject host-resolved services into API handlers, tools, workers, and other entrypoints; do not secretly reconstruct disabled services.
- Let the host own tasks, listeners, registrations, cancellation, cleanup, and reverse dependency shutdown.
- Gate readiness on required active bindings and live probes, not only a successful database query.
- Keep restart-required changes explicit until safe draining and generation replacement exist.

**Deliverable:** one authoritative runtime composition used by real consumers.

**Exit gate:** required-plugin failure stops readiness; optional failure is visible and does not silently enable a fallback.

### Step 7 — Extract the default agent driver, context, and model plugins

- Adapt the existing `phoenix-agent::AgentRunner` first; preserve execute, streaming, resume, approval continuation, and cancellation behavior.
- Introduce a driver contract receiving host-issued identity, scoped capabilities, budgets, cancellation, and canonical journals.
- Make provider/router, prompt sections, memory retrieval, compaction, and verification selectable contributions.
- Preserve token/cost accounting, capability validation, provider error classification, and explicitly configured model fallback behavior.
- Record context provenance and compaction lineage; retrieved content remains untrusted data.
- Validate alternate imported drivers against the same contracts before registering them as usable plugins.

**Deliverable:** a replaceable driver proven through the normal API/CLI execution path.

**Exit gate:** an alternate test driver can be selected without rewriting the server or bypassing host policy; default-driver differential tests preserve existing behavior.

### Step 8 — Route every tool family through the governed dispatcher

- Migrate filesystem, process, code, browser, web, documents, office, skills, MCP, and other tool families into lifecycle-managed bundles.
- Preserve existing names, schemas, result types, provenance, and caller compatibility.
- Apply the same schema validation, owner checks, policy, approval, deadlines, cancellation, sandbox, output limits, and durable receipt pipeline to every call.
- Include nested Code Mode calls and tools contributed by external plugins.
- Test denial precedence, malformed arguments, missing capabilities, duplicate calls, uncertain effects, and cancellation.

**Deliverable:** one attributable execution pipeline, not separate privileged bypass paths.

**Exit gate:** a plugin, middleware, or presentation transform cannot turn a denied or unexecuted call into success.

### Step 9 — Unify run history and migrate background/orchestration capabilities

- Keep one canonical run, parent-child lineage, event stream, lifecycle state, result, and accounting authority.
- Store subagent-specific strategy, preset, lineage, and verifier details as keyed extensions rather than competing run records.
- Rehearse resumable backfills before switching existing child execution.
- Migrate scheduler, cron, automations, tasks, workflows, swarm strategies, bot routines, and recovery workers through host-owned services.
- Verify bounded fan-out, atomic admission, lease ownership, retries, idempotency, restart recovery, and durable result collection.

**Deliverable:** plugin-driven orchestration over canonical durable facts.

**Exit gate:** no double-written lifecycle authorities, orphan admissions, duplicate settlement, or automatic replay of uncertain external effects.

### Step 10 — Migrate remaining capability families without duplicating services

- Complete factories and consumer bindings for memory strategies, cognition, graph, Letta, bots, expert catalogs, hooks, research, learning, and harness/evolution features.
- Register MCP, ACP, A2A, channels, and optional workers through their existing protocol contracts and lifecycle boundaries.
- Preserve owner scope, credentials, consent, retention, egress restrictions, and backpressure.
- Evaluate newly merged provider, SDK, TUI, RAG, workflow, and swarms ports individually; source presence is not a usable feature.
- Keep model-generated improvement proposals separate from authorized deployment. Agents cannot approve their own permission escalation or installation.

**Deliverable:** the full capability matrix connected to real host-selected consumers.

**Exit gate:** every intended feature is wired, persisted where required, and tested; unfinished entries remain visible blockers to an “everything works” claim.

### Step 11 — Make API contributions namespace-safe and host-authorized

- Replace opaque router assumptions with validated endpoint descriptors or a confined mounting adapter.
- Declare plugin owner, actual path/method, request/response contract, auth scheme, resource scope, and limits.
- Apply host authentication, ownership, admission, tracing, and error guards to contributions.
- Preserve distinct operator/worker/protocol credential schemes through host-approved verification, not an unchecked auth bypass or incompatible double-auth requirement.
- Preserve current routes, including the explicitly versioned durable compatibility surface.
- Test namespace escapes, collisions, inactive plugins, missing credentials, foreign-owner resources, malformed payloads, and panic/error behavior.

**Deliverable:** plugin API surfaces with enforced paths and access contracts.

**Exit gate:** a declared namespace cannot hide routes outside it, and a contributed router cannot bypass required host guards.

### Step 12 — Connect and verify the existing frontend

- Keep `apps/frontend`, the catch-all Next relay, shared HTTP client, and `src/lib/phoenix/` compatibility layer as the single browser-to-runtime path.
- Verify runtime URL configuration, authentication, session cookies, CSRF, approved protocol headers, pagination, uploads, and error fidelity.
- Verify upstream request cancellation, deadlines, bounded bodies, SSE reconnect/replay, and stream termination.
- Extend the existing Integration view with measured bindings, runtime kind, dependency failures, applied state, and restart requirements.
- Render plugin-contributed UI through bounded declarative metadata and an allowlisted React renderer registry; no arbitrary third-party scripts in the authenticated origin.
- Preserve the existing workspace IDs, bot/project/thread scope, drafts, archives, and truthful tool/subagent statuses.
- Check the production frontend service path, startup supervision, and separate dev/production build directories; a build artifact alone is not a running UI.

**Deliverable:** connected feature views and regression tests for exact contracts.

**Exit gate:** browser actions reach the selected plugin and SurrealDB, and the browser displays authoritative success, error, unavailable, and unknown states correctly.

### Step 13 — Run full security and end-to-end release verification

- Add committed Playwright configuration/specs and explicit test scripts; do not rely on the current top-level test glob to discover nested relay tests.
- Exercise real browser → relay → Rust API → plugin/service → SurrealDB → browser flows on isolated data.
- Cover chat, tool execution, approvals, cancellation, history, restart persistence, memory, bots, subagents, workflows, swarms, and plugin disable/failure scenarios.
- Use deterministic scripted providers for broad coverage and a separately bounded real-provider smoke for actual agent execution.
- Test two-owner isolation, malformed plugins, permission escalation, process crashes, secret redaction, queue limits, and unsupported confinement.
- Harden process plugins with verified package identity, reviewed executables, environment allowlists, real confinement where supported, and descendant cleanup. Windows job objects alone are not filesystem/network sandboxing.
- Add CI gates for the supported workspace, architecture rules, API contracts, frontend suites, production build, E2E, and populated migration/recovery tests.

**Deliverable:** reproducible release evidence with commands, results, commit, environment, and redacted artifacts.

**Exit gate:** no required test is skipped as proof of success, and no required surface still depends on a stub or fabricated result.

### Step 14 — Validate operations and perform a controlled production cutover

- Verify orderly startup, required-capability readiness, graceful shutdown, crash restart, and ownership of the embedded datastore.
- Measure cold/warm startup, memory, queue growth, latency, cancellation time, and recovery behavior; set budgets from measurements rather than invented benchmarks.
- Validate TLS/reverse-proxy and authenticated remote deployment separately from the current loopback-only serving policy.
- Document installation, upgrade, backup, restore, logs, diagnostics, rollback, and supported plugin/runtime versions.
- Build a release candidate, rerun the full matrix, rehearse upgrade/restore, and review remaining findings.
- Take a fresh verified backup immediately before an approved live cutover. Retain rollback artifacts and monitor after deployment.

**Deliverable:** a tested release candidate and operational runbooks.

**Exit gate:** all production checklist items below are backed by recorded evidence, not merely source changes.

## 5. Testing matrix and command templates

Run heavy checks sequentially/in the background with bounded concurrency. These are planned commands, not results claimed by this document.

### Rust and architecture — repository root

```powershell
$env:CARGO_BUILD_JOBS = '1'

node --test --test-concurrency=1 scripts/storage-architecture.test.mjs scripts/surrealdb-audit.test.mjs
cargo test -p phoenix-plugin-sdk -p phoenix-plugins --locked -- --test-threads=1
cargo test -p phoenix-config --test plugin_composition --locked -- --test-threads=1
cargo test -p phoenix-storage-surrealdb --locked -- --test-threads=1
cargo check -p phoenix-cli --locked

# Final-candidate gates, after the bounded package batches pass:
cargo check --workspace --locked
cargo test --workspace --locked -- --test-threads=1
```

Also check the isolated importer and every intentionally non-workspace package through its explicit manifest after workspace/layout normalization. Workspace success does not validate excluded source.

### Frontend — `apps/frontend/`

```powershell
$env:PHOENIX_LOW_MEMORY = '1'

pnpm typecheck
node --test --test-concurrency=1 src/lib/*.test.mjs
pnpm test:phoenix
pnpm test:branding
pnpm test:extra
pnpm build

# After committed E2E configuration and isolated servers exist:
pnpm exec playwright test --workers=1
```

### Required evidence beyond compilation

| Test layer | What it must prove |
|---|---|
| Plugin contracts/lifecycle | Preflight, disabled factories, selected bindings, permission intersection, rollback, cleanup, and failure diagnostics |
| Storage parity | Reference behavior, owner fences, atomic transitions, pagination, uniqueness, and idempotency |
| API integration | Real selected services, exact contracts, auth/resource scope, namespace confinement, and explicit unavailability |
| Frontend clients/rendering | Correct envelope/stream mapping and no fabricated success, counts, health, or capability claims |
| Browser E2E | Real end-to-end operations, cancellation, approval, replay, and persisted history after restart |
| Migration/restore | Populated upgrades, drift/newer-version refusal, interruption recovery, fresh-target restore, and relationship consistency |
| Platform/resource tests | Process containment, unsupported-policy refusal, bounded queues/memory, shutdown, and restart behavior |

## 6. Batch completion and release gates

Each implementation batch must include: its scope and dependencies, code/contract changes, regression tests, exact verification results, compatibility notes, remaining limitations, and recovery implications. Keep commits small; do not stage unrelated user work or credentials.

### Production checklist

- [ ] Every intended capability is an actual host-managed and consumed plugin contribution.
- [ ] Required capabilities cannot be disabled or bypassed by plugins or profiles.
- [ ] No required persistence operation remains a stub or successful no-op.
- [ ] Production persistence, migrations, and recovery are centralized and SurrealDB-only.
- [ ] Canonical run, child, event, approval, and tool-effect authorities survive restart correctly.
- [ ] All API contributions obey enforced namespaces and host access/resource policy.
- [ ] Frontend, relay, API, runtime services, and SurrealDB are verified together.
- [ ] Plugin install/configured/active/healthy/failed states are reported truthfully.
- [ ] Secrets, ownership, consent, permissions, and confinement checks pass.
- [ ] All supported Rust packages, frontend suites, build, and E2E gates pass on the release candidate.
- [ ] Populated upgrade, backup, restore, interruption, and rollback rehearsals pass.
- [ ] Resource budgets and operational supervision are measured and acceptable.
- [ ] Deployment/upgrade runbooks and release evidence are complete.

**Do not label Phoenix “fully production-ready” while any required gate remains open.**

## 7. First implementation batch after plan approval

Start with **Steps 1–2**: finish the current baseline verification, record the complete capability/route/storage matrix, add the reproducible verification runner, and establish isolated backup/restore fixtures. Then fix the highest-priority execution/storage and API-access blockers before switching runtime composition.

No universal plugin rewrite, live database upgrade, remote push, or production deployment is authorized merely by creating this plan.

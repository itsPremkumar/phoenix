# Phoenix production readiness • execution plan

14 December 2026 | HEAD 7127c1bb753a5ebc0d1d190ac7f7b410c3500269 plus local changes | **Release blocked**

Start with [the acceptance workbook](phoenix-feature-tests.md). Use [the existing design roadmap](plans/PHOENIX_ADVANCED_IMPLEMENTATION_PLAN.md) for product scope and [AGENTS.md](../AGENTS.md) for binding engineering rules. This plan orders the work, assigns ownership and defines evidence. The roadmap predates this checkout. Eight Rust files already differed from HEAD at intake, across web, core, agent, research, browser and tools. Capture those diffs separately. Do not overwrite them or attribute a result to clean HEAD.

## 1. What the audit established

The review sampled critical paths and repository inventories. It did not exercise every route, model or installation. Severity below is proposed release priority. A static risk needs a reproduction before claiming runtime impact.

| ID | Evidence and failure mode | Next action and acceptance |
|---|---|---|
| A01 P0 | frontend/src/lib/phoenix/sse.ts near 124 and 188 lost CRLF-separated events and accepted valid events after terminal status. Reproduced and fixed in this change. | Retain both regressions. Verify through a real gateway with split delimiters, UTF-8 split inside a character, trailing errors, reconnect and cancellation. Compare transcript to stored run. |
| A02 P0 | crates/kernel/phoenix-plugins/src/registry.rs 526–550 copies directly into the live path, discards rollback errors and removes the backup before activation state commits. A partial destination can prevent restoration. | Implement transaction recovery in step 3. Keep upgrades out of the release path until a failure at every boundary leaves one usable version. |
| A03 P0 | crates/plugins/agents/phoenix-agent/src/browser.rs 303–345 discards multiple persistence errors during failure handling. A client can see a failure while durable status remains unresolved. | Inject isolated DB disconnect after event append and before transition separately. Require explicit reconciliation and one durable terminal outcome after recovery. |
| A04 P0 | .github/workflows/release.yml tag publishing is independent of production-verification.yml. The latter reports workspace format drift with exit 0 around 318–326. | Make verified artifact identity a prerequisite for publication. Retain existing checks. Require independent review for protected workflow changes. |
| A05 P0 | deploy/phoenix.production.toml named a local path and Compose omitted remote overrides. The engine accepts environment overrides in phoenix-surreal-engine/src/config.rs 161–189. | Removed the path and forwarded endpoint and credential variable names. Static test added. Verify packaged endpoint discovery, correct auth, denied auth and server unavailable. No embedded engine was demonstrated. |
| A06 P1 | deploy/Dockerfile.production 34–38 and release.yml 69–84 appear to omit configuration files promised by the reference profile. | Extract without checkout, start from unrelated working directory, verify catalog, pricing, endpoint and plugin discovery. Trace compiled defaults before deciding which files to stage. Reuse scripts/packaging/package-production.mjs. |
| A07 P1 | tests/agent-evals/harness/run.mjs 496–498 only grades replay. A failing inventory assertion exposed three test-only ToolSpec names. | Updated the written gaps and source count to 196. Keep fixtures out of production success counts. Implement live evidence in step 6. |
| A08 P1 | phoenix-agent/src/context_files.rs 307–340 can leave work running after timeout and reads entire files. | Profile many slow files. Bound bytes at read time, hold permits until real completion, propagate cancellation and measure outstanding workers after caller timeout. |
| A09 P1 | phoenix-agent/src/lib.rs 150 and loop_policy.rs repeat a ceiling. The test near 14330 explicitly allows ten calls for nine steps. | Preserve inclusive index semantics. Name the ceiling in the configuration owner, distinguish step index from calls and budget. Test 1, 9, ceiling, invalid direct config, stricter preset and simultaneous budget exhaustion. |
| A10 P1 | qa/status.json records a different HEAD and static candidates. Endpoint counts differ by 16 between dated snapshots. | Diff normalized method, path, aliases, plugin and profile. A count difference alone cannot identify additions or deletions. Reconcile every unresolved registration in the workbook. |

## 2. Target architecture and invariants

Follow each request from web, Tauri, CLI or TUI through authenticated transport, workspace authorization, host composition, plugin lifecycle and SDK dispatch to the agent plugin. Provider and tool plugins own wire formats and execution. Existing storage adapters own persisted runs, approvals and events on one external SurrealDB service. Stream clients project that state. Keep workflow scheduling and learning in their respective plugins. Do not add a second dispatcher, durable queue database or model catalog.

1. Trace actor, workspace, thread, run, parent, attempt, tool invocation and event position through existing contracts. Verify ownership again at execution and resume. Never accept a client-supplied actor as authority.
2. Enumerate existing run states and legal transitions first. For every transition specify initiating action, expected prior version, durable write, event, client projection and recovery action. Reject conflicting terminal writes. Only signal durable success after commit.
3. Treat provider text, retrieved documents and child outputs as data. Policy checks apply after model selection and immediately before side effects. Approval binds exact normalized arguments, target, actor, scope and expiry. Changed inputs require a new decision.
4. Persist intent before an external side effect. Reuse an idempotency key when supported. For unknown outcomes reconcile against the remote receipt or request human review. Never blindly retry a send, payment or write. Do not claim exactly-once delivery from retry logic.
5. Propagate a bounded parent deadline, remaining cost, tool allowance and cancellation to children. Charge retries to the same budget. Keep typed limits and provider choices in canonical configuration. Use redacted correlation metadata throughout.

## 3. Ordered implementation backlog

Each step ends in a reviewable change set, test receipt, updated operator or user page and rollback instructions. Steps with the same prerequisite can proceed in separate worktrees. Integration requires the previous step's exit evidence.

### Step 0 — Freeze and reproduce • integrator

- Record git revision, dirty file list and patch fingerprints, pinned Rust, Node, Bun and server versions, host target, available disk and enabled profiles. Separate unrelated local work. Resolve writable build cache before scheduling compilation.
- Read scripts/production-inventory.mjs and its output destinations. Regenerate in a disposable checkout and diff qa/endpoint-manifest.json, plugin-reachability.json, status.json and the migration ledger against the candidate. Never edit generated outputs by hand.
- Build a row per advertised operation using the record format below. Link README, help text, docs/FEATURE_MATRIX.md and client controls to a mounted handler, permission, plugin and test. File orphaned routes, stale promises and unregistered plugins separately.
- Exit when clean and dirty baselines are distinguishable, every required row has an owner and the first failure of each suite is reproducible.

### Step 1 — Installation and recovery • packaging and storage owners

- Start with the reference profile on a clean Linux host and a packaged Windows installation. Verify version pins, config lookup from outside the repository, loopback binding, first-run identity, disabled registration and no unintended network exposure. Verify container read-only paths, mounted workspace permissions and graceful stop.
- Use the isolated external runner for every storage test. Assert effective endpoint and test namespace before writes. Test fresh schema, second boot, previous supported schema, checksum mismatch, interrupted migration and concurrent startup. Never change an applied migration. Validate the migration ledger and fail closed on incompatible schema.
- Seed disposable threads, grants, files and workflow checkpoints. Use powershell/tests/Test-RestoreDrill.ps1 after reviewing its inputs. Restore to a separate isolated target, compare counts, content digests and access policy. Record recovery time and last recoverable event. Rehearse rollback with the previous compatible binary.
- Exit when cold boot, offline behavior, restore and teardown have independent receipts. A version command alone cannot satisfy readiness.

### Step 2 — One complete agent turn • runtime and clients

- Create a test workspace, select a configured model, send a unique marker and request its return. Capture time to first visible token, final response, usage and one persisted turn. Reload from another supported client. Repeat with a read-only tool using an exact fixture value unavailable in the prompt.
- Repeat with a disposable write needing approval. Deny, expire, change arguments, revoke membership, approve once and replay the request. Compare file digest, audit event, model response and run state. Unauthorized variants must leave the digest unchanged.
- Disconnect before first token, mid-frame, after tool dispatch and after final commit. Reconnect from the last observed position. Deduplicate replayed positions, reject unrelated run IDs, surface gaps and resync from durable state. Test EOF without a terminal event against the backend contract before changing synthetic end behavior.
- Fix A03 with the existing run repository and error types. Preserve original error plus persistence failure. Reconcile interrupted runs through the existing lifecycle owner. Keep pending approval distinct from failure. Race cancellation against completion repeatedly.
- Exit when UI, API and fresh reads agree for success, failure, cancellation and pending approval, with no repeated effect or leaked worker.

### Step 3 — Plugin upgrades and permissions • SDK and plugin host

- Reproduce A02 on a disposable package. Stage on the same filesystem, validate manifest, identity, version, integrity and permissions before swapping. Serialize upgrades per ID. Compute retained grants by intersection and require explicit approval for additions.
- Use existing activation persistence and recoverable package staging. Preserve the previous version until activation commits. On failure restore the prior package and state, report both primary and rollback errors. Reconcile interrupted swaps on startup before dispatch. Never discard a backup solely because it exists.
- Test missing source, partial copy, locked destination, state read/write failure, simultaneous upgrades, interruption after each rename, failed activation and recovery twice. Assert one active version, matching state, no elevated grants and no invocation while disabled.
- Trace built-ins and external plugins through the same permission and observability boundaries. Keep changes to shared SDK minimal and test old manifests. Require parity evidence before retiring legacy paths.

### Step 4 — Provider, tools and memory • separate plugin owners

- For each enabled provider and supported protocol test discovery, model selection, streaming, structured arguments, usage and cancellation. Exercise malformed frames, missing key, denied access, quota, timeout before and after partial output, unsupported capability and fallback policy. Verify bounded retries and cost attribution. Never silently switch data residency or model.
- Expand the tool-family cases in tests/agent-evals/tools-providers-coverage.md to each registered operation. Test valid schema, invalid schema, permission denial, approval, timeout, cancellation, duplicate request and oversized output. Use disposable resources and check actual effects. Ensure plugin disable removes discovery and execution.
- Seed two workspaces with contradictory facts and unique markers. Test provenance, retrieval rank, update, deletion, compaction, restart and export. Verify no retrieval across scopes or after deletion including caches and indexes. Use existing migration and indexing owners for changes.
- Exit with a supported-mode table and explicit reasons for unavailable integrations. No silent fallback to fixture output.

### Step 5 — Delegation and long-running work • orchestration

- Run one parent with two independent children and a dependent synthesis task. Check child permission intersection, remaining budget, workspace, deadlines, event ordering and provenance. Force an invalid dependency cycle, child timeout, duplicate completion, parent cancellation and exhausted budget. No orphan work or double counting.
- Schedule one test workflow spanning a restart and approval pause. Exercise concurrent workers, lease expiry, stale completion, clock change, missed occurrence and daylight-saving boundary. Require one logical execution per scheduled occurrence, documented catch-up policy and no repeated external send.
- Exercise ticket assignment, channel delivery, bot modes and project membership using workbook W rows. Revoke delegated authority while queued. Verify cancellation and history after reconnect. Keep proactive actions opt-in and learning proposals reviewable with measured rollback.

### Step 6 — Evaluation and optimization • quality and performance

- Keep replay deterministic. Add isolated observation through the real public API to the existing harness. Validate schema, redact records before writing, reject missing evidence, require explicit provider opt-in and cost ceilings. Separate live grades from replay and generated cases. Review every new cassette.
- Build held-out tasks with known outputs for retrieval, multi-step tool use, coding, research citations, refusal, clarification, recovery and delegation. Score task result, valid evidence, policy compliance, time, cost and unnecessary actions separately. Compare identical model revisions and inputs over repeated trials. Report numerator, denominator and uncertainty. No automatic promotion from a single judge.
- Baseline cold and warm runs separately. Proposed pilot loads are one user, half configured capacity, capacity and overload in an isolated environment. Repeat each scenario three times with fixed fixtures. Record sample size, p50/p95/p99 first token and completion, tokens per second, queue delay, CPU, memory, DB calls per turn, pool wait, worker count, cancellations and cost per accepted result. Avoid tail claims from tiny samples.
- Profile before changing code. Address A08 first if confirmed. Then test bounded event buffers and slow consumers, unnecessary history reads, repeated schema serialization, provider connection reuse and query plans individually. Cache only with tenant, permission and revision isolation plus invalidation tests. Batch UI paints without dropping terminal frames. Do not tune by increasing timeouts.
- Agree on service objectives after the baseline. Proposed review trigger is a repeatable 10% p95 or memory regression at matched throughput. Reject any correctness, isolation or budget regression. Soak across scheduled runs and restarts, verify resources return to baseline after drain and publish before/after measurements with hardware and model details.

### Step 7 — Release, documentation and support • independent reviewer

- Make publication depend on same-SHA verification, format, dependency audit, platform builds, isolated integration and extracted-package smoke. Promote the verified artifact by digest. Test a deliberately failing candidate in an unpublished rehearsal and prove no upload. Verify checksums, dependency licenses, SBOM, signatures and upgrade instructions.
- Document fresh installation, configuration precedence, model onboarding, plugin permission prompts, workspace isolation, supported clients, backup/restore, monitoring, failure codes, cancellation, incident response, upgrade and downgrade. Run each quickstart from a clean environment. Keep docs/HONEST_STATUS.md and feature matrix aligned with receipts.
- Release to an internal canary first. Compare error rate, latency, cost and recovery with baseline. Stop rollout on unauthorized access, duplicate side effects, lost state or unreconciled runs. Drain new work, preserve evidence, revert the artifact and verify compatibility before resuming. Restore data only through the reviewed recovery procedure.
- Publish a reproducible benchmark and known limitations. Comparative leadership requires equivalent public tasks, model budgets, hardware and independent reproduction.

## 4. Continuous multi-agent operating procedure

| Work lane | Exclusive edit scope | Handoff |
|---|---|---|
| Coordinator | backlog, interface decisions, merge queue | freeze base, assign disjoint files and serialize Cargo |
| Runtime | agent run and stream lifecycle | transition table and fault receipts to clients |
| Contracts | SDK, host registry and activation | versioned contract to plugin owners |
| Storage | Rust persistence and append-only migrations | isolated restore and migration evidence |
| Plugins | one plugin family per worker | supported modes, effects and denial cases |
| Clients | frontend, desktop or terminal per worker | screenshots and transcript parity |
| Release | packaging, operations and approved CI work | artifact digests and rollback drill |
| Independent QA | black-box cases and evidence review | release verdict, untested rows and blockers |

Assign one writer per shared file including Cargo.lock, SDK, schema ledger and generated inventories. Do not run multiple Cargo jobs even across worktrees. Coordinate the isolated test service exclusively. A worker encountering an overlapping change reports the dependency and continues independent tests. Never stash or reset someone else's work. Rebase reviewed patches, rerun affected consumers, then rerun the complete candidate gates. Guard exceptions require explicit human authorization.

**Reusable assignment**

> Take issue [ID] at [SHA] in [owned paths]. Read applicable instructions and trace callers. Reproduce with a failing case and record the actual result. Make the smallest owner-level correction. Test success, denial, interruption and recovery as applicable. Update the relevant documentation. Return changed paths, exact commands, exit codes, counts, sanitized evidence, remaining risks and rollback. Do not edit another lane, live settings or verification policy. Ask the coordinator for the Cargo slot.

**Receipt fields** — case ID, method/path or command, advertised variant, actor, profile, source SHA and diff digest, setup, expected result, observed result, effect count, restart result, teardown, command, exit, counts, evidence location, owner, independent reviewer and date. Use UNRUN, BLOCKED, FAIL or PASS. Report required PASS divided by all required cases, plus separate blocked and unrun counts. Invalidate affected receipts on source or configuration changes. Never convert test-file counts into a product readiness percentage.

## 5. Verification sequence

Use PowerShell from repository root. Run each command separately, capture the exit immediately and diagnose before promotion. Reserve the build slot. Verify the pinned toolchain and the isolated runner prerequisites first.

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
cargo fmt --all -- --check
cargo check --workspace --all-targets -j 1
cargo rustc --workspace --all-targets -j 1 -- -D warnings
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS='-D warnings'
cargo doc --workspace --no-deps -j 1
cargo check -p phoenix-cli --no-default-features -j 1
./powershell/tests/Run-IsolatedDbTests.ps1 -Command 'cargo test --workspace -j 1'
node --test tests/agent-evals/**/*.test.mjs
node --test scripts/packaging/production-build.test.mjs
```

Check the prescribed cargo rustc invocation against the pinned CLI. If Cargo rejects multiple targets with trailing flags, retain that failure and seek a reviewed gate correction. Never silently substitute a narrower build. Add each changed feature combination with its intended no-default-features configuration. Inspect the repository integrity checks and ratchets. Assert nonzero expected test counts by suite, including doctests where applicable. From frontend run bun run verify, bun run build and bun run test:e2e on the isolated stack. Follow with the workbook, recovery, load and release drills.

## 6. Audit run record

- Windows host, default workspace features and all targets. cargo check --workspace --all-targets -j 1 exited 101 with C:\phx-t (lock access denied) and 101 with C:\workspace\phx-t (directory creation denied). A relative .tmp\phx-t retry began compiling proc-macro2. No successful Rust result is claimed.
- From frontend, node --test tests/unit/phoenix/phoenix.test.mjs exited 1 before the fix (46/48) and 0 after (48/48). bun run typecheck exited 66 without diagnostic. node node_modules/typescript/bin/tsc --noEmit exited 0.
- From root, node --test tests/agent-evals/**/*.test.mjs exited 1. A repeat with --test-reporter=tap confirmed 92/93. The inventory test detected uncovered test fixtures. The combined replay and packaging run initially returned 97/98 three times while the written gap format and count were corrected. Final node --test --test-reporter=tap tests/agent-evals/**/*.test.mjs scripts/packaging/production-build.test.mjs exited 0 with 98/98 and zero skipped after correcting the provider/format count to 60. No test assertion changed to allow the fixtures.
- No Rust code was changed by this audit. Remaining Rust gates, database, live providers, packaged startup, browser journeys, soak, rollback and release rehearsal remain unverified. No release approval.


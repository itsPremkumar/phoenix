> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

## B8. Quality gates and CI policy

The repository's CI must run the same essential checks developers are expected
to run locally. Pin toolchains and package managers; do not let local and CI
commands silently differ.

### B8.1 Rust required gates

Use the actual workspace and documented feature matrix. A typical baseline is:

```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build --workspace --release --locked
cargo doc --workspace --no-deps --locked
cargo deny check
```

Important:

- `--all-features` is appropriate only if the features are designed to be
  enabled together. If not, define and run an explicit, reviewed feature/target
  matrix; do not omit feature testing.
- Run integration tests that require SurrealDB, Wasmtime, OS processes, or
  external services using deterministic local test fixtures/containers where
  possible.
- For supported platforms, run the relevant target matrix. A Windows-only path
  does not prove Linux/macOS behavior and vice versa.
- Use `RUSTDOCFLAGS="-D warnings"` when public docs are expected to be
  warning-free and the toolchain permits it.
- Run security/dependency checks on the lockfile and review exceptions.
  `cargo deny` can check advisories, licenses, bans, and sources; keep its
  policy file committed.

### B8.2 TypeScript / React required gates

Define explicit package scripts with equivalent checks and run the repository's
chosen package manager consistently. Example script names:

```bash
<package-manager> run typecheck
<package-manager> run lint
<package-manager> run test
<package-manager> run build
```

Also run formatting checks, UI/component tests, API/IPC contract tests, and
production bundle analysis when the task touches those areas. A successful
bundler build does not replace `tsc` type checking.

### B8.3 Integration and system gates

- Plugin manifest validation and compatibility tests.
- Plugin capability authorization and sandbox resource-limit tests.
- Host startup/shutdown, plugin crash isolation, cancellation, hot reload, and
  rollback tests.
- SurrealDB migration, query correctness, tenancy isolation, transaction,
  pagination, and live-query lifecycle tests.
- API/IPC schema compatibility tests.
- End-to-end workflows for agent planning, tool use, memory persistence, plugin
  failure, permission denial, and user cancellation.
- Long-running soak tests for memory leaks, task leaks, unbounded queues, retry
  storms, and reconnect behavior.

### B8.4 No bypasses or false success

Forbidden practices:

- `#[allow(...)]`, `#[expect(...)]`, `@ts-ignore`, `@ts-nocheck`,
  `eslint-disable`, `prettier-ignore`, or blanket lint suppression to silence a
  real issue.
- `--cap-lints`, `-A warnings`, `--no-verify`, `--skip`, `--ignore-scripts`,
  `skipLibCheck` as a blanket escape, ignored failing tests, or replacing a test
  with a placeholder assertion.
- Catching an error and returning success/empty data solely to satisfy a test.
- Marking a flaky test as ignored rather than diagnosing the race or
  nondeterminism.
- Commenting out failing code or feature-gating it out of CI to create a green
  run.
- Running only a narrow check and reporting the entire system as validated.

If a tool emits a false positive, first verify it, reduce the affected surface,
fix the root cause if possible, and document an explicit, narrow, time-bounded
exception outside the code suppression path. The default is to fix, not
silence.

### B8.5 Phoenix gate map

For Phoenix, the repository's root `AGENTS.md` is the authoritative command and
feature matrix. The local `lefthook` pre-push sequence is serialized and runs
the complete frontend verification profile, blocking dependency-cruiser
architecture checks, PowerShell contract tests, endpoint and secret drift
checks, documentation consistency checks, and the changed-scope Rust gate. The
Rust gate compiles the workspace, checks changed Rust files with rustfmt, and
runs tests through `powershell/tests/Run-IsolatedDbTests.ps1` against the
isolated external SurrealDB service.

The pull-request workflow remains the full release-quality authority. It runs
the pinned Windows and Linux Rust/frontend/integration matrix, security audit,
format gate, hardcode and SurrealQL checks, plus documentation consistency on
every pull request. Keep the docs workflow unfiltered by file paths when its
status is required by branch protection. Never claim the local hook replaces
the full matrix.

SurrealDB tooling follows Phoenix's single-schema-authority policy. Use the
pinned offline `surreal validate` gate for static parser checks and the
isolated external-store runner for runtime tests. Treat current LSP diagnostics
as advisory until version and migration-format compatibility are established.
Do not add SurrealKit `sync`, `rollout`, or `test` to the pipeline because they
introduce a second schema application path. Record tool limitations in the
project's SurrealDB skill and architecture reference rather than suppressing
diagnostics.

## B9. Testing strategy

Use a test pyramid, but do not rely on unit tests alone for
plugin/runtime/database boundaries.

### B9.1 Unit tests

Test pure domain logic, state transitions, validators, scheduling decisions,
permission policies, query builders, serialization, and error mapping. Tests
should be deterministic and not depend on internet services or wall-clock timing
unless deliberately testing those behaviors.

### B9.2 Property and fuzz testing

Use property tests for parsers, IDs, manifest validation, state machines,
pagination, schema conversions, and serialization invariants. Fuzz untrusted
parsers and plugin payload boundaries where practical. Fuzzing complements, but
does not replace, deterministic regression tests.

### B9.3 Contract tests

Test every plugin SDK capability and event schema from both host and plugin
perspectives. Ensure incompatible versions are rejected clearly. Keep golden
protocol fixtures for documented wire formats, with intentional updates
reviewed.

### B9.4 Integration tests

Test real SurrealDB behavior, transactions, query plans where stable assertions
are possible, plugin sandbox limits, host capabilities, process lifecycle,
cancellation, and HTTP/provider adapters. Keep tests isolated from production
credentials and real user data.

### B9.5 End-to-end and resilience tests

Test user workflows across React -> backend/IPC -> plugin host ->
SurrealDB/provider and back. Inject provider failures, plugin timeouts,
permission denial, malformed payloads, database restarts, and cancellation.
Confirm that recovery does not duplicate side effects or leak resources.

### B9.6 Performance regression tests

Keep stable representative workloads for critical paths. Use statistical
thresholds and environment-aware tolerances; avoid noisy microbenchmark gates
that frequently fail for irrelevant reasons. Track major regressions in
p95/p99 latency, memory growth, throughput, bundle size, and database rows
scanned.

### B9.7 Test-quality audit

A green suite is not a good suite until its strength is checked.

- Add property tests for reducers and state machines (for example SSE reducers, transcript windows): `sum(counts) == total`, terminal state is immutable, exactly one active lease, a crash yields `interrupted` and is never replayed.
- Prefer mutation score over coverage percentage; run mutation testing as a coverage-honesty check where practical (`cargo-mutants` for Rust, Stryker for TypeScript), never as the only gate.
- Assert behavior, not source text. `source.indexOf(...)` style tests pass while behavior breaks.
- Hunt for test-quality defects: test files with no target, suites not wired into CI, `assert!(true)`, and green no-op harnesses.
- Discovery techniques: property-based action sequences, fuzzing (for example double-click during an async operation), differential runs across the viewport/theme/locale matrix, auto-bisection, and a failure bundle (accessibility tree + diagnostics + screenshot + diff + logs + trace).

## B10. Security and supply-chain requirements

- Keep dependencies necessary, maintained, versioned, and reviewed. Prefer
  crates/packages with a clear security and release history.
- Commit lockfiles for applications and use locked CI builds.
- Audit Rust advisories, licenses, duplicate versions, and registry/git
  sources; review exceptions.
- Review TypeScript package scripts and install hooks. Do not run unknown
  postinstall/build scripts without understanding them.
- Pin CI actions and external build dependencies to reviewed versions/immutable
  references where practical.
- Never commit API keys, model credentials, session tokens, signing keys, or
  user data. Use a secret store and narrowly scoped secret-read capability.
- Redact secrets from logs, traces, crash reports, error messages, and plugin
  diagnostics.
- Validate paths against traversal/symlink escapes; validate URLs and block
  unintended private-network access when a feature fetches remote resources.
- Protect against SSRF, command injection, path traversal, deserialization
  abuse, prompt injection, confused-deputy plugin calls, and denial-of-service
  through huge payloads or recursive structures.
- Apply authentication and authorization in the backend for every privileged
  operation.
- Audit capability grants and sensitive tool invocations with actor, plugin,
  operation, scope, and correlation ID. Do not log secret values.
- Provide a secure update path for Phoenix and plugins, including integrity
  checks and rollback.
- Maintain a threat model for plugin installation, runtime tool execution,
  model output, memory retrieval, remote provider calls, and UI extension
  loading.

## B11. Code reuse and duplication elimination

### B11.1 Duplication audit

Search for repeated:

- Business rules and state transitions.
- API/IPC payload schemas and validators.
- SurrealQL queries and mapping logic.
- Retry/timeout/backoff behavior.
- Provider/model routing and token accounting.
- Plugin permission checks and lifecycle logic.
- Logging, error mapping, and telemetry fields.
- React hooks, data fetching, formatting, and UI state transitions.
- Configuration defaults and feature flags.

### B11.2 When to extract shared code

Extract a shared capability when:

- Multiple consumers need the same stable semantics.
- There is one authoritative owner for the rule.
- The contract can be named and tested independently.
- The abstraction removes duplicated behavior without coupling unrelated
  features.

Do not extract when:

- Similar-looking code has different business meaning or lifecycle.
- A shared helper would require many booleans/options to support unrelated
  behaviors.
- The abstraction is used by only one caller and makes that code harder to
  understand.
- It creates cross-plugin private dependencies or a circular import.

### B11.3 Canonical ownership pattern

A capability should have one implementation, one contract, and multiple
callers. Callers should not fork logic. Keep adapters thin; keep domain policy
centralized; keep plugin-specific policy owned by its plugin. A shared helper
must not become an unowned dumping ground.

### B11.4 Duplication-removal protocol

For every duplicated behavior:

1. Document the existing callers.
2. Identify intentional behavioral differences.
3. Establish the canonical owner.
4. Add parity tests.
5. Migrate callers incrementally.
6. Preserve one active writer.
7. Verify compatibility.
8. Remove obsolete paths only after the required evidence and gates.

Never remove a component solely because it looks duplicated. Never replace an
existing framework with a newly invented one without a concrete architectural
necessity.

## B12. Refactoring workflow for an existing, imperfect Phoenix codebase

Perform an incremental, evidence-based refactor. Do not rewrite the entire
repository in one pass.

### Phase A - discover and map

1. Inventory crates, frontend packages, plugins, DB code, APIs/IPC, tests, and
   CI.
2. Draw the dependency graph and plugin/capability map.
3. Identify the canonical implementation for repeated capabilities.
4. Record current compile/test failures without hiding them.
5. Scan for unsafe code, lint suppressions, `any`, unchecked casts, TODO
   placeholders, panics, unbounded queues, blocking async work, raw query
   interpolation, and privileged plugin access.

Useful search targets (adapt to the repo; search output is evidence, not an
automatic verdict):

```bash
rg -n 'unsafe|allow\(|expect\(|todo!|unimplemented!|unwrap\(|panic!|transmute|extern "' .
rg -n '@ts-ignore|@ts-nocheck|eslint-disable|\bany\b|as unknown as|new Function|eval\(' .
rg -n 'SELECT \*|format!\(.*SELECT|unbounded_channel|spawn_blocking|block_on|std::process::Command' .
```

### Phase B - establish a green, honest baseline

1. Pin or document tool versions.
2. Add/verify workspace-level no-unsafe and strict lint policies.
3. Add/verify TypeScript strict settings.
4. Run existing checks and record all real failures.
5. Fix failures at the source; do not suppress them.
6. Put the full required checks in CI.

For a large legacy codebase, establish a short-lived migration plan with clear
ownership and file/module boundaries. New code and every touched module must
meet the strict policy immediately. Reduce the remaining legacy debt
continuously; do not create a permanent "legacy warning" allowance that makes
the quality bar meaningless.

### Phase C - architecture repair

1. Establish plugin SDK/contracts and host capability boundaries.
2. Remove private cross-plugin imports and cyclic dependencies.
3. Centralize shared domain rules and adapters.
4. Define plugin-owned DB schema/migrations and access scopes.
5. Replace arbitrary native plugin loading with trusted compiled-in modules or
   a sandboxed runtime.
6. Add lifecycle, authorization, cancellation, resource budgets, and telemetry.

### Phase D - correctness and maintainability

1. Replace stringly typed states with domain types/discriminated unions.
2. Fix error propagation and remove production panic/unwrap paths.
3. Add runtime validation at trust boundaries.
4. Remove duplicated query, retry, permission, and state-transition code.
5. Reduce module complexity and clarify ownership.
6. Add unit, contract, and integration tests.

### Phase E - measured optimization

1. Profile real agent workloads and frontend workflows.
2. Inspect SurrealDB query plans and row scans.
3. Fix highest-impact bottlenecks in order: algorithm/scan cost, network/DB
   round trips, blocking/concurrency, allocation/copy cost, UI render/bundle.
4. Re-run representative benchmarks and long-session soak tests.
5. Add regression checks for the improvements that matter.

### Phase F - final verification and report

Before declaring completion, run all required checks and report:

- What was inspected and changed.
- Architecture/ownership changes.
- Unsafe/bypass audit results.
- Tests and quality gates actually run, including exact pass/fail status.
- Benchmarks with before/after environment and numbers, or explicitly state
  that no performance benchmark was run.
- Known remaining issues and why they remain.
- Migrations/configuration/manual steps required.

Never claim "all optimized" or "zero bugs." State the scope that was actually
verified.

## B13. Required engineering output format

For every substantial Phoenix optimization task, produce:

1. **Findings:** evidence-based defects and bottlenecks, ordered by severity.
2. **Architecture impact:** affected plugins, capabilities, contracts, DB
   ownership, frontend features, and dependency directions.
3. **Implementation plan:** small ordered changes with expected behavior and
   risk.
4. **Changes:** code/config/tests/docs, not just recommendations, when
   implementation is requested and tools permit it.
5. **Verification:** exact commands and outcomes; no invented success.
6. **Performance evidence:** before/after metrics when performance changed.
7. **Follow-up risks:** migration, compatibility, deployment, or unresolved
   debt.

Do not produce broad generic advice when repository evidence is available.
Point to actual files/modules/functions and use precise changes. Do not edit
unrelated files just to make a refactor look larger.

## B14. Practical templates

### B14.1 Cargo root manifest template

Use only after checking the project's stable toolchain and workspace structure:

```toml
[workspace]
resolver = "2"
members = [
    "crates/*",
    "plugins/*",
]

[workspace.package]
edition = "2024"

[workspace.lints.rust]
unsafe_code = "forbid"
warnings = "deny"
unused_must_use = "deny"

[workspace.lints.clippy]
all = "deny"
pedantic = "warn"
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
```

Every workspace package should inherit lints:

```toml
[lints]
workspace = true
```

Do not blindly copy the glob paths, edition, or resolver. Match the repository's
actual layout and MSRV. Verify all lint names against the pinned toolchain.

### B14.2 TypeScript strict baseline template

```json
{
  "compilerOptions": {
    "strict": true,
    "noImplicitOverride": true,
    "noImplicitReturns": true,
    "noFallthroughCasesInSwitch": true,
    "noUncheckedIndexedAccess": true,
    "exactOptionalPropertyTypes": true,
    "noPropertyAccessFromIndexSignature": true,
    "forceConsistentCasingInFileNames": true,
    "verbatimModuleSyntax": true,
    "isolatedModules": true,
    "noEmit": true
  }
}
```

Add options such as `noUncheckedSideEffectImports` only if supported by the
installed TypeScript version. Do not use this snippet to replace
framework/bundler-specific required settings.

### B14.3 Pull request / change checklist

- [ ] One clear problem statement and evidence.
- [ ] No first-party unsafe Rust introduced; `forbid(unsafe_code)` remains
      effective.
- [ ] No lint/type/test/compiler bypass introduced.
- [ ] Plugin contract, permission, lifecycle, and resource boundaries
      preserved.
- [ ] No duplicate business logic or unjustified abstraction introduced.
- [ ] No new cyclic dependencies or private cross-plugin imports.
- [ ] Runtime inputs validated at every trust boundary.
- [ ] SurrealDB values parameter-bound; queries projected, paginated, and
      measured where relevant.
- [ ] Async tasks, queues, retries, and resource use are bounded.
- [ ] Errors, cancellation, and shutdown are handled.
- [ ] Tests cover success, failure, permission denial, and boundary conditions.
- [ ] Required Rust and TypeScript gates pass.
- [ ] Performance claims are supported by reproducible measurements.
- [ ] Docs, migrations, and compatibility notes are updated.

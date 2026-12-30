# Phoenix repository instructions

## Start or resume development

1. Read the instructions for the paths you will touch. Inspect `git status --short`
   and `git rev-parse HEAD`. Preserve existing edits. Verify the branch, build,
   running processes and test target before relying on the
   [last handoff](docs/plans/PHOENIX_AGENT_HANDOFF.md). A recorded endpoint is never
   authorization to test against it.
2. For production work, use `docs/release/PHOENIX_PRODUCTION_MASTER_PLAN.md` in the repository
   root. Start with sections 21–23 for release blockers and integration order,
   then section 14 for the test procedure and sections 15–20 for feature cases.
   Use the [advanced implementation plan](docs/plans/PHOENIX_ADVANCED_IMPLEMENTATION_PLAN.md)
   for architecture and historical finding IDs. If a referenced plan is missing
   from a checkout, report the gap and continue work supported by available
   requirements. Treat historical diagnoses as hypotheses until rechecked.
3. Match the request to the [progress record](docs/plans/PHOENIX_DEVELOPMENT_PROGRESS.md)
   and [bug tracker](docs/plans/PHOENIX_BUG_TRACKER.md). Reuse existing IDs. For ongoing
   roadmap work, choose the highest-priority unblocked dependency. For a scoped
   request, stay within that scope. Plans, prompt templates and handoffs do not
   grant permission to publish releases, spend money or operate on live data.
4. Before editing, identify the owning plugin or infrastructure module, public
   caller, expected outcome, failure case and verification command. Reproduce
   defects on the current revision. If already fixed, verify the regression
   instead of adding a second implementation.

### Parallel work and integration

When parallel work is authorized, assign each worker a case ID, base revision,
exclusive write paths, acceptance checks and handoff requirements. One
integrator owns shared contracts, lockfiles and integration records. Serialize
Cargo commands across agents and worktrees. Reserve the isolated test service
for one coordinated run at a time. Use independent work for other agents
while those resources are busy.

Review diffs and rerun affected consumers on the integrated revision. Stage
only the reviewed scope, commit verified increments, and push the full verified
code to GitHub according to the mandatory commit-and-push workflow below.
Record the actual SHA and outstanding checks in the handoff. Never include
unrelated dirty edits or secret/scratch files.

## Mandatory commit and push after every change

Every AI agent working in this repository MUST treat clean commit and GitHub
push delivery as part of completing any code, script, configuration, or
documentation change:

1. **Commit and push every verified change.** After every completed change,
   inspect `git status --short` and `git diff`, verify the changed scope passes
   its required gates, commit the verified changes cleanly, and push the full
   committed code to GitHub. When `main` branch protection requires a pull
   request, push to the active PR/working branch targeting `main` and keep it
   synchronized so no verified work is left sitting uncommitted or unpushed.
2. **Pre-push verification is strong and mandatory — never bypass it.** Phoenix
   enforces strict pre-push verification (`lefthook` and
   `scripts/qa/pre-push-gate.mjs`: formatting, Clippy with `-D warnings`,
   workspace checks, Rustdoc with `-D warnings`, `--no-default-features`,
   isolated external SurrealDB tests, frontend typecheck/lint/tests/bundle,
   PowerShell contract tests and static analysis, SurrealQL checks,
   documentation checks, hardcode/PII sweeps, centralization literals, and
   integrity/bypass/strictness ratchets). Never bypass, disable, or weaken
   commit or push verification (`--no-verify`, `LEFTHOOK=0`, skipping checks,
   or weakening hooks/CI). Only correct, verified, working code may be pushed.
3. **Fix the root cause of every push error and re-push until clean.** If any
   error occurs while committing, running pre-push verification, or pushing to
   GitHub (compiler or Clippy diagnostics, formatting diffs, failing tests,
   stale frontend build artifacts, PSScriptAnalyzer violations, hardcode or
   literal violations, lockfile drift, or remote CI/branch errors), the agent
   MUST:
   - diagnose and fix the underlying root cause in source (never mask, silence,
     or suppress the failure),
   - re-run the affected verification gates until exit code `0`,
   - commit the verified fix cleanly, and
   - re-run the full verified `git push` until the complete codebase pushes to
     GitHub with exit code `0`.
4. **Preserve safety and serialization rules during commit and push.**
   - Never commit secrets, credentials, live operator files (`phoenix.toml`,
     `.env`, `operator.toml`), or untracked local scratch notes containing
     machine paths or PII. Live operator files may be edited locally when
     explicitly authorized by the user, with a backup taken first.
   - Serialize Cargo commands across agents (`-j 1` and a short space-free
     `CARGO_TARGET_DIR`) and ensure Cargo quiescence before pushing.
   - Report the exact pushed commit SHA, remote branch/PR, and verification
     commands with exit codes; if an external prerequisite genuinely blocks
     push or merge (such as elevation, credentials, or external contention),
     report the exact blocker instead of bypassing any gate.

## Database: no embedded engine

Phoenix uses a **single external SurrealDB server** as its only durable store.
Do not embed a database engine in this project.

- The durable store is the SurrealDB service reachable over `ws://` (normally
  `127.0.0.1:8000`), configured through `PHOENIX_SURREAL_ENDPOINT` /
  `[database.surreal]`. Production, tests, and local development all talk to
  that service; they never open an in-process database.
- Do **not** enable or add SurrealDB embedded-storage features: `kv-mem`,
  `kv-surrealkv`, `embedded-db`, or any equivalent in `Cargo.toml`,
  `[dev-dependencies]`, feature flags, or code. Do not add `mem://` or
  local-file datastore endpoints to make tests or runtime paths "work".
- No SurrealDB embedded-storage feature (`kv-mem`, `kv-surrealkv`,
  `embedded-db`) exists in any manifest today — do not add one in `Cargo.toml`,
  `[dev-dependencies]`, feature flags, or code, and do not reintroduce it to
  fix failing tests.
- Tests that need a store must use an isolated namespace/database on a real
  SurrealDB service, or be written as pure-logic tests with no datastore at all.
  Never enable an embedded engine just to make a test pass.
- Compiling the SurrealDB **Rust client SDK** into the binary is expected and
  unavoidable (all storage calls go through it). That is not an embedded
  engine; the rule above is about the storage engine, not the client library.

If a task appears to require an embedded database, stop and report the
conflict instead of adding the dependency.

## Strict architecture and implementation rules

These rules apply to new work and to code being changed. Preserve current
behavior and architecture unless the task explicitly requires a migration.

1. **No unexplained hardcoding.** Put environment-specific values, credentials,
   ports, timeouts, model/provider choices, and deployment settings in the
   existing typed configuration system. Keep stable domain constants as named
   constants in one owning module; document non-obvious values. Never duplicate
   a setting across source, scripts, and manifests when one canonical source can
   feed those consumers.
2. **Search before implementing.** Find existing APIs, services, adapters,
   utilities, configuration fields, and tests before adding a new one. Extend
   the established owner when it already provides the required behavior.
3. **One source of truth.** Keep each behavior, schema definition, policy, and
   runtime setting authoritative in one place. Remove duplicate logic when
   touching it, but do not combine unrelated components in a broad refactor.
4. **Respect workspace boundaries.** Place code in the crate and layer that
   owns its responsibility. Follow existing dependency direction and public
   APIs; do not reach into another crate's private implementation or introduce
   dependency cycles.
5. **Plugin-only backend feature architecture.** Every backend application
   capability—agent behavior, model/provider integration, tools, memory
   features, workflows, and external integrations—must be implemented and
   exposed through Phoenix's existing plugin host and plugin SDK contracts.
   Keep feature behavior in plugin crates; the host may compose, configure,
   authorize, discover, activate, supervise, and route plugins, but must not
   contain feature-specific business logic or hard-coded provider branches.
   Keep only generic platform infrastructure and stable shared contracts in the
   host. If a required capability has no suitable plugin contract, extend the
   canonical plugin SDK/host first, then implement the capability as a plugin.
   Never create a parallel plugin registry or bypass plugin lifecycle,
   permissions, configuration, or observability. When changing legacy backend
   feature code, do not expand host-level feature logic; migrate it through the
   existing plugin boundary within the task's scope. Do not force low-level
   shared infrastructure into artificial plugins.
6. **Build reusable components at real boundaries.** Share code when multiple
   callers need the same behavior or an existing module owns it. Prefer small,
   cohesive APIs with explicit inputs and outputs. Do not introduce generic
   frameworks, wrappers, or extension points solely for hypothetical reuse.
7. **Isolate external integrations.** Keep vendor SDKs, network protocols,
   operating-system calls, and provider-specific formats behind the existing
   adapter boundary where one exists. Keep domain behavior independent of
   provider details and make replacement possible without duplicating business
   logic.
8. **Use SurrealDB skills for SurrealDB work.** Read `.agents/skills/phoenix-surrealdb/SKILL.md`
   and the relevant official SurrealDB skill before changing queries, schemas,
   migrations, or database operations. Phoenix's external-server-only rule,
   pinned versions, and migration runner remain authoritative; do not introduce
   embedded storage, another migration authority, or a JS/Python SDK for the
   Rust persistence path.
9. **Strict compiler integrity.** Fix compiler, formatter, and Clippy findings
   at their cause. Never hide diagnostics, exclude production paths from
   verification, weaken gates, or use unsafe constructs to bypass ordinary
   compiler errors. Follow the detailed Rust rules and exact gates below.
10. **Preserve behavior and verify boundaries.** Trace callers, side effects,
    persisted data, and failure handling before changing shared behavior. Add
    or update tests for the contract being changed, including relevant error
    paths. Never weaken existing assertions or replace a required real
    integration with a mock.
11. **Avoid speculative and dead code.** Do not add unused configuration,
    fallback paths, dependencies, compatibility layers, or abstractions for
    hypothetical future needs. Remove code proven obsolete in the area being
    changed; keep unrelated cleanup separate and reviewable.
12. **Make failures diagnosable and safe.** Preserve typed errors and add
    actionable context at boundaries. Use existing structured logging and
    telemetry; do not swallow errors or log credentials, tokens, prompts, or
    sensitive database contents.

## Evidence and verification

For a user-facing behavior change, exercise Phoenix through its normal client.
Define the expected result independently, observe the run and tool events,
then verify the answer, persisted state or external effect. For example, ask
Phoenix to research a fact, confirm that search and extraction ran, and open
the cited source to check the answer. A tester's own search cannot demonstrate
Phoenix's tool use.

Keep replay, scripted browser runs, real provider tests and packaged release
tests separate. Use synthetic workspaces and authorized sandbox integrations.
Check denial, cancellation, retries and restart where applicable. After a fix,
repeat the original scenario and a changed input. If a prerequisite is missing,
record the blocked case and continue independent checks. Never count an
unrun case as passed.

For roadmap changes, link sanitized evidence in the existing
[live test results](docs/plans/PHOENIX_LIVE_TEST_RESULTS.md). Include the revision and
local changes, profile, case ID, expected and observed outcome, commands,
exit codes and counts. Update the [performance baseline](docs/plans/PHOENIX_PERFORMANCE_BASELINE.md)
for measured optimizations and [release checklist](docs/plans/PHOENIX_RELEASE_READINESS.md)
only for profiles actually verified. Use the handoff to identify the next
action and unresolved risks. Keep generated status files under their generator.

- Do not claim success from source reading alone: run the relevant gate
  (`cargo check`/`cargo test`, frontend `tsc`/unit tests, runtime probes) and
  report the exact command and result.
- Never weaken or delete tests or gates to make them pass. If a test premise is
  stale, update it to the canonical behavior and say so explicitly.
- Do not commit secrets or live operator configuration. `phoenix.toml`, `.env`,
  and `operator.toml` may be edited locally when explicitly authorized by the
  user (take a backup first); propose patches when editing is not authorized.

## Strict Rust build integrity

The goal is to make the intended Phoenix code compile cleanly and to fix the
underlying causes of diagnostics. Do not make a build appear successful by
silencing, excluding, or bypassing code that should be compiled and checked.

- Never add broad or targeted `#[allow(...)]`, `#![allow(...)]`, `#[expect(...)]`,
  `RUSTFLAGS=-A...`, or `-Awarnings` to hide compiler or Clippy diagnostics.
  Do not lower lint levels with `warn`/`deny` overrides to get a green result.
- Do not use `cfg` attributes, Cargo features, target selection, module removal,
  or build-script changes just to exclude a failing production path from the
  verification build. Feature-specific code must still be checked in its
  intended feature configuration.
- Do not introduce `unsafe`, raw-pointer/FFI shortcuts, unchecked operations,
  `transmute`, `unwrap_unchecked`, `unreachable_unchecked`, or similar
  constructs to work around type, borrow, lifetime, or API errors. Use unsafe
  only when the feature itself requires a documented, reviewed unsafe boundary;
  it never resolves ordinary compiler errors.
- Do not skip, ignore, delete, weaken, or edit tests/gates solely to make a
  failing check pass. Do not replace real integration behavior with mocks or
  embedded storage when the test is meant to cover the real external service.
- Do not use `cargo fix`, generated-code edits, dependency patches, or version
  overrides as blind workarounds. Review every resulting change and retain it
  only when it corrects the source-level cause and preserves intended behavior.
- Do not claim a full successful build from a partial command. Run and report
  the exact applicable commands, feature set, target, and exit result. If a
  check cannot be run, state what remains unverified and why.
- Existing suppressions or unsafe blocks are not automatically authorized as
  precedent. When touching them, remove unnecessary ones; any necessary narrow
  exception must explain the specific diagnostic/safety invariant and scope.

### Forbidden constructs (checklist)

Never introduce, and remove when touching:

| Category | Forbidden |
|---|---|
| Lint suppression | `#[allow(...)]`, `#![allow(...)]`, standing `#[expect(...)]`, `#[warn]`/`#[deny]` overrides that lower a level, `RUSTFLAGS=-A...`, `-Awarnings` |
| Unsafe / UB shortcuts | `unsafe` without a justified FFI boundary, `transmute`/`transmute_copy`, raw-pointer deref for convenience, `from_raw_parts`/`set_len`/`assume_init` to dodge type errors, `unwrap_unchecked`, `unreachable_unchecked`, `static mut`, `mem::zeroed`, `downcast_unchecked` |
| Panic / swallowed errors | `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `let _ = <fallible>;`, `.ok()` on a must-handle error, `.unwrap_or_default()` on a failed read, `catch_unwind` as a fix |
| Build exclusion | `#[cfg(...)]`, Cargo feature/target selection, module deletion or build-script edits whose purpose is to keep failing code out of the verification build; `debug_assert!` in place of `assert!` for real invariants |
| Build / dependency hacks | blind `cargo fix`, hand-edited generated code, `[patch]`/`[replace]`/version override to dodge an error, `RUSTC_BOOTSTRAP=1`, `-Z` flags on stable |
| Test weakening | edited assertions, deleted/skipped tests, `#[ignore]`, `-- --skip`, filters that match no test, `--no-fail-fast` read as success, mocks/embedded storage replacing the real external service |
| Exit / output hiding | `\| Out-Null` on a checked command, unchecked `$LASTEXITCODE`, `-ErrorAction SilentlyContinue` on failures, `\|\| true`, `skip_children=true` in a format gate |
| Frontend | `@ts-ignore`, `@ts-expect-error`, `as any`, `as unknown as T`, non-null `!`, `eslint-disable`, committed `debugger` |
| Process | `git commit --no-verify`, `git push --no-verify`, `LEFTHOOK=0`, killing a hung service to hide the hang, restart loops masking a wedge, raising timeouts to hide slowness |

### Required evidence per change

1. State the exact command, feature set, target and **exit code** for every gate
   you ran: `cargo check`, `cargo clippy -- -D warnings`, `cargo test` (or
   `cargo nextest run`) with a short, space-free `CARGO_TARGET_DIR` (resolver
   default `%TEMP%\phoenix-target` via `PHOENIX_TARGET_DIR`; `C:\phx-t` on this
   host) and `-j 1`.
2. Test counts must be asserted, not assumed: a filter that matches nothing is a
   failure, not a pass. DB-backed tests run against the isolated test store
   (`powershell/tests/Run-IsolatedDbTests.ps1`), never against the live store and
   never replaced by embedded storage.
3. Every feature configuration touched must still compile in its intended
   configuration (`--no-default-features --features <x>`), not merely the default.
4. If a gate cannot run, say exactly what remains unverified and why. A partial
   command is never reported as a full build.

### Ratchet policy

- Baseline (2026-12-06, historical ratchet origin): **137 `unsafe` sites, 1,177
  `allow`/`expect` attributes**. Current measured ratchet source of truth:
  `scripts/integrity/integrity-baseline.json` (measured 2026-12-24, `crates/**/*.rs`):
  **102 `unsafe` sites, 157 `allow`/`expect` attributes**. Neither count may
  increase; every touched crate should reduce its own count or justify each
  remaining item in review.
- `cargo geiger` reports unsafe usage per crate; thresholds only lower.
- Crates with no FFI need get `#![forbid(unsafe_code)]`.

### Unsafe review format

Every retained `unsafe` block carries a `// SAFETY:` comment stating the exact
invariant, why the surrounding code establishes it, and the scope it covers. It
lives behind a safe API whose contract is tested. A panic, a wrong cast, or a
borrow error is never resolved with `unsafe`.

### Strict compiler and Clippy matrix

Zero warnings is a gate, not a goal. Both `rustc` and Clippy must be clean on the
workspace at `-D warnings`; dependency warnings are excluded by Cargo's
`--cap-lints` and must be reported (not silenced) when seen.

**rustc lints** (workspace table; `deny` = build failure):
`unsafe_op_in_unsafe_fn`, `unused` (all), `noop_method_call`, `non_ascii_idents`,
`ffi_unwind_calls`, `future_incompatible`, `let_underscore_drop`;
`warn`: `unused_qualifications`, `unreachable_pub`, `missing_debug_implementations`,
`macro_use_extern_crate`, `meta_variable_misuse`, `missing_abi`, `rust_2018_idioms`,
`explicit_outlives_requirements`, `trivial_casts`, `trivial_numeric_casts`,
`unused_lifetimes`, `unused_macro_rules`, `variant_size_differences`.

**Clippy groups**: `all` and `pedantic` at warn minimum, escalated to deny by the
final gate; `nursery` only via an explicit reviewed list; `cargo` on publishable
crates. Restriction lints are opted in one by one (below), never wholesale.

**Clippy lints that are `deny` from day one**:
`unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `dbg_macro`,
`mem_forget`, `undocumented_unsafe_blocks`, `suspicious_operation_groupings`,
`lossy_float_literal`, `multiple_unsafe_ops_per_block`.

**Ratchet lints** (`warn` now, `deny` when the count is zero):
`as_conversions`, `cast_possible_truncation`, `cast_precision_loss`, `cast_sign_loss`,
`wildcard_imports`, `else_if_without_else`, `cognitive_complexity`,
`too_many_arguments`, `too_many_lines`, `indexing_slicing`, `integer_division`,
`exit`, `print_stdout`, `print_stderr`.

**Rustdoc gate** (PowerShell):
`$env:RUSTDOCFLAGS = "-D warnings"; cargo doc --workspace --no-deps --locked -j 1`
(broken/private intra-doc links are denied by the `-D warnings` flag; no
workspace-table rustdoc lint entry exists today).

**Thresholds** live in `clippy.toml` (argument/line/complexity limits), never as
inline allows. A lint level lives in exactly one place: the workspace table.

**Exact gates (one Cargo command at a time, with a short space-free
`CARGO_TARGET_DIR` and `-j 1`; this host uses `C:\phx-t`)**:
```powershell
$env:CARGO_BUILD_WARNINGS = "deny"
cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS = "-D warnings"
cargo doc --workspace --no-deps --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
```
`CARGO_BUILD_WARNINGS=deny` uses Cargo's warning-denial setting, supported by
the pinned Cargo version; it applies to workspace crates while Cargo continues
to cap dependency lints. `cargo rustc` is package/target scoped and does not
accept `--workspace`; the workspace `cargo check` above is the supported
warning-denying rustc gate. The final command keeps the CLI's no-default-feature
configuration in the strict matrix.

## Phoenix Guard

| Category | Prohibited |
|---|---|
| Compiler bypasses | `--cap-lints allow`/`warn` on workspace code, `--force-warn`, `-A` lint suppression, unapproved `-Z` flags, `RUSTC_BOOTSTRAP=1`, unapproved custom rustc or compiler wrappers (sccache is the one approved wrapper, via `Enable-Sccache.ps1`), disabling warnings, injecting flags to weaken checks |
| Lint suppression | `#[allow]`, `#![allow]`, `allow(warnings)`, `#[expect]`, weakening `#[deny]`, removing `#[forbid]`, lowering Clippy levels, `cfg_attr`-conditional suppression |
| Unsafe code | New `unsafe {}` / `unsafe fn` / `unsafe impl` / `unsafe trait` / `unsafe extern` / `unsafe static`, never to bypass borrow, lifetime, or type errors; every retained FFI site needs its SAFETY invariant, one operation per block, a safe wrapper, and a test |
| Dangerous memory operations | Outside a reviewed FFI boundary crate: `transmute`, `transmute_copy`, `zeroed`, `ptr::read`, `ptr::write`, `ptr::copy`, `ptr::copy_nonoverlapping`, `slice::from_raw_parts(_mut)`, `str::from_utf8_unchecked`, `Box::from_raw`, `Arc::from_raw`, `Rc::from_raw`, `Pin::into_inner_unchecked` |
| Build manipulation | Unauthorized `.cargo/config.toml` edits, weakening `Cargo.toml` lint policy, removing workspace lint enforcement, weakening `RUSTFLAGS`/`CARGO_ENCODED_RUSTFLAGS`, compiler-wrapper changes, `build.rs` check disabling, profile weakening that hides errors (documented speed tuning stays allowed) |
| Test / verification manipulation | Deleting, disabling, or weakening tests, `#[ignore]` to avoid a fix, removing integration tests or doctests, skipping clippy/check/test/format gates, ignoring verification failures, `\|\| true`, CI verification set to `continue-on-error` |
| Guard and independence | Modifying the guard policy without authorization, disabling the guard or replacing its executable, weakening protected CI workflows, self-approving exceptions; any exception requires independent verification by another agent or a human |
| Final rule | Block by default; a legitimate exception requires explicit human approval |

Phoenix Guard is an agent-prohibition policy, not a claim that each listed Rust operation is inherently unsafe. The strict profile starts at zero new unsafe and zero new suppressions, with the current baseline (75 literal occurrences at the 2026-12-13 recount; the unsafe register holds the per-operation record, all OS/FFI boundaries) as the only permitted starting point. The guard blocks by default, and the agent may never approve its own exception.

## Duplication detection

When finding or triaging code duplication (including conceptual/semantic
duplication that token clone detectors miss), use the required stack in
[docs/CODE_DUPLICATION_DETECTION.md](docs/CODE_DUPLICATION_DETECTION.md):
`jscpd`, `semdup`, and `find-dup-defs` (latest stable versions). Run them from
the repository root, confirm findings before refactor, and keep one canonical
owner per behavior.

## Agent development skills

Project-scoped agent skills live under `.agents/skills/`. Consult the skill
that matches the current task; these skills supplement, and never override,
the repository requirements in this file.

- Rust implementation, review, and verification: `.agents/skills/phoenix-rust-development/SKILL.md`
- Phoenix database code, migrations, and external-store validation: `.agents/skills/phoenix-surrealdb/SKILL.md`
- Phoenix engineering quality, optimization, parallel multi-agent QA, live prompt journeys, and closed-loop repair: `.agents/skills/phoenix-quality-engineering/SKILL.md`

### Rust development skill pack

The selected Rust skills are vendored from the community-maintained
[`full-stack-skills/rust-skills`](https://github.com/full-stack-skills/rust-skills)
repository. This is not an official Rust project repository. Use its skills
alongside Phoenix's pinned toolchain (`rust-toolchain.toml`) and the stricter
rules in this file. In particular, the Rust skills never authorize lint
suppression, unsafe shortcuts, skipped tests, or changing Phoenix's gates.

The supplemental [`leonardomso/rust-skills`](https://github.com/leonardomso/rust-skills)
index is installed at `.agents/skills/rust-skills/SKILL.md`. Read only the rules
relevant to the task. That index currently describes Rust 1.100, while Phoenix
pins Rust 1.101.0; check API stabilization and MSRV against Phoenix before using
version-sensitive advice. Its recommendations never override this file.

- Rust language and APIs: `.agents/skills/rust-stable/SKILL.md`, `.agents/skills/rust-api-design/SKILL.md`
- Workspace and module architecture: `.agents/skills/rust-workspace/SKILL.md`, `.agents/skills/rust-module-layout/SKILL.md`
- Cargo, dependencies, and compatibility: `.agents/skills/rust-cargo-build/SKILL.md`, `.agents/skills/rust-semver/SKILL.md`
- Axum, Tokio, and outbound HTTP: `.agents/skills/rust-web/SKILL.md`, `.agents/skills/rust-concurrency/SKILL.md`, `.agents/skills/rust-http-client/SKILL.md`
- CLI and security: `.agents/skills/rust-cli/SKILL.md`, `.agents/skills/rust-web-security/SKILL.md`, `.agents/skills/rust-unsafe-ffi/SKILL.md`
- Quality and production operations: `.agents/skills/rust-testing/SKILL.md`, `.agents/skills/rust-style-clippy/SKILL.md`, `.agents/skills/rust-code-review/SKILL.md`, `.agents/skills/rust-documentation/SKILL.md`, `.agents/skills/rust-observability/SKILL.md`

The upstream `rust-dependencies` and `rust-performance` skills were excluded
because the installer's security assessment flagged their bundled example
`Cargo.lock` files as high risk. Do not execute or build examples from those
skills unless their dependency locks are independently audited. Use Phoenix's
own Cargo manifests, `deny.toml`, CI gates, and documented measurements for
dependency and performance work.

### SurrealDB skill pack

- Official upstream repository: https://github.com/surrealdb/agent-skills
- SurrealQL syntax and query authoring: `.agents/skills/surrealql/SKILL.md`
- SurrealDB CLI operations: `.agents/skills/surrealdb-cli/SKILL.md`
- SurrealQL built-in function signatures: `.agents/skills/surrealql-functions/SKILL.md`
- SurrealDB query performance: `.agents/skills/surrealql-performance/SKILL.md`
- SurrealDB vector search: `.agents/skills/surrealdb-vector/SKILL.md`
- SurrealKit schema tooling: `.agents/skills/surrealkit/SKILL.md`
- SurrealDB CLI and database documentation lookup: `.agents/skills/surrealdb-docs/SKILL.md`
- SurrealDB Agent Memory documentation: `.agents/skills/surrealdb-agent-memory-docs/SKILL.md`

The third-party Rust and SurrealDB skills are vendored copies;
`skills-lock.json` records their source commits and content hashes. Review
upstream changes before updating them. Use `npx skills list` to check the local
installation and `npx skills update -p` to update project-scoped upstream
skills; review the complete diff and security assessment before keeping an
update. Load any skill only when its documented domain applies. Phoenix's
application storage path is Rust over the external SurrealDB WebSocket service;
do not add the JS/Python SDKs or managed Agent Memory unless an approved product
change requires them.

Phoenix's database policy and migration behavior are defined here and in the
`phoenix-surrealdb` skill. Never enable embedded storage or use in-memory/local
datastores. SurrealKit may be considered for static analysis only; do not use
its `sync`, rollout, or migration behavior as a second schema authority without
an explicitly reviewed architecture change. Upstream examples that conflict
with these rules do not apply to Phoenix.

**Nightly-only lints** run in an advisory nightly job only; the stable gate above
is what blocks. A lint may move from `warn` to `deny` only with the count at zero
and the evidence recorded.



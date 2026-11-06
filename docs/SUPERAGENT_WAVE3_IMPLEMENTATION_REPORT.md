# Superagent Wave 3 — implementation and verification

Worktree: `C:\Users\PREM KUMAR\Videos\phoenix-main-merge`, branch `main`.
Starting commit: `0d1279a` (already includes `4e8717a` and Waves 1–2).
No commits, staging, pushes, or branch resets were performed.

The original feature checkout and its untracked `engine/gitlab_source.rs`
were left untouched. The GitLab implementation below is in the main worktree.
Slack, WhatsApp, Discord, and email connections were not added.

## Workstreams and files

Paths in this table are relative to
`crates/plugins/proactive/phoenix-superagent/` unless stated otherwise.

| Workstream | Implementation | Files |
|---|---|---|
| A1: activation and governance | Shared, atomically validated set-once spine handles; persisted observations; hot per-rule modes; compare-and-set human approvals; promotion safety veto; canonical grant audit | `src/lib.rs`, `src/engine/coordinator.rs`, `src/engine/eval.rs`, `src/engine/intake.rs`, `src/domain/policy.rs`, `src/api/routes.rs`, `src/router.rs`, `src/shadow.rs`, `src/storage/repository.rs`, `src/storage/schema.rs` |
| A2: capabilities | Segment-aware path checking/clamping; Windows escape/device rejection; command prefix allow/block policies; egress/port checking; named-secret and SCM checks; registration-time tool wrapper with stored ticket grants | `src/enforce.rs`, `src/mandate.rs`, `src/tools/mod.rs`, `src/tools/router_tools.rs`, `src/lib.rs` |
| A3: retrospectives and replay | Canonical ticket-end retrospective hook; real request enrichment; unknown outcomes marked explicitly; bounded context recall; recorded-decision and human-review replay comparison; regression veto | `src/retrospective.rs`, `src/replay.rs`, `src/storage/repository.rs`, `src/storage/schema.rs` |
| B1: local sources | Signed webhook inbox with authenticated ids/timestamps and bounded replay cursor; UTC five-field cron with bounded catch-up; metadata-only filesystem snapshot diffs with restart-stable generation ids | New `src/engine/webhook_source.rs`, `src/engine/cron_source.rs`, `src/engine/fs_watch_source.rs`; `Cargo.toml` adds the existing workspace `hmac` dependency |
| B2: repository source | Injectable GitLab events, issues/MRs, notes, bot/mention handling, pipeline fingerprints, and pull-close mapping; project and issue/MR identities do not collide | New `src/engine/gitlab_source.rs` |
| Integration and user prompts | Host-supervised source runners with durable cursor fencing; source/module/config wiring; request-preserving context for every superagent worker role; approval/follow-up input records and delivery acknowledgements | New `src/engine/source_runner.rs`, `src/engine/worker.rs`; `src/config.rs`, `src/domain/model.rs`, `src/engine/mod.rs`, `src/engine/worktree.rs`, `src/prompts/assembler.rs`, `src/lib.rs`, `src/engine/coordinator.rs` |
| Runtime-path verification | In-memory SurrealDB, injected tool/worker/source providers, approval races, observed/off admission, sealed grants, actual trigger decoding, prompt preservation, schema reapplication, replay regressions | `tests/superagent_tests.rs` and module unit tests |

One supporting build fix is outside the superagent crate:
`crates/platform/security/phoenix-security/build.rs` now registers the
Bubblewrap source-file watches only on Linux and explicitly watches `build.rs`
instead of falling back to Cargo's implicit whole-package watch. The Linux-only
watched files are absent on Windows and previously invalidated the entire
dependent build graph on every
Cargo invocation. Linux compilation and security behavior are unchanged by this
conditional; no Cargo optimization or worktree profile settings were changed.

`Cargo.lock` has Cargo's one-line dependency-list addition for `hmac`; it is not
staged or committed.

## Exact integration points

All fifteen router/worker tools are registered through:

```rust
enforce::CapabilityCheckedTool::new(
    tool,
    self.coordinator.repo().clone(),
    self.config.policy_max_capabilities.clone(),
)
```

The legacy constructors remain available. The worker constructor expressions
in `src/lib.rs` now additionally carry the configured guard:

```rust
tools::SuperagentWorkerReportTool::new(self.coordinator.clone())
    .with_capabilities(capability_guard.clone())
tools::SuperagentWorkerAttentionTool::new(self.coordinator.clone())
    .with_capabilities(capability_guard.clone())
tools::SuperagentWorkerFollowTool::new(self.coordinator.clone())
    .with_capabilities(capability_guard.clone())
tools::SuperagentWorkerAckTool::new(self.coordinator.repo().clone(), self.coordinator.clone())
    .with_capabilities(capability_guard.clone())
tools::SuperagentWorkerHandbackTool::new(self.coordinator.repo().clone(), self.coordinator.clone())
    .with_capabilities(capability_guard.clone())
tools::SuperagentWorkerUnrelatedTool::new(self.coordinator.repo().clone())
    .with_capabilities(capability_guard.clone())
```

The A3 close hook is on the **canonical repository end path**, so panel aborts,
approval denials, router stops, and future artifact-close callers use one hook:

```rust
RetrospectiveStore::new(self.clone()).record_for_ticket(&ticket, None).await
```

No duplicated coordinator-specific retrospective writer was added.

Hosts inject remote inbox/SCM transports through
`SuperagentPlugin::with_source(SourceRegistration::new(...))`.
Local sources are opt-in through defaulted `cron_sources` and
`fs_watch_sources`; filesystem directories are resolved under the
host-approved repository root. Source polling owns no listener or credentials.

## User prompt and authority contract

- Intake retains the actual original source request, not a generic ticket title.
- `PromptAssembler::assemble_with_request` preserves goals, exclusions, and
  constraints for router and worker roles, with quoted provenance-bearing data.
- `WorkerContext` carries that request, the sealed mandate, pending inputs, and
  read-only recalled context to `AssignmentExecutor::execute_assignment_with_context`.
- Bots can supply context/candidates, never explicit approval or stop authority.
- A host delivery adapter returns `InputDelivery::Taken` only when input reached
  model history; `Queued` and `Unavailable` leave it pending.
- A policy maximum is a ceiling, not a substitute for a stored ticket grant.

## Honest runtime boundary — not an end-to-end completion claim

The existing `ServerSuperagentAssignmentExecutor` in
`crates/hosts/phoenix-cli/src/server/serve.rs` requests a completion *summary*.
It does not execute the original engineering request through an agent session.
Host and `phoenix-agent` files were deliberately not changed in this work.

For a real sourced request, the legacy executor now reports **blocked**, rather
than claiming completion of work it never received. An operator-authorized host
adapter still needs to implement the context/input interfaces and connect them
to the canonical agent runtime, trusted assignment/session identity, sandbox,
approvals, and host-accounted turn/spend usage. The tool wrapper does not by
itself authenticate a caller or provide OS filesystem/network isolation.

Other limits are explicit:

- Webhook/GitLab/GitHub transports are injectable; no live external account or
  authenticated frontend was exercised here. Invalid webhook batches fail
  closed and retain the inbox cursor; host inbox validation/quarantine policy
  must prevent poison batches from permanently blocking delivery.
- Local filesystem snapshots detect metadata/fingerprint changes, not content
  edits that deliberately preserve size and modification time.
- Historical replay cannot invent missing membership/source snapshots, human
  judgments, or old dispositions. Missing evidence is unscored and cannot pass
  the regression gate. Scripted replay is not an LLM prompt-quality benchmark.
- Canonical audit append is used where reachable. No new hash-chained audit
  provider or production tamper-evidence claim is made.
- No vector/GraphRAG provider, central storage-seam migration, live PR/merge
  execution, restart chaos drill, backup/restore, or frontend E2E certification
  is claimed by these tests.

The operator-gated items remain untouched: D3 multi-project migration, E1
per-ticket cost ledger, E4 decision reuse/epistemics, and E5 delegation ladder.

### Deferred work by workstream

| Workstream | Remaining boundary or verification |
|---|---|
| A1: activation and governance | Trusted host caller/approver identity and authenticated frontend E2E; production audit-chain certification |
| A2: capabilities | Canonical agent-session binding, OS sandbox/egress enforcement, host-accounted usage, and live merge/deploy refusal tests |
| A3: retrospectives and replay | Canonical memory/vector/GraphRAG integration and a real model-based prompt regression benchmark |
| B1: webhook/cron/filesystem | Live host inbox transport, poison-batch handling, and restart/backup/restore drills |
| B2: GitLab | Live authenticated transport and real issue/MR/pipeline reconciliation; channel connections remain excluded |
| Integration and user prompts | Operator-authorized context/input adapter to actual agent execution; the legacy summary executor remains blocked for sourced requests |

## Verification

Baseline on this `main`: **271 library + 18 integration tests**, zero failures.
This supersedes the older 207-library-test handoff count.

All Cargo commands use `C:\Users\PREM KUMAR\Videos\phoenix\target` and have a
ten-minute per-command limit. A separate `phoenix-company-workspace` Cargo job
also used this cache during verification; it was not stopped or modified.
Some compile attempts reached the time limit while rebuilding or waiting for
that shared build directory.

Final formal Cargo test results through the approved runner:

```text
test result: ok. 364 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 105.74s
test result: ok. 35 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 40.52s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.94s
```

The complete `cargo test -p phoenix-superagent` invocation passed **399 tests**
(364 library + 35 integration), with zero failures or ignored tests. Its
doc-test phase also passed with zero tests. This is a successful formal Cargo
run, not only direct execution of previously compiled test binaries.

Focused library-test counts (storage/engine selections can overlap workstreams):

| Selection | Before | After |
|---|---:|---:|
| A1: API/coordinator/eval/intake/shadow/repository | 41 | 46 |
| A2: guard and mandate clamp | 32 | 41 |
| A3: retrospective and replay unit tests | 28 | 28 |
| B1: webhook/cron/filesystem sources | 0 | 56 |
| B2: GitLab repository source | 0 | 20 |
| Request-preserving prompt assembly | 1 | 4 |
| Entire library | 271 | 364 |
| Runtime-path integration suite | 18 | 35 |

Earlier unchanged-executable runs also passed through the approved runner;
the final Cargo invocation independently re-verified both suites. Historical
shared-cache compile timeouts are not presented as successful Cargo runs.

Completed formal Cargo checks (all with `--locked --config $runner`):

| Command | Result |
|---|---|
| `cargo test -p phoenix-superagent -- --test-threads=2` | Passed: 364 library + 35 integration + 0 doc tests; cached build 4.05 s, suite times 105.74 s and 40.52 s |
| `cargo check -p phoenix-superagent` | Passed in 2m 41s |
| `cargo test -p phoenix-arch-tests --test gates` | Passed: 5/5 gates; cached build 1.36 s, tests 1.94 s |
| `cargo check -p phoenix-security` | Passed in 18.61 s |
| `cargo clippy -p phoenix-superagent --all-targets` | Passed in 3m 20s, with warnings: 28 library, 51 library-test (28 duplicates), 4 integration-test |

Clippy is not warning-free. The reviewed output includes existing workspace
warnings and new helper/API argument-count and integration-fixture initialization
warnings. No automatic lint fix or unrelated host/agent cleanup was performed.

The integration binary contains 35 tests (18 existing and 17 Wave-3 runtime-path
tests). Compilation completed in 9m 42s on one attempt, leaving insufficient
time for the tests within the ten-minute command ceiling. The successful final
sequence split compilation from execution: `--lib --no-run` completed in
5m 20s, then `--test superagent_tests --no-run` completed in 1m 23s. A standalone
Cargo library run passed 364 tests before the complete Cargo run above. No tests
were skipped. Changed-file `rustfmt --check` and `git diff --check` also passed.

G3/G4 baseline refresh records the current main checkout: committed CLI TUI
adapter replacement, the three already-added durable API/replay modules, removal
of tool-layer query execution, and the new GitLab module. The GitLab match is
the coarse gate's `Url::query()` getter, not a database query. G4 also records the
already-committed `phoenix-tui-session` member's empty findings. No G2/G5/G6
baseline values changed.

On this harness executables run directly from the shared target denied fixture
creation and baseline writes. Redirecting TEMP alone did not fix it. The same
unchanged executable copied into the approved temp directory passed the
filesystem test. A temporary Cargo runner copies each artifact into that
approved location, forwards all arguments and the working directory, and
preserves the exit code; no test assertions or OS policies are altered.

The runner files used for verification are
`C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\phoenix-wave3-cargo-runner.ps1`
and `phoenix-wave3-cargo-runner.toml`. With those files present:

```powershell
$env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
$env:TEMP = 'C:\Users\PREM KUMAR\AppData\Local\Temp\opencode'
$env:TMP = $env:TEMP
$runner = 'C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\phoenix-wave3-cargo-runner.toml'
cargo test -p phoenix-superagent --lib --no-run --locked --config $runner
cargo test -p phoenix-superagent --test superagent_tests --no-run --locked --config $runner
cargo test -p phoenix-superagent --locked --config $runner -- --test-threads=2
cargo check -p phoenix-superagent --locked --config $runner
cargo test -p phoenix-arch-tests --test gates --locked --config $runner
cargo check -p phoenix-security --locked --config $runner
cargo clippy -p phoenix-superagent --all-targets --locked --config $runner
```

The first complete run compiled successfully and passed 346 library tests;
its 17 failures were `tempfile::tempdir` Windows access-denied errors, not
assertion or repository/schema failures. No assertions were removed or relaxed
to work around this environment restriction.

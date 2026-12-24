# Phoenix agent handoff

Resumable state for the next agent session. Updated 2026-12-16 at `main` `4e050074`.
Per AGENTS.md this file is the last-handoff record: verify it against `git status --short` and
`git rev-parse HEAD` before relying on it.

## Environment

- Repository: `C:\Users\PREM KUMAR\Videos\phoenix`, branch `main`.
- Toolchain: rustc 1.100.1 x86_64-pc-windows-msvc, Node v26.15.1, Bun 1.4.4, SurrealDB 4.1.0
  (`%USERPROFILE%\.surrealdb\components\db\4.1.0\surreal-db.exe`).
- `CARGO_TARGET_DIR=C:\phx-t`; one Cargo command at a time with `-j 1` (AGENTS.md), through the
  shared slot wrappers in `%TEMP%\opencode` (`with-cargo-slot.ps1`, `run-isolated-slot.ps1`).
- External SurrealDB at `ws://127.0.0.1:8000` (production/store) and the isolated test store on
  `127.0.0.1:18000` (`powershell/tests/Run-IsolatedDbTests.ps1`); credentials from `.env`.
- `phoenix serve` is running detached on `127.0.0.1:8181`; do not stop or reconfigure it.
- Warning: the checkout is shared with concurrent operator activity - new commits and edits appear
  outside this session. Never rewrite their history; preserve uncommitted work you did not author.

## Uncommitted work in the working tree

- Tray/autostart lane: `crates/hosts/phoenix-cli/src/server/tray.rs`, `powershell/runtime/tray.ps1`.
- Config-watcher lane: `crates/kernel/phoenix-config/src/runtime_config/watch.rs`.
- W-master-continuation (this lane): N-03 resume predicates across storage/agent crates plus
  test-target repairs; see
  `.superpowers/sdd/phoenix-advanced-plan/reports/W-master-continuation-report.md`.
- No commit or push was made by this lane; each slice is committed only after its gates pass.

## Recently completed and recorded

- N-01/N-02 (S1/S2): migration `0117_reapply_deferred_schema_ddl` plus the empty-DB ledger guard -
  in tree; evidence in `reports/W-n01-migrations-report.md`.
- N-03 (S1): `is_resumable_root_chat`/`is_resumable_subagent` implemented on the typed
  `RunRepository`, facade delegates, recovery shares the same policy and now pauses resumable
  subagents too. Isolated gates: storage `run_recovery` 2/2, `phoenix-agent --lib interrupted_` 5/5
  (including concurrent double-resume exactly-once). Live gateway probe not yet rerun.
- F01a runner admission/envelope (`W-f01a-runner-report.md`), F03 workflow approval
  (`W-f03-workflow-report.md`), F12 evolution containment (`W-f12-evolution-report.md`),
  F16a provider capability truth (`W-f16a-models-report.md`).
- F04b/F16b verification committed `69a16abc` and `73ccc7df`; earlier F18 harness fix, inventory
  refresh and the `7127c1bb` storage merge are recorded in `progress.md`.

## Verification state

- `cargo check` of the storage workspace subset with `--all-targets`: exit 0 (only pre-existing
  warnings in unrelated crates).
- Clippy `-D warnings`: `phoenix-storage-core-repos` and `phoenix-storage-contracts` clean;
  pre-existing debt remains in `phoenix-storage-work-repos` (19 findings) and
  `phoenix-storage-facade` (11 `too_many_arguments`) - no suppression was added.
- `phoenix-tools` only compiles with `--features phoenix-tools/multimodal,phoenix-tools/computer`.

## Pending integrations

- serve.rs handoffs (F10 fleet batch, F02 recovery sweep, F04b memory catch-up, F04 community error
  log) were applied by the W-serve-handoffs lane, which then hit its usage limit: serve.rs compile,
  review and commit are still owned by the lead and unverified.
- F13 serve handoff (`reports/F-serve-handoff.txt`) was applied via `057903a1` per the progress log.

## Known blockers

- Pre-existing Clippy baseline debt in several crates (recorded above and in `progress.md`).
- Live gateway scenarios (resume probe, `/work` drill, baseline GET) need a binary built from the
  current revision and the isolated store reserved for one coordinated run at a time.

## Exact next action

1. Verify and commit the uncommitted lane slices after their gates pass (this lane's N-03 slice is
   gate-proven; the tray/watcher lanes are owned by their lanes).
2. Rebuild `phoenix.exe` once serve.rs is verified, then rerun the K-lane resume scenario against an
   isolated gateway to close N-03's live probe.
3. Then D-01 (regenerate the endpoint manifest after serve.rs settles) and D-03 (QA report refresh).

## 2026-12-22 stability campaign checkpoint

- Candidate: `06d4ab22b569ba6b9d17842aeaa407648299c8c7`, branch `main`.
- Concurrent application edits seen and preserved: `config/catalogs/voice_models.json`,
  `.agents/skills/phoenix-quality-engineering/references/journeys.md`,
  `crates/hosts/phoenix-api-parity-rest/src/office.rs`,
  `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs`,
  `crates/hosts/phoenix-cli/src/server/serve.rs`,
  `crates/hosts/phoenix-host-composition/src/lib.rs`,
  `crates/plugins/tools/phoenix-multimodal/src/audio.rs` and
  `crates/plugins/tools/phoenix-tools/src/lib.rs`, plus current frontend liveness
  edits under `frontend/src/components/bots/` and `frontend/tests/unit/`.
  Ownership and verification of those concurrent edits are not established in
  this campaign. This campaign's source edits are
  `crates/platform/runtime/phoenix-utils/src/concurrency/pools.rs`, the F04
  graph-worker removal in `crates/hosts/phoenix-cli/src/server/serve.rs`,
  redacted speech failure logging in
  `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs`, and
  bounded speech response/file handling in
  `crates/plugins/tools/phoenix-multimodal/src/audio.rs`.
- Node unit cases for chat streaming, replay and restore ran with
  `node --test --test-concurrency=1 ...`: exit 0, 28 passed / 0 failed on Node
  24.21.0. The pinned Node 26.15.1 profile remains unverified.
- An older, pre-candidate nextest process was stuck in
  `providers::anthropic::stream_tests::stream_events_snapshot_current_content`
  for nearly eight hours before its child was stopped. Its parent exited, but
  no command exit code was captured. Treat it as inconclusive. Rebuild and rerun
  this exact case on the candidate with `cargo nextest --profile ci`.
- A separate `cargo nextest run -p phoenix-ai-providers --locked -j 1 --no-fail-fast`
  process started at 20:32 local time on the pre-candidate binary. Its child had
  negligible CPU and only a listening loopback socket, without an accepted
  connection. Following user authorization, the exact test child and its
  Cargo/nextest runner were stopped. No output or exit code was captured; this
  remains inconclusive.
- Independently started targeted `cargo check` runs for `phoenix-multimodal`,
  `phoenix-tools`, `phoenix-api-parity-rest`, `phoenix-api` and `phoenix-cli`
  were observed at 20:45 and 20:54 local time. The second run was active at the
  last observation; its output and exit code are unavailable.
- `cargo nextest list -p phoenix-ai-providers --locked` started another
  independent process tree, including `cargo test --no-run`. User instructed
  that it be left running. It and the targeted check reduced available RAM to
  roughly 170 MB. Do not start another Cargo command while either is active.
- Rust gates launched by this campaign remain unrun. C: had about 127 GB free,
  but available RAM later fell to 86–170 MB while independent Cargo jobs were
  active. No build cache was deleted.
- The formatting check returned exit 1 with 1,967 diff headers.
  `scripts/integrity/check-integrity.mjs` returned exit 1 (73 unsafe and 106
  allow/expect occurrences vs baselines 71 and 81). The worker-pool source edit
  removed five `#[expect]` attributes and four `.expect()` calls. Four focused
  pool regression tests were added but have not been compiled or run.
  The lint-inheritance script
  returned exit 0 but reported 5 missing-forbid crates and 8 crates containing
  unsafe. Resolve these gates at their source after reviewing path ownership.
- Installed Phoenix and the production SurrealDB service were running. The
  isolated test-store listener was also occupied. No gateway or DB test was run.
- Next safe action after observed Cargo processes exit and RAM headroom is
  adequate: run the focused worker-pool regression, then rebuild and rerun the
  provider stream case with `cargo nextest --profile ci`, followed by
  supervisor/recovery tests and affected crate checks. Reserve the isolated
  store before DB cases. Confirm exact test counts and current artifact SHA
  before trusting results.

### Continued source review (not yet reproduced)

- F04 remains open. The production `serve.rs` memory changefeed callback only
  logs batch counts and returns success, allowing the pipeline to advance its
  cursor without a memory projection/full-pass effect. The graph worker's batch
  handlers are no-ops and the production `on_dirty` callback only logs. This
  matches the tracker’s open memory full-pass and graph-worker decisions; do
  not close F04 from source inspection alone.
- Speech resource fixes now bound remote body accumulation (32 MiB successful
  bodies, 16 KiB error bodies), limit local TTS output reads to 32 MiB, and use a
  drop guard for temporary WAV cleanup. Buffer-cap, local-read-limit and cleanup
  regressions were added. Focused rustfmt and whitespace checks pass; Cargo tests and runtime
  cancellation checks remain unrun. The realtime voice failure logs also record
  only engine/direction and a redacted failure because provider error strings can
  contain response text; that change is likewise unverified.
- The audio test module's fixture helpers and tests now use fallible results
  instead of `.unwrap()`/`.unwrap_err()`. The local-transcriber test no longer
  starts an unused server task, and remote fixture tests await their server task
  so socket errors are returned to the test. This source cleanup is formatted
  and passes `git diff --check`; Cargo verification remains pending.
- Provider transport static review: `HttpResponse::next_text` waits for a body
  chunk without its own read timeout, and `RequestOptions.timeout_ms` wraps
  `builder.send()` only. The Phoenix agent caller does have a stream-open
  deadline and re-arms an idle timeout around each `chunks.next()`, so its
  production path is bounded. The stalled Anthropic unit test calls the provider
  directly with default `timeout_ms=None`, but its fixture has no accepted
  connection. First client use lazily loads native certificates synchronously
  before request dispatch; this is a plausible pre-connect lead, not a confirmed
  cause. Rebuild and reproduce that case before filing a provider defect.
- At the latest process snapshot, the independent provider command
  `cargo nextest run -p phoenix-ai-providers --locked -j 1 --no-fail-fast` remains
  active on a pre-candidate binary. The user explicitly asked to leave it running.
  A separate `cargo check -p phoenix-cli -j 1` is also active. The speech/multimodal
  test command is no longer visible; its output and exit code were not recovered.
  Available RAM was about 227 MB at the latest snapshot. Do not start Cargo or
  stop the active processes. No result or exit code from those independent trees
  is campaign evidence.

### F04 follow-up in the working tree

- Static inspection confirmed the production graph-community callback discarded
  changefeed batches and only logged a dirty count. Migration 0109 defines
  `graph_entity` without `CHANGEFEED`, and the schema has no `graph_edge` table.
  Real community detection remains called from the cognition plugin and dream
  maintenance paths. The server's periodic graph polling and its shutdown label
  were removed; the worker type remains available to avoid an unnecessary public
  API removal. `git diff --check` passed. CLI compile/runtime verification has not
  run, so F04 remains `FIXED_PENDING_VERIFICATION` with memory full-pass, durable
  quarantine/effect ledger and metrics forwarding still open.
- `node .agents/skills/phoenix-quality-engineering/scripts/inventory.mjs --stability`
  returned 36 families, 12 trials and 20 selected findings. This does not count as
  runtime verification.

### Latest Cargo observation

- The provider `cargo nextest run -p phoenix-ai-providers --locked -j 1
  --no-fail-fast` tree remains active; the user explicitly instructed that it be
  left running. A separate `cargo test -p phoenix-api-parity-rest --lib --locked
  -j 1` tree is also active, with a rustc child. Two more independent trees,
  `cargo check -p phoenix-utils --all-targets --locked -j 1` and
  `cargo clippy -p phoenix-utils --all-targets --locked -j 1 -- -D warnings`,
  appeared in the latest snapshot. About 228 MB RAM was free. Do not start
  another Cargo command or stop these process trees. Their revision, output and
  exit codes are not accepted evidence for this candidate.
- Continue static review while those commands run. After they exit, recheck the
  process list, inspect the complete output and artifact revision, then run one
  serialized gate for the current working tree. Both server changefeed polls
  whose callbacks only logged batches and then advanced cursors are now removed
  from `serve.rs`. The memory consumer still lacks a specified replay-safe effect
  and authoritative full pass; the plugin worker type remains available for a
  future implementation. F04 consumer semantics remain open and this removal is
  uncompiled.

### 2026-12-22 workflow API continuation (latest local checkpoint)

- Base SHA remains `06d4ab22b569ba6b9d17842aeaa407648299c8c7`; branch `main`.
  Preserve the broad existing uncommitted worktree. This pass changed
  `crates/hosts/phoenix-api-execution/src/execution/workflows.rs` and added nine
  route regressions in `crates/hosts/phoenix-api/tests/workflow_approval_integration.rs`.
- Plan, workflow, run and trigger lookup/list failures now propagate as 500;
  confirmed missing rows stay 404. Run/event history routes no longer convert
  repository errors into empty data. Plan version overflow is rejected, invalid
  persisted run JSON is reported instead of replaced, and failed run-event
  appends return an error. Signal responses now count signal items. The current admission path already pins requested
  manual/trigger versions and dispatches after insert. Migration 0010 defines a
  unique index over workflow id and plan version; repository uniqueness errors
  now map to typed conflicts and plan creation retries three times after
  re-reading the latest version. Repeated contention returns 409; verify the
  migrated index and successful retry against the isolated database.
- Added two route regressions for uniqueness conflict mapping and retry after a
  simulated concurrent version insert, plus two storage-classifier unit tests
  plus one malformed workflow/plan response regression (twelve route regressions
  total for this F02 follow-up); they have NOT RUN.
  The edited-file `rustfmt --edition 2024 --check` and `git diff --check` both
  exit 0.
- Latest observed Cargo process trees: `cargo check --workspace --all-targets
  --locked -j 1`; `cargo nextest run -p phoenix-apply-patch --locked -j 1
  --no-fail-fast`; `cargo clippy -p phoenix-api --test workforce --no-deps
  --locked -j 1 -- -D warnings`; and `cargo test -p
  phoenix-provider-contracts --lib events -j 1 --locked`. About 963 MB RAM was
  free at that snapshot. Do not start another Cargo command or stop these
  independent trees. Recheck before acting; their eventual results may target
  a different working-tree snapshot and cannot be counted without matching
  source state.
- Next safe verification after all Cargo trees exit: run the isolated workflow
  integration target above through `powershell/tests/Run-IsolatedDbTests.ps1`,
  assert nonzero discovery/test counts, then run focused API execution check and
  Clippy serially. Do not use the live database or installed gateway.

## 2026-12-22 startup recovery lane (worktree `startup-perf`)

Revision: worktree at `a540789e` plus uncommitted startup-recovery changes (no commits). The worktree report records a release binary deployed to `C:\ProgramData\phoenix\bin\phoenix.exe`; this session did not repeat or independently verify that live operation.

- C2 warm service restart to `/api/ready` 200: 5 reported runs (9433, 7930, 7305, 5702, 7180 ms), median 7305 ms, under the 10 s target. Includes about 3.4 s of CLI config loading.
- C1 datastore process loss to gateway ready: 5 reported runs (46.9, 66.5, 57.5, 55.8, 58.9 s), median 57.5 s, above the 30 s target. The report attributes this to the watchdog’s one-minute scheduled-task interval; the proposed follow-up was left pending operator review.
- G1 on-demand run of the registered `com.phoenix.store` boot task reportedly started SurrealDB; no real reboot was performed.
- The worktree report records migration-101 checksum reconciliation after operator approval and a data-directory backup. This is historical evidence only; it was not repeated or independently verified here.
- Gate status from that worktree: CLI no-default-features passed; workspace check and Clippy failed on findings reported as pre-existing in untouched crates; rustdoc was blocked by the pinned toolchain; supervisor isolated tests passed 81/81. Remaining CLI/engine database failures were classified as pre-existing/environmental in that report.

### 2026-12-23 stability continuation (latest local checkpoint)

- Base SHA remains `06d4ab22b569ba6b9d17842aeaa407648299c8c7`; branch `main`.
  This pass changed `crates/plugins/agents/phoenix-ai-types/src/event_stream.rs`
  (writer-drop fix plus three regressions) and added `# Errors` docs to
  `crates/platform/runtime/phoenix-utils/src/concurrency/pools.rs`. It also
  extended `.agents/skills/phoenix-quality-engineering/references/journeys.md`
  at the user's request (no runtime effect).
- Verified: `phoenix-utils` pool tests 4 passed / 0 failed (exit 0); Clippy on
  `phoenix-utils` exit 0; `phoenix-ai-types` event-stream tests 6 passed /
  0 failed (exit 0); Clippy on `phoenix-ai-types` exit 0; `cargo check -p
  phoenix-ai-providers --all-targets` exit 0.
- The provider stream stall is explained: the client task panics with "No
  rustls crypto provider is configured" and the old event stream never ended
  after the writer task died. After the fix the exact case fails in 0.042 s
  instead of running forever; the two `wire_*` tests still time out at 60 s
  waiting for a mock-server connection.
- BLOCKED: making the provider stream tests pass needs a process-level rustls
  provider install. `phoenix-utils::rustls_provider` is not a dependency of
  `phoenix-ai-providers`; adding it (or a direct rustls dep) requires a
  `Cargo.lock` update, and `rustls::crypto::ring::default_provider()` is
  deprecated with no new `#[expect]` allowed. Needs an integrator decision.
- BLOCKED: the warnings-denied `cargo check -p phoenix-utils --all-targets`
  fails on the pre-existing `unused dependency parking_lot` manifest warning;
  removing it would also update `Cargo.lock`.
- The wedged provider test tree (PID 5908 since 21:14 local, plus orphan
  `wire_caller_content_type_override_wins` PID 11012 since 06:06) was stopped
  with user authorization after identity and state were recorded.
- Next safe actions: integrator decision on the rustls provider install;
  rerun `phoenix-ai-providers` non-network test families on the candidate; run
  the strict workspace matrix when the shared Cargo slot is free.
- Second repair batch (same candidate base): the canonical
  `phoenix-provider-contracts::events` stream received the same last-writer-drop
  termination fix and a done guard in `result()` (9/9 events tests, Clippy exit
  0). `phoenix-utils` task intake no longer divides by zero for a zero aging
  interval (1/1 regression). Full lib suites: `phoenix-utils` 31/31,
  `phoenix-ai-types` 21/21 (one stale env-order expectation corrected),
  `phoenix-provider-contracts` 286 passed / 20 pre-existing failures outside
  events. No new suppressions or unsafe code were added.

### 2026-12-23 F02 conflict-retry update (latest local checkpoint)

- The storage layer now classifies SurrealDB unique-index `already contains`
  errors as typed conflicts. The workflow API makes at most three insert
  attempts, re-reading plans after each conflict; persistent contention returns
  409.
- Workflow, plan, run, event, trigger and quarantine JSON serializers now
  report malformed persisted values instead of returning `null`. Run get/list
  and workflow/plan read regressions cover this path; event, trigger and
  quarantine malformed-data cases still need runtime verification.
- Non-object run patch bodies now return 400 without saving a no-op update; an
  isolated integration regression checks the stored results stay unchanged.
- Added three route regressions (conflict response, retry success, malformed
  workflow/plan JSON) and two storage mapper unit tests. All remain unrun.
  `rustfmt --edition 2024 --check`
  over the four edited Rust files and repository `git diff --check` both exit 0.
- Isolated workflow route command:
  `$env:CARGO_TARGET_DIR='C:\phx-t'; powershell/tests/Run-IsolatedDbTests.ps1
  -Command 'cargo test --locked -p phoenix-api --test
  workflow_approval_integration -j 1'`. Storage unit command:
  `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p
  phoenix-storage-work-repos --lib tests::workflow_storage_errors --locked -j
  1`. Neither ran because four independent Cargo trees were active at the
  latest process check; their results cannot verify this worktree.
- Latest process snapshot: `cargo check -p phoenix-api-cognitive -p phoenix-cli
  -p phoenix-ticket-worker --all-targets -j 1`; `cargo test -p phoenix-utils
  --lib concurrency::intake -j 1 --locked`; and `cargo clippy -p
  phoenix-file-search --all-targets --locked -j 1 -- -D warnings`. About 342 MB
  was free. Leave these independent trees alone, recheck before starting Cargo,
  then run the two commands above serially and confirm nonzero test discovery.

### 2026-12-23 F03 authorization continuation

- Candidate remains `06d4ab22b569ba6b9d17842aeaa407648299c8c7` on `main`; preserve
  all shared edits. Both workflow approval routes now check the authenticated
  caller's `workflows:write` permission before reading or mutating state. The
  durable waiting-node decision event now records the principal ID and kind.
- The executor no longer interprets invalid persisted run-result JSON as an
  empty object and retries completed nodes. It fails the run before dispatching
  another node. Invalid pinned-plan graph JSON also fails with a specific
  diagnostic. Run-read storage errors are distinguished from missing runs and
  return `unavailable` with a warning. Per-run cancellation tokens and
  serialization locks now live only while an advance is active or queued; the
  registry retains an entry until all same-run waiters release it. Added parser,
  runtime-lifecycle and isolated workflow regressions for malformed results and
  failed run reads.
- Added a viewer-denial regression for workflow plan and waiting-node approval
  in `crates/hosts/phoenix-api/src/approval_tests.rs`, and actor attribution
  assertions in the workflow approval regression targets. The existing
  `workflows:write` policy now also protects plan creation. New workflows store
  the authenticated owner, and plan creation plus both approval routes check
  that owner; ownerless legacy rows are admin/owner-only. A helper regression
  covers owner, different-user and admin decisions, but route-level owner
  integration remains pending. Other workflow read/mutation routes still need
  an authorization and owner-scope audit.
- `rustfmt --edition 2024 --check` on the five edited Rust files and
  `git diff --check` both exit 0 after the latest owner-scope edit. Cargo tests
  and Clippy for these changes have not run.
- Latest process snapshot supersedes the one above: `cargo test -p
  phoenix-proactive -j 1` and `cargo clippy -p phoenix-file-search
  --all-targets --locked -j 1 -- -D warnings` are active; the Clippy tree has
  its child Cargo check. About 405 MB was free. Leave them running and recheck
  process state and RAM before starting Phoenix gates.
- Next verification: after RAM recovers and no other Cargo tree is active, run
  `cargo test -p phoenix-api-kernel --lib persisted_run_results_must_be_valid_json_objects -j 1 --locked`,
  then the isolated `phoenix-api` library and `workflow_approval_integration`
  tests sequentially. Assert nonzero test counts, then run affected package
  checks. The present unrelated process outputs cannot verify this candidate.

### 2026-12-23 workflow authorization and state-race follow-up (unverified)

- Extended the route audit through trigger get/delete/arm/disarm/fire, dynamic
  workflow creation/perception, hydration, simulation, run turns, system
  aggregates and quarantine. These routes now check workflow/system permissions;
  workflow, run and trigger access is owner-scoped, and global quarantine reads
  and writes require an admin/owner role. Run and trigger collection filtering
  now reads workflow ownership once instead of making one workflow lookup per row.
- Manual `step` now refuses runs outside `created`/`running`, closing the direct
  path that could write a result while approval was pending. Step, signal, patch
  and state-transition writes now compare `updated_at`/creation revision before
  committing and report a concurrent change as 409. Trigger `due_at` inputs are
  validated as RFC 3339; due checks compare parsed instants instead of strings.
- Quarantine resolution now updates only while both the stored state is `open`
  and the payload matches the row that was read, so concurrent resolvers cannot
  overwrite each other's decision. Added route and repository regressions for
  cross-account access, approval bypass, timezone comparisons and one-winner
  quarantine resolution. High-cardinality list completeness/pagination remains
  open because repository list APIs cap before owner filtering.
- `rustfmt --edition 2024 --check` on the three edited API Rust files and
  repository `git diff --check` both exit 0. The storage repository file also
  showed no rustfmt differences. No Cargo test, check or Clippy result verifies
  these changes yet.
- Most recent process scan: PID 28228 `cargo clippy -p phoenix-proactive -p
  phoenix-ticket-worker -p phoenix-storage-contracts -p
  phoenix-storage-evolution-repos -p phoenix-storage-facade -p
  phoenix-storage-schema -p phoenix-api-cognitive --all-targets -j 1 -- -D
  warnings`; PID 24688 is the matching `cargo check` target set; PID 25272
  `cargo clippy -p phoenix-skills --all-targets --locked -j 1 -- -D warnings`;
  PID 20996 `cargo check -p phoenix-skills --all-targets --locked -j 1`.
  About 325 MB was free at the latest check. Leave these shared jobs alone and
  start no Cargo command until all have exited. The isolated SurrealDB test
  service PID 6236 on 127.0.0.1:18000 is also already running; it was not
  started or stopped by this lane.
- After the shared jobs finish, set `CARGO_TARGET_DIR=C:\phx-t`, run Cargo
  serially with `-j 1`, and verify nonzero test discovery. First run
  `cargo test --locked -p phoenix-api-execution --lib
  execution::workflows::tests:: -j 1`; then use
  `powershell/tests/Run-IsolatedDbTests.ps1` for
  `cargo test --locked -p phoenix-api --lib
  workflow_triggers_and_quarantine_require_authorized_owners -j 1` and the
  complete `workflow_approval_integration` target. Run affected package checks
  after those tests; do not reuse results from another revision as evidence.

### 2026-12-23 ACP session cancellation follow-up (unverified)

- Candidate remains `06d4ab22b569ba6b9d17842aeaa407648299c8c7` on `main`; keep
  all shared worktree edits. In `crates/hosts/phoenix-cli/src/server/acp.rs`,
  ACP cancellation used to parse then discard the session ID. The backend now
  tracks a cancellation token per active session and passes it to
  `AgentRunner::execute_turn_stream_cancellable`. A replacement prompt cancels
  the previous turn; dropping the event stream cancels work and removes only
  that stream's own registry entry. Added three pure unit regressions for
  cancellation, stream-drop cleanup and stale cleanup after a replacement.
- The separate ACP `permission_request` helper remains unused. Do not mark the
  broader F01 ACP permission candidate fixed: an end-to-end approval path needs
  the ACP server to cancel its pending permission wait when the active turn is
  cancelled.
- `rustfmt --edition 2024 --check
  crates/hosts/phoenix-cli/src/server/acp.rs` exited 0;
  `git diff --check` exited 0. The targeted test command
  `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-cli
  --no-default-features --bin phoenix server::acp::tests:: -j 1` was interrupted
  with Ctrl+C after a shared Cargo package-cache lock and other independent
  Cargo jobs appeared. It exited 1 before any test was discovered or run.
- At the latest process snapshot, leave these independent trees alone: PID
  7436 `cargo test -p phoenix-storage-surrealdb --test proactive_repository
  -j 1 undispatched`; PID 15588 `cargo clippy -p phoenix-skills --all-targets
  --locked -j 1 -- -D warnings`; PID 16628 `cargo check -p phoenix-skills
  --all-targets --locked -j 1`. About 408 MB was free. Do not run Cargo until
  they exit. Then rerun the ACP test above with `CARGO_TARGET_DIR=C:\phx-t` and
  `-j 1`, assert all three matching tests are discovered, and run the CLI
  no-default-feature check. The interrupted attempt provides no compile or
  test evidence for this change.

### 2026-12-23 Scheduled-agent shutdown cancellation follow-up (unverified)

- In `crates/plugins/delegation/phoenix-orchestrator/src/scheduler.rs`, the
  historical F01 owner/model claims are stale: the worker already applies the
  configured model override and obtains owner scope through its store. The
  current reproduced issue was that scheduler shutdown could wait for an
  active run until its configured run timeout.
- Shutdown now propagates through due-job lookup and dispatch to active agent
  turns. Interrupted runs record an `interrupted` status and advance the
  schedule; overdue runs preserve their skipped outcome. Five pure regressions
  cover shutdown, run timeout, completion, stream errors and missing terminal
  events. Rust verification has not run for this change.
- Formatting and whitespace checks exited 0. At the latest process snapshot,
  preserve PID 9192 `cargo clippy -p phoenix-skills --all-targets --target
  x86_64-unknown-linux-gnu --locked -j 1 -- -D warnings`, its `cargo-clippy`
  child PID 27652, and nested `cargo check -p phoenix-skills --all-targets
  --target x86_64-unknown-linux-gnu --locked -j 1` PID 6976. About 493 MB was
  free. Start no Cargo command until all finish. Then run the focused
  orchestrator scheduler tests, assert they are discovered, and run affected
  package checks serially. The separate ACP cancellation test remains pending
  too.

### 2026-12-23 Harness and CLI accounting follow-up (unverified)

- `phoenix-harness::PhoenixSubstrate` now enforces its request timeout, passes
  cancellation to the agent stream, and cancels on future drop. It treats an
  agent error or channel close without a terminal event as failure. Workspace
  walk and file-list serialization errors now propagate. Added pure stream
  terminal and cancellation-guard tests; no harness test has run.
- CLI automation, Phoenix harness/proposer/judge/selector, evolution, and memory
  model routers now use the canonical `StoreUsageSink` against the external
  Phoenix store. Evolution and memory commands also fail on malformed config
  instead of silently falling back to defaults.
- Focused formatting and `git diff --check` passed. When shared Cargo jobs
  finish, run the orchestrator and harness scheduler/event tests through
  `powershell/tests/Run-IsolatedDbTests.ps1`, then run the CLI no-default
  feature check and relevant Clippy gates, serially with `CARGO_TARGET_DIR`
  set to `C:\phx-t` and `-j 1`. The prior ACP test remains unverified.

### 2026-12-23 ACP terminal cancellation and Cargo boundary follow-up

- `map_agent_event` previously translated a cancelled agent error into
  `AcpEvent::Failed`, while `stream_events` also emitted a cancelled completion
  at stream close. It now marks the cancellation and emits only the cancelled
  completion. Added a regression that asserts exactly one ACP terminal event.
- The direct helper check, `cargo check -p phoenix-ai-utils --lib --offline
  --locked -j 1 -vv`, passed (exit 0). Fresh `$env:CARGO_TARGET_DIR='C:\phx-t';
  cargo check -p phoenix-agent-ai --lib --offline --locked -j 1` and `cargo
  check -p phoenix-models --lib --offline --locked -j 1` also passed (exit 0),
  resolving the earlier caller/helper API mismatch.
- Focused formatting and whitespace checks passed. At the latest process
  snapshot, preserve the `phoenix-documents` Clippy/check pair. Wait for those
  jobs to exit before starting another Cargo command. Then run the ACP,
  scheduler and harness regressions one at a time; DB-backed tests must use the
  isolated DB wrapper.
- The next source-traced F01 app-server gap is dynamic tool execution: specs
  are stored but do not reach an executor in the plugin tool registry. The
  active-turn interrupt lifecycle was subsequently changed in the working tree;
  see the latest app-server follow-up below for its current unverified state.

### 2026-12-23 Compile blocker and config error follow-up (unverified)

- The ACP CLI test build exposed a current compile error in
  `phoenix-api-execution/src/execution/workflows.rs`: accessible workflows were
  collected as `Vec<&WorkflowRow>`, but `json_list_response` expects rows whose
  callback receives `&WorkflowRow`. The route now filters owned rows, retaining
  the existing ownership filter. Removed the unused `PrincipalKind` import and
  unused workflow/run bindings from authorization-only checks.
- The compile also surfaced unused SurrealValue imports in the memory graph,
  graph-engine RAG and swarm crates, and a dead `DurableWorkflowManager` field
  in `GraphPanelApi` after the worker callbacks were removed. These imports and
  the unreferenced field/constructor were removed.
- App-server, ACP, and service lifecycle commands now propagate malformed or
  unreadable Phoenix config instead of running from defaults. Missing config
  still resolves to defaults inside `Config::load()`.
- Rustfmt and `git diff --check` exited 0 after these edits. The earlier
  `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-cli
  --no-default-features --bin phoenix server::acp::tests:: -j 1` exited 101 at
  the workflow type error before discovering tests; no ACP tests ran.
- The phoenix-voice check/Clippy tree has exited. Latest process snapshot:
  preserve independent `cargo test -p phoenix-ticket-worker -j 1` (PID 2056)
  and its test child PID 21968; both showed zero CPU at the latest observation,
  with about 719 MB free. Do not start another Cargo command until they finish.
  Then rerun the CLI ACP test and assert test
  discovery; run affected checks serially with `CARGO_TARGET_DIR=C:\phx-t` and
  `-j 1`. Scheduler, harness, CLI no-default-features, and the rest of F02/F03
  remain unverified on this candidate. Dynamic tool execution remains open and
  requires a plugin/tool protocol bridge.

### 2026-12-23 App-server interrupt lifecycle follow-up (unverified)

- `sendUserTurn` is dispatched through a task while `serve_connection` keeps
  reading requests. The task consumes the cancellable AgentRunner stream and
  sends the completion notification/JSON-RPC response when it reaches a
  terminal event. `interrupt` cancels the active per-thread token; a registry
  generation guard makes stale cleanup safe. Shutdown and connection drop
  cancel active turns. The request loop reaps finished tasks while waiting for
  input so completed tasks do not accumulate for the lifetime of the server.
- Unix and Windows daemon loops continue after expected peer disconnect errors
  and propagate other failures. Five pure tests cover cancellation, duplicate
  turn admission, stale completion cleanup, connection cleanup and peer-error
  classification.
- Rustfmt and `git diff --check` passed. No Cargo verification has run because
  PID 2056 (`cargo test -p phoenix-ticket-worker -j 1`) and child PID 21968
  remain live; the child showed zero CPU, with about 719 MB free at the latest
  process snapshot. Do not start another Cargo command until that exact process
  tree exits.
- Dynamic tool specs still have no execution bridge into the Phoenix plugin
  tool registry. The app-server advertises dynamic tools, so this remains an
  open feature defect and requires a plugin/tool execution protocol design.

### 2026-12-23 Delegated bot specialization follow-up (unverified)

- F01 candidate #7: `run_one_delegation` had manually reconstructed the child
  identity instead of using bot specialization. It now calls the shared
  specialization helper, which enforces active state, no pause reason and no
  archive, and applies the selected bot preset. The routed model/budget and
  parent MCP grant ceiling are retained.
- The existing specialization regression now covers active, suspended,
  paused and archived profiles through the shared helper. Focused rustfmt and
  `git diff --check` passed; no Cargo test/check ran for this change.
- Latest exact process check still found Cargo PID 2056 and test child PID
  21968 running the independent ticket-worker test. The child showed no CPU
  use; about 721 MB was free at the latest snapshot. Do not start another Cargo
  command until this process tree exits. Then run the agent specialization
  regression first, serially, with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

### 2026-12-23 Workflow node cancellation follow-up (unverified)

- `advance_run` only checked cancellation between nodes. An in-flight tool or
  agent turn could continue after cancel/suspend because the execution call
  had no workflow token. The workflow executor now forwards its token to
  `ToolInvocation` and the caller-cancellable AgentRunner turn API. It checks
  cancellation before dispatch and after the active node returns, then records
  the run as cancelled under the existing revision fence.
- Added `cancellation_aborts_an_in_flight_tool_node` to the external isolated
  SurrealDB workflow integration suite. It runs a pending plugin tool, cancels
  the executor and expects the workflow to reach `cancelled` within two
  seconds. The test is not run yet.
- Rechecked the candidate's scope: `ToolRegistry::execute` already reaches
  `invoke` and `authorize_invocation`; tool policy was not bypassed. The
  missing workflow owner and cancellation context are now attached, and agent
  nodes use the workflow owner's scoped store plus the `BackgroundWorker`
  envelope. Project/workspace scoping and durable workflow-run correlation
  into tool receipts still need a design and coverage.
- Focused rustfmt and `git diff --check` passed. Latest process snapshot:
  ticket-worker Cargo PID 2056 and test child PID 21968 remain live, child CPU
  is zero, and about 723 MB was free. Keep Cargo serialized; after this tree
  exits, run the existing agent specialization test, then the new workflow
  cancellation test through `powershell/tests/Run-IsolatedDbTests.ps1`, one
  Cargo command at a time.

### 2026-12-23 Channel webhook and runner follow-up (unverified)

- F01 candidate #9: channel turns now use `AgentLoop` with the local owner,
  `Channel` runner profile and configured bot identity. Binding storage/JSON,
  stored thread ID, inbound persistence, missing bot and outbox enqueue
  failures now return explicit errors.
- Fixed reply idempotency when a provider omits its message ID: no synthetic
  empty ID is used, avoiding collisions among unrelated messages in a thread.
  Stored response parse errors and command response read/JSON failures no
  longer turn into empty or fabricated-success replies. Two pure regressions
  cover request metadata and dedupe-key behavior.
- `rustfmt --edition 2024 --check` over agent, app-server, workflow executor,
  workflow integration test and channel route exited 0. `git diff --check`
  exited 0. No Cargo verification has run for this slice. The independent
  ticket-worker test remains live at Cargo PID 2056 and child PID 21968; the
  child showed zero CPU and about 706 MB was free at the latest snapshot.
  Keep Cargo serialized. After this tree exits, run the existing agent
  specialization regression, workflow cancellation integration test via
  `powershell/tests/Run-IsolatedDbTests.ps1`, and channel unit regressions,
  one Cargo command at a time.

### 2026-12-23 Autopilot ownership and stored-state follow-up (unverified)

- The autopilot turn already carried its goal owner and background profile,
  but created its thread through the base conversation repository. Thread
  creation now uses the same owner scope as turn execution.
- Malformed persisted recon briefs and goal plans now return storage errors
  instead of being treated as empty data. Invalid heartbeat timestamps are
  logged and make the status stale; failure to persist a goal's error state is
  logged together with the original failure.
- Replaced a legacy local-file Store test with an external isolated SurrealDB
  persistence regression, added an isolated owner-scope thread regression,
  and added pure valid/malformed brief coverage. Cargo verification remains
  blocked by the unrelated live ticket-worker test tree
  (PID 2056, child PID 21968). Focused `rustfmt --edition 2024 --check` over
  the eight touched Rust files and `git diff --check` both exited 0. The latest
  process snapshot had about 773 MB free; test child PID 21968 showed zero CPU
  time. Once it exits, run the isolated
  goal-engine package tests through `powershell/tests/Run-IsolatedDbTests.ps1`,
  one Cargo command at a time.

### 2026-12-23 Shared agent admission follow-up (unverified)

- Server composition created independent AgentRunner instances for API and
  background paths, each with its own admission semaphore. Startup now
  registers one configured `RunAdmission` in the shared ToolRegistry runtime
  services; AgentRunner construction reuses it when present and keeps a local
  fallback for standalone callers.
- Added a pure regression that consumes a permit through the injected shared
  authority and checks another runner's resolved handle sees the same reduced
  capacity. The focused rustfmt check over eight touched Rust files and
  `git diff --check` both exited 0; Cargo verification remains unrun. Re-run
  the focused agent test and host composition checks after ticket-worker Cargo
  PID 2056 and child PID 21968 exit. Keep commands serialized with
  `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

### 2026-12-23 App-server dynamic tool execution follow-up (unverified)

- `dynamicTool/register` now validates all definitions before registration and
  atomically adds dynamic tool proxies through the existing Phoenix
  `ToolRegistry`. Dynamic tools use `External` risk and remain subject to
  normal policy and argument validation. The app-server sends
  `dynamicTool/call` notifications and receives `dynamicTool/respond` requests.
- Calls carry thread, run and provider tool-call IDs. The bounded callback
  broker rejects excess pending work and removes entries when a tool completes,
  is cancelled or loses its connection. Added regressions for plugin registry
  discovery, callback round-trip, cancellation cleanup and response parsing.
  App-server transcript reads and completion notifications also report
  malformed persisted message parts rather than fabricating empty content.
- Focused formatting and `git diff --check` are the available non-Cargo
  checks. No Cargo test/check has run for this slice because Cargo PID 2056
  (`cargo test -p phoenix-ticket-worker -j 1`) and child PID 21968 remain
  active. After that exact tree exits, run the app-server dynamic tool tests
  and CLI package checks serially with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

### 2026-12-23 ACP pending request cleanup follow-up (unverified)

- ACP permission and elicitation one-shot entries now have a drop guard, so
  delivery failure and cancellation cannot accumulate stale pending requests.
  Mutex poison returns an ACP internal error rather than panicking. Request ID
  allocation now reports exhaustion instead of wrapping into a duplicate ID.
- Outbound channel failures and malformed client responses are diagnosable.
  Added regressions for cancellation cleanup and failed-delivery cleanup.
- `rustfmt --edition 2024 --check` and `git diff --check` exited 0. Rustfmt
  could not replace the editor-mapped source file, so its exact suggested
  formatting was applied as a patch and the read-only format check then passed.
  No Cargo test/check ran: ticket-worker Cargo PID 2056 and child PID 21968
  are still active. Once they exit, run the ACP server tests and CLI dynamic
  tool tests one Cargo command at a time with `CARGO_TARGET_DIR=C:\phx-t` and
  `-j 1`.

### 2026-12-23 Request framing and bot serialization follow-up (unverified)

- App-server request lines now have a 1 MiB codec limit. An oversized frame is
  classified as a client connection end, so daemon mode drops that connection
  and keeps serving. A codec regression checks that an oversized line is
  rejected before JSON parsing.
- BotFleetTool structured results now propagate encoding failures rather than
  returning a fabricated default object. Mutating actions tell callers to
  read current state before retrying. Added pure success/failure regressions.
- `rustfmt --edition 2024 --check
  crates/hosts/phoenix-cli/src/server/app_server.rs` and `git diff --check`
  both exit 0. Rustfmt on the bot crate root exits 1 because it also checks
  untouched child modules (`api/handlers.rs`, `domain/lifecycle.rs`,
  `modes/mod.rs`, `runtime/mod.rs`, `scope/{memory,models,skills}.rs` and
  `storage/{repository,surrealdb}.rs`); the edited `lib.rs` itself is formatted.
  Cargo remains serialized behind ticket-worker test PID 2056 and child PID
  21968. Once they exit, run the app-server and bot regressions, then the
  relevant CLI and bot checks one command at a time with
  `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

### 2026-12-23 Live web startup error follow-up (unverified)

- `phoenix-tools::build_live_web` previously converted client initialization
  failures to `None`, though the registry still exposed web tools. Both
  `ToolRegistry` constructors now return the initialization error. Added a
  regression that enables web with an invalid user agent and checks the
  startup error is preserved.
- `WebStackConfig::to_web_options` no longer ignores invalid provider/mode
  names. Unknown provider names used to leave the provider selection unset,
  which selected every built-in provider. Added regressions for both invalid
  provider and invalid mode values.
- Ordinary search now checks an explicitly requested provider against the
  configured provider list instead of replacing that list. Added a no-network
  regression for a disallowed provider.
- Only this startup failure is fixed from ARC-16. Provider policy, redirects,
  and citation provenance still need the production plan's focused checks.
  Web config, app-server, ACP, dynamic-tools and AgentRunner focused rustfmt checks exit 0;
  `git diff --check` exits 0. The recursive bot and phoenix-tools root checks
  exit 1 on formatter differences outside the changed helper/test blocks.
  Cargo remains serialized behind ticket-worker PID 2056 and child PID 21968;
  the latest memory snapshot had about 417 MB free.
  verify the tool package and related live web cases after they exit using
  `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

### 2026-12-23 ACP transport stability follow-up (unverified)

- Candidate: `06d4ab22b569ba6b9d17842aeaa407648299c8c7` on `main`; preserve all
  shared worktree edits. Case: F01, ACP permission/cancellation and bounded
  transport framing. The original serial input loop could not receive a
  permission reply or cancel during a prompt; `LinesCodec` also applied its
  8 MiB check only after `lines()` had allocated the full frame.
- `phoenix-acp` now serves bounded input frames, routes prompt handlers through
  a `JoinSet` capped by the host's typed `orchestrator.max_concurrency`, and
  handles permission replies/cancel while prompt work runs. It reserves the
  per-session cancellation token before task scheduling, cancels permission
  and elicitation waits, and refuses prompts over the configured cap. The CLI
  passes the existing concurrency configuration. Added transport regressions
  for reply delivery, overload refusal, cancellation during approval, an
  immediate cancel race, zero limits and oversized-frame recovery.
- Review also found a terminal-event hang: the dispatcher stored `Completed`
  but kept awaiting the backend stream. It now returns as soon as `Completed`
  arrives. Added a regression where the stream remains open after completion.
- Focused `rustfmt --edition 2024 --check` for ACP server, ACP transport and
  CLI ACP source exited 0; `git diff --check` exited 0. The broader
  `rustfmt --check` invocation that included `phoenix-acp/src/lib.rs` exited 1
  on existing formatter differences in the crate root, `core/mod.rs` and
  `protocol.rs`, outside this transport change. The first
  `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-acp -j 1`
  run discovered 50 tests, 47 passed and 3 failed. It exposed nested
  permission-response parsing and that `FramedRead` terminates after a
  `LinesCodec` error. The third failure was the completion test reading a
  message notification before the response. A rerun discovered 51 unit tests;
  all 51 passed, but the overall command exited 1 because `rustdoc.exe` is
  missing from the pinned toolchain. `rustup component add --toolchain
  1.100.1-x86_64-pc-windows-msvc rustc` also exited 1 because the existing
  `bin/rustc.exe` conflicts. Doctests remain unverified.
- Static review also found a toolset allowlist bypass: direct invocation and
  deferred search/describe/call used registered specs outside the selected
  toolsets, and a disabled-only selection did not build an allowlist. The
  registry now resolves active toolsets, checks invocation, and applies the
  same set to discovery and deferred calls. Tests were added but are unrun.
- At the latest process check, an independent `cargo test -p phoenix-proactive
  board:: -j 1` and `cargo check -p phoenix-mcp --all-targets --locked -j 1`
  were active, with about 656 MB free. Leave them alone and start no Cargo
  command until every shared Cargo job exits.
- After the shared Cargo slot clears, run one command at a time:

  ```powershell
  $env:CARGO_TARGET_DIR = 'C:\phx-t'
  cargo test --locked -p phoenix-acp --lib -j 1
  cargo test --locked -p phoenix-tools --lib toolset -j 1
  cargo test --locked -p phoenix-tools --lib an_unselected_tool_cannot_be_discovered_or_invoked -j 1
  cargo test --locked -p phoenix-cli --no-default-features --bin phoenix server::acp::tests:: -j 1
  ```

  Assert nonzero test discovery for each targeted run. Full `cargo test` on
  `phoenix-acp` is blocked until the pinned toolchain can provide rustdoc.
  Follow with affected package check and Clippy. Keep F01 open until applicable
  gates pass; full managed-client parity and integrated stability drills remain
  outstanding.

### 2026-12-23 Toolset and browser follow-up — pending verification

- Current candidate remains `06d4ab22b569ba6b9d17842aeaa407648299c8c7` on
  `main`, with shared edits preserved. Code Mode now builds its catalogue from
  the active toolset selection, with a regression for selected-out tools.
  Chromium discovery now reaches its generated loopback target, caps and
  validates the response, validates the returned CDP endpoint, gives command
  send and receive a shared deadline, and allocates unique drop-cleaned browser
  profiles. It also relies on Chrome's port-zero allocation and reads the
  published port from that profile, removing the released-port race. Local
  regressions cover these cases.
- `rustfmt --edition 2024 --check
  crates/hosts/phoenix-web/src/browser.rs` and
  `git diff --check -- crates/hosts/phoenix-web/src/browser.rs
  crates/plugins/tools/phoenix-tools/src/lib.rs` both exited 0. Cargo tests and
  package checks for these changes have not run; no Rust result or count is
  claimed.
- Latest process snapshot superseding the earlier snapshot in this section:
  `cargo clippy -p phoenix-mcp --all-targets --locked -j 1` (PID 21020) with
  nested `cargo check -p phoenix-mcp --all-targets --locked -j 1` (PID 9996);
  `cargo clippy -p phoenix-proactive -p phoenix-ticket-worker --all-targets
  -j 1` (PID 23020) with nested package check (PID 12736); and
  `cargo check -p phoenix-cli -p phoenix-harness --all-targets --locked -j 1`
  (PID 14616). An isolated `cargo test -p phoenix-supervisor --lib -j 1`
  wrapper (PID 22944) is also present. About 489 MB was free at the latest
  snapshot. Start no Cargo command until these independent trees and wrappers
  exit.
- Then run one command at a time with `$env:CARGO_TARGET_DIR='C:\phx-t'` and
  `-j 1`: `cargo test --locked -p phoenix-web --features browser --lib -j 1
  browser::tests::` (assert at least six tests discovered), then
  `cargo test --locked -p phoenix-tools --features code-mode --lib -j 1
  code_mode_catalog_obeys_the_active_toolset_selection`, followed by the
  remaining toolset regressions and affected package check/Clippy. Leave the
  independent processes untouched.

### 2026-12-23 stability follow-up — pending verification

- Current checkout: branch `main`, HEAD `041e6c8879e0df5c101fdda9ef888584698d226a`.
  The shared worktree has 201 changed or new paths; preserve all and stage only
  a reviewed, verified case.
- The focused stability fixes are in `phoenix-supervisor/src/backoff.rs`,
  `phoenix-storage-attachments` (attachment row/bucket reconciliation), and
  `frontend/src-tauri` (bounded identity probing, exact sidecar target,
  synchronized lifecycle, and bounded child waits). Rust formatting and
  `git diff --check` passed. Their Cargo tests have not run.
- Replaced 65 `unimplemented!()` calls in the `phoenix-agent` run-surface test
  repository mock with a shared typed `PhoenixError::Internal` result. The
  changed file passes `rustfmt --edition 2024 --check` and `git diff --check`;
  its Cargo check and `runs_surface::tests::` tests have not run.
- ACP transport review found that an output write failure ended only the writer
  task while the input loop kept accepting requests. The writer now returns its
  failure to the serving loop, which shuts down prompt tasks and reports the
  transport error. Added a regression that keeps input open after a broken
  output pipe; formatting and whitespace checks pass, but the regression has not
  run.
- No commits were created: repository instructions require the changed case to
  pass its applicable checks first. The user requested regular local commits;
  after verification, stage only the case files and record the actual SHA.
- A targeted Tauri test command waited on the shared build-directory lock and
  was cancelled before it ran tests: `cargo test --manifest-path
  frontend/src-tauri/Cargo.toml --all-targets --locked -j 1` (shell exit 1;
  blocked, not a test failure).
- Latest process snapshot supersedes the previous one: Cargo PID 4608 is the
  API bot-ownership exact test; PID 8356 is the storage-live slow-consumer test;
  PID 2236 is `cargo clean` for storage-schema, storage-evolution-repos and
  proactive. Rustc PID 25312 under the API run currently has no `--force-warn`.
  Leave these processes alone and start no Cargo command until the shared queue
  is clear. The latest free-memory reading was about 94 MB.
- A diff scan found 22 newly added `#[expect]`/`#![expect]` attributes in other
  changed files; they conflict with the root compiler-integrity rules and need
  source-level fixes before those files are integrated. It also found two
  changed unsafe FFI call expressions in `phoenix-computer`; both are existing,
  SAFETY-commented blocks, so the scan did not establish a net unsafe-count
  increase.
- Next, after the Cargo queue clears, run one command at a time with
  `$env:CARGO_TARGET_DIR='C:\phx-t'` and `-j 1`: `cargo check --locked -p
  phoenix-agent --all-targets -j 1`, then
  `cargo test --locked -p phoenix-agent --lib -j 1 runs_surface::tests::`.
  Confirm nonzero test discovery. Follow with the Tauri test above, supervisor
  unit tests, `cargo test --locked -p phoenix-acp --lib -j 1`, and the
  attachment regression through
  `powershell/tests/Run-IsolatedDbTests.ps1`; never use the live store.

## 2026-12-23 tray startup recovery follow-up

- Base: `041e6c8879e0df5c101fdda9ef888584698d226a` on `main`.
- Changed for N-09: `crates/hosts/phoenix-cli/src/server/tray.rs` and
  `powershell/runtime/tray.ps1`. The tray readiness handshake confirms a fresh
  heartbeat, matching PID and tray process after the WinForms loop starts;
  failure returns within 20 seconds and points to the tray logs. Login
  launcher stdout/stderr is retained. Best-effort marker, process and probe
  errors are surfaced.
- Passing checks: `rustfmt --edition 2024 --check
  crates/hosts/phoenix-cli/src/server/tray.rs` (exit 0), targeted `git diff
  --check` (exit 0), `powershell/tests/Parse-All.Tests.ps1` (122 files, exit
  0), and `powershell/tests/Measure-TrayReadiness.ps1` (3/3 isolated loopback
  samples, exit 0).
- Pending: `cargo test --locked -p phoenix-cli --lib
  server::tray::tests -j 1 -- --test-threads=1` with
  `$env:CARGO_TARGET_DIR='C:\phx-t'`. Do not start it while shared Cargo
  processes remain active. Latest observed active Cargo trees: PID 16564
  (`phoenix-api` bot ownership) and PID 26956 (`phoenix-proactive deadline`);
  both remain untouched. No source commit was made because the Rust regression
  has not run.
- Next, once the slot is clear and memory has recovered, run the focused tray
  tests, assert the selected nonzero test count, review the two-file diff, then
  commit only the verified N-09 scope. Continue with the separate supervisor
  no-health-probe recovery branch identified during static review.

## 2026-12-23 supervisor self-recovery follow-up

- Source review confirmed the no-health-endpoint recovery branch was unreachable
  inside `if let Some(probe)`. Empty health URLs now explicitly disable probing,
  malformed endpoints are rejected during probe construction, probe errors use
  `SupervisorError::Probe`, and a live child can release an expired
  supervisor-owned kill switch after the configured TTL. Added endpoint and
  process-liveness recovery regressions.
- `rustfmt --edition 2024` and targeted `git diff --check` pass. The exact
  supervisor Cargo command is not yet run because shared Cargo jobs are active.
- Next: wait for the existing Cargo trees to finish without stopping them, then
  run focused tests for tray and supervisor serially with `CARGO_TARGET_DIR`
  `C:\phx-t`, `-j 1`, and nonzero test-count checks. Review each result and
  commit only verified files for each fix.

## 2026-12-23 watchdog supervisor-start follow-up

- Watchdog start previously returned success when Task Scheduler accepted
  `/Run` or when detached process creation succeeded, without checking whether
  the supervisor acquired its lock or wrote a heartbeat. Start now waits up to
  30 seconds for a live Phoenix lock owner and a fresh heartbeat; timeout is an
  error. A failed scheduled-task activation is logged before direct launch is
  attempted. The status log now reports observed running state.
- Added a pure bounded-wait regression. Focused rustfmt and whitespace checks
  pass. `service.rs` also contains concurrent configuration-load changes; keep
  those out of this lane's commit.
- Next: after existing Cargo jobs exit, verify the `phoenix-cli` service and
  tray tests plus `phoenix-supervisor` tests serially. A packaged installed-task
  startup journey remains unverified and must not be inferred from unit tests.
- The earlier Cargo snapshot (PIDs 19396 and 19536) is superseded. Latest
  observed Cargo processes are PID 19536 (`phoenix-api` bot ownership) and PID
  22584 (`phoenix-proactive`); rustc PID 16700 is a child of 19536. Available
  RAM was about 617 MB. Leave these trees alone.
- The latest recheck found neither Cargo PID still present. Their command output
  and exit codes were not collected, so neither result is verification evidence.
  Available RAM later fell to about 53 MB with no Cargo/rustc processes visible;
  wait for memory headroom before starting any test.
- Passing static checks: `rustfmt --edition 2024 --check
  crates/hosts/phoenix-cli/src/server/service.rs
  crates/hosts/phoenix-supervisor/src/health.rs
  crates/hosts/phoenix-supervisor/src/supervisor.rs` (exit 0) and targeted
  `git diff --check` over these sources and the three progress records (exit 0).
- Run each Cargo command one at a time with `$env:CARGO_TARGET_DIR='C:\phx-t'`
  and `-j 1`, asserting a nonzero discovered count for each:
  `cargo test --locked -p phoenix-cli --lib server::service::tests::supervisor_startup_wait_requires_readiness_and_stops_at_deadline -j 1 -- --exact --test-threads=1`;
  `cargo test --locked -p phoenix-cli --lib server::tray::tests -j 1 -- --test-threads=1`;
  `cargo test --locked -p phoenix-supervisor --lib health::tests::health_probe_rejects_invalid_or_non_http_endpoints -j 1 -- --exact --test-threads=1`;
  `cargo test --locked -p phoenix-supervisor --lib supervisor::tests::supervisor_propagates_invalid_health_endpoint_configuration -j 1 -- --exact --test-threads=1`;
  `cargo test --locked -p phoenix-supervisor --lib supervisor::tests::a_live_child_without_a_health_url_releases_an_expired_switch -j 1 -- --exact --test-threads=1`;
  and `cargo test --locked -p phoenix-supervisor --lib process::stop_tests::failed_graceful_signal_escalates_without_waiting_the_grace_period -j 1 -- --exact --test-threads=1`.

## 2026-12-23 child shutdown recovery follow-up

- `ManagedChild::stop` no longer discards a failed graceful signal or force-kill
  result. A failed graceful request skips the unused grace delay; after force
  kill, child reaping has a 10-second deadline. Both supervisor stop branches
  now propagate a failure instead of fabricating an exit. On an error, the
  supervisor clears its heartbeat but retains the child PID record so the next
  watchdog generation can reconcile the orphan.
- If the watchdog cannot persist a stop request for a hung supervisor, it now
  checks for process exit immediately and proceeds to force kill instead of
  sleeping through the configured graceful shutdown period.
- No public outcome variant was added; errors use the existing
  `SupervisorError::Io` path. Focused source formatting and whitespace checks
  pass. Added a cross-platform child-process regression that forces the
  graceful-signal failure path and verifies immediate escalation within the
  force-kill deadline. Cargo verification remains blocked by existing
  independent jobs.
- Once the queue clears, verify process and supervisor tests in the same
  serialized `C:\phx-t`, `-j 1` sequence described above. Confirm the failure
  path leaves the PID record for the watchdog and never reports a clean stop.

## 2026-12-23 watchdog and orphan recovery follow-up

- `service ensure` previously read the supervisor PID record and lock file with
  discarded errors and only checked the PID record for a live supervisor. It
  now selects a live supervisor from either record or lock and reports unreadable
  lock state instead of starting a second supervisor without enough evidence.
- `service start` now uses the live lock owner and recorded server child before
  deciding it can replace the installed binary, and fails with context when
  PID or lock state is unreadable and no live service process can be confirmed.
  Managed activation also waits for the supervisor's live lock and fresh
  heartbeat before returning success.
- `recover_orphan_server` previously sent termination to an old server child
  and immediately removed the record. It now checks ambiguous PID identity,
  waits for graceful exit, escalates to force kill when needed, waits at most
  10 seconds after force kill and retains state on failure. Heartbeat readiness
  begins after orphan recovery completes. `service stop` also checks child
  liveness and PID/lock read errors before reporting success.
- Added focused tests for lock parsing, live-child stop confirmation, damaged
  records, lock-owner selection, bounded orphan exit waits and a real orphan
  child fixture. Rust formatting and whitespace checks pass (exit 0).
- Cargo attempt:
  `$env:CARGO_TARGET_DIR='C:\phx-t'; $env:CARGO_BUILD_WARNINGS='deny'; cargo test --locked -p phoenix-cli --lib server::service::tests::stopping_ -j 1 -- --test-threads=1`
  exited 1 before compiling the changed crates: Cargo promoted 21 pre-existing
  `phoenix-mcp` warnings to errors. No tests were discovered or run. Do not
  treat this as code verification. The latest observed free memory was about
  290 MB, and no Cargo/rustc process was active; wait for adequate memory before
  rerunning the focused tests with warnings visible.
- Next focused commands, one at a time, using `C:\phx-t` and `-j 1`:
  `cargo test --locked -p phoenix-cli --lib server::service::tests:: -j 1 -- --test-threads=1`;
  `cargo test --locked -p phoenix-cli --lib server::tray::tests -j 1 -- --test-threads=1`;
  `cargo test --locked -p phoenix-supervisor --lib supervisor::tests::orphan_ -j 1 -- --test-threads=1`;
  and the focused health, no-health-endpoint and child-stop tests listed above.
  Assert nonzero test counts. Keep the unrelated `service.rs` configuration
  changes out of any commit; commit only verified recovery scopes.
- A later focused orphan test command blocked on the same target-directory lock.
  The process tree belongs to another `cargo clippy -p phoenix-proactive`
  command (PIDs 9416, 8596, 9068, 17004 and 10088 at the last inspection) and
  was left untouched. Only the queued Phoenix supervisor test was stopped; it
  exited 1 without compiling or running tests. Wait for the active Clippy tree
  to finish before retrying any Cargo command.
- After Clippy cleared, the orphan regressions ran successfully:
  `cargo test --locked -p phoenix-supervisor --lib supervisor::tests::orphan_ -j 1 -- --test-threads=1`
  (exit 0; 4 passed, 0 failed, 90 filtered). Existing workspace warnings were
  visible but did not prevent this focused run. The follow-up active Cargo tree
  is `cargo test -p phoenix-proactive project_standup -j 1` (PIDs 9848 and
  12060 at the last process check, with 651 MB free). Leave it running and keep
  all remaining Cargo verification serialized.
- The exact health regression also passed:
  `cargo test --locked -p phoenix-supervisor --lib health::tests::health_probe_rejects_invalid_or_non_http_endpoints -j 1 -- --exact --test-threads=1`
  (exit 0; 1 passed, 0 failed, 93 filtered). Both supervisor commands compiled
  the updated supervisor crate. Check the process table again before the next
  Cargo command because other lanes start work as soon as the lock clears.
- Current process check found a new `cargo test -p phoenix-proactive
  project_standup -j 1` tree (PIDs 12756, 12704 and rustc 15760 at the last
  check; about 596 MB free). Leave this independent run untouched and wait for
  it to exit before continuing the serialized test sequence.
- The next snapshot shows its follow-up `cargo check -p phoenix-proactive
  --all-targets` tree (PIDs 2016, 10432 and rustc 8772). It also owns the Cargo
  slot; leave it untouched. Recheck processes before every future Cargo start.

## 2026-12-24 lock publication and startup state

- Committed lock owner publication error handling as
  `86e48c2d79fb3902f328d2dcb1d8d03b29201692`. `InstanceLock::acquire` now
  returns owner-write/sync failures and removes an incomplete lock, reporting
  cleanup failure with both causes. Its targeted regression passed 1/1 (94
  filtered), exit 0.
- The CLI now treats an existing empty supervisor lock as unknown state. This
  protects `start` from replacing an installed binary and `ensure` from
  launching a second supervisor while lock ownership is unclear. Added a
  focused parsing regression; CLI test remains pending.
- Test command attempted:
  `cargo test --locked -p phoenix-cli --lib server::service::tests:: -j 1 --
  --test-threads=1`. It blocked on the shared target lock and was interrupted
  with exit 1; no tests ran. At the latest check, the active unrelated trees
  were `cargo test -p phoenix-bot --lib -j 1` and
  `cargo test -p phoenix-proactive project_status -j 1`, with about 196 MB
  free. Keep Cargo serialized, leave those jobs alone, then
  run focused CLI service, CLI tray and pending supervisor regressions one at
  a time.

## 2026-12-24 PID record cleanup

- PID record removal now returns filesystem errors, treating `NotFound` as an
  idempotent success. Orphan recovery propagates cleanup failures. Supervisor
  shutdown logs and returns a record-removal failure after clearing heartbeat
  and saving the journal; CLI stop adds context if it cannot remove a stale
  record. Added a pure filesystem regression; Cargo verification remains
  pending.
- Current source review and whitespace checks pass. Do not run Cargo until the
  unrelated proactive and phoenix-bot test trees finish. Then run the state
  regression and targeted supervisor/CLI tests serially, review the mixed
  service/supervisor diffs, and commit only the verified owned hunks.
- Latest process snapshot (07:13): independent `cargo test -p phoenix-proactive
  project_status -j 1` and `cargo test -p phoenix-api --test
  bot_logs_integration -j 1` trees remain active with about 384 MB free. Keep
  waiting; do not start another Cargo process or kill either tree.

## 2026-12-24 heartbeat baseline

- The startup readiness check now compares the heartbeat to the value recorded
  before readiness polling, including its immediate check. This prevents an
  old but still-fresh heartbeat from satisfying readiness while the new
  supervisor is reconciling an orphan server. Added a regression for unchanged
  versus newer timestamps. Formatting and whitespace checks pass; the CLI
  Cargo test is pending.

## 2026-12-24 worktree integration into main

- Integrated the dirty bot-mode, proactive project/board, and startup
  recovery/performance worktrees on `codex/merge-worktree-code` in code commit
  `6f360f31147f90aaae2283b517eabf9c7b85bc09`. Their worktree base commits were
  already ancestors of local `main` at `bb759184d0d0d6c10a4496b142e9d3941b352d06`.
  The `ActiveBotPicker.tsx` deletion was carried over. The bot worktree's
  colliding `0124_bot_learning.surql` was integrated as migration `0126` after
  proactive migrations `0124` and `0125`. Generated diagnostic output was
  excluded.
- The code commit's pre-commit hook exited 0: Biome and oxlint both passed,
  with warnings. Biome reported `noArrayIndexKey` in
  `frontend/src/components/bots/BotEvolutionPanel.tsx` at both proposal lists.
  Oxlint reported `react(set-state-in-effect)` in
  `frontend/src/components/bots/BotDetailView.tsx` at lines 538 and 572.
- Static checks on the integrated candidate: `git diff --check` exit 0;
  `node scripts/api/endpoint-manifest.mjs --check` exit 0 (1,618 endpoints,
  1,607 distinct method+path pairs); and
  `rustfmt --edition 2024 --check
  crates/hosts/phoenix-api-evolution/tests/bot_learning_routes.rs` exit 0.
  The learning-route tests were corrected to propagate errors and return
  `Ok(())`; they have not been compiled or run.
- No integrated Cargo check, Clippy, doc, package test, frontend unit test or
  full product journey has run. At the latest snapshot, PID 16184 was running
  `cargo test -p phoenix-api --test bot_isolation_suite bot_settings_are_owner_scoped -- --exact -j 1 --nocapture`
  against shared target `C:\phx-t`, with about 458 MB free. Leave that run alone
  and do not start another Cargo command until it exits. An earlier bot-logs
  output file showed 3 passed tests, but its exit code and source revision were
  not collected, so it is not candidate verification. The proactive
  `project_standup` process exited without a collected result.
- Next: after the shared Cargo slot is clear, run affected Rust checks one at a
  time with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`. Run DB-backed
  `bot_learning_routes`, proactive durable-authority and storage-repository
  tests through `powershell/tests/Run-IsolatedDbTests.ps1`; never use the live
  store. Then run the workspace check/Clippy/doc matrix, relevant frontend
  verification, and the integrated journey on main. Record actual test counts
  and exit codes before treating any family as verified.

## 2026-12-24 project brief compile repair

- After integration, the isolated command
  `cargo test --locked -p phoenix-api-evolution --test bot_learning_routes -j 1`
  failed with exit 101 before running tests. Compilation found malformed branch
  delimiters in `crates/plugins/proactive/phoenix-proactive/src/brief_project.rs`.
- Repaired the Planning/Retro/Release branch delimiters. `rustfmt --edition
  2024 --check crates/plugins/proactive/phoenix-proactive/src/brief_project.rs`
  and `git diff --check` both exited 0. Committed the fix on `main` as
  `6ecaafb55a4bbd6e976731fec002f67252995c54`. The isolated test has not yet
  been rerun against this revision.
- Keep the independent run
  `cargo test -p phoenix-api --test bot_isolation_suite -j 1 --
  bot_settings_are_owner_scoped --exact --nocapture` (PID 21896; child rustc
  PID 4404 at the last check) untouched. Wait for it to exit before starting
  another Cargo command. Then rerun the isolated learning-route test above and
  record its actual test count and exit code.

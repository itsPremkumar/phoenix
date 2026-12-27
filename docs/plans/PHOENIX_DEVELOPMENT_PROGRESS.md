# Phoenix development progress

Living record. Updated 2026-12-24 for integration candidate `6f360f3`; Cargo and integrated runtime gates remain pending.
Authorities: [PHOENIX_PRODUCTION_MASTER_PLAN.md](PHOENIX_PRODUCTION_MASTER_PLAN.md) (roadmap),
[PHOENIX_ADVANCED_IMPLEMENTATION_PLAN.md](PHOENIX_ADVANCED_IMPLEMENTATION_PLAN.md) (architecture),
[AGENTS.md](../../AGENTS.md) (policy), [docs/STATUS.md](../STATUS.md) (generated inventory).

## Phase progress (evidence-based)

| Phase | Status | Evidence |
|---|---|---|
| 0. Reproducible baseline and P0 containment | IN PROGRESS | Inventory regenerated at `3268f55b` (34 capabilities x 4 profiles, 1592 routes); F18 fixed (22 browser tests discovered); F06 README pin corrected; storage/live fixes merged (`7127c1bb`); startup recovery and readiness slices are integrated at candidate `6f360f3`, with Cargo verification pending; runtime smoke receipts NOT yet captured |
| 1. Shared agent and permission foundations | IN PROGRESS | F01 runner-parity inventory prepared (20 sites, 12 bug candidates); ACP session cancellation is implemented pending Rust verification |
| 2. Workspace and collaboration | IN PROGRESS | Bot ownership, modes, workspace views and project/board integration are included in candidate `6f360f3`; package and isolated-store verification remain pending |
| 3. Durable automation and multi-agent | NOT STARTED | F02 plan-pinning traced, brief staged |
| 4. Memory and proactive assistance | IN PROGRESS | F04 graph-community and memory no-op polling removed from the CLI server's 15-second worker loop; project/board signals and durable dispatch recovery are included in candidate `6f360f3`. The memory consumer effect and full-pass owner remain undefined; Cargo and integrated runtime verification are pending. Other F04 durable-ledger gaps remain open. |
| 5. Evaluated self-improvement | IN PROGRESS | Owner-scoped bot learning proposals, durable revisions, evaluation, promotion and rollback are included in candidate `6f360f3`; isolated SurrealDB verification and the held-out improvement journey remain pending |
| 6. Feature closure and release | NOT STARTED | - |

## Distinction between implemented and verified

Never collapse these levels: code implemented -> compiled -> unit tested -> integration tested ->
real-provider tested -> production-artifact tested -> independently verified.
See [PHOENIX_LIVE_TEST_RESULTS.md](PHOENIX_LIVE_TEST_RESULTS.md) for what actually ran.

## Current workstream

- Parallel subagent lanes executing Phase 0 containment slices (see [PHOENIX_AGENT_HANDOFF.md](PHOENIX_AGENT_HANDOFF.md)).
- External SurrealDB 4.1.0 runs locally at `ws://127.0.0.1:8000`; the Phoenix gateway is not yet launched (binary under rebuild in the shared target dir).
- Defects and findings: [PHOENIX_BUG_TRACKER.md](PHOENIX_BUG_TRACKER.md).
- Release gates: [PHOENIX_RELEASE_READINESS.md](PHOENIX_RELEASE_READINESS.md).

## 2026-12-22 stability campaign

- Candidate HEAD: `06d4ab22b569ba6b9d17842aeaa407648299c8c7`; preserve all current
  worktree edits. `inventory.mjs --stability` reports 36 families, 12 trials and
  20 selected findings. This is a coverage inventory, not runtime evidence.
- F04 slice: the server no longer starts or joins the graph-community or memory
  changefeed polls whose callbacks only logged batch counts and advanced their
  cursors. Migration 0109 defines `graph_entity` without a changefeed and no
  `graph_edge` table. Existing community detection remains in the graph plugin
  and cognition maintenance paths. The memory consumer has no specified
  replay-safe effect or authoritative full pass, so it remains unregistered.
  `git diff --check` is clean; affected Cargo verification has not run.
- Speech resource hardening in `phoenix-multimodal/src/audio.rs` now caps streamed
  remote response accumulation, caps local WAV reads, and cleans temp files on
  future cancellation. The focused buffer and cleanup regressions were added.
  `rustfmt --edition 2024 --check` and `git diff --check` pass; Cargo tests have
  not run for this slice.
- Current independent Cargo trees remain active against `C:\phx-t`: a check of
  `phoenix-api-cognitive`, `phoenix-storage-facade`,
  `phoenix-storage-evolution-repos` and `phoenix-storage-contracts`; Clippy for
  `phoenix-skills`; and a separate check of `phoenix-skills`. About 435 MB was
  free at the latest process snapshot. Leave these jobs alone and do not count
  them as evidence for this candidate without exact revision, target and exit.
- The campaign's worker-pool changes, F04 server change, speech resource
  hardening and speech log redaction remain uncompiled. Existing F04 memory
  projection, durable quarantine/effect ledger and metrics work also remain open.
- F03 approval follow-up: approval requests now require the displayed waiting
  event sequence. The Workflows client recognizes the Rust `awaiting_approval`
  state, derives the waiting node from `current_node`, and loads event sequence
  numbers before enabling a decision. The event route now returns storage read
  failures instead of empty history. Both workflow plan approval and waiting
  node approval now enforce `workflows:write`; decision events retain the
  stable principal ID and kind. Workflow creation requires `workflows:create`
  and stores its owner; plan creation and both approval handlers check the
  workflow owner, with ownerless legacy workflows restricted to admins/owners.
  Viewer-denial, owner-helper and actor-attribution regressions were added.
  `node --test frontend/tests/unit/workflows.test.mjs` passed 27/27 and
  `bun run typecheck` exited 0. A route sweep now gates trigger mutations,
  dynamic workflow creation, hydration, simulation, turn/history reads and
  system aggregates; workflow/run/trigger lookups use owner scope and global
  quarantine is administrator-only. The run and trigger list filters batch
  workflow ownership reads instead of issuing one DB lookup per row. Added
  cross-account trigger/quarantine and manual-step denial regressions.
  High-cardinality owner list completeness and pagination remain open.
  `rustfmt --edition 2024 --check` and `git diff --check` pass; Rust/Cargo
  integration remains unrun while shared Cargo jobs are active.
- F02 workflow API follow-up: plan/run/trigger storage errors now return 500
  instead of false 404/empty success; plan creation checks the maximum version
  without overflow; corrupted run JSON no longer resets results/signals and
  workflow/plan/run/event/trigger/quarantine serializers report malformed
  stored JSON instead of replacing it with `null`;
  failed run-event writes are reported; signal counts now report items, not
  serialized bytes; non-object run patches are rejected without writing state.
  Run state, step, signal and patch writes now compare the stored run revision;
  manual steps refuse approval-waiting and parked runs. Quarantine resolution
  is a state/payload compare-and-set, and trigger due times validate as RFC 3339
  and compare as instants across time zones.
  Unique plan insert errors now remain typed conflicts and
  the route returns 409; plan creation makes up to three insert attempts after
  a concurrent version conflict. The executor now fails closed on malformed
  persisted run results rather than treating them as empty and rerunning nodes;
  malformed plan graph JSON reports a workflow failure, and run read failures
  are no longer mislabeled as missing runs. Per-run executor cancellation and
  serialization entries are released after the last active/queued advance.
  Parser, runtime-lifecycle, run-state, approval-bypass, timezone, route-access
  and isolated executor regressions were added. These Rust tests remain unrun
  because independent shared Cargo jobs are active. `rustfmt --edition 2024
  --check` and `git diff --check` both pass on the currently formatted files.
  Manual/trigger plan pinning and dispatch are present in the shared admission
  path; concurrent plan creation still needs isolated runtime verification
  against the migrated unique index.
- Provider failure handling: non-2xx response-body read failures now propagate
  through the provider adapters, and shared HTTP client setup reports an error
  instead of panicking. Truncated-body and client-reuse tests were added; Cargo
  verification is pending.
- F04 catch-up follow-up: the no-op server memory poll is removed along with the
  graph-community poll. The missing memory consumer/full-pass design remains open.
- Bot status and task metrics UI fixes are covered by 33 targeted Node tests
  (0 failures). The browser-width and installed-client checks remain unrun.
- Latest process snapshot: the pre-candidate provider nextest run remains active
  per the user's earlier instruction, and an independent
  `cargo check -p phoenix-cli --no-default-features --locked -j 1` tree is
  active. About 863 MB RAM was free at this snapshot. Start no Cargo command
  until all active trees finish; none of these processes is evidence for this
  working-tree candidate.

## 2026-12-23 ACP session cancellation follow-up

- Reproduced the local defect in `crates/hosts/phoenix-cli/src/server/acp.rs`:
  `PhoenixBackend::cancel` parsed the session ID, discarded it, and returned
  success; `prompt` used the non-cancellable `AgentRunner` stream entry point.
- The backend now registers one cancellation token per session and passes it to
  `execute_turn_stream_cancellable`. Starting a replacement prompt cancels the
  prior turn. A stream-lifetime guard cancels work when the client drops the
  stream and removes only its own registry entry, so old cleanup cannot erase a
  newer turn. Added three pure regressions for cancellation, drop cleanup and
  replacement races.
- `rustfmt --edition 2024 --check crates/hosts/phoenix-cli/src/server/acp.rs`
  exited 0; `git diff --check` exited 0. The targeted command
  `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked -p phoenix-cli
  --no-default-features --bin phoenix server::acp::tests:: -j 1` was started,
  then stopped with Ctrl+C after another Cargo tree and independent skills
  check/Clippy appeared. It exited 1 before test discovery; this is not a test
  result. The next run must wait until every shared Cargo process exits.
- The ACP `permission_request` helper remains unused. Integrating it requires
  cancellation-aware protocol handling so a user cancel while waiting for
  approval cannot leave the prompt blocked; it remains an open F01 item.

## 2026-12-23 Scheduled-agent shutdown cancellation follow-up

- Rechecked the historical F01 cron candidate. The current worker already
  applies a configured model override and scopes thread ownership through its
  store; those historical claims were stale. A separate current defect was
  confirmed: shutdown was selected only while waiting for the next tick, then
  the scheduler awaited active runs without propagating shutdown to them.
- The scheduler now carries shutdown cancellation through due-job lookup,
  dispatch, and active agent turns. Interrupted turns persist an
  `interrupted` run outcome; the tick distinguishes interruption from failure.
  Overdue jobs retain their skipped outcome. Added pure regressions for
  shutdown cancellation, run timeout cancellation, and completion events.
- `rustfmt --edition 2024 --check
  crates/plugins/delegation/phoenix-orchestrator/src/scheduler.rs` exited 0;
  `git diff --check` exited 0. Cargo verification is pending: independent
  phoenix-skills check/Clippy trees targeting `x86_64-unknown-linux-gnu` are
  active, with about 493 MB free at the latest check. Leave them alone and
  start no Cargo command until all shared Cargo processes exit. The ACP test
  also remains unverified after its earlier interrupted attempt.

## 2026-12-23 Harness stability and usage accounting follow-up

- `PhoenixSubstrate::execute` used a non-cancellable agent stream, ignored the
  request timeout internally, accepted error/closed streams as successful
  rollouts, and swallowed workspace traversal and JSON-write errors. It now
  uses a cancellable stream with a drop guard, enforces `RunRequest.timeout`,
  requires a terminal completion event, propagates provider/cancellation
  errors, and reports traversal/serialization failures. Added pure terminal
  event and cancellation-guard regressions; package verification remains
  pending.
- CLI automation, the running Phoenix harness and its judge/selector, evolution,
  and memory model services had built routers without the canonical
  `StoreUsageSink`. They now use the existing sink and external Phoenix store.
  Harness diagnostics that only inspect configuration remain read-only.
- Evolution and memory CLI config loading no longer silently replaces a
  malformed config with defaults; missing config still uses Phoenix defaults.
  The unreachable memory dispatch now returns a typed CLI error.
- Focused Rust formatting and `git diff --check` exited 0. No Cargo checks or
  tests have run for these changes because shared Cargo jobs are active.

## 2026-12-23 ACP cancellation outcome follow-up

- The ACP stream mapper marked a cancelled agent error as both a failed ACP
  event and a cancelled completion. It now emits only the cancelled completion;
  a regression checks that one `StopReason::Cancelled` terminal event is
  returned.
- The TLS helper crate check passed with `$env:CARGO_TARGET_DIR='C:\phx-t';
  cargo check -p phoenix-ai-utils --lib --offline --locked -j 1 -vv` (exit 0).
  Fresh checks of `phoenix-agent-ai` and `phoenix-models` both passed (exit 0),
  and the earlier caller/helper API mismatch is resolved on the integrated
  dependency graph.
- Formatting and `git diff --check` passed for the ACP change. A `phoenix-documents`
  Clippy/check pair is active; preserve it and defer further Cargo commands.
  ACP, scheduler and harness test counts remain unverified.

## 2026-12-23 App-server parity recheck

- Rechecked F01 candidate #5. Dynamic tool registration stores protocol specs,
  but `dynamic_tool_specs()` has no caller and the agent turn still uses the
  prebuilt registry. The interrupt handler persists a cancellation request
  through Store, not AgentRunner; the request loops await each handler before
  reading another line, so an interrupt cannot be handled during a turn on the
  same connection. Fixing this needs a concurrent request and notification
  lifecycle, so no partial cancellation claim is recorded.
- Independent `phoenix-proactive` and `phoenix-office` Cargo jobs remain active.
  The app-server issue is only source-traced; no runtime verification was run.

## 2026-12-23 Compile-blocker and config-error follow-up

- The targeted ACP unit-test build reached `phoenix-api-execution` and exposed
  a real type error in `list_workflows`: filtering by reference produced
  `Vec<&WorkflowRow>`, which did not match the generic JSON serializer callback.
  The route now filters owned rows and preserves the same owner access check.
  Also removed an unused security import and changed plan/run authorization
  checks to avoid unused bindings.
- The same build surfaced unused SurrealValue imports and an unused
  `DurableWorkflowManager` field left after graph worker removal. Removed the
  imports and dead field; no feature behavior is hidden or excluded.
- App-server, ACP and service lifecycle entry points previously replaced any
  config load error with defaults. They now propagate contextual errors. The
  absent-config path still returns the canonical default config through
  `Config::load()` itself.
- Rustfmt on the changed Rust files and repository `git diff --check` exit 0.
  Cargo verification has not been rerun for these edits. Preserve the active
  independent `phoenix-ticket-worker` test; the `phoenix-voice` check/Clippy
  tree has since exited. The ticket-worker process remains alive without CPU
  use in the latest snapshot; do not start Cargo until it finishes. The earlier CLI ACP test exited
  101 before test discovery on the workflow type error, so it is not a test
  result. Next run it with `CARGO_TARGET_DIR=C:\phx-t`, `--locked`, and `-j 1`,
  then assert the ACP test count before running further affected checks.

## 2026-12-23 App-server interrupt lifecycle follow-up

- `sendUserTurn` no longer blocks the app-server request reader. Each accepted
  turn runs as a task backed by `AgentRunner::execute_turn_stream_cancellable`;
  requests continue to be read, so `interrupt` can cancel the active thread.
  A per-thread generation guard prevents stale completion cleanup from removing
  a newer registration. The connection cancels active turns on shutdown or
  drop, and the `JoinSet` is reaped while requests are read to avoid retaining
  completed task entries indefinitely. Expected broken-pipe/reset errors are
  treated as client disconnects by daemon loops.
- Added five pure regressions for cancellation, duplicate active-turn refusal,
  stale cleanup, connection-drop cancellation and peer-disconnect classification. The app-server
  `dynamicTool/register` path still stores specs without an execution bridge to
  Phoenix's plugin tool registry; this capability remains open.
- `rustfmt --edition 2024` and `git diff --check` exit 0. No Cargo command has
  run for this change. Preserve independent `cargo test -p phoenix-ticket-worker
  -j 1` (PID 2056) and its child (PID 21968); both remain alive and the test
  child shows no CPU use, with about 719 MB free at the latest snapshot. Wait
  for that exact tree to finish before app-server or ACP Cargo verification.

## 2026-12-23 Delegated bot specialization follow-up (unverified)

- F01 candidate #7 was confirmed in `run_one_delegation`: it manually built a
  child identity and skipped the shared bot-specialization checks and preset
  setup. The worker now uses the shared specialization helper, then applies
  the provider-routed model and restrictive budget while preserving the
  parent's MCP grant ceiling.
- Extended the specialization regression to exercise the shared path for
  active, suspended, paused and archived bot profiles. `rustfmt --edition 2024
  --check` for the agent and app-server files and `git diff --check` exit 0.
  No Cargo command or test ran for this change.
- Rechecked the independent `cargo test -p phoenix-ticket-worker -j 1` tree:
  Cargo PID 2056 and its test child PID 21968 are still alive; the child has
  shown no CPU use and the latest memory snapshot had about 721 MB free. Keep
  Cargo serialized and wait for that exact process tree before Rust
  verification.

## 2026-12-23 Workflow node cancellation follow-up (unverified)

- `advance_run` previously checked cancellation between nodes only. Active
  tool invocations and agent turns did not receive the workflow token, so
  cancel/suspend could leave the current node running and delay shutdown.
- The executor now passes the same token to plugin tool invocations and agent
  turns, and commits the workflow as cancelled if a node returns after
  cancellation. Added a real isolated-store integration case with a blocking
  plugin tool; it waits for the invocation to start, cancels the executor and
  requires a cancelled result within two seconds. The test has not been run.
- Workflow tool invocations now carry the workflow owner and the automation
  origin. Agent nodes create their thread in the owner's scoped store and use
  the `BackgroundWorker` `AgentLoop` envelope, preserving owner and profile
  policy. Project/workspace scope and workflow-run IDs in tool receipts remain
  open.
- Focused `rustfmt --edition 2024 --check` and `git diff --check` both exit 0.
  Cargo PID 2056 and test child PID 21968 remain live; the test child still
  shows zero CPU and the latest snapshot had about 723 MB free. Do not start
  Cargo until that exact tree exits.

## 2026-12-23 Channel webhook and runner follow-up (unverified)

- F01 candidate #9 was confirmed in the API channel webhook. Agent turns ran
  without an owner/profile envelope or bound bot ID; binding reads, inbound
  persistence and outbox enqueue failures were ignored, and malformed stored
  binding/thread data could fall through. Channel turns now use `AgentLoop`
  with `LOCAL_OWNER_SCOPE`, `RunnerProfile::Channel` and the configured bot.
  These boundary failures return explicit errors.
- Found a second concrete defect in the same path: missing provider message IDs
  were converted to an empty idempotency suffix, so unrelated messages in one
  thread could deduplicate to the same reply. The reply key is now absent when
  the inbound message has no ID. Malformed stored response parts and command
  handler body-read/JSON failures also surface as error text instead of an
  empty response or fabricated success.
- Added pure regressions for channel turn metadata and reply-key behavior.
  Focused `rustfmt --edition 2024 --check` over the eight touched Rust files
  exited 0; `git diff --check` exited 0. No Cargo command has run for these
  changes. The independent `cargo test -p phoenix-ticket-worker -j 1` remains
  active as PID 2056 with child PID 21968; the child showed zero CPU and the
  latest snapshot had about 706 MB free. Wait for that exact tree before Rust
  verification.

## 2026-12-23 Autopilot ownership and stored-state follow-up (unverified)

- F01 candidate #10: autopilot turns already use `BackgroundWorker` and carry
  the goal owner. A narrower ownership defect remained: `run_turn` created the
  conversation in the base repository, then executed it through the scoped
  AgentRunner. Thread creation now uses `conversations.scoped_to(owner_id)`.
- Malformed persisted recon briefs and goal plans previously fell through to
  an empty brief or absent staffing summary. Parsing now returns typed storage
  errors, and the autopilot reports malformed heartbeat timestamps while
  treating status as stale. Failed writes of goal failure state are logged
  with both the original and persistence errors.
- Reworked the repair-dedupe persistence regression to use one isolated
  external SurrealDB database and a fresh Store facade; it no longer opens a
  local file database. Added a real isolated-store owner-scope regression and
  pure present/malformed recon-brief cases. These changes have not had Cargo
  verification because the independent ticket
  worker Cargo tree remains active (PID 2056; child PID 21968). Focused
  `rustfmt --edition 2024 --check` over the eight touched Rust files and
  `git diff --check` both exited 0. The latest process snapshot had about
  773 MB free; the test child PID 21968 still showed zero CPU time.

## 2026-12-23 Shared agent admission follow-up (unverified)

- F01 candidate #6 was rechecked in production server composition. The API,
  automation/scheduled/cron workers, autopilot and autonomous runner were
  independently built, each with a fresh semaphore. Phoenix now registers one
  configured `RunAdmission` in the shared `ToolRegistry` runtime-service
  registry, and every subsequently built AgentRunner reuses it. Standalone
  callers without a host-injected authority retain the configured local
  fallback.
- Added a pure regression proving separately resolved runner admission sees
  permits consumed through the injected authority. The focused Rust format
  check over eight touched files and `git diff --check` exited 0. Cargo
  verification remains unrun because the unrelated ticket-worker Cargo test
  remains live at PID 2056 with test child PID 21968.

## 2026-12-23 App-server dynamic tool execution follow-up (unverified)

- F01 candidate #5: `dynamicTool/register` used to retain only tool descriptions;
  `AgentRunner` never received them, so advertised dynamic tools could not be
  called. Registration now validates the complete batch, rejects duplicate or
  conflicting names, and installs a `PhoenixTool` proxy through the existing
  `ToolRegistry` with `External` risk. The app-server sends `dynamicTool/call`
  notifications and accepts `dynamicTool/respond` requests with text, optional
  structured output and an error flag.
- Callback registrations and pending calls are bounded. Cancellation and
  disconnect cleanup remove pending call state. Added pure round-trip,
  cancellation, response parsing and plugin-registry regression cases. App
  server reads and turn-completion notifications now report malformed stored
  message parts instead of returning empty text or a fabricated empty item.
- Focused formatting and `git diff --check` are the available non-Cargo
  checks; no Cargo command or test has run for this slice. The independent
  `cargo test -p phoenix-ticket-worker -j 1` is still active (PID 2056, test
  child PID 21968), so the new tests and CLI package remain unverified until
  that exact tree exits.

## 2026-12-23 ACP pending request cleanup follow-up (unverified)

- The ACP permission and elicitation bridge kept pending one-shot senders if
  serialization/outbound delivery failed or a prompt task was cancelled while
  waiting. Both request paths now use a drop guard that removes the pending
  entry on every exit path. A response racing cancellation safely resolves
  once; late responses find no stale waiter.
- Replaced production `expect` calls on ACP mutexes with typed errors, checked
  request-ID exhaustion, and made disconnected outbound/response channels
  diagnosable. Added cancellation and failed-delivery cleanup regressions.
- `rustfmt --edition 2024 --check` and `git diff --check` both exit 0 for the
  touched source. The file was formatted by applying rustfmt's exact edits
  because an editor-held mapped section prevented rustfmt from replacing the
  source file. Cargo tests remain unrun while the independent ticket-worker
  Cargo process PID 2056 and child PID 21968 remain active.

## 2026-12-23 Stability and bot-result follow-up (unverified)

- F01 candidate #5: the app-server previously read newline-delimited requests
  without a size bound. It now uses `LinesCodec` with a 1 MiB request-frame
  limit. An oversized request closes only that client connection; the daemon
  accepts the next client. Added codec and connection-classification
  regressions.
- Production-plan ARC-15: bot tool results used `serde_json::to_value(...)
  .unwrap_or_default()`, so an encoding failure could return an empty object
  after a successful mutation. A shared checked helper now surfaces the
  serialization error and asks the caller to read current state before
  retrying. Added success and failure regressions.
- `rustfmt --edition 2024 --check
  crates/hosts/phoenix-cli/src/server/app_server.rs` and `git diff --check`
  both exit 0. `rustfmt --edition 2024 --check
  crates/plugins/work/phoenix-bot/src/lib.rs` exits 1 because rustfmt also
  traverses untouched child modules (`api/handlers.rs`, `domain/lifecycle.rs`,
  `modes/mod.rs`, `runtime/mod.rs`, `scope/{memory,models,skills}.rs` and
  `storage/{repository,surrealdb}.rs`); the edited `lib.rs` itself has no
  remaining formatter diff. No Cargo test/check ran because the independent
  ticket-worker Cargo process PID 2056 and test child PID 21968 remain active.

## 2026-12-23 Live web initialization follow-up (unverified)

- Production-plan ARC-16 identified a concrete failure mode in
  `phoenix-tools`: enabled web client construction errors were converted to
  `None`, while web tool specs remained visible. The failure then appeared as
  “live web is not enabled.” `build_live_web` now propagates the initialization
  error through both registry constructors. Added a regression with an invalid
  configured user agent that verifies registry startup returns the cause.
- `WebStackConfig::to_web_options` also used to drop unrecognized provider and
  mode strings silently. An invalid provider left the selection unset, which
  made `SearchEngine` select all built-in providers. Conversion now returns a
  diagnostic for unknown provider/mode values, and tests cover both failures.
- `search_tool` previously replaced the configured provider list whenever the
  request named one provider. It now rejects a requested provider that is not
  in the configured list. Added a no-network regression for a disallowed
  provider request.
- The larger ARC-16 provider policy and provenance parity investigation remains
  open. Cargo verification is still blocked by the independent ticket-worker
  process PID 2056 and child PID 21968.
- Focused rustfmt checks for the web config module, app-server, ACP server,
  dynamic tools and AgentRunner files exit 0; `git diff --check` exits 0. The recursive bot and
  phoenix-tools root rustfmt checks exit 1 on existing formatting differences
  in untouched child modules and other root-file locations. The changed
  helpers and regressions are not among those formatter diffs. No Cargo
  command was started; the same test tree remains live with about 417 MB free
  physical memory in the latest snapshot.

## 2026-12-23 ACP transport framing and cancellation follow-up (unverified)

- Confirmed the protocol deadlock by tracing `serve` to a serial
  `handle_line(...).await`: an active prompt could wait for a permission reply
  while the same loop could not read that reply or a `session/cancel`.
- ACP input now uses `LinesCodec` with the existing 8 MiB limit while reading,
  so an oversized line is discarded before a complete unbounded string is
  built. Prompt requests run in a `JoinSet` behind the typed
  `orchestrator.max_concurrency` budget; overload receives a refusal response.
  Permission replies and cancellation remain processable while prompts run.
- Prompt cancellation is registered before the task is scheduled. The server
  selects cancellation while waiting on backend startup, permission or
  elicitation, drops pending protocol state, and returns the cancelled stop
  reason. Added regressions for permission reply, overload, cancellation while
  awaiting permission, immediate prompt/cancel ordering and oversized-frame
  recovery.
- Static review found that ACP prompt dispatch kept polling after its terminal
  `Completed` event. A backend stream that stayed open could therefore keep the
  client waiting indefinitely. Dispatch now returns at that event, and a
  regression leaves the stream open after completion to assert prompt response.
- The initial `cargo test --locked -p phoenix-acp -j 1` run discovered 50 tests:
  47 passed and 3 failed (exit 101). It reproduced wrapped permission-response
  parsing and oversized-frame recovery defects; the third failure was the
  regression reading a message notification before its response. These causes
  are fixed. The next run discovered 51 unit tests and all 51 passed, but the
  overall command exited 1 because the pinned toolchain has no `rustdoc.exe`.
  Installing its missing `rustc` component failed because the existing
  `bin/rustc.exe` conflicts, so doctests remain unverified. CLI ACP tests and
  toolset tests are still pending.
- `rustfmt --edition 2024 --check` on ACP server, ACP transport and CLI ACP
  source exits 0; `git diff --check` exits 0. A rustfmt check including the
  `phoenix-tools` crate root exits 1 on formatter differences in existing
  root/child code; the changed toolset regions have no formatter diff.

## 2026-12-23 Toolset runtime allowlist follow-up (pending verification)

- `ToolRegistry` applied `enabled_toolsets` only while building the model's
  visible specs. Direct invocation still accepted registered tools outside
  that set, and deferred `tool_search`, `tool_describe` and `tool_call` read
  the broader policy-visible catalogue. A disabled-only configuration also
  left the allowlist unset.
- The registry now resolves the active set for enabled or disabled selections,
  enforces it before invocation, and uses the same set for deferred discovery
  and calls. Permission and tool-search bridge helpers remain available. Code
  Mode's list/details catalogue now uses the same narrowed set.
  Added regressions for unselected calls/discovery, disabled-only settings,
  and Code Mode catalogue filtering.
- Source formatting for the changed regions and `git diff --check` pass. Cargo
  tests remain blocked by independent shared Cargo jobs. Run the focused
  `phoenix-tools` regression tests and package check/Clippy when the slot clears.
- Latest process snapshot showed an independent
  `cargo test -p phoenix-proactive board:: -j 1` and
  `cargo check -p phoenix-mcp --all-targets --locked -j 1`, with about 656 MB
  free. Leave them untouched.

## 2026-12-23 Headless browser stability follow-up (pending verification)

- `phoenix-web`'s headless browser called Chromium's local
  `127.0.0.1:<port>/json/list` endpoint through `WebClient::get`, which applies
  the public-network guard and rejects loopback. The browser feature could
  never discover its DevTools target.
- Parallel renders also shared `phoenix-browser-<pid>` as their Chrome profile.
  Launches could collide, and a failed spawn left the directory behind. Each
  render now gets a unique profile directory owned by a drop guard, including
  the spawn-failure path.
- Browser startup also selected then released an ephemeral TCP port before
  Chrome bound it, allowing simultaneous renders or another process to claim
  it first. Chrome now chooses port 0 and Phoenix reads the published
  `DevToolsActivePort` from that render's unique profile, failing early if the
  process exits before publishing it.
- The CDP deadline was only checked before awaiting the socket; a connected but
  silent browser could hang forever. Socket connection and command send/read
  now have real deadlines, with one budget covering the full command. The
  target JSON is capped, and its WebSocket endpoint must be the same loopback
  host and port that Phoenix started.
- Added pure regressions for local target discovery, non-local target refusal,
  port-file parsing, silent socket deadline, and profile uniqueness/cleanup.
  `rustfmt --edition
  2024 --check crates/hosts/phoenix-web/src/browser.rs` and `git diff --check`
  exit 0 after the command-send deadline change. Cargo tests/checks remain
  blocked by active independent Cargo trees; no Rust result or test count is
  claimed yet. The latest process snapshot supersedes earlier snapshots above:
  API execution check, proactive/ticket-worker check and Clippy, plus an
  isolated supervisor test wrapper were present; leave all untouched.

## 2026-12-23 Frontend API error memory bounds

- API failures used `Response.clone().text()` or `.json()` without a byte cap,
  and structured validation error captures could retain unlimited request keys.
  Error reads now stop at 64 KiB; oversized text is marked as truncated,
  oversized JSON is discarded, and the capture cache evicts the oldest entry
  above 32 items. The stream cleanup does not await cancellation of the cloned
  response branch, avoiding a tee deadlock before the API client consumes the
  original branch.
- `node --test tests/unit/dedup-transport-options.test.mjs` passed 11/11;
  `bun run typecheck`, focused Biome check and `git diff --check` exited 0.
  Code and regression committed locally as `873aa3bb`; the full frontend suite
  was not run.

## 2026-12-23 Desktop gateway and attachment cleanup follow-up (pending verification)

- Desktop gateway review found that a just-exited spawned child could be treated
  as ready based on an unrelated listener, and spawned identity checks did not
  compare versions. Readiness now requires a live, inspectable child and the
  same version/endpoint identity used for adoption. Startup searches for the
  exact Tauri target-suffixed sidecar in app and resource locations, obtains the
  target from the Cargo build script, handles OS thread-creation errors, and
  moves tray shutdown work off the UI thread. Shutdown now bounds both child
  process waits and the `taskkill`/`kill`/registry helper waits, reports
  unconfirmed exit, and will not start a replacement gateway while the previous
  process may still be alive. A child-process regression covers the shutdown
  wait deadline.
- Attachment storage wrote bucket bytes before the row, so a definite row-write
  failure could leak an object. The upload path now reconciles a failed write,
  retains bytes when the commit outcome is ambiguous, and removes the object
  only when the database confirms absence and the error proves no commit. The
  external-store regression injects a record failure and checks the bucket.
- Supervisor backoff now applies the configured jitter fraction, normalizes
  non-finite public policy values, and caps delays safely at large `u64` bounds.
- Focused `rustfmt --edition 2024 --check` and `git diff --check` both exit 0.
  Focused Cargo verification has not run from this workstream. The separate
  `bot-mode-wave1` worktree run of
  `cargo test -p phoenix-api --test bot_ownership_integration -j 1` finished
  with 0/7 tests passing (HTTP 500 failures); that result is not from this
  checkout. The storage-live runner has exited but its filtered result was not
  retained in this session, so it is unverified. The proactive repository run,
  another Cargo runner and the prior supervisor test wrapper remain in the
  shared queue. Leave them and the
  isolated database service untouched. Rerun the attachment isolated-store
  suite, the Tauri all-target suite and supervisor tests serially after the
  shared queue clears; no behavioral gate or commit is claimed yet.

## 2026-12-23 Tray startup recovery follow-up (pending verification)

- The detached tray launcher previously returned success as soon as PowerShell
  spawned, even if the host failed before acquiring its single-instance mutex
  or entering its message loop. The watchdog could therefore report a tray
  restart that never happened. The tray now publishes readiness on its first
  WinForms timer tick; the CLI validates the recorded PID, process identity and
  fresh heartbeat before reporting success, with a 20-second bound and log
  paths in timeout errors. Existing heartbeat records remain compatible during
  rollout.
- Hidden login startup now appends the CLI's stdout and stderr to the tray log
  files. Stop-marker removal, registry removal, stale-host termination and
  health-probe setup/write/read failures now produce explicit outcomes.
- `powershell/tests/Parse-All.Tests.ps1` exit 0 (122 files, 0 parse errors);
  `powershell/tests/Measure-TrayReadiness.ps1` exit 0 (3/3 loopback samples,
  median 1,031 ms); `rustfmt --edition 2024 --check
  crates/hosts/phoenix-cli/src/server/tray.rs` exit 0; targeted `git diff
  --check` exit 0. New `phoenix-cli` tray unit tests remain unrun.
- The shared Cargo slot is occupied by the existing API bot-ownership test and
  proactive deadline test. Both are left running. No Cargo test or commit is
  claimed; run the focused `phoenix-cli` tray unit tests with `CARGO_TARGET_DIR`
  set to `C:\phx-t` and `-j 1` once the shared queue clears.

## 2026-12-23 supervisor self-recovery follow-up

- Source review confirmed the no-health-endpoint kill-switch recovery branch
  was unreachable because it sat inside the `Some(probe)` branch. Empty
  endpoints now select `None`, malformed/non-HTTP/query-bearing endpoints are
  rejected during probe construction, probe-construction errors propagate, and
  the process-liveness recovery path runs after the child survives the
  configured TTL. Focused regressions cover endpoint validation and release of
  an expired supervisor-owned switch.
- `rustfmt --edition 2024` and `git diff --check` pass for
  `crates/hosts/phoenix-supervisor/src/supervisor.rs`. Cargo verification and
  commit are pending: the API bot-ownership and proactive deadline Cargo jobs
  remain active and must be left untouched.

## 2026-12-23 watchdog supervisor-start follow-up

- The watchdog previously treated scheduled-task acceptance or detached
  process creation as a successful supervisor start. It now checks for the
  lock-owning Phoenix process and a fresh heartbeat for up to 30 seconds,
  returns an error when readiness is missing, and logs the task-start failure
  before trying the direct-launch fallback. Added a bounded readiness-wait
  regression and changed logs to report observed running state.
- Focused rustfmt and `git diff --check` pass for `service.rs`; Cargo
  verification and the installed-task journey have not run. The file contains
  pre-existing configuration-load changes from another workstream; preserve
  them and stage only this recovery fix after verification.

## 2026-12-23 child shutdown recovery follow-up

- Child stop previously ignored graceful-signal and force-kill errors and
  awaited process exit without a deadline after force kill. The supervisor also
  converted stop errors into a synthetic exit and removed the child PID record.
  Graceful-signal failure now skips the unusable grace wait and proceeds to the
  owned-child kill; force-kill reaping is bounded at 10 seconds. Stop errors now
  propagate, and the PID record remains available for the watchdog to reconcile
  an orphan. If the watchdog cannot record a stop request, it no longer waits
  the full graceful-shutdown interval before checking for exit and force-killing.
- This uses the existing `SupervisorError::Io` and result path, avoiding a new
  public `SupervisorOutcome` variant. Focused formatting and whitespace checks
  pass. Added a cross-platform child-process regression showing a failed
  graceful signal escalates without waiting the configured grace period.
  Process/supervisor Cargo verification remains blocked by shared jobs.

## 2026-12-23 watchdog and orphan recovery follow-up

- Watchdog repair now checks both the PID record and lock owner, so a missing
  or stale PID record no longer hides a live supervisor with a stale heartbeat.
  Unreadable lock state is reported and prevents an unsafe second start.
- `service start` now uses the live lock owner and recorded server child when
  deciding whether it can replace the installed binary, and reports unreadable
  state if no live process can be confirmed. After activation it also waits for
  the supervisor's live lock and fresh heartbeat before reporting success.
- A replacement supervisor previously sent a termination request to an orphan
  server and immediately removed the PID record. Recovery now waits for the
  child to exit, escalates to force kill after the configured grace, waits at
  most 10 seconds after force kill, and retains the record when process state
  is ambiguous or cleanup fails. The first heartbeat is published only after
  orphan reconciliation succeeds.
- Added lock/stop-state tests and orphan-process recovery regressions. Focused
  `rustfmt --edition 2024 --check` and `git diff --check` pass. The first Cargo
  attempt exited 1 at `phoenix-mcp` because `CARGO_BUILD_WARNINGS=deny`
  promoted 21 existing dependency warnings; the changed crates were not
  reached. Focused orphan regressions passed 4/4 and health endpoint validation
  passed 1/1, both exit 0. Other focused CLI and supervisor regressions remain
  pending. Keep warnings visible and record exact counts and exit codes before
  committing.

## 2026-12-24 lock publication follow-up

- `InstanceLock::acquire` ignored lock owner write and sync failures, which
  could report startup success while leaving a malformed lock. Publication
  errors now propagate, and failed publication removes the incomplete lock;
  cleanup failure includes both errors and the lock path.
- Regression command: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test --locked
  -p phoenix-supervisor --lib
  state::tests::a_lock_owner_publication_failure_is_reported_and_cleans_up_the_incomplete_lock
  -j 1 -- --exact --test-threads=1` (exit 0; 1 passed, 0 failed, 94 filtered).
  Existing workspace manifest warnings were visible. Local commit:
  `86e48c2d79fb3902f328d2dcb1d8d03b29201692`.
- An existing empty lock is now treated as an unknown owner by the CLI rather
  than as no service; this prevents an unsafe install replacement or duplicate
  start. Its regression is added but not yet run. My queued CLI test was
  interrupted while it waited on the shared Cargo lock (exit 1, no tests ran).
  At the latest process check, independent `cargo test -p phoenix-bot --lib
  -j 1` and `cargo test -p phoenix-proactive project_status -j 1` trees were
  active with about 196 MB free. Leave them untouched and resume targeted CLI, tray and
  remaining supervisor tests when the Cargo slot is clear.

## 2026-12-24 PID record cleanup follow-up

- `PidRecord::remove` previously discarded filesystem errors. It now treats
  an already-missing record as successful cleanup and returns other errors.
  Orphan recovery stops if stale state cannot be removed; clean supervisor
  shutdown still clears heartbeat and saves its journal, then returns a PID
  cleanup error. `service stop` reports failure to remove a stale record.
- Added a pure filesystem regression for idempotent missing-file removal and
  an unremovable directory at the PID path. Rust formatting and `git diff
  --check` pass. Cargo verification is pending while unrelated Cargo jobs hold
  the shared build slot.
- Latest process snapshot (07:13): independent `cargo test -p phoenix-proactive
  project_status -j 1` and `cargo test -p phoenix-api --test
  bot_logs_integration -j 1` trees remain active; free RAM was about 384 MB.
  Leave them untouched and wait before testing.

## 2026-12-24 heartbeat baseline follow-up

- `start_supervisor` read the previous heartbeat but passed `None` to its
  immediate readiness check. A newly running lock owner could therefore be
  accepted using the preceding process's still-fresh heartbeat before orphan
  recovery completed. The first check now honors the recorded baseline; a new
  regression rejects an unchanged heartbeat and accepts a later one.
- Rust formatting and whitespace checks pass. Run this CLI regression together
  with the pending service tests after the independent Cargo jobs finish.

## 2026-12-24 worktree integration candidate

- Integrated the uncommitted bot-mode, proactive project/board and startup
  recovery/performance worktree changes at `6f360f31147f90aaae2283b517eabf9c7b85bc09`.
  Their earlier worktree commits were already ancestors of `main`; generated
  diagnostic output was excluded, and the conflicting bot migration was
  assigned the next shared migration number (`0126`).
- The endpoint manifest check passes at 1,618 endpoints / 1,607 distinct
  method+path pairs. `git diff --check` and focused `rustfmt` for the corrected
  bot-learning route test pass. The commit hook completed Biome and oxlint;
  each reported warnings, recorded in the handoff.
- This integration has not passed a Cargo gate or the integrated journey.
  DB-backed learning and proactive tests must use
  `powershell/tests/Run-IsolatedDbTests.ps1`. Runtime, migration, frontend unit
  and full release verification are still pending; no production store or
  deployment was used in this integration.

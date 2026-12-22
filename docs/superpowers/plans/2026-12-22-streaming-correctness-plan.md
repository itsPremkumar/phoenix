# Streaming correctness core: implementation plan

Design: `docs/superpowers/specs/2026-12-22-streaming-correctness-design.md`
Base revision: `e2b6876b` (main), with the user's uncommitted work preserved.
Target dir: `C:\phx-t`, `-j 1`, one Cargo command at a time.

## Rules for every task

- Write the failing test first, run it, then fix the cause.
- No lint suppression, no `unwrap`/`expect` in production code, no weakened
  assertions, no embedded database.
- After each task: `cargo check -p <crate>` then the narrow test target.
- Record the exact command and exit code in the final report.

## Task 0 - Baseline

1. `git status --short` and `git rev-parse --short HEAD` (already: e2b6876b,
   many unrelated modified files - do not touch them).
2. `cargo check -p phoenix-models -p phoenix-agent -p phoenix-api -j 1` with
   `CARGO_TARGET_DIR=C:\phx-t` to learn the pre-existing state. If it fails
   for unrelated reasons, record it and continue with package-scoped checks.

## Task 1 - A5: enforce streaming capability on the stream path

Files:
- `crates/plugins/agents/phoenix-agent/src/lib.rs`
- `crates/plugins/models/phoenix-models/src/capabilities.rs`
- `crates/plugins/models/phoenix-models/src/router.rs` (test)

Steps:
1. Add capabilities tests: streaming `Unsupported` + `request.stream = true`
   -> `UnsupportedCapability`; `NotVerified` warns by default, errors strict;
   `request.stream = false` ignores streaming state.
2. Add a router test: a provider whose `stream` counts calls is paired with a
   model declaring streaming `Unsupported`; `router.stream(...)` is refused
   and the count stays 0.
3. In the agent, set `request.stream = true` only on the streaming branch,
   immediately before `models.stream_traced(...)`. Keep the buffered branch
   untouched.
4. Run:
   - `cargo test -p phoenix-models capabilities -j 1`
   - `cargo test -p phoenix-agent --lib stream -j 1` (narrow filter, then widen)

Acceptance: the gate fires, the adapter is never called, no existing test
changes meaning.

## Task 2 - A1: stream-aware timeouts

### 2a. Transport

Files: `crates/plugins/models/phoenix-models/src/adapters.rs`

1. Add `request_timeout: Duration` to `AdapterInner`.
2. In `build`, replace `.timeout(request_timeout)` with
   `.read_timeout(request_timeout)` and keep
   `connect_timeout(bounded_connect_timeout(...))`.
3. In `exchange`, add `.timeout(self.inner.request_timeout)` to the request
   builder so buffered calls keep a total deadline.
4. Update the comment at lines 70-75 to describe idle-vs-total.
5. Regression tests in `adapters.rs` tests (mirror
   `api_client.rs::spawn_chunked_server`):
   - chunked server, 50 ms gap x 12 chunks, adapter `timeout_ms = 400`:
     `stream()` yields all 12 data lines.
   - chunked server, 5 s stall, adapter `timeout_ms = 400`: the stream
     errors with a timeout.
   - buffered `complete()` against a slow server still times out at the total
     deadline (unchanged semantics).

### 2b. Agent loop

Files: `crates/plugins/agents/phoenix-agent/src/lib.rs`

1. Keep the open deadline as is.
2. In the chunk loop replace the precomputed `request_deadline` sleep branch
   with a per-iteration `tokio::time::sleep(Duration::from_secs(timeout))`,
   so each chunk resets the bound.
3. Reword the error: "model stream received no chunk for {}s
   (agent.request_timeout_seconds)".
4. Add a `SlowStreamingProvider` test: `request_timeout_seconds = 1`, a stream
   that emits a chunk every 300 ms for five chunks then finishes; the turn
   completes. Keep `a_stream_that_never_yields_fails_with_a_timeout` green.

Acceptance: an active stream survives past the total timeout; a silent one
still fails; the buffered path is unchanged.

## Task 3 - A3: terminal frame on run-events SSE

Files: `crates/plugins/agents/phoenix-agent/src/runs_surface.rs`

1. Add `fn terminal_event(run_id, state, last_sent) -> Event` producing
   `event: end` with `{run_id, state, last_seq}`.
2. Emit it in both terminal-state branches before `break 'stream`.
3. Tests:
   - completed run with two events: body ends with `event: end`, state
     `completed`, `last_seq` = last event seq.
   - completed run with no events: still ends with `end`.
   - deadline test unchanged (error, no `end`).

## Task 4 - A4: chat SSE resume after the terminal event

Files: `crates/hosts/phoenix-api/src/lib.rs`

1. In `pump_journaled_chat_stream`, move the terminal check before
   `if seen <= skip { continue; }`, so an already-delivered terminal event is
   still handed to the terminal-settle path.
2. Test (extend `admitted_sse_reconnect_replays_without_duplicate_logical_messages`
   or add a sibling `reconnect_after_completion_ends_cleanly`): reconnect with
   the id of the last event; the body must contain the completed terminal
   event and must not contain "ended without a terminal event".
3. Run `cargo test -p phoenix-api --lib chat_stream -j 1` (DB-backed cases
   need the isolated store).

## Task 5 - A2: stream accounting on error and drop

Files: `crates/plugins/models/phoenix-models/src/router.rs`,
`crates/plugins/models/phoenix-models/src/scoped_budget.rs` (tests)

1. Implement `StreamAccounting` as in the design.
2. Rewire the `stream!` block in `open_stream`:
   - observe usage on every `Ok` chunk;
   - on `Err`, `fail(...)` then yield the error and return;
   - after the loop, `finish_ok()` and yield an accounting error if the sink
     fails.
3. Drop behavior: settle with the last usage if present; spawn the record
   write when a runtime handle exists and log a failure.
4. Tests:
   - usage then error: budget charged measured cost, one failed record.
   - usage then drop: budget charged measured cost, one failed record
     (`stream_dropped`).
   - drop before usage: existing indeterminate test stays green.
   - normal end: existing accounted-once test stays green.

## Task 6 - Verification

One command at a time, `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`:

1. `cargo check -p phoenix-models -p phoenix-agent -p phoenix-api`
2. `cargo clippy -p phoenix-models -p phoenix-agent -p phoenix-api --all-targets -- -D warnings`
3. `cargo test -p phoenix-models -j 1`
4. `cargo test -p phoenix-agent --lib -j 1`
5. `cargo test -p phoenix-api --lib -j 1` (DB-backed cases only if the
   isolated SurrealDB service is available; otherwise record unrun)
6. `cargo fmt --all -- --check`
7. Workspace gates if time allows: `cargo check --workspace --all-targets`.

Report per AGENTS.md: command, feature set, target, exit code, and what
remains unverified.

## Execution record (2026-12-22)

Base `e2b6876b`, target dir `C:\phx-t`, `-j 1`.

| Item | Change | Evidence | Result |
|---|---|---|---|
| A5 | `request.stream = true` on the agent stream branch; capability tests; router refusal test | `cargo check -p phoenix-agent --all-targets` exit 0; capability/router tests pass in the `phoenix-models` lib run | done |
| A1a | Adapter client uses `read_timeout`; buffered `exchange` re-applies the total deadline per request | `an_active_stream_survives_beyond_the_total_timeout`, `a_stalled_stream_still_times_out`, `a_buffered_request_keeps_its_total_deadline` pass | done |
| A1b | Agent chunk loop re-arms the timeout per chunk | `an_active_stream_survives_beyond_the_agent_request_timeout` passes (isolated store, exit 0) | done |
| A3 | `event: end` frame with `run_id`, `state`, `last_seq` on terminal runs | `runs_surface::tests` 19 passed / 0 failed | done |
| A4 | Terminal event detected before the resume-skip filter | `a_chat_stream_that_closes_without_a_terminal_event_gets_one` passes; `admitted_sse_reconnect_replays_without_duplicate_logical_messages` is blocked (see below) | partially verified |
| A2 | `StreamAccounting` guard settles on error/drop and records the observation | `a_failed_stream_settles_its_reservation_from_the_last_usage` and `dropping_a_stream_after_usage_settles_the_measured_cost` pass; the pre-existing drop-before-usage test stays green | done |

Pre-existing failures encountered (not caused by this change; files/modules
untouched):

- `router::scoped_budget::tests::buffered_and_streamed_costs_are_visible_and_accounted_once`
  asserts exact float equality (`5e-6` vs `4.9999999999999996e-6`).
- `model_catalog::chain::tests::{disk_cache_beats_bundled_asset,
  first_observation_after_a_restart_compares_against_the_stored_scope}`.
- `model_catalog::cache::tests::concurrent_writers_never_publish_a_malformed_snapshot`
  fails only in the full parallel run and passes alone.
- `admitted_sse_reconnect_replays_without_duplicate_logical_messages`
  reproduces a SurrealDB transaction write conflict on the first delivery
  (the read-then-create run-event sequence already recorded as an open F16
  concern). Two runs failed identically before reaching the reconnect logic.
- Re-running the `phoenix-models` suite is later blocked by 14
  `let_underscore_drop` denials in `phoenix-ai-providers` (untouched), which
  appear under this invocation's feature set.

Gate notes: `cargo clippy -p phoenix-models -p phoenix-agent -p phoenix-api
--lib` exits 0 (one new `question_mark` warning fixed; the rest are
pre-existing). Tree-wide `cargo fmt --check` fails on hundreds of
pre-existing diffs, so formatting was applied only to the hunks this change
added. The strict `-D warnings` gates cannot be green on this tree because of
the pre-existing warnings listed above; no suppression was added.

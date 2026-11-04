# Verified autonomous execution — production gate

**2026-11-04: implementation in progress, not release certification.**

The earlier browser/packaging milestone proved the five core browser cases at
its recorded snapshot. This work continues with governed execution rather than
repeating that milestone or treating a newer compile as equivalent evidence.

## Current finding

The production Kanban ticket executor can return `Ready` and `progress = 1.0`
after an auxiliary model produces prose, including when there is no configured
model or an outbound request fails. The worker then records positive proactive
feedback. Neither the prose nor copied source-event metadata proves that a tool
ran or that the work met its acceptance criteria.

## Small, tested batches

1. Add a host-owned report-verification extension to the existing ticket worker.
   Production must require this gate. Missing, failed, expired, cross-ticket or
   malformed verification blocks the result and clears unmeasured progress;
   it does not record successful feedback. Existing public report fields and
   the optional constructor behavior remain compatible. Missing verification
   capability refuses admission before invoking an executor or spending model
   budget; it does not execute first and merely relabel the result afterwards.
   A positive report commits its evidence before advertising `Review`; a failed
   evidence write cannot promote the card or record positive feedback.
2. Bind the existing `AgentRunner` and native SurrealDB repositories to ticket
   assignments. Persist an owner/board/card/attempt binding before execution;
   use the existing admission, budgets, approvals, cancellation and run journal.
   Do not introduce another agent framework or datastore.
3. Reuse `AcceptanceTaskVerifier` and trusted host evidence collectors. A run
   reaching `completed` is insufficient without independent acceptance evidence.
   No model narrative, ticket payload, or provider error fallback can mint that
   evidence. Park approval/verification states with the real run reference.
4. Exercise the six governed browser scenarios already added after the original
   milestone: approved write/readback, refusal without effects, selected-model
   continuation, cancellation of a held provider stream, crash recovery without
   replay, and immediate role-revocation enforcement. Use fresh fixtures only.
5. Continue populated upgrades, backup/restore, required-plugin readiness and the
   final platform/provider/workspace matrix. Keep these gates open until tested.

## Safety and provenance

- Worktree: `wt/proactive-advanced`, branch
  `feature/production-readiness-20261104`, based on `763020c`.
- Main's concurrent, uncommitted edits remain untouched. They are not silently
  imported into this worktree or represented as verified here.
- Builds use the shared `target/` cache, one Cargo job, and the opt-in verification
  executable. The operator process and datastore are never test fixtures.
- Unit tests of a trusted-verifier extension establish its enforcement semantics,
  not a working native evidence provider. Record native/API/browser evidence
  separately before claiming autonomous execution is operational.

## Verification recorded in this worktree

- `cargo test -p phoenix-bot --lib --locked -j 1 -- --test-threads=1`:
  **13 passed, zero failed or ignored**, including the new report-verification,
  unknown-progress and evidence-write-failure cases and the existing dispatcher/
  worker cases. This is a host-gate test, not evidence of a native autonomous
  executor or live provider.
- The initial CLI check failed on consolidation compatibility errors in
  `phoenix-runtime`: missing utility module paths, the relocated target-stamping
  build script, and six Rust-2024-only let-chain expressions in a Rust-2021 crate.
  Compatibility aliases and target stamping are restored additively; the three
   conditionals retain their behavior using nested `if let`.
- The follow-on runtime checks passed **8 build-info tests and 16 installation
  context tests**, with no failures or ignored tests. The subsequent CLI check
  still failed: the verification entry-point wrapper hid crate-root CLI modules,
  causing a cascade of 118 errors. Root compatibility exports are now restored
  for the wrapper, and both binary targets are being checked again. No successful
  CLI build or new browser run is claimed yet.
- Fixture binary discovery now supports `CARGO_TARGET_DIR` while requiring the
  dedicated `phoenix-verification` filename. It cannot fall back to the running
  operator's `phoenix` executable or a second, empty worktree build directory.
- `node --test --test-concurrency=1 scripts/verification-binary.test.mjs
  scripts/isolated-runtime.test.mjs`: **8 passed, zero failed or skipped**.
  These are discovery/isolation contract tests; no live backend or datastore was
  used by them.

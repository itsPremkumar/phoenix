# Production execution-safety batch

**Status: implementation and validation in progress; not production-ready.**

## Changes

- Native owner-scoped approval continuation inventory retains pending, approved
  and denied exact calls while their runs still wait for review/continuation.
  The original pending-only API contract is preserved.
- The utilities approval panel reads this inventory, keeps decided calls
  discoverable, gates decision/resume buttons by measured state, and confirms
  both the decision and completed continuation through authoritative responses.
- The runner rebinds transitional store access alongside injected repositories.
  Approval continuation reads the selected run repository and retains the saved
  model rather than silently using a changed installation default. A missing
  saved model refuses continuation before consuming the call.
- Core approval decision/resume and run cancellation/recovery paths enforce
  compiled permissions as well as ownership. Cancellation uses the narrow
  `runs:cancel` action. Decisions record the authenticated account identifier.
- Unreported/future tool receipt statuses remain unknown, not successful.
- Filesystem plugin composition retains gated registrations separately from
  automatically discoverable tools and preserves the host-authorized owner,
  thread, run and call context. The host still enforces approval and denial.
- Specialized file cards, summary totals and workspace projections report an
  applied operation/diff only after a completed receipt. Restored result output
  is joined to its exact call, not rendered as a separate assistant answer.
- Every runner admission now binds the selected model through the native run
  repository before provider execution. Existing model selections are immutable.
  This also replaces the explicit unavailable `set_run_model` facade path.
- Message list/page/run-history endpoints restore typed execution receipts using
  owner-scoped thread/run/call/tool identity, rather than inferring success from
  tool prose or from the enclosing run's completed state.
- Scripted-provider fixtures request actual filesystem tools in an exclusively
  owned temporary workspace. Writes require approval; shell remains disabled.
  Held requests exercise cancellation and process-crash recovery without any
  real provider credentials or operator data.

## Observed checks

- Five new real-engine storage tests pass: decided-call visibility, denial with
  erased arguments, owner/limit fences, cancelled/foreign run exclusion, and
  exactly-once consumption under racing continuations.
- 53 focused frontend transport/approval tests pass; typecheck passes.
- The filesystem composition regression passes for pending, approved and denied
  writes without widening automatic tool discovery.
- 151 focused frontend/relay tests now pass, including actual file-card markup,
  failed/unreported/unknown result honesty and persisted output correlation.
  Typecheck and 43 verification/provider/package tooling tests pass.
- Scripted-provider and fixture contract tests pass. The source audit now reports
  192 explicit unavailable facade operation paths (originally 194); these are
  method-path counts, not distinct feature counts or runtime acceptance evidence.
- The complete frontend run reported 3,086 passing tests and no failures/skips,
  but its source fingerprint changed while a Rust compile repair was made.
  It cannot earn final-candidate scope certification; rerun after inputs freeze.
- The later complete frontend run passed 3,109 tests, with zero failures/skips
  and unchanged inputs during that run. Subsequent Rust denial repairs require
  fresh final-candidate artifacts; this remains evidence for the recorded snapshot.
- Three native model-binding tests pass: immutable/idempotent selection, owner
  fences through both repository and facade, and rejected missing/invalid/late
  selections without accidental record creation.
- Four isolated persistent backup/restore rehearsals pass on unchanged inputs:
  exact all-table/schema equality, run/message/usage lineage and owner fences,
  corruption refusal before target creation, refusal to overwrite the source or
  an existing target, and quarantine of a checksummed but invalid dump.
- API/runner Rust regressions and the rebuilt isolated runtime are under
  validation. Compilation failures are recorded and corrected, not treated as
  successful tests.

## Browser release gate

The expanded E2E suite must prove real approved file writes and readback/digest
receipts, denial without a write, retained non-default model selection, prompt
cancellation of the actual upstream request, crash reconciliation without
automatic replay, and immediate permission revocation in a retained session.
These cases are not marked passed until exercised against the rebuilt backend.

## Delivery status

The earlier optimized binary build succeeded, but packaging correctly refused
frontend assets from a different source fingerprint. No mixed-version package
was produced or deployed. A final frozen candidate must rebuild/verify both
runtime and assets. Docker execution remains separately blocked by the local
daemon; live-provider, populated upgrades/restores, full capability parity,
resource limits and desktop delivery remain open release gates.

No live database or retained backup was changed and no operator process was
stopped. All execution fixtures use their own processes, ports and datastores.

> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

# Phoenix-specific autonomous quality gates

For every full-project sweep and production-readiness review, use the current Phoenix architecture and the actual runtime inventory. Never manufacture coverage or a release verdict from partial results.

Pair every gate with the verification layers L1-L6 (campaign.md), the receipt and invalidation rules (evidence.md), and the honest-state vocabulary `UNRUN`, `BLOCKED`, `FAIL`, `PASS`, `INCONCLUSIVE`.

## 1. Fresh project truth

- Read `docs/STATUS.md`, `PHOENIX_LIVE_TEST_RESULTS.md`, `PHOENIX_UI_LIVE_TEST_PLAN.md`, and the feature acceptance workbook.
- Verify status freshness against the current Git SHA and source hashes.
- Regenerate stale reports using the verified inventory generator.
- Separate static inventory, test discovery, executed tests, and production acceptance evidence.
- Never treat an old `PASS` as evidence for a changed candidate.

## 2. Tool-selection intelligence

- Define expected and forbidden tools for each prompt.
- Test simple prompts that should require zero tool calls.
- Detect unnecessary, unrelated, repetitive, and circular tool calls.
- Verify model selection, tool arguments, execution results, and actual task completion.
- Track tokens, cost, tool calls, and latency per verified task.
- Enforce configured per-task and per-session budgets.
- Reject successful-looking responses backed by irrelevant or unauthorized tool execution.

## 3. Plugin runtime integrity

- Reconcile plugin definitions, registration, reachability, activation, and required-plugin readiness.
- Test load, unload, disable, re-enable, upgrade, and rollback.
- Verify SDK compatibility, manifest integrity, and capabilities.
- Check permission enforcement through every public entry point.
- Detect duplicate registrations and unresolved capabilities.
- Verify plugin failure isolation and host recovery.

## 4. Managed agent parity

Compare the same test scenarios across web, CLI, TUI, HTTP, desktop, ACP, and scheduled execution where supported.

Verify actor, model, conversation, tools, permissions, usage, checkpoints, terminal state, and durable results.

## 5. Durable execution and recovery

Test SurrealDB failure, interrupted writes, workflow recovery, worker lease expiry, stale commits, retry, and idempotency.

Run populated migration, backup, restore, and rollback tests through the isolated external database harness.

Never silently substitute another durable store.

## 6. Autonomous improvement governance

- Use authorized and consented evaluation examples.
- Keep separate training, validation, and held-out test data.
- Require independent review of candidate improvements.
- Verify the effective version and candidate digest.
- Test canary activation, rejection, and rollback.
- Never automatically promote an unverified improvement.

## 7. Complete release acceptance

Verify every supported deployment profile separately: development, supervised service, desktop, and container.

A release requires the exact candidate SHA, fresh frontend and backend artifacts, passing critical browser E2E, database recovery, security, and independent verification.

Unverified capabilities remain `BLOCKED` or `INCONCLUSIVE`. Never manufacture a release-ready verdict from partial results.

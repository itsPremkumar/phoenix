> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

# Part G - Phoenix Repository Conventions & Evidence Discipline

Durable rules extracted from the repository's own plans, playbooks, and ledgers (production master plan, advanced implementation plan, master advanced plan, master development prompt, autonomous sweep plan, UI live test plan, closed-loop system plan, subagent swarm plan, backend coverage plan, optimization plans, bug tracker, release readiness, CONTRIBUTING, SECURITY). Where a repository document conflicts with another or with the code, verify against the code/toolchain first (G13) and prefer the verified source.

## G1. Evidence levels and verification layers

Never promote a lower level of evidence into a higher claim.

**Evidence levels:**

- `E0` source inspection.
- `E1` replay/deterministic run of the recorded case.
- `E2` isolated environment (gateway, browser, external DB, scripted model).
- `E3` packaged artifact with a real provider.
- `E4` load/restart/restore/canary under realistic conditions.

**Verification layers for one case:**

- `L1` UI text/DOM/aria actually shows the expected state.
- `L2` API re-read returns the expected data (never trust the optimistic copy).
- `L3` independent DB read-back after reload/restart.
- `L4` logs - zero new ERROR lines AND required events present with fields.
- `L5` disk bytes (artifact exists, sensible size/hash).
- `L6` realtime second tab receives exactly one correct update.

A case passes only when every applicable layer agrees. Disagreement between layers is a defect even when the UI looks right. Read back saved fields one by one and verify the post-PATCH version.

**Capability ladder:** code implemented → compiled → unit tested → integration tested → real-provider tested → production-artifact tested → independently verified. Never collapse these levels.

## G2. Honest-state and verdict rules

- `PASS` requires a linked, sanitized receipt. A checked box without a receipt is an opinion.
- `BLOCKED` for unrun work, a missing prerequisite, an unavailable environment, or a provider outage. An outage is never `FAIL` and never `PASS`.
- `FAIL` only with observed wrong behavior and evidence.
- Unknown is not zero. Zero matches is a failure unless zero was explicitly expected; assert nonzero expected counts.
- A skipped, quarantined, filtered-out, or not-executed test is never green. A filter that matches no test is a failure.
- Distinguish environment facts from defects, and name pre-existing failures.
- Never convert test-file counts into readiness percentages.
- A gate that cannot fail is not a gate: prove it fails on a broken tree
  (`tests/qa-gates/gate_self_test.ps1`) before trusting gate changes; gates
  must fail closed (an UNCOVERED capability row means KEEP).
- Provider lanes: one deterministic fixture lane plus at most one authorized
  sandbox lane; retry across at most 3 lanes then `BLOCKED`; never auto-switch
  to a paid provider; an outage is never `FAIL` or `PASS`.
- Negative proof: every isolation or authorization claim needs a negative test
  (B must not see A's data), not just a positive one. Phoenix's bot isolation
  uses a codeword suite: two bots plus a control, `ALPHA-<epoch>`; set for A,
  ask B (must not see), ask A (must recall), reload - repeated for `bot`,
  `project:<id>`, and `shared:<name>` scopes. A negative-only suite passes when
  everything is broken, so always pair it with a positive control.
- Receipts expire: invalidate a receipt when the model, plugin, permission,
  schema, or source changes; never reuse evidence across a revision it did not
  observe.
- Receipt fields: case ID, SHA + diff digest, profile, expected/observed,
  effect count, restart result, exit code and counts, owner, independent
  reviewer; state `UNRUN|BLOCKED|FAIL|PASS`.
- Progress is reported per discipline (architecture, implementation, unit,
  integration, real-time, performance, documentation, production readiness)
  with percentages computed from tracked requirements; never invent a
  percentage.
- Label each finding `source-confirmed` (a traced branch or ownership fact) or
  `failure hypothesis` (needs a controlled reproduction).

## G3. Finding queue and campaign state machine

- Queue states: `open → claimed → fixing → gated → verifying → closed`, plus `regressed`, `escalated`, `blocked`, `deferred`, `dup-of`. A row absent from the queue is `open`.
- One writer for the queue (the lead/orchestrator). Hunters are read-only; concurrent appends lose updates.
- Only the lead closes a row. A row is never closed from a lane report alone: the lead re-runs every gate and an independent verifier re-checks.
- Two failed fix attempts ⇒ escalate with both reports attached.
- Every closed row gets a regression pin or an explicit `no test possible: <reason>`. Never re-file a known ID.
- Loop: `HUNT → FILE → TRIAGE → FIX → GATE → VERIFY → CLOSE/REGRESS → LEDGER`.
- `PHOENIX_BUG_TRACKER.md` is a human-readable projection; the repository's `qa/*.json` ledgers are generator-owned and never hand-edited.
- Reuse the repository's existing ID families (for example BM/BOT, PRJ, KAN, SCH, MEM, PRO, SUB/SWM, SEN, MSG, WF/RUN, DUR, CH/MCP, SK/HAR, FORG, AUTH/TEN, OPS); never invent a parallel ID scheme.

## G4. Parallel-agent ownership, WIP locks, and integration

- Assignment packet per worker: issue IDs, owned paths, gates to run, acceptance criteria, handoff format.
- One owner per file. Hunters are read-only. A lane that needs another lane's file stops and reports.
- Single-writer authorities (never edited by workers): Cargo.lock, workspace Cargo.toml, plugin SDK, migration ledger, generated inventories, config authorities, frontend API contracts, release workflows.
- WIP locks: one Cargo command at a time across all worktrees, one isolated-DB run at a time, browser only in the lead unless explicitly delegated.
- Separate worktrees, fixtures, ports, namespaces, browser contexts, and temp dirs per worker.
- Integrate in dependency order; rebase reviewed patches, then rerun the full gates.
- The independent reviewer is never the author.
- Lane counts are environment-provided configuration (documents disagree: three slots, four-slot setup, ten-lane target). Report the actual number; never assume one.

## G5. Fixture ownership, deploy/reverify, and stale binaries

- Before any write: prove the browser, gateway, and database belong to one isolated fixture (matching identifiers/config), never infer isolation from a healthy endpoint. An API re-read or page reload alone is not a DB check.
- One operator-authorized rebuild+restart. Preflight: git status, running PID/binary, `/api/health`, store reachable.
- Keep the previous binary for rollback. A regression found after restart is marked `regressed` with both revisions.
- A stale running binary means live behavior is unverified - recheck the deployed SHA before believing any result.
- Resume order for a handoff: `AGENTS.md` → active plan → handoff document → `git status`/HEAD → re-verify the running state, then continue. Handoff fields: SHA, phase, current task, pending integrations, uncommitted work, ownership, last successful commands, known failures, exact next action.

## G6. Release promotion and profile matrix

Promotion is blocked by dirty input, hidden skips, stale UI, or missing config authority.

- Publish only an artifact verified at the same SHA and promoted by digest.
- Rehearse a deliberately failing candidate to prove the pipeline uploads nothing on failure.
- An independent reviewer signs the exact digest.
- One row per release profile (dev/service/desktop/container); legend: `-` not proven, `x` failed, `ok` proven with receipt.
- Criteria: P0 closed with reproduction cases; acceptance evidence per advertised capability; no golden journey depends on a partial response or ephemeral state after restart; real external-DB browser acceptance; populated migration/restore drill; verified packaging artifact; supervised trial with rollback rehearsal.
- Canary abort on unauthorized access, duplicate effect, lost state, or unreconciled runs; rehearse rollback.
- The release profile is deliberately unoptimized for `phoenix-api`/adapters (OOM mitigation): do not "fix" it as a performance bug without measurement.
- Production container: non-root (uid 10001), read-only rootfs, `cap_drop: [ALL]`, explicit healthcheck, no default version args.

## G7. Interrupt-boundary fault matrix

For each durable operation, inject an interruption and verify no lost or duplicated effect:

- After admission / before claim.
- After claim / before effect (a fence change must reject the late commit).
- During DB loss: liveness continues, readiness reports degraded, and there is NO substitute store.
- After intent persisted / before send.
- After remote acceptance / before local ack (reconcile by idempotency key - never blind resend).
- After commit / before subscriber ack.
- During stop/cancel/revocation.
- Crash during a state machine: the row becomes `interrupted`, never replayed.

## G8. Observability and metric accounting

- Separate metric families; never conflate: process → liveness, → readiness, → first provider token, → first client-visible text, → terminal result, build time. A faster build is not evidence of a faster agent.
- Low-cardinality labels; monotonic clock; UTC timestamps; approval time reported separately.
- Explicit denominators for every rate; a timeout counts as a failed attempt; report task success vs attempt success separately; cost per accepted task; time-to-recovery separately.
- Required-event logging: zero new ERROR lines is not enough. 5xx logged at ERROR with correlation id, route, owner, entity, cause; refused mutations at WARN; swallowed failures never silent. Audit `let _ =`, `.ok()`, `unwrap_or_default()` on must-handle paths.
- Never log prompts, secrets, model reasoning, or page bodies.

## G9. Research quality and debugging order

- Score research cases on: required facts hit, supported and checked citations, unique usable sources. Zero denominator means unavailable, not perfect. A fabricated source blocks the case.
- Debug in dependency order: tool selection → tool call failure → ranking/extraction → context/citation/final generation. Fix the earliest broken stage first.

## G10. Self-improvement guardrails

- Separate development, validation, and sealed holdout data. The grader is untouchable by the agent under evaluation.
- No automatic promotion of prompts/policies/plugins from a single run.
- Protected list (changes require human approval): security policy, authorization, guardrails, evaluation thresholds, credentials, approvals, permissions, protected configuration, tests, release controls.
- Any promotion is canaried, records the observed effective revision, and has a rollback plan.
- Autonomy unlocks stage by stage; a failed safety prerequisite locks all later stages. Schedule pressure never justifies a promotion.
- Verify the full lifecycle: observe a real failure or weakness → classify → collect permitted redacted evidence → baseline → candidate → validate constraints → controlled evaluation → compare → unseen holdout → regression check → required approval → canary activation → verify behavior actually changed → measure → persist the active revision → verify restart → roll back → confirm restoration.
- Freeze baseline inputs and evaluation conditions; separate development examples from held-out ones; the candidate generator never modifies the grader.

## G11. Commit, change control, and version authority

- Local commits are authorized when the task allows; use conventional messages, stage explicitly, and record the resulting SHA. Never `--no-verify`, force-push, reset others' work, or push/publish without authorization.
- Gates only gain checks. Removing a check requires signed delete-gate evidence (`powershell/qa/gates/qa-delete-gate.ps1`; `scripts/qa` is a shim).
- No plugin surface is removed silently without a row in `docs/PLUGIN_MIGRATIONS.md`.
- Operator configuration is read-only to tooling; propose patches in `docs/PROPOSED_OPERATOR_PATCHES.md`.
- Version authority is `config/versions.json` + `sync-version.mjs`; never hand-edit derived manifests.
- TDD fail-first for behavior changes.

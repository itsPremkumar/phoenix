# Phoenix subagents and swarms - architecture consolidation and production-readiness plan

Status: ACTIVE. Related: `PHOENIX_MASTER_ADVANCED_PLAN.md`, `PHOENIX_BOT_MODE_ADVANCED_PLAN.md`, `PHOENIX_SWEEP_FINDINGS.md` (queue: SWM-*, LIF*, CTR7-6, UX4-11, UX6-15, RT-10), `PHOENIX_LIVE_TEST_RESULTS.md`.

## 1. Why this plan exists

The subagent and swarm surfaces have grown as separate features with overlapping concepts. The sweep found the same symptoms on both:

- duplicate models of the same idea (a "worker/subagent" represented by managed-subagent rows, batch items, delegation runs and swarm members);
- name-vs-id addressing that disagrees between routes;
- state machines that disagree with themselves (terminal batches relabelled, illegal transitions swallowed, counts that no longer sum to rows);
- limits declared in one layer and enforced in another (4096 vs 32);
- derived fields presented as measured (leader = first active member with no liveness; `"speculatively_requeued": []` claimed as a feature);
- dead endpoints and write-only data (`set_result` with no caller, results that can never exist);
- admission/rate-limit failures recorded as permanent failures.

Goal: one coherent, well-structured, reusable, production-ready system for BOTH, with the duplication removed and every state honest.

## 2. Guiding principles

1. One aggregate, one repository, one service. No parallel registries for the same concept.
2. Canonical identity is the record id. Names are aliases resolved once at the boundary, never re-resolved in each layer.
3. One shared state vocabulary and one transition table (the kernel's `TaskState` / batch state), with illegal transitions refused (409/422), never swallowed.
4. Terminal is terminal. Reopening is an explicit, audited operation.
5. A read never mutates. Work starts only from a POST or a supervisor tick.
6. Every count equals its rows or is labelled a cap/estimate.
7. Every failure is propagated, logged, or both - never rendered as success/empty/zero.
8. Owner scope on every query and write.
9. Same code path for the same concept: a batch and a swarm share the pool primitives (members, tasks, leases, supervisor), differing only in policy.
10. Production reads: pagination, bounded scans, indexes for the real filters.

## 3. Current inventory (what exists)

| Concept | Where it lives today | Overlap |
|---|---|---|
| Managed subagent | `managed_subagent_repository`, host routes `/api/subagents/*` | name-keyed upsert; ids vs names on control routes; result never written |
| Subagent batch | batch ledger (`subagent_batches.rs`, `batch_repository`) | own counters, own terminal rules, spawn-on-read |
| Batch item / child run | run rows linked from batch items | state vocabulary differs from batch |
| Delegation | phoenix-agent delegation + `/api/delegation/*` | global switch, batch output success on all-failed |
| Swarm | `swarm_repository`, `/api/swarms/*` | own member relation, own limit (32) vs advertised 4096, leader without liveness |
| Swarm member | `swarm_member` relation | not cascaded on bot delete |
| Swarm task | `task_swarm` edges + task rows | blocked tasks never settle the swarm |
| Swarm supervisor | tick in company_workforce | cancels/requeues via illegal transitions, results discarded |
| Swarm messages | group/message store | separate from subagent messaging |
| Presets | bot subagent preset | selection only |

## 4. Target domain model (one model, both subsystems)

```
Agent/Bot (identity) ── owns ──> Worker (managed subagent | swarm member | delegated child)
                                  │
                                  ├── belongs to ──> Pool (Swarm | SubagentBatch)
                                  │                    │
                                  │                    ├── members (with live state)
                                  │                    ├── tasks/items (leased, bounded)
                                  │                    └── supervisor policy (limits, admission, budget)
                                  └── produces ──> Run (durable) ──> Result/Checkpoint
Pool lifecycle: open -> running -> draining -> completed | failed | cancelled | reopened
Task lifecycle: the kernel TaskState (pending -> running -> completed | failed | cancelled | blocked) with one transition table
```

Rules:
- A **Pool** is the generic parent; `Swarm` and `SubagentBatch` are its two configured kinds (policy differs, mechanics are shared).
- A **Worker** is one addressable executor; its durable id is the record id; the name is a display alias.
- A **Task** is the unit of work with a lease, an owner, and a terminal state.
- Every state change writes one ledger event (audit), and the projection is derived from the ledger.

## 5. Consolidation workstreams

### W1 - Identity and addressing (remove duplication)
- One resolver: `resolve_worker(id_or_name)` used by every route; unknown -> 404, storage error -> 500 (never "not found").
- Remove parallel name-keyed paths (`/control/{id}` vs `/{name}/result`).
- Upsert by name becomes create-with-409 or an explicit merge that preserves id/state/result.
- Acceptance: every `{id}` route accepts the id the server itself returns; a duplicate name never resurrects a terminal worker.

### W2 - State machine unification
- One batch/pool state derivation from item states (no relabel of a succeeded batch to cancelled).
- Cancel on terminal -> 409. Retry never clears cancellation or pause. Reopen is explicit.
- Item admission RateLimited -> pending with backoff, not failed.
- Counts include every state (`cancelling` included) and always sum to total.
- Acceptance: property test - for any mix of item states, `sum(counts) == total_items`, and a terminal pool never changes state without an explicit reopen.

### W3 - Supervisor correctness
- Terminal aggregation includes `blocked`; unblock path exists.
- Cancel/requeue use legal transitions through a supervisor-owned path (a lease-aware cancel), and errors are surfaced, not swallowed at debug.
- Checkpoints use an assigned task id or a pool-level event.
- Pagination for the supervised set, or disclose the cap.
- Leader is derived from live, dispatchable members (existence + liveness join), never a fixed relation field.
- Acceptance: kill a member bot -> it is no longer leader and its tasks are unblocked/refused; a supervisor tick on a blocked task settles the pool.

### W4 - Ownership, admission, and crash safety
- Every by-id route owner-scoped (Principal + repository scope); foreign -> 404.
- Execution under the job's own owner scope (like `scheduled_jobs`), outcome writes checked.
- Claims are leases with expiry and recovery; a crash mid-run is `interrupted` and never silently replayed; manual runs return 202 with a run id (no inline 1800s request).
- Admission saturation is backpressure, never a terminal failure.
- Acceptance: two concurrent claims -> one lease; restart mid-run -> interrupted, not duplicated; manual run > 60s completes once.

### W5 - Reusable pool primitives
- A shared crate/module `pool` with: `PoolPolicy` (limits, admission, budget, concurrency), `PoolMember`, `PoolTask`, `Lease`, `PoolSupervisor` trait with the shared tick algorithm, and the shared state derivation.
- Swarm policy and batch policy are small configurations over it (no duplicate tick loops).
- Acceptance: both subsystems use the same supervisor test suite; one implementation of the count derivation.

### W4/W5 avoid over-abstraction: only the mechanics proven identical are shared; policy stays in each plugin.

### W6 - Data and API hygiene
- Cascade or refuse on bot delete (swarm_member, task_swarm, assigned_bot, managed subagent rows, settings).
- One canonical member limit constant used by projection and enforcement.
- Results/deliverables actually written (wire `set_result`) or the route reports unsupported.
- Pagination + limits disclosed on every list.
- Remove dead routes/write-only data or wire them.
- Acceptance: after deleting a worker, no relation names it and no list shows it.

### W7 - Observability and audit
- Log every admission refusal, lease reclaim, supervisor action, cancelled/requeued task, and lost write (with correlation id).
- One ledger event per pool/task transition.
- A "pool health" read: members live/total, tasks by state, leases expired, last supervisor tick.

## 6. Production-readiness checklist (both subsystems)

- [ ] Canonical ids, alias resolution at the boundary only
- [ ] One transition table, illegal transitions refused
- [ ] Terminal immutability + explicit reopen
- [ ] Lease claim, expiry, recovery, no double execution
- [ ] Backpressure instead of terminal failure
- [ ] Owner scope on every read/write; foreign ids 404
- [ ] Pagination, bounded scans, indexes for real filters
- [ ] Counts equal rows (or labelled caps)
- [ ] No read-triggered execution
- [ ] Every discarded result logged or propagated
- [ ] Audit event per transition
- [ ] Unit + DB-backed + integration tests per workstream
- [ ] Migration plan for the member/limit/cascade changes
- [ ] Docs updated (architecture/MULTI_AGENT.md)

## 7. Phased implementation

| Phase | Work | Exit |
|---|---|---|
| 0 | Register the subsystem's open rows (SWM-*, LIF*, SCHM-adjacent) and build a test harness (two bots, one swarm, one batch) | harness green |
| 1 | W1 identity and W2 state machine | property tests pass |
| 2 | W3 supervisor and W4 ownership/crash safety | lease/restart tests pass |
| 3 | W5 shared pool primitives | both subsystems on one supervisor suite |
| 4 | W6 data hygiene and W7 observability | cascade and ledger tests pass |
| 5 | UI alignment (Team Ops, Subagents catalog, bot Work tab) | no dead controls, counts equal rows |
| 6 | Full matrix verification and closed loop | no open S1/S2 |

## 8. Parallel lane allocation

| Wave | Lane | Exclusive paths |
|---|---|---|
| H | 2 hunters (lifecycle, contract) | read-only |
| A | identity/state | managed_subagent_repository, subagent_batches.rs, batch_repository |
| B | supervisor | company_workforce.rs (swarm regions), swarm_repository, state.rs |
| C | ownership/admission | delegation.rs (api + agent), serve.rs (automation/lease regions) |
| D | pool primitives | new shared module + both plugins |
| E | UI | TeamOpsSection, SubagentsSection, bot Work tab |
| V | verifier | read-only |

Rules: one owner per file, Cargo serialized, lead gates every scope.

## 9. Closed-loop verification for this subsystem

- Hunters rotate: lifecycle (CRUD/state), contract (client vs server), truth (invented states), boundary (ids/auth/limits), realtime (swarm stream cursor, batch board).
- Each fixed row re-runs its original repro + a changed variant.
- Exit: no open S1/S2 in the subagent/swarm sections of the queue; the property tests (count summation, terminal immutability, one-lease) pass in CI.

## 10. Risks

| Risk | Mitigation |
|---|---|
| Over-abstraction in W5 | share only proven-identical mechanics; keep policy per plugin |
| State-machine breakage during migration | property tests + ledger projection kept during the transition |
| Shared-file conflicts | exclusive paths per lane; lead integration |
| Behavior change for operators | terminal/reopen semantics documented and audited |
| Scope creep | the phase exits are the contract |

## 11. Agent assignment prompt (copy-paste)

```markdown
You are the subagents/swarms consolidation lead for Phoenix at
C:\Users\PREM KUMAR\Videos\phoenix (Rust host + React frontend + external
SurrealDB, shared checkout - other lanes may edit other files).

READ FIRST, in order: AGENTS.md; PHOENIX_SUBAGENTS_SWARM_ARCHITECTURE_PLAN.md
(your assignment); PHOENIX_MASTER_ADVANCED_PLAN.md; PHOENIX_SWEEP_FINDINGS.md
(the queue - never re-file a known row); PHOENIX_LIVE_TEST_RESULTS.md.

HARD RULES: external SurrealDB only; no #[allow]/#[expect]/@ts-ignore/as any;
no new unsafe; no weakened tests; fix at the cause; one owner per file (check
git status/diff before editing); one Cargo command at a time
(CARGO_TARGET_DIR=C:\phx-t, CARGO_INCREMENTAL=0, -j 1); DB tests only via
powershell/tests/Run-IsolatedDbTests.ps1; no commit unless asked; unrun = BLOCKED.

YOUR JOB: execute the plan's phases in order (W1 identity, W2 state machine,
W3 supervisor, W4 ownership/crash safety, W5 shared pool primitives, W6 data
hygiene, W7 observability, then UI alignment). Use parallel subagents with
exclusive paths (target 10 lanes). For every change: RED test first, then fix,
then GREEN, then the gate (bun run typecheck + matching unit tests, or
cargo check -p <crate> --all-targets -j 1 + isolated DB tests), then report
id, file:line, fix, test, exit codes, residual risk. Update the queue-state
line and stop at the phase exit criteria.
```

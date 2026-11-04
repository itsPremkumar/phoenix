# Phoenix Agensh-Inspired Decentralized Swarm Plan

**Status:** implementation in progress; SurrealDB swarm lifecycle foundation, owner-scoped API wiring, task admission checks, heartbeat-backed worker inventory UI and authenticated task claim/lease renewal routes are being added.
**Research checked:** 2026-10-26 (Asia/Kolkata).
**Reference:** [`microsoft/Agensh`](https://github.com/microsoft/Agensh), cloned for review at commit `0468a3e6a58b51dc2b84871fcaa0df22b0d1033e`.
**Reference documents reviewed:** upstream `README.md`, `REPRODUCE.md`, `SECURITY.md`, `scripts/README.md`, `docker/README.md`, `tools/README.md`, `demo/README.md`, and component guides in `board-service/`, `mini-router/`, `agent/`, and `secret-service/`.
**Implementation boundary:** Phoenix-native Rust crates, Phoenix's Next.js/TypeScript operator UI, and SurrealDB as the durable graph/event store. Agensh is a behavioral reference, not source to transplant.

## 1. Executive goal

Extend Phoenix with a self-organizing, durable multi-agent execution fabric. Workers discover eligible work, claim it under leases, exchange bounded peer messages, publish findings to shared context, verify results and integrate changes. The scheduler remains a thin admission and safety boundary; it does not centrally micromanage every reasoning step. Phoenix retains ownership of provider calls, identity, tool permissions, budgets, approvals, cancellation, run journals and evidence-based completion.

The product target is **capacity for at least 4,096 registered/connected workers per deployment**, with separately configured active provider concurrency. This exceeds the 1,024-worker reference configuration while keeping a worker count distinct from simultaneous model requests or a quality guarantee. Scale testing must report host resources, provider quota, registered and connected worker counts, active requests, queue delay, failure rates, and evaluator results. The checkout started with a 32-member swarm roster and 16-task concurrency cap. This branch raises the roster ceiling to 4,096 profiles but does not yet provide 4,096 connected worker sessions; its SurrealDB claim path still excludes assigned tasks and active concurrency remains 16.

## 2. What Agensh does and what Phoenix already has

Agensh's released loop is gather context → discover/claim a subtask → act → verify → merge → repeat. Its workers coordinate through shared workspace, messages and shared context instead of one central orchestrator. The public reproduction package uses Copilot ACP worker sessions, Gitea for workspace/PRs, Mattermost for messaging, a board service for claims/context, and bootstrap-issued credentials. It contains host-side lifecycle tooling and an experimental 1,024-worker configuration. Its reported benchmark outcomes are claims for its own harness, model, tasks and evaluation conditions; they are not Phoenix results.

Phoenix already provides Rust-owned agent execution, persisted goals/tasks/DAGs, expiring task leases and retries, verifier-gated completion, bots and swarms, bot DMs/swarm messages, a global kill switch, task ownership and budget checks, plans/events, multiple workflow strategies, and a TypeScript Team Ops UI with swarm structure, blackboard and telemetry views. The largest concrete gap found in this checkout is the SurrealDB swarm repository: start/assignment, lifecycle transitions, event listing, member add/remove and settlement returned explicit “not implemented” errors even though the SQLite implementation and API contracts already exist. This is the first implementation slice in this branch.

### Reference release and operating constraints

The upstream repository still shows a single initial release commit (dated 2026-10-23); its 2026-10-24 announcement describes the released 1,024-agent system and reports separate results for GPT-5.6-sol and GPT-6.1-sol. Those are upstream claims under their stated ProgramBench tasks, model, reasoning, time and network conditions. The current release is a single-node Compose setup: a generator creates shared services plus one worker/router pair per configured agent, an internal network isolates most services, a model proxy supplies outbound model access, and each worker has private home/token/socket mounts. MySQL persists board/event history, while Gitea and Mattermost provide workspace and messaging. Phoenix should preserve those useful isolation and provenance properties while avoiding an unbounded local process per idle worker. The shipped reboot guard also makes broad `omcgitea-*` matches; Phoenix's operational controls must be scoped to its own deployment identity and expose dry-run previews before bulk cleanup.

## 3. Architecture

```text
Operator UI / API / CLI
        │ create/review/activate; inspect live measured state
        ▼
Phoenix Rust API + policy/admission boundary
        │ durable goal, DAG, bot profile, budget and team state
        ▼
SurrealDB graph + transactional event journal
  goal ─ task ─ task_dep       swarm ─ swarm_member ─ bot
              task_swarm ─────┘       workforce_event
  shared_context, claim/lease, message, worker heartbeat, run/evidence links
        ▲                                   │
        └──── worker long-poll / event feed ┘
             ACP, Phoenix AgentRunner, or registered worker adapters
```

### Ownership and trust

- Tenant/owner scoping is applied in every query, mutation and relation traversal. Never accept an owner id from an agent payload as authority.
- A signed, short-lived worker credential identifies worker + owner + permitted swarm and is rotated/revoked by Phoenix. Secrets stay in the secret store and never in prompts, UI payloads or event bodies.
- Capability declarations support task matching and observability only. They never grant tools; the existing Phoenix runtime policy remains authoritative.
- Messages, task descriptions, shared notes and peer outputs are untrusted input. Keep provenance, size bounds and injection-aware prompt delimiters; do not silently elevate their trust.
- A result becomes complete only through the existing trusted executor/verifier/review flow. A peer vote, heartbeat or model assertion is not evidence.
- Preserve least privilege for source workspaces, network egress, shell, patches and credentials. Integrate changes through isolated workspaces/branches and explicit checks.

## 4. Detailed workstreams and acceptance criteria

### A. SurrealDB parity and durable schemas (Rust)

1. Complete owner-scoped implementations for `SwarmRepository`: create/read/list, membership, strategy validation, atomic task assignment, legal state transitions, event replay and settlement.
2. Persist assignments as graph edges and use atomic conditional updates so two starters cannot own one task. Task assignment, state/lease and journal changes must commit together.
3. Enforce active goal, dispatchable member, fleet kill switch, task eligibility, strategy/DAG shape, ownership, budget and existing concurrency policy on the server.
4. Store event sequence numbers, actor, timestamp, transition and bounded structured payload. Make replay cursor-based and safe under reconnect.
5. Implement parity tests against the SQLite contract: owner isolation, duplicate membership, concurrent start/claim, restart, cancellation, dependency plans, each terminal classification, report bounds and idempotent retries.
6. Track parity for messages, bot/member liveness, shared context, worker leases, task/run usage rollups and migration; no stub may report success.

### B. Self-organized claim and lease protocol (Rust)

- Long-poll or stream a bounded set of eligible tasks. Include dependency readiness, declared role/capability hints, deadlines, task risk, required review and an opaque claim token.
- Atomically claim with owner + worker + swarm + lease generation + expiry. Renew with jitter; stale generations cannot renew, submit results or release another worker's lease.
- Recover expired work deterministically with attempt limits and backoff. Preserve partial artifacts and record why work was reclaimed.
- Avoid central hot spots with partitionable owner/swarm queues, stable sharding, bounded pages and backpressure. Use no global fan-out for every worker poll.
- Support worker reconnect/resume from a durable event cursor and explicit cancellation acknowledgements.

### C. Peer messaging and shared context (Rust + SurrealDB)

- Direct, topic, task handoff, blocker, artifact reference, verification request and integration proposal message kinds; idempotency keys, correlation ids, TTL, acknowledgement and bounded payloads.
- Scoped shared notes with append-only revisions, author/worker id, source task/run, evidence references, timestamps, tags and explicit confidence. Conflict detection and superseding links; no silent overwrites.
- Retrieval by goal/task/topic/worker and relevance, bounded by token/byte budgets. Context carries provenance and trust label to the model.
- Event/changefeed delivery with resumable cursor, duplicate tolerance, per-worker subscriptions and quiet idle workers.

### D. Emergent roles, planning and integration

- Workers may propose decomposition, claim independent subtasks, request a specialist, review peer work or volunteer for integration. Keep bounded role templates (research, design, implementation, test, security, integration) and human override.
- Dynamic decomposition produces a draft DAG with explicit dependencies, acceptance checks, risk and estimate. Validate size, cycle, role allowlist and budget before persistence. Activation remains operator/policy controlled.
- Artifact integration uses isolated git workspaces/branches, explicit ownership/locks, patch manifests, deterministic merge order, conflict reports and CI/evidence gates. A merge never occurs because a model says it succeeded.
- Result synthesis cites task/run/evidence IDs; consensus is advisory unless a configured verifier accepts evidence.

### E. Operations, limits and failure recovery

- Separate configured worker capacity, provider request concurrency, per-owner and per-swarm limits, model quotas, and rate limits. Admission is fair and bounded.
- Budget dimensions: wall time, task attempts, input/output/total tokens, cost, steps, tool calls, storage and message throughput. Reserve before dispatch where measurable; reconcile actual usage after each call; block new work when exhausted.
- Heartbeats, queue age, lease expirations, retries, dead-letter outcomes, worker disconnects, provider saturation, event lag and DB health. UI numbers only come from measured endpoints.
- Restart recovery replays journal, reconciles leases and run state, marks uncertain side effects for review, and resumes only idempotent work automatically.
- Backups, restore drills, schema migration compatibility, retention and per-owner export/deletion policy.

### F. TypeScript operator experience

- Extend Team Ops with connected workers (online/stale/unavailable from server), queue depth/age, active claims/leases/expiry, retries, throughput and provider capacity. Distinguish unknown/unavailable from zero.
- Per-swarm graph: DAG, ready/running/blocked/verified tasks, owner, dependencies, attempts, evidence and artifact links; event timeline with filters and cursor reconnect.
- Peer blackboard: search, topic filters, author/provenance, trust labels, revisions and conflict/supersession links. Compose messages with visibility, size and task scope.
- Controls: create/review/activate, pause/resume/cancel, drain worker, revoke credential, reassign expired task, budget/concurrency edit where supported. Confirm risky actions and re-read server state after mutations.
- 4,096-worker fleet view uses virtualization, aggregation and sampling; no rendering thousands of full transcripts at once. Add accessible status, keyboard use, responsive layout and explicit empty/loading/error states.
- TypeScript client uses shared transport. Route coverage, exact payload mapping and tests are required for every new endpoint.

### G. Scale, quality and release gates

- Load profiles at 1, 8, 32, 128, 512 and 1,024 registered workers; progressively test active concurrency under a controlled provider stub and SurrealDB.
- Measure p50/p95 claim latency, event lag, lease churn, DB query cost, task throughput, memory per idle worker, reconnect time, duplicate-claim rate and fairness.
- Inject crashes, network partitions, slow consumers, stale leases, DB failover and provider throttling. Verify no duplicate side effect and no cross-owner access.
- Compare 1-worker and multi-worker quality on a fixed task set with identical prompts/models/time/token/cost budgets. Report raw outcomes and variance; do not infer improvement from worker count.
- Release only when storage parity, migration, auth isolation, API contract, browser UI, recovery and resource ceilings pass. Default capacity remains conservative and configurable.

## 5. Phased delivery

| Phase | Deliverable | Gate |
|---|---|---|
| 0. Foundation | SurrealDB lifecycle + assignment + settlement; parity tests; this plan | Existing SQLite contract represented in SurrealDB with tenant isolation |
| 1. Durable control plane | Worker identity, leases, heartbeats, claim/reclaim and replayable events | Concurrent claim and restart recovery are correct |
| 2. Collaboration | Typed peer bus, acknowledgements, shared-context revisions and retrieval | Provenance and bounds survive persistence/replay |
| 3. Self-organization | Worker discovery, proposal DAG, role hints, peer review and integration flow | All generated plans are bounded and reviewable; verifier still gates completion |
| 4. Operations UI | Fleet, DAG, claims, event log, blackboard, limits and recovery controls | UI reports server facts and handles unavailable states honestly |
| 5. Scale/security | Load, chaos, multi-tenant security, provider limits and quality evaluation | Reproducible results at the declared 4,096-worker capacity and documented active concurrency ceilings |

## 6. Current branch implementation

This branch begins Phase 0 in `phoenix-storage-surrealdb/src/swarm_repository.rs`: owner-scoped member operations, strategy validation, assignment edges, legal transition events, and bounded terminal reports. The API accepts an injected `SwarmRepository`, binds it to the authenticated owner in request-local state, and routes swarm CRUD/lifecycle/member/event/task/graph endpoints through that contract. The CLI's SurrealDB repository bundle supplies the adapter; SQLite remains the fallback. It raises the registered bot-profile roster ceiling to 4,096, batches SurrealDB membership lookups, and exposes the server-reported roster limit in Team Ops separately from the current 16-task concurrency ceiling. The task dispatch path now considers swarm assignment, global kill switch, bot dispatchability, swarm/task concurrency, dependencies, routing readiness, wallclock, task-count and usage-budget admission. Worker APIs now include claim, lease renewal, completion, failure, cancellation polling/acknowledgement and owner-scoped expired-lease recovery, backed by the task repository's lease-fenced storage operations. Inputs have request bounds and completion continues through Phoenix's existing verification-aware repository path. The request currently carries a worker ID; it is not yet backed by separate signed, revocable worker credentials, so deployments must treat the authenticated owner token as the trust boundary. Team Ops has a worker fleet tab showing heartbeat age, dispatchability and liveness counts with search, filters and virtualized rows. The endpoint explicitly labels heartbeat age as its evidence and does not imply a live socket. Typed frontend helpers expose the worker operations; the operator fleet view does not call them.

This is still a foundation, not a scale-ready worker mesh: the API task repository/runtime scheduler seam remains partially SQLite-backed; signed worker sessions, lease claim/renew/reclaim endpoints and event streaming are not implemented; budget settlement parity and atomic multi-record start semantics need work; and no claim of 4,096 connected agents is made. The current fleet UI is a read-only heartbeat inventory, not a connected-session registry or live queue monitor. Do not treat Phase 0 as complete until compile/fix, API/runtime scheduler integration, in-memory SurrealDB lifecycle validation, transactional audit of task assignment state/events, assigned-task claim support, precise budget/result parity and crash recovery are completed.

### Code inventory and next implementation files

The following files are the concrete implementation surface; “existing” means Phoenix already has the subsystem and should be extended through its established contracts rather than duplicated.

| Capability | Primary code locations | Work still required |
|---|---|---|
| SurrealDB swarm lifecycle, membership, task links and reports | `crates/platform/storage/phoenix-storage-surrealdb/src/swarm_repository.rs`, `schema.rs`, `runtime.rs` | Audit transaction boundaries, event sequence/replay, restart and concurrent-start correctness; finish parity and schema migrations |
| Task admission and assigned-task claims | `crates/platform/storage/phoenix-storage-surrealdb/src/core.rs`, `task_repository.rs`, `crates/phoenix-storage/src/workforce.rs` | Atomic lease generation and owner checks, renew/reclaim, assigned task path parity, stable error taxonomy, prevent TOCTOU across task/run/swarm records |
| API routes and owner-scoped repositories | `crates/hosts/phoenix-api/src/lib.rs`, `workforce.rs`, `state.rs` | Worker credential issuance/revocation, claim/renew/ack, cursor events, queue/lease metrics, shared-context and peer message endpoints |
| SurrealDB runtime wiring | `crates/hosts/phoenix-cli/src/serve.rs`, `crates/platform/storage/phoenix-storage-surrealdb/src/lib.rs` | Ensure every runtime scheduler repository is Surreal-backed in this mode; migrations, graceful recovery and configuration |
| Existing goals, tasks, verification, policy and message contracts | `crates/kernel/phoenix-core/src/`, `crates/phoenix-storage/src/`, `crates/platform/runtime/phoenix-runtime/src/` | Add typed collaboration proposals, provenance and durable worker/lease/context abstractions while retaining Phoenix policy as tool authority |
| Team Ops API client and interfaces | `apps/frontend/src/lib/teamops.ts` | Add typed clients for worker sessions, leases, queue telemetry, cursor events, blackboard revisions and control actions |
| Worker fleet operator interface | `apps/frontend/src/components/sections/TeamOpsSection.tsx` | Current read-only heartbeat inventory; add sessions, claims/leases, queue age, event lag, capacity and audited controls |
| Swarm DAG, blackboard and telemetry panels | `apps/frontend/src/components/sections/TeamOpsSection.tsx`, `apps/frontend/src/lib/swarm-structure-view.ts`, `apps/frontend/src/lib/teamops-progress.ts` | Wire each view to implemented route responses, include provenance/evidence links and resumable timelines |
| Durable contract documentation | `docs/AGENSH_PHOENIX_SWARM_PLAN.md` | Keep capability status, API payloads, ceilings and evidence updated; document deployment and operations after implementation |

Feature delivery order: (1) transactional Surreal parity and runtime adapter completeness, (2) credentialed workers with atomic lease lifecycle and recovery, (3) typed peer messages plus append-only shared context, (4) bounded self-decomposition and verifier-gated integration, (5) operational telemetry and controls in the UI, (6) load/chaos/security/quality release gates. “More agents” means a configurable registered-worker ceiling and measured connected sessions; it must not bypass provider concurrency, owner fairness, budget reservations, safety policy or host-resource admission. The requested 1,024-worker baseline and any higher capacity need progressive load evidence before being advertised.

## 7. Source notes

- [Microsoft Agensh repository](https://github.com/microsoft/Agensh) — current source and release README.
- [Agensh reproduction guide](https://github.com/microsoft/Agensh/blob/main/REPRODUCE.md) — topology, configuration and experiment caveats.
- [Agensh board service](https://github.com/microsoft/Agensh/tree/main/board-service) — shared context and work claims.
- [Agensh mini router](https://github.com/microsoft/Agensh/tree/main/mini-router) — event routing and messaging.
- [Agensh launch scripts guide](https://github.com/microsoft/Agensh/blob/main/scripts/README.md) — startup, budgets, recovery and export.
- [Agensh deployment guide](https://github.com/microsoft/Agensh/blob/main/docker/README.md) — single-node network, worker, proxy and host resource configuration.
- [Agensh tools guide](https://github.com/microsoft/Agensh/blob/main/tools/README.md) — Compose generation, cleanroom submission export and score reporting.
- [Agensh security policy](https://github.com/microsoft/Agensh/blob/main/SECURITY.md) — vulnerability-reporting boundary.
- [Agensh report](https://arxiv.org/abs/2609.26781) — paper/preprint describing the approach and reported experiments.


# Superagent advanced runtime implementation

## Scope and working rules

- Continue on `main` from `0d1279a`, preserving the unstaged Wave-3 changes.
- The operator explicitly authorized D3 multi-project isolation, E1 ticket costs,
  E4 decision reuse/epistemics, and E5 delegation on 2026-11-06.
- Reuse Phoenix's canonical agent loop, bot profiles/behavior modes, tool
  registry, durable run/task/usage repositories, memory/graph providers, and
  delegation services. Do not add a second agent loop or datastore.
- Channel connections remain excluded. No live merge, deployment, paid provider
  action, staging, commit, push, or unrelated cleanup is authorized by this work.
- Shared Cargo target and the existing approved test runner remain in use;
  each Cargo invocation has a limit below ten minutes.

## Implementation order

1. **Runtime safety:** inherited tool-invocation guards, trusted caller identity,
   correct re-rooting of plugin-backed filesystem/sandbox providers, and bounded
   supervised worker cancellation.
2. **Actual execution and bot mode:** a scoped turn on the canonical agent-loop
   contract, durable ticket/session/run linkage, persisted bot specialization,
   behavior-mode reuse, and honest host-verified reports.
3. **Durability:** model-history input receipts, restart recovery, actual artifact
   close reconciliation, stored-first outbound delivery, and audit correlation.
4. **Project and model policy:** additive owner/workspace/project scoping,
   per-project roots/policies, role models, fail-closed provider selection,
   canonical measured usage and ticket budgets.
5. **Intelligence:** owner/project-scoped memory and graph recall, complete rule
   verdicts and bounded assessment windows, exact-decision reuse, advisory
   epistemic suggestions, and existing fenced delegation/council services.
6. **Operator surface and acceptance:** truthful readiness, needs-human actions,
   execution evidence/costs/delegation views, failure-path tests, and relevant
   frontend checks. External transport and platform limitations are reported
   separately from implementation.

## Verification baseline

The preceding formal Superagent Cargo run passed **364 library + 35 integration
tests** (399 total), and **5 architecture gates**. These are the baseline, not
proof of the new runtime implementation. New verification results and remaining
limitations will be recorded here as each increment completes.

The first tools-only Cargo check reached its 590-second ceiling while waiting
for/rebuilding the shared dependency graph. It did not reach a final crate
result and is not counted as a successful check; other Cargo jobs were left
untouched.

## Advanced runtime progress (2026-11-06)

All changes remain on `main` at `0d1279a`, unstaged, uncommitted and unpushed.
The existing Wave-3 implementation and unrelated user work are preserved.

| Increment | Implementation / evidence |
|---|---|
| Canonical worker execution | `phoenix-cli/src/server/superagent_runtime.rs` replaces the summary-only worker with host-scoped `AgentLoopService` execution and independent command measurements. No measurements means **Blocked**, not Ready. |
| Bot reuse | Persisted profile specialization, existing `BotBehaviorModeRegistry`, and the opt-in `superagent` behavior mode; profiles do not grant tools or budget. |
| Tool safety | Inherited invocation guards, internal-tool refusal, request-local roots for delegated filesystem providers, and owned process pools. |
| Input durability | Owner-scoped inboxes atomically commit transcript input and consumption receipts; transport `read` alone is not proof of model-history insertion. |
| Project repositories | Owner/workspace/project-qualified physical IDs, compatible logical IDs, scoped policies, cursors, approvals, effects, receipts and runtime bindings. |
| Project activation | One plugin ID, one tool catalog, one route contribution; existing Phoenix projects selected by owner, per-project roots/prompt/policy, authenticated project panels, reverse cleanup on failure. |
| Model-cost hardening (in flight) | Canonical budget cost reservations; first-call pricing checks; scoped fallbacks and auxiliary requests cannot bypass the accounted router path; indeterminate requests do not count as free. |
| Trusted project context (in flight) | Host-only tool scope and run-scope markers; project-scoped agent memory; original request retained through delegation. |

### Commands established so far

All Cargo commands use the shared target; tests use the approved relocation
runner without changing assertions, sandbox policy, ACLs, or stack limits.

- `cargo check -p phoenix-agent --locked`: passed before the newest cost/scope edits.
- `cargo check -p phoenix-cli --locked`: passed twice (1m 51s and 2m 44s),
  including project host composition. Existing TUI warnings remain.
- `cargo test -p phoenix-agent --lib scoped::tests ...`: **5/5 passed** after
  heap allocation fixed the Windows retry stack overflow (14.02s test time).
  Newer scope/cost tests still require a fresh run.
- `cargo test -p phoenix-superagent --lib project_tests ...`: **4/4 passed**
  (10.89s), including real loopback HTTP owner isolation and activation rollback.
- Superagent repository tests: **6/6 passed**, including four project-isolation tests.
- Cross-session receipt tests: **5/5 passed**, including rollback on insertion failure.
- Unified execution library: **22/22 passed**.
- Plugin SDK library: **44/44 passed** before two additional handle/context tests.
- `cargo test -p phoenix-core --lib ...`: **91/91 passed**, including three
  new cost-reservation/indeterminate-result tests.
- The first `phoenix-models` scoped-budget test command hit **590000 ms** during
  dependency/test compilation; no model-test result is established from that command.

### Remaining acceptance work

- Finish and verify governed router assessments, full rule-verdict coverage,
  bounded context/images, reliable per-role/ticket costs and revalidation.
- Attach canonical memory/GraphRAG and retrospective indexing; wire exact
  decision reuse and advisory epistemics through genuine plugin services.
- Finish bounded subagent/swarm/council integration with inherited constraints,
  canonical state/leases, cancellation ownership and evidence-only acceptance.
- Complete artifact-close reconciliation, configured non-channel transports,
  stored-first outbound delivery and operator/frontend views.
- Run fresh focused and full Superagent suites, architecture gates, Clippy,
  and applicable frontend typecheck/tests. Previous Wave-3 full-suite results
  are not evidence for these newer changes.

OS deny-read/egress limitations, live external execution, restart/restore drills,
production audit-chain certification, and full frontend E2E remain unverified.
The default deny-network process policy refuses unsupported Windows execution;
it must not silently degrade to trusted-local execution.

> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

## C14. Prompt, UI, and workflow test catalog

Maintain a versioned catalog at `qa/cases/`. At minimum include:

### Core UI and navigation

- Fresh install/start, first launch, dashboard, primary routes, back/forward,
  refresh, deep link, not-found route.
- Login/logout/session expiry/unauthorized redirect using synthetic accounts.
- Forms: valid/invalid input, empty fields, boundary lengths, repeated submit,
  keyboard submission, validation, reset.
- Search/filter/sort/pagination/empty results.
- Dialogs, menus, tabs, drawers, toasts, notifications, tooltips, keyboard
  shortcuts.
- Responsive layout, theme changes, zoom, long text, loading and error states.

### AI chat and agent execution

- New conversation, rename, delete (test data only), switch conversations,
  reload and restore.
- Send prompt, multi-turn follow-up, long prompt, rapid double-submit,
  edit/retry/regenerate where supported.
- Streaming start, token updates, completion, partial failure, stop/cancel,
  reconnect, duplicate prevention.
- Plan/task list, progress status, subagent spawn/complete/fail, result
  aggregation, approval/blocker state.
- Tool call success, tool call failure, invalid schema, permission denied,
  timeout, retry, and cancellation.
- Memory read/write/isolation and context boundary tests using synthetic data.
- Model routing/provider fallback, provider unavailable, rate limit, empty
  response, malformed output, and structured output.

### Plugin lifecycle

- Discover, install, configure, enable, invoke, update, disable, uninstall,
  reinstall.
- Missing manifest field, invalid version, unavailable dependency, permission
  denied, plugin crash, slow startup, malformed tool output.
- Duplicate plugin registration, incompatible plugin versions, protocol
  mismatch, host restart, and recovery.

### Cross-layer consistency

- Browser action creates expected API request, DB mutation, plugin invocation,
  and final UI state.
- Failed browser/API request does not create partial or duplicate DB state.
- Database transaction and frontend cache remain consistent after
  retry/reconnect.
- Auth/tenant context is propagated consistently through frontend, API, agent,
  plugin, and DB.
- Logs/traces for a single user journey share correlation identifiers.

### Web research journeys

Maintain the master prompt's fixtures: latest Rust release; `asyncio.gather` vs
`TaskGroup` with links; Node stable vs LTS; WebSockets vs SSE; three independent
sources on a discovery with disagreements; a fictional product (honest
uncertainty); a structured report with verified links and a comparison table;
re-check the second source of a previous answer and correct unsupported claims.

For each, monitor: tool selected, registered tool invoked, provider contacted,
results received, sources selected, actual pages inspected, extraction success,
duplicate removal, citations support claims, links accessible, answer correct,
time consumed, model/tool call counts, unnecessary calls, response persisted.
Verify facts and links independently. On failure: reproduce → trace → fix →
regression → repeat the original and new unseen prompts.

### Coding-agent fixture

Use disposable fixture repositories with known problems: inspect, explain
architecture, find a known defect, fix a failing calculation, add validation,
implement a small feature, write and run tests, summarize, review the diff,
document, handle an intentional build failure, recover from a failed command.

Verify: correct files inspected, edits confined to the permitted workspace,
implementation correct, unrelated files preserved, tests actually executed,
result accurately reported, failed commands detected, permissions respected,
generated code maintainable.

Prevent the Phoenix runtime from autonomously modifying its own production
source, engineering policies, or verification controls; the development
coordinator may do so only under explicit authorization.

### Bot modes

Send the same task through every mode (default, planning, research, review,
superagent, custom, discovered) under equivalent conditions. Verify bot
identity, mode, effective instructions, model selection, available tools,
permission boundaries, context isolation, skill selection, conversation
continuity, response quality, and actual behavioral differences - never accept
cosmetic differences. A mode must never silently increase permissions or
budget. Cover mode/bot switching, disabled or missing mode, model inheritance
and explicit selection, provider fallback, concurrent conversations,
delegation, ticket assignment, group mentions, and restart recovery.

### Multi-agent runtime

Ask Phoenix to run a multi-agent task; monitor parent/child creation, real
parallel execution, task distribution, model assignment, worker claims, child
permissions, lineage, status updates, messages, artifacts, aggregation,
synthesis, and cost/budget.

Scenarios: two independent workers; dependent workers; one worker fails; one
times out; a worker loses its lease; a task is cancelled; the parent is
cancelled; a worker restarts; a previous completion is replayed; two workers
attempt the same task; the budget is exhausted; a dependency cycle is
introduced; aggregation receives conflicting results.

Verify: no orphaned workers, no accidental duplicate effects, no unauthorized
permission inheritance, no uncontrolled recursive delegation, no double-counted
usage, no incorrect successful completion, no unbounded task creation.

### Proactive intelligence

Trigger: blocked Kanban card, stalled task, overdue work, upcoming deadline,
failed workflow, missing required configuration, scheduled reminder, repeated
failure pattern, relevant memory change, user-defined trigger, project status
change, authorized low-risk action.

Trace: source event → signal creation → scope validation → eligibility →
deduplication → priority → policy evaluation → suggestion or approval →
authorized execution → delivery → confirmation → persistent history → user
feedback.

Verify: opt-in, disabled stays disabled, quiet hours, notification
preferences, cooldowns, dismissals, duplicate signals, failed-processing
recovery, restart neither loses pending signals nor repeats delivered actions,
resolved issues do not trigger stale alerts, revoked permissions prevent
execution, workspace isolation, and no infinite feedback loops.

### Memory universes

Test each universe separately and never sum them: record store (write/read/
recall/update/forget, per-owner and per-bot scope, expiry, prune, backup
round-trip); legacy tiers (each tier write/read/clear, caps disclosed, no dead
state shown as live); substrate blackboard; graph engine/RAG (ingest →
nodes/edges → vector recall returns the document, HNSW honoured); Letta-style
blocks; brain/dreaming (consolidation records what it merged, nothing lost
silently); facts API (limit honoured, only live states, counts equal rows);
per-bot scope (A's codeword invisible to B and recalled by A).

### Realtime

Room stream, board stream, run stream (chat + thread), durable watch,
notifications, swarm stream, memory blackboard, cross-tab chat, restart: one
subscription per scope, resume not duplicate, scope filtering, monotonic IDs
bound to the stream, lag disclosed, in-place updates, error frames surfaced,
honest polling fallback.

## C15. Windows, PowerShell, Docker, and local machine safeguards

Phoenix may run on Windows, WSL, or inside containers. Discover which
environment owns each process and path; do not confuse Windows host paths with
container/WSL paths.

- Use the repository's scripts and package manager; do not assume Bash syntax
  works in PowerShell.
- Quote paths containing spaces and test from a path with spaces.
- Check process PID, executable path, working directory, listening port, and
  parent process before killing a process.
- Never kill a process solely because it owns a familiar port; verify it
  belongs to the test stack.
- Check Docker health state and dependency readiness; `running` is not
  equivalent to ready.
- Use disposable named volumes and uniquely named Compose projects for tests.
- Do not remove user data, persistent volumes, database files, caches, or build
  artifacts without explicit approval.
- Keep test logs bounded and rotate large traces/videos so the QA system does
  not fill the disk.
- Monitor free disk space before and after full browser/build/fuzz campaigns.
  Stop safely before the disk is exhausted.

## C16. Suggested tooling (discover before use)

Use tools already present in the repository where practical. Do not add
dependencies automatically without checking license, maintenance,
compatibility, binary size, and value.

- Browser/UI/E2E: Playwright Test, browser devtools protocol, screenshot
  snapshots, Trace Viewer, axe integration.
- TypeScript/React: TypeScript compiler, ESLint, repository formatter,
  component tests, React profiling/devtools where available.
- Rust: Cargo test/check, Clippy, rustfmt, nextest if installed/adopted,
  proptest, cargo-fuzz where the platform/toolchain supports it, Criterion for
  stable microbenchmarks.
- SurrealDB: matching server and Rust SDK, isolated test database,
  schema/migration checks, supported query explain/analyze tools.
- Docker: Docker Compose config validation, health checks, logs, resource
  stats, isolated project names/volumes.
- PowerShell: parser checks and Pester for script tests.
- Security: dependency and secret scanners, OWASP-oriented checklists, safe
  DAST tooling against the authorized test target.
- Observability: OpenTelemetry-compatible traces, metrics, structured logs, and
  correlation IDs.

Verify current official documentation and the project's pinned versions before
choosing exact CLI flags or APIs. Tools change; this skill defines the test
intent and evidence requirements, not a license to copy outdated commands.

## C17. Campaign status dashboard format

Optional campaign summary for the handoff

```markdown
# Phoenix QA Campaign

- Campaign ID: PHX-QA-YYYYMMDD-NN
- Mode: FULL QA HUNT | LIVE UI QA | BUG HUNT | FIX AND VERIFY | SECURITY QA | SOAK TEST | RELEASE GATE
- Started: <ISO-8601>
- Target commit: <sha>
- Environment: <local/test/staging + OS + browser + DB version>
- Orchestrator: <agent-id>
- Required specialist agents: 10
- Active specialist agents: <actual count>
- Agent capability limitation: <none or exact limitation>
- Overall status: IN_PROGRESS | BLOCKED | VERIFYING | COMPLETE
- Last checkpoint: <ISO-8601>

## Live status
| Agent | Scope | Status | Current task | Last update | Report |
|---|---|---|---|---|---|
| QA-01 | UI visual/UX | IN_PROGRESS | ... | ... | ... |

## Summary
| Severity | Open | In progress | Pending verification | Verified |
|---|---:|---:|---:|---:|
| S0 | 0 | 0 | 0 | 0 |
| S1 | 0 | 0 | 0 | 0 |
| S2 | 0 | 0 | 0 | 0 |
| S3 | 0 | 0 | 0 | 0 |
| S4 | 0 | 0 | 0 | 0 |

## Active blockers
...

## Current test health
- Build/type/lint:
- Unit/integration:
- Browser/E2E:
- API/contracts:
- Database:
- Security:
- Performance/soak:
- Docker/PowerShell:

## Bug ledger
...

## Recent event log
...

## Resume instructions
...
```

Keep summary counts accurate. Update agent status and issue status after each
meaningful state transition. Every `IN_PROGRESS`, `FIX_IN_PROGRESS`, and
`VERIFYING` item must have an owner and last-updated timestamp.

## C18. Completion criteria

A campaign can be marked `COMPLETE` only when:

- All planned specialist scopes have reported, or every uncompleted scope is
  explicitly marked `BLOCKED`/`NOT RUN` with reason.
- All confirmed issues are `VERIFIED`, `DEFERRED`, or `WONT_FIX` with required
  approval/risk documentation; none is silently dropped.
- S0/S1 blockers are resolved and independently verified, or the campaign is
  explicitly stopped and reported as blocked.
- Every fix has original reproducer evidence, fix details, regression test, and
  post-fix verification evidence.
- Required browser journeys have screenshots and no unexplained critical
  console/network errors.
- Security, database integrity, integration, and infrastructure findings are
  accounted for.
- The final test matrix discloses pass/fail/blocked/not-run/inconclusive
  states.
- The board includes the final commit, artifacts, outstanding risks, and next
  recommended action.

"Complete" means the defined scope was tested; it does not mean every possible
bug or vulnerability in all possible conditions has been mathematically
eliminated. State the tested scope and residual risk honestly.

## C19. Final report format

At the end of a campaign, produce a concise executive summary followed by
evidence:

1. Campaign ID, commit, environment, duration, and actual number of active
   agents.
2. Scope tested and scope not tested.
3. Number of findings by S0-S4 and by status.
4. Critical/high findings, root causes, fixes, and independent verification
   outcomes.
5. UI screenshots and visual/accessibility findings.
6. Browser journeys and prompt evaluation outcomes.
7. API/backend/database/plugin/infrastructure/security results.
8. Performance baseline vs result and any regression.
9. Build/test commands run and exact pass/fail/blocked/not-run outcomes.
10. Remaining risks, blockers, deferred items, and the exact resume point.

Never report only "all tests passed." Include what was tested, where, on which
commit, how many cases, and what evidence supports the result.

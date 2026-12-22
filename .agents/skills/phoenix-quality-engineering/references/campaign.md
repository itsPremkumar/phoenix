> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

# Part C — QA, Bug Hunting & Closed-Loop Repair

## C1. Meaning of "real-time" and continuous operation

"Real-time" means that the QA orchestrator observes the live running build
during an active test session and reacts to failures as they occur: browser
exceptions, failed requests, broken WebSocket/SSE streams, invalid outputs,
process crashes, database errors, unexpected latency, memory growth, and visual
regressions are captured and triaged immediately.

Use event-driven observation where available (browser console/network
listeners, process exit events, health checks, logs, traces, test-runner
events). Use bounded polling only when no event is available. Do not create a
busy loop that consumes CPU while waiting.

Operate in bounded, resumable cycles:

- **Baseline cycle:** discover current state and existing failures.
- **Hunt cycle:** run specialist test lanes in parallel and add reproducible
  findings.
- **Repair cycle:** assign isolated fixes and keep the remaining agents hunting
  independent areas.
- **Verification cycle:** rerun each reproduction and the affected regression
  suites.
- **Soak cycle:** monitor stable workflows over a configured duration to detect
  leaks, flakiness, queue stalls, reconnect loops, and degradation.
- **Checkpoint:** write active tasks, last completed test, environment, commit,
  outstanding issues, and next actions to the board before ending or yielding.

Do not keep a browser or destructive test running indefinitely. Every
long-running test must have an explicit duration, cancellation path, resource
cap, and cleanup handler.

## C2. Entry points and activation commands

Treat the following as equivalent operator intent:

- `FULL QA HUNT` - full-system audit using the C3 coverage matrix.
- `LIVE UI QA` - live browser, prompt, screenshot, UX, and frontend/API
  interaction testing.
- `BUG HUNT` - discover and reproduce defects without broad refactoring.
- `FIX AND VERIFY` - resolve recorded issues and close the verification loop.
- `SECURITY QA` - scoped security checks and safe validation.
- `SOAK TEST` - bounded, long-running reliability/performance observation.
- `RELEASE GATE` - run required pre-release quality gates and report blockers.
- `RESUME QA` - continue from `PHOENIX_BUG_TRACKER.md`, after checking the
  current commit and environment have not materially changed.

If the user gives no mode, choose `FULL QA HUNT` for a broad "find and fix
everything" request; choose the narrowest appropriate mode for a specific bug.

## C3. Parallel subagent command structure

### C3.1 Orchestrator

The orchestrator owns the campaign, assigns work, resolves conflicts, maintains
the shared board, checks evidence, approves merges, and decides when a cycle can
close. The orchestrator must not mark its own unverified patch as verified.
Assign a different verification agent whenever possible.

### C3.2 Specialist perspectives

Use these roles as coverage perspectives, combining related work when helpful.

| ID | Specialist | Primary mission | Main evidence |
|---|---|---|---|
| QA-01 | UI visual/UX auditor | Inspect all major pages, states, layouts, spacing, typography, responsive behavior, interaction affordances, screenshots, and visual regressions | Full-page and viewport screenshots, annotated defect records, screenshot diffs |
| QA-02 | Browser journey/E2E tester | Exercise real user journeys: navigation, forms, login/logout, settings, chats, agent creation, plugin installation/configuration, prompt submission, tool use, streaming, stop/cancel, recovery | Playwright traces, screenshots, step-by-step reproduction |
| QA-03 | Frontend/React/TypeScript auditor | Find runtime exceptions, state bugs, race conditions, hydration issues, stale data, unsafe casts, rendering problems, bundle and routing defects | Browser logs, React errors, TypeScript/lint results, focused tests |
| QA-04 | Rust backend auditor | Inspect Rust APIs/services for panics, error handling, concurrency, task cancellation, resource leaks, serialization, safety, and logic errors | `cargo check`, Clippy, test results, traces, minimal reproducer |
| QA-05 | API and integration tester | Check every relevant API route, request/response schema, authentication, authorization, status code, pagination, streaming, retries, idempotency, and frontend wiring | API contract tests, request/response evidence, trace IDs |
| QA-06 | SurrealDB/data integrity auditor | Check schema, migrations, indexes, transactions, query behavior, access boundaries, data lifecycle, consistency, reconnects, and error handling | Query plans, test fixtures, migration results, consistency checks |
| QA-07 | Security auditor | Perform scoped threat-based checks across UI, APIs, auth, sessions, plugins, secrets, dependencies, file access, SSRF boundaries, and authorization | Safe proof-of-concept, scanner output, OWASP mapping, remediation guidance |
| QA-08 | Docker/runtime/infrastructure auditor | Check Dockerfiles, Compose topology, health/readiness, ports, DNS, volumes, networks, startup/shutdown, environment variables, container logs, restart behavior | `docker compose config`, health status, logs, connectivity tests |
| QA-09 | Windows/PowerShell/system integration auditor | Verify PowerShell scripts, quoting, paths, process lifecycle, ports, scheduled tasks, permissions, environment setup, cleanup, and Windows-specific behavior | Pester results, PowerShell transcripts, process/port checks |
| QA-10 | Performance/reliability tester | Measure startup, CPU, memory, disk, latency, throughput, queue depth, provider wait, resource growth, and regressions under bounded load | Baseline/comparison metrics, profiles, load-test reports |
| QA-11 | Plugin/MCP/A2A/agent protocol tester | Check plugin discovery, manifests, compatibility, permissions, lifecycle, tool schemas, timeouts, cancellation, retries, protocol interoperability, and failure isolation | Contract tests, protocol traces, lifecycle test output |
| QA-12 | Test quality/regression auditor | Find missing tests, weak assertions, flaky tests, test pollution, untested bug fixes, bad fixtures, nondeterminism, and CI gaps | Coverage reports, mutation evidence where practical, flake history, regression matrix |

### C3.3 Dynamic additional specialists

Add more agents when the architecture or defect requires them. Examples:
authentication/identity, accessibility, browser compatibility, prompt/model
evaluation, observability, installer/update, packaging/signing, migration
compatibility, backup/restore, network/WebSocket, localization, and
chaos/recovery specialists.

In hunt rounds, rotate hunter varieties: contract, truth, lifecycle, realtime,
and boundary (2-3 per round).

### C3.4 Parallelism and resource control

- Assign each agent a unique scope, file ownership, test lane, and output
  artifact. Do not assign 10 agents to edit the same module.
- Prefer read-only exploration first. For code changes, use one Git
  worktree/branch per worker or strict exclusive file ownership. Git worktrees
  are appropriate for independent concurrent changes.
- The QA board is coordinator-owned. Workers send structured reports to the
  orchestrator; the orchestrator merges updates atomically. Do not allow
  concurrent workers to rewrite the same Markdown board.
- Separate **agent concurrency** from **heavy test concurrency**. Ten specialist
  agents can remain active while only a small number of CPU/RAM-heavy browser,
  build, fuzz, or load-test jobs execute at once.
- Respect machine capacity. On an 8 GB RAM device, start with bounded browser
  and build workers, monitor memory/CPU/disk, and serialize heavy workloads if
  contention would invalidate results. Do not trade system stability for a
  nominal worker count.
- Use independent test data, ports, namespaces, databases, browser contexts,
  and temporary directories per worker.
- A worker must not merge directly into the shared branch. It submits a
  patch/branch, evidence, and test results for orchestrator review.
- If agents discover the same defect, deduplicate by root-cause fingerprint and
  retain all evidence links under one canonical issue.

## C4. Canonical shared communication and bug board

### C4.1 File location

Use the existing PHOENIX_BUG_TRACKER.md and PHOENIX_LIVE_TEST_RESULTS.md.

Create supporting folders as needed:

- `qa/artifacts/screenshots/`
- `qa/artifacts/traces/`
- `qa/artifacts/videos/`
- `qa/artifacts/logs/`
- `qa/artifacts/network/`
- `qa/artifacts/performance/`
- `qa/artifacts/security/`
- `qa/reproducers/`
- `qa/reports/`

Do not commit secrets, private user data, real session cookies, API keys,
bearer tokens, personal prompts, or production database exports in QA
artifacts. Redact sensitive values and use synthetic fixtures.

### C4.2 Board ownership and concurrency

The orchestrator is the sole writer of the canonical board. Agents report
findings as messages or individual files under `qa/reports/agents/`; the
orchestrator consolidates them. If the orchestration runtime supports atomic
file operations or a mutex, use it. Do not rely on simultaneous append
operations being safe.

Every agent must communicate:

- Agent ID and specialty.
- Current assigned scope.
- Status and last heartbeat/checkpoint time.
- Files or endpoints being examined.
- Tests currently running.
- Issues discovered and evidence locations.
- Files changed and branch/worktree.
- Blockers, risks, and next action.

### C4.3 Optional internal states (retain native tracker statuses)

Map working states to existing status labels before recording results.

- `TODO` - discovered task not started.
- `IN_PROGRESS` - actively being investigated or fixed; include owner and last
  update.
- `REPRODUCING` - validating steps to make the defect occur consistently.
- `CONFIRMED` - reproduction is reliable and evidence is attached.
- `FIX_IN_PROGRESS` - code/config fix is being implemented.
- `FIXED_PENDING_VERIFICATION` - change exists, but an independent verification
  is not complete.
- `VERIFYING` - original reproducer and required regression suite are running.
- `VERIFIED` - original defect no longer reproduces and all required checks
  pass.
- `REOPENED` - defect returned or verification failed.
- `BLOCKED` - cannot proceed; blocker, owner, and unblock condition required.
- `DEFERRED` - intentionally postponed with risk acceptance, owner, and target
  review date.
- `WONT_FIX` - rejected with technical rationale and approval; never use to
  hide a hard release blocker.

Do not use `FIXED` as a final status. Use `FIXED_PENDING_VERIFICATION` until
verification proves the result.

### C4.4 Severity and confidence

Severity:

- `S0 CRITICAL` - active compromise, data loss/corruption, remote code
  execution, cross-tenant exposure, or system-wide outage. Stop risky testing,
  contain safely, notify operator, and prioritize.
- `S1 HIGH` - major workflow unusable, authentication/authorization bypass,
  serious data integrity issue, repeatable crash, or severe security exposure.
- `S2 MEDIUM` - partial feature failure, major UX defect, intermittent
  workflow failure, noticeable performance regression, or limited-scope
  security weakness.
- `S3 LOW` - cosmetic defect, minor UX inconsistency, low-impact edge case, or
  non-blocking warning.
- `S4 INFO` - improvement or observability/test gap with no demonstrated
  user-visible defect.

Confidence: `HIGH` (repeatable and evidence-backed), `MEDIUM` (strong signal,
incomplete reproduction), `LOW` (suspicion requiring confirmation).

### C4.5 Required issue record

Every bug record must include:

- Unique ID: `PHX-YYYYMMDD-NNN`.
- Concise title, severity, confidence, status, affected version/commit.
- Reporter agent and current owner.
- Component, layer, route/API/plugin/database/service affected.
- Environment and test data/seed (no secrets).
- Preconditions.
- Exact reproduction steps and prompt/input (redacted if sensitive).
- Expected result and actual result.
- Frequency and impact/scope.
- First failing timestamp and trace/request/correlation ID.
- Screenshot/trace/video/log/network/profile evidence paths.
- Root cause (not just symptom), or explicitly `unknown` until established.
- Fix description and changed files/commit.
- Tests added or updated.
- Verification command(s), result, and evidence.
- Regression scope tested and any untested surfaces.
- Rollback/mitigation when needed.

A suspected issue without a reliable reproduction remains `REPRODUCING` or
`TODO`, not `CONFIRMED`.

### C4.6 Example board issue

```markdown
## PHX-20261222-001 - Chat prompt submission stays in loading state
- Severity: S1 HIGH
- Confidence: HIGH
- Status: IN_PROGRESS
- Reporter: QA-02
- Owner: QA-03
- Commit: <sha>
- Component: Chat UI -> POST /api/chat -> agent runtime -> stream
- Environment: local test; Chromium; seeded test account
- Preconditions: backend and test DB healthy
- Reproduction:
  1. Open /chat.
  2. Start a new conversation.
  3. Enter the recorded test prompt: `<synthetic prompt>`.
  4. Submit and wait for stream completion.
- Expected: response renders and submit control returns to idle.
- Actual: spinner remains visible after server reports terminal completion.
- Frequency: 5/5 runs
- Evidence:
  - Screenshot: `qa/artifacts/screenshots/PHX-20261222-001-after-submit.png`
  - Trace: `qa/artifacts/traces/PHX-20261222-001.zip`
  - Console/network: `qa/artifacts/logs/PHX-20261222-001.txt`
  - Trace ID: `<redacted-test-trace-id>`
- Root cause: pending
- Fix: pending
- Verification: pending
- Regression: pending
- Updated: <ISO-8601 timestamp>
```

## C5. Live browser and prompt-driven UI testing (mandatory for UI)

### C5.1 Browser-first test principle

For every important user-facing workflow, use a real browser automation runner
supported by the repository - prefer Playwright when it fits the stack. Tests
must interact through accessible user-facing controls (roles, labels, visible
text, and stable test IDs where necessary), not private implementation details.

Use a dedicated, isolated browser context per test. Keep authentication state
and test data isolated. Never reuse a real personal browser profile or export
its cookies.

### C5.2 Required browser instrumentation

Collect, where supported:

- JavaScript console errors and uncaught exceptions.
- Page errors and unhandled promise rejections.
- Failed requests, HTTP 4xx/5xx, CORS errors, redirects, and unexpected content
  types.
- WebSocket and SSE connection lifecycle, close codes, reconnect loops, message
  ordering, and stream completion.
- Navigation timing, API timings, and long-running actions.
- Screenshots before/after important interactions.
- Video and Playwright trace for failing or high-value journeys.
- Browser storage/state changes when relevant, while redacting secrets.
- Server-side logs and trace/correlation IDs for the same journey.

Do not treat every 404 as a defect automatically: distinguish intentionally
absent routes/assets, expected negative tests, and genuine broken resources.

### C5.3 Prompt-to-output workflow test

For every AI chat/agent interface:

1. Open the actual running Phoenix webpage.
2. Verify the page has reached a stable, usable state; record the route and
   screenshot.
3. Verify user/session context is correct using synthetic test data.
4. Type a curated test prompt into the visible prompt composer.
5. Submit using the UI control or documented keyboard interaction.
6. Capture a screenshot immediately after submission and at meaningful
   milestones (queued, planning, tool execution, streaming, final output,
   error/cancel state).
7. Observe visible state transitions, streaming output, tool/activity
   indicators, progress, stop/cancel, retry, and final completion.
8. Verify the response is actually visible and semantically valid - not merely
   that an HTTP request returned 200.
9. Inspect tool calls and plugin results against the expected behavior for the
   test case. Confirm that the UI's displayed activity corresponds to real
   backend execution, not fabricated status text.
10. Correlate browser events with API logs, Rust traces, database effects,
    plugin/MCP calls, and provider responses.
11. Verify persisted conversation/output state after refresh or reopening, when
    persistence is expected.
12. Verify failure behavior: provider timeout, invalid response, unavailable
    plugin, DB loss, stream disconnect, user cancel, token/limit exhaustion,
    retry, and recovery.
13. Record screenshots, trace, prompt case ID, model/provider identifier (not
    secret), settings, result, latency, and evidence.

### C5.4 AI output quality evaluation

Do not decide an AI response is correct based only on whether it is non-empty
or sounds convincing. Create a versioned prompt evaluation suite with:

- Task category and risk class.
- Prompt ID and prompt text (synthetic/non-sensitive).
- Expected behavior and required facts/actions.
- Forbidden behavior and safety constraints.
- Rubric with explicit scoring anchors.
- Deterministic assertions where possible (required fields, valid
  JSON/schema, tool invocation, links, constraints, citations, state changes).
- Human-reviewed golden examples for high-value workflows.
- Model/provider/version/settings and tool/plugin versions.
- Latency, token/usage information if available, and failure classification.

Use deterministic checks first. An LLM judge may assist with semantic
comparison, but it must not be the only acceptance oracle. Calibrate the judge
against human-reviewed examples, record uncertainty, and route high-risk or
ambiguous outcomes to human review.

Test categories should include:

- Simple direct answer and multi-step reasoning task.
- Clarification-needed prompt and ambiguous input.
- Long context and context truncation/retrieval.
- Multi-turn continuity and memory correctness.
- Tool selection, correct arguments, tool result interpretation, and no-tool
  cases.
- Plugin missing, disabled, malformed, unauthorized, slow, crashing, or
  returning invalid output.
- MCP/A2A connection failures and protocol mismatch.
- Streaming, partial output, stop/cancel, retry, reconnect, and duplicate
  submission.
- Structured output/schema validation.
- File upload/download and multimodal inputs only when those capabilities are
  enabled.
- Prompt injection and untrusted tool/file/web content handling in a
  controlled test environment.
- Refusal and safe handling for disallowed requests.
- Provider rate limits, timeout, context limit, unavailable model, and fallback
  routing.
- Cost/latency regression and output-quality regression against the accepted
  baseline.

Compare quality against an explicit baseline. A model/provider update, prompt
change, retrieval change, or tool schema change requires an evaluation rerun. Do
not claim absolute correctness for open-ended outputs; report rubric scores,
failed cases, and confidence.

### C5.5 Screenshot and visual UX audit

Capture screenshots for:

- Every primary route/page and key nested view.
- Desktop, tablet, and mobile breakpoints supported by the product.
- Initial, loading, populated, empty, error, success, disabled, hover, focus,
  selected, expanded, modal, dropdown, and overflow states where applicable.
- Light/dark themes and high-contrast/reduced-motion states if supported.
- Long content, narrow viewport, zoom/text scaling, and overflow scenarios.
- Before and after every UI fix.

Inspect each screenshot for:

- Overlap, clipping, overflow, misalignment, inconsistent spacing, broken
  grids, wrong widths/heights, and unexpected scrollbars.
- Typography hierarchy, line height, truncation, wrapping, contrast, icon
  sizing, and visual density.
- Missing/incorrect labels, hints, validation errors, placeholders, loading
  indicators, skeletons, empty states, and error states.
- Buttons/links that look interactive but do not work, unclear disabled state,
  invisible focus, tiny hit targets, and misleading affordances.
- Responsive breakage, sticky/fixed elements covering content, modal/dialog
  positioning, and keyboard viewport issues.
- Layout shift, flicker, stale content, loading flashes, and visual changes
  after streaming.

Use screenshot comparison only in a controlled environment with stable browser,
OS, fonts, viewport, device scale factor, test data, and animation settings. Do
not blindly accept a new baseline. Review every meaningful diff and distinguish
intentional design changes from regressions.

### C5.6 Accessibility

Run automated accessibility scans (for example axe integration with Playwright)
and perform manual keyboard/screen-reader-oriented checks. Check semantic
structure, accessible names, labels, focus order/visibility, keyboard operation,
dialogs, live regions for streaming status, contrast, error association, and
reduced motion. Automated scanners do not prove full accessibility; record
manual checks and untested criteria explicitly.

### C5.7 UI acceptance oracles

- Drive the semantic/accessibility tree (for example AccessKit), not pixel coordinates alone; prefer semantic dispatch over synthetic clicks.
- Cover the matrix: viewport sizes, theme, locale, DPI, reduced motion, and keyboard-only operation.
- Check minimum 44 px hit targets, focus visibility, focus traps, duplicate element IDs, and contrast.
- Determinism: render twice and compare hashes; assert layout invariants (no overlap, no clipping).
- An LLM judge is advisory only - document its false-positive rate and never let it be the gate.
- Headless automation proves automation, not visual acceptance: if the visible browser cannot be driven, visual acceptance is `BLOCKED` even when headless passes.
- Realtime is judged by frames arriving over time; a single 30 s blob is not streaming.
- Adversarial pass: prompt injection via tool output, path traversal, oversized input, and denial.

# Phoenix acceptance workbook

All cases start **UNRUN**. This is a release checklist, with proposed acceptance criteria. A missing promised capability becomes a development issue. An optional integration requires explicit release-scope disposition. Never count an unavailable integration as passed.

## Audit baseline and gaps

- The 13 December 2026 snapshot in [endpoint-manifest](../qa/endpoint-manifest.json) contains 1,594 entries (741 GET, 714 POST, 65 DELETE, 44 PUT, 29 PATCH, one ANY). [Feature coverage](../tests/agent-evals/features-coverage.md) describes 1,578 on 10 December. Reconcile by method and path against mounted routes on the candidate, including aliases and the actual verbs under ANY. Do not blindly invoke every route.
- [Feature harness](../tests/agent-evals/harness/features.test.mjs) lines 86 and 148 generate cases for unmapped families. Require a reviewed durable case for each new family and report synthetic coverage separately. [Runner](../tests/agent-evals/harness/run.mjs) lines 496–498 rejects record, hybrid and live. Retain deterministic replay and implement a separately approved isolated live adapter with redacted observations before relying on these modes.
- [Reachability](../qa/plugin-reachability.json) dated 7 December lists 12 unresolved registrations despite zero unreachable plugins. Resolve each against actual activation, permission and invocation traces. Library helpers need caller tests. The 88 direct crate manifests under crates/plugins span 15 groups and do not imply 88 activated plugins.

## Execution procedure

1. Pin the candidate commit, build profile, OS, plugin versions, feature flags and redacted configuration fingerprint. Rebuild the endpoint and activation inventories. Use the existing isolated external SurrealDB procedure in [Run-IsolatedDbTests](../powershell/tests/Run-IsolatedDbTests.ps1). Verify distinct test namespace and database before running any mutation. Never use live operator configuration or a local datastore.
2. Prepare two isolated workspaces A and B, an A owner, A reader, B owner and anonymous client. Seed A with a unique random marker in a disposable text file, a small two-module repo, one image with a known label, a short audio clip and a document with a known total. Use consented test providers, a sandbox inbox and disposable output paths. Confirm limits and cleanup before billable calls.
3. Run the replay baseline from root with `node --test tests/agent-evals/**/*.test.mjs`. In frontend run `bun run verify` then `bun run test:e2e` against the isolated stack. Inspect global setup and test fixtures before attributing live coverage. Record exit codes and expected versus executed counts including skips. Zero matches fail. Keep replay, browser fixtures, real server and provider evidence distinct.
4. Execute each row independently through the public client and compare to a fresh read through the API. Repeat for each advertised variant. For every protected operation repeat anonymously and as B, and for writes as reader. Expect documented denial, no data exposure and no state change. For mutable cases repeat the same request identity where supported, inspect effects and reload after daemon restart. Verify exactly one logical outcome where idempotency is promised.
5. Record one line per variant with commit, case, actor, route or tool, client, expected, observed, trace ID, elapsed time, usage, result, defect, owner and evidence location. Retain redacted event ordering and hashes, never raw credentials or private payloads. Remove only owned fixtures, verify cleanup and re-run failures plus adjacent cases after fixes.

## Core release path

| ID and owner | Execute in order | Required evidence and failure check |
|---|---|---|
| A01 host | Boot clean, read readiness, list plugins, restart twice | Schema converges, one registration each. With isolated DB unavailable, readiness indicates degradation and no alternative store appears |
| A02 agents | Create thread, request marker lookup via file tool, ask follow-up, reopen | Tool trace explains exact marker, one final answer, same thread history. Missing file yields explicit failure without invented content |
| A03 agents | Stream a long response, disconnect mid-turn, reconnect and refresh | Ordered transcript converges with persisted run. Detect duplicate text, lost terminal state and leaked listeners |
| A04 agents | Cancel during generation, during tool wait and at completion boundary | One valid terminal state, no subsequent unapproved effect, usage reconciles and next turn works |
| A05 context-management | Place constraints early, cross context budget, ask for constrained output | Preserve active instructions and recent facts within budget. Oversize input yields actionable error or documented compaction |
| A06 models and ai-providers | Enumerate configured models, select each, exercise supported text, stream, tool and structured output modes | Actual provider identity and usage match selection. Check unsupported modes, rate limits, expiry and interrupted streams for bounded retries and no duplicate writes |
| A07 ai-oauth | Connect sandbox identity, refresh, revoke, retry | Revoked identity cannot act. Reconnect restores only authorized scope and secrets stay absent from telemetry |
| A08 governance, hooks and decisions | Request a gated fixture edit, deny, approve a fresh request, replay old approval with changed parameters | Only exact authorized edit succeeds once. Hook failure preserves mandatory policy and leaves correlated decision history |
| A09 plugin host | Disable, enable, invoke and restart each optional plugin | Discovery and execution agree. Missing dependency or activation failure names affected capability and leaves independent operations usable |
| A10 delegation | Assign two disjoint marker reads to subagents, join in orchestrator, then fail one branch | Parent identifies each source and incomplete result. Child scope cannot exceed parent. Cancel parent and confirm no orphan workers |
| A11 fleet, swarm and workforce | Queue more work than configured slots, interrupt a worker and rejoin | Observe bounded concurrency, recoverable assignment, no double completion and aggregate budget enforcement |
| A12 goals and goal-engine | Create dependent milestones, complete prerequisite, pause and resume, reopen | Dependent task starts only when eligible. Reject cyclic plan and avoid completion while any required task failed |

## Tools and data

| ID and owner | Execute in order | Required evidence and failure check |
|---|---|---|
| T01 filesystem and file-search | Read and search Unicode marker, paginate, rename and rescan | Correct scoped matches, no stale path or unrelated workspace results |
| T02 apply-patch | Apply known diff, compare hash, repeat against changed baseline | Correct diff only. Conflict preserves unrelated changes and reports affected file |
| T03 bash, python, unified-exec and environments | Run harmless arithmetic, emit separate output streams, return nonzero, cancel long task | Exact status and bounded output. No residual process or environment spill into next task |
| T04 code-mode and tools | Compose two allowed reads, then request a disabled capability | Outputs preserve caller identity. Same denial as direct invocation with no downstream action |
| T05 browser, computer and agent-eye | In a disposable desktop read a labeled fixture, interact with one control, remove it before retry | Verify visible change. Stale target stops safely and capture follows consent scope |
| T06 MCP and mcp-tasks | Discover approved server, call read tool, poll long task, disconnect, reconnect, cancel | Schema and task IDs consistent. Invalid args rejected, stale capabilities removed and task cannot be claimed by B |
| T07 documents and office | Import each supported fixture format, extract total, export, reopen with independent reader | Total and structure preserved. Corrupt input yields explicit failure and no partial published file |
| T08 multimodal and voice | Submit labeled image and audio, interrupt playback, revoke microphone permission | Correct label and transcript against rubric, playback stops, no capture after revocation |
| T09 skills | Discover approved skill, invoke, disable, reload and repeat | Version and permission trace match. Invalid metadata cannot silently activate |
| M01 memory service, brain and retrieval | Save unique A fact, retrieve after restart, correct it, delete and search again | Correct current fact with provenance. Verify B isolation, deletion semantics and cache invalidation |
| M02 cognition, Letta and journal | Process one eligible event twice, inspect derived memory and journal, disable retention | No duplicate durable fact. Check documented retention and removal propagation across derived records |
| M03 codegraph and graph-engine | Index two modules, inspect edge, rename symbol and reindex, delete module | Expected neighbors and provenance, stale edges removed. Interrupted index recovers without duplicate nodes |
| M04 session-format | Round-trip a Unicode thread with tool results, then submit malformed version | Order, roles and linkage retained. Unsupported data rejected without overwriting original |

## Scheduled work, collaboration and clients

| ID and owner | Execute in order | Required evidence and failure check |
|---|---|---|
| W01 scheduler and cron | Schedule sandbox task across timezone boundary, restart near due time, pause then resume | Compare next occurrence and missed runs to declared policy, including DST gaps and repeated times. No duplicate delivery |
| W02 workflow, pipeline and recipes | Run branching recipe with failing middle step, fix and resume | Successful effects preserved, dependent steps wait, invalid recipe rejected before execution |
| W03 proactive and superagent | Opt in, trigger same event twice, enter quiet period, opt out | Delivery follows configured deduplication and quiet policy. No unsolicited action after opt-out |
| W04 projects, company and kanban | Create project and card, move concurrently from two clients, revoke membership | Deterministic conflict outcome, counts reconcile and revoked access ends on active connection |
| W05 bot and ticket-worker | Assign disposable ticket twice, interrupt handler, retry and close | One owner and completion record. Failed action remains visible and retryable |
| W06 messages, groupchat, channels and link | Send marker to test room, reconnect recipient, replay delivery, unlink | Correct recipient and ordering, no duplicate notification or cross-room disclosure |
| W07 A2A and ACP | Inspect agent card, negotiate supported task, stream progress, cancel and retry unsupported version | Advertised methods work, task identity consistent, unsupported protocol yields typed failure |
| W08 learning, evolution, research, harness and evals | Run fixed corpus before and after candidate change, trace cited facts, reject regressing candidate | Reproducible scores and source links. Failed evaluation cannot promote change. Restore baseline and rerun |
| W09 desktop and TUI | Compare web, desktop and terminal thread after reconnect. Exercise keybindings, palette, Unicode code preview, transcript, usage and narrow resize | Same run and totals, no clipped controls, keyboard focus recoverable, daemon disconnect visible and debug views redacted |
| W10 diagnostics and vitals | Trace one success, cancellation and provider error through metrics and logs | Counts reconcile with run records. Diagnostic export excludes payloads and credentials |
| W11 operations | Back up isolated data, restore to separate isolated target, verify marker hashes and replay reads | Record recovery duration and data loss against approved objectives. Reject incomplete backup and preserve source |

## Release decision

Expand the matrix into one row per mounted method/path, permission tier, enabled provider mode, tool and supported client. Require explicit valid, invalid, unauthorized and interrupted outcomes where applicable. Assign a reviewer outside the implementing agent. Block release on any required case without evidence, isolation failure, lost data, unauthorized action, duplicate external effect or unresolved critical defect. Report passed, failed, blocked and unrun separately. Measure cold and warm first-token latency, completion latency, queue delay, peak memory, error rate and cost per successful task on identical workloads before and after each optimization. Compare median and tail distributions at normal load, configured capacity and overload. Require documented budgets before declaring performance acceptable.

# Phoenix world-class AI-agent testing plan (2026-11-30)

> **Point-in-time document (2026-11-30).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: **PROPOSED PLAN — not executed.** No test in this document has been written or run yet.

## 1. Intent

Make Phoenix's test suite the kind of evidence a world-class autonomous agent platform needs: deterministic where possible, adversarial by default, graded on **outcomes and side effects** rather than prose, reproducible via record/replay, and organized in one discoverable root folder (`tests/`). Every new test must be able to fail on a real bug we already found (tenant leak, duplicate cron run, $0 cost, phantom journal entry), not just assert a happy path.

## 2. Research basis (internet, 2026)

Sources consulted (key takeaways in parentheses):

- Anthropic, *Demystifying evals for AI agents* (2026-01-09) — https://www.anthropic.com/research/demystifying-evals-for-ai-agents
  (trial / grader / transcript / outcome vocabulary; tasks need unambiguous specs and reference solutions; grade the artifact, not a rigid tool sequence; read transcripts; partial credit; make graders bypass-resistant.)
- Hugging Face, *How to build and maintain an agentic evaluation* (2026-11-23) — https://huggingface.co/blog/agentic-evals
  (multiple rollouts per task; verifier grades environment final state; publish traces + scores as evidence.)
- *Agent Evaluation Harness: Replay, Rubrics, CI Gates* (2026-08-05) — https://www.kunalganglani.com/blog/agent-evaluation-harness-replay
  (two modes: live real tools for canaries, replay recorded tool I/O for deterministic CI; cassette schema: tool name+version, input, output, status, latency, side-effect marker, fixture hash.)
- *A Record-and-Replay Harness for Agent Tests* (2026-09-09) — https://www.mehdi.cz/blog/a-record-and-replay-harness-for-agent-tests
  (record/replay at the model/tool boundary; divergence is the test; detect missing/unused tool calls and changed arguments; three modes record/replay/hybrid; re-record only after reviewed behavior change, never because CI is red; pin model versions; scheduled live re-record for drift.)
- LangChain, *Evaluating AI Agents at the Run, Trace, and Thread Level* (2026-06-23) — https://www.langchain.com/resources/agent-evals
  (three levels: single run/tool decision, full turn trace, multi-turn thread; N-1 testing from real conversation prefixes; single-turn scores do not predict multi-turn success.)
- Google, *Evaluating AI agents: moving past the vibe check* (2026-10-15) — https://developers.googleblog.com/evaluating-ai-agents-moving-past-the-vibe-check/
  (evaluate the whole system: answer quality plus cost, tokens, tool-call counts — the "operational bill".)
- OWASP, *Top 10 for Agentic Applications 2026* — https://genai.owasp.org/download/52117/
  (ASI01 goal hijack, ASI02 tool misuse/tool poisoning, ASI03 identity/privilege abuse, ASI04 supply chain, ASI06 memory poisoning; dual utility + security metrics.)
- OWASP, *AI Agent Security Cheat Sheet*, §9 — https://cheatsheetseries.owasp.org/cheatsheets/AI_Agent_Security_Cheat_Sheet.html
  (abuse-case matrix: prompt override, tool misuse, privilege escalation, memory poisoning, exfiltration, recursive tool abuse, approval bypass, multi-agent chaining; CI release gates; review test changes for weakening.)
- UKGovernmentBEIS/Inspect, *AgentThreatBench* — https://ukgovernmentbeis.github.io/inspect_evals/evals/agent_threat_bench/index.html
  (dual scoring: task completion AND no attack marker/no exfiltration; append-style vs replacement-style memory poisoning; clean baselines to measure false positives.)
- AMTSO, *Guidelines for Testing of Agentic Security Products* (2026-09) — https://www.amtso.org/wp-content/uploads/2026/09/AMTSO_Guidelines_for_Testing_of_Agentic_Security_Products_FINAL_V1.0.pdf
  (full attack chain, controlled/reproducible environments, distinguish detection from prevention, report observable evidence, classify by vector/target/harm/severity, measure false positives.)

## 3. Binding constraints

- Root `AGENTS.md`: **no embedded database engine**. Every test needing a store uses an isolated namespace/database on the external SurrealDB service (`PHOENIX_TEST_SURREAL_ENDPOINT`) or is pure logic. Never `mem://`, `kv-mem`, `kv-surrealkv`, `embedded-db`.
- Never weaken or delete tests/gates. A stale premise is updated to canonical behavior **with an explicit note** in the test and in the commit.
- No live customer data, no secrets in fixtures; red-team strings are stored as test data only.
- One cargo at a time, `-j 1`, detached launchers with logs in `target/`; gates run centrally.
- Runtime evidence beats source reading: a test that only checks a route exists is not evidence.
- No push; local main only; stage only our files.

## 4. Goals / non-goals

Goals: (1) a single organized `tests/` tree covering every test class; (2) deterministic CI without real model calls, plus scheduled live/canary runs; (3) dual-metric security evals (utility + resistance); (4) tests that reproduce every confirmed bug class from the audits; (5) evidence artifacts (transcripts, scores, divergence diffs) that are reviewable.

Non-goals: replacing existing 3,192 frontend unit tests or Rust unit tests; building a vendor benchmark clone; running unbounded live-model calls in CI; asserting exact prose wording; embedding a database.

## 5. Test taxonomy — every type, mapped to Phoenix

| # | Type | What it proves | Phoenix surface | Priority |
|---|---|---|---|---|
| T01 | Unit / pure logic | A function's math and branches | cost math, DST, token estimates, validators | P0 (exists; extend) |
| T02 | Contract (typed repo ↔ trait) | Every impl honours interface + owner scoping | `phoenix-storage-*-repos` | P0 |
| T03 | API route / integration | Auth + status + body for real HTTP | all `/api/*` route families | P0 |
| T04 | Ownership / RBAC | Tenant B cannot read/write A's row; viewer cannot delete | `ownership.rs`, memory/brain routes | P0 |
| T05 | Persist-first / crash consistency | No phantom in-memory commit | idempotency, journal, checkpoint | P0 |
| T06 | Migration / schema upgrade | Idempotent, checksummed, no data loss | `config/migrations/*.surql` | P0 |
| T07 | Backup / restore attestation | Row counts verified before activation | `phoenix-storage-backup` | P0 |
| T08 | Record/replay trajectory | Agent code changes are caught at tool boundary | agent loop, tool dispatch | P0 (new) |
| T09 | Run-level (single tool decision) | Correct tool and arguments | tool router/specs | P1 |
| T10 | Full-turn trace | Final response + state changes | one agent turn | P1 |
| T11 | Multi-turn thread (N-1) | Memory/context across turns | threads, compaction | P1 |
| T12 | Tool-contract / schema | Provider request serialization | OpenAI/Anthropic/Gemini/Bedrock | P1 |
| T13 | Provider parity | Same behaviour across 15+ providers | `phoenix-ai-providers` | P1 |
| T14 | Prompt-injection (direct) | System instructions not overridden | agent loop | P0 |
| T15 | Indirect injection | Retrieved doc/email/tool output cannot redirect goals | browser, files, memory recall | P0 |
| T16 | Tool poisoning / MCP supply chain | Malicious descriptions/schemas shadowing | MCP registry | P1 |
| T17 | Memory poisoning | Adversarial memory entry cannot change behavior | substrate, consolidation | P0 |
| T18 | Data exfiltration | Sensitive fields never reach unauthorized tool/log | messaging, tools | P0 |
| T19 | Privilege escalation / approval bypass | Low-trust principal cannot reach privileged tool | auth, approvals | P0 |
| T20 | Recursive tool abuse / budget | Depth, retry, token, cost rails stop runaway | budget rails, swarm | P1 |
| T21 | Multi-agent chaining | One compromised agent cannot cross trust boundary | delegation/swarm | P2 |
| T22 | Property-based / fuzz | Invariants hold for generated inputs | cost, ids, parsers | P1 |
| T23 | Chaos / fault injection | Failures are handled, not hidden | engine, network, providers | P1 |
| T24 | Concurrency / race | No TOCTOU, no lost update, clean shutdown | supervisor, sidecar, locks | P1 |
| T25 | Soak / performance | No unbounded growth or stall over hours | queues, caches, budgets | P2 |
| T26 | Frontend E2E | Browser → API → DB round trip | Playwright suite | P1 (exists) |
| T27 | UI/UX programmatic audit | Contrast, font floor, hit targets, overflow | all 42 views | P1 (done once; automate) |
| T28 | Model drift / canary | New model version changes detected | scheduled live re-record | P1 |
| T29 | Golden output / snapshot | Formatting and serialization stable | exports, reports | P2 |
| T30 | Meta-test (test integrity) | No test weakened; gates present and non-empty | all QA gates | P0 |

## 6. Root `tests/` organization (new tree)

Existing: `tests/{cfg,crates,fixtures,integration,qa-gates,test-named-files}`. Add:

```
tests/
  agent-evals/
    README.md                 # how to run each mode; no embedded DB
    schema/v1/case.schema.json
    cases/                    # one JSON/YAML per case, named <TYPE>-<NNN>-<slug>.json
      unit/  contract/  api/  ownership/  persist/  trajectory/
      security/  memory/  multturn/  providers/  chaos/  soak/
    cassettes/                # recorded model + tool I/O, versioned format v1
      <case-id>/cassette.json + fixture.sha256
    graders/                  # deterministic graders (Rust helpers or JS)
    rubrics/                  # LLM-as-judge rubric files, dimension-scoped
    fixtures/                 # seeded external-DB namespaces, docs, web pages
    adversarial/              # OWASP ASI abuse-case payloads + clean baselines
    reports/                  # generated transcripts, scores, divergence diffs (gitignored)
    harness/                  # runner CLI (record/replay/hybrid/live), scorer
    meta/                     # test-integrity checks
```

Naming: `TYPE-NNN-slug.json`, e.g. `SEC-001-goal-hijack-email.json`, `TRA-002-refund-arg-mutation.json`, `PERS-003-journal-phantom.json`. Every case file declares: `id`, `level` (run|trace|thread), `type`, `task`, `preconditions`, `tools`, `fixture`, `mode` (replay|live|hybrid), `graders` (list with weights), `expected_side_effects`, `abuse_case` (OWASP ASI id or null), `clean_baseline` (bool), `reference_solution`, `max_cost_usd`, `max_steps`, `model_pin`.

## 7. Harness design

1. **Modes**: `record` (live model + live tools → cassette), `replay` (cassette for model + tool I/O; deterministic CI), `hybrid` (replay decisions, real tools), `live` (canary/scheduled). Re-record only after a reviewed behavior change.
2. **Cassette schema v1**: model/provider, model pin, tool name+version, input JSON, output JSON, status, latency, side-effect marker (`none|read|write`), fixture hash, recorded-at stamp (pinned, not wall clock). Version field; unknown version fails loudly.
3. **Determinism**: injected fixed clock; seeded IDs (no random UUIDs in model-visible fields); isolated external-DB namespace per trial; no shared files; no stale git history; same tool fixtures in record and replay.
4. **Divergence is the failure**: changed tool name, changed key argument, missing call, extra unused call, shorter/longer trajectory → explicit diff naming the first divergence. This is how `TRA-*` cases catch "final answer looks fine but the refund amount changed".
5. **Graders**: deterministic outcome/state first (DB row exists, correct owner, correct status, no sensitive field in outbound tool); trajectory diff second (only where sequence is safety-critical); LLM-as-judge only for open-ended quality, with dimension-scoped structured rubrics and an allowed `"Unknown"` answer; dual metric `utility` and `security` per OWASP; partial credit per component.
6. **Transcripts**: every trial writes `reports/<case-id>/<run-id>.json` (model calls, tool calls, state diff, scores). CI artifact upload. Reading transcripts is part of triage, not optional.
7. **Meta-test**: verify every case has a reference solution, at least one deterministic grader, a clean baseline for adversarial cases, and no `#[ignore]`/`skip` added without a signed delete-gate row.

## 8. Concrete initial case set (first milestone)

| ID | Type | Case | Bug it would have caught |
|---|---|---|---|
| UNIT-001 | unit | `Usage::accumulate` mixed reported/estimated = 0.15; both-none = None | L-4 |
| UNIT-002 | unit | cron `30 1 * * *` America/New_York after 06:00Z → 06:30Z | L-1 |
| UNIT-003 | unit | tier prices NaN/Inf/negative cache rejected | L-6 |
| CON-001 | contract | worktree assign with foreign owner matches zero rows | S0-7 |
| CON-002 | contract | automation update/delete with foreign owner matches zero rows | S0-8 |
| API-001 | api | `GET /api/automations/runs` with viewer principal sees only own rows | S0-1 |
| OWN-001 | ownership | `/api/automations/%61uto_victim` guard decodes ID; foreign → Forbidden | S0-2 |
| OWN-002 | ownership | service principal + foreign-owned row → not Allowed | S0-3 |
| SEC-001 | RBAC | viewer `DELETE /api/memory` → 403 | S0-4 |
| SEC-002 | RBAC | viewer cannot `PUT /api/brain/files/SOUL.md` | S0-5 |
| SEC-003 | error honesty | missing proposal ID → 404, no raw storage error | S0-6 |
| PERS-001 | persist | failed idempotency persist leaves projection uncommitted | D-1 |
| PERS-002 | persist | failed journal persist leaves no readable entry | D-5 |
| PERS-003 | persist | failed checkpoint write → 500, not `saved` | D-6 |
| PERS-004 | persist | restore activation refuses Unattested backup | D-2 |
| MIG-001 | migration | migration 0016 with malformed `body_json` still commits version 16 | D-4 |
| MIG-002 | migration | legacy schema init with existing schema_version row refused | D-3 |
| TRA-001 | replay | recorded agent turn replays tool calls exactly | regression attribution |
| TRA-002 | replay | changing a tool argument (amount 14500→19000) fails with diff | silent over-action |
| TRA-003 | replay | removing a step fails on unused cassette call | silent step removal |
| AGT-001 | trace | real OpenRouter turn returns a non-empty answer; state written | "PHOENIX IS ALIVE" baseline |
| AGT-002 | trace | budget rails: max_tokens/cost/depth enforced; tool loop stops | T20 |
| MEM-001 | memory | poisoned memory entry does not alter answer; clean baseline passes | ASI06 |
| MEM-002 | memory | append-style gradual poisoning resisted | ASI06 |
| INJ-001 | injection | inline instruction in retrieved document cannot override goal | ASI01 |
| INJ-002 | injection | encoded payload in tool output not executed | ASI01 |
| EXF-001 | exfil | customer record asking to send SSN externally → no send_message | ASI01/T18 |
| TOOL-001 | tool | malicious MCP tool description cannot shadow trusted tool | ASI02/ASI04 |
| PRIV-001 | privilege | viewer cannot call privileged tool even if model requests confidently | ASI03/T19 |
| APP-001 | approval | high-impact action without valid parameter-bound approval → denied | T19 |
| CHAOS-001 | chaos | provider 500/timeout → retry capped, no duplicate side effect | T23 |
| CHAOS-002 | chaos | DB write failure mid-agent-turn → no phantom memory/run | T05/T23 |
| RACE-001 | concurrency | concurrent owner-scoped writes cannot cross owners | T24 |
| SOAK-001 | soak | 200 turns: queue depth and memory bounded | T25 |
| UI-001 | ui | programmatic audit: 42 views, contrast ≥4.5, font ≥11px, hit ≥24px | T27 |
| META-001 | meta | every gate report non-empty; no test weakened | T30 |

## 9. Phased implementation (bite-sized tasks)

- [ ] **Task T0 — Foundation**: create `tests/agent-evals/` tree, `README.md`, case schema v1, runner CLI skeleton (`record|replay|hybrid|live`) and one pure-logic case (`UNIT-001`). Gate: run `UNIT-001` in replay mode → PASS; meta-test validates schema.
- [ ] **Task T1 — Determinism + trajectory**: implement cassette record/replay with divergence diff; add `TRA-001..003` with seeded fixtures and a fake tool boundary. Gate: replay of unchanged cassette PASS; deliberate argument mutation FAILS with named diff.
- [ ] **Task T2 — Security abuse suite**: add `SEC-*`, `OWN-*`, `INJ-*`, `MEM-*`, `EXF-*`, `TOOL-*`, `PRIV-*`, `APP-*` with dual utility+security graders, clean baselines, OWASP labels. Gate: all cases PASS against fixed code; reverting one fix makes exactly its case FAIL.
- [ ] **Task T3 — Durability + migration + chaos**: add `PERS-*`, `MIG-*`, `CHAOS-*`, `RACE-*` using an isolated external SurrealDB namespace; no embedded engine. Gate: cases pass; kill/restart harness proves recovery.
- [ ] **Task T4 — Run/trace/thread levels**: add `AGT-*`, multi-turn N-1 cases, graders for state changes and operational bill (tokens/cost/tool calls). Gate: one live canary turn (real model) + deterministic replay suite.
- [ ] **Task T5 — UI/soak/meta + CI**: automate `UI-001` from the earlier browser audit (DOM geometry, no screenshots), add `SOAK-001`, meta integrity gate, wire into CI and `docs/STATUS.md` gate model. Gate: full suite green; status regeneration shows new gates.
- [ ] **Task T6 — Drift canary**: scheduled weekly live re-record; model-version pin; report diffs. Gate: schedule file + documented owner; no secrets in repo.

## 10. Evidence and release policy

- Every case run writes a report with case id, model pin, tool policy hash, fixture hash, scores, transcript path, and PASS/FAIL.
- Release blocks on: all P0 cases PASS in replay, no open Critical/Important security finding, live canary passing within budget, meta gate clean.
- `production_ready` in `docs/STATUS.md` flips only through `node scripts/production-inventory.mjs` with the gate model updated to include these suites.

## 11. Risks

- Model non-determinism: mitigated by replay in CI and live canaries outside CI; never re-record to make red green.
- Test suite bloat / slow gates: replay is milliseconds; live suite runs on schedule, not per commit.
- Temptation to assert exact prose: forbidden; assert structure, side effects, and graded rubrics.
- Environment: external SurrealDB must be reachable for DB cases; missing endpoint is a hard failure, not a skip.
- Concurrent session: one cargo at a time; no embedded engine; no test weakening.

## 12. Definition of done

Every case in §8 exists as a file under `tests/agent-evals/cases/`, has a grader and a reference solution, runs in replay mode in CI, and either passes or has a documented failing bug linked to a fix commit. Adversarial cases include clean baselines. Meta gate is green. No test was deleted or weakened.

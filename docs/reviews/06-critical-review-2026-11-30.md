# Critical review — 2026-11-30 (adversarial, read-only)

> **Point-in-time document (2026-11-30).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Two independent read-only reviewers criticized the codebase and the new test suite. Their findings are preserved here with an honest disposition. This is a critique, not a claim that Phoenix is production-ready. Nothing in this document was produced by cargo/build runs.

## Verdict

**Production-ready is not defensible from this code.** The reviewers found: vacuous architecture gates, a $0 cost fallback for unknown models, a second durable store (file-backed plugin registry), a RAM-backed "durable" backend option, fail-open shutdown requests, decorative plugin seams, and a test suite that grades hand-authored JSON rather than Phoenix behavior. The UI fixes and logic fixes committed this session are real, but they do not change this verdict.

## Part A — Test-quality review (12 findings)

| # | Severity | Finding | Disposition |
|---|---|---|---|
| A1 | CRITICAL | 0 of 75 cases call Rust, a DB, a provider, or a browser; `record`/`hybrid`/`live` are explicit FAILs | **Deferred — needs live bridge.** Rename suite honestly as declarative grader linter until T6 adapters exist. |
| A2 | CRITICAL | FEAT cases build `row_count` from `case.expected_row_count`, then assert it — self-echoing | Deferred; needs real HTTP seed+observe. |
| A3 | CRITICAL | TOOL/PROV cases carry both input and degraded override — no dispatch | Deferred; needs registry/provider adapter. |
| A4 | HIGH | TRA cassettes use fictional tools (`get_order`, `issue_refund`, `notify_customer`) absent from `crates/` | Deferred; record from real loop. |
| A5 | HIGH | "Reverted fix" = hand-edited booleans, not reverted code | Deferred; needs worktree/binary revert gate. |
| A6 | HIGH | OWN-002 grader included a non-discriminating conjunct | **FIXED** — removed `service_can_own_resources` from the grader; suite still 88/88. |
| A7 | HIGH | UI/soak graders trust self-reported booleans | Deferred; drivers must emit raw numbers, harness computes verdicts. |
| A8 | HIGH | Coverage "173/193 tools" is regex name-mapping, not dispatch | Deferred; relabel as name-mapping lint. |
| A9 | MEDIUM | "132/132 route families" maps names; behavioral coverage 0/839 | Deferred; add live probe gates. Note: a live read-only probe of 160 concrete GET endpoints was run this session (136 OK; 24 expected/known statuses) — see commit evidence in session log. |
| A10 | MEDIUM | Meta-tests re-validate their own fixtures | Deferred; keep as lint, exclude from release counts. |
| A11 | MEDIUM | `max_tokens == 0` was forwarded to providers | **FIXED** — `stream()`/`stream_simple()` now return `ContextLengthExceeded`; regression test added. |
| A12 | MEDIUM | `SurrealConfig::memory()` tests converted but not in 88; `embedded-db` dev-dep elsewhere | Reported; AGENTS.md forbids reintroducing it — needs explicit owner decision. |

Reviewer verdict: **"88 tests pass" is not meaningful release evidence.** Accepted. The suite proves the harness works, not Phoenix. I will not claim otherwise.

## Part B — Architecture review (15 findings)

| # | Severity | Finding | Disposition |
|---|---|---|---|
| B1 | CRITICAL | `phoenix-arch-tests::workspace_edges()` reads only immediate children of `crates/`; all 168 crates are one level deeper → boundary tests see zero edges | **OPEN.** Fixing would make the suite red; needs deliberate re-baseline. |
| B2 | CRITICAL | Composition budgets already exceeded in 4 groups; baselines admitted stale | OPEN; needs re-baseline or crate splits. |
| B3 | CRITICAL | Legacy cost catalog is empty with `fallback: FREE`; cited catalog file absent; two billing paths disagree | OPEN / decision needed: unknown price must be indeterminate, not free. |
| B4 | CRITICAL | Plugin registry persists to file (`registry.json`) — second durable store | OPEN; architectural change required. |
| B5 | HIGH | Durable plugin accepts `storage = "memory"` while exposing a durable API | OPEN; reject memory backend outside tests. |
| B6 | HIGH | `BudgetSnapshot` drops cost uncertainty/reservations; approval resume clears fail-closed state | OPEN; security-sensitive, needs design + test. |
| B7 | HIGH | `provide`/`consume`/`resolve` seam has no production consumer — decorative | OPEN; wire or relabel. |
| B8 | HIGH | 168 crates funnel into one god facade; compat methods huge | OPEN; long-term refactor. |
| B9 | HIGH | 40+ unwired duplicate crates blessed by manifest; "one obvious way" false | OPEN; deletion/integration plan with surface evidence required. |
| B10 | HIGH | `UsageSink::record` drops rows on missing owner/write failure; run completes with no durable accounting | OPEN; make sink fallible. |
| B11 | HIGH | `Memory`/`Local` endpoints still selectable while lean dep has only `protocol-ws` | OPEN; confine to test-only type per AGENTS.md. |
| B12 | MEDIUM | Stop request written non-atomically; malformed file treated as absent | **FIXED (fail-closed half)** — `stop_requested` now returns true for a present but unparseable request; regression test added. Atomic rename still open. |
| B13 | MEDIUM | `phoenix.toml` comment claims file pinning overrides env; loader does opposite | **PROPOSED ONLY** — live operator config is read-only; patch must go through the generator/operator. Proposed text below. |
| B14 | MEDIUM | Model authority uses filename heuristic; `shadow` aliases `on`; documented `llm.yaml` absent | OPEN; needs explicit precedence enum. |
| B15 | MEDIUM | Arch baselines assert nonexistent directories or permit hundreds of panics; schema test mutates checked-in artifact | OPEN; gate integrity issue. |

Reviewer addendum: no `llm*.yaml` or `operator.toml` exists anywhere in the repo, so the documented entry point in B14 does not exist.

## Proposed operator patch (B13 — NOT applied)

Target: `phoenix.toml` (live operator config, read-only to tooling). Replace lines 4–5 with:

```toml
# Leave these unset to inherit config/endpoints.json. PHOENIX_HOST and
# PHOENIX_PORT, when set, overwrite these values at load time.
```

Must be regenerated/applied via `node scripts/propose-live-config-patches.mjs` and operator approval; do not hand-edit live config.

## What would have to be true for a production-ready claim

1. Architecture gates actually observe the workspace and are green (B1/B2/B15).
2. One injected pricing authority; unknown cost is indeterminate, never free (B3).
3. Every reported write is durable in the single SurrealDB service (B4/B5/B10/B11).
4. Cost uncertainty and reservations survive approval resume (B6).
5. Release gates G1–G7 pass with runtime evidence, not source reading.
6. At least one test slice grades observations from a real running system (A1–A5/A9).

Until then `docs/STATUS.md` correctly keeps `production_ready: false`.

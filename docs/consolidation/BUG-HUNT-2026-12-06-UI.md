# UI / UX / Data-Reaching Bug Hunt - 2026-12-06 (living document)

Status: in progress · Owner: engineering · Updated continuously as lanes report.

## Scope
Every UI surface and data path: views that fail to render, details missing from the
UI, endpoints that error, database CRUD gaps, and Rust warnings. Fixes are proven
with a failing test first and committed per task; nothing is marked fixed without
command evidence.

## Method
1. Open every registered view (sweeps) or exercise its data path (API probes).
2. Record per view: rendered? data reached? console errors? failed requests? broken controls?
3. Root-cause in source; reproduce with a failing test; fix; re-run suite + typecheck;
   commit `fix(ui|api|storage): <root cause>`.
4. Backend-caused breakage is reported with the endpoint and exact error, not guessed.

## Lane registry (running)
| Lane | Coverage | Deliverable |
|---|---|---|
| UI sweep 1 | Bots roster + bot detail settings, Projects, Companies, Board, Messages, Chat, War Room, Usage, Settings + sample views | `docs/consolidation/BROWSER-FEATURE-SWEEP.md` |
| UI sweep 2 | Every remaining registered view (41-view registry) | `BROWSER-FEATURE-SWEEP-VIEWS.md` (separate file to avoid write races) |
| Overload fix | Memory pressure, crash loop / global kill switch, `crew`/`conversations` unreadable | fix commits + report |
| Model picker | Empty model list despite 8,875 configured models | fix commits + report |
| Clippy | All Rust warnings | per-crate cleanup commits |
| CRUD coverage | Per-entity C/R/U/D across API, repository and UI | `docs/consolidation/audits/crud-coverage-2026-12-06.md` |

## Live feature matrix (Phase 0 evidence)
See `docs/consolidation/LIVE-FEATURE-MATRIX.md` (commit 4bec4f24): 45 probed features,
35 works / 6 partial / 3 broken / 1 blocked. Ladder bugs so far:
- BUG-01 (S2) chat SSE never delivered a terminal event on failure - FIXED (`c689e3c2`, tests queued)
- BUG-02 (S2) default model provider call fails (OpenRouter transport) - open
- BUG-03 (S2) `/api/companies` 503 on RFC3339 timestamps - FIXED (`090af199`, tests queued)
- BUG-04 (S1) API unresponsive -> supervisor restart - mitigation in source (watcher/stream fixes), deploy pending
- BUG-05/06/07 (S3) empty `/api/models/providers`, autopilot 503, memory-budget/embedder degradation - investigating

## Known environment causes (not product bugs)
- Host memory pressure (~248 MB free of 5.9 GB) during long Rust builds slows or fails
  sections; the isolated test store and `-j 1` rules mitigate.
- Free catalog empty: the keyless router has no providers configured.

## Fix log
(appended per lane report: date - root cause - files - tests - commit)

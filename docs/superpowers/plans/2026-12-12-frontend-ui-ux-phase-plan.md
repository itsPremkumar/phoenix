# Frontend UI/UX Next Phase — full plan and progress

Date: 2026-12-12
Status: in progress (Phase 0 + Phase 1 landed; Phase 2/3 queued)
Evidence: source inventory of all 43 registry views, live DOM reads, screenshots
(Bots list, bot detail, Messages).

## Findings (summary)

1. No shared page skeleton: 7/43 sections use `PageHeader`, 4 use `MasterDetail`.
2. 12 sections are 1,400+ lines (Team Ops 2,764 … Harness Lab 1,421).
3. Bot mode was the weakest inside surface (duplicate title, flat action row,
   dishonest 0% KPI, developer prose, 501 index).
4. Broken backend surfaces shown raw: bot Settings index (501), company store
   timestamps (503) in Companies and bot Work tab.
5. Legibility drift: `text-[10px]` across 67 files (fixed), raw tables in 6 views.
6. Inconsistent states; 7. mobile only designed for Messages.

## Phase 0 — Foundations

- [x] Inventory existing patterns (`PageHeader`, `PageTabs`, `MasterDetail`,
      `SettingsCard`, `StateBoundary`, `DataTablePage`, `AttentionList`).
- [x] Add `InfoDisclosure` + `GroupHeading` to bot detail primitives.
- [x] Replace every `text-[10px]` with the 11px token scale (67 files).
- [x] Add `tests/unit/frontend-house-rules.test.mjs`: whole-tree sweep for
      10px type; ratchet baselines for suppressed checks and `window.confirm`.
- [ ] Convert raw `<table>` uses (Protocols, Vitals, Sentinel, Utilities,
      Supervisor, Usage) to the shared table pattern.
- [ ] Eliminate the remaining ratchet baselines (20 files' hook suppressions,
      5 native confirms, 46 raw-palette files, 6 `any` casts, 5 non-null
      assertions).

## Phase 1 — Bot mode (`/bots/:name`)

- [x] Header hero: one title (handle only when it differs), primary Open chat,
      secondary Edit, More menu with Run smoke / Refresh / Archive / Delete,
      each destructive action confirmed inside the menu.
- [x] Honest summary: "no runs yet" instead of `0%` / `no_runs`; no duplicate
      "board not reported".
- [x] Overview grouped: At a glance / Who this bot is / Configuration / Audit.
- [x] Policy prose moved behind "How … is read" disclosures (Organization).
- [ ] Settings index 501: one neutral notice (pending backend route).
- [ ] Consolidate the bot-detail implementations (`bots/BotDetailPanel` vs
      `chat-shell/BotDetailPanel` serve different roles; document or merge).
- [ ] Live re-check with data after the backend binary is refreshed.

## Phase 2 — Biggest inside pages (one reviewed change each)

Order: Team Ops → Workflows → Memory → Workforce → Board → Projects (+project
inspector) → Run inspector → APEX → Completion → Harness Lab → Proactive →
War Room → Settings → Forge → Deliberation → Protocols → External Phoenix →
Mods → Sentinel.

Template per page: `PageHeader` + tabs (`PageTabs`) + `SettingsCard`/`Section`
blocks, every existing read/action retained, tri-state states, no duplicated
panels.

- [x] Team Ops (7 tabs; war-room band kept above; 184 targeted tests)
- [x] Workflows (6 tabs; 83 targeted tests)
- [x] Memory (8 + 4 nested substrate tabs; non-null assertion removed; 12 targeted tests)
- [x] Workforce (7 queue tabs; 143 targeted tests)
- [x] Board (board-first, segmented board filter, StateBoundary; 93 targeted tests)
- [x] Run inspector (5 tabs; non-null assertions removed; 129 targeted tests)
- [x] APEX (6 tabs; 104 targeted tests)
- [x] Completion (4 tabs; 95 targeted tests)
- [x] Harness Lab (6 tabs; 66 targeted tests)
- [x] Proactive (5 tabs; non-null assertions removed; 20 targeted tests)
- [x] Projects + project inspector (two agents: page shell 6 detail tabs / inspector 9 tabs + crew + overview; 151 + 137 targeted tests)
- [x] War Room (6 tabs; 55 targeted tests with Deliberation)
- [x] Settings (6 tabs; every code-level `any` removed; 171 targeted tests)
- [x] Forge (4 tabs + nested workshop subtabs; suppressions removed 4 → 0; 23 targeted tests)
- [x] Deliberation (3 tabs; same 55-test run)
- [x] Protocols (5 tabs; 3 raw tables → DataTablePage; 99 targeted tests)
- [x] External Phoenix (5 tabs; Phoenix Link panel rebuilt on SettingsCard; 74 targeted tests with the Messages consolidation sanity)
- [x] Mods (5 tabs; 96 targeted tests)
- [x] Vitals (6 tabs; 4 raw tables → DataTablePage; 21 targeted tests)
- [x] Runtime config (5 tabs; 22 targeted tests)
- [x] Utilities (5 tabs; 3 raw tables → DataTablePage; 27 targeted tests)
- [x] Effects (3 tabs; 116 targeted tests)
- [x] Sentinel (5 mounted panels; 4 raw tables converted; 28 targeted tests)
- [x] Subagents (5 mounted tabs; 2 suppressions removed; 117 targeted tests)
- [x] Supervisor (4 tabs; 2 raw tables converted; 65 targeted tests)
- [x] Phoenix Network / Peers (4 tabs; PeerConnectPanel suppressions removed + hook-order bug fixed; 20 targeted tests)
- [x] Integration (4 tabs; 39 targeted tests)
- [x] Intelligence (3 tabs; 26 targeted tests)
- [x] Runs (3 tabs + embedded inspector; 124 targeted tests)

## Phase 3 - Long tail + responsive

- [x] Remaining views migrated to the shared skeleton (batch 8: Files, Validation,
      Execution modes, Skills, Overview - plus every view in batches 1-7).
- [ ] Mobile: single-column/list-sheet per section (not just Messages).
- [ ] Keyboard/a11y focus-order audit beyond the per-page aria wiring.
- [ ] Final 4-width screenshot sweep (blocked while the backend service is down).

## Progress log

- Batch 1-7 gates: typecheck exit 0 after every batch; full unit suite green
  (3,912 -> 3,941 across batches).
- Batch 8: Files 37, Validation 29, Execution modes 16, Skills 20, Overview 51
  targeted tests; final gate typecheck exit 0, full suite 3,966 pass / 0 fail.
- Suppression ratchet lowered for: Forge, Subagents, Project inspector,
  Project overview, Company workspace, Peer connect, System, Agents, Files.
- Remaining baselined suppressions are all `react-hooks/exhaustive-deps` in
  huge legacy sections (ChatView, Kanban, Team Ops, Workflows...) plus the
  documented `window.confirm` sites; each needs its own reviewed change.

## Verification per change

`bun run typecheck`; targeted suites then full `bun run test` with counts;
screenshots at 390/768/1280/1920 for touched pages; pins rewritten to the new
canonical structure, never weakened.

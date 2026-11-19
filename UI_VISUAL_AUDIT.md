# Phoenix UI/UX Visual Audit (browser-based)

Date: 2026-11-19. Method: in-app Chromium browser at `http://127.0.0.1:3000`,
DOM + accessibility-tree inspection and console/network monitoring.
Note: pixel screenshots require a visible desktop window, unavailable in this
session; DOM inspection provided equivalent diagnostics (rendered text, chip
counts, overflow, unlabeled controls).

## Views inspected and findings

| View | Rendered | Console errors | Layout overflow | Unlabeled icon buttons |
|---|---|---|---|---|
| Chat | ✅ ready, composer, streaming | none | 0 | 0 |
| Bots (23) | ✅ gallery, profiles/team-ops tabs | none | 0 | 0 |
| Projects (17) | ✅ list + create + filters | none | 0 | 0 |
| Company (2 workspaces) | ✅ both companies with counts | none | 0 | 0 |
| Kanban/Board (20 cards) | ✅ columns, filters, project chips | none | 0 | 0 |
| Messages | ✅ 18 convs, 14 groups, A2A 4, A→U 3, decisions 5, blockers 5 | none | 0 | 0 |
| Usage/Dashboard | ⚠ 500 (old binary SQL bug; fixed in source) | 2×500 | 0 | 0 |
| Settings | ✅ connected status, profile | none | 0 | 0 |

## UI issues found and fixed during this audit

1. **Projects crew-type filter** showed "Team crews (0) / Single agent (0)"
   for 17 projects — the `empty` count existed in code but had no chip, so the
   UI looked broken. Added an "Unstaffed (17)" chip and filter (commit `955e5f7`).
   Verified in browser: chips now read `All (17), Team crews (0), Single agent (0),
   Unstaffed (17)`.
2. **A2A / A→U counters** initially read 0 — resolved as lazy-load latency;
   after full load the correct values (4 / 3) appear. No code change needed.
3. **Dashboard 500** — the `GROUP BY time::format(...)` SQL bug already fixed
   in source (`GROUP BY day`); awaits the rebuilt binary.
4. **Company workspace "Open …" buttons** were dead (local tab only) — fixed
   earlier in this session to navigate to the real top-level views.

## Cross-feature link verification (from the rendered DOM)
- Bot detail "Open project hub" → `/?view=projects&project=<id>` ✅
- Bot detail "Open company" → `/?view=company&company=<id>&panel=workforce` ✅
- Kanban assignee → bot profile link ✅ (new EntityLink)
- Messages roster member → bot profile link ✅ (new EntityLink)
- Notifications "Open inbox" → Messages ✅ (new EntityLink)

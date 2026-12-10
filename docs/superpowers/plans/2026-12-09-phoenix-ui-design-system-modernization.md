# Phoenix UI Design-System Modernization Plan

> **Point-in-time document (2026-12-09).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan phase-by-phase. Steps use checkbox (`- [ ]`) syntax for tracking. Each phase is promoted to its own detailed plan before execution.

**Goal:** Modernize Phoenix's UI/UX to a professional, consistent, accessible design system without removing any view, feature, route or behavior.

**Architecture:** Strangler pattern. A new presentation layer (tokens -> primitives -> page patterns -> shell) is built beside the existing one. Views migrate one at a time behind adapters and a global preference, so the classic UI stays available until parity is proven.

**Tech Stack:** React 19 + TypeScript + Vite + Tailwind 3, Playwright for E2E, node:test for unit/source tests.

**Spec:** `docs/superpowers/specs/2026-12-09-phoenix-ui-modernization-design.md` (to be written from this plan's Phase 0).

## Global Constraints

- No view, feature, route, export or workspace id is deleted or renamed (`frontend/src/lib/workspace-view.ts` is the id authority).
- No backend, database or schema change in the UI-only phases. If a later phase needs one, it goes through the `phoenix-bot` or owning plugin and an append-only migration.
- No change to agent behavior, permissions, data semantics or API contracts. This is a presentation migration.
- Never edit `phoenix.toml`, `.env` or `operator.toml`.
- No `@ts-ignore`, `@ts-expect-error`, `as any`, `as unknown as T`, non-null `!`, or `eslint-disable`.
- No raw palette classes (`bg-emerald-500`) in new code; semantic tokens only.
- No `window.confirm`, `window.alert` or `window.prompt` in new or migrated code.
- No clickable `div` without role, `tabIndex` and Enter **and** Space activation.
- Every migrated view keeps its existing loading, empty, error and "not reported" semantics. A failed read never renders as empty.
- Tests are never deleted, skipped or weakened. A filter matching nothing is a failure.
- Frontend gates: from `frontend/`: `bun run typecheck`, `node --test tests/unit/*.test.mjs`, `bun run test:e2e`.
- Rust gates are required only when a phase touches Rust: `CARGO_TARGET_DIR=C:\phx-t cargo check --workspace --all-targets -j 1`, `cargo clippy --workspace --all-targets -j 1 -- -D warnings`.

## Review Focus

- A workspace view becoming unreachable after a shell change.
- A migrated page losing its error or "not reported" state and showing an empty page instead.
- Keyboard focus or screen-reader navigation regressing in the nav rail or a master-detail page.
- Dark/light contrast regressions in status tones.
- Bundle size or first-paint regressions from eagerly importing migrated views.

---

## 1. Approaches considered

| | Approach | Trade-off | Verdict |
|---|---|---|---|
| A | Page-by-page restyle | Fast visible progress, but 40 one-offs; inconsistency returns immediately | Rejected |
| B | Design-system-first, Bot Mode pilot, then batched migration | Slower first visible change, compounding consistency, reversible | **Chosen** |
| C | Full shell rewrite | Biggest leap, highest risk, blocks all other work | Rejected for now |

B is safest because every phase is additive or adapter-backed, and the existing UI keeps working until its replacement passes the parity gate.

## 2. Target architecture

```
styles/globals.css          semantic tokens (single palette authority)
tailwind.config.cjs         token -> utility mapping
components/primitives/      Button, Badge, StatusDot, Tabs, Table, Dialog,
                            Sheet, Tooltip, CommandPalette, Empty/Error/Skeleton
components/patterns/        PageHeader, PageTabs, MasterDetail, Toolbar,
                            SettingsCard, AttentionList, DataTablePage
components/shell/          AppRail, RailGroup, CommandPaletteHost, SheetHost
components/sections/*      existing views, migrated onto patterns
lib/workspace-view.ts      the single view registry (+ group metadata)
```

Module resolution note: the new primitives live in `components/primitives/`, not `components/ui/`, because `components/ui.tsx` already owns the `@/components/ui` specifier.

## 3. Delivery phases

### Phase 0 - Baseline and guardrails (no UI change)

- [ ] Add `frontend/tests/unit/view-retention.test.mjs`: every `VIEW_REGISTRY` id still exists, is unique, and has either a loader or is `chat`.
- [ ] Add `frontend/tests/unit/no-raw-palette.test.mjs`: scans `components/primitives/`, `components/patterns/`, `components/shell/` (empty at first) and fails on raw palette classes, `text-[10px]`, `window.confirm`, `@ts-ignore`, `as any`.
- [ ] Capture an accessibility and layout baseline: Playwright opens each primary view and records console errors; add a short manual baseline table (view, screenshot, top three issues).
- [ ] Write `docs/superpowers/specs/2026-12-09-phoenix-ui-modernization-design.md` from this plan (intent, goals, non-goals, tokens, patterns, migration order).
- [ ] Exit: baseline tests pass against the current UI; the spec exists and is approved.

### Phase 1 - Tokens and primitives (additive, unused)

- [ ] Finish the semantic token layer started in Bot Mode (`--agent-*` is the pilot naming; do not rename it). Add only missing roles, referencing existing tokens.
- [ ] Create `components/primitives/` with Button, Badge, StatusDot, StatusBadge, Tabs, Toolbar, SearchField, EmptyState, ErrorState, Skeleton, Dialog, ConfirmDialog, Sheet, Tooltip, Popover, CommandPalette, DataTable.
- [ ] Each primitive gets a source-scan or component test and a `data-slot` attribute for styling.
- [ ] `components/ui.tsx` keeps its exports and re-exports the new primitives where names match, so no call site breaks.
- [ ] Exit: primitives exist, are tested, and nothing renders them yet. The app is unchanged.

### Phase 2 - Page patterns and the shell

- [ ] Create `components/patterns/`: PageHeader, PageTabs, MasterDetail, SettingsCard, AttentionList, DataTablePage, StateBoundary.
- [ ] Extend `VIEW_REGISTRY` entries with `group` (`agents`, `work`, `collaboration`, `knowledge`, `company`, `platform`) and `railOrder`. This is the single source of truth; `OverviewSection` stops declaring its own `CARDS` array and derives from the registry.
- [ ] Add `components/shell/AppRail.tsx`: icon rail with grouped destinations, keyboard reachable, `aria-label` per group, collapsible. `NavTabs` remains as the overflow/secondary strip so every id stays reachable.
- [ ] Add `CommandPaletteHost` on Cmd/Ctrl+K, searching the registry.
- [ ] Gate the shell with the existing server preference `ui.shell_v2` (default off). Off renders today's shell byte-for-byte.
- [ ] Exit: toggling on shows the rail; toggling off is today's UI; `view-retention` passes in both modes.

**Locked grouping (presentation only; every id stays routable):**

| Rail group | Order | Views |
|---|---|---|
| Home | 1 | overview |
| Agents | 2 | chat, bots, agents, subagents, workforce |
| Work | 3 | projects, kanban, workflows, runs, run-inspector, files, scheduled, warroom, deliberation |
| Collaborate | 4 | messages, team, peers, external-alpha, channels |
| Knowledge | 5 | memory, skills, forge |
| Company | 6 | company, apex |
| Platform | 7 | dashboard, vitals, system, integration, supervisor, protocols, intelligence, execution-modes, harness-lab, proactive, utilities, runtime-config, completion, mods, sentinel, effects, reliability |
| Settings | 8 | settings |

All 43 current ids are assigned exactly once. A new view must be added to `VIEW_REGISTRY` with a group, or the rail test fails.

### Phase 3 - Pilot surfaces (one at a time)

- [ ] Agents workspace: the Bot Mode plan already delivers this; finish it and mark it the reference implementation.
- [ ] Overview: PageHeader + registry-derived grouped cards + stat strip; no local CARDS.
- [ ] Workforce: MasterDetail (queue list, detail panel) with shared states.
- [ ] Messages: MasterDetail (rooms list, room stage) with shared states.
- [ ] Exit: each pilot has a parity checklist, a passing view test, and a screenshot reviewed in light and dark.

### Phase 3.5 - Cross-entity linking (Agents / Projects / Company / Board / Messages)

These five are the product's core, and they already interlink through `workspace-view.ts` and `feature-navigation.ts`, but mostly one-way and with single-id deep links. This workstream makes the links symmetric, typed and context-preserving.

**Model:** one `EntityRef = { kind: "agent" | "project" | "company" | "board" | "room"; id: string; label?: string }`, one resolver in `lib/entity-ref.ts`, URL building through `workspace-view.ts` and the target view's declared `WORKSPACE_VIEW_PARAMS`.

- [ ] L1: typed entity refs, context-preserving URL builders, `EntityChip`, `RelatedPanel`, and a linkage guardrail test. No existing builder signature changes.
- [ ] L2: `RelatedPanel` on the agent hub, company workspace, project hub, board card and room header, so every link has a reverse link.
- [ ] L3: board card anatomy (assignee avatar -> agent hub, project/company chips, room shortcut) and room header anatomy (bound project/company, member agent links).
- [ ] L4: command palette searches agents, projects, companies, rooms and board cards.
- [ ] Guardrail: every declared link kind resolves to a real view id or the bot route, and every emitted context parameter is declared by the target view.

### Phase 4 - Batched migration of the remaining views

> **Execution ruling 2026-12-09:** Phase 4 is skipped by the owner. All other phases proceed. The view-retention guardrail still runs so nothing disappears.
Order inside each batch: page shell -> shared states -> primitives -> visual cleanup -> tests.

- [ ] Batch A (Work): Projects, Board, Workflows, Runs, Run inspector, Files, Scheduled.
- [ ] Batch B (Knowledge): Memory, Skills, Forge.
- [ ] Batch C (Collaboration): Team Ops, Peers, External Phoenix, Channels.
- [ ] Batch D (Company): Company, War Room, Deliberation.
- [ ] Batch E (Platform): Dashboard, Vitals, System, Integration, Supervisor, Protocols, APEX, Intelligence, Execution modes, Harness Lab, Proactive, Utilities, Runtime config, Completion, Mods, Sentinel, Effects, Validation, Settings, Overview.
- [ ] Each view's task: wrap in the page pattern, replace local cards/states with primitives, remove raw palette and `window.confirm`, keep every read and every honesty state, add/extend its unit test, run typecheck.
- [ ] Exit: every view in the registry is migrated or explicitly deferred with a reason; retention test still green.

### Phase 5 - Responsive, motion, density

- [ ] Breakpoints: >=1280 three panes, 1024-1279 collapsible rail, 768-1023 sheets, <768 bottom bar + sheets.
- [ ] Apply motion tokens consistently; hover-only actions become visible on focus and touch.
- [ ] Add a density preference (comfortable/compact) and a reduced-motion audit.
- [ ] Exit: keyboard and touch walkthroughs of the five primary flows, with no focus traps.

### Phase 6 - Hardening and retirement

- [ ] Accessibility pass: axe checks on primary views, focus order, labels, contrast.
- [ ] Performance budget: route-level lazy loading retained, bundle size compared to the Phase 0 baseline, long lists virtualized.
- [ ] Design-system catalog route `/design-system` (outside the workspace) showing every primitive and pattern.
- [ ] Golden screenshots for the catalog and key empty states.
- [ ] After one release with `ui.shell_v2` on by default and no blocker: delete the classic adapters (not the views) and close the rollback window.
- [ ] Exit: all gates green, no open P0/P1 findings, the catalog documented.

## 4. Verification matrix

| Gate | Command | Applies |
|---|---|---|
| Types | `bun run typecheck` (from `frontend/`) | Every phase |
| Unit/source tests | `node --test tests/unit/*.test.mjs` | Every phase |
| E2E | `bun run test:e2e` | Phases 2-6 |
| Retention | `view-retention.test.mjs` | Every phase |
| Rust | `cargo check` / `cargo clippy -- -D warnings` | Only if Rust changes |
| DB | `powershell/tests/Run-IsolatedDbTests.ps1` | Only if schema/API changes |

### Screenshot verification loop (owner rule, 2026-12-09)

Every UI change is verified in the running app, not only by tests:

1. Open the changed route in the in-app browser (`http://localhost:5173`).
2. Wait for the page, capture a screenshot and the accessibility snapshot.
3. Read the console errors for that tab.
4. List the problems found (layout, hierarchy, truncation, contrast, unreachable control, console error).
5. Fix them, then re-open and re-screenshot the same route.
6. Keep the screenshot path and the before/after findings in the task report.

A UI task is not complete without this loop. Tests prove behavior; the screenshot proves the UI.

## 5. Rollback

- `ui.shell_v2` off restores today's shell immediately.
- Each view migration is one commit, so `git revert <sha>` restores that page alone.
- No schema or API change in Phases 0-5, so rollback carries no data risk.
- The classic adapters stay for one release after the default flips.

## 6. Risks

| Risk | Mitigation |
|---|---|
| Shell change makes a view unreachable | Registry-driven rail + retention test + classic strip |
| Migrated page loses an honesty state | Parity checklist per view; tests assert error/not-reported |
| ChatView regressions | Touch only the section render site; new components own their state |
| Token drift | One palette authority; raw-palette source test |
| Migration fatigue across 40 views | Batches by group; each view independently shippable |
| Bundle growth | New components lazy-loaded at the section boundary; budget check |
| Accessibility regressions | Keyboard walkthroughs + axe gate before default flip |

## 7. Sequencing

Phase 0 and 1 can run in parallel with the ongoing Bot Mode foundation. Phase 2 starts after the Bot Mode pilot is reviewed. Phase 3 finishes the pilot. Phase 4 is the long tail. Phases 5-6 close the loop.

# Phoenix UI Modernization - Design

> **Point-in-time document (2026-12-09).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


- **Date:** 2026-12-09
- **Status:** Approved in conversation; this file records the design.
- **Plan:** `docs/superpowers/plans/2026-12-09-phoenix-ui-design-system-modernization.md`

## Intent

Phoenix's UI is functionally honest but structurally inconsistent: ~40 views in one flat tab strip, each page inventing its own header, cards and async states, 10-11px body text, raw palette classes beside semantic tokens, clickable `div`s, and `window.confirm`. The goal is a professional, consistent, accessible interface with a shared design language - without deleting a view or changing behavior.

## Goals

- One design system: tokens -> primitives -> page patterns -> shell.
- One navigation hierarchy over the same view ids.
- One visual language (flat, calm, readable, dark-first).
- Accessibility and keyboard support as a contract, not a patch.
- Every change reversible; classic UI available until parity is proven.

## Non-goals

- No view, feature, route or workspace id removed or renamed.
- No backend, database or schema change in the UI-only phases.
- No change to agent behavior, permissions or API contracts.
- No big-bang rewrite of `ChatView`.

## Anti-goals

- A skin that leaves the old structure underneath.
- A second palette or a second component library beside the existing one.
- A "modern" look that loses an error state or a "not reported" state.

## Approaches

| | Approach | Outcome |
|---|---|---|
| A | Page-by-page restyle | Rejected: 40 one-offs, inconsistency returns |
| B | Design-system-first, pilot, then batches | **Chosen** |
| C | Full shell rewrite | Rejected: highest risk, blocks all work |

## Chosen design

### Layers

```
styles/globals.css        semantic tokens (single palette authority)
tailwind.config.cjs       token -> utility mapping
components/primitives/    Button, Badge, StatusDot, Tabs, Table, Dialog,
                          Sheet, Tooltip, CommandPalette, Empty/Error/Skeleton
components/patterns/      PageHeader, PageTabs, MasterDetail, SettingsCard,
                          AttentionList, DataTablePage, StateBoundary
components/shell/         AppRail, CommandPaletteHost
components/sections/*     existing views, migrated onto the patterns
lib/workspace-view.ts     the single view registry + group metadata
```

New primitives live in `components/primitives/`, not `components/ui/`, because `components/ui.tsx` owns the `@/components/ui` specifier.

### Navigation

Eight rail groups over all 43 current views, each view exactly once:

| Group | Views |
|---|---|
| Home | overview |
| Agents | chat, bots, agents, subagents, workforce |
| Work | projects, kanban, workflows, runs, run-inspector, files, scheduled, warroom, deliberation |
| Collaborate | messages, team, peers, external-alpha, channels |
| Knowledge | memory, skills, forge |
| Company | company, apex |
| Platform | dashboard, vitals, system, integration, supervisor, protocols, intelligence, execution-modes, harness-lab, proactive, utilities, runtime-config, completion, mods, sentinel, effects, reliability |
| Settings | settings |

Grouping is presentation only. `NavTabs` remains as the overflow strip so every id stays reachable. `?view=<id>` deep links are unchanged.

### Registry as the single source

`VIEW_REGISTRY` owns id, label, blurb, icon, category, group and rail order. Overview derives its cards from it; the rail derives its groups from it; the palette searches it. No second hand-written catalogue.

### Shell gate

`ui.shell_v2` (server preference, default off) switches the rail and palette on. Off renders today's shell. The preference payload is `{ enabled: boolean }`; a failed read is treated as off and the failure is published through the existing preference-failure event.

### Cross-entity linking

`EntityRef = { kind: "agent" | "project" | "company" | "board" | "room"; id; label? }` resolves through the canonical URL builders. Context parameters are emitted only when the target view declares them in `WORKSPACE_VIEW_PARAMS`. `RelatedPanel` renders grouped, counted links so every relationship has a reverse link. Agent handles are canonical identity; display names are presentation.

### Screenshot verification

Every UI change is opened in the running app, screenshotted, inspected for console errors and accessibility structure, fixed, and re-screenshotted. Tests prove behavior; the screenshot proves the UI.

## Constraints

Follow `AGENTS.md`: external SurrealDB only; plugin-only backend features; append-only migrations; one source of truth; no lint suppression, unsafe shortcuts, `unwrap`/`expect`/`panic` in production; no test weakening; strict Rust and frontend gates.

## Rollout

`ui.shell_v2` off by default for one release, then on. Per-view migrations are one commit each, revertible. Classic adapters stay one release after the default flips.

## Success criteria

- `view-retention` stays green through every phase.
- No migrated page loses an error or "not reported" state.
- Keyboard and screen-reader walkthroughs pass on the primary flows.
- Frontend typecheck and unit tests pass with evidence.
- The design-system catalog documents every primitive.

## Open decisions

- The exact `ui.shell_v2` writer when a Settings control is added.
- When to flip the default to on.
- The long-tail Phase 4 migration is deferred by the owner; batches can be promoted later.

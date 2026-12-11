# Companies Command Center - Design & Plan

- **Date:** 2026-12-10
- **Status:** Approved in conversation ("full detailed plan and implement it").
- **Scope:** `frontend/src/components/sections/CompanySection.tsx` redesign into a company command center, reusing every existing read/action.

## Intent

Companies today are a dense workspace with the charter, workforce, projects, board, messages, org chart, budget and loop all competing in one long surface. The redesign makes the company a navigable hub while keeping every capability.

## Principles

- One company at a time: master list -> company hub.
- A stable tab contract: Overview · Workforce · Projects · Board · Messages · Settings.
- Every read/action retained; per-card honest states (skeleton / reason + Retry / empty).
- No raw JSON: labelled rows or disclosures.
- Semantic `agent-*` tokens, 12px floor, one h1, responsive, keyboard accessible.

## Layout

```
Companies                                          New company  Refresh
Summary: Companies · Active employees · Projects · Board tasks (or not reported)
┌ Companies 320 ┬ Company hub ────────────────────────────────┐
│ search         │ Northwind  charter · 12 people · $4.2k    │
│ filters        │ [Overview][Workforce][Projects][Board]     │
│ ● Northwind    │ [Messages][Settings]                       │
│ ● Acme         │ Overview: charter card · org chart tree ·  │
│                │ metrics · recent events                    │
└────────────────┴────────────────────────────────────────────┘
```

## Tabs

- **Overview** - charter, mission, org chart as a readable tree, headline metrics, recent events.
- **Workforce** - employees by unit/department with agent links and status; hire/assign from available bots; unassigned count.
- **Projects** - the company's projects with links to each project hub, board and room.
- **Board** - the company board filtered to this company/project.
- **Messages** - the company's group rooms and DM shortcuts.
- **Settings** - charter/config editing, budget, the perpetual loop, archive/danger zone.

## Retention checklist

Every current read and action in `CompanySection.tsx` (companies list, charter, workforces, employments, org chart, projects, kanban, messages, budget, loop, hire, edit, archive, refresh, workspace navigation requests) must still be reachable. The test pins them.

## Phases

1. **C0 Inventory + shell:** read every block; PageHeader, summary strip, master-detail, tab contract; move panels into `frontend/src/components/companies/`.
2. **C1 Overview + Workforce** on the shared patterns.
3. **C2 Projects + Board + Messages** with real deep links.
4. **C3 Settings + danger zone** with ConfirmDialog.
5. **C4 States, a11y, responsive, screenshot pass.**

Each phase is one revertible commit with tests; no backend change.

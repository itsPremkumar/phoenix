# Chat Page Redesign - Design

> **Point-in-time document (2026-12-10).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


- **Date:** 2026-12-10
- **Status:** Approved in conversation; this records it.
- **Plan:** `docs/superpowers/plans/2026-12-10-chat-page-redesign.md`

## Intent

The chat page is Phoenix's most important surface, but a new conversation already shows a control panel: a 10-option subagent dropdown, a permanent "Send as swarm" button, four voice buttons, APEX autopilot, workspace toggles, and two competing sidebars. The redesign makes the composer quiet by default, gives the modes one home, and splits the 3,800-line `ChatView` into focused modules.

## Goals

- Core composer by default: message, attach, mic, send.
- One mode authority: a chip opening a grouped modes sheet (Answer / Delegate / Multi-agent / Swarm).
- Swarm is a mode of sending, with a preflight, never a permanent button.
- One inspector on the right instead of two asides.
- One role per navigation layer: rail (product areas), roster (agents/chats), header (identity/actions).
- No feature removed; every mode and panel stays reachable.
- Split `ChatView` into modules with move-only commits.

## Non-goals

- No backend change. Modes, swarm, voice and APEX already exist.
- No new agent features.
- No visual rebrand; this uses the existing tokens.

## Anti-goals

- Hiding a feature so well it becomes unreachable.
- A "simple" composer that loses the advanced modes.
- A refactor that changes behavior in the same commit as a move.

## Approaches

| | Approach | Outcome |
|---|---|---|
| A | Restyle the composer only | Rejected: the swarm/mode logic and monolith stay |
| B | Extract the mode catalog, simplify the composer, split the shell, then consolidate the inspector | **Chosen** |
| C | Full chat rewrite | Rejected: highest risk on the most important surface |

## The design

### Default composer

`[Mode: Off] [Model]` chips above one row: message box, attach, mic, send. Everything else one level down.

### Modes sheet

Groups and entries, each with a one-line description:

- **Answer:** Off.
- **Delegate:** Auto, Quick, Research, General, Deep research.
- **Multi-agent run:** Arena, Dynamic workflow, Council, Staged deliberation, Orchestration mode.
- **Swarm:** toggle, mode (auto by default), concurrency (4 by default).

The exact labels and wire values are extracted from today's UI in C0 and are the catalog's authority.

### Swarm

Choosing Swarm turns the chip into `Swarm · <mode> · <n>`, shows a preflight line above the composer (what runs, how many agents, cost hint), and the send button becomes "Send as swarm". After dispatch a docked run card replaces the idle board.

### Layout

Rail (product areas) | roster sidebar (agents/chats) | chat (header, transcript, composer) | inspector (Conversation, Files, Tasks, Knowledge, Agent).

### Responsive

>=1280: four columns. 1024-1279: inspector collapses to a tabbed drawer. 768-1023: roster is a sheet. <768: one column with bottom navigation.

## Constraints

`AGENTS.md` rules apply: no feature deletion, no test weakening, no lint suppression, no `as any`, no raw palette, no `text-[10px]`, external SurrealDB only (untouched here).

## Success criteria

- A mode-retention test proves every current mode id is reachable.
- Existing chat/composer/swarm suites stay green.
- Screenshot verification at 1440, 1024, 768 and 390 widths per phase.
- `ChatView` under 600 lines at the end, with focused modules.

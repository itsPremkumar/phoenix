# Phoenix — Advanced AI-Agent Use-Case Plan (Kanban · Messages · Projects · Company)

Goal: make the five surfaces feel purpose-built for AI agents, not a human
suite with bots bolted on. Every feature rides the existing canonical stores
and seams (`phoenix_project`, `task`, `agent_message`, `phoenix_company_*`,
`phoenix-unified-exec`, the file-intents audit layer, and the
`[security] workspace_roots` policy) — no second store, no approval bypass.

---

## Tier 1 — Local Workspace Binding (the flagship; your folder-selection ask)

### Why it matters
A project is only useful to an agent when the agent knows **where its files
live**. Projects already carry a `folder` field — this tier makes it real,
secure, and central to every surface.

### W1 — Server-backed folder picker (ProjectsSection + Company workspace)
- `GET /api/workspace/fs/list?path=…` — lists directories ONE LEVEL at a time,
  **refusing anything outside the configured `[security] workspace_roots`**
  (the same policy `[tools]`/`process_sandbox` already enforces).
- `POST /api/workspace/fs/validate` — checks a chosen folder: exists, inside an
  allowed root, readable; returns its writability verdict.
- The project create/edit modal gets a **Browse…** control (folder tree) +
  a free-text path field that is validated on save. `company_id`, `folder`
  persist exactly as today — no schema change.
- Company workspace's project creation gains the same picker.

### W2 — Agent tools rooted at the project folder
- The fs tools (`fs_read`, `fs_write`) and `phoenix-unified-exec` shell
  sessions, when invoked with a project context, **cwd/rool to the project's
  folder** and cannot escape it (sandbox + workspace_roots enforcement, same
  approval path as every other write).
- New tool `project_files_manage` (plugin-owned, project seam): `list`,
  `read`, `write`, `move`, `mkdir` scoped to the bound folder — so the agent
  says "put the report in project X" and the file lands in the project's real
  folder with an audit intent record.

### W3 — Folder-aware surfaces
- Project pages show the bound folder + a **Files** tab (list/create/rename,
  served by the same scoped route).
- Kanban cards can reference files by relative path; the card editor's
  evidence field gains a file picker bound to the project folder.
- Messages: forwarding a file into a project room offers "attach to project".
- Every file the agent writes records a **file-intent** row (the audit layer
  already exists) — the project Files tab shows who wrote what, when.

### W4 — Desktop native picker (optional polish)
- The Tauri shell can open the OS folder dialog and hand the absolute path to
  the same validate route; the web UI keeps the server-backed tree.

---

## Tier 2 — Kanban as an agent operations controller

| # | Feature | Seam |
|---|---------|------|
| K1 | **Event-driven automations v2** — on move/assign/deadline → run an agent, post to a room, or notify the operator; per-board rules with approval gates for risky actions | workspace automation rules + scheduler |
| K2 | **Card ↔ room threading** — every card gets a linked room thread; moves/comments post there; the card shows the conversation | group links (exists) |
| K3 | **Evidence auto-collection** — when an agent finishes a run on a card, diff/summary/artifact paths attach to the card automatically | run journal + card evidence |
| K4 | **Workload balancer** — auto-assign new cards to the capable bot with the least load (capacity + capability match) | `best_match` + BOT_CAPACITY (exist) |
| K5 | **Subtask trees with rollup** — child cards roll progress/time up to the parent; the parent can't finish while children are open | dependencies (exists) |
| K6 | **SLA + ageing automation** — cards past SLA escalate to a room + flag the owner | scheduler + escalation |
| K7 | **Recurring cards** — cron → card (daily standup prep, weekly review) | scheduler |

## Tier 3 — Messaging as the agent's nervous system

| # | Feature | Seam |
|---|---------|------|
| N1 | **Message → card conversion** — select text/kind → "make this a kanban card" with the message as evidence | kanban API (exists) |
| N2 | **Event subscriptions per room** — card moved / run finished / company tick → auto-post a structured note | live hub + proactive scheduler |
| N3 | **Scheduled messages** — bots post digests on cron (already half-built in proactive) | scheduler |
| N4 | **Read-aware agents** — agents query "who read this" to decide follow-ups | per-message readers (exists) |
| N5 | **Pin → artifact** — pinning a message with a file/decision creates a project/company artifact link | group links + deliverables |
| N6 | **Escalation chains** — no response in N minutes → escalate to operator/lead with a summary | policies + scheduler |

## Tier 4 — Projects as agent workspaces

| # | Feature | Seam |
|---|---------|------|
| P1 | **Milestone automation** — milestones trigger board columns/rooms/goals on completion | decisions + scheduler |
| P2 | **Project health score** — computed from flow metrics + run latency + room activity; agent posts a weekly review | metrics history (built) |
| P3 | **Template projects** — one click: folder + board + rooms + crew + company link | all seams exist |
| P4 | **Multi-project swarms** — one goal spans projects; the orchestrator already exists | orchestrator plugin |
| P5 | **Deliverables pipeline** — finished cards become versioned deliverables in the project folder | phoenix-deliverables plugin |

## Tier 5 — Company as the agent organization

| # | Feature | Seam |
|---|---------|------|
| C1 | **Org chart editing UI** — drag departments/roles, hire/fire with charter guardrails | company OS docs (exist) |
| C2 | **Per-team budget guardrails** — cost ceilings per department; the loop refuses spends beyond them | charter budgets + approval flow |
| C3 | **Company event feed** — one durable feed of ticks, decisions, hires, escalations | company tick ledger (exists) |
| C4 | **Department auto-provisioning** — creating a department provisions its board + rooms + roster | workspace provision (exists) |
| C5 | **KPI dashboards** — throughput/latency/cost per department, charted from metrics history | metrics history (built) |

---

## Recommended build order

1. **W1–W4 (Local Workspace Binding)** — the highest-leverage tier; it makes
   every other feature file-aware and is what unlocks real agent work products.
2. **K1, K2, K4** — the board becomes a controller, not a tracker.
3. **N1, N2, N5** — messages become actions.
4. P1/P3 → C4/C5 — org-level polish once the per-team seams are hot.

## Architecture guardrails (unchanged)

- One canonical store per concern; new kv payloads get `#[serde(default)]`.
- All folder access flows through `workspace_roots` + sandbox + approvals —
  the folder picker can never grant authority the policy does not allow.
- File writes record file-intents (audit) — agent writes are always attributable.
- Live delivery stays delivery; durable history stays in the tables.

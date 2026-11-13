# Kanban, projects and messages: one owner each

The bot was consolidated. The same three concerns are next, and they are worse:
the bot had **two** vocabularies and a second store. These have **four**, **four**
and **three**.

Everything here is measured, not asserted. The gates now watch all three
concerns, so the duplication is visible and cannot grow while the work proceeds.

---

## Status

| Concern | Store | State |
| --- | --- | --- |
| kanban board | the `task` table (`board_id` is a scope: `default`, `project:{id}`, `company:{id}`) | **done** — the blob migrates once; `CardStatus` is the column view, `TaskState` is the state machine |
| projects | the `phoenix_project` table via `ProjectRepository`; crew/decisions/events/locks are domain rows | **done** — the blob migrates once; a project carries `company_id` and `folder` |
| messages | the `agent_message` table; a room is a `phoenix_group` row and its transcript is addressed by `group_id` | **done** — the group graph's documents and the plugin's blobs migrate once; `phoenix-groupchat` registers its own tool |
| bots | every bot's toolsets include `kanban`, `projects`, `messages`, `collaboration` | **done** — the three plugins' tool categories match |
| the company workspace | syncs `state.projects`, `state.boards` (`company:{id}`), and `state.rooms` with `phoenix_project`, `task`, and `phoenix_group`/`agent_message` | **done** — `CompanyWorkspace` syncs bidirectionally with all three canonical stores when attached |
| the parity board | `/api/company/kanban/*` reads real `task` rows already | **next** — fold its column vocabulary into `CardStatus` |

The workspace is the last owner of a second copy of each concern. Until it
reads the tables, the collapse is not complete.

---

## What the survey says, measured

### Kanban — four card stores, three status vocabularies

| # | Store | Card type | Where it lives | Owner |
| --- | --- | --- | --- | --- |
| 1 | the plugin's "service" board | `phoenix_kanban::KanbanCard` | **one JSON blob** in `kv`, key `plugin.kanban.cards.v1` | `phoenix-kanban` |
| 2 | the plugin's "agent tool" board | `phoenix_storage_surrealdb::TaskRow` | the **`task` table** | `phoenix-kanban` (`src/kanban.rs`) |
| 3 | the company board | `phoenix_kanban::KanbanBoard` | one JSON blob per company, `company.workspace:{id}` | `phoenix-company-workspace` |
| 4 | the parity company board | raw `serde_json::Value` | `capability_doc`, collection `company_board` | `phoenix-api` |

**The plugin has two implementations of its own concern.** `src/kanban.rs` (13
agent tools over the `task` table) and `src/services/kanban_service.rs` +
`src/storage/surrealdb.rs` (a card board over a JSON blob) share the plugin id
`phoenix.kanban` and nothing else.

**`board_id` is not a storage dimension.** `get_board`, `list_cards` and
`save_card` all ignore it — every card on every board lives in one flat list.
And the blob has **no owner scope**, so two operators on one machine share one
card list.

**Three status vocabularies:**

| | Values | Where |
| --- | --- | --- |
| `phoenix_kanban::CardStatus` | 9: backlog, todo, ready, in_progress, blocked, review, testing, approval, done | the plugin's card type |
| `phoenix_core::TaskState` | 11: pending, ready, running, waiting_dependency, retrying, verifying, completed, failed, cancelled, skipped, blocked | the `task` table |
| the parity board's columns | 4: backlog, in_progress, review, done | `phoenix-api` |

**There is no translation anywhere.** The parity board folds `ready|todo` into
`backlog` inline, which is a different answer from `CardStatus::parse`.

**The `task` table is strictly richer** than the card blob: owner-scoped,
indexed, with `task_dep`, `task_comment`, `task_attachment` and `task_event`
tables behind it. The card blob has its dependencies, comments, attachments and
history as arrays *inside one JSON value*.

### Projects — four types, three goal types

| Type | Crate | Where it lives |
| --- | --- | --- |
| `phoenix_projects::domain::Project` | the plugin | JSON blob in `kv` (`plugin.projects.*.v1`) |
| `ProjectRow` | the storage | the **`phoenix_project`** table, with decisions, locks, handoffs, conflicts, checkpoints, crew, presence, events, evidence, approvals, claims, goals, trajectories |
| `Project` | the company workspace | its own JSON snapshot |
| `Project` (second one) | `phoenix-company` | a separate company model, unrelated |

**Three goal types**: `goal` (the work goal — plan, budget, tasks),
`phoenix_project_goal` (a goal nested in a project), `GroupGoalRow` (a goal
nested in a group).

**A dead, fully typed project table.** The SCHEMAFULL `project` table and its
ten satellites are defined in the schema and have **zero readers and zero
writers**. The live one is `phoenix_project`.

**No scope anywhere.** No `project`, `goal` or `board` row carries a
`company_id` or a `board_id`. The company↔project link lives in
`CompanyDoc.projects: Vec<ProjectLink>` as a **plain string** with no
foreign key. A project's board is an **in-memory card filter** over one board
per company.

### Messages — three stores, six unread counters

| Store | Shape | Owner |
| --- | --- | --- |
| `agent_message` table | typed columns, owner-scoped, `from_bot`/`to_bot` are record links | `AgentMessageRepository` |
| `phoenix_group_document` table | JSON payload, `domain='message'`, **no `owner_id`** | `GroupGraphRepository` |
| `plugin.messages.*` kv blobs | the plugin's own rooms, messages, dms and activity | `phoenix-messages` |
| `company.workspace:*` kv snapshot | the company's rooms and messages | `phoenix-company-workspace` |

**Six unread counters over four stores**, and **five** read/ack vocabularies:
`agent_message.status` (`unread`/`read`/`acked`), the group's `status` *plus* a
separate `domain='read'` document per (message, bot), the messages plugin's
`ChatMessage.read` flag (stored, never queried), `thread_agent_message.status`,
and `ops_notification.state`.

**The company workspace writes nothing durable.** It has no reference to the
`agent_message` or `phoenix_group` tables at all — its rooms live only in its
snapshot. The host bridges a company announcement into the group store by hand
(`routes/enterprise/companies.rs:3182`).

**The a2a crate is not a2a.** `phoenix-a2a` is an ACP (Agent Client Protocol)
implementation — how an editor talks to an agent — and `phoenix-acp` is a second
one. The real agent-to-agent path (`POST /api/protocols/a2a/delegate`,
`POST /api/bots/{id}/dm`) writes through `AgentMessageRepository`, and the
superagent's `A2aMessageBus` is in-memory only.

---

## The rule

> A card is a card. A project is a project. A conversation is a conversation.
> Each has one type, one vocabulary, one store, and one owner — and a scope
> instead of a second copy.

The direction of the edges, like the bot's:

```
phoenix-core          the vocabulary: TaskState, BotState, GoalState
      ▲   ▲
      │   └── phoenix-agent      executes a plan; asks the owner for the rest
phoenix-kanban ────────┐
phoenix-projects ──────┼── one store each, in phoenix-storage-surrealdb
phoenix-messages ─────┘
      ▲
      └── phoenix-bot       a bot uses the board, the project and the room
          phoenix-company-workspace   a company's board, projects and rooms
                                    are THE kanban's, THE projects', THE messages'
```

---

## Part 1 — Kanban: one card, one vocabulary, one store

### 1.1 One card row

The `task` table wins. It is owner-scoped, indexed, and already carries the
dependencies, comments, attachments and history that the card blob keeps as
arrays. `KanbanCard` becomes a **view** over a task row plus the board-planning
facts — the same shape `BotProfile` took over `BotRow`.

The blob is migrated: every card in `plugin.kanban.cards.v1` becomes a task row
on the default board, once, at startup.

### 1.2 One vocabulary

`phoenix_core::TaskState` is the state machine — it already has the legal
transitions and the terminal set. `CardStatus` stops being a second state
machine and becomes **the column a card is shown in**: a view that folds the
eleven states onto the board's columns. A card in `verifying` shows in
`review`; a card in `running` shows in `in_progress`; a card in `pending` shows
in `todo`.

The `task` table gains the fields the card needs and the task does not:
`board_id`, `project_id`, `company_id`, `priority` (already there), `blocked_reason`,
`evidence`, `deadline`.

### 1.3 One board, and it is a scope

A board is a **scope key**, not a row:

| Scope | Board id |
| --- | --- |
| the operator's own work | `default` |
| a project's board | `project:{project_id}` |
| a company's board | `company:{company_id}` |

`board_id` becomes a column on the task, so a board is a query, not an
in-memory filter over one flat list.

### 1.4 The company workspace stops keeping a board

The workspace's `state.boards` goes. It asks `phoenix-kanban` for the board
whose scope is `company:{company_id}`, the way it now asks `phoenix-bot` for a
profile. Its seeded cards become cards on that board.

### 1.5 The parity board goes

`/api/company/kanban/*` folds `ready|todo` into `backlog` and keeps a fourth
copy. It reads the same board the rest of the product reads.

---

## Part 2 — Projects: one project, one scope

### 2.1 One project row

The `phoenix_project` table wins — it is typed, indexed, owner-scoped, and
has its decisions, locks, handoffs, evidence, approvals and crew behind it.
The `phoenix-projects` plugin's blob becomes a view over it, the way the card
blob became a view over the task row.

The dead SCHEMAFULL `project` table and its ten satellites are removed: they
have no readers and no writers, and the tables that do the work are already
there.

### 2.2 One goal

`goal` is the work goal: plan, budget, tasks. The project-nested goal
(`phoenix_project_goal`) and the group-nested goal (`GroupGoalRow`) are
**different things** — a milestone inside a project, and an objective inside a
group — so they keep their names and say what they are. The *plan* vocabulary
(`phoenix_core::GoalState`) is one.

### 2.3 One membership

Three membership mechanisms exist: the plugin's `ProjectMember` (a blob, keyed
by bot handle), the storage's `phoenix_project_crew` (typed, the real one),
and the workspace's `lead_bot` (one accountable agent). The crew table wins.
The plugin's membership becomes a view over it. The workspace's `lead_bot`
becomes the crew's `lead` role — the one-lead rule the storage already has.

### 2.4 One scope

`ProjectRow` and `GroupRow` gain `company_id`, and a project row gains
`board_id`. The company↔project link stops being a plain string in
`CompanyDoc.projects` and becomes a real relation, so "which projects does this
company have" is a query and not a scan of every project (which is what
`GET /api/bots/{name}/projects` does today).

---

## Part 3 — Messages: one conversation, one store

### 3.1 One message store

`phoenix-messages` owns the conversation vocabulary: `ChatMessage`, `GroupRoom`,
`DmThread`, `RoomMode`. The plugin's `plugin.messages.*` blobs and the
workspace's snapshot rooms become views over the tables.

### 3.2 One table for messages

Agent-to-agent (`agent_message`) and group rooms
(`phoenix_group_document`, domain `message`) are the same thing with different
addresses. The `agent_message` table wins — it is typed and owner-scoped, and
the group table's rows have no `owner_id` at all.

A room becomes a **group** (the `phoenix_group` table, which already has
`project_id` and a policy), and a room's messages become `agent_message` rows
with the room as the recipient.

The bot-to-bot DM, the group message, the swarm blackboard and the A2A
delegation all become rows in one table, addressed differently. A DM is a
message to a bot; a group message is a message to a room; a swarm message is a
message to a swarm.

### 3.3 One unread counter

One place counts unread, over one store, for every kind of conversation. The
group table's read receipts (`domain='read'` documents) and the messages
plugin's `ChatMessage.read` flag both go; the `agent_message.status` column
carries it.

### 3.4 The a2a surface is named for what it is

`phoenix-a2a` is an ACP implementation, and `phoenix-acp` is a second one.
They are merged or one is retired. The agent-to-agent *messaging* path — which
already writes through `AgentMessageRepository` — is the one that matters, and
the crate is renamed to say what it is.

### 3.5 The group chat plugin registers what it owns

`phoenix-groupchat` registers no route, no tool and no service; the host
registers its tool under a *different* plugin id (`phoenix.agents.group_chat`
against the plugin's own `phoenix.groupchat`). It either registers its own
surface or it is a tool that the messages plugin owns.

---

## Part 4 — The scopes: a project board and a company board

The user asked for a board that works at project level and at company level.
That is one board with a scope, not two boards:

```
board:default            the operator's own work
board:project:alpha       a project's board
board:company:northwind   a company's board
```

A project *has* a board; a company *has* a board; both are the same kanban.
Creating a project creates its board. Creating a company creates its board.
Moving a card between them is moving it between scopes.

---

## Part 5 — A bot gets what it creates

A bot that creates a card, a project or a room gets the capability to use it —
because there is one implementation and the bot asks it.

Today a bot creates a project through the workspace's own store and a card
through the kanban plugin's blob, and the two never meet. After the collapse
there is one project store and one card store, so a bot's project is the
project, and its board is the board.

The bot crate's `BotSpecialization` gains the scopes: a bot's toolsets name the
boards it may work, and its skills name the rooms it may speak in.

---

## Part 6 — The gates

| Gate | What it forbids | |
| --- | --- | --- |
| G7 | a concern gaining a second owner | extended: the kanban, project and message concerns now |
| G13 | a second crate declaring a bot name | |
| **G18** | **a second store for a concern** | **new** |
| **G19** | **a second vocabulary for a concern** | **new** |

**G18** — one store per concern. The gate reads the schema and counts the
tables a concern's data lives in: `task` for kanban, `phoenix_project` for
projects, `agent_message` for messages. A second table for the same concern
fails the gate.

**G19** — one vocabulary per concern. The gate counts the enums that name a
concern's states: `CardStatus` and `TaskState` are one vocabulary, not two.
`BotState` and `BotStatus` are one vocabulary. A second enum for the same
states fails the gate.

---

## The order

| Step | Why here |
| --- | --- |
| 1 the vocabulary | every later step compiles against one set of names |
| 2 the store | the views need one store to read |
| 3 the scopes | a board is a scope; the scopes need the store |
| 4 the workspace and the parity surface | they stop keeping copies |
| 5 the bot's access | it needs the scopes to exist |
| 6 the gates | they keep the collapse from coming back |

---

## What this does not do

* It does not delete a feature. The company board, the parity board, the
  plugin's board and the operator's board all survive — as four **scopes** of
  one board.
* It does not merge crates that share a name but not a concern. A *task* is a
  unit of executable work; a *project* is a tenancy unit; a *goal* is a plan.
  They stay distinct, with distinct names.
* It does not change what a bot may do. The scopes say where a bot's work
  lives; the host's policy still says what it may do.
* It does not touch the 45 parked crates. They keep their code and their
  reasons.

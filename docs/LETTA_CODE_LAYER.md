# The Letta Code layer

Phoenix is a Rust-first rebuild of Alpha that grew a stateful agent of its own:
memory with a taxonomy, skills, hooks, permissions, automations, swarms, a
knowledge graph and a self-evolution subsystem. The **Letta Code layer** is the
part that gives the agent a memory it *owns* rather than a memory it merely has.

The reference is [Letta Code](https://github.com/letta-ai/letta-code), the
open-source harness from the creators of MemGPT and sleep-time compute. The
reference implementation is TypeScript; this is a native Rust port of the ideas,
backed by SurrealDB rather than by a hosted API.

The reference checkout lives in `letta-reference/` and is not part of the build.

---

## What the layer is

| Module | What it does |
|---|---|
| `crates/compat/utilities/phoenix-letta/src/blocks.rs` | **Memory blocks** — named, bounded, versioned pieces of the agent's standing context. |
| `crates/compat/utilities/phoenix-letta/src/memfs.rs` | **MemFS** — the memory filesystem: blocks projected to Markdown, an index, a hierarchy, and the constraints that keep the context finite. |
| `crates/compat/utilities/phoenix-letta/src/git.rs` | **The memory repository** — a git repository behind the filesystem, so memory has a history and a diff. |
| `crates/compat/utilities/phoenix-letta/src/subagents.rs` | **Subagents** — seven built-in kinds and file-defined custom ones. |
| `crates/compat/utilities/phoenix-letta/src/commands.rs` | **Custom commands** — Markdown files that become prompts. |
| `crates/compat/utilities/phoenix-letta/src/search.rs` | **Message search** — full-text, vector and hybrid search over the transcript. |
| `crates/compat/utilities/phoenix-letta/src/dreaming.rs` | **Dreaming** — the background consolidation pass, with proposals. |
| `crates/compat/utilities/phoenix-letta/src/mods.rs` | **Mods** — the harness's extension points, with granted capabilities. |
| `crates/compat/utilities/phoenix-letta/src/frontmatter.rs` | The header format the memory files and the subagent files share. |
| `crates/compat/utilities/phoenix-letta/src/glob.rs` | The repo-relative glob the read-only rules and the per-file limits use. |

---

## Memory blocks

A memory block is a labelled piece of text the agent carries with it. The name
comes from the research it descends from: the model's context is a *window*, and a
block is a slot inside that window with a fixed size.

A block carries three things:

| Field | What it is |
|---|---|
| `label` | The name it is addressed by. `persona`, `human`, `project` — the name *is* the API. |
| `value` | The text. |
| `description` | What the block is for, in one line. This is what the agent reads when it decides what to write where. |

And two protections:

* **A limit.** A block with a limit of 4 000 characters holds at most 4 000
  characters. A write that would exceed the limit is refused, and the refusal says
  by how much. A block with no limit is unbounded, which is a real state.
* **Read-only.** A read-only block belongs to the operator. The agent may read it
  and the agent may *not* write it, however the write is phrased.

The actor is a type, not a boolean:

```rust
pub enum Actor { Agent, Operator }
```

A caller cannot accidentally pass "true" and mean "the agent". An operator may
write a read-only block, because that is how the operator changes the rules.

Every accepted write leaves a revision behind. A block written five times can be
read at version three. The history is append-only: a revision is never edited and
never deleted, so the record of what the agent believed survives the agent's own
memory of it.

Writes also carry an **optimistic version check**. A caller that names a version
gets the write only if the block is still at that version, which is what stops two
writers from overwriting each other.

## MemFS

MemFS is the other half of the memory system: a **filesystem** the agent reads and
writes with ordinary file tools, where a memory is a Markdown file with a name and
a description, and where the shape of the memory is something the agent can see
and rearrange.

```text
$MEMORY_DIR/
├── MEMORY.md              the index: what is in here and where
├── persona.md             a block: who I am
├── human.md               a block: who I work for
├── reference/
│   ├── MEMORY.md          the index for this directory
│   └── project-notes.md   a memory that is not always in context
└── skills/
    └── my-skill/SKILL.md  a skill, versioned with the memory
```

Three rules give the layout its meaning:

* **Files at the root are in context.** They are loaded into the system prompt on
  every turn, so they are deliberately small.
* **A directory with its own `MEMORY.md` is out of context.** Deeper material is
  reachable but not resident, and the cost is paid only when it is read.
* **The root `MEMORY.md` is the signpost.** It lists the root files and the
  directories, so the agent finds the thing it needs by name. The name of a
  directory is part of the interface.

The projection round-trips: `project` turns blocks into files, `parse` turns
files back into blocks, and the round trip is the contract — what the agent edits
on disk is what the agent's standing context says.

### The constraints

A memory filesystem is a context window, and a context window is finite.

| Constraint | Default | What it bounds |
|---|---|---|
| `max_depth` | 2 | How deep a memory file may sit. |
| `max_file_characters` | 20 000 | How much one file may hold. |
| `max_core_memory_characters` | 65 536 | How much the always-resident memory may hold together. |
| `read_only_files` | — | The paths the agent may not change. |
| `file_character_limits` | — | Per-glob overrides of the file limit. |

The read-only rule is enforced against the **previous** tree, not the proposed
one. A rule that only looked at the new content could be satisfied by a change
that removed the protection.

### The header

```markdown
---
name: persona
description: Who I am, what I value, and how I approach working with people.
---
I am a Phoenix agent. I remember durable preferences and improve with use.
```

The v2 header has exactly two keys, `name` and `description`, and both are
required. The older format also carried `read_only` and `limit`, and in that
format those are **protected**: the agent may not set them, change them, or
remove them. They are the operator's settings, not the agent's, and a field an
agent can raise its own limit through is not a limit.

The parser is deliberately not a YAML parser. The header is a flat list of
`key: value` lines, and a value whose *meaning* depends on how it was written
would then mean two different things to two readers.

### The repository

MemFS is backed by a git repository, so memory has a history:

* a **diff** is the unit of review — "what changed in the memory?" is a question
  git answers exactly;
* a **worktree** is the unit of isolation, which is what the dreaming pass needs;
* it is a repository the operator already knows.

Nothing is forced. There is no `--force`, no `--amend` and no reset: a history
that can be rewritten is not a history.

## Subagents

A subagent is a separate context that does a job and reports back. The point is
not parallelism alone — it is that the parent's context stays clean.

| Kind | What it is for | Access |
|---|---|---|
| `fork` | The parent conversation, forked, with everything it had. | read/write |
| `general-purpose` | The full implementation: research, plan, change. | read/write |
| `history-analyzer` | Migrate a conversation history into memory. | read/write |
| `init` | Seed an agent's memory from the project it is in. | read/write |
| `memory` | Reorganise memory blocks into a cleaner hierarchy. | read/write |
| `recall` | Search the conversation history for a past discussion. | **read-only** |
| `reflection` | The background sleep-time consolidation pass. | read/write |

Only `recall` is read-only, because its whole job is to *read* the history; a
subagent that can write while it is reading can corrupt the thing it is reading.

A custom subagent is a Markdown file with a header:

```markdown
---
name: security-reviewer
description: Reviews code for security vulnerabilities and suggests fixes
tools: fs_read, fs_list_dir, fs_grep
model: fast
memoryBlocks: human, persona
skills: security-review
---
You are a security code reviewer.
```

The body is the subagent's system prompt. The header says who it is, what it may
touch and what it may read. A file that does not name itself, or that uses a name
that is not lowercase-and-hyphens, is refused.

Precedence is `built-in < global (~/.phoenix/agents) < project (.phoenix/agents)`.

## Custom commands

A command is a Markdown file that becomes a prompt:

```text
.commands/review.md
---
description: Review the changes in the current branch
argument-hint: "[focus area]"
---
Review all uncommitted changes, focusing on $ARGUMENTS.
The branch is !`git branch --show-current`.
See @src/parser.rs for the part I am unsure about.
```

| Written | Becomes |
|---|---|
| `$ARGUMENTS` | Every argument, joined by spaces. |
| `$1`, `$2`, … | One argument each, by position. |
| `` !`command` `` | The output of the shell command. |
| `@path` | The contents of the file. |

A `$1` that was not given an argument is **left visible** rather than replaced
with nothing, because a command that says "fix issue #$1" with an empty slot is
worse than one that visibly says "#$1".

The shell is a decision, not a convenience. The expansion does not run the shell
itself: it asks a `ShellRunner`, and the host supplies one that carries the
operator's own policy — the same allowlist, the same path jail, the same approval
rules. A host that supplies no runner refuses every substitution, and the command
still works with the parts that need no shell. The same is true of file
references, which go through a `FileReader` that is jailed to a root.

Precedence is `user (~/.phoenix/commands) < project (.commands)`.

## Message search

Phoenix already searches the agent's *memory*. This searches the *transcript*:
every message an agent ever sent or received, across every thread and every agent.

| Mode | What it uses | What it finds |
|---|---|---|
| `lexical` | A full-text index with BM25. | The exact identifier, the exact error message, the exact name. |
| `vector` | An HNSW index over the embedding. | The same thing said in different words. |
| `hybrid` | Both, fused by reciprocal rank fusion. | Everything, ranked. |

The fusion happens **inside the database**, with `search::rrf()`, so only the fused
result crosses the wire — the same algorithm and the same constant (`60`) the
memory store uses. Two searches that rank differently for no reason are worse than
one search that is slightly worse.

The index is derived: it can be rebuilt from the messages, and the embedding can
be replaced without touching a message.

## Dreaming

Phoenix's memory already *consolidates* — it expires what is stale, merges what is
duplicated and promotes what has been reinforced. Dreaming is the pass that
**reflects**: it reads the recent conversations and decides what they mean.

| Trigger | When |
|---|---|
| `steps` | After a number of completed assistant steps. The counter is per conversation. |
| `compaction` | When the context is compacted. |
| `scheduled` | On a timer, through the automation scheduler. |
| `manual` | When a person asks for it. |

The counter increments on **completed assistant steps** only. A user message is
not a step, a tool call is not a step, and an interrupted turn is not a step: an
interrupted turn is the one most likely to be a false start, and a memory built
on a false start is a memory that is wrong.

Dreaming **proposes**. It does not write. A proposal becomes a memory only when it
is applied, and applying it is a separate, deliberate act. When
`review_before_apply` is on, the proposals go through a second pass: a reviewer
reads them and revises them, and only the revised proposal is offered.

## Mods

A mod is a *declarative* extension. It says what it contributes and Phoenix
decides what it is allowed to contribute. There is no code in a mod, and nothing
in a mod is executed as code.

```json
{
  "id": "statusline",
  "name": "Status line",
  "version": "1.0.0",
  "description": "Shows the branch and the model in the footer.",
  "capabilities": ["ui.panels", "events.turns"],
  "panels": [{ "id": "primary", "order": 0, "title": "branch" }],
  "commands": [{ "name": "branch", "description": "Print the current branch" }]
}
```

| Capability | What it opens |
|---|---|
| `events.turns` | The `turn_start` and `turn_end` hooks. |
| `events.lifecycle` | The `conversation_open` and `conversation_close` hooks. |
| `ui.panels` | A status panel. |
| `ui.dialogs` | A modal dialog. |
| `commands` | A slash command. |
| `tools` | A tool the model may call. |
| `providers` | A model provider. |

Capabilities are **granted, never inferred**. A mod that declares a panel and does
not declare `ui.panels` is refused rather than quietly trimmed, because a trimmed
manifest would teach the operator that the declaration is not meaningful.

---

## The database

Everything in the layer lives in **SurrealDB**, which is Phoenix's primary store.
The tables are declared in `crates/compat/utilities/phoenix-letta/src/schema.rs`:

| Table | What it holds |
|---|---|
| `memory_block` | The blocks. |
| `memory_block_revision` | The append-only history of a block. |
| `memfs_file` | The projected memory filesystem. |
| `memfs_commit` | The commit history of the memory repository. |
| `subagent_definition` | The subagent definitions. |
| `command_definition` | The custom commands. |
| `message_search` | The searchable projection of a message. |
| `message_search_vector` | The embedding of a message, with the HNSW index. |
| `dream_run` | The dreaming runs. |
| `dream_proposal` | The proposals a dream produced. |
| `mod_manifest` | The installed mods. |
| `mod_event` | The mod event ledger. |

### Why the layer owns its own engine and its own schema

Phoenix's core storage crate is being ported from SQLite to SurrealDB one
repository at a time, and that port is somebody else's work. The Letta layer does
not wait for it: it opens its own engine (`crates/compat/utilities/phoenix-letta/src/engine.rs`),
applies the tables it needs, and works.

Two things follow from that:

* **The layer never edits the core schema.** A layer that added its tables to
  `phoenix-storage-surrealdb` would be editing a file that is being edited right
  now, and the two changes would collide on every merge. SurrealDB does not need
  them in one place: a table is a table wherever it is declared, and the engine
  enforces the same rules on all of them.
* **The layer is decoupled from the core crate.** It depends on `surrealdb`
  directly and on nothing of the core's, so the two can be ported, changed or
  replaced independently.

Every statement in the schema is idempotent, so the schema is applied on every
open and never destroys data.

Every record carries an `owner_id` and a `scope`, and the scoping is applied **in
the query**, not in Rust — so a query that forgot the filter would be visible in
review rather than quietly returning another owner's rows.

### The engine's two rules

1. **A record key is never written into a query string.** Phoenix's keys are
   hexadecimal digests, but a *label* is what a caller passes, so the key is
   always bound as a parameter or passed through the SDK's typed entry points,
   which escape it.
2. **A per-statement failure is a failure.** SurrealDB reports a bad statement
   in the result set rather than in the outer `Result`, so every query is checked
   before its value is read.

---

## The surfaces

### Configuration

```toml
[letta]
enabled = true
memory_layout = "root_marker"
# memory_root = "C:/Users/you/.phoenix/memory"

[letta.memory_constraints]
max_depth = 2
max_file_characters = 20_000
max_core_memory_characters = 65_536
read_only_files = ["persona.md"]

[letta.dreaming]
enabled = true
trigger = "steps"
interval_steps = 20
on_compaction = true
review_before_apply = true
max_proposals = 16

[letta.subagents]
max_concurrent = 4
max_steps = 64
max_depth = 2
background = true

[letta.search]
enabled = true
limit = 20
mode = "hybrid"

[letta.mods]
enabled = true
```

The layer is **off by default**, because it opens its own store and its own memory
repository, and an installation that did not ask for those should not get them.

### The command line

```text
phoenix letta status                 the state of the layer
phoenix letta blocks                 the memory blocks of a scope
phoenix letta block persona          one block
phoenix letta set persona "..."      the operator's write
phoenix letta revisions persona      the history of a block
phoenix letta memfs                  the memory filesystem
phoenix letta sync                   project the blocks into the filesystem
phoenix letta commits                the memory repository's history
phoenix letta subagents              the subagent catalogue
phoenix letta commands               the custom command catalogue
phoenix letta expand review 123      expand a command and print the prompt
phoenix letta search "retry logic"   search the transcript
phoenix letta dream                  start a dreaming pass
phoenix letta proposals              the proposals waiting for a decision
phoenix letta decide <id> applied    apply or refuse a proposal
phoenix letta mods                   the mod registry
```

### The agent

The layer reaches the model through three tools, advertised only when the layer
is installed:

| Tool | What it does |
|---|---|
| `memory_block_read` | Read one of the agent's own memory blocks. |
| `memory_block_write` | Write one of the agent's own memory blocks, as the *agent*. A read-only block refuses it. |
| `message_search` | Search the whole transcript, across every thread and every agent. |

The blocks also ride the system prompt, under a heading that says they are the
agent's own, and a read-only block is marked as the operator's. A model that
knows which text it wrote behaves differently from one that is told nothing.

The dreaming pass runs in the **background**: it never blocks the turn and it
never writes to memory. It reads the recent conversation, decides what is worth
keeping, and records *proposals*. Applying one is a separate, deliberate act.

The layer is installed by the host, because the host owns the store the layer
reads:

```rust
let service = phoenix_letta::service_from_config(&config).await?;
let agent = AgentRunner::new(store, config, models, tools).with_letta(service);
```

### The HTTP surface

```text
GET  /api/letta/status
GET  /api/letta/blocks
GET  /api/letta/blocks/{label}
PUT  /api/letta/blocks/{label}
POST /api/letta/blocks/{label}/edit
GET  /api/letta/blocks/{label}/revisions
GET  /api/letta/memfs
POST /api/letta/memfs/sync
GET  /api/letta/memfs/commits
GET  /api/letta/subagents
GET  /api/letta/commands
POST /api/letta/commands/{name}/expand
GET  /api/letta/search
POST /api/letta/search/index
GET  /api/letta/dreams
POST /api/letta/dreams/start
GET  /api/letta/dreams/proposals
POST /api/letta/dreams/proposals/{proposal_id}/decide
GET  /api/letta/mods
POST /api/letta/mods/{mod_id}/state
```

When the layer is not enabled, every route answers `501` with a reason. A surface
that is not implemented reads as unavailable rather than as empty.

---

## The two rules the layer holds to

**A limit is enforced where it is written down.** A block's limit is in the block,
a file's limit is in the constraints, a subagent's depth is in the depth. A rule
that lives in one place and is checked in another is a rule that will be checked
in the wrong place eventually.

**A write that changes what the agent believes is reviewed.** A dream proposes; it
does not write. A mod declares; it does not widen its own authority. A command
substitutes; it does not decide what may be substituted. The agent controls the
parts of its own context that are supposed to be the agent's, and every other
part of the world is somebody else's to change.

---

## Deliberate differences from the reference

| Difference | Why |
|---|---|
| The memory repository is a local git checkout, not a hosted one. | Phoenix is local-first. The layer reads the same `[database]` section the rest of Phoenix does, so an installation that names a namespace names it once. |
| The memory blocks live in a table, not in the git repository. | The git repository holds the *projection* and its history. The table is the queryable truth. A block can be read in one hop without reading a file. |
| A dream proposes; applying a proposal is a separate act. | The reference can apply a reviewed proposal automatically. Phoenix keeps the apply explicit, because the review in the reference is a *model* review and a model review is not a human one. |
| Mods are declarative. | The reference runs TypeScript. Phoenix does not run arbitrary code in its own address space, so a mod declares what it contributes and Phoenix decides what it may contribute. |
| The `recall` subagent is read-only, and the others are not. | Same as the reference. A subagent that can write while it is reading can corrupt the thing it is reading. |
| The layer owns its own SurrealDB tables. | The core storage crate is being ported from SQLite concurrently. See above. |

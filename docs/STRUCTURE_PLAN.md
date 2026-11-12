# One structure, one owner, nothing deleted

The consolidation has removed the aliases and the dead code. What is left is the
harder half: the same *concern* still has several owners, 351 type names are
declared in more than one crate, and a third of the tree is not mounted by
anything. This plan organises that — and **deletes no feature**.

The rule everything follows:

> A concern has one owner. Every other place that offers it becomes a named
> re-export of that owner, or is renamed so that it plainly means something
> else. An API that existed before still exists.

## What the survey says, measured

| | |
| --- | --- |
| Workspace members | 123 |
| Path dependencies outside the member list (`crates/experimental/`) | 8 |
| Crates nothing mounts | 46 |
| Public type names in the tree | 6,526 |
| …declared in more than one crate | **351** |
| …of those, an experimental crate takes part | **90** |
| Concerns with more than one owner (the G7 list) | **8** |
| Shared type names an experimental crate alone causes | 76 (all `phoenix-brain-agent`) |

The experimental zone is the blind spot: `crates/experimental/` holds eight
crates that are **path dependencies but not workspace members**, so the gates
never see them — and `phoenix-brain-agent` shares 76 type names with the rest
of the tree. A structure that cannot see a quarter of its own duplication is not
a structure.

## Part 1 — One manifest that says what every crate is

`crates/OWNERS.toml` lists every crate the workspace knows about — members,
path dependencies and the experimental zone — with:

| Field | What it says |
| --- | --- |
| `path` | where it lives |
| `role` | `contract`, `engine`, `surface`, `bundle`, `toolkit`, `root`, `zone` |
| `status` | `live`, `wired`, `wired-pending`, `parked`, `planned` |
| `concern` | the concern it serves |
| `owner` | the crate that owns that concern (itself, if it is the owner) |
| `shadows` | the crates that also serve it |
| `reason` | for a `parked` crate, why it is not mounted |

**Gate G10** — every workspace member and every path dependency must appear in
the manifest. A crate that is added without saying what it is fails the gate,
and so does one that is removed without being taken out of the manifest. The
manifest is the difference between a tree that is *known* and one that is
merely present.

**Done.** The manifest holds 132 crates: 77 engines, 23 bundles, 12 contracts,
8 zones, 7 toolkits, 4 surfaces and the root. Seventy-nine are live, forty-five
are parked with a reason, eight are planned. G10 is green.

## Part 2 — Make the structure visible where people look

* **Every crate's `Cargo.toml` description names its concern and its owner.**
  Today a reader has to open the source to learn what a crate is for. A
  description that says *"the provider wire formats; the owner is
  phoenix-provider-types"* makes the tree self-describing.
  **Gate G11** — a crate that *shadows* another owner must name it in its
  description. A reader who opens a crate has to be able to tell, from the
  description alone, that the implementation lives somewhere else — otherwise
  the second copy is invisible and the first one is the only one anybody finds.
* **`crates/CRATE_INDEX.md` is generated from the manifest**, not hand-written.
  A hand-written index is a stale index. The gate writes it whenever the
  baselines are updated.
* **`phoenix crates`** — a command that lists every crate with its role, status,
  concern and owner, and filters: `--role engine`, `--status parked`,
  `--concern provider-wire`, `--shadows`. The structure becomes discoverable
  from the product rather than only from the repository, which is what "easy to
  identify" has to mean for an agent working in this tree.

**Done.** The nine shadowing crates now name their owner in their description,
G11 is green, the index is generated, and `phoenix crates` prints the whole tree
with the filters.

## Part 3 — Declare the zones

`crates/experimental/` is currently neither a member nor a rule. It becomes a
declared **zone** with its own entry in the manifest, and it comes under the
gates: G7 and G3 must scan it, so its 90 shared names become visible and
counted rather than invisible.

A zone says what it is for. This one says: *code that is not part of the
product yet, kept because it is work in progress*. Nothing in it is deleted;
it stops pretending to be part of the tree.

## Part 4 — One implementation per concern, with no feature lost

The eight concerns, and what happens to the other owners:

| Concern | Owner | The others become |
| --- | --- | --- |
| provider wire formats | `phoenix-provider-types` | `phoenix-agent-ai`'s four `convert.rs` files re-export the contract's formats; `phoenix-agent-sdk`'s bindings keep their FFI types and take the contract's |
| agent wire vocabulary | `phoenix-agent-types` | `phoenix-agent-runtime` re-exports the nineteen types it re-declares; `phoenix-acp` and `phoenix-provider-types` keep only what they add |
| rank fusion | `phoenix-memory` | the graph engine's two files and the store's one take the memory implementation |
| deterministic embedder | `phoenix-storage-surrealdb` | the memory service already delegates to it; the graph engine's own FNV-1a copy goes |
| embedding trait | `phoenix-models` | already one owner |
| terminal theme | `phoenix-tui` | the other UI's three themes become an explicit mapping onto `phoenix-tui`'s palette |
| browser control | `phoenix-browser` | the sync and async CDP clients become one, with **one** screenshot cap (today 16 MB and 32 MB disagree) |
| html to text, web search | `phoenix-web` | the second converter and the second search stack become the first |

Where two owners mean *different* things, they are **renamed to say so** rather
than merged: `SearchMode` in the web stack and `SearchMode` in the memory layer
become `WebSearchMode` and `MemorySearchMode`; the two `Theme` types become
`UiTheme` and `TerminalTheme`. A reader must never have to open both files to
know which one they mean.

## Part 5 — A decision for each of the 351 shared names

A table, one row per shared type name, with exactly one of three decisions:

* **same** — it is the same concept: one owner, the others re-export it, and
  G7 grows to cover it so it cannot split again.
* **different** — it is a different concept wearing the same name: rename it.
* **boundary** — it is a deliberate mirror across a boundary (an FFI crate, a
  wire format): keep both, and say why in the manifest.

**Gate G12** — every shared type name has a decision. A new shared name fails
the gate until it is decided, so the list cannot grow while the work proceeds.

The point of the table is that the decisions are *cheap to make and cheap to
review*, and the ones that matter are few: the G7 eight, and the names that
reach across a crate boundary in the live path.

## Part 6 — Give every unmounted feature a home

The 46 crates nothing mounts keep every line they have. Each gets a status:

| Status | Meaning | What happens |
| --- | --- | --- |
| `wired` | a host mounts it | it becomes part of the product |
| `wired-pending` | it is meant to be mounted, and the work is named | the manifest says what is missing |
| `parked` | it is work in progress, deliberately not mounted | it keeps its tests and its reason |
| `planned` | it exists for a named future | the manifest names the future |

Nothing is deleted, and nothing is left ambiguous. Today the list says *why* a
crate is unmounted; this says *what is going to happen to it*.

**Gate G13** — a `parked` crate keeps its reason, and every crate in the
manifest has a status. A crate cannot quietly become unmounted, because that
would change its status and the manifest would have to change with it.

## The order

| Step | Why here |
| --- | --- |
| 1 the manifest | everything else reads it |
| 2 the descriptions, the index, the command | the structure becomes findable |
| 3 the zones | the gates stop being blind to a quarter of the tree |
| 5 the decisions | cheap, and they decide what step 4 does |
| 4 the collapses | the actual de-duplication, one concern at a time |
| 6 the statuses | last, because a collapse changes a crate's status |

Steps 1–3 change no behaviour at all: a manifest, a description, a command, a
gate. They can land in one commit and they make every later step cheaper to
review.

## The gates, in the end

| Gate | What it forbids |
| --- | --- |
| G2 | a crate pulling in the storage engine |
| G3 | SurrealQL outside the storage provider |
| G4 | a declared-but-unused dependency |
| G5 | a second SurrealDB version |
| G6 | a new compat shim (there are none) |
| G7 | a concern gaining an owner |
| G8 | a new crate nothing mounts |
| G9 | a shim that does not resolve |
| **G10** | a crate that does not say what it is |
| **G11** | a crate that does not say what it owns |
| **G12** | a shared type name nobody has decided about |
| **G13** | a crate whose status or reason is missing |

## What this does not do

* It does not delete a feature. Nothing here removes a capability: the unwired
  crates keep their code and their tests, the collapses keep every public name,
  and the renames say what the name already meant.
* It does not merge crates that share a *name* but not a concern.
* It does not change the plugin-first architecture. Every owner stays where it
  is; only the shadows move.

## Related

* `docs/BOT_MODE_PLAN.md` — the same rule, applied to the bot: one bot, one
  owner, and the four things a bot is supposed to have — its own soul, skills,
  model and memory — that it does not have yet.

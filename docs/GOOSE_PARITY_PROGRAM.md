# The Goose parity program

Goose (`block/goose`) is the reference implementation for this program. It was reviewed at
commit `7143dddf732be1b259f2fde83f225b44d10caf71` (2026-10-21), Apache-2.0, and the
licence is retained at [`licenses/Apache-2.0-Goose.txt`](../licenses/Apache-2.0-Goose.txt).

This document records what Phoenix took from Goose, what it deliberately did not, and why.
The legal and file-level record is in [`../THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md).

## The rule this program follows

**No Goose source file is copied into Phoenix, and no Goose crate is a Cargo dependency.**

That is a deliberate constraint, not an accident of time. Goose is a large, fast-moving
Rust application with its own agent loop, its own provider stack, its own TUI and its own
persistence. Dropping it in as a dependency would put two agent runtimes in one process
and two sets of opinions about policy, approvals and persistence inside one binary.

What Phoenix takes is the *shape of the problem*: the recipe format, the protocol's method
set, the normalization a tool schema needs. Everything is rewritten against Phoenix's own
types, configuration, policy, storage and event model. Where the reference implementation
has a behaviour that Phoenix's boundaries make impossible — a template language that can
reach outside the recipe's directory, a schema normalizer that silently drops a
constraint — the behaviour is changed and the change is recorded here.

## The features that were taken

### 1. Recipes — the declarative workflow source

**Goose's feature.** A *recipe* is a YAML file that describes a repeatable agent job: a
title, a description, an instruction block, a set of typed parameters, model settings, a
structured response schema, sub-recipes and a retry policy with post-run success checks.
A recipe is templated with its parameters, then run as an agent session. The reference
implementation's schema is in `crates/goose/src/recipe/`.

**Phoenix's implementation.** [`crates/plugins/scheduling/phoenix-recipes/`](../crates/plugins/scheduling/phoenix-recipes) — a
new crate with five modules:

| Module | What it does |
|---|---|
| `manifest` | The on-disk schema. The same keys as the reference, plus `tools`, `agents`, `outputs` and `steps`. |
| `template` | A small, safe template engine: `{{ parameter }}`, `{% if %}`, `{% for %}`, `{% include %}`, `{% raw %}`. |
| `validate` | The rules that make a recipe runnable, and the warnings that make a suspicious one visible. |
| `params` | Parameter resolution: supplied value, then default, then the operator. |
| `loader` | Finding, reading and writing recipe files. |
| `plan` | Compiling a recipe into Phoenix's plan-graph shape. |

**What changed, and why.**

* *The template engine is Phoenix's own.* The reference implementation embeds a
  general-purpose template language with filters, inheritance and includes. Phoenix
  implements a bounded subset with no inheritance, no arbitrary filters and no way to
  name a path outside the recipe's directory. An `{% include %}` is canonicalized on both
  sides and refused if it escapes; a symbolic link cannot smuggle a file out.
* *An undefined variable is an error.* The reference implementation's template engine
  distinguishes "parsed but undefined" from "defined", and a recipe that refers to a
  parameter nobody declared can render a prompt with a hole in it. Phoenix refuses the
  recipe at validation time instead.
* *Unknown keys are warnings, not errors.* A recipe must stay loadable when a newer writer
  adds a key this build does not understand — but a typo must not silently change
  behaviour. Phoenix reports the unknown key and carries on.
* *The plan is Phoenix's plan graph.* A recipe compiles into
  `{"nodes": …, "edges": …}`, the shape the existing workflow engine already executes, so
  a recipe and a hand-built plan are the same thing downstream.
* *Steps are first class.* The reference implementation has no step object: a workflow is
  prose with `## Step N:` headings. Phoenix keeps that as a fallback and adds an explicit
  `steps:` list, so a workflow's graph is reviewable before anything runs.
* *A step may name a child recipe.* The reference implementation composes recipes through
  a `summon` tool that the *model* chooses. Phoenix composes them declaratively: a step
  names a child, the child runs in its own session with its own durable record, and the
  child's output is the step's output. The nesting depth is bounded, and a step that names
  a child the recipe does not declare is refused at validation time.
* *A run is durable.* The reference implementation's attempt counter lives in the
  process. Phoenix writes the progress and the attempt counter to the `recipe_runs`
  table, so an interrupted run is resumable and a resume cannot turn a bounded retry
  policy into an unbounded one.
* *The checks do not need a shell.* The reference implementation's checks are shell
  commands. Phoenix adds `file_exists` and `file_contains`, which run through the same
  path jail as the filesystem tools and work in a workspace where shell execution is
  disabled — the usual case.

**Where it surfaces.** `phoenix recipe list|show|validate|render|plan|run|create`; the
HTTP routes `/api/recipes`, `/api/recipes/{name}`, `…/validate`, `…/plan` and `…/render`;
and the runner in [`crates/plugins/agents/phoenix-agent/src/recipes.rs`](../crates/plugins/agents/phoenix-agent/src/recipes.rs).

### 2. The Agent Client Protocol

**Goose's feature.** ACP is how an editor talks to an agent. Goose implements it in
`crates/goose/src/acp/`: a JSON-RPC 2.0 server over stdio with `initialize`,
`session/new`, `session/load`, `session/prompt`, `session/cancel`, `session/list`,
`session/delete`, `session/fork`, `session/close`, streamed `session/update` notifications
and an agent-initiated `session/request_permission` request.

**Phoenix's implementation.** [`crates/plugins/protocols/phoenix-acp/`](../crates/plugins/protocols/phoenix-acp) — a new crate
with four modules: `protocol` (the wire types), `rpc` (the JSON-RPC envelope and the
newline-delimited framing), `server` (the dispatch) and `transport` (the stdio loop).

**What changed, and why.**

* *The protocol is separated from the work.* The `AcpBackend` trait is the seam. The
  protocol layer knows nothing about threads, runs or providers, so it is testable
  without a database and the ACP crate has three dependencies. The Phoenix binding lives
  in [`crates/hosts/phoenix-cli/src/acp.rs`](../crates/hosts/phoenix-cli/src/acp.rs), where the data is.
* *The method set is the part Phoenix answers.* The reference implementation exposes
  ninety-six `_goose/unstable/*` extensions; those are Goose's own, and Phoenix does not
  implement them. The standard methods are implemented, and the unsupported ones answer
  with a named error rather than silence.
* *The permission round-trip is real.* A parked approval becomes a
  `session/request_permission` request; the client's answer resolves the round-trip and
  the run continues. The four option kinds are `allow_once`, `allow_always`, `reject_once`
  and `reject_always`.
* *Elicitation is a real round-trip too.* `elicitation/create` asks the client to fill
  something in; the answer's `action` and `content` resolve the round-trip. Phoenix's
  agent does not yet *originate* an elicitation, and the ledger says so.
* *The client-driven file methods are jailed.* `fs/read_text_file` and
  `fs/write_text_file` go through the same path jail as the `fs_read` and `fs_write`
  tools, so an editor can only reach the configured workspace roots.

**Where it surfaces.** `phoenix acp`.

### 3. Tool-schema normalization

**Goose's feature.** A tool's JSON Schema arrives from an MCP server, and MCP servers
write schemas against the whole specification. Providers accept narrower subsets, and the
rejection is usually a terse "invalid schema" that names nothing. Goose normalizes the
schema in `crates/goose/src/agents/tool_schema_normalize.rs`.

**Phoenix's implementation.**
[`crates/plugins/models/phoenix-models/src/schema.rs`](../crates/plugins/models/phoenix-models/src/schema.rs), applied
once in the provider adapter, before dispatch.

**What changed, and why.**

* *The normalizer reports.* Phoenix's normalizer returns a `NormalizationReport` naming
  every keyword it removed, every reference it resolved, every branch it collapsed and
  every strictness it dropped. A tool that lost a constraint is a tool that is now asking
  for something different, and the caller is entitled to know.
* *Strictness is dropped, not ignored.* An `additionalProperties: false` is removed
  everywhere, because a provider that silently ignores it would let the model pass fields
  the schema forbade. The report says how many properties lost it.
* *A dangling `$ref` becomes an empty schema.* It is never left as a pointer, because a
  provider that sees one rejects the whole request.
* *A union is merged, not truncated.* The reference implementation collapses a
  `oneOf`/`anyOf` to a single branch, which narrows what the model may pass. Phoenix
  merges the branches into a permissive union: the properties are unioned, a type the
  branches agree on is kept, and a type they disagree on is dropped rather than guessed.
  A property every branch requires stays required.

**Where it surfaces.** Every provider request with tools, and the debug log line that
names the tool and what changed.

### 4. Session export

**Goose's feature.** Goose exports a session to HTML for sharing
(`crates/goose/src/session/export_html/`).

**Phoenix's implementation.**
[`crates/phoenix-storage/src/export.rs`](../crates/phoenix-storage/src/export.rs) — three
formats: JSON (lossless, and importable), Markdown (a readable transcript for a
write-up) and HTML (a self-contained page).

**What changed, and why.** Phoenix's export is bounded — a thread with a million messages
does not produce a gigabyte of HTML — and it says so when it truncates. A message whose
content cannot be read is exported as a placeholder that names the problem, not as an
empty paragraph that looks like the model said nothing.

**Where it surfaces.** `phoenix threads export|import`, and
`GET /api/threads/{thread_id}/export`.

## The features that were not taken, and why

| Feature | Why not |
|---|---|
| Goose's agent loop (`crates/goose/src/agents/`) | Phoenix has its own agent loop, with durable runs, approvals, budgets, delegation and a persisted event stream. Replacing it with a second runtime inside the same binary would put two opinions about policy in one process. |
| Goose's provider stack (`crates/goose-providers`) | Phoenix's provider layer already speaks OpenAI-compatible, Anthropic, Gemini and Ollama, with a router that owns retries, circuit breakers and fallbacks. |
| Goose's TUI (`ui/text`) | Phoenix has `phoenix tui`. |
| Goose's extension manager | Phoenix has its own MCP client (`phoenix-mcp`) and plugin kernel (`phoenix-plugins`), with a policy Phoenix controls. |
| Goose's `summon` platform extension | Phoenix's delegation is `delegate_to_<bot>` and `spawn_subagent_to_<bot>`, bounded by depth and concurrency, and it is recorded in the durable run lineage. A second delegation mechanism with its own rules would be worse, not better. |
| Goose's local-inference runtime | Out of scope. Phoenix's provider layer reaches a local Ollama or LM Studio server; it does not manage model downloads. |
| Goose's live-voice and dictation | Out of scope. Phoenix is a terminal and HTTP agent; a voice surface is a different product. |
| Goose's gateway and roaming proxy | Out of scope. |
| Goose's desktop application | Out of scope. |
| Goose's scheduler | Phoenix has `phoenix-automations`: a schedule, a payload, cron with the Vixie `OR` day rule, a bounded retry policy and an auto-disable after ten consecutive failures. |
| Goose's 96 `_goose/unstable/*` ACP extensions | They are Goose's private surface, not the protocol. |

## The features that Phoenix had first

Goose was a *reference*, not a source of truth. These Phoenix features have no Goose
equivalent, and the Goose review confirmed the gap:

* **The self-evolution engine** (`phoenix-evolution`): a candidate is never trusted because
  a model said it was better — it must score above the baseline on the same holdout split,
  pass every constraint and be approved, and the previous version is always kept.
* **The guardian and the metacognitive supervisor** (`phoenix-orchestrator`): a scheduled
  task and every approval request are reviewed before they can continue.
* **The side-effect journal** (`phoenix-storage`): a call that may have changed something
  outside the process is recorded *before* it runs, and a call that was in flight when the
  process stopped stays `unknown` until a human records a verdict. It is never retried
  automatically.
* **Owner isolation and identity** (`phoenix-identity`): a resource belonging to another
  account answers `403`, and a missing one answers `404`.
* **The Codex-parity exec surface**: `apply_patch`, item-level interruption, execpolicy
  `.rules`, `--approve-for-me`, `sandbox_permissions`, the turn-diff ledger and the
  `phoenix apply` command.

## Verification

| Check | Result |
|---|---|
| `cargo test -p phoenix-recipes` | 72 passed |
| `cargo test -p phoenix-acp` | 24 passed |
| `cargo test -p phoenix-models` | 46 passed |
| `cargo test -p phoenix-storage` | 105 passed |
| `cargo test -p phoenix-agent` | 66 passed |
| `cargo test -p phoenix-tools` | 76 passed |
| `cargo test -p phoenix-cli` | 73 passed |
| `cargo test -p phoenix-api` | 39 passed plus the integration suites |
| `cargo build --workspace` | clean |

The recipe crate's tests cover the template engine (substitution, filters, conditionals,
loops, the include sandbox, the undefined-variable error), the validation rules (each
rule, each error), parameter resolution (supplied, default, prompted, file expansion, the
reserved `recipe_dir`), the loader (discovery, the symlink refusal, the non-clobbering
save) and the plan compiler (explicit steps, prose steps, cycles, layers, both JSON
shapes). The ACP crate's tests cover the wire types, the JSON-RPC envelope, the dispatch
(including an unknown method and a notification), the streamed updates, the permission
round-trip and a full stdio round-trip.
